use super::*;
use crate::input_controls::spellbook::{BarLayer, SaveTarget};

const UNAVAILABLE: &str =
    "Binding slots are unavailable. Open WoW with the updated add-on to load them.";
const CHANGED: &str = "Binding slots changed. Review the updated slot before saving.";

#[derive(Clone, Copy, Debug)]
pub(crate) enum Edit {
    Tab(Destination),
    Form(u8),
    Side(Side),
    Preview(u8),
    BarCursor(BarSlot),
    Pick(SaveTarget),
    Back,
    Save,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    generation: u64,
    revision: Option<u64>,
    bar_revision: Option<u64>,
}

#[derive(Clone, Copy)]
pub(super) enum Phase {
    Pick,
    Review {
        target: SaveTarget,
        stamp: Stamp,
        opened: Instant,
    },
    Saving,
}

impl Phase {
    pub(super) fn target(self) -> Option<SaveTarget> {
        match self {
            Self::Pick | Self::Saving => None,
            Self::Review { target, .. } => Some(target),
        }
    }
}

pub(super) struct Session {
    pub(super) spell: Spell,
    pub(super) cursor: Cursor,
    pub(super) dest: Destination,
    pub(super) form: u8,
    form_id: u64,
    pub(super) side: Side,
    pub(super) bar_slot: BarSlot,
    pub(super) phase: Phase,
}

pub(super) struct Snapshot<'a> {
    pub(super) revision: u64,
    pub(super) active: u8,
    pub(super) forms: &'a [Value],
    binding: &'a Value,
    bar: Option<&'a Value>,
}

impl<'a> Snapshot<'a> {
    pub(super) fn read(fields: &'a Value) -> Option<Self> {
        let binding = &fields["spellbook"]["binding"];
        let revision = count(&binding["rev"]).filter(|&n| n != 0)?;
        let forms = binding["forms"].as_array()?;
        if forms.len() > 10 {
            return None;
        }
        let active = u8::try_from(count(&binding["active"])?).ok()?;
        let bar = &fields["castbar"];
        let bar = (binding["cboff"] == false
            && count(&binding["barRev"]).is_some_and(|n| n > 0 && bar["armadaRev"] == n))
        .then_some(bar);
        let snapshot = Self {
            revision,
            active,
            forms,
            binding,
            bar,
        };
        snapshot.form_id(active)?;
        snapshot.wings(false, active)?;
        snapshot.wings(true, active)?;
        Some(snapshot)
    }

    fn form_id(&self, index: u8) -> Option<u64> {
        if index == 0 {
            return Some(0);
        }
        let form = self.forms.get(usize::from(index - 1))?;
        count(&form["id"]).filter(|&id| id != 0)
    }

    pub(super) fn wings(&self, combat: bool, form: u8) -> Option<&'a Value> {
        let wings = &self.binding[if combat { "combat" } else { "normal" }];
        let forms = wings
            .as_array()
            .filter(|wings| wings.len() == self.forms.len() + 1)?;
        let w = forms.get(usize::from(form))?;
        (w["form"] == self.form_id(form)?
            && (w["fight"] == true) == combat
            && w["sets"].as_array().is_some_and(|sets| sets.len() == 4))
        .then_some(w)
    }

    pub(super) fn bar(&self, combat: bool) -> Option<&'a Value> {
        self.bar.filter(|bar| spellbook::bar_available(bar, combat))
    }

    fn available(&self, dest: Destination, form: u8) -> bool {
        match dest {
            Destination::Controller { combat } => self.wings(combat, form).is_some(),
            Destination::Bar { combat } => self.bar(combat).is_some(),
        }
    }
}

pub(super) fn bar_entry(bar: &Value, combat: bool, slot: BarSlot) -> Option<&Value> {
    let layer = if combat {
        BarLayer::Combat
    } else {
        BarLayer::Base
    };
    layer.entry(bar, slot)
}

pub(super) fn removes_spell(entry: &Value, item: &Value, spell: Spell) -> bool {
    let id = if item["bind"] == true {
        spell.id
    } else {
        icon_id(&item["a"]).unwrap_or(spell.id)
    };
    (entry["k"].is_null() || entry["k"] == "spell") && entry["id"] == id
}

pub(super) fn item_for(fields: &Value, spell: Spell) -> Option<&Value> {
    let book = &fields["spellbook"];
    rows(&book["items"], 400)
        .find(|item| Spell::from_entry(item, false) == Some(spell))
        .or_else(|| {
            rows(&book["pet"]["items"], 40)
                .find(|item| Spell::from_entry(item, true) == Some(spell))
        })
}

impl State {
    pub(super) fn begin(&mut self, fields: &Value, spell: Spell, cursor: Cursor) {
        if self.binding(fields) || item_for(fields, spell).is_none() {
            return;
        }
        let snapshot = Snapshot::read(fields);
        let form = snapshot.as_ref().map_or(0, |s| s.active);
        self.local = Some(Session {
            spell,
            cursor,
            dest: Destination::Controller { combat: false },
            form,
            form_id: snapshot.and_then(|s| s.form_id(form)).unwrap_or_default(),
            side: Side::Press,
            bar_slot: BarSlot::ALL[0],
            phase: Phase::Pick,
        });
        self.local_notice.clear();
        self.generation += 1;
        self.preview.select(self.trigger.max(1));
    }

    pub(super) fn stamp(&self, snapshot: Option<&Snapshot<'_>>) -> Stamp {
        Stamp {
            generation: self.generation,
            revision: snapshot.map(|s| s.revision),
            bar_revision: match self.local.as_ref().map(|session| session.dest) {
                Some(Destination::Bar { combat }) => snapshot
                    .and_then(|s| s.bar(combat))
                    .and_then(|bar| count(&bar["armadaRev"])),
                _ => None,
            },
        }
    }

    pub(super) fn apply_edit(
        &mut self,
        fields: &Value,
        stamp: Stamp,
        edit: Edit,
    ) -> Option<SpellAction> {
        let snapshot = Snapshot::read(fields);
        let current = self.stamp(snapshot.as_ref());
        self.sync_local(fields, snapshot.as_ref());
        let session = self.local.as_mut()?;
        if self.generation != stamp.generation || matches!(session.phase, Phase::Saving) {
            return None;
        }
        if let Edit::Back = edit {
            if matches!(session.phase, Phase::Pick) {
                self.local = None;
            } else {
                session.phase = Phase::Pick;
            }
            self.generation += 1;
            self.local_notice.clear();
            return None;
        }
        if stamp != current {
            self.local_notice = CHANGED.into();
            return None;
        }
        if item_for(fields, session.spell).is_none() {
            return None;
        }
        let snapshot = snapshot?;
        if let Phase::Review {
            target,
            stamp: reviewed,
            ..
        } = session.phase
        {
            if matches!(edit, Edit::Save) && reviewed == current {
                session.phase = Phase::Saving;
                self.generation += 1;
                return Some(SpellAction::Save {
                    spell: session.spell,
                    revision: snapshot.revision,
                    target,
                });
            }
            return None;
        }
        match edit {
            Edit::Tab(dest) if dest != session.dest && snapshot.available(dest, session.form) => {
                session.dest = dest;
            }
            Edit::Form(form)
                if matches!(session.dest, Destination::Controller { .. })
                    && snapshot.available(session.dest, form) =>
            {
                session.form = form;
                session.form_id = snapshot.form_id(form)?;
            }
            Edit::Side(side) if matches!(session.dest, Destination::Controller { .. }) => {
                session.side = side;
            }
            Edit::Preview(set @ 1..=4) => {
                self.preview.select(set);
                return None;
            }
            Edit::BarCursor(slot) if matches!(session.dest, Destination::Bar { .. }) => {
                session.bar_slot = slot;
            }
            Edit::Pick(target) if session.allows(&snapshot, target) => {
                if let SaveTarget::Bar { slot, .. } = target {
                    session.bar_slot = slot;
                }
                self.generation += 1;
                session.phase = Phase::Review {
                    target,
                    stamp: Stamp {
                        generation: self.generation,
                        ..current
                    },
                    opened: Instant::now(),
                };
                self.local_notice.clear();
                return None;
            }
            _ => return None,
        }
        self.generation += 1;
        self.local_notice.clear();
        None
    }

    pub(super) fn sync_local(&mut self, fields: &Value, snapshot: Option<&Snapshot<'_>>) {
        let stamp = self.stamp(snapshot);
        let Some(session) = self.local.as_mut() else {
            return;
        };
        if matches!(session.phase, Phase::Saving) {
            return;
        }
        if let Phase::Review {
            target,
            stamp: reviewed,
            ..
        } = session.phase
            && (stamp != reviewed
                || item_for(fields, session.spell).is_none()
                || !snapshot.is_some_and(|s| session.allows(s, target)))
        {
            session.phase = Phase::Pick;
            self.generation += 1;
            self.local_notice = CHANGED.into();
        }
        if let Some(snapshot) = snapshot {
            if snapshot.form_id(session.form) != Some(session.form_id) {
                session.form = snapshot.active;
                session.form_id = snapshot.form_id(snapshot.active).unwrap_or_default();
                self.generation += 1;
            }
            if !snapshot.available(session.dest, session.form) {
                session.dest = Destination::Controller { combat: false };
                self.generation += 1;
                self.local_notice = CHANGED.into();
            }
        }
    }

    pub(crate) fn finish_save(&mut self, result: Result<(), String>, fields: &Value) {
        let Some(session) = &mut self.local else {
            return;
        };
        if !matches!(session.phase, Phase::Saving) {
            return;
        }
        self.generation += 1;
        match result {
            Ok(()) => {
                self.cursor = session.cursor;
                self.local = None;
                self.local_notice = "Binding saved.".into();
            }
            Err(error) => {
                session.phase = Phase::Pick;
                self.sync_local(fields, Snapshot::read(fields).as_ref());
                self.local_notice = error;
            }
        }
    }

    pub(super) fn local_press(
        &self,
        session: &Session,
        fields: &Value,
        key: PadPress,
    ) -> Option<Msg> {
        use PadButton::*;
        use PadPress::*;
        let snapshot = Snapshot::read(fields);
        let action = match session.phase {
            Phase::Saving => return None,
            Phase::Review { .. } => match key {
                Navigate(Accept) => Edit::Save,
                Navigate(Back) => Edit::Back,
                _ => return None,
            },
            Phase::Pick => match key {
                Navigate(Back)
                    if self.trigger <= 1 || matches!(session.dest, Destination::Bar { .. }) =>
                {
                    Edit::Back
                }
                _ => session.pick_press(snapshot.as_ref()?, self.preview.active, key)?,
            },
        };
        Some(Msg::Book(Event::Edit(
            self.stamp(snapshot.as_ref()),
            action,
        )))
    }

    pub(super) fn local_status(&self, fields: &Value) -> &str {
        if self.local_saving() {
            "Saving binding…"
        } else if self.local.is_some() && Snapshot::read(fields).is_none() {
            UNAVAILABLE
        } else {
            &self.local_notice
        }
    }
}

impl Session {
    fn allows(&self, snapshot: &Snapshot<'_>, target: SaveTarget) -> bool {
        match (self.dest, target) {
            (
                Destination::Controller { combat },
                SaveTarget::Controller {
                    combat: selected,
                    form,
                    set: set @ 1..=4,
                    pos: pos @ 1..=10,
                    side,
                },
            ) if combat == selected
                && self.form == form
                && snapshot.form_id(form) == Some(self.form_id) =>
            {
                snapshot.wings(combat, form).is_some_and(|w| {
                    let slot = &w["sets"][usize::from(set - 1)][usize::from(pos - 1)];
                    slot.is_object()
                        && match side {
                            Side::Press => slot["locked"] != true,
                            Side::Alternate => slot["canHold"] == true,
                        }
                })
            }
            (
                Destination::Bar { combat },
                SaveTarget::Bar {
                    combat: selected,
                    slot,
                },
            ) if combat == selected => snapshot.bar(combat).is_some_and(|bar| {
                bar_entry(bar, combat, slot).is_none_or(|entry| entry["q"] != 1)
            }),
            _ => false,
        }
    }

    fn pick_press(&self, snapshot: &Snapshot<'_>, set: u8, key: PadPress) -> Option<Edit> {
        use PadButton::*;
        use PadPress::*;
        if matches!(key, PageLeft | PageRight) {
            let tabs = [
                Destination::Controller { combat: false },
                Destination::Controller { combat: true },
                Destination::Bar { combat: false },
                Destination::Bar { combat: true },
            ];
            let index = tabs.iter().position(|&tab| tab == self.dest)?;
            return (1..tabs.len()).find_map(|offset| {
                let step = if key == PageRight {
                    offset
                } else {
                    tabs.len() - offset
                };
                let dest = tabs[(index + step) % tabs.len()];
                snapshot
                    .available(dest, self.form)
                    .then_some(Edit::Tab(dest))
            });
        }
        let target = match self.dest {
            Destination::Bar { combat } => {
                let i = self.bar_slot.index();
                let next = match key {
                    Navigate(Left) if i % 4 > 0 => i - 1,
                    Navigate(Right) if i % 4 < 3 => i + 1,
                    Navigate(Up) if i >= 4 => i - 4,
                    Navigate(Down) if i < 4 => i + 4,
                    Navigate(Accept) => {
                        let target = SaveTarget::Bar {
                            combat,
                            slot: self.bar_slot,
                        };
                        return self.allows(snapshot, target).then_some(Edit::Pick(target));
                    }
                    _ => return None,
                };
                return Some(Edit::BarCursor(BarSlot::ALL[next]));
            }
            Destination::Controller { combat } => {
                let pos = match key {
                    Navigate(Left) => 1,
                    Navigate(Up) => 2,
                    Navigate(Right) => 3,
                    Navigate(Down) => 4,
                    FaceLeft => 5,
                    FaceTop => 6,
                    Navigate(Back) => 7,
                    Navigate(Accept) => 8,
                    Start if !snapshot.forms.is_empty() => {
                        return Some(Edit::Form(
                            (self.form + 1) % (snapshot.forms.len() as u8 + 1),
                        ));
                    }
                    CancelAim => {
                        return Some(Edit::Side(match self.side {
                            Side::Press => Side::Alternate,
                            Side::Alternate => Side::Press,
                        }));
                    }
                    _ => return None,
                };
                SaveTarget::Controller {
                    combat,
                    form: self.form,
                    set,
                    pos,
                    side: self.side,
                }
            }
        };
        self.allows(snapshot, target).then_some(Edit::Pick(target))
    }
}

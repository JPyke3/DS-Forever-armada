use super::*;
use crate::world::{CollectionPress, Collections};
use std::collections::VecDeque;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Mount(i64),
    Pet(String),
    Toy(i64),
}

impl Target {
    fn wire(&self) -> (&'static str, String) {
        match self {
            Self::Mount(id) => ("m", id.to_string()),
            Self::Pet(id) => ("p", id.clone()),
            Self::Toy(id) => ("t", id.to_string()),
        }
    }

    fn raw(&self, data: &Collections) -> Option<usize> {
        match self {
            Self::Mount(id) => data
                .mounts
                .as_ref()?
                .iter()
                .find(|x| x.id == *id)
                .map(|m| m.raw),
            Self::Pet(id) => data
                .pets
                .as_ref()?
                .iter()
                .find(|x| x.guid == *id)
                .map(|p| p.raw),
            Self::Toy(id) => data
                .toys
                .as_ref()?
                .list
                .iter()
                .find(|x| x.id == *id)
                .map(|t| t.raw),
        }
    }

    pub(crate) fn active(&self, data: &Collections) -> bool {
        match self {
            Self::Mount(id) => data.mount_state.as_ref().is_some_and(|s| s.active == *id),
            Self::Pet(id) => data
                .pet_state
                .as_ref()
                .is_some_and(|s| s.summoned.as_ref() == Some(id)),
            Self::Toy(_) => false,
        }
    }

    pub(crate) fn refusal<'a>(&self, data: &'a Collections) -> Option<&'a str> {
        if self.active(data) {
            return None;
        }
        match self {
            Self::Mount(id) => data.mount_state.as_ref()?.refused.get(id),
            Self::Pet(id) => data.pet_state.as_ref()?.refused.get(id),
            Self::Toy(_) => None,
        }
        .map(|s| {
            if s.is_empty() {
                "Unavailable here."
            } else {
                s.as_str()
            }
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Pick(Target),
    Activate(Target),
    Favorite(Target),
    RandomMount,
    RandomPet,
    Window,
}

impl Action {
    fn command(&self, data: &Collections, picked: Option<&Target>) -> Option<Command> {
        if data.combat
            || data.version.as_deref() != Some("co3")
            || data.doors != Some((Some(7), Some(8)))
            || !data.ctl.as_ref().is_some_and(|ctl| ctl.want && ctl.held)
        {
            return None;
        }
        if self == &Self::Window {
            return Some(Command {
                row: "pause",
                columns: vec![11],
                ack: Some(("wininfo", None)),
            });
        }
        let keys = data.keys.as_ref()?;
        if !keys.on {
            return None;
        }
        let column = |name, expected: u32| {
            (keys.columns.get(name) == Some(&i64::from(expected))).then_some(expected)
        };
        let unlocked = data.pet_state.as_ref().is_some_and(|ps| ps.unlocked);
        let (op, id, columns) = match self {
            Self::Pick(target) => {
                let raw = u32::try_from(target.raw(data)?).ok().filter(|&i| i < 500)?;
                let kind = match target {
                    Target::Mount(_) => column("km", 4)?,
                    Target::Pet(_) => column("kp", 5)?,
                    Target::Toy(_) => column("kt", 6)?,
                };
                (
                    "pick",
                    target.wire().1,
                    vec![
                        kind,
                        column("h0", 7)? + raw / 100,
                        column("t0", 12)? + raw / 10 % 10,
                        column("o0", 22)? + raw % 10,
                    ],
                )
            }
            Self::Activate(target) | Self::Favorite(target) => {
                target.raw(data)?;
                let (kind, id) = target.wire();
                let echo = data.selection.as_ref()?;
                if picked != Some(target)
                    || echo.kind.as_deref() != Some(kind)
                    || echo.id.as_ref() != Some(&id)
                {
                    return None;
                }
                if matches!(self, Self::Favorite(_)) {
                    if matches!(target, Target::Pet(_)) && !unlocked {
                        return None;
                    }
                    ("fav", id, vec![column("fav", 1)?])
                } else if let Target::Toy(toy) = target {
                    if echo.armed != Some(*toy)
                        || !data
                            .toys
                            .as_ref()?
                            .list
                            .iter()
                            .any(|t| t.id == *toy && t.have)
                    {
                        return None;
                    }
                    ("use", id, vec![column("use", 3)?])
                } else {
                    if target.refusal(data).is_some()
                        || (matches!(target, Target::Pet(_)) && !unlocked)
                        || (matches!(target, Target::Mount(_)) && data.mount_state.is_none())
                    {
                        return None;
                    }
                    ("sum", id, vec![column("sum", 0)?])
                }
            }
            Self::RandomMount if data.mounts.as_ref()?.iter().any(|m| m.favourite) => {
                ("rnd", "0".into(), vec![column("rnd", 2)?])
            }
            Self::RandomPet if unlocked && data.pets.as_ref()?.iter().any(|p| p.favourite) => {
                ("rp", "0".into(), vec![column("rp", 32)?])
            }
            _ => return None,
        };
        Some(Command {
            row: "coll",
            columns,
            ack: Some((op, Some(id))),
        })
    }
}

#[derive(Default)]
pub(super) struct Feed {
    row: Option<(SystemTime, TapRow, TapRow)>,
    seen: i64,
    pub(super) presses: VecDeque<PadPress>,
    picking: Option<Target>,
    pub(super) picked: Option<Target>,
}

impl Feed {
    pub(super) fn row(&self, hub: &FreshHub, now: Clock) -> Option<&TapRow> {
        let (stamp, padtab, row) = self.row.as_ref()?;
        let pad = &hub.data["pad"];
        if !fresh(*stamp, now) || *padtab != TapRow::parse(pad, "padtab").ok()? {
            return None;
        }
        // Collections leases Calendar's shared row on open. Its door reports the new tenant before the next hub.
        if hub.published > *stamp && TapRow::parse(pad, "coll").ok().as_ref() != Some(row) {
            return None;
        }
        Some(row)
    }

    pub(super) fn acknowledged(&mut self, ok: bool) {
        let target = self.picking.take();
        self.picked = target.filter(|_| ok);
    }
}

impl Visit {
    pub(super) fn collection_report(
        &mut self,
        doc: &Map<String, Value>,
        stamp: SystemTime,
    ) -> bool {
        if doc.get("v").and_then(Value::as_str) != Some("co3") {
            return false;
        }
        if let Some(c) = doc.get("c") {
            if self.data.is_some_and(|last| stamp < last) {
                return false;
            }
            if let Some(ctl) = c.get("ctl") {
                if self.confirmed && ctl["want"] != true {
                    return true;
                }
                self.confirmed = ctl["want"] == true;
                self.controller = ctl["held"] == true;
                self.collections.seen = self.collections.seen.max(ctl["n"].as_i64().unwrap_or(0));
            }
            if let Some(door) = c.get("door") {
                let pad = &door["pad"];
                self.collections.row = (door["p4"] == true
                    && door["open"] == 7
                    && door["close"] == 8
                    && pad["rows"]["coll"] == 46
                    && pad["sizes"]["coll"] == 33)
                    .then(|| {
                        Some((
                            stamp,
                            TapRow::parse(pad, "padtab").ok()?,
                            TapRow::parse(pad, "coll").ok()?,
                        ))
                    })
                    .flatten();
            }
            if self.confirmed
                && (self.data.is_some() || doc.get("full") == Some(&Value::Bool(true)))
            {
                self.data = Some(stamp);
            }
            if c["sel"] == false {
                self.collections.picked = None;
            }
        } else if let Some(press) = CollectionPress::parse(doc) {
            if press.count < self.collections.seen {
                return false;
            }
            if let Some(lost) = &press.lost {
                self.controller = false;
                self.collections.presses.clear();
                return self.confirmed && lost == "B";
            }
            if let Some(key) = press.key.as_deref().and_then(PadPress::parse)
                && self.confirmed
                && self.leaving.is_none()
                && press.count > self.collections.seen
                && self
                    .owner
                    .is_some_and(|(_, owner)| matches!(owner, Owner::Held | Owner::HeldInCombat))
            {
                self.controller = true;
                self.collections.seen = press.count;
                if self.collections.presses.len() < 16 {
                    self.collections.presses.push_back(key);
                }
            }
        }
        false
    }
}

impl InputControls {
    pub(crate) fn collection_presses(&mut self) -> VecDeque<PadPress> {
        self.collection_presses_at(Clock::now())
    }

    pub(in crate::input_controls) fn collection_presses_at(
        &mut self,
        now: Clock,
    ) -> VecDeque<PadPress> {
        let Some(v) = &mut self.state.book.visit else {
            return VecDeque::new();
        };
        let presses = std::mem::take(&mut v.collections.presses);
        if v.held(now) {
            presses
        } else {
            VecDeque::new()
        }
    }

    fn collection_command(
        &self,
        data: &Collections,
        action: &Action,
        now: Clock,
    ) -> Option<Command> {
        let visit = self.capture_at(Page::Collections, now)?;
        let hub = self.state.fresh_hub(now).ok()?;
        self.state.settings_ready(hub, now).ok()?;
        if action != &Action::Window {
            visit.collections.row(hub, now)?;
        }
        action.command(data, visit.collections.picked.as_ref())
    }

    pub(crate) fn collection_enabled(&self, data: &Collections, action: &Action) -> bool {
        self.collection_command(data, action, Clock::now())
            .is_some()
    }

    pub(crate) fn collection_action(
        &mut self,
        data: &Collections,
        capture: SystemTime,
        action: Action,
    ) -> bool {
        self.collection_at(data, capture, action, Clock::now())
    }

    pub(in crate::input_controls) fn collection_at(
        &mut self,
        data: &Collections,
        capture: SystemTime,
        action: Action,
        now: Clock,
    ) -> bool {
        let Some(command) = self.collection_command(data, &action, now) else {
            return false;
        };
        if matches!(action, Action::Pick(_)) && !self.book_idle(now) {
            return false;
        }
        if let Err(why) = self.book_command(Page::Collections, capture, command, now) {
            self.state.book.status = why.into();
            return false;
        }
        if let Action::Pick(target) = action
            && let Some(v) = &mut self.state.book.visit
        {
            v.collections.picking = Some(target);
            v.collections.picked = None;
        }
        true
    }
}

impl Book {
    pub(super) fn collection_window(&mut self, doc: &Map<String, Value>, stamp: SystemTime) {
        let shown = doc.get("shown").is_some_and(|v| v["collections"] == true);
        let valid = doc.get("row").and_then(Value::as_str) == Some("radial")
            && !doc.get("fight").is_some_and(|f| f == true);
        if !shown || !valid {
            self.window = None;
        }
        let Some(v) = &mut self.visit else { return };
        let Some(p) = &mut v.pending else { return };
        if v.page != Page::Collections
            || stamp < p.sent
            || !matches!(p.op, "wininfo" | "open-window" | "window")
        {
            return;
        }
        if shown && valid {
            if p.op == "window" && doc.get("x").is_some_and(|x| x["collections"] == 26) {
                self.window = Some(stamp);
            }
            v.pending = None;
            self.back = true;
        } else if !valid
            || doc.get("has").is_none_or(|h| h["collections"] != true)
            || doc.get("cols").is_none_or(|cols| cols["collections"] != 24)
        {
            self.failed("The Collections game window is unavailable.".into());
        } else if p.op == "wininfo" && doc.get("why").is_some_and(|why| why == "info") {
            p.sent = stamp;
            p.op = "open-window";
        }
    }
}

impl InputControls {
    pub(super) fn open_collection_window(&mut self, now: Clock) {
        let Some(v) = &self.state.book.visit else {
            return;
        };
        if !v.held(now)
            || v.pending
                .as_ref()
                .is_none_or(|p| now.wall > p.sent + POST_TIME)
        {
            self.state
                .book
                .failed("The Collections window changed.".into());
            return;
        }
        let result = self
            .state
            .fresh_hub(now)
            .and_then(|hub| {
                self.state.settings_ready(hub, now)?;
                taps(hub, now, "radial", &[24])
            })
            .and_then(|taps| {
                self.post_batch(taps, PostOrigin::Book, now.steady)
                    .map_err(|_| "WoW touch transport is unavailable.")
            });
        if let Err(why) = result {
            self.state.book.failed(why.into());
        } else if let Some(p) = self
            .state
            .book
            .visit
            .as_mut()
            .and_then(|v| v.pending.as_mut())
        {
            p.op = "window";
            p.sent = now.wall;
        }
    }

    pub(crate) fn close_collection_window(&mut self) {
        self.close_collection_at(Clock::now());
    }

    pub(in crate::input_controls) fn close_collection_at(&mut self, now: Clock) {
        if self.state.book.window.is_some_and(|at| fresh(at, now))
            && self.book_idle(now)
            && let Ok(hub) = self.state.fresh_hub(now)
            && self.state.settings_ready(hub, now).is_ok()
            && let Ok(batch) = taps(hub, now, "radial", &[26])
            && self.post_batch(batch, PostOrigin::Book, now.steady).is_ok()
        {
            self.state.book.window = None;
        }
    }
}

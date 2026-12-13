use super::*;
use crate::companion::controller::Glyphs;
use crate::input_controls::PadPress;
use crate::input_controls::bags::Item;
use crate::platform::PadButton;
use crate::world::World;
use crate::world::interact::{Space as SpaceWindow, Target};
use iced::{Alignment, Task};

#[cfg(test)]
mod tests;
mod view;
pub(in crate::rooms) use view::page;

type Key = (u64, usize);
const ROWS: usize = 5;
const COLUMNS: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Group {
    #[default]
    All,
    Supplies,
    Gear,
    Materials,
    Quest,
    Travel,
    Other,
}

impl Group {
    const ALL: [Self; 7] = [
        Self::All,
        Self::Supplies,
        Self::Gear,
        Self::Materials,
        Self::Quest,
        Self::Travel,
        Self::Other,
    ];

    fn of(item: &Value) -> Self {
        if is_quest(item) {
            return Self::Quest;
        }
        const HEARTHSTONE: u64 = 6948;
        match item["cls"].as_u64() {
            Some(0) => Self::Supplies,
            Some(2 | 4) => Self::Gear,
            Some(3 | 5 | 7) => Self::Materials,
            Some(15) if item["sub"] == 5 => Self::Travel,
            _ if item["id"] == HEARTHSTONE => Self::Travel,
            _ if item["equip"].is_string() => Self::Gear,
            _ => Self::Other,
        }
    }

    fn label(self) -> &'static str {
        tr(match self {
            Self::All => "All items",
            Self::Supplies => "Supplies",
            Self::Gear => "Gear",
            Self::Materials => "Materials",
            Self::Quest => "Quest",
            Self::Travel => "Travel",
            Self::Other => "Other",
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Sheet {
    #[default]
    Items,
    Filter(Group),
    Inspect(Selection),
    Options {
        item: Option<Selection>,
        focus: usize,
        from_inspect: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    key: Key,
    id: Option<u64>,
}

impl Sheet {
    fn selection(self) -> Option<Selection> {
        match self {
            Self::Inspect(item) => Some(item),
            Self::Options { item, .. } => item,
            _ => None,
        }
    }

    fn options(item: Option<Selection>, from_inspect: bool) -> Self {
        Self::Options {
            item,
            focus: 0,
            from_inspect,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Select(Key),
    Show(Sheet),
    Apply(Group),
    Layout,
}

impl From<Event> for Message {
    fn from(event: Event) -> Self {
        Self::BagBrowse(event)
    }
}

#[derive(Default)]
pub(super) struct Browser {
    cursor: Option<Key>,
    details: bool,
    filter: Group,
    sheet: Sheet,
}

impl Browser {
    fn columns(&self) -> usize {
        if self.details { 2 } else { COLUMNS }
    }
}

struct Entry<'a> {
    key: Key,
    bag: Option<&'a Value>,
    item: &'a Value,
    metadata: &'a Value,
}

impl Entry<'_> {
    fn selection(&self) -> Selection {
        Selection {
            key: self.key,
            id: self.item["id"].as_u64(),
        }
    }
}

struct Spread<'a> {
    entries: Vec<Entry<'a>>,
    groups: Vec<(Group, usize)>,
    index: usize,
    cols: usize,
}

impl<'a> Spread<'a> {
    fn slots(actions: &BagActions<'a>) -> Self {
        let mut entries = Vec::new();
        for (bag_id, bag) in inventory(actions.doc) {
            for slot in 1..=bag.slots {
                if bag.duplicates.contains(&slot) {
                    continue;
                }
                let item = bag.items.get(&slot).copied().unwrap_or(&Value::Null);
                if item.is_null() && !actions.carrying() {
                    continue;
                }
                entries.push(Entry {
                    key: (bag_id, slot),
                    bag: bag.info,
                    item,
                    metadata: item,
                });
            }
        }
        let cursor = live_key(actions);
        let index = entries
            .iter()
            .position(|e| Some(e.key) == cursor)
            .unwrap_or(0);
        Self {
            entries,
            groups: Vec::new(),
            cols: COLUMNS,
            index,
        }
    }

    fn space(space: &'a SpaceWindow, fields: &'a Value) -> Self {
        let bags = inventory(&fields["bags"]);
        let entries = space
            .entries
            .iter()
            .filter_map(|entry| {
                let Target::Item { bag, slot, id } = entry.target else {
                    return None;
                };
                let key = (u64::from(bag), slot as usize);
                let info = bags.get(&key.0);
                let row = info
                    .and_then(|b| b.items.get(&key.1))
                    .filter(|item| item["id"] == id);
                Some(Entry {
                    key,
                    bag: info.and_then(|b| b.info),
                    item: &entry.item,
                    metadata: row.copied().unwrap_or(&entry.item),
                })
            })
            .collect();
        Self {
            entries,
            groups: Vec::new(),
            cols: COLUMNS,
            index: space
                .entries
                .iter()
                .position(|e| Some(e.target) == space.current)
                .unwrap_or(0),
        }
    }

    fn new(state: &BagState, actions: &BagActions<'a>) -> Self {
        let browser = &state.browse;
        let query = state.search.query().trim().to_lowercase();
        let cursor = browser
            .sheet
            .selection()
            .map(|s| s.key)
            .or(browser.cursor)
            .or_else(|| state.selected(actions));
        let mut entries = Vec::new();
        let mut counts = [0; Group::ALL.len()];
        for (id, bag) in inventory(actions.doc) {
            if state.closed.contains(&id) {
                continue;
            }
            for (slot, item) in bag.items {
                if bag.duplicates.contains(&slot)
                    || (!query.is_empty() && !word(&item["name"]).to_lowercase().contains(&query))
                {
                    continue;
                }
                let group = Group::of(item);
                counts[Group::All as usize] += 1;
                counts[group as usize] += 1;
                if browser.filter == Group::All || browser.filter == group {
                    entries.push(Entry {
                        key: (id, slot),
                        bag: bag.info,
                        item,
                        metadata: item,
                    });
                }
            }
        }
        let groups = Group::ALL
            .into_iter()
            .zip(counts)
            .filter(|&(g, n)| n > 0 || g == Group::All || g == browser.filter)
            .collect();
        let index = entries
            .iter()
            .position(|e| Some(e.key) == cursor)
            .unwrap_or(0);
        Self {
            entries,
            groups,
            index,
            cols: browser.columns(),
        }
    }

    fn selected(&self) -> Option<&Entry<'a>> {
        self.entries.get(self.index)
    }

    fn matching(&self, selection: Selection) -> Option<&Entry<'a>> {
        self.selected().filter(|e| e.selection() == selection)
    }

    fn page(&self) -> std::ops::Range<usize> {
        let size = self.cols * ROWS;
        let start = self.index / size * size;
        start..(start + size).min(self.entries.len())
    }

    fn turn(&self, next: bool) -> Option<usize> {
        let size = self.cols * ROWS;
        let index = if next {
            if self.page().end == self.entries.len() {
                return None;
            }
            (self.index + size).min(self.entries.len() - 1)
        } else {
            self.index.checked_sub(size)?
        };
        Some(index)
    }

    fn movement(&self, press: PadPress) -> Option<usize> {
        match press {
            PadPress::TriggerLeft | PadPress::TriggerRight => {
                self.turn(press == PadPress::TriggerRight)
            }
            PadPress::Navigate(
                direction @ (PadButton::Up | PadButton::Down | PadButton::Left | PadButton::Right),
            ) => Some(step(self.index, direction, self.cols, self.page())),
            _ => None,
        }
    }

    fn press(&self, browser: &Browser, press: PadPress) -> Option<Event> {
        use PadButton::*;
        use PadPress::*;
        let current = self.selected().map(|e| e.key);
        let key = match press {
            Navigate(Back) if browser.filter != Group::All => {
                return Some(Event::Apply(Group::All));
            }
            Navigate(Accept) => {
                return Some(Event::Show(
                    self.selected()
                        .map_or(Sheet::Items, |e| Sheet::Inspect(e.selection())),
                ));
            }
            FaceLeft => {
                return Some(Event::Show(Sheet::options(
                    self.selected().map(Entry::selection),
                    false,
                )));
            }
            FaceTop => return Some(Event::Show(Sheet::Filter(browser.filter))),
            TriggerLeft | TriggerRight | Navigate(Up | Down | Left | Right) => self
                .movement(press)
                .and_then(|i| self.entries.get(i))
                .map(|e| e.key),
            _ => return None,
        };
        Some(
            key.or(current)
                .map_or(Event::Show(Sheet::Items), Event::Select),
        )
    }

    fn filter_press(&self, group: Group, press: PadPress) -> Option<Event> {
        use PadButton::*;
        use PadPress::*;
        let index = self
            .groups
            .iter()
            .position(|&(g, _)| g == group)
            .unwrap_or(0);
        Some(match press {
            Navigate(Accept) => Event::Apply(self.groups[index].0),
            Navigate(Back) => Event::Show(Sheet::Items),
            FaceTop => Event::Layout,
            FaceLeft => Event::Apply(Group::All),
            Navigate(direction) => {
                let at = step(index, direction, 2, 0..self.groups.len());
                Event::Show(Sheet::Filter(self.groups[at].0))
            }
            _ => return None,
        })
    }
}

fn step(index: usize, direction: PadButton, cols: usize, page: std::ops::Range<usize>) -> usize {
    use PadButton::*;
    let next = match direction {
        Up => index.checked_sub(cols),
        Down => Some(index + cols),
        Left if !index.is_multiple_of(cols) => Some(index - 1),
        Right if !(index + 1).is_multiple_of(cols) => Some(index + 1),
        _ => None,
    };
    next.filter(|i| page.contains(i)).unwrap_or(index)
}

fn game_owns_view(actions: &BagActions<'_>) -> bool {
    actions.modal() || actions.disenchant_open() || actions.trash_active() || actions.carrying()
}

struct Choice {
    label: &'static str,
    message: Option<Message>,
}

fn options(browser: &Browser, actions: &BagActions<'_>, entry: Option<&Entry<'_>>) -> Vec<Choice> {
    let item = entry.and_then(|e| Item::parse(e.item));
    let mut choices = vec![
        Choice {
            label: "Inspect",
            message: entry.map(|e| Event::Show(Sheet::Inspect(e.selection())).into()),
        },
        Choice {
            label: "Filter",
            message: Some(Event::Show(Sheet::Filter(browser.filter)).into()),
        },
        Choice {
            label: "Move",
            message: item.and_then(|item| actions.command(Action::Pick(item))),
        },
        Choice {
            label: "More",
            message: item.and_then(|item| actions.command(Action::More(item))),
        },
        Choice {
            label: "Sort",
            message: actions.command(Action::Sort),
        },
        Choice {
            label: "Trash",
            message: actions.command(Action::EnterTrash),
        },
        Choice {
            label: if browser.details {
                "Overview"
            } else {
                "Details"
            },
            message: Some(Event::Layout.into()),
        },
    ];
    if actions.doc["de"].is_object() {
        choices.push(Choice {
            label: "Disenchant",
            message: actions.command(Action::OpenDisenchant),
        });
    }
    choices
}

impl RoomState {
    pub(crate) fn space_press(&self, world: &World, press: PadPress) -> Option<Target> {
        let space = world.docs.space()?;
        if space.quest_log || space.rare {
            return None;
        }
        let spread = Spread::space(space, &world.fields);
        let index = if space.current.is_none() && matches!(press, PadPress::Navigate(_)) {
            0
        } else {
            spread.movement(press)?
        };
        space.look(index)
    }

    pub(crate) fn bag_panel(&self) -> impl PartialEq + use<> {
        (
            std::mem::discriminant(&self.bags.browse.sheet),
            self.bags.browse.details,
            self.bags.search.is_open(),
        )
    }

    pub(crate) fn bag_item_open(&self) -> bool {
        self.bags.browse.sheet.selection().is_some()
    }

    pub(crate) fn bag_slot_sync(&self, world: &World, controls: &InputControls) -> Option<Message> {
        let selected = self.bags.browse.sheet.selection()?;
        let actions = BagActions::new(&world.fields, Some(controls));
        if !world.live_bags || game_owns_view(&actions) || live_key(&actions) == Some(selected.key)
        {
            return None;
        }
        Spread::new(&self.bags, &actions).matching(selected)?;
        actions.select(selected.key.0, selected.key.1)
    }

    pub(crate) fn bag_commands(
        &self,
        world: &World,
        controls: Option<&InputControls>,
    ) -> crate::companion::Commands {
        use crate::companion::Commands;
        let actions = BagActions::new(&world.fields, controls.filter(|_| world.live_bags));
        let browser = &self.bags.browse;
        if actions.carrying() || (actions.trash_active() && !actions.modal()) {
            let trash = actions.trash_active();
            let label = if actions.slot_action().is_none() {
                ""
            } else if trash {
                "Destroy"
            } else {
                "Put down"
            };
            return Commands::new(label, "Back", "", if trash { "Suggested" } else { "" });
        }
        if self.bags.search.is_open() || game_owns_view(&actions) {
            return Commands::new("Select", "Back", "", "");
        }
        match browser.sheet {
            Sheet::Items => Commands::new(
                "Inspect",
                if browser.filter == Group::All {
                    "Home"
                } else {
                    "Back"
                },
                "Options",
                "Filter",
            ),
            Sheet::Inspect(selected) => {
                let spread = Spread::new(&self.bags, &actions);
                let current = spread.matching(selected);
                let label = current
                    .and_then(|e| actions.primary(e.item))
                    .and_then(|(right, command)| command.map(|_| right.word()))
                    .unwrap_or("");
                Commands::new(
                    label,
                    "Back",
                    if current.is_some() { "Options" } else { "" },
                    "",
                )
            }
            Sheet::Filter(_) => Commands::new(
                "Show",
                "Back",
                "Show all",
                if browser.details {
                    "Overview"
                } else {
                    "Details"
                },
            ),
            Sheet::Options { item, focus, .. } => {
                let spread = Spread::new(&self.bags, &actions);
                let entry = item.and_then(|s| spread.matching(s));
                let choices = options(browser, &actions, entry);
                let label = choices
                    .get(focus)
                    .filter(|c| c.message.is_some())
                    .map_or("", |c| c.label);
                Commands::new(label, "Back", "", "")
            }
        }
    }

    pub(crate) fn bag_press(
        &self,
        press: PadPress,
        world: &World,
        controls: Option<&InputControls>,
    ) -> Option<Message> {
        let state = &self.bags;
        let actions = BagActions::new(&world.fields, controls.filter(|_| world.live_bags));
        if state.search.is_open() || actions.disenchant_open() {
            return None;
        }
        if actions.modal() {
            return actions.dialog_press(press);
        }
        if actions.trash_active() || actions.carrying() {
            return match press {
                PadPress::Navigate(PadButton::Accept) => actions.slot_action(),
                PadPress::FaceTop if actions.trash_active() => actions.command(Action::Suggested),
                _ => {
                    let spread = Spread::slots(&actions);
                    let index = spread.movement(press)?;
                    let key = spread.entries.get(index)?.key;
                    (Some(key) != live_key(&actions))
                        .then(|| actions.select(key.0, key.1))
                        .flatten()
                }
            };
        }
        let event = match state.browse.sheet {
            Sheet::Filter(group) => Spread::new(state, &actions).filter_press(group, press)?,
            Sheet::Items => Spread::new(state, &actions).press(&state.browse, press)?,
            Sheet::Inspect(_) | Sheet::Options { .. }
                if press == PadPress::Navigate(PadButton::Back) =>
            {
                Event::Show(Sheet::Items)
            }
            Sheet::Inspect(selected) => {
                let spread = Spread::new(state, &actions);
                let entry = spread.matching(selected)?;
                match press {
                    PadPress::FaceLeft => Event::Show(Sheet::options(Some(selected), true)),
                    PadPress::Navigate(PadButton::Accept) => return actions.primary(entry.item)?.1,
                    _ => return None,
                }
            }
            Sheet::Options {
                item,
                focus,
                from_inspect,
            } => {
                let spread = Spread::new(state, &actions);
                let choices = options(
                    &state.browse,
                    &actions,
                    item.and_then(|s| spread.matching(s)),
                );
                match press {
                    PadPress::Navigate(PadButton::Accept) => {
                        return choices.get(focus)?.message.clone();
                    }
                    PadPress::Navigate(direction) => Event::Show(Sheet::Options {
                        item,
                        from_inspect,
                        focus: step(focus.min(choices.len() - 1), direction, 2, 0..choices.len()),
                    }),
                    _ => return None,
                }
            }
        };
        Some(event.into())
    }
}

impl BagState {
    pub(in crate::rooms) fn reset_selection(&mut self) {
        self.item = None;
        self.browse.cursor = None;
    }

    pub(in crate::rooms) fn leave(&mut self) {
        self.reset_selection();
        self.browse.sheet = Sheet::Items;
        self.browse.filter = Group::All;
    }

    pub(in crate::rooms) fn dismiss(&mut self) -> bool {
        if self.search.dismiss() {
            return true;
        }
        if self.browse.sheet != Sheet::Items {
            self.browse.sheet = match self.browse.sheet {
                Sheet::Options {
                    item: Some(item),
                    from_inspect: true,
                    ..
                } => Sheet::Inspect(item),
                _ => Sheet::Items,
            };
            return true;
        }
        if self.browse.filter != Group::All {
            self.browse.filter = Group::All;
            return true;
        }
        self.item.take().is_some()
    }

    pub(in crate::rooms) fn update_browse(
        &mut self,
        event: Event,
        world: &World,
        controls: Option<&InputControls>,
    ) -> Task<Message> {
        let actions = BagActions::new(&world.fields, controls.filter(|_| world.live_bags));
        if game_owns_view(&actions) {
            return Task::none();
        }
        self.search.dismiss();
        match event {
            Event::Select(key) => self.browse.cursor = Some(key),
            Event::Show(Sheet::Items) => {
                if self.browse.sheet != Sheet::Items {
                    self.dismiss();
                }
            }
            Event::Show(sheet @ Sheet::Filter(_)) => self.browse.sheet = sheet,
            Event::Show(sheet @ (Sheet::Inspect(_) | Sheet::Options { .. })) => {
                let spread = Spread::new(self, &actions);
                let selected = sheet.selection();
                if selected != spread.selected().map(Entry::selection)
                    && selected != self.browse.sheet.selection()
                {
                    return Task::none();
                }
                self.browse.sheet = sheet;
                self.browse.cursor = selected.map(|s| s.key);
                if let Some(item) = selected.and_then(|s| spread.matching(s))
                    && live_key(&actions) != Some(item.key)
                    && let Some(select) = actions.select(item.key.0, item.key.1)
                {
                    return Task::done(select);
                }
            }
            Event::Apply(group) => {
                self.browse.filter = group;
                self.browse.cursor = Spread::new(self, &actions).selected().map(|e| e.key);
                self.browse.sheet = Sheet::Items;
            }
            Event::Layout => {
                self.browse.details = !self.browse.details;
                self.browse.sheet = Sheet::Items;
            }
        }
        Task::none()
    }
}

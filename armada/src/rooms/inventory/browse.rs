use super::*;
use crate::companion::controller::Glyphs;
use crate::input_controls::PadPress;
use crate::platform::PadButton;
use crate::world::World;
use iced::{Alignment, Task};

#[cfg(test)]
mod tests;
mod view;
pub(in crate::rooms) use view::page;

type Key = (u64, usize);
const ROWS: usize = 5;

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
    Inspect(Key),
    Options,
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
        if self.details { 2 } else { 5 }
    }
}

struct Entry<'a> {
    key: Key,
    bag: Option<&'a Value>,
    item: &'a Value,
    group: Group,
}

struct Spread<'a> {
    entries: Vec<Entry<'a>>,
    groups: Vec<(Group, usize)>,
    index: usize,
    cols: usize,
}

impl<'a> Spread<'a> {
    fn new(state: &BagState, actions: &BagActions<'a>) -> Self {
        let browser = &state.browse;
        let query = state.search.query().trim().to_lowercase();
        let cursor = match browser.sheet {
            Sheet::Inspect(key) => Some(key),
            _ => browser.cursor.or_else(|| state.selected(actions)),
        };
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
                        group,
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

    fn page(&self) -> std::ops::Range<usize> {
        let size = self.cols * ROWS;
        let start = self.index / size * size;
        start..(start + size).min(self.entries.len())
    }

    fn turn(&self, next: bool) -> Option<Key> {
        let size = self.cols * ROWS;
        let index = if next {
            if self.page().end == self.entries.len() {
                return None;
            }
            (self.index + size).min(self.entries.len() - 1)
        } else {
            self.index.checked_sub(size)?
        };
        Some(self.entries[index].key)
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
                return Some(Event::Show(current.map_or(Sheet::Items, Sheet::Inspect)));
            }
            FaceLeft => return Some(Event::Show(Sheet::Options)),
            FaceTop => return Some(Event::Show(Sheet::Filter(browser.filter))),
            TriggerLeft | TriggerRight => self.turn(press == TriggerRight),
            Navigate(direction @ (Up | Down | Left | Right)) => {
                let index = step(self.index, direction, self.cols, self.page());
                self.entries.get(index).map(|e| e.key)
            }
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

impl RoomState {
    pub(crate) fn bag_panel(&self) -> impl PartialEq + use<> {
        (
            std::mem::discriminant(&self.bags.browse.sheet),
            self.bags.browse.details,
            self.bags.search.is_open(),
        )
    }

    pub(crate) fn bag_options_open(&self) -> bool {
        self.bags.browse.sheet == Sheet::Options
    }

    pub(crate) fn bag_commands(
        &self,
        world: &World,
        controls: Option<&InputControls>,
    ) -> crate::companion::Commands {
        use crate::companion::Commands;
        let actions = BagActions::new(&world.fields, controls.filter(|_| world.live_bags));
        let browser = &self.bags.browse;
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
            Sheet::Inspect(_) => Commands::new("", "Back", "Options", ""),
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
            Sheet::Options => Commands::new("Select", "Back", "", ""),
        }
    }

    pub(crate) fn bag_press(
        &mut self,
        press: PadPress,
        world: &World,
        controls: Option<&InputControls>,
    ) -> Option<Message> {
        let state = &self.bags;
        let actions = BagActions::new(&world.fields, controls.filter(|_| world.live_bags));
        if state.search.is_open() || game_owns_view(&actions) {
            return None;
        }
        let event = match state.browse.sheet {
            Sheet::Filter(group) => Spread::new(state, &actions).filter_press(group, press)?,
            Sheet::Items => Spread::new(state, &actions).press(&state.browse, press)?,
            Sheet::Inspect(_) if press == PadPress::FaceLeft => Event::Show(Sheet::Options),
            Sheet::Inspect(_) | Sheet::Options if press == PadPress::Navigate(PadButton::Back) => {
                Event::Show(Sheet::Items)
            }
            _ => return None,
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
            if self.browse.sheet == Sheet::Options && self.item.is_some() {
                self.browse.cursor = self.item.take();
            }
            self.browse.sheet = Sheet::Items;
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
            Event::Show(sheet @ (Sheet::Inspect(_) | Sheet::Options)) => {
                let spread = Spread::new(self, &actions);
                let key = spread.selected().map(|entry| entry.key);
                for view in [self.browse.sheet, sheet] {
                    if let Sheet::Inspect(target) = view
                        && key != Some(target)
                    {
                        return Task::none();
                    }
                }
                self.browse.sheet = sheet;
                self.browse.cursor = key;
                if sheet == Sheet::Options {
                    self.item = key;
                }
                if let Some((bag, slot)) = key
                    && live_key(&actions) != key
                    && let Some(select) = actions.select(bag, slot)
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

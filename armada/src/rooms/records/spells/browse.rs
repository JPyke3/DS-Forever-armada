use super::*;
use PadButton::*;
use PadPress::*;

mod bindings;
mod view;

use bindings::Binding;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Filter {
    #[default]
    All,
    School(usize),
    Bound,
    Unbound,
}

#[derive(Clone, Copy, Debug, Default)]
enum Screen {
    #[default]
    Grid,
    Filters(usize),
    Inspect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Layout {
    #[default]
    Overview,
    Details,
}

impl Layout {
    fn columns(self) -> usize {
        match self {
            Self::Overview => 3,
            Self::Details => 2,
        }
    }

    fn size(self) -> usize {
        4 * self.columns()
    }

    fn step(self, index: usize, len: usize, key: PadPress) -> Option<usize> {
        let cols = self.columns();
        let size = self.size();
        let offset = index % size;
        let next = match key {
            Navigate(Left) if offset % cols > 0 => index - 1,
            Navigate(Right) if offset % cols + 1 < cols => index + 1,
            Navigate(Up) if offset >= cols => index - cols,
            Navigate(Down) if offset + cols < size => index + cols,
            TriggerLeft => index.checked_sub(size)?,
            TriggerRight if index - offset + size < len => (index + size).min(len - 1),
            _ => return None,
        };
        (next < len).then_some(next)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cursor {
    // Index in the full book, independent of the visible page or filter.
    index: usize,
    pub(super) rank: Option<u32>,
    filter: Filter,
    layout: Layout,
    screen: Screen,
}

impl State {
    pub(crate) fn panel(&self) -> impl PartialEq + use<> {
        (
            std::mem::discriminant(&self.cursor.screen),
            self.cursor.layout,
            self.cursor.filter,
        )
    }

    pub(crate) fn commands(&self, fields: &Value) -> crate::companion::Commands {
        use crate::companion::Commands;
        let room = spellbook(&fields["spellbook"], self.cursor.rank);
        let Some(browser) = Browser::new(&room, fields, self.cursor) else {
            return Commands::new("", "Home", "", "");
        };
        let c = browser.cursor;
        let bind = if browser.cards[c.index].entry.spell.is_some() {
            "Bind"
        } else {
            ""
        };
        match c.screen {
            Screen::Filters(_) => Commands::new(
                "Show",
                "Back",
                "Show all",
                if c.layout == Layout::Details {
                    "Overview"
                } else {
                    "Details"
                },
            ),
            Screen::Inspect => Commands::new("", "Back", bind, ""),
            Screen::Grid => Commands::new(
                "Inspect",
                if c.filter == Filter::All {
                    "Home"
                } else {
                    "Clear filter"
                },
                bind,
                "Filter",
            ),
        }
    }
}

impl Cursor {
    pub(super) fn follow(&mut self, room: &Room, book: &Value, selection: &Selection) {
        self.rank = selection.rank;
        self.screen = Screen::Grid;
        // Passive entries have no bindable ID. The wire cursor is local to the line.
        if let Some(line) = selection.line
            && let Some(tab) = rows(&book["lines"], 25)
                .filter(|l| !flag(&l["hide"]))
                .chain(std::iter::once(&book["pet"]))
                .position(|l| l["k"] == line)
            && let Some(section) = room.sections.get(tab)
        {
            let offset = room.sections[..tab]
                .iter()
                .map(|s| s.entries.len())
                .sum::<usize>();
            let index = selection.page * WIRE_PAGE + selection.index;
            self.index = offset + index.min(section.entries.len().saturating_sub(1));
            if selection.tabs {
                let option = room.sections[..=tab]
                    .iter()
                    .filter(|s| !s.entries.is_empty())
                    .count();
                self.screen = Screen::Filters(option);
            }
        }
    }
}

struct Card<'a> {
    school: usize,
    entry: &'a Entry,
    bindings: Vec<Binding>,
}

impl Card<'_> {
    fn matches(&self, filter: Filter) -> bool {
        match filter {
            Filter::All => true,
            Filter::School(index) => self.school == index,
            Filter::Bound => !self.bindings.is_empty(),
            Filter::Unbound => self.entry.spell.is_some() && self.bindings.is_empty(),
        }
    }
}

struct Choice<'a> {
    filter: Filter,
    name: &'a str,
    icon: Option<u32>,
    count: usize,
}

pub(super) struct Browser<'a> {
    room: &'a Room,
    fields: &'a Value,
    cursor: Cursor,
    cards: Vec<Card<'a>>,
    choices: Vec<Choice<'a>>,
    visible: Vec<usize>,
    at: usize,
}

impl<'a> Browser<'a> {
    pub(super) fn new(room: &'a Room, fields: &'a Value, mut cursor: Cursor) -> Option<Self> {
        let bindings = bindings::collect(fields);
        let mut cards = Vec::new();
        let mut choices = Vec::new();
        for (school, section) in room.sections.iter().enumerate() {
            if section.entries.is_empty() {
                continue;
            }
            choices.push(Choice {
                filter: Filter::School(school),
                name: &section.title,
                icon: section.icon,
                count: section.entries.len(),
            });
            for entry in &section.entries {
                let bindings = entry
                    .spell
                    .and_then(|s| bindings.get(&s.id))
                    .cloned()
                    .unwrap_or_default();
                cards.push(Card {
                    school,
                    entry,
                    bindings,
                });
            }
        }
        if cards.is_empty() {
            return None;
        }
        choices.insert(
            0,
            Choice {
                filter: Filter::All,
                name: tr("All spells"),
                icon: None,
                count: cards.len(),
            },
        );
        for (filter, name) in [(Filter::Bound, "Bound"), (Filter::Unbound, "Unbound")] {
            let count = cards.iter().filter(|c| c.matches(filter)).count();
            if count > 0 {
                choices.push(Choice {
                    filter,
                    name: tr(name),
                    icon: None,
                    count,
                });
            }
        }
        let selected = cursor.rank.and_then(|id| {
            cards
                .iter()
                .position(|c| c.entry.spell.is_some_and(|s| s.id == id))
        });
        cursor.index = selected.unwrap_or(cursor.index).min(cards.len() - 1);
        if !cards[cursor.index].matches(cursor.filter) {
            cursor.filter = Filter::All;
        }
        if let Screen::Filters(index) = &mut cursor.screen {
            *index = (*index).min(choices.len() - 1);
        }
        let visible: Vec<_> = (0..cards.len())
            .filter(|&i| cards[i].matches(cursor.filter))
            .collect();
        let at = visible.iter().position(|&i| i == cursor.index)?;
        cursor.rank = cards[cursor.index].entry.spell.map(|s| s.id);
        Some(Self {
            room,
            fields,
            cursor,
            cards,
            choices,
            visible,
            at,
        })
    }

    fn choose(&self, index: usize, screen: Screen) -> Msg {
        select(Cursor {
            index,
            rank: self.cards[index].entry.spell.map(|s| s.id),
            screen,
            ..self.cursor
        })
    }

    fn apply(&self, filter: Filter) -> Option<Msg> {
        let index = if self.cards[self.cursor.index].matches(filter) {
            self.cursor.index
        } else {
            self.cards.iter().position(|c| c.matches(filter))?
        };
        Some(select(Cursor {
            index,
            filter,
            rank: self.cards[index].entry.spell.map(|s| s.id),
            screen: Screen::Grid,
            ..self.cursor
        }))
    }

    fn rank(&self, direction: isize) -> Option<Msg> {
        let spell = self.cards[self.cursor.index].entry.spell?;
        let items = &self.fields["spellbook"]["items"];
        let entry = rows(items, 400).find(|e| Spell::from_entry(e, false) == Some(spell))?;
        let mut ranks: Vec<_> = rows(items, 400)
            .filter(|e| e["ln"] == entry["ln"] && e["n"] == entry["n"])
            .filter_map(|e| Some((count(&e["sl"])?, Spell::from_entry(e, false)?)))
            .collect();
        ranks.sort_by_key(|r| r.0);
        let i = ranks.iter().position(|r| r.1 == spell)?;
        let id = ranks.get(i.checked_add_signed(direction)?)?.1.id;
        Some(select(Cursor {
            rank: Some(id),
            ..self.cursor
        }))
    }

    pub(super) fn press(&self, key: PadPress) -> Option<Msg> {
        let mut c = self.cursor;
        match (c.screen, key) {
            (Screen::Filters(i), Navigate(Accept)) => return self.apply(self.choices[i].filter),
            (Screen::Filters(_), FaceLeft) => return self.apply(Filter::All),
            (Screen::Filters(_), FaceTop) => {
                c.layout = match c.layout {
                    Layout::Overview => Layout::Details,
                    Layout::Details => Layout::Overview,
                };
                c.screen = Screen::Grid;
            }
            (Screen::Filters(_) | Screen::Inspect, Navigate(Back)) => c.screen = Screen::Grid,
            (Screen::Filters(i), _) => {
                c.screen = Screen::Filters(Layout::Details.step(i, self.choices.len(), key)?);
            }
            (_, FaceLeft | Select) => {
                return Some(Msg::Spell(SpellAction::Start(
                    self.cards[c.index].entry.spell?,
                )));
            }
            (Screen::Inspect, Navigate(Left)) => return self.rank(-1),
            (Screen::Inspect, Navigate(Right)) => return self.rank(1),
            (Screen::Inspect, _) => return None,
            (Screen::Grid, Navigate(Accept)) => c.screen = Screen::Inspect,
            (Screen::Grid, Navigate(Back)) if c.filter != Filter::All => {
                return self.apply(Filter::All);
            }
            (Screen::Grid, FaceTop) => {
                c.screen = Screen::Filters(self.choices.iter().position(|f| f.filter == c.filter)?)
            }
            (Screen::Grid, _) => {
                let at = c.layout.step(self.at, self.visible.len(), key)?;
                return Some(self.choose(self.visible[at], Screen::Grid));
            }
        }
        Some(select(c))
    }
}

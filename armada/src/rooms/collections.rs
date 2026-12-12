use super::*;
use crate::input_controls::{
    InputControls, PadPress,
    book::{
        Page,
        collections::{Action, Target},
    },
};
use crate::keyboard::{self, Board};
use crate::platform::{PadButton, touch::TouchKey};
use crate::world::{Collections, Heirloom, LookCategory, Mount, Pet, Toy};
use iced::widget::{column, text_input};
use std::time::{Duration, Instant, SystemTime};

const PAGE_SIZE: usize = 7;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    Mounts,
    Pets,
    Toys,
    Heirlooms,
    Appearances,
}

impl Tab {
    fn title(self, data: &Collections) -> &str {
        let (word, fallback) = match self {
            Self::Mounts => ("MOUNTS", "Mounts"),
            Self::Pets => ("PETS", "Pets"),
            Self::Toys => ("TOY_BOX", "Toys"),
            Self::Heirlooms => ("HEIRLOOMS", "Heirlooms"),
            Self::Appearances => ("WARDROBE", "Appearances"),
        };
        data.words
            .as_ref()
            .and_then(|w| w.get(word))
            .map_or(tr(fallback), String::as_str)
    }

    fn favorites(self) -> bool {
        matches!(self, Self::Mounts | Self::Pets | Self::Toys)
    }
}

fn pages(data: &Collections) -> Vec<Tab> {
    use Tab::*;
    let mut pages = vec![Mounts, Pets, Toys];
    if data.heirlooms.as_ref().is_some_and(|h| h.available) {
        pages.push(Heirlooms);
    }
    pages.push(Appearances);
    pages
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Item(Target),
    Heirloom(i64),
    Appearance(i64),
}

#[derive(Clone, Copy)]
enum Item<'a> {
    Mount(&'a Mount),
    Pet(&'a Pet),
    Toy(&'a Toy),
    Heirloom(&'a Heirloom),
    Appearance(&'a LookCategory),
}

impl Item<'_> {
    fn key(&self) -> Key {
        match self {
            Self::Mount(m) => Key::Item(Target::Mount(m.id)),
            Self::Pet(p) => Key::Item(Target::Pet(p.guid.clone())),
            Self::Toy(t) => Key::Item(Target::Toy(t.id)),
            Self::Heirloom(h) => Key::Heirloom(h.id),
            Self::Appearance(a) => Key::Appearance(a.category),
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Mount(m) => &m.name,
            Self::Pet(p) => &p.name,
            Self::Toy(t) => &t.name,
            Self::Heirloom(h) => &h.name,
            Self::Appearance(a) => &a.name,
        }
    }

    fn favorite(&self) -> bool {
        match self {
            Self::Mount(m) => m.favourite,
            Self::Pet(p) => p.favourite,
            Self::Toy(t) => t.favourite,
            _ => false,
        }
    }

    fn icon(&self, art: &Art) -> Option<Handle> {
        let id = match self {
            Self::Mount(m) => m.icon,
            Self::Pet(p) => p.icon,
            Self::Toy(t) => t.icon,
            Self::Heirloom(h) => h.icon,
            Self::Appearance(_) => None,
        };
        art.icon(id.and_then(|v| v.try_into().ok()))
    }

    fn details(&self, data: &Collections, art: &Art) -> Pane<'static> {
        let mut copy = column![
            row![]
                .push_maybe(self.icon(art).map(|h| image_at(h, 42)))
                .push(
                    text(self.name().to_owned())
                        .size(21)
                        .font(SERIF)
                        .color(GOLD)
                )
                .spacing(9)
        ]
        .spacing(7);
        if let Key::Item(target) = self.key() {
            if target.active(data) {
                copy = copy.push(text("Active").color(GOLD));
            }
            if let Some(why) = target.refusal(data) {
                copy = copy.push(note(why));
            }
        }
        let (description, source) = match self {
            Self::Mount(m) => (&m.description, &m.source),
            Self::Pet(p) => {
                copy = copy.push(note(joined([
                    format!("Level {}", p.level),
                    p.species.clone().unwrap_or_default(),
                ])));
                if !data.pet_state.as_ref().is_some_and(|ps| ps.unlocked) {
                    copy = copy.push(note("Pet Journal locked."));
                }
                (&p.description, &p.source)
            }
            Self::Toy(t) => {
                copy = copy.push(note(if t.have { "Collected" } else { "Not collected" }));
                for line in &t.tips {
                    copy = copy.push(text(line.clone()).size(15));
                }
                return copy.into();
            }
            Self::Heirloom(h) => {
                copy = copy.push(note(if h.have { "Collected" } else { "Not collected" }));
                (&None, &h.source)
            }
            Self::Appearance(a) => {
                copy = copy.push(note(format!(
                    "Showing {} of {} collected",
                    a.looks.len(),
                    a.collected
                )));
                for group in a.looks.chunks(4) {
                    let mut line = row![].spacing(6);
                    for (id, icon) in group {
                        let worn = a.worn.contains(id);
                        let tile = column![]
                            .push_maybe(art.icon((*icon).try_into().ok()).map(|h| image_at(h, 36)))
                            .push(
                                text(if worn {
                                    "Worn".into()
                                } else {
                                    format!("#{id}")
                                })
                                .size(13)
                                .color(if worn {
                                    GOLD
                                } else {
                                    MUTED
                                }),
                            );
                        line = line.push(container(tile).width(Fill));
                    }
                    copy = copy.push(line);
                }
                return copy.into();
            }
        };
        copy.push_maybe(description.as_ref().map(|d| text(d.clone()).size(16)))
            .push_maybe(source.as_ref().map(note))
            .into()
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Event {
    Tab(Tab),
    Query(String),
    Favorites,
    Select(Key),
    Keyboard,
    Key(keyboard::Message),
    Run {
        action: Action,
        capture: SystemTime,
        revision: u64,
    },
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Search,
    Favorites,
    #[default]
    List,
    Button(usize),
}

#[derive(Default)]
pub(crate) struct State {
    tab: Tab,
    queries: [String; 5],
    favorites: [bool; 5],
    cursor: Option<Key>,
    focus: Focus,
    keyboard: Option<Board>,
    pick_after: Option<Instant>,
}

impl State {
    fn items<'a>(&self, data: &'a Collections) -> Vec<Item<'a>> {
        let mut items: Vec<_> = match self.tab {
            Tab::Mounts => data.mounts.iter().flatten().map(Item::Mount).collect(),
            Tab::Pets => data.pets.iter().flatten().map(Item::Pet).collect(),
            Tab::Toys => data
                .toys
                .iter()
                .flat_map(|t| &t.list)
                .map(Item::Toy)
                .collect(),
            Tab::Heirlooms => data
                .heirlooms
                .iter()
                .flat_map(|h| &h.list)
                .map(Item::Heirloom)
                .collect(),
            Tab::Appearances => data.looks.iter().flatten().map(Item::Appearance).collect(),
        };
        let q = self.queries[self.tab as usize].trim().to_lowercase();
        let favorites = self.favorites[self.tab as usize];
        items.retain(|item| {
            if favorites && !item.favorite() {
                return false;
            }
            let matches = |name: &str| name.to_lowercase().contains(&q);
            q.is_empty()
                || matches(item.name())
                || matches!(item, Item::Pet(p) if p.species.as_deref().is_some_and(matches))
        });
        items
    }

    fn index(&self, items: &[Item]) -> Option<usize> {
        let key = self.cursor.as_ref()?;
        items.iter().position(|item| *key == item.key())
    }

    fn buttons(&self, data: &Collections, item: Option<Item>) -> Vec<(&'static str, Action)> {
        let mut actions = Vec::new();
        if let Some(item) = item
            && let Key::Item(target) = item.key()
        {
            let label = if matches!(target, Target::Toy(_)) {
                "Use"
            } else if target.active(data) {
                "Dismiss"
            } else {
                "Summon"
            };
            actions.push((label, Action::Activate(target.clone())));
            actions.push((
                if item.favorite() {
                    "Unfavorite"
                } else {
                    "Favorite"
                },
                Action::Favorite(target),
            ));
        }
        match self.tab {
            Tab::Mounts => actions.push(("Random favorite mount", Action::RandomMount)),
            Tab::Pets => actions.push(("Random favorite pet", Action::RandomPet)),
            _ => {}
        }
        actions.push(("Game window", Action::Window));
        actions
    }

    fn select(&mut self, key: Option<Key>) {
        self.cursor = key;
        self.pick_after = Some(Instant::now() + Duration::from_millis(250));
    }

    pub(crate) fn back(&mut self) -> bool {
        if self.dismiss_keyboard() {
            return true;
        }
        std::mem::take(&mut self.focus) != Focus::List
    }

    fn dismiss_keyboard(&mut self) -> bool {
        self.keyboard.take().is_some()
    }

    pub(crate) fn update(
        &mut self,
        event: Event,
        data: &Collections,
        controls: Option<&mut InputControls>,
    ) {
        let tab = self.tab as usize;
        match event {
            Event::Tab(page) => {
                self.tab = page;
                self.keyboard = None;
                self.focus = Focus::List;
            }
            Event::Query(q) => self.queries[tab] = q,
            Event::Favorites => self.favorites[tab] = !self.favorites[tab],
            Event::Select(key) => {
                if self.items(data).iter().any(|item| item.key() == key) {
                    self.select(Some(key));
                    self.focus = Focus::List;
                }
                return;
            }
            Event::Keyboard => {
                if !self.dismiss_keyboard() {
                    self.keyboard = Some(Board::chat());
                }
                return;
            }
            Event::Key(keyboard::Message::Close) => {
                self.dismiss_keyboard();
                return;
            }
            Event::Key(key) => match self.keyboard.as_mut().and_then(|board| board.key(key)) {
                Some(TouchKey::Character(ch)) => self.queries[tab].push(ch),
                Some(TouchKey::Backspace) => {
                    self.queries[tab].pop();
                }
                _ => return,
            },
            Event::Run {
                action,
                capture,
                revision,
            } => {
                let items = self.items(data);
                let item = self.index(&items).map(|i| items[i]);
                if data.revision == revision
                    && self.buttons(data, item).iter().any(|(_, op)| *op == action)
                    && let Some(c) = controls
                {
                    c.collection_action(data, capture, action);
                }
                return;
            }
        }
        self.select(self.items(data).first().map(Item::key));
    }

    pub(crate) fn sync(&mut self, data: &Collections, controls: Option<&mut InputControls>) {
        if self.tab == Tab::Heirlooms && !data.heirlooms.as_ref().is_some_and(|h| h.available) {
            self.update(Event::Tab(Tab::Mounts), data, None);
        }
        let items = self.items(data);
        if self.index(&items).is_none() && (self.cursor.is_some() || !items.is_empty()) {
            self.select(items.first().map(Item::key));
            self.focus = Focus::List;
        }
        if data.combat {
            // WoW disarms the selected toy on entering combat.
            self.pick_after = Some(Instant::now());
            return;
        }
        if let Some(Key::Item(target)) = &self.cursor
            && self.pick_after.is_some_and(|at| Instant::now() >= at)
            && let Some(c) = controls
            && let Some(capture) = c.book_capture(Page::Collections)
            && c.collection_action(data, capture, Action::Pick(target.clone()))
        {
            self.pick_after = None;
        }
    }

    pub(crate) fn navigate(
        &mut self,
        press: PadPress,
        data: &Collections,
        controls: Option<&mut InputControls>,
    ) {
        use PadButton::*;
        use PadPress::*;
        if let Some(board) = &mut self.keyboard {
            if press == Start {
                self.dismiss_keyboard();
            } else if let Navigate(key) = press
                && let Some(message) = board.navigate(key)
            {
                self.update(Event::Key(message), data, None);
            }
            return;
        }
        let items = self.items(data);
        let i = self.index(&items);
        let buttons = self.buttons(data, i.map(|i| items[i]));
        let last = buttons.len() - 1;
        let action = match (press, self.focus) {
            (PageLeft | PageRight, _) => {
                let pages = pages(data);
                let index = pages.iter().position(|p| *p == self.tab).unwrap_or(0);
                let step = if press == PageRight {
                    1
                } else {
                    pages.len() - 1
                };
                return self.update(Event::Tab(pages[(index + step) % pages.len()]), data, None);
            }
            (Navigate(Up | Down), Focus::List) => {
                let mut index = i.unwrap_or(0);
                if press == Navigate(Up) && index == 0 {
                    if self.tab != Tab::Appearances {
                        self.focus = Focus::Search;
                    }
                    return;
                }
                if press == Navigate(Down) {
                    index += 1;
                } else {
                    index -= 1;
                }
                if let Some(item) = items.get(index) {
                    self.select(Some(item.key()));
                }
                return;
            }
            (Navigate(Down), Focus::Search | Focus::Favorites)
            | (Navigate(Left), Focus::Button(_)) => {
                self.focus = Focus::List;
                return;
            }
            (Navigate(Left), Focus::Search) if self.tab.favorites() => {
                self.focus = Focus::Favorites;
                return;
            }
            (Navigate(Right), Focus::Favorites) => {
                self.focus = Focus::Search;
                return;
            }
            (Navigate(Right), Focus::List | Focus::Search) => {
                self.focus = Focus::Button(0);
                return;
            }
            (Navigate(Up | Down), Focus::Button(n)) => {
                self.focus = Focus::Button(if press == Navigate(Up) {
                    n.saturating_sub(1)
                } else {
                    (n + 1).min(last)
                });
                return;
            }
            (Navigate(Accept), Focus::Search) => return self.update(Event::Keyboard, data, None),
            (Navigate(Accept), Focus::Favorites) => {
                return self.update(Event::Favorites, data, None);
            }
            (Navigate(Accept), Focus::Button(n)) => buttons.get(n),
            (Navigate(Accept), Focus::List) => buttons
                .iter()
                .find(|(_, a)| matches!(a, Action::Activate(_))),
            (FaceTop, Focus::List | Focus::Button(_)) => buttons
                .iter()
                .find(|(_, a)| matches!(a, Action::Favorite(_))),
            (FaceLeft, Focus::List | Focus::Button(_)) => buttons
                .iter()
                .find(|(_, a)| matches!(a, Action::RandomPet | Action::RandomMount)),
            _ => None,
        };
        if let Some((_, action)) = action
            && let Some(c) = controls
            && let Some(capture) = c.book_capture(Page::Collections)
        {
            c.collection_action(data, capture, action.clone());
        }
    }
}

fn message(event: Event) -> Message {
    Message::Collections(event)
}

pub(super) fn view<'a>(
    data: &'a Collections,
    state: &'a State,
    art: &Art,
    controls: Option<&InputControls>,
) -> Pane<'a> {
    let tabs = tabs(
        pages(data)
            .into_iter()
            .map(|p| tab(p.title(data), p == state.tab, message(Event::Tab(p)))),
    );
    let items = state.items(data);
    let i = state.index(&items);
    let selected = i.map(|index| items[index]);
    let mut tools = row![].spacing(6).align_y(iced::Alignment::Center);
    if state.tab.favorites() {
        let favorites = state.favorites[state.tab as usize];
        tools = tools.push(press(
            action(
                text(if favorites {
                    "Favorites only"
                } else {
                    "All items"
                })
                .size(15),
                favorites || state.focus == Focus::Favorites,
            ),
            message(Event::Favorites),
        ));
    }
    if state.tab != Tab::Appearances {
        let query = &state.queries[state.tab as usize];
        let focused = state.focus == Focus::Search;
        tools = tools
            .push(
                text_input("Search", query)
                    .on_input(|q| message(Event::Query(q)))
                    .padding(7)
                    .size(16)
                    .style(move |theme, status| {
                        let mut style = text_input::default(theme, status);
                        let colors = skin::colors(theme);
                        style.background = colors.panel.into();
                        style.value = colors.text;
                        style.placeholder = colors.muted;
                        style.border.color =
                            if focused || matches!(status, text_input::Status::Focused) {
                                colors.accent
                            } else {
                                colors.edge
                            };
                        style
                    }),
            )
            .push(press(
                action(text("Keyboard").size(15), state.keyboard.is_some()),
                message(Event::Keyboard),
            ))
            .push_maybe((!query.is_empty()).then(|| {
                press(
                    action(text("Clear").size(15), false),
                    message(Event::Query(String::new())),
                )
            }));
    }
    let status = match controls {
        _ if data.version.is_none() => "Waiting for Collections data from WoW.",
        Some(c) if !c.book_status().is_empty() => c.book_status(),
        _ if data.combat => "Summon, use and favorite are unavailable in combat.",
        None => "Inspect only. Start WoW with Armada to use collection actions.",
        Some(c) if c.book_capture(Page::Collections).is_none() => {
            "Waiting for the Collections controller…"
        }
        _ if data.keys.as_ref().is_none_or(|keys| !keys.on) => {
            "WoW has no Collections controls on this display."
        }
        _ => "",
    };
    let mut page = column![
        row![heading("Collections"), note(status)]
            .spacing(12)
            .align_y(iced::Alignment::Center),
        tabs,
        tools
    ]
    .spacing(7)
    .height(Fill);
    let mut rows = column![].spacing(4);
    let first = i.unwrap_or(0) / PAGE_SIZE * PAGE_SIZE;
    for (index, item) in items.iter().enumerate().skip(first).take(PAGE_SIZE) {
        let line = row![]
            .push_maybe(item.icon(art).map(|icon| image_at(icon, 25)))
            .push(text(item.name().to_owned()).size(15).width(Fill))
            .push_maybe(
                item.favorite()
                    .then(|| text("Favorite").size(13).color(GOLD)),
            )
            .spacing(8)
            .align_y(iced::Alignment::Center);
        rows = rows.push(press(
            action(line, i == Some(index)).width(Fill),
            message(Event::Select(item.key())),
        ));
    }
    let mut footer = row![].spacing(8).align_y(iced::Alignment::Center);
    if first > 0 {
        footer = footer.push(tab(
            "‹",
            false,
            message(Event::Select(items[first - PAGE_SIZE].key())),
        ));
    }
    let count = items.len();
    let summary = if count == 0 {
        "No matching entries".into()
    } else {
        format!(
            "{}–{} of {count}",
            first + 1,
            (first + PAGE_SIZE).min(count)
        )
    };
    footer = footer.push(note(summary));
    if let Some(next) = items.get(first + PAGE_SIZE) {
        footer = footer.push(tab("›", false, message(Event::Select(next.key()))));
    }
    let list = column![pane_scroll(rows), footer].spacing(6);
    let mut details = column![].spacing(8);
    if let Some(item) = selected {
        details = details.push(item.details(data, art));
    }
    if state.tab == Tab::Toys
        && let Some(t) = &data.toys
        && t.total.is_some_and(|total| t.shown < total)
    {
        details = details.push(note(format!(
            "WoW’s toy filter shows {} of {}.",
            t.shown,
            t.total.unwrap()
        )));
    }
    if state.tab == Tab::Heirlooms && data.heirlooms.as_ref().is_some_and(|h| h.filter_on) {
        details = details.push(note("WoW’s heirloom filter is on."));
    }
    for (n, (label, op)) in state.buttons(data, selected).into_iter().enumerate() {
        let button = action(text(label).size(15), state.focus == Focus::Button(n)).width(Fill);
        let control: Pane = if let Some(c) = controls
            && c.collection_enabled(data, &op)
            && let Some(capture) = c.book_capture(Page::Collections)
        {
            press(
                button,
                message(Event::Run {
                    action: op,
                    capture,
                    revision: data.revision,
                }),
            )
        } else {
            button.into()
        };
        details = details.push(control);
    }
    page = page.push(
        row![
            panel(list).height(Fill).width(Length::FillPortion(5)),
            panel(pane_scroll(details))
                .height(Fill)
                .width(Length::FillPortion(6))
        ]
        .spacing(8)
        .height(Fill),
    );
    if let Some(board) = &state.keyboard {
        page = page.push(
            board.view("Search collections", "", keyboard::Layout::Chat, |key| {
                message(Event::Key(key))
            }),
        );
    }
    page.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::WorldLog;
    use std::io::Write;

    #[test]
    fn collections_filter_keeps_pet_identity_and_empty_search_reachable() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut records =
            include_str!("../../../.agents/skills/verify-armada/fixtures/collections.log").lines();
        writeln!(file, "{}", records.next().unwrap()).unwrap();
        let mut log = WorldLog::new(file.path().into());
        assert!(log.poll());
        let data = &log.world.docs.collections;
        let mut state = State::default();
        state.sync(data, None);
        assert_eq!(state.cursor, Some(Key::Item(Target::Mount(1))));
        state.navigate(PadPress::PageRight, data, None);
        state.update(Event::Query(" DrAGon ".into()), data, None);
        let pet = Some(Key::Item(Target::Pet("pet-2".into())));
        assert_eq!(state.cursor, pet);
        state.update(Event::Favorites, data, None);
        assert_eq!(state.cursor, pet);
        state.navigate(PadPress::PageRight, data, None);
        assert_eq!(state.cursor, Some(Key::Item(Target::Toy(44))));
        state.navigate(PadPress::PageLeft, data, None);
        assert_eq!(state.cursor, pet);
        for row in records.take(2) {
            writeln!(file, "{row}").unwrap();
        }
        assert!(log.poll());
        let data = &log.world.docs.collections;
        state.sync(data, None);
        assert!(state.cursor.is_none());
        state.navigate(PadPress::Navigate(PadButton::Up), data, None);
        state.sync(data, None);
        state.navigate(PadPress::Navigate(PadButton::Accept), data, None);
        assert!(state.back(), "dismiss the keyboard");
        assert!(state.back(), "return from Search to the list");
        assert!(!state.back(), "return Home from the list");
        state.update(Event::Query(String::new()), data, None);
        assert!(state.cursor.is_none());
        state.update(Event::Favorites, data, None);
        assert_eq!(state.cursor, Some(Key::Item(Target::Pet("pet-1".into()))));
    }
}

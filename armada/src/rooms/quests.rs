use super::*;
use crate::input_controls::{InputControls, PadPress, polestar::Command};
use crate::platform::PadButton;
use crate::world::{Polestar, Questie};
use iced::widget::column;
use iced::widget::scrollable::{Id, RelativeOffset};
use std::time::{Duration, Instant};

mod book;
mod guide;
pub(crate) use guide::mark as polestar_mark;
mod map;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Origin {
    Home,
    Guide,
    Map,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum MapAction {
    Open(Origin, bool),
    Return(Origin),
    Inline,
    Layer(crate::terrain_view::GuideLayer),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Log,
    Polestar,
    Questie,
}

impl Tab {
    fn available(docs: &Docs, enabled: bool) -> Vec<Self> {
        let mut tabs = vec![Self::Log];
        if enabled && docs.polestar.guide.as_ref().is_some_and(|g| g.have) {
            tabs.push(Self::Polestar);
        }
        if docs.questie.header.as_ref().is_some_and(|h| h.ok) {
            tabs.push(Self::Questie);
        }
        tabs
    }
}

#[derive(Default)]
pub(crate) struct State {
    tab: Tab,
    options: crate::terrain_view::GuideOptions,
    on_tabs: bool,
    selected: Option<QuestKey>,
    guide: guide::Cursor,
    session: guide::Session,
    book: book::Cursor,
    map: map::Cursor,
    renew_route: Option<Instant>,
    error: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Action {
    OpenTab(Tab),
    FocusTabs(Tab),
    Select(QuestKey),
    Move(isize),
    Book(book::Cursor),
    Guide(guide::Cursor),
    Opacity(Option<i16>),
    Map(map::Cursor),
    GuideMap(MapAction),
    Command(Command),
    Idle,
}

impl Action {
    pub(crate) fn takes_focus(&self) -> bool {
        matches!(
            self,
            Self::Select(_) | Self::Command(Command::Navigate { .. })
        )
    }
}

fn msg(action: Action) -> Message {
    Message::Quest(action)
}

fn confirm<'a>(badge: controller::Badge, label: &str, action_msg: Message) -> Pane<'a> {
    let glyph = text(badge.symbol)
        .size(16)
        .shaping(text::Shaping::Advanced)
        .color(badge.ink);
    press(
        action(
            row![glyph, text(tr(label).to_owned()).font(SERIF).size(16)].spacing(7),
            false,
        ),
        action_msg,
    )
}

fn list_scroll<'a>(content: impl Into<Pane<'a>>) -> Scrollable<'a, Message> {
    pane_scroll(content).id(Id::new("quests-list"))
}

fn details<'a>(content: impl Into<Pane<'a>>) -> Scrollable<'a, Message> {
    pane_scroll(content).id(Id::new("quests-detail"))
}

fn reveal(index: usize, len: usize) -> Task<Message> {
    Task::batch([
        scrollable::snap_to(
            Id::new("quests-list"),
            RelativeOffset {
                x: 0.,
                y: index as f32 / len.saturating_sub(1).max(1) as f32,
            },
        ),
        scrollable::snap_to(Id::new("quests-detail"), RelativeOffset::START),
    ])
}

fn moved(index: usize, delta: isize, len: usize) -> usize {
    index
        .saturating_add_signed(delta)
        .min(len.saturating_sub(1))
}

impl State {
    pub(super) fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }

    pub(crate) fn configure(&mut self, options: crate::terrain_view::GuideOptions, world: &World) {
        self.options = options;
        if !options.enabled {
            self.guide = guide::Cursor::default();
            self.renew_route = None;
        }
        self.sync(world);
    }

    pub(crate) fn sync(&mut self, world: &World) {
        if !world.in_world {
            *self = Self {
                options: self.options,
                ..Self::default()
            };
            return;
        }
        if !Tab::available(&world.docs, self.options.enabled).contains(&self.tab) {
            self.tab = Tab::Log;
            self.on_tabs = false;
            self.error = None;
        }
        if self.options.enabled {
            self.guide.sync(&world.docs.polestar);
        }
        self.book.sync(&world.docs.questie);
        if world.fields["quests"]["list"]
            .as_array()
            .is_none_or(Vec::is_empty)
        {
            self.map = map::Cursor::default();
            self.selected = None;
        }
    }

    pub(super) fn leave(&mut self) {
        self.guide.leave();
        self.map = map::Cursor::default();
        self.renew_route = None;
        self.on_tabs = false;
        self.error = None;
    }

    pub(crate) fn back_action(&self, room: &str) -> Option<Message> {
        if room == "map"
            && let Some(action) = self.guide.close_map()
        {
            return Some(msg(action));
        }
        let action = if room == "map" {
            let mut cursor = self.map;
            cursor.detail = false;
            self.map.detail.then_some(Action::Map(cursor))
        } else if self.on_tabs {
            Some(Action::OpenTab(self.tab))
        } else {
            match self.tab {
                Tab::Log => None,
                Tab::Polestar => self.guide.back().map(Action::Guide),
                Tab::Questie => self.book.back().map(Action::Book),
            }
        };
        action.map(msg)
    }

    pub(crate) fn press(&self, room: &str, world: &World, press: PadPress) -> Option<Message> {
        use PadButton::*;
        use PadPress::*;
        if room == "map" {
            if self.full_map() {
                return self.guide.map_press(press);
            }
            return self.map_press(world, press);
        }
        let along_tabs = self.on_tabs && matches!(press, Navigate(Left | Right));
        if matches!(press, PageLeft | PageRight) || along_tabs {
            let tabs = Tab::available(&world.docs, self.options.enabled);
            let index = tabs.iter().position(|tab| *tab == self.tab).unwrap_or(0);
            let next = if matches!(press, PageLeft | Navigate(Left)) {
                index.checked_sub(1)
            } else {
                Some(index + 1)
            };
            return Some(match next.and_then(|n| tabs.get(n)) {
                Some(tab) if along_tabs => msg(Action::FocusTabs(*tab)),
                Some(tab) => msg(Action::OpenTab(*tab)),
                None => Message::Journal(journal::Message::Open),
            });
        }
        let Navigate(button) = press else {
            return (self.tab == Tab::Polestar && !self.on_tabs)
                .then(|| msg(self.guide.press(&world.docs.polestar, press)));
        };
        if button == Back {
            return self.back_action(room);
        }
        if self.on_tabs {
            return Some(msg(match button {
                Down | Accept => Action::OpenTab(self.tab),
                _ => Action::Idle,
            }));
        }
        Some(msg(match self.tab {
            Tab::Log => match button {
                Up if log(&world.fields["quests"], self.selected.as_ref()).index == 0 => {
                    Action::FocusTabs(Tab::Log)
                }
                Up => Action::Move(-1),
                Down => Action::Move(1),
                _ => Action::Idle,
            },
            Tab::Polestar => self.guide.press(&world.docs.polestar, press),
            Tab::Questie => self.book.press(&world.docs.questie, button),
        }))
    }

    pub(crate) fn update(
        &mut self,
        room: &str,
        action: Action,
        world: &World,
        controls: Option<&mut InputControls>,
    ) -> Task<Message> {
        if matches!(action, Action::Idle)
            || (!self.options.enabled
                && matches!(
                    action,
                    Action::Guide(_) | Action::Opacity(_) | Action::Command(_)
                ))
        {
            return Task::none();
        }
        self.error = None;
        self.on_tabs = matches!(action, Action::FocusTabs(_));
        let doc = &world.fields["quests"];
        match action {
            Action::OpenTab(tab) | Action::FocusTabs(tab) => {
                if !Tab::available(&world.docs, self.options.enabled).contains(&tab) {
                    return Task::none();
                }
                self.tab = tab;
            }
            Action::Select(key) => {
                let log = log(doc, Some(&key));
                let Some(quest) = log.quests.get(log.index).filter(|q| key.matches(&q.key)) else {
                    return Task::none();
                };
                self.selected = Some(quest.key.clone());
                if room == "map" {
                    self.map.open();
                    return reveal(log.index, log.quests.len());
                }
                return scrollable::snap_to(Id::new("quests-detail"), RelativeOffset::START);
            }
            Action::Move(delta) => {
                let log = log(doc, self.selected.as_ref());
                let index = moved(log.index, delta, log.quests.len());
                self.selected = log.quests.get(index).map(|q| q.key.clone());
            }
            Action::Book(cursor) => self.book = cursor,
            Action::Guide(cursor) => self.guide = cursor,
            Action::Opacity(Some(value)) => {
                self.guide.opacity = Some(value);
                return Task::none();
            }
            Action::Opacity(None) => {
                let Some(command) = self.guide.opacity_command(&world.docs.polestar) else {
                    return Task::none();
                };
                return self.update(room, Action::Command(command), world, controls);
            }
            Action::Map(cursor) => self.map = cursor,
            Action::GuideMap(_) => return Task::none(),
            Action::Command(command) => {
                self.error = match controls {
                    Some(input) => self
                        .session
                        .send(input, command, &world.docs.polestar, Instant::now())
                        .err(),
                    None => Some(
                        tr("Inspect only. Start WoW with Armada to use Polestar controls.").into(),
                    ),
                };
                if self.error.is_none() {
                    match command {
                        Command::Navigate { .. } => {
                            self.renew_route = Some(Instant::now() + map::RENEW)
                        }
                        Command::Cancel => self.renew_route = None,
                        _ => {}
                    }
                }
                return Task::none();
            }
            Action::Idle => return Task::none(),
        }
        if self.full_map() {
            self.guide.reveal_map()
        } else if room == "map" || self.tab == Tab::Log {
            let log = log(doc, self.selected.as_ref());
            reveal(log.index, log.quests.len())
        } else if self.tab == Tab::Questie {
            self.book.reveal(&world.docs.questie)
        } else {
            self.guide.reveal(&world.docs.polestar)
        }
    }

    pub(super) fn view<'a>(
        &self,
        world: &World,
        art: &Art,
        glyphs: controller::Glyphs,
        map: &'a TerrainView,
    ) -> Pane<'a> {
        let doc = &world.fields["quests"];
        let mut controls = row![].spacing(5).align_y(iced::Alignment::Center);
        for item in Tab::available(&world.docs, self.options.enabled) {
            let caption = match item {
                Tab::Log => count(&doc["maxQ"]).filter(|n| *n > 0).map_or_else(
                    || tr("Quests").into(),
                    |max| format!("{} {}/{max}", tr("Quests"), rows(&doc["list"], 100).count()),
                ),
                Tab::Polestar => "Polestar".into(),
                Tab::Questie => "Questie".into(),
            };
            controls = controls.push(tab(caption, self.tab == item, msg(Action::OpenTab(item))));
        }
        let body = match self.tab {
            Tab::Log => log_view(doc, art, log(doc, self.selected.as_ref())),
            Tab::Polestar => {
                self.guide
                    .view(&world.docs.polestar, glyphs, map, self.options.inline)
            }
            Tab::Questie => self.book.view(
                &world.docs.questie,
                count(&world.fields["map"]["mapID"]),
                glyphs.badge(controller::Face::A),
            ),
        };
        column![
            controls
                .push(journal::door("Dungeon Journal"))
                .push(iced::widget::horizontal_space())
                .push(if self.on_tabs {
                    note(tr("◀ ▶  Tabs    ▼  Open"))
                        .shaping(text::Shaping::Advanced)
                        .color(GOLD)
                } else {
                    note(tr("▲  Tabs    LB / RB")).shaping(text::Shaping::Advanced)
                }),
            body,
        ]
        .push_maybe(self.error.clone().map(note))
        .spacing(6)
        .height(Fill)
        .into()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestKey {
    id: Option<u64>,
    title: String,
}

impl QuestKey {
    pub(super) fn by_id(id: u64) -> Self {
        Self {
            id: Some(id),
            title: String::new(),
        }
    }

    fn matches(&self, other: &Self) -> bool {
        self.id == other.id && (self.id.is_some() || self.title == other.title)
    }
}

struct Quest<'a> {
    key: QuestKey,
    source: &'a Value,
    zone: String,
    status: &'static str,
    tag: &'static str,
    objectives: Vec<Objective>,
}

impl Quest<'_> {
    fn title(&self) -> &str {
        if self.key.title.is_empty() {
            tr("Untitled quest")
        } else {
            &self.key.title
        }
    }
}

struct Objective {
    line: String,
    have: u64,
    need: u64,
    done: bool,
}

struct Log<'a> {
    quests: Vec<Quest<'a>>,
    index: usize,
}

fn log<'a>(doc: &'a Value, selected: Option<&QuestKey>) -> Log<'a> {
    let focus_id = count(&doc["focus"]).filter(|id| *id > 0);
    let sources: Vec<_> = rows(&doc["list"], 100).collect();
    let focused = focus_id
        .and_then(|id| {
            sources
                .iter()
                .position(|quest| count(&quest["id"]) == Some(id))
        })
        .or_else(|| sources.iter().position(|quest| flag(&quest["focus"])));
    let quests: Vec<_> = sources
        .into_iter()
        .enumerate()
        .map(|(index, quest)| {
            let id = count(&quest["id"]).filter(|id| *id > 0);
            let status = if flag(&quest["failed"]) {
                "Failed"
            } else if flag(&quest["ready"]) || flag(&quest["done"]) {
                "Ready to turn in"
            } else {
                ""
            };
            let tag = if focused == Some(index) {
                tr("Focused")
            } else if count(&quest["watch"]).is_some() {
                tr("Tracked")
            } else {
                ""
            };
            let objectives = rows(&quest["obj"], 32)
                .map(|obj| {
                    let have = count(&obj["have"]);
                    let need = count(&obj["need"]).unwrap_or(0);
                    let title = word(&obj["t"]);
                    let progress = have.filter(|_| need > 0).map(|n| format!("{n}/{need}"));
                    let line = match progress {
                        Some(progress) if !title.contains(&progress) => joined([title, progress]),
                        _ => title,
                    };
                    Objective {
                        line: or(line, || tr("Objective").into()),
                        have: have.unwrap_or(0),
                        need,
                        done: flag(&obj["f"]),
                    }
                })
                .collect();
            Quest {
                key: QuestKey {
                    id,
                    title: word(&quest["title"]),
                },
                source: quest,
                zone: word(&quest["zone"]),
                status,
                tag,
                objectives,
            }
        })
        .collect();
    let selected_index = selected
        .and_then(|key| quests.iter().position(|quest| key.matches(&quest.key)))
        .or(focused)
        .unwrap_or(0);
    Log {
        quests,
        index: selected_index,
    }
}

pub(super) fn linked_log<'a>(doc: &Value, art: &Art, key: &QuestKey) -> Pane<'a> {
    let entries = log(doc, Some(key));
    if !entries
        .quests
        .get(entries.index)
        .is_some_and(|q| key.matches(&q.key))
    {
        return note(tr("This quest is no longer in your log.")).into();
    }
    log_view(doc, art, entries).map(|message| match message {
        Message::Quest(Action::Select(next)) => {
            Message::Journal(journal::Message::Section(journal::Section::Log(next)))
        }
        other => other,
    })
}

fn log_view<'a>(doc: &Value, art: &Art, log: Log<'_>) -> Pane<'a> {
    let Log {
        quests,
        index: selected_index,
    } = log;
    let Some(selected) = quests.get(selected_index) else {
        return surface(
            note(if doc["list"].is_array() {
                tr("Your quest log is empty.")
            } else {
                tr("Waiting for quests")
            }),
            Surface::List,
        )
        .into();
    };

    let mut list = column![].spacing(5);
    let mut previous_zone = "";
    for (index, quest) in quests.iter().enumerate() {
        if !quest.zone.is_empty() && quest.zone != previous_zone {
            list = list.push(note(quest.zone.clone()));
        }
        previous_zone = &quest.zone;
        let mut face = column![
            heading(quest.title())
                .size(21)
                .color(color(quest_color(quest.source, doc)))
        ]
        .spacing(4)
        .width(Fill);
        let pending: Vec<_> = quest.objectives.iter().filter(|obj| !obj.done).collect();
        let summary = if !quest.status.is_empty() {
            tr(quest.status).into()
        } else {
            match pending.as_slice() {
                [] => word(&quest.source["wp"]),
                [one] => one.line.clone(),
                [one, rest @ ..] => tr_format(
                    "{objective}  +{count} more",
                    &[("objective", &one.line), ("count", &rest.len())],
                ),
            }
        };
        add_text(&mut face, joined([summary, quest.tag.into()]), MUTED);
        if !quest.objectives.is_empty() {
            let have: u64 = quest
                .objectives
                .iter()
                .map(|obj| {
                    if obj.need > 0 {
                        obj.have.min(obj.need)
                    } else {
                        u64::from(obj.done)
                    }
                })
                .sum();
            let need: u64 = quest.objectives.iter().map(|obj| obj.need.max(1)).sum();
            face = face.push(
                progress_bar(0.0..=1.0, (have as f64 / need as f64) as f32)
                    .height(4)
                    .style(|_| progress_bar::Style {
                        background: skin::INK.into(),
                        bar: GOLD.into(),
                        border: iced::Border::default(),
                    }),
            );
        }
        list = list.push(press(
            action(
                row![heading("!").size(24), face]
                    .spacing(10)
                    .align_y(iced::Alignment::Center),
                index == selected_index,
            )
            .width(Fill),
            msg(Action::Select(quest.key.clone())),
        ));
    }
    let detail = quest_detail(selected, doc, art);
    row![
        surface_art(list_scroll(list), Surface::List, art.kit("pane_left"))
            .width(Length::FillPortion(7)),
        surface_art(details(detail), Surface::Detail, art.kit("pane_right"))
            .width(Length::FillPortion(5))
    ]
    .spacing(8)
    .height(Fill)
    .into()
}

fn quest_detail<'a>(quest: &Quest<'_>, doc: &Value, art: &Art) -> Column<'a, Message> {
    let mut detail =
        column![heading(quest.title()).color(color(quest_color(quest.source, doc)))].spacing(9);
    add_text(
        &mut detail,
        joined([
            count(&quest.source["lv"])
                .filter(|n| *n > 0)
                .map(|n| tr_format("Level {level}", &[("level", &n)]))
                .unwrap_or_default(),
            quest.zone.clone(),
            quest.tag.into(),
        ]),
        MUTED,
    );
    add_text(
        &mut detail,
        tr(quest.status),
        if flag(&quest.source["failed"]) {
            color("#ff8273")
        } else {
            color("#8bd278")
        },
    );
    let waypoint = word(&quest.source["wp"]);
    if !waypoint.is_empty() {
        detail =
            detail.push(text(tr_format("Next: {waypoint}", &[("waypoint", &waypoint)])).color(INK));
    }
    if !quest.objectives.is_empty() {
        detail = detail.push(heading(tr("Objectives")).size(16));
        for objective in &quest.objectives {
            let (mark, tint) = if objective.done {
                ("✓", color("#8bd278"))
            } else {
                ("•", INK)
            };
            detail = detail.push(
                text(format!("{mark} {}", objective.line))
                    .shaping(text::Shaping::Advanced)
                    .color(tint),
            );
        }
    }
    if let Some(rewards) = quest_rewards(&quest.source["rw"], art) {
        detail = detail.push(panel(rewards).style(|theme| Surface::Paper.style(theme)));
    }
    let description = clean(&quest.source["desc"], 4000, false);
    if !description.is_empty() {
        detail = detail.push(panel(
            column![
                heading(tr("Description")).size(16),
                text(description).color(INK)
            ]
            .spacing(6),
        ));
    }
    detail
}

fn quest_rewards<'a>(rewards: &Value, art: &Art) -> Option<Column<'a, Message>> {
    let mut paper = column![heading(tr("Rewards")).size(21).color(PAPER_INK)].spacing(6);
    let mut has_rewards = false;
    for (key, name, limit) in [
        ("ch", tr("Choose one"), 10),
        (
            "it",
            if rewards["ch"]
                .as_array()
                .is_some_and(|choices| !choices.is_empty())
            {
                tr("You will also receive")
            } else {
                tr("You will receive")
            },
            10,
        ),
        ("sp", tr("You will learn"), 4),
    ] {
        let mut header = false;
        for reward in rows(&rewards[key], limit) {
            let mut title = word(&reward["n"]);
            if title.is_empty() {
                if key == "sp" || icon_id(&reward["id"]).is_none() {
                    continue;
                }
                title = "…".into();
            }
            if !header {
                paper = paper.push(note(name).color(PAPER_INK));
                header = true;
                has_rewards = true;
            }
            let tint = if reward["u"].as_bool() == Some(false) {
                title.push_str(tr(" · Unusable"));
                color("#ff8273")
            } else {
                let colors = [
                    "#aaa59f", "#fff4dc", "#86e25e", "#81bbff", "#d096fa", "#ffb653", "#ead4aa",
                    "#9fe1f1",
                ];
                color(colors[number(&reward["q"], 0, 7).unwrap_or(1) as usize])
            };
            let mut reward_row = row![].spacing(7).align_y(iced::Alignment::Center);
            if let Some(icon) = art.icon(icon_id(&reward["ic"])) {
                reward_row = reward_row.push(image_at(icon, 32));
            }
            reward_row = reward_row.push(text(title).color(tint));
            if let Some(quantity) = count(&reward["c"]).filter(|n| *n > 1) {
                reward_row = reward_row.push(note(format!("×{quantity}")));
            }
            paper = paper.push(panel(reward_row).padding([5, 8]));
        }
    }
    let amount = |key, name| {
        count(&rewards[key])
            .filter(|n| *n > 0)
            .map(|n| format!("{name} {n}"))
            .unwrap_or_default()
    };
    let summary = joined([
        amount("xp", tr("Experience")),
        coin_text(count(&rewards["m"]).unwrap_or(0)),
        amount("hon", tr("Honor")),
    ]);
    has_rewards |= !summary.is_empty();
    add_text(&mut paper, summary, PAPER_INK);
    has_rewards.then_some(paper)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::WorldLog;
    use PadButton::*;
    use PadPress::Navigate;
    use serde_json::json;
    use std::io::Write;

    fn replay(docs: &[Value]) -> World {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut log = WorldLog::new(file.path().into());
        for (i, doc) in [
            json!({"type":"hello"}),
            json!({"type":"full","player":{"name":"Scout"}}),
        ]
        .iter()
        .chain(docs)
        .enumerate()
        {
            writeln!(file, "[N][Lua] WCB1|{}|1/1|{}", i + 1, doc).unwrap();
        }
        assert!(log.poll() && log.world.in_world);
        log.world
    }

    fn drive(state: &mut State, world: &World, room: &str, keys: &[PadButton]) {
        for &key in keys {
            let Some(Message::Quest(action)) = state.press(room, world, Navigate(key)) else {
                panic!("unexpected room exit on {key:?}");
            };
            let _ = state.update(room, action, world, None);
        }
    }

    #[test]
    fn map_detail_follows_the_list_even_after_returning_to_the_map() {
        let mut world = replay(&[]);
        world.fields["quests"] = json!({"list":[{"id":101},{"id":102,"ready":true}]});
        world.fields["map"] = json!({"mapID":47,"quests":[
            {"questID":101,"x":0.35,"y":0.45},
            {"questID":102,"done":true,"x":0.1,"y":0.9,"tx":0.6,"ty":0.7}
        ]});
        let mut state = State::default();
        drive(&mut state, &world, "map", &[Right, Accept, Down]);
        assert!(state.map.detail);
        let route = |state: &State| match state.press("map", &world, Navigate(Accept)) {
            Some(Message::Quest(Action::Command(command))) => command,
            other => panic!("expected a route, got {other:?}"),
        };
        assert_eq!(
            route(&state),
            Command::Navigate {
                map: 47,
                x: 0.6,
                y: 0.7
            }
        );
        drive(&mut state, &world, "map", &[Left, Right, Up]);
        assert_eq!(
            route(&state),
            Command::Navigate {
                map: 47,
                x: 0.35,
                y: 0.45
            }
        );
        drive(&mut state, &world, "map", &[Back, Down]);
        assert!(!state.map.detail);
        assert_eq!(state.selected.as_ref().unwrap().id, Some(102));
        assert!(state.back_action("map").is_none());
        let _ = state.update(
            "map",
            Action::Select(QuestKey {
                id: Some(999),
                title: String::new(),
            }),
            &world,
            None,
        );
        assert!(!state.map.detail);
    }

    #[test]
    fn expanded_guide_map_backs_out_of_layers_to_its_origin() {
        let world = replay(&[json!({"type":"pguide","have":true,"gs":450,"n":3,"s":2})]);
        for origin in [Origin::Guide, Origin::Home, Origin::Map] {
            let mut state = State::default();
            state.open_polestar(&world.docs.polestar);
            assert!(state.inline_map());
            state.expand(origin, false);
            assert!(state.full_map() && !state.inline_map());
            drive(&mut state, &world, "map", &[Accept, Down]);
            assert!(matches!(
                state.press("map", &world, Navigate(Accept)),
                Some(Message::Quest(Action::GuideMap(MapAction::Layer(
                    crate::terrain_view::GuideLayer::Areas
                ))))
            ));
            drive(&mut state, &world, "map", &[Back]);
            assert!(
                matches!(state.back_action("map"),Some(Message::Quest(Action::GuideMap(MapAction::Return(o)))) if o==origin)
            );
            state.collapse();
            assert!(state.inline_map());
        }
    }

    #[test]
    fn companion_renews_only_a_supported_enabled_connection() {
        let world = replay(&[json!({"type":"pguide","have":true,"comp":true,"attached":true})]);
        let ps = &world.docs.polestar;
        let now = Instant::now();
        let mut session = guide::Session::default();
        assert_eq!(
            session.companion(true, ps, now),
            Some(Command::Companion(true))
        );
        session.heartbeat = Some(now + Duration::from_secs(20));
        assert_eq!(session.companion(true, ps, now), None);
        assert_eq!(
            session.companion(false, ps, now),
            Some(Command::Companion(false))
        );
        let off = replay(&[json!({"type":"pguide","have":true,"comp":false})]);
        assert_eq!(session.companion(false, &off.docs.polestar, now), None);
        assert_eq!(
            session.companion(true, &off.docs.polestar, now),
            Some(Command::Companion(true))
        );
        let old = replay(&[json!({"type":"pguide","have":true})]);
        assert_eq!(session.companion(true, &old.docs.polestar, now), None);
    }

    #[test]
    fn disabling_polestar_drops_its_tab_but_keeps_questie_and_manual_selection() {
        let mut world = replay(&[
            json!({"type":"pguide","have":true,"gs":489,"s":1,"n":2}),
            json!({"type":"qie","ok":true,"set":4}),
        ]);
        let mut state = State::default();
        state.open_polestar(&world.docs.polestar);
        world.fields["quests"] = json!({"list":[{"id":42,"title":"Keep this quest"}]});
        state.selected = Some(QuestKey::by_id(42));
        state.renew_route = Some(Instant::now());
        let mut options = state.options;
        options.enabled = false;
        state.configure(options, &world);
        assert_eq!(state.tab, Tab::Log);
        assert!(state.renew_route.is_none());
        assert_eq!(state.selected.as_ref().unwrap().id, Some(42));
        assert_eq!(Tab::available(&world.docs, false), [Tab::Log, Tab::Questie]);
        let _ = state.update("quests", Action::OpenTab(Tab::Polestar), &world, None);
        assert_eq!(state.tab, Tab::Log);
        state.configure(Default::default(), &world);
        drive(&mut state, &world, "quests", &[Up, Right, Down]);
        assert_eq!(state.tab, Tab::Polestar);
    }

    #[test]
    fn guide_follows_live_steps_but_keeps_manual_previews_and_the_reopened_tab() {
        let mut world = replay(&[
            json!({"type":"pguide","have":true,"ta":1,"gs":489,"n":20,"s":9,"tabs":[{"s":489},{"s":893}]}),
            json!({"type":"qie","ok":true,"set":4}),
        ]);
        let mut state = State::default();
        state.sync(&world);
        drive(&mut state, &world, "quests", &[Up, Right, Down]);
        assert_eq!(state.tab, Tab::Polestar);
        assert!(matches!(
            state.press("quests", &world, PadPress::TriggerLeft),
            Some(Message::Quest(Action::Command(Command::Previous {
                stamp: 489
            })))
        ));
        world.docs.polestar.guide.as_mut().unwrap().shown = Some(10);
        state.sync(&world);
        let Some(Message::Quest(action)) = state.press("quests", &world, PadPress::FaceLeft) else {
            panic!()
        };
        let _ = state.update("quests", action, &world, None);
        drive(&mut state, &world, "quests", &[Down]);
        world.docs.polestar.guide.as_mut().unwrap().shown = Some(12);
        state.sync(&world);
        assert!(matches!(
            state.press("quests", &world, Navigate(Accept)),
            Some(Message::Quest(Action::Command(Command::Step {
                stamp: 489,
                step: 11
            })))
        ));
        drive(&mut state, &world, "quests", &[Back]);
        assert!(state.back_action("quests").is_none());
        state.leave();
        state.sync(&world);
        assert_eq!(state.tab, Tab::Polestar);
        assert!(matches!(
            state.press("quests", &world, PadPress::PageRight),
            Some(Message::Quest(Action::OpenTab(Tab::Questie)))
        ));
        drive(&mut state, &world, "quests", &[Up, Right, Down]);
        assert_eq!(state.tab, Tab::Questie);
        assert!(matches!(
            state.press("quests", &world, PadPress::PageRight),
            Some(Message::Journal(journal::Message::Open))
        ));
        world.docs.questie.header = None;
        state.sync(&world);
        assert_eq!(state.tab, Tab::Log);
        world.docs.polestar.guide = None;
        assert_eq!(
            Tab::available(&world.docs, state.options.enabled),
            [Tab::Log]
        );
    }

    #[test]
    fn goal_ids_survive_folding_and_inspection_never_claims_success() {
        let world = replay(&[
            json!({"type":"pguide","have":true,"gs":489,"n":20,"s":9}),
            json!({"type":"pgstep","gs":489,"i":9,"cur":7,"g":[
                {"g":2,"s":"done","tk":true},{"g":7,"s":"active","tk":true}
            ]}),
        ]);
        let mut state = State::default();
        state.open_polestar(&world.docs.polestar);
        drive(&mut state, &world, "quests", &[Down]);
        assert!(matches!(
            state.press("quests", &world, Navigate(Accept)),
            Some(Message::Quest(Action::Command(Command::Tick {
                stamp: 489,
                step: 9,
                goal: 7
            })))
        ));
        drive(&mut state, &world, "quests", &[Accept]);
        assert!(state.take_error().unwrap().contains("Inspect only"));
        drive(&mut state, &world, "quests", &[Up, Accept, Down]);
        assert!(matches!(
            state.press("quests", &world, Navigate(Accept)),
            Some(Message::Quest(Action::Idle))
        ));
    }

    #[test]
    fn a_held_corpse_route_blocks_go_even_before_the_advice_arrives() {
        let mut world =
            replay(&[json!({"type":"pnavroute","death":true,"legs":[{"c":0,"p":[1,2,3,4]}]})]);
        world.fields["quests"] = json!({"list":[{"id":101}]});
        world.fields["map"] = json!({"mapID":47,"quests":[{"questID":101,"x":0.35,"y":0.45}]});
        let mut state = State::default();
        drive(&mut state, &world, "map", &[Right, Accept]);
        assert!(matches!(
            state.press("map", &world, Navigate(Accept)),
            Some(Message::Quest(Action::Idle))
        ));
    }
}

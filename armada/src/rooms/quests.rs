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
    log_detail: bool,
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
    Inspect(QuestKey),
    CloseDetail,
    ScrollDetail(bool),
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
            Self::Select(_) | Self::Inspect(_) | Self::Command(Command::Navigate { .. })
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

fn shortcut<'a>(badge: controller::Badge, label: &str, action: Action) -> Pane<'a> {
    let symbol = container(
        text(badge.symbol)
            .size(14)
            .color(badge.ink)
            .shaping(text::Shaping::Advanced),
    )
    .center_x(23)
    .center_y(23)
    .style(move |_| {
        container::Style::default().border(
            iced::Border::default()
                .rounded(12)
                .width(1)
                .color(badge.ink),
        )
    });
    press(
        button(
            row![symbol, text(tr(label).to_owned()).size(15).color(INK)]
                .spacing(7)
                .align_y(iced::Alignment::Center),
        )
        .padding([6, 8])
        .style(button::text),
        msg(action),
    )
}

fn choice_row<'a>(content: impl Into<Pane<'a>>, selected: bool) -> Button<'a, Message> {
    button(content)
        .width(Fill)
        .padding([9, 12])
        .style(move |_, status| {
            let background = if selected {
                Some(
                    iced::gradient::Linear::new(iced::Radians(std::f32::consts::FRAC_PI_2))
                        .add_stop(0.009, color("#ffe092"))
                        .add_stop(0.01, color("#ad6b22").scale_alpha(0.4))
                        .add_stop(0.72, color("#b27d2b").scale_alpha(0.33))
                        .add_stop(1., color("#b27d2b").scale_alpha(0.))
                        .into(),
                )
            } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                Some(GOLD.scale_alpha(0.09).into())
            } else {
                None
            };
            button::Style {
                background,
                text_color: INK,
                ..Default::default()
            }
        })
}

fn section_tab<'a>(label: &str, selected: bool, target: Action) -> Pane<'a> {
    let title = text(label.to_owned())
        .font(SERIF)
        .size(17)
        .color(if selected { GOLD } else { MUTED });
    press(
        button(container(title).center_x(Fill))
            .padding([8, 4])
            .width(Fill)
            .style(move |_, status| {
                let highlighted =
                    selected || matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: highlighted.then_some(GOLD.scale_alpha(0.1).into()),
                    border: iced::Border::default()
                        .rounded(5)
                        .width(if selected { 1. } else { 0. })
                        .color(GOLD.scale_alpha(0.7)),
                    ..Default::default()
                }
            }),
        msg(target),
    )
}

fn list_scroll<'a>(content: impl Into<Pane<'a>>) -> Scrollable<'a, Message> {
    scrollable(container(content).width(Fill))
        .id(Id::new("quests-list"))
        .width(Fill)
        .height(Fill)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(3)
                .scroller_width(3)
                .margin(4),
        ))
        .style(|theme, status| {
            let mut style = scrollable::default(theme, status);
            style.vertical_rail.background = Some(color("#c0a475").scale_alpha(0.19).into());
            style.vertical_rail.scroller.color = color("#e4b65a");
            style
        })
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
    pub(crate) fn panel(&self) -> impl PartialEq + use<> {
        (self.tab, self.log_detail, self.guide.panel())
    }

    pub(crate) fn active_tab(&self) -> Tab {
        self.tab
    }

    pub(crate) fn groups(&self) -> Option<[&'static str; 3]> {
        if self.tab == Tab::Polestar {
            self.guide.groups()
        } else {
            None
        }
    }

    pub(crate) fn commands(&self, world: &World) -> crate::companion::Commands {
        use crate::companion::Commands;
        let tabs = Tab::available(&world.docs, self.options.enabled);
        let guide = if tabs.contains(&Tab::Polestar) {
            "Polestar"
        } else {
            ""
        };
        match self.tab {
            Tab::Polestar => self.guide.commands(&world.docs.polestar),
            Tab::Log => Commands::new(
                if self.log_detail { "" } else { "Details" },
                if self.log_detail { "Back" } else { "Home" },
                if tabs.contains(&Tab::Questie) {
                    "Questie"
                } else {
                    ""
                },
                guide,
            ),
            Tab::Questie => Commands::new("Open", "Back", "Quests", guide),
        }
    }

    pub(crate) fn owns_bumpers(&self) -> bool {
        self.full_map()
            || self.map.detail
            || match self.tab {
                Tab::Log => self.log_detail,
                Tab::Polestar => self.guide.owns_bumpers(),
                Tab::Questie => self.book.back().is_some(),
            }
    }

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
            self.log_detail = false;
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
            self.log_detail = false;
        } else if self.log_detail {
            let entries = log(&world.fields["quests"], self.selected.as_ref());
            self.log_detail = entries.quests.get(entries.index).is_some_and(|q| {
                self.selected
                    .as_ref()
                    .is_some_and(|key| key.matches(&q.key))
            });
        }
    }

    pub(super) fn leave(&mut self) {
        self.guide.leave();
        self.map = map::Cursor::default();
        self.renew_route = None;
        self.log_detail = false;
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
        } else {
            match self.tab {
                Tab::Log => self.log_detail.then_some(Action::CloseDetail),
                Tab::Polestar => self.guide.back().map(Action::Guide),
                Tab::Questie => Some(
                    self.book
                        .back()
                        .map_or(Action::OpenTab(Tab::Log), Action::Book),
                ),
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
        if press == Navigate(Back) {
            return self.back_action(room);
        }
        if matches!(press, PageLeft | PageRight) && !self.owns_bumpers() {
            return None;
        }
        let action = match (self.tab, press) {
            (Tab::Polestar, _) => self.guide.press(&world.docs.polestar, press),
            (Tab::Log, FaceLeft) => Action::OpenTab(Tab::Questie),
            (Tab::Questie, FaceLeft) => Action::OpenTab(Tab::Log),
            (_, FaceTop) => Action::OpenTab(Tab::Polestar),
            (_, TriggerLeft | TriggerRight) => Action::ScrollDetail(press == TriggerRight),
            (Tab::Log, Navigate(Up | Down) | PageLeft | PageRight) if self.log_detail => {
                Action::ScrollDetail(matches!(press, Navigate(Down) | PageRight))
            }
            (Tab::Log, Navigate(Left)) if self.log_detail => Action::CloseDetail,
            (Tab::Log, Navigate(Right)) => return Some(Message::Journal(journal::Message::Open)),
            (Tab::Log, Navigate(Accept)) if !self.log_detail => {
                let log = log(&world.fields["quests"], self.selected.as_ref());
                log.quests
                    .get(log.index)
                    .map_or(Action::Idle, |q| Action::Inspect(q.key.clone()))
            }
            (Tab::Log, Navigate(Up | Down)) => {
                Action::Move(if press == Navigate(Up) { -1 } else { 1 })
            }
            (Tab::Questie, Navigate(button)) => self.book.press(&world.docs.questie, button),
            (Tab::Questie, PageLeft | PageRight) => Action::ScrollDetail(press == PageRight),
            _ => Action::Idle,
        };
        Some(msg(action))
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
        let inspect = matches!(action, Action::Inspect(_));
        let doc = &world.fields["quests"];
        match action {
            Action::OpenTab(tab) => {
                if !Tab::available(&world.docs, self.options.enabled).contains(&tab) {
                    return Task::none();
                }
                if tab == Tab::Polestar {
                    self.open_polestar(&world.docs.polestar);
                } else {
                    self.tab = tab;
                    self.log_detail = false;
                    self.book.sync(&world.docs.questie);
                }
            }
            Action::CloseDetail => self.log_detail = false,
            Action::ScrollDetail(down) => {
                return scrollable::scroll_by(
                    Id::new("quests-detail"),
                    scrollable::AbsoluteOffset {
                        x: 0.,
                        y: if down { 110. } else { -110. },
                    },
                );
            }
            Action::Select(key) | Action::Inspect(key) => {
                let log = log(doc, Some(&key));
                let Some(quest) = log.quests.get(log.index).filter(|q| key.matches(&q.key)) else {
                    return Task::none();
                };
                self.selected = Some(quest.key.clone());
                if room == "map" {
                    self.map.open();
                    return reveal(log.index, log.quests.len());
                }
                self.log_detail = inspect;
                return scrollable::snap_to(Id::new("quests-detail"), RelativeOffset::START);
            }
            Action::Move(delta) => {
                let log = log(doc, self.selected.as_ref());
                let index = moved(log.index, delta, log.quests.len());
                self.selected = log.quests.get(index).map(|q| q.key.clone());
            }
            Action::Book(cursor) => self.book = cursor,
            Action::Guide(mut cursor) => {
                cursor.sync(&world.docs.polestar);
                self.guide = cursor;
            }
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
        display: controller::Display,
        map: &'a TerrainView,
        standalone: bool,
    ) -> Pane<'a> {
        let doc = &world.fields["quests"];
        use controller::Face;
        let tabs = Tab::available(&world.docs, self.options.enabled);
        let shortcuts = |inspect: Option<QuestKey>| {
            let mut bar = row![].align_y(iced::Alignment::Center).spacing(12);
            if self.tab == Tab::Log {
                if let Some(max) = count(&doc["maxQ"]).filter(|n| *n > 0) {
                    bar = bar.push(note(format!("{} / {max}", rows(&doc["list"], 100).count())));
                }
                bar = bar.push(journal::door("Dungeon Journal"));
                if !standalone {
                    return bar;
                }
                bar = bar.push_maybe(inspect.map(|key| {
                    shortcut(
                        display.command_badge(Face::A),
                        "Details",
                        Action::Inspect(key),
                    )
                }));
            }
            bar = bar.push(iced::widget::horizontal_space());
            let other = if self.tab == Tab::Log {
                Tab::Questie
            } else {
                Tab::Log
            };
            if tabs.contains(&other) {
                bar = bar.push(shortcut(
                    display.command_badge(Face::X),
                    if other == Tab::Log {
                        "Quests"
                    } else {
                        "Questie"
                    },
                    Action::OpenTab(other),
                ));
            }
            if tabs.contains(&Tab::Polestar) {
                bar = bar.push(shortcut(
                    display.command_badge(Face::Y),
                    "Polestar",
                    Action::OpenTab(Tab::Polestar),
                ));
            }
            bar
        };
        let body: Pane<'a> = match self.active_tab() {
            Tab::Log => {
                let entries = log(doc, self.selected.as_ref());
                let inspect = entries
                    .quests
                    .get(entries.index)
                    .filter(|_| !self.log_detail)
                    .map(|q| q.key.clone());
                let body = if let Some(quest) = entries
                    .quests
                    .get(entries.index)
                    .filter(|_| self.log_detail)
                {
                    let detail = column![]
                        .push_maybe(standalone.then(|| {
                            shortcut(
                                display.command_badge(Face::B),
                                "Quests",
                                Action::CloseDetail,
                            )
                        }))
                        .push(details(quest_detail(quest, doc, art)))
                        .spacing(6);
                    surface(detail, Surface::Detail).into()
                } else {
                    log_view(doc, art, entries)
                };
                column![body, shortcuts(inspect)]
                    .spacing(4)
                    .height(Fill)
                    .into()
            }
            Tab::Polestar => self.guide.view(
                &world.docs.polestar,
                art,
                standalone.then_some(display),
                map,
                self.options.inline,
            ),
            Tab::Questie => column![self.book.view(
                &world.docs.questie,
                count(&world.fields["map"]["mapID"]),
                display.command_badge(Face::A),
            )]
            .push_maybe(standalone.then(|| shortcuts(None)))
            .spacing(4)
            .height(Fill)
            .into(),
        };
        container(
            column![body]
                .push_maybe(self.error.clone().map(note))
                .height(Fill),
        )
        .width(Fill)
        .height(Fill)
        .style(|_| {
            container::Style::default().color(INK).background(
                iced::gradient::Linear::new(iced::Radians(std::f32::consts::PI))
                    .add_stop(0., color("#302931").scale_alpha(0.72))
                    .add_stop(1., color("#141417").scale_alpha(0.96)),
            )
        })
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
        Message::Quest(Action::Select(next) | Action::Inspect(next)) => {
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
                .font(skin::BOOK)
                .size(20)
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
                        bar: color("#e4b65a").into(),
                        border: iced::Border::default(),
                    }),
            );
        }
        let icon = art
            .icon(icon_id(&quest.source["ic"]))
            .or_else(|| art.kit("icon_quests"));
        let picture: Pane<'a> = match icon {
            Some(handle) => image_at(skin::icon::framed(handle), 42).into(),
            None => heading("!").size(24).into(),
        };
        list = list.push(press(
            choice_row(
                row![picture, face]
                    .spacing(10)
                    .align_y(iced::Alignment::Center),
                index == selected_index,
            ),
            msg(if index == selected_index {
                Action::Inspect(quest.key.clone())
            } else {
                Action::Select(quest.key.clone())
            }),
        ));
    }
    let detail = quest_detail(selected, doc, art);
    row![
        list_scroll(list),
        details(container(detail).padding([10, 8]))
    ]
    .spacing(8)
    .height(Fill)
    .into()
}

fn quest_detail<'a>(quest: &Quest<'_>, doc: &Value, art: &Art) -> Column<'a, Message> {
    let mut detail = column![
        heading(quest.title())
            .font(skin::BOOK)
            .color(color(quest_color(quest.source, doc)))
    ]
    .spacing(9);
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
                reward_row = reward_row.push(image_at(skin::icon::framed(icon), 32));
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

    fn press(state: &mut State, world: &World, room: &str, key: PadPress) {
        let Some(Message::Quest(action)) = state.press(room, world, key) else {
            panic!("unexpected room exit on {key:?}");
        };
        let _ = state.update(room, action, world, None);
    }

    fn drive(state: &mut State, world: &World, room: &str, keys: &[PadButton]) {
        for &key in keys {
            press(state, world, room, Navigate(key));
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
        press(&mut state, &world, "quests", PadPress::FaceTop);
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
        press(&mut state, &world, "quests", PadPress::FaceTop);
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
        press(&mut state, &world, "quests", PadPress::FaceTop);
        assert!(matches!(
            state.press("quests", &world, Navigate(Accept)),
            Some(Message::Quest(Action::Command(Command::Step {
                stamp: 489,
                step: 11
            })))
        ));
        drive(&mut state, &world, "quests", &[Back, Back]);
        assert!(state.back_action("quests").is_none());
        state.leave();
        state.sync(&world);
        assert_eq!(state.tab, Tab::Polestar);
        assert!(!state.owns_bumpers());
        assert!(state.press("quests", &world, PadPress::PageRight).is_none());
        let _ = state.update("quests", Action::OpenTab(Tab::Log), &world, None);
        assert!(matches!(
            state.press("quests", &world, Navigate(Right)),
            Some(Message::Journal(journal::Message::Open))
        ));
        press(&mut state, &world, "quests", PadPress::FaceLeft);
        assert_eq!(state.active_tab(), Tab::Questie);
        assert!(!state.owns_bumpers());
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
    fn actions_start_on_step_and_restore_each_groups_selection_after_back() {
        use PadPress::*;
        let world = replay(&[
            json!({"type":"pguide","have":true,"gs":489,"n":20,"s":9,"sk":true,"tools":[
                {"k":"pause","s":621},{"k":"service","s":656,"t":"Repair"},
                {"k":"lookup","s":710},{"k":"opacity","s":612,"v":12}]}),
            json!({"type":"pgstep","gs":489,"i":9,"nt":"Follow the road."}),
        ]);
        let mut state = State::default();
        state.open_polestar(&world.docs.polestar);
        let tap = |state: &mut State, key| press(state, &world, "quests", key);
        let accept = |state: &State| state.press("quests", &world, Navigate(Accept));
        tap(&mut state, FaceTop);
        assert!(state.owns_bumpers());
        assert!(matches!(
            accept(&state),
            Some(Message::Quest(Action::Command(Command::Tool {
                stamp: 621,
                slot: 1,
                value: 0
            })))
        ));
        tap(&mut state, Navigate(Down));
        tap(&mut state, PageRight);
        assert!(matches!(
            accept(&state),
            Some(Message::Quest(Action::GuideMap(MapAction::Open(
                Origin::Guide,
                false
            ))))
        ));
        tap(&mut state, Navigate(Down));
        assert!(matches!(
            accept(&state),
            Some(Message::Quest(Action::GuideMap(MapAction::Open(
                Origin::Guide,
                true
            ))))
        ));
        drive(&mut state, &world, "quests", &[Down, Accept]);
        assert!(matches!(
            accept(&state),
            Some(Message::Quest(Action::Command(Command::Tool {
                stamp: 656,
                slot: 2,
                value: 0
            })))
        ));
        tap(&mut state, Navigate(Back));
        tap(&mut state, PageRight);
        tap(&mut state, Navigate(Accept));
        assert!(matches!(
            state.press("quests", &world, Navigate(Right)),
            Some(Message::Quest(Action::Command(Command::Tool {
                stamp: 612,
                slot: 4,
                value: 13
            })))
        ));
        tap(&mut state, Navigate(Back));
        tap(&mut state, PageRight);
        tap(&mut state, Navigate(Down));
        assert!(matches!(
            accept(&state),
            Some(Message::Quest(Action::Command(Command::Tool {
                stamp: 710,
                slot: 3,
                value: 0
            })))
        ));
        tap(&mut state, PageRight);
        assert!(matches!(
            accept(&state),
            Some(Message::Quest(Action::Guide(_)))
        ));
        tap(&mut state, Navigate(Accept));
        assert!(matches!(
            accept(&state),
            Some(Message::Quest(Action::Command(Command::Skip {
                stamp: 489,
                step: 9
            })))
        ));
        tap(&mut state, Navigate(Back));
        assert!(state.owns_bumpers());
        tap(&mut state, FaceTop);
        assert!(!state.owns_bumpers());
        assert!(state.inline_map());
    }

    #[test]
    fn quest_detail_backs_out_when_the_selected_quest_leaves_the_log() {
        let mut world = replay(&[]);
        world.fields["quests"] = json!({"list":[{"id":1},{"id":2}]});
        let mut state = State::default();
        drive(&mut state, &world, "quests", &[Down, Accept]);
        assert!(state.owns_bumpers());
        assert!(matches!(
            state.press("quests", &world, Navigate(Down)),
            Some(Message::Quest(Action::ScrollDetail(true)))
        ));
        world.fields["quests"] = json!({"list":[{"id":1}]});
        state.sync(&world);
        assert!(!state.owns_bumpers());
        assert!(state.back_action("quests").is_none());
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

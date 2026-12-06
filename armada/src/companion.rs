use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iced::keyboard::{self, Key, key::Named};
use iced::widget::{
    Button, Row, Space, button, center, checkbox, column, container, focus_next, focus_previous,
    image, opaque, pick_list, row, scrollable, stack, text, tooltip,
};
use iced::{Color, Element, Fill, Size, Subscription, Task, Theme, event, window};
use serde_json::Value;

use crate::input_controls::{Action, HUD_CLOSE_TIME, InputControls};
use crate::keyboard::{self as game_keyboard, Keyboard, compatibility_prefix};
use crate::loading::{LoadingScene, Screen};
use crate::platform::{self, PadButton, PadInput};
use crate::rooms;
use crate::terrain::{MapView, TerrainWorker};
use crate::terrain_view::{self, TerrainView};
use crate::world::{LogObservation, WorldLog};

mod dashboard;
pub(crate) mod focus;

use dashboard::Dashboard;

const TITLE: &str = "DS Forever Companion";
const WAITING_MESSAGE: &str = "Waiting for the world.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Home,
    HomeMenu,
    Settings,
    Room(Room),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Room {
    key: &'static str,
    title: &'static str,
    fallback: &'static str,
}

const MAP: Room = Room {
    key: "map",
    title: "Map",
    fallback: "Map",
};
const CHAT: Room = Room {
    key: "chat",
    title: "Chat",
    fallback: "Chat",
};
const CALENDAR: Room = Room {
    key: "calendar",
    title: "Calendar",
    fallback: "Cal.",
};
const LEFT_ROOMS: &[Room] = &[
    MAP,
    Room {
        key: "quests",
        title: "Quests",
        fallback: "Quests",
    },
    Room {
        key: "spellbook",
        title: "Spellbook",
        fallback: "Spells",
    },
    Room {
        key: "talents",
        title: "Talents",
        fallback: "Talents",
    },
    Room {
        key: "professions",
        title: "Professions",
        fallback: "Skills",
    },
    Room {
        key: "groupfinder",
        title: "Group Finder",
        fallback: "Group",
    },
];
const RIGHT_ROOMS: &[Room] = &[
    Room {
        key: "character",
        title: "Character",
        fallback: "Char.",
    },
    Room {
        key: "bags",
        title: "Bags",
        fallback: "Bags",
    },
    Room {
        key: "controller",
        title: "Controller",
        fallback: "Pad",
    },
    Room {
        key: "social",
        title: "Social",
        fallback: "Social",
    },
    Room {
        key: "macros",
        title: "Macros",
        fallback: "Macros",
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Display {
    Upper,
    Lower,
    Windowed,
    GamingMode,
}

impl Display {
    const SELECTABLE: [Self; 3] = [Self::Upper, Self::Lower, Self::Windowed];

    fn name(self) -> &'static str {
        match self {
            Self::Upper => "upper",
            Self::Lower => "lower",
            Self::Windowed => "windowed",
            Self::GamingMode => "gaming-mode",
        }
    }
}

impl std::fmt::Display for Display {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Upper => "Upper display",
            Self::Lower => "Lower display",
            Self::Windowed => "Windowed",
            Self::GamingMode => "Gaming Mode",
        })
    }
}

#[derive(Debug, Clone)]
enum Message {
    Opened(window::Id),
    Closed(window::Id),
    Focused(bool),
    HudFullscreen(Display, bool),
    Monitors(u32),
    Close,
    Tick,
    Pick(Page),
    Show(Page),
    Back,
    ForwardFocus,
    BackwardFocus,
    KeyboardToggle,
    Keyboard(game_keyboard::Message),
    Display(Display),
    Compact(bool),
    QuestDock(bool),
    QuestExpand,
    Frame(FrameRequest),
    Room(rooms::Message),
    DashboardMap(terrain_view::Message),
}

#[derive(Clone)]
struct FrameRequest(&'static str, Action);

impl std::fmt::Debug for FrameRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.0)
    }
}

pub fn run(
    flavor: PathBuf,
    display: Option<String>,
    assets: PathBuf,
    game_controls: bool,
) -> Result<(), String> {
    let display = match display.as_deref() {
        Some("upper") => Display::Upper,
        Some("windowed") => Display::Windowed,
        Some("gaming-mode") => Display::GamingMode,
        _ => Display::Lower,
    };
    if display == Display::GamingMode {
        platform::require_bottom_display().map_err(|error| error.to_string())?;
        platform::pause_bottom_shell().map_err(|error| error.to_string())?;
    }
    let theme = Theme::custom(
        "DS Forever".into(),
        iced::theme::Palette {
            background: Color::from_rgb8(18, 14, 10),
            text: Color::from_rgb8(232, 220, 192),
            primary: Color::from_rgb8(205, 167, 91),
            success: Color::from_rgb8(96, 157, 94),
            danger: Color::from_rgb8(206, 87, 70),
        },
    );
    iced::daemon(
        |_: &Companion, _| TITLE.to_owned(),
        Companion::update,
        Companion::view,
    )
    .theme(move |_: &Companion, _: window::Id| theme.clone())
    .subscription(Companion::subscription)
    .run_with(move || Companion::new(flavor, display, assets, game_controls))
    .map_err(|error| error.to_string())
}

struct Companion {
    window: window::Id,
    display: Display,
    monitor_count: u32,
    assets: PathBuf,
    log_path: PathBuf,
    log: WorldLog,
    loading: LoadingScene,
    page: Page,
    dashboard: Dashboard,
    keyboard: Keyboard,
    rooms: rooms::RoomState,
    terrain: Option<TerrainWorker>,
    dashboard_map: TerrainView,
    room_map: TerrainView,
    controls: Option<InputControls>,
    controls_status: String,
    game_controls: bool,
    closing_at: Option<Instant>,
    pad: Option<PadInput>,
    navigation_icons: Vec<NavigationIcon>,
}

impl Companion {
    fn new(
        flavor: PathBuf,
        display: Display,
        assets: PathBuf,
        game_controls: bool,
    ) -> (Self, Task<Message>) {
        let (window, opened) = window::open(window::Settings {
            size: Size::new(760.0, 662.0),
            exit_on_close_request: false,
            ..window::Settings::default()
        });
        let log_path = flavor.join("Logs/General.log");
        let mut loading = LoadingScene::new(&assets);
        let pack = std::env::var_os("DSF_ART_DIR").map(PathBuf::from);
        loading.set_art(pack.as_deref());
        let mut controls_status = String::new();
        let controls = if game_controls {
            match InputControls::open(
                &flavor,
                &compatibility_prefix(),
                &assets.join("touch/post.exe"),
            ) {
                Ok(controls) => Some(controls),
                Err(error) => {
                    controls_status = error.to_string();
                    None
                }
            }
        } else {
            None
        };
        let terrain = assets
            .join("harvest/dsf-casc-read")
            .is_file()
            .then(|| TerrainWorker::start(flavor.parent().unwrap_or(&flavor), &assets).ok())
            .flatten();
        let navigation_icons = LEFT_ROOMS
            .iter()
            .map(room_icon)
            .chain([(Page::Home, "Home", "home", "Home")])
            .chain(RIGHT_ROOMS.iter().map(room_icon))
            .chain([(Page::Settings, "Settings", "settings", "Settings")])
            .map(|(page, title, key, fallback)| NavigationIcon {
                page,
                title,
                fallback,
                art: icon_art(&assets, key),
            })
            .collect();
        let dashboard = Dashboard::new(icon_art(&assets, "calendar"));
        let keyboard = Keyboard::new(flavor, &assets, game_controls);
        (
            Self {
                window,
                display,
                monitor_count: platform::monitor_count(),
                assets,
                log: WorldLog::new(log_path.clone()),
                log_path,
                loading,
                page: Page::Home,
                dashboard,
                keyboard,
                rooms: rooms::RoomState::default(),
                terrain,
                dashboard_map: TerrainView::default(),
                room_map: TerrainView::default(),
                controls,
                controls_status,
                game_controls,
                closing_at: None,
                pad: (display != Display::GamingMode).then(PadInput::new),
                navigation_icons,
            },
            opened.map(Message::Opened),
        )
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions =
            vec![
                iced::time::every(Duration::from_millis(150)).map(|_| Message::Tick),
                platform::termination().map(|()| Message::Close),
                event::listen_with(|event, status, id| match event {
                    iced::Event::Window(window::Event::CloseRequested) => Some(Message::Close),
                    iced::Event::Window(window::Event::Closed) => Some(Message::Closed(id)),
                    iced::Event::Window(window::Event::Focused) => Some(Message::Focused(true)),
                    iced::Event::Window(window::Event::Unfocused) => Some(Message::Focused(false)),
                    iced::Event::Keyboard(keyboard::Event::KeyPressed {
                        key, modifiers, ..
                    }) if status == event::Status::Ignored => match key.as_ref() {
                        Key::Named(Named::Escape | Named::Backspace) => Some(Message::Back),
                        Key::Named(Named::Tab) if modifiers.shift() => Some(Message::BackwardFocus),
                        Key::Named(Named::Tab) => Some(Message::ForwardFocus),
                        Key::Named(Named::ArrowLeft) if modifiers.alt() => {
                            Some(Message::Pick(Page::Room(CHAT)))
                        }
                        Key::Named(Named::ArrowRight) if modifiers.alt() => {
                            Some(Message::Pick(Page::Room(MAP)))
                        }
                        Key::Named(Named::ArrowDown) if modifiers.alt() => {
                            Some(Message::Show(Page::Home))
                        }
                        _ => None,
                    },
                    _ => None,
                }),
            ];
        if self.closing_at.is_none() && self.display != Display::GamingMode {
            subscriptions.push(
                iced::time::every(Duration::from_secs(2))
                    .map(|_| Message::Monitors(platform::monitor_count())),
            );
        }
        Subscription::batch(subscriptions)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        if self.closing_at.is_some() && !matches!(message, Message::Tick | Message::Closed(_)) {
            return Task::none();
        }
        match message {
            Message::Opened(id) if id == self.window => Task::batch([
                platform::place(self.window, self.display.name()).discard(),
                self.focus_page(),
            ]),
            Message::Closed(id) if id == self.window => iced::exit(),
            Message::Opened(_) | Message::Closed(_) => Task::none(),
            Message::Focused(focused) => {
                if let Some(pad) = &self.pad {
                    pad.set_active(focused);
                }
                Task::none()
            }
            Message::HudFullscreen(display, fullscreen) => {
                let hide = display == self.display && fullscreen && self.can_replace_hud();
                if let Some(controls) = &mut self.controls {
                    controls.sync_hud(hide);
                }
                Task::none()
            }
            Message::Monitors(count) => {
                if self.monitor_count == count {
                    return Task::none();
                }
                self.monitor_count = count;
                platform::place(self.window, self.display.name()).discard()
            }
            Message::Close => self.begin_close(),
            Message::Tick => self.refresh(),
            Message::Pick(requested) => {
                let page = match (self.page, requested) {
                    (Page::Home, Page::Home) if self.log.world.in_world => Page::HomeMenu,
                    (current, requested) if current == requested => Page::Home,
                    (_, requested) => requested,
                };
                self.show(page)
            }
            Message::Show(page) => self.show(page),
            Message::Back => self.back(),
            Message::ForwardFocus => focus_next(),
            Message::BackwardFocus => focus_previous(),
            Message::KeyboardToggle => {
                if !self.log.world.in_world {
                    self.page = Page::Home;
                    self.keyboard.toggle();
                    return self.focus_page();
                }
                Task::none()
            }
            Message::Keyboard(action) => {
                self.keyboard.update(action);
                if matches!(action, game_keyboard::Message::Close) {
                    return self.focus_page();
                }
                Task::none()
            }
            Message::Display(mode) => {
                self.display = mode;
                platform::place(self.window, self.display.name()).discard()
            }
            Message::Compact(compact) => {
                self.dashboard.compact = compact;
                Task::none()
            }
            Message::QuestDock(docked) => {
                self.dashboard.quest_docked = docked;
                Task::none()
            }
            Message::QuestExpand => {
                self.dashboard.quest_expanded = !self.dashboard.quest_expanded;
                Task::none()
            }
            Message::Frame(FrameRequest(_, action)) => {
                if self.log.world.in_world
                    && let Some(controls) = &mut self.controls
                {
                    self.controls_status = match controls.press(action) {
                        Ok(()) => "Sending request…".into(),
                        Err(error) => error.to_string(),
                    };
                }
                Task::none()
            }
            Message::Room(message) => {
                if let Page::Room(room) = self.page {
                    match message {
                        rooms::Message::Map(message) if room == MAP => {
                            self.room_map.update(message)
                        }
                        message => self.rooms.update(message),
                    }
                }
                Task::none()
            }
            Message::DashboardMap(message) => {
                self.dashboard_map.update(message);
                Task::none()
            }
        }
    }

    fn refresh(&mut self) -> Task<Message> {
        let was_in_world = self.log.world.in_world;
        let changed = if let Some(controls) = &mut self.controls {
            self.log.poll_with(|event| match event {
                LogObservation::Restart => controls.reset_log(),
                LogObservation::Invalidated => controls.invalidate_log(),
                LogObservation::Document(doc, line) => controls.observe(doc, line),
            })
        } else {
            self.log.poll()
        };

        if let Some(deadline) = self.closing_at {
            if self.hud_restored() || Instant::now() >= deadline {
                return iced::exit();
            }
            return Task::none();
        }

        self.keyboard.refresh();
        let in_world = self.log.world.in_world;
        let page_focus = if was_in_world != in_world {
            self.keyboard.close();
            self.show(Page::Home)
        } else {
            Task::none()
        };
        let map = &self.log.world.fields["map"];
        let room_open = self.page == Page::Room(MAP);
        self.dashboard_map.refresh(
            self.terrain.as_ref(),
            MapView::Dashboard,
            if in_world && !matches!(self.page, Page::Room(_)) {
                map
            } else {
                &Value::Null
            },
        );
        self.room_map.refresh(
            self.terrain.as_ref(),
            MapView::Room,
            if room_open { map } else { &Value::Null },
        );
        if was_in_world != in_world || (in_world && changed) {
            self.dashboard.update(&self.log.world.fields);
        }
        if in_world {
            self.dashboard.tick(self.terrain.as_ref());
        }

        if let Some(controls) = &mut self.controls {
            if let Some(result) = controls.take_press_result() {
                self.controls_status = match result {
                    Ok(()) => "Request sent. Check the game’s player or target frame.".into(),
                    Err(error) => error.to_string(),
                };
            }
        }
        let hud = if self.controls.is_some() && self.can_replace_hud() {
            let display = self.display;
            let fullscreen = if display == Display::GamingMode {
                platform::fullscreen(self.window)
            } else {
                platform::lower_fullscreen(self.window)
            };
            fullscreen.map(move |fullscreen| Message::HudFullscreen(display, fullscreen))
        } else {
            self.hud_restored();
            Task::none()
        };
        let pad = self.pad.as_ref().and_then(PadInput::take);
        let navigation = match pad {
            Some(PadButton::Back) => self.back(),
            Some(PadButton::Accept) if matches!(self.page, Page::Room(_)) => Task::batch([
                focus::activate(),
                focus::activate::<rooms::Message>().map(Message::Room),
            ]),
            Some(PadButton::Accept) => focus::activate(),
            Some(PadButton::Up | PadButton::Left) => focus_previous(),
            Some(PadButton::Down | PadButton::Right) => focus_next(),
            None => Task::none(),
        };
        Task::batch([page_focus, navigation, hud])
    }

    fn can_replace_hud(&self) -> bool {
        (self.display == Display::GamingMode
            || (self.display == Display::Lower && self.monitor_count > 1))
            && self.log.world.in_world
            && !matches!(self.page, Page::Room(_))
            && self.dashboard.live_hud
    }

    fn begin_close(&mut self) -> Task<Message> {
        self.keyboard.close();
        if let Some(pad) = &self.pad {
            pad.set_active(false);
        }
        self.closing_at = Some(Instant::now() + HUD_CLOSE_TIME);
        if self.hud_restored() {
            return iced::exit();
        }
        window::change_mode(self.window, window::Mode::Hidden)
    }

    fn hud_restored(&mut self) -> bool {
        self.controls
            .as_mut()
            .is_none_or(|controls| controls.sync_hud(false))
    }

    fn show(&mut self, requested: Page) -> Task<Message> {
        let page = if !self.log.world.in_world && requested != Page::Settings {
            Page::Home
        } else {
            requested
        };
        if self.page == page {
            return Task::none();
        }
        if let Page::Room(room) = self.page {
            self.rooms.dismiss_detail(room.key);
        }
        self.keyboard.close();
        self.page = page;
        self.focus_page()
    }

    fn focus_page(&self) -> Task<Message> {
        let id = match self.page {
            Page::Home if self.keyboard.is_open() => "keyboard-close",
            Page::Home if self.log.world.in_world => "dashboard-zone",
            Page::Home => "waiting-menu",
            Page::Settings => "settings-compact",
            Page::HomeMenu => "home-map",
            Page::Room(_) => "room-back",
        };
        focus::set(id)
    }

    fn back(&mut self) -> Task<Message> {
        if self.keyboard.close() {
            return self.focus_page();
        }
        if let Page::Room(room) = self.page
            && self.rooms.dismiss_detail(room.key)
        {
            return Task::none();
        }
        self.show(Page::Home)
    }

    fn view(&self, _: window::Id) -> Element<'_, Message> {
        let main = match self.page {
            Page::Room(room) => column![
                rooms::view(
                    room.key,
                    &self.log.world.fields,
                    &self.assets,
                    &self.rooms,
                    &self.room_map
                )
                .map(Message::Room),
                container(named_action(
                    "Back to Home",
                    Message::Show(Page::Home),
                    "room-back"
                ))
                .width(Fill)
                .align_right(Fill),
            ]
            .padding(8)
            .spacing(8)
            .height(Fill)
            .into(),
            _ if self.log.world.in_world => self.dashboard.view(&self.dashboard_map),
            _ => self.waiting(),
        };
        let mut surface = stack![main].width(Fill).height(Fill);
        let menu = match self.page {
            Page::Settings => Some(self.settings()),
            Page::HomeMenu => Some(self.home_menu()),
            _ => None,
        };
        if let Some(menu) = menu {
            surface = surface.push(center(opaque(menu)));
        }
        column![surface]
            .push_maybe(self.log.world.in_world.then(|| self.navigation()))
            .height(Fill)
            .into()
    }

    fn waiting(&self) -> Element<'_, Message> {
        let status = tooltip(
            text(WAITING_MESSAGE).size(19).center().width(Fill),
            text(&self.log.status).size(13),
            tooltip::Position::Top,
        );
        let strip = row![
            named_action(
                if self.page == Page::Settings {
                    "Close Menu"
                } else {
                    "Menu"
                },
                Message::Pick(Page::Settings),
                "waiting-menu",
            ),
            status,
            action("Keyboard", Message::KeyboardToggle),
        ]
        .spacing(12)
        .align_y(iced::Alignment::Center);
        let mut content = column![Space::with_height(Fill)].spacing(10).padding(20);
        if let Some(keyboard) = self.keyboard.view(Message::Keyboard) {
            content = content.push(opaque(panel(keyboard).padding(12)));
        }
        stack![
            self.loading.view(Screen::Single),
            content.push(panel(strip).padding(12)),
        ]
        .width(Fill)
        .height(Fill)
        .into()
    }

    fn settings(&self) -> Element<'_, Message> {
        let status = tooltip(
            text(&self.log.status).size(15).color(MUTED),
            text(self.log_path.to_string_lossy().into_owned()).size(13),
            tooltip::Position::Bottom,
        );
        let mut settings =
            column![text("Settings").size(27), text("Game connection"), status].spacing(10);
        if self.display != Display::GamingMode && self.monitor_count > 1 {
            settings = settings.push(
                column![
                    text("Companion display"),
                    pick_list(Display::SELECTABLE, Some(self.display), Message::Display),
                ]
                .spacing(5),
            );
        }
        settings = settings
            .push(focus::control(
                checkbox("Thin controller row", self.dashboard.compact).on_toggle(Message::Compact),
                Message::Compact(!self.dashboard.compact),
                Some("settings-compact"),
            ))
            .push(focus::control(
                checkbox("Focused quest above chat", self.dashboard.quest_docked)
                    .on_toggle(Message::QuestDock),
                Message::QuestDock(!self.dashboard.quest_docked),
                None,
            ));
        if self.game_controls {
            settings = settings.push(text("Game frames"));
            if self.controls.is_some() {
                for actions in [
                    [
                        ("Show player frame", Action::ShowPlayer),
                        ("Hide player frame", Action::HidePlayer),
                    ],
                    [
                        ("Show target frame", Action::ShowTarget),
                        ("Hide target frame", Action::HideTarget),
                    ],
                ] {
                    settings = settings.push(
                        Row::with_children(actions.map(|(label, frame)| {
                            focus::button(
                                styled_button(text(label)).width(Fill),
                                Message::Frame(FrameRequest(label, frame)),
                            )
                        }))
                        .spacing(8),
                    );
                }
            }
            if !self.controls_status.is_empty() {
                settings = settings.push(text(&self.controls_status).size(14).color(MUTED));
            }
        }
        settings = settings.push(
            row![
                action("Back to Home", Message::Show(Page::Home)),
                Space::with_width(Fill),
                action("Close companion", Message::Close),
            ]
            .spacing(8),
        );
        panel(scrollable(settings))
            .padding(18)
            .max_width(480)
            .into()
    }

    fn home_menu(&self) -> Element<'_, Message> {
        let mut menu = column![text("Home").size(27)].spacing(8);
        let all: Vec<_> = LEFT_ROOMS
            .iter()
            .chain(RIGHT_ROOMS)
            .chain([&CHAT, &CALENDAR])
            .collect();
        for rooms in all.chunks(3) {
            menu = menu.push(
                Row::with_children(rooms.iter().map(|room| {
                    focus::button_with_id(
                        styled_button(text(room.title)).width(Fill),
                        Message::Show(Page::Room(**room)),
                        (**room == MAP).then_some("home-map"),
                    )
                }))
                .spacing(8),
            );
        }
        menu = menu.push(
            row![
                action("Resume", Message::Show(Page::Home)),
                action("Settings", Message::Show(Page::Settings)),
            ]
            .spacing(8),
        );
        panel(menu).padding(18).max_width(480).into()
    }

    fn navigation(&self) -> Element<'_, Message> {
        let buttons = self.navigation_icons.iter().map(|icon| {
            icon_button(
                icon.title,
                icon.fallback,
                icon.art.as_ref(),
                if icon.page == Page::Home { 34.0 } else { 23.0 },
                self.page == icon.page || (self.page == Page::HomeMenu && icon.page == Page::Home),
                Message::Pick(icon.page),
            )
        });
        panel(
            Row::with_children(buttons)
                .spacing(3)
                .align_y(iced::Alignment::Center),
        )
        .padding(4)
        .width(Fill)
        .into()
    }
}

const MUTED: Color = Color::from_rgb(190.0 / 255.0, 168.0 / 255.0, 131.0 / 255.0);
const GOLD: Color = Color::from_rgb(235.0 / 255.0, 189.0 / 255.0, 94.0 / 255.0);

struct NavigationIcon {
    page: Page,
    title: &'static str,
    fallback: &'static str,
    art: Option<image::Handle>,
}

fn room_icon(room: &Room) -> (Page, &'static str, &'static str, &'static str) {
    (Page::Room(*room), room.title, room.key, room.fallback)
}

fn icon_art(assets: &Path, key: &str) -> Option<image::Handle> {
    let pack = std::env::var_os("DSF_ART_DIR").map(PathBuf::from);
    for prefix in ["ricon", "icon"] {
        let name = format!("{}_{}.png", prefix, key);
        if let Some(file) = pack
            .as_deref()
            .into_iter()
            .chain([assets])
            .map(|root| root.join("ui/kit").join(&name))
            .find(|file| file.is_file())
        {
            return Some(image::Handle::from_path(file));
        }
    }
    (key == "home").then(|| image::Handle::from_bytes(&include_bytes!("../art/home_swirl.png")[..]))
}

fn icon_button<'a>(
    title: &'static str,
    fallback: &'static str,
    art: Option<&image::Handle>,
    size: f32,
    active: bool,
    message: Message,
) -> Element<'a, Message> {
    let icon: Element<'_, Message> = match art {
        Some(handle) => image(handle.clone()).width(size).height(size).into(),
        None => text(fallback).size(11).center().into(),
    };
    let control = styled_button(center(icon).width(Fill).height(34))
        .padding(3)
        .width(Fill);
    let control = if active {
        control.style(button::primary)
    } else {
        control
    };
    tooltip(
        focus::button(control, message),
        text(title).size(13),
        tooltip::Position::Top,
    )
    .into()
}

fn action(label: &'static str, message: Message) -> Element<'static, Message> {
    focus::button(styled_button(text(label)), message)
}

fn named_action(
    label: &'static str,
    message: Message,
    id: &'static str,
) -> Element<'static, Message> {
    focus::button_with_id(styled_button(text(label)), message, Some(id))
}

fn styled_button<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>) -> Button<'a, M> {
    button(content).style(button::secondary).padding([7, 10])
}

fn panel<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> iced::widget::Container<'a, M> {
    container(content).style(|_| {
        container::Style::default()
            .background(Color::from_rgb8(27, 22, 16))
            .border(iced::Border {
                color: Color::from_rgb8(116, 91, 56),
                width: 1.0,
                radius: 7.0.into(),
            })
    })
}

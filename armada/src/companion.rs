use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use iced::keyboard::{self, Key, key::Named};
use iced::widget::{
    Space, canvas, column, container, focus_next, focus_previous, opaque, row, stack, text, tooltip,
};
use iced::{Border, Color, Element, Fill, Font, Size, Subscription, Task, event, window};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::input_controls::book::Page as BookPage;
use crate::input_controls::professions::Action as ProfessionAction;
use crate::input_controls::{
    HUD_CLOSE_TIME, HudPlacement, InputControls, PadEvent, PadPhase, PadPress, PauseAction,
    TouchCast, WheelShortcut,
};
use crate::keyboard::{self as game_keyboard, Keyboard, compatibility_prefix};
use crate::launch::vela;
use crate::loading::{LoadingScene, Screen};
use crate::localization::tr;
use crate::platform::{self, PadButton, PadInput, PadModifiers, pad_link};
use crate::rooms::auras::{Event as AuraEvent, Key as AuraKey};
use crate::terrain::{MapView, TerrainWorker};
use crate::terrain_view::{self, TerrainView};
use crate::world::{LogObservation, WorldLog};
use crate::{rooms, skin};

mod bottom;
mod combat_overlay;
pub(crate) mod controller;
mod controller_focus;
mod dashboard;
pub(crate) mod focus;
mod focus_cue;
pub(crate) mod icons;
mod interact;
mod navigation;
pub(crate) mod paint;
mod power;
mod settings;
mod single;
mod tips;
mod trackpad;
mod wings;

use combat_overlay::CombatOverlay;
use controller::{Kind as WheelKind, wheel};
use controller_focus::PadFocus;
use dashboard::{Dashboard, Mode as DashboardMode};
pub(crate) use navigation::{Commands, surface::collection_grid};
use navigation::{Navigation, PauseWheel, Screens, WheelControl, context};
use power::{Power, PowerAction};

const REFERENCE_LAYOUT_SIZE: Size = Size::new(760.0, 662.0);
fn layout_scale(size: Size, overlay: bool) -> f32 {
    let reference = if overlay {
        single::SIZE
    } else {
        REFERENCE_LAYOUT_SIZE
    };
    let fit = (size.width / reference.width).min(size.height / reference.height);
    if overlay { fit } else { fit.max(1.) }
}

const TITLE: &str = "Respec Companion";
const WAITING_MESSAGE: &str = "Waiting for the world.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Home,
    HomeMenu,
    EditHome(EditorOrigin),
    Settings,
    Room(Room),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditorOrigin {
    Dashboard,
    Settings,
}

impl EditorOrigin {
    fn return_page(self) -> Page {
        match self {
            Self::Dashboard => Page::Home,
            Self::Settings => Page::Settings,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Room {
    key: &'static str,
    title: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PauseTool {
    TrackPad,
    Keyboard,
}

impl PauseTool {
    fn label(self) -> &'static str {
        match self {
            Self::TrackPad => "Track Pad",
            Self::Keyboard => "Keyboard",
        }
    }
}

const SOCIAL: Room = Room {
    key: "social",
    title: "Social",
};
const COLLECTIONS: Room = Room {
    key: "collections",
    title: "Collections",
};
const LEGACY: Room = Room {
    key: "legacy",
    title: "Legacy",
};
const TALENTS: Room = Room {
    key: "talents",
    title: "Talents",
};
const BUFFS: Room = Room {
    key: "buffs",
    title: "Buffs",
};
const MAP: Room = Room {
    key: "map",
    title: "Map",
};
const CHAT: Room = Room {
    key: "chat",
    title: "Chat",
};
const CALENDAR: Room = Room {
    key: "calendar",
    title: "Calendar",
};
const NPC: Room = Room {
    key: "npc",
    title: "Game window",
};
const BAGS: Room = Room {
    key: "bags",
    title: "Bags",
};
const PROFESSIONS: Room = Room {
    key: "professions",
    title: "Professions",
};
const QUESTS: Room = Room {
    key: "quests",
    title: "Quests",
};
const SPELLBOOK: Room = Room {
    key: "spellbook",
    title: "Spellbook",
};
const LEFT_ROOMS: &[Room] = &[
    MAP,
    QUESTS,
    SPELLBOOK,
    TALENTS,
    PROFESSIONS,
    Room {
        key: "groupfinder",
        title: "Group Finder",
    },
];
const CONTROLLER: Room = Room {
    key: "controller",
    title: "Controller",
};
const MACROS: Room = Room {
    key: "macros",
    title: "Macros",
};
const CHARACTER: Room = Room {
    key: "character",
    title: "Character",
};
const RIGHT_ROOMS: &[Room] = &[CHARACTER, BAGS, CONTROLLER, SOCIAL, MACROS];

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Display {
    Upper,
    Lower,
    Windowed,
    #[serde(skip)]
    GamingMode,
    #[serde(skip)]
    GameOverlay,
    #[serde(skip)]
    Single,
}

impl Display {
    fn name(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Upper => "upper",
            Self::Lower => "lower",
            Self::Windowed => "windowed",
            Self::GameOverlay => "game-overlay",
            Self::GamingMode => "gaming-mode",
        }
    }
}

impl std::fmt::Display for Display {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Single => "Single screen",
            Self::Upper => "Upper display",
            Self::Lower => "Lower display",
            Self::Windowed | Self::GameOverlay => "Windowed",
            Self::GamingMode => "Gaming Mode",
        })
    }
}

#[derive(Debug, Clone)]
enum Message {
    Opened(window::Id),
    Window(window::Id, window::Event),
    WingsHandle(window::Id, Option<u32>),
    Shaped(Result<(), String>),
    Single(single::Event),
    Focused(bool),
    HudWindowConfirmed(Display, bool, Option<platform::UpperOutput>),
    Monitors(u32),
    Resized(Size),
    ScaleFactor(f32),
    Pause(WheelControl),
    ReadMenu(crate::input_controls::context::Unit),
    Context(context::Touch),
    FaceLeft,
    FaceTop,
    ChangeRoom(bool),
    Command(PadPress),
    Routed(pad_link::Packet),
    OpenPolestar,
    Power(PowerAction),
    GameExited,
    Wheel(wheel::Action),
    Key(Named, keyboard::Modifiers, bool),
    CapturedKeyRelease(Named, keyboard::Modifiers),
    Close,
    Animate,
    Frame,
    Tick,
    PadModifiers(Option<PadModifiers>),
    CheckNavigationArt,
    VelaStatusTick,
    Pick(Page),
    Show(Page),
    Back,
    KeyboardToggle,
    Keyboard(game_keyboard::Message),
    TrackPad(trackpad::Message),
    Tool(PauseTool),
    Settings(settings::Event),
    Bottom(bottom::Event),
    TouchCast(TouchCast),
    CombatCast(Instant, TouchCast),
    Belt(dashboard::belt::Event),
    Room(rooms::Message),
    Interact(u64, crate::input_controls::interact::Action),
    Hold(u64, interact::Edge),
    ToggleCommerce(u64),
    Quantity(u64, crate::world::interact::commerce::Item, u32),
    TipClipped(Option<tips::Clipped>),
    PortraitLoaded(SystemTime, Option<iced::widget::image::Handle>),
    DashboardMap(terrain_view::Message),
}

fn nearby_message(event: rooms::quests::NearbyEvent) -> Message {
    Message::Room(rooms::Message::Quest(rooms::quests::Action::Nearby(event)))
}

impl Message {
    fn runs_while_page_paused(&self) -> bool {
        matches!(
            self,
            Self::Opened(_)
                | Self::Window(..)
                | Self::WingsHandle(..)
                | Self::Focused(_)
                | Self::Frame
                | Self::Tick
                | Self::Routed(_)
                | Self::PadModifiers(_)
                | Self::CheckNavigationArt
                | Self::Close
                | Self::GameExited
                | Self::Resized(_)
                | Self::ScaleFactor(_)
                | Self::HudWindowConfirmed(..)
                | Self::Monitors(_)
                | Self::Shaped(_)
                | Self::TipClipped(_)
                | Self::PortraitLoaded(..)
                | Self::Room(rooms::Message::JournalPortraitsLoaded(_))
        ) || matches!(self, Self::Settings(event) if event.is_background_result())
    }
}

pub fn run(
    flavor: PathBuf,
    display: Option<String>,
    assets: PathBuf,
    game_controls: bool,
    padding_log: Option<File>,
    vela_status: Option<vela::StatusFile>,
) -> Result<bool, String> {
    let settings = settings::State::new(vela_status);
    let initial_display = match display.as_deref() {
        Some("upper") => Display::Upper,
        Some("single") => Display::Single,
        Some("windowed") => Display::Windowed,
        Some("gaming-mode") => Display::GamingMode,
        _ => Display::Lower,
    };
    let display = if display.is_none() {
        settings.prefs.display.unwrap_or(initial_display)
    } else {
        initial_display
    };
    if display == Display::GamingMode {
        platform::require_bottom_display().map_err(|error| error.to_string())?;
        platform::pause_bottom_shell().map_err(|error| error.to_string())?;
    }
    let size = match display {
        Display::Single => platform::overlay::size()?,
        Display::GamingMode => platform::wayland_output_size().unwrap_or(REFERENCE_LAYOUT_SIZE),
        _ => REFERENCE_LAYOUT_SIZE,
    };
    let quit_launcher = Rc::new(Cell::new(false));
    let exit = Rc::clone(&quit_launcher);
    iced::daemon(
        |c: &Companion, id| {
            if id == c.window {
                TITLE.to_owned()
            } else {
                "Respec Wings".to_owned()
            }
        },
        Companion::update,
        Companion::view,
    )
    .theme(|companion: &Companion, _: window::Id| {
        companion.settings.theme.presentation.theme.clone()
    })
    .style(|companion, theme| {
        use iced::application::DefaultStyle;
        let mut style = theme.default_style();
        if companion.display == Display::Single {
            style.background_color = if single::pod(companion.page) {
                Color::BLACK.scale_alpha(0.12)
            } else {
                Color::TRANSPARENT
            };
        }
        style
    })
    .scale_factor(|companion, _| f64::from(companion.ui_scale))
    .subscription(Companion::subscription)
    .run_with(move || {
        let (mut companion, startup) = Companion::new(
            flavor,
            display,
            initial_display,
            assets,
            game_controls,
            padding_log,
            size,
            settings,
        );
        companion.quit_launcher = exit;
        (companion, startup)
    })
    .map_err(|error| error.to_string())?;
    Ok(quit_launcher.get())
}

#[derive(Default)]
struct DungeonVisit {
    map: Option<u32>,
    pending: bool,
    before: Option<Page>,
}

impl DungeonVisit {
    fn observe(&mut self, map: Option<u32>, blocked: bool) -> Option<Page> {
        if self.map != map {
            self.map = map;
            self.pending = map.is_some() || self.before.is_some();
        }
        if blocked || !self.pending {
            return None;
        }
        self.pending = false;
        if map.is_some() {
            Some(Page::Room(MAP))
        } else {
            self.before.take()
        }
    }

    fn moved(&mut self) {
        self.pending = false;
        self.before = None;
    }
}

struct Companion {
    window: window::Id,
    display: Display,
    initial_display: Display,
    monitor_count: u32,
    single: single::State,
    viewport: Size,
    ui_scale: f32,
    assets: PathBuf,
    log_path: PathBuf,
    screenshots: PathBuf,
    log: WorldLog,
    loading: LoadingScene,
    button_art: skin::ButtonArt,
    page: Page,
    dungeon_visit: DungeonVisit,
    before_npc: Option<Page>,
    settings: settings::State,
    dashboard: Dashboard,
    combat_overlay: CombatOverlay,
    wings: wings::Layer,
    keyboard: Keyboard,
    trackpad: trackpad::Trackpad,
    rooms: rooms::RoomState,
    interact: interact::State,
    tips: tips::State,
    terrain: Option<TerrainWorker>,
    icons: Rc<icons::LiveIcons>,
    dashboard_map: TerrainView,
    room_map: TerrainView,
    controls: Option<InputControls>,
    controls_status: String,
    closing_at: Option<Instant>,
    managed: bool,
    quit_launcher: Rc<Cell<bool>>,
    power: Power,
    pad: Option<PadInput>,
    focused: bool,
    pad_focus: PadFocus,
    pad_link: Option<pad_link::Link>,
    last_turn: u32,
    upper_arrow: Option<platform::overlay::FocusArrow>,
    navigation: Navigation,
    pending_navigation_art: Option<PathBuf>,
    pause: PauseWheel,
    context: Option<context::Wheel>,
    controller: controller::State,
    wheel: Option<wheel::Active>,
    wheel_keys: HashSet<WheelKind>,
    spellbook_keys: HashMap<Named, rooms::SpellbookGesture>,
    spellbook_pad: [Option<rooms::SpellbookGesture>; 2],
}

impl Companion {
    fn new(
        flavor: PathBuf,
        display: Display,
        initial_display: Display,
        assets: PathBuf,
        game_controls: bool,
        padding_log: Option<File>,
        size: Size,
        mut settings: settings::State,
    ) -> (Self, Task<Message>) {
        let overlay = display == Display::Single;
        let ui_scale = layout_scale(size, overlay);
        let mut window_settings = window::Settings {
            size,
            icon: Some(skin::WINDOW_ICON.clone()),
            platform_specific: window::settings::PlatformSpecific {
                application_id: skin::APP_ID.into(),
                ..Default::default()
            },
            exit_on_close_request: false,
            ..Default::default()
        };
        if overlay {
            window_settings.visible = false;
            window_settings.transparent = true;
            window_settings.decorations = false;
            window_settings.position = window::Position::Specific(iced::Point::ORIGIN);
            window_settings.platform_specific.override_redirect = true;
            window_settings.level = window::Level::AlwaysOnTop;
        }
        let (window, opened) = window::open(window_settings);
        let log_path = flavor.join("Logs/General.log");
        let mut log = WorldLog::new(log_path.clone());
        if let Some(padding_log) = padding_log {
            log.reclaim_session_padding(padding_log);
        }
        let screenshots = flavor.join("Screenshots");
        let addons = flavor.join("Interface/AddOns");
        let mut loading = LoadingScene::new(&assets);
        let game_root = flavor.parent().unwrap_or(&flavor);
        let override_pack = std::env::var_os("DSF_ART_DIR").map(PathBuf::from);
        let (pack, pending_navigation_art) = if override_pack.is_some() {
            (override_pack, None)
        } else {
            match crate::art::cached_art_path(game_root) {
                Some(pack) if crate::art::pack_ready(&pack) => (Some(pack), None),
                pending => (None, pending),
            }
        };
        loading.set_art(pack.as_deref());
        settings.load_ground(pack.as_deref());
        let button_art = skin::ButtonArt::load(pack.as_deref(), ui_scale);
        let fonts = Task::batch([
            crate::skin::load_fonts(pack.as_deref()),
            iced::font::load(
                include_bytes!("../thirdparty/eb-garamond/EBGaramond-Bold.ttf").as_slice(),
            )
            .discard(),
        ]);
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
        let atlas = crate::art::dungeons::Atlas::start(game_root, &assets);
        let terrain = assets
            .join("harvest/respec-casc-read")
            .is_file()
            .then(|| TerrainWorker::start(game_root, &assets).ok())
            .flatten();
        let icons = Rc::new(icons::LiveIcons::new(terrain.is_some()));
        let dashboard = Dashboard::new(&assets, pack.as_deref(), Rc::clone(&icons), ui_scale);
        let navigation = Navigation::new(&assets, pack);
        let controller = controller::State::new();
        let pause = PauseWheel::new(&assets, controller.display());
        let trackpad = trackpad::Trackpad::new(flavor.clone(), &assets, game_controls);
        let keyboard = Keyboard::new(flavor, &assets, game_controls);
        (
            Self {
                window,
                display,
                initial_display,
                monitor_count: platform::monitor_count(),
                single: Default::default(),
                viewport: size * ui_scale.recip(),
                ui_scale,
                assets,
                log,
                log_path,
                screenshots,
                loading,
                button_art,
                page: Page::Home,
                dungeon_visit: Default::default(),
                before_npc: None,
                settings,
                dashboard,
                combat_overlay: CombatOverlay::default(),
                wings: Default::default(),
                keyboard,
                trackpad,
                interact: Default::default(),
                tips: Default::default(),
                rooms: rooms::RoomState::new(Rc::clone(&icons), addons, atlas),
                terrain,
                icons,
                dashboard_map: TerrainView::new(ui_scale),
                room_map: TerrainView::new(ui_scale),
                controls,
                controls_status,
                closing_at: None,
                managed: game_controls,
                quit_launcher: Rc::default(),
                power: Power::Idle,
                pad: (display != Display::GamingMode).then(PadInput::new),
                focused: false,
                pad_focus: PadFocus::Game,
                pad_link: (game_controls && display == Display::GamingMode)
                    .then(pad_link::Link::inherited)
                    .flatten(),
                last_turn: 0,
                upper_arrow: None,
                navigation,
                pending_navigation_art,
                pause,
                context: None,
                controller,
                wheel: None,
                wheel_keys: HashSet::new(),
                spellbook_keys: HashMap::new(),
                spellbook_pad: [None; 2],
            },
            Task::batch([opened.map(Message::Opened), fonts]),
        )
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![
            iced::time::every(Duration::from_millis(
                if self.dashboard.charging()
                    || self.interact.charging()
                    || self.dashboard.editor.animating()
                    || (self.tips.clipped.is_some()
                        && self
                            .controls
                            .as_ref()
                            .is_some_and(|c| c.tip_axis(Instant::now()).abs() > 0.25))
                {
                    33
                } else if self.pad_focus.active()
                    || (self.page == Page::Room(SPELLBOOK)
                        && self
                            .controls
                            .as_ref()
                            .is_some_and(InputControls::spell_request_pending))
                {
                    50
                } else {
                    150
                },
            ))
            .map(|_| Message::Tick),
            platform::termination().map(|()| Message::Close),
            event::listen_with(|event, status, id| match event {
                iced::Event::Window(
                    event @ (window::Event::CloseRequested
                    | window::Event::Resized(_)
                    | window::Event::Closed
                    | window::Event::Focused
                    | window::Event::Unfocused),
                ) => Some(Message::Window(id, event)),
                iced::Event::Keyboard(keyboard::Event::KeyPressed {
                    key: Key::Named(key),
                    modifiers,
                    ..
                }) if status == event::Status::Ignored => Some(Message::Key(key, modifiers, true)),
                iced::Event::Keyboard(keyboard::Event::KeyPressed {
                    key: Key::Character(key),
                    modifiers,
                    ..
                }) if status == event::Status::Ignored && modifiers.is_empty() => {
                    match key.as_str() {
                        "-" => Some(Message::Pause(WheelControl::Power)),
                        "[" => Some(Message::Command(PadPress::PageLeft)),
                        "]" => Some(Message::Command(PadPress::PageRight)),
                        "x" => Some(Message::FaceLeft),
                        "y" => Some(Message::FaceTop),
                        _ => None,
                    }
                }
                iced::Event::Keyboard(keyboard::Event::KeyReleased {
                    key: Key::Named(key),
                    modifiers,
                    ..
                }) => Some(if status == event::Status::Ignored {
                    Message::Key(key, modifiers, false)
                } else {
                    Message::CapturedKeyRelease(key, modifiers)
                }),
                _ => None,
            }),
        ];
        if self.managed {
            subscriptions.push(platform::game_exit_signal().map(|()| Message::GameExited));
            if self.display == Display::GamingMode
                && self.controls.is_some()
                && self.closing_at.is_none()
            {
                subscriptions.push(platform::log_changes(&self.log_path).map(|()| Message::Tick));
            }
        }
        if self.vela_status_visible() {
            subscriptions
                .push(iced::time::every(Duration::from_secs(1)).map(|_| Message::VelaStatusTick));
        }
        if self.closing_at.is_none() {
            if let Some(link) = &self.pad_link {
                subscriptions.push(link.events().map(Message::Routed));
            }
            subscriptions.push(platform::pad_modifiers().map(Message::PadModifiers));
        }
        if self.pending_navigation_art.is_some() && self.closing_at.is_none() {
            subscriptions.push(
                iced::time::every(Duration::from_secs(1)).map(|_| Message::CheckNavigationArt),
            );
        }
        if self.animating() {
            subscriptions.push(iced::window::frames().map(|_| Message::Frame));
        } else if self.closing_at.is_none()
            && self.power == Power::Idle
            && !self.settings.prefs.lighter
            && !self.reduced_motion()
            && (((self.page == Page::Home || self.inline_guide_map())
                && self.dashboard_map.guide_animating())
                || (self.page == Page::Room(MAP)
                    && self.rooms.quest_room("map")
                    && self.room_map.guide_animating()))
        {
            subscriptions
                .push(iced::time::every(Duration::from_millis(50)).map(|_| Message::Frame));
        }
        if self.display == Display::Single {
            return Subscription::batch(subscriptions);
        }
        if self.closing_at.is_none() && self.display != Display::GamingMode {
            subscriptions.push(
                iced::time::every(Duration::from_secs(2))
                    .map(|_| Message::Monitors(platform::monitor_count())),
            );
        }
        if self.closing_at.is_none()
            && self.wheel.is_none()
            && !self.log.world.in_world
            && matches!(self.page, Page::Home | Page::HomeMenu)
        {
            subscriptions.push(self.loading.frames().map(|_| Message::Animate));
        }
        Subscription::batch(subscriptions)
    }

    fn animating(&self) -> bool {
        if self.closing_at.is_some() {
            return false;
        }
        if !self.log.world.in_world {
            return self.binding() && self.rooms.book.moving();
        }
        let visible = self.power == Power::Idle
            && self.wheel.is_none()
            && self.context.is_none()
            && self.pause_tool().is_none();
        let separate = self.display != Display::Single;
        let combat_overlay = self.combat_overlay.blocks_page();
        let home = combat_overlay
            || (visible && separate && matches!(self.page, Page::Home | Page::HomeMenu));
        let cast = visible && separate && !matches!(self.page, Page::EditHome(_));
        self.dashboard.animating(
            home,
            cast || combat_overlay,
            self.settings.bottom.preferences(),
        ) || self.combat_overlay.moving()
            || self.navigation.compact.moving()
            || self.navigation.reveal.moving()
            || self.navigation.panel.moving()
            || self.pause.lift.moving()
            || self.dashboard.flash.moving()
            || (visible && (home || !separate) && self.dashboard_map.minimap_animating())
            || self.interact.charging()
            || self.single.animating()
            || (visible
                && self.page == Page::Room(SPELLBOOK)
                && self.rooms.book.moving()
                && self.rooms.book.binding(&self.log.world.fields))
    }

    fn animate_frame(&mut self) -> Task<Message> {
        let now = Instant::now();
        let moving_wings = self.dashboard.top.moving();
        self.dashboard.frame(now);
        self.navigation.compact.tick(now);
        self.navigation.reveal.tick(now);
        self.navigation.panel.tick(now);
        self.dashboard.flash.tick(now);
        self.pause.lift.tick(now);
        self.rooms.book.frame(now);
        let paused = self.combat_overlay.blocks_page();
        self.combat_overlay.tick(now);
        if paused && !self.combat_overlay.blocks_page() {
            self.sync_local_pad();
        }
        if self.display == Display::Single && self.single.finish_fades(now) {
            return self.sync_overlay();
        }
        if moving_wings {
            return self.sync_wings_frame();
        }
        Task::none()
    }

    fn sync_combat_overlay(&mut self) {
        let was_paused = self.combat_overlay.blocks_page();
        if self.display == Display::Single
            || self.pad_focus.direct()
            || !self.log.world.in_world
            || self.power != Power::Idle
            || self.closing_at.is_some()
        {
            self.combat_overlay = CombatOverlay::default();
        } else {
            let obscured = self.page != Page::Home
                || self.covered()
                || self.wheel.is_some()
                || self.context.is_some()
                || self.pause_tool().is_some()
                || self.dashboard.editor.is_interacting()
                || self.rooms.chat.menu_open();
            let combat = self.log.world.fields["actionbar"]["hudS"]["c"]
                .as_bool()
                .unwrap_or_else(|| single::combat(&self.log.world));
            let active = combat && (was_paused || obscured);
            if self.combat_overlay.show(active, Instant::now()) {
                self.interact.cancel_hold();
                self.interact.down = None;
                self.interrupt_chat();
                self.wheel_keys.clear();
                self.clear_spellbook_input();
                if let Some(wheel) = &mut self.wheel {
                    wheel.input.cancel_press();
                }
                if let Some(context) = &mut self.context {
                    context.cancel_press();
                }
                if let Some(controls) = &mut self.controls {
                    controls.clear_touch_placement();
                }
            }
        }
        if was_paused != self.combat_overlay.blocks_page() {
            self.sync_local_pad();
        }
    }

    fn touch_cast(&mut self, cell: TouchCast) {
        if let Some(controls) = &mut self.controls
            && let Err(error) = controls.touch_cast(cell)
        {
            eprintln!("Respec touch cast: {error}");
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let opened = matches!(message, Message::Opened(id) if self.window == id);
        let vela_tick = matches!(message, Message::VelaStatusTick);
        let presentation =
            vela_tick || matches!(message, Message::Frame | Message::PadModifiers(_));
        let vela_visible = self.vela_status_visible();
        let covered = self.covered();
        let layer = self.dashboard.active_layer;
        let focus = self.pause.focus;
        let page = self.page;
        let panel = (!presentation && !self.reduced_motion() && self.display != Display::Single)
            .then(|| self.panel());
        let owned = self.pad_focus.active();
        let mut task = self.handle(message);
        if self.display == Display::GamingMode && owned != self.pad_focus.active() {
            self.upper_arrow = if self.pad_focus.active() {
                self.upper_arrow.take().or_else(|| {
                    platform::overlay::FocusArrow::show(focus_cue::arrow)
                        .inspect_err(|error| eprintln!("Controller pointer unavailable: {error}"))
                        .ok()
                })
            } else {
                None
            };
        }
        if layer != self.dashboard.active_layer {
            self.dashboard.flash.replay(!self.reduced_motion());
        }
        if focus != self.pause.focus {
            self.pause.lift.replay(!self.reduced_motion());
        }
        if self.page == page && panel.is_some_and(|old| old != self.panel()) {
            self.navigation.panel.replay(!self.reduced_motion());
        }
        if (!vela_visible || vela_tick) && self.vela_status_visible() {
            self.settings.refresh_vela_status();
        }
        if presentation {
            return task;
        }
        self.sync_combat_overlay();
        if covered != self.covered() {
            self.clear_spellbook_input();
        }
        if self.display == Display::Single && covered != self.covered() {
            task = task.chain(if covered {
                self.focus_page()
            } else {
                focus::clear()
            });
        }
        if self.display == Display::Single
            && (opened || self.single.ready)
            && self.closing_at.is_none()
        {
            return Task::batch([task, self.sync_overlay()]);
        }
        task
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        let message = match message {
            Message::CapturedKeyRelease(key, modifiers) if self.display == Display::Single => {
                Message::Key(key, modifiers, false)
            }
            Message::CapturedKeyRelease(key, _) => {
                self.spellbook_keys.remove(&key);
                return Task::none();
            }
            message => message,
        };
        if self.closing_at.is_some() && !matches!(message, Message::Tick) {
            return Task::none();
        }
        if let Message::CombatCast(started, cell) = message {
            if self.combat_overlay.started == Some(started) {
                self.touch_cast(cell);
            }
            return Task::none();
        }
        if self.combat_overlay.blocks_page() && !message.runs_while_page_paused() {
            return Task::none();
        }
        if !self.covered()
            && let Message::Key(key, _, _) = message
            && self.interact.down == Some(key)
        {
            if matches!(message, Message::Key(_, _, false)) {
                self.interact.down = None;
            }
            return Task::none();
        }
        if self.covered() {
            match message {
                Message::Key(key, modifiers, pressed) => {
                    if !pressed || modifiers.is_empty() {
                        self.modal_key(key, pressed);
                    }
                    return Task::none();
                }
                Message::Interact(..)
                | Message::Hold(..)
                | Message::Quantity(..)
                | Message::ToggleCommerce(..) => {}
                _ if message.runs_while_page_paused() => {}
                _ => return Task::none(),
            }
        }
        if let Message::Key(key @ (Named::PageDown | Named::PageUp), modifiers, true) = message
            && modifiers.is_empty()
            && self.tips.clipped.is_some()
        {
            return self
                .tips
                .scroll(if key == Named::PageDown { 145. } else { -145. });
        }
        match message {
            Message::TipClipped(id) => {
                self.tips.clipped = id;
                Task::none()
            }
            Message::ToggleCommerce(revision) => {
                self.toggle_commerce(revision);
                Task::none()
            }
            Message::Quantity(revision, item, count) => {
                self.interact.quantity(revision, item, count);
                Task::none()
            }
            Message::Hold(revision, edge) => {
                self.hold_edge(revision, edge);
                Task::none()
            }
            Message::Interact(revision, action) => {
                self.modal_action(revision, action);
                Task::none()
            }
            Message::Single(event) => self.single_event(event),
            Message::Shaped(Ok(())) => {
                self.single.shaping = false;
                if self.single.ready {
                    Task::none()
                } else {
                    self.single.ready = true;
                    window::change_mode(self.window, window::Mode::Windowed)
                }
            }
            Message::Shaped(Err(error)) => {
                eprintln!("{error}");
                self.begin_close()
            }
            Message::Opened(_) if self.display == Display::Single => Task::none(),
            Message::Opened(id) if id == self.window => Task::batch([
                platform::place(self.window, self.display.name()).discard(),
                self.focus_page(),
                window::get_size(id).map(Message::Resized),
            ]),
            Message::Opened(_) => Task::none(),
            Message::WingsHandle(id, handle) => self.wings.opened(id, handle),
            Message::Window(id, event) if id != self.window => {
                if event == window::Event::Closed {
                    self.wings.closed(id);
                }
                Task::none()
            }
            Message::Window(_, event) => match event {
                window::Event::Closed | window::Event::CloseRequested => self.begin_close(),
                // Several resize events may be queued at the same old application scale.
                // Query the OS size so applying a resize twice is idempotent.
                window::Event::Resized(_) => window::get_size(self.window).map(Message::Resized),
                window::Event::Focused | window::Event::Unfocused => {
                    self.update(Message::Focused(event == window::Event::Focused))
                }
                _ => Task::none(),
            },
            Message::Focused(focused) => {
                let changed = self.focused != focused;
                self.focused = focused;
                if !focused && !self.combat_overlay.blocks_page() {
                    self.interact.interrupt();
                    self.interact.down = None;
                    self.interrupt_chat();
                }
                if self.pad_focus.direct() {
                    return Task::none();
                }
                if changed
                    && self.pad_focus.active()
                    && !self.combat_overlay.blocks_page()
                    && !self.covered()
                    && (focused || self.power == Power::Idle)
                {
                    self.release_controller();
                    if self.page == Page::HomeMenu && self.power == Power::Idle {
                        return self.show(Page::Home);
                    }
                }
                self.sync_local_pad();
                if !focused && !self.combat_overlay.blocks_page() {
                    self.dashboard.editor.dismiss();
                    self.wheel_keys.clear();
                    self.clear_spellbook_input();
                    if self.power == Power::Idle {
                        return self.close_wheel();
                    }
                }
                Task::none()
            }
            Message::HudWindowConfirmed(display, confirmed, output) => {
                let placement = if display == self.display && confirmed && self.secondary_display()
                {
                    HudPlacement::Companion {
                        minimap: !self.settings.prefs.lighter,
                        controller: self.dashboard.live_hud,
                    }
                } else {
                    HudPlacement::Game
                };
                if let Some(controls) = &mut self.controls {
                    controls.sync_hud(placement);
                }
                self.update_wings(output.filter(|_| display == self.display))
            }
            Message::Monitors(count) => {
                if self.monitor_count == count {
                    return Task::none();
                }
                self.monitor_count = count;
                if self.display == Display::GameOverlay && count < 2 {
                    self.display = Display::Windowed;
                }
                self.sync_wheel_screens();
                platform::place(self.window, self.display.name()).discard()
            }
            Message::Resized(size) => {
                self.dashboard.editor.dismiss();
                if size.width > 0. && size.height > 0. {
                    let single = self.display == Display::Single;
                    if single {
                        self.single.resized();
                    }
                    self.ui_scale = layout_scale(size, single);
                    self.viewport = size * self.ui_scale.recip();
                }
                window::get_scale_factor(self.window).map(Message::ScaleFactor)
            }
            Message::ScaleFactor(scale) => {
                self.dashboard_map.set_pixel_scale(scale * self.ui_scale);
                Task::none()
            }
            Message::ReadMenu(unit) => {
                if self.can_open_context()
                    && let Some(controls) = &mut self.controls
                    && let Err(error) = controls.read_menu(unit)
                {
                    eprintln!("Respec context menu: {error}");
                }
                Task::none()
            }
            Message::Context(pick) => self.context_touch(pick),
            Message::ChangeRoom(forward) => self.change_room(forward),
            Message::Command(press) => self.navigate_pad(press),
            Message::FaceTop
                if matches!(self.page, Page::Room(SPELLBOOK | BAGS) | Page::Settings) =>
            {
                self.navigate_pad(PadPress::FaceTop)
            }
            Message::FaceLeft
                if matches!(self.page, Page::Room(SPELLBOOK | BAGS) | Page::Settings) =>
            {
                self.navigate_pad(PadPress::FaceLeft)
            }
            Message::FaceTop if self.context.is_some() => self.navigate_pad(PadPress::FaceTop),
            Message::Pause(control) if self.page == Page::HomeMenu => self.select_pause(control),
            Message::FaceTop if self.page == Page::HomeMenu => {
                self.select_pause(WheelControl::Screens)
            }
            Message::FaceLeft if self.page == Page::HomeMenu => {
                self.select_pause(WheelControl::EditHome)
            }
            Message::FaceLeft
                if matches!(self.page, Page::Room(SOCIAL | QUESTS)) || self.nearby_surface() =>
            {
                self.navigate_pad(PadPress::FaceLeft)
            }
            Message::FaceTop
                if matches!(self.page, Page::Room(SOCIAL | QUESTS))
                    || (self.display == Display::Single && self.page == Page::Room(MAP)) =>
            {
                self.navigate_pad(PadPress::FaceTop)
            }
            Message::FaceTop | Message::FaceLeft | Message::Pause(_) => Task::none(),
            Message::Power(action) => self.update_power(action),
            Message::GameExited => self.game_reaped(),
            Message::Wheel(action) => self.update_wheel(action),
            Message::Key(key, modifiers, pressed) if self.context.is_some() => {
                self.context_key(key, modifiers, pressed)
            }
            Message::Key(key, modifiers, pressed) => self.key(key, modifiers, pressed),
            Message::CapturedKeyRelease(..) => unreachable!("handled before page input"),
            Message::Close => self.begin_close(),
            Message::Animate => {
                self.loading.advance();
                Task::none()
            }
            Message::Routed(packet) => self.routed_input(packet),
            Message::Tick => Task::batch([self.refresh(), self.poll_controller()]),
            Message::PadModifiers(modifiers) => {
                if !self.pad_focus.direct() {
                    self.controller_modifiers(modifiers);
                }
                Task::none()
            }
            Message::CheckNavigationArt => {
                if let Some(pack) = self
                    .pending_navigation_art
                    .take_if(|pack| crate::art::pack_ready(pack))
                {
                    self.navigation.set_pack(&self.assets, pack);
                }
                Task::none()
            }
            Message::Frame => self.animate_frame(),
            Message::VelaStatusTick => Task::none(),
            Message::Pick(Page::Room(_)) if matches!(self.page, Page::EditHome(_)) => Task::none(),
            Message::Pick(requested) => {
                let page = match (self.page, requested) {
                    (Page::Home, Page::Home) if self.log.world.in_world => Page::HomeMenu,
                    (current, requested) if current == requested => Page::Home,
                    (_, requested) => requested,
                };
                self.show(page)
            }
            Message::Show(Page::Room(_)) if matches!(self.page, Page::EditHome(_)) => Task::none(),
            Message::Show(page) => self.show(page),
            Message::Back => self.back(),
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
                    self.release_controller();
                    return self.focus_page();
                }
                Task::none()
            }
            Message::TrackPad(action) => {
                self.trackpad.update(action);
                if matches!(action, trackpad::Message::Close) {
                    self.release_controller();
                    return self.focus_page();
                }
                Task::none()
            }
            Message::Tool(tool) if self.pause_tool().is_some() => self.open_pause_tool(tool),
            Message::Tool(_) => Task::none(),
            Message::Settings(event) => self.update_settings(event),
            Message::Room(rooms::Message::Quest(rooms::quests::Action::Nearby(event))) => {
                if !self.nearby_surface() {
                    return Task::none();
                }
                self.rooms
                    .quests
                    .nearby_event(event, &self.log.world, self.controls.as_mut());
                self.dashboard.nearby_error = self.rooms.quests.nearby_error().map(str::to_owned);
                if self.rooms.quests.nearby_open() {
                    focus::clear()
                } else if self.page == Page::Home {
                    focus::set("nearby")
                } else {
                    Task::none()
                }
            }
            Message::OpenPolestar => {
                let ps = &self.log.world.docs.polestar;
                if (self.page == Page::Home || self.display == Display::Single)
                    && self.log.world.in_world
                    && self.settings.prefs.polestar.enabled
                    && ps.guide.as_ref().is_some_and(|g| g.have)
                {
                    self.rooms.close_journal();
                    self.rooms.quests.open_polestar(ps);
                    return self.show(Page::Room(QUESTS));
                }
                Task::none()
            }
            Message::Bottom(bottom::Event::TapQuest)
                if self.page == Page::Home
                    && self.log.world.in_world
                    && let Some(key) = self.rooms.professions.tracker.focus() =>
            {
                let owner = self.log.world.fields["professions"]["who"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                self.open_tracked(&owner, key)
            }
            Message::Bottom(event) => self.update_bottom(event),
            Message::Belt(event) => self.belt_event(event),
            Message::TouchCast(cell) => {
                if (self.page == Page::Home || self.can_browse())
                    && self
                        .controls
                        .as_ref()
                        .is_some_and(InputControls::can_touch_cast)
                    && self.wheel.is_none()
                    && self.context.is_none()
                    && self.log.world.in_world
                    && !self.dashboard.editor.editing()
                {
                    self.touch_cast(cell);
                }
                Task::none()
            }
            Message::CombatCast(..) => unreachable!("handled before page input"),
            Message::Room(rooms::Message::Chat(event)) => {
                use rooms::chat::{Menu, Message as Chat};
                let home = self.page == Page::Home
                    && matches!(
                        event,
                        Chat::Menu(Menu::Home) | Chat::Tab(_) | Chat::Close | Chat::Cursor(_)
                    );
                if !self.log.world.in_world || (!home && self.page != Page::Room(CHAT)) {
                    return Task::none();
                }
                let chat = &mut self.rooms.chat;
                let before = chat.preferences().clone();
                let task = chat.update(event, self.controls.as_mut(), self.settings.prefs.typing);
                if chat.preferences() != &before {
                    self.settings.bottom.save_chat(chat.preferences());
                }
                task.map(Message::Room)
            }
            Message::Room(rooms::Message::Aura(event)) => self.aura_event(event),
            Message::Room(message @ rooms::Message::JournalPortraitsLoaded(_)) => self
                .rooms
                .update(message, &self.log.world, self.controls.as_mut())
                .map(Message::Room),
            Message::Room(rooms::Message::Quest(rooms::quests::Action::GuideMap(action))) => {
                self.guide_map(action)
            }
            Message::Room(rooms::Message::Map(event)) if self.inline_guide_map() => {
                self.handle(Message::DashboardMap(event))
            }
            Message::Room(message) => {
                if let Page::Room(room) = self.page {
                    match message {
                        rooms::Message::OpenTracked(owner, key) if room.key == "quests" => {
                            return self.open_tracked(&owner, key);
                        }
                        rooms::Message::Profession(event)
                            if (room == PROFESSIONS
                                || (room.key == "quests"
                                    && matches!(
                                        event,
                                        rooms::professions::Event::Track(_, _, false)
                                    )))
                                && self.log.world.in_world =>
                        {
                            self.rooms.professions.update(
                                event,
                                &self.log.world,
                                self.controls.as_mut(),
                            );
                            self.dashboard
                                .set_task(self.rooms.professions.tracker.home(&self.log.world));
                        }
                        rooms::Message::Macro(event)
                            if room == MACROS && self.log.world.in_world =>
                        {
                            self.rooms.macros.update(
                                event,
                                &self.log.world.fields["macros"],
                                self.controls.as_mut(),
                            );
                        }
                        rooms::Message::Social(event)
                            if room == SOCIAL && self.log.world.in_world =>
                        {
                            let doc = &self.log.world.fields["social"];
                            if let rooms::social::Event::Whisper(sel) = event {
                                if let Some(name) = self.rooms.social.whisper(doc, &sel) {
                                    if let Some(controls) = &mut self.controls {
                                        controls.cancel_chat();
                                    }
                                    self.rooms.chat.whisper(&name);
                                    return self.show(Page::Room(CHAT));
                                }
                                return Task::none();
                            }
                            return self
                                .rooms
                                .social
                                .update(event, doc, self.controls.as_mut())
                                .map(Message::Room);
                        }
                        rooms::Message::Finder(intent)
                            if room.key == "groupfinder" && self.log.world.in_world =>
                        {
                            if let Some(c) = &mut self.controls {
                                c.finder_action(intent);
                            }
                        }
                        rooms::Message::Npc(event) if room == NPC && self.log.world.in_world => {
                            rooms::npc::run(event, &self.log.world, self.controls.as_mut());
                        }
                        rooms::Message::Collections(event)
                            if room == COLLECTIONS && self.log.world.in_world =>
                        {
                            self.rooms.collections.update(
                                event,
                                &self.log.world.docs.collections,
                                self.controls.as_mut(),
                            );
                        }
                        rooms::Message::OpenLegacy if room == TALENTS => {
                            return self.show(Page::Room(LEGACY));
                        }
                        rooms::Message::Legacy(event)
                            if room == LEGACY && self.log.world.in_world =>
                        {
                            self.rooms.legacy.update(
                                event,
                                &self.log.world.docs.legacy,
                                self.controls.as_mut(),
                            );
                        }
                        rooms::Message::CapturePortrait
                            if room.key == "character" && self.log.world.in_world =>
                        {
                            let portrait = &mut self.rooms.portrait;
                            if !portrait.busy() {
                                let result = self
                                    .controls
                                    .as_mut()
                                    .ok_or_else(|| {
                                        std::io::Error::other(tr(
                                            "Start WoW with Respec to capture a character preview.",
                                        ))
                                    })
                                    .and_then(InputControls::capture_portrait);
                                match result {
                                    Ok(requested) => portrait.begin(requested),
                                    Err(error) => portrait.fail(error.to_string()),
                                }
                            }
                        }
                        rooms::Message::Spell(action)
                            if self.log.world.in_world
                                && match action {
                                    crate::input_controls::spellbook::SpellAction::EditButton {
                                        revision,
                                        ..
                                    } => {
                                        room.key == "controller"
                                            && self.log.world.docs.pad_tabs.as_ref().is_some_and(
                                                |c| c.on && c.revision == Some(revision),
                                            )
                                    }
                                    _ => room == SPELLBOOK && !self.rooms.book.local_binding(),
                                } =>
                        {
                            if let Some(controls) = &mut self.controls {
                                let _ = controls.spell_action(action);
                                self.rooms.spell_status = controls.spell_status().into();
                            } else {
                                self.rooms.spell_status = if self.controls_status.is_empty() {
                                    tr("Start WoW with the launcher to bind spells.").into()
                                } else {
                                    self.controls_status.clone()
                                };
                            }
                        }
                        rooms::Message::Book(_) if room != SPELLBOOK => {}
                        rooms::Message::BagBrowse(_) if room != BAGS => {}
                        rooms::Message::BagCommand(intent)
                            if room.key == "bags"
                                && self.log.world.in_world
                                && self.log.world.live_bags =>
                        {
                            if let Some(controls) = &mut self.controls {
                                if intent.selects_slot() && !self.rooms.bag_item_open() {
                                    self.rooms.follow_bag_cursor();
                                }
                                controls.bag_action(intent, &self.log.world.fields["bags"]);
                            }
                        }
                        rooms::Message::OpenSpellWheel if room.key == "controller" => {
                            return self.open_wheel(WheelKind::Spell, false);
                        }
                        rooms::Message::Search(event) if self.log.world.in_world => {
                            self.rooms.update_search(
                                room.key,
                                event,
                                &self.log.world,
                                self.settings.prefs.typing,
                                self.controls.as_mut(),
                            );
                        }
                        rooms::Message::Quest(action) if self.rooms.quest_room(room.key) => {
                            if action.takes_focus() {
                                self.rooms.professions.tracker.release();
                                self.dashboard.set_task(None);
                            }
                            if self.single.sheet != single::Sheet::Closed {
                                self.single.sheet = single::Sheet::Closed;
                                if let Some(controls) = &mut self.controls {
                                    controls.leave_auras();
                                }
                            }
                            return self
                                .rooms
                                .quests
                                .update(room.key, action, &self.log.world, self.controls.as_mut())
                                .map(Message::Room);
                        }
                        rooms::Message::Map(message)
                            if room == MAP
                                || self.rooms.journal_map(&self.log.world.docs).is_some() =>
                        {
                            self.room_map.update(message)
                        }
                        message => {
                            return self
                                .rooms
                                .update(message, &self.log.world, self.controls.as_mut())
                                .map(Message::Room);
                        }
                    }
                }
                Task::none()
            }
            Message::PortraitLoaded(requested, image) => {
                self.rooms.portrait.finish(requested, image);
                Task::none()
            }
            Message::DashboardMap(_)
                if self.page != Page::Home
                    && self.display != Display::Single
                    && !self.inline_guide_map() =>
            {
                Task::none()
            }
            Message::DashboardMap(message) => {
                let step = match message {
                    terrain_view::Message::ExpandGuide => {
                        return self.guide_map(rooms::quests::MapAction::Open(
                            rooms::quests::Origin::Home,
                            false,
                        ));
                    }
                    terrain_view::Message::ZoomIn => -1,
                    terrain_view::Message::ZoomOut => 1,
                    _ => return Task::none(),
                };
                let indoors = self.log.world.fields["map"]["indoors"].as_bool() == Some(true);
                self.settings.bottom.step_minimap_zoom(indoors, step);
                self.refresh_dashboard_map();
                Task::none()
            }
        }
    }

    fn open_tracked(&mut self, owner: &str, key: rooms::professions::Target) -> Task<Message> {
        if !self
            .rooms
            .professions
            .can_open_tracked(&self.log.world, owner, key)
        {
            return Task::none();
        }
        let show = self.show(Page::Room(PROFESSIONS));
        self.rooms.professions.open_tracked(&self.log.world, key);
        show
    }

    fn aura_event(&mut self, event: AuraEvent) -> Task<Message> {
        let in_sheet =
            self.display == Display::Single && self.single.sheet != single::Sheet::Closed;
        if in_sheet && let AuraEvent::Select(key) = event {
            self.single.sheet = single::Sheet::AuraDetail;
            return self.rooms.auras.select(key).map(Message::Room);
        }
        if let AuraEvent::Open(key) = event
            && matches!(self.page, Page::Home | Page::Room(MAP))
            && self.log.world.in_world
        {
            if self.display == Display::Single {
                let open = self.map_sheet(single::Sheet::AuraDetail);
                return open.chain(
                    self.rooms
                        .auras
                        .sync(&self.log.world, rooms::auras::MAP_COLUMN, Some(key))
                        .map(Message::Room),
                );
            }
            let open = self.show(Page::Room(BUFFS));
            let target = self
                .rooms
                .auras
                .sync(&self.log.world, self.viewport, Some(key));
            return open.chain(target.map(Message::Room));
        }
        if self.page != Page::Room(BUFFS) && !in_sheet {
            return Task::none();
        }
        let sheet = &mut self.rooms.auras;
        match event {
            AuraEvent::Open(_) => {}
            AuraEvent::Select(key) => return sheet.select(key).map(Message::Room),
            AuraEvent::Scrolled(offset) => sheet.scrolled(offset),
            AuraEvent::Remove(id) => {
                if sheet.selected == Some(AuraKey::Buff(id))
                    && let Some((auras, _)) = self.log.world.visible_auras()
                    && let Some(controls) = &mut self.controls
                    && controls.can_remove_buff(auras, id)
                {
                    controls.remove_buff(auras, id);
                } else {
                    sheet.details();
                }
            }
            AuraEvent::Close => {
                let page = if sheet.from_map {
                    Page::Room(MAP)
                } else {
                    Page::Home
                };
                return self.show(page);
            }
        }
        Task::none()
    }

    fn poll_log(&mut self) -> bool {
        let mut smart_on = None;
        let mut inventory_changed = false;
        let portrait = &mut self.rooms.portrait;
        let changed = self.log.poll_with(|event| {
            self.interact.observe(&event);
            inventory_changed |= match &event {
                LogObservation::Restart | LogObservation::Invalidated => true,
                LogObservation::Document(doc, _) => {
                    matches!(
                        doc.get("type").and_then(Value::as_str),
                        Some("hello" | "bye")
                    ) || doc.get("bags").is_some_and(|bags| bags["items"].is_array())
                }
            };
            if let LogObservation::Document(doc, _) = &event
                && let Some(on) = crate::launch::smart_mode_seen(doc)
            {
                smart_on = Some(on);
            }
            let Some(controls) = &mut self.controls else {
                return;
            };
            match event {
                LogObservation::Restart => {
                    controls.reset_log();
                    *portrait = Default::default();
                }
                LogObservation::Invalidated => {
                    controls.invalidate_log();
                    portrait.interrupt();
                }
                LogObservation::Document(doc, line) => {
                    controls.observe(doc, line);
                    portrait.observe(doc, line);
                }
            }
        });
        if let Some(on) = smart_on {
            self.settings.note_smart_mode(&self.log_path, on);
        }
        if changed && inventory_changed {
            self.rooms
                .cache_bag_icons(&self.assets, &self.log.world.fields);
        }
        changed
    }

    fn inline_guide_map(&self) -> bool {
        self.page == Page::Room(QUESTS)
            && self.rooms.quest_room("quests")
            && self.rooms.quests.inline_map()
    }

    fn guide_map(&mut self, action: rooms::quests::MapAction) -> Task<Message> {
        use rooms::quests::{MapAction::*, Origin};
        use settings::{Event, Preference};
        let opts = self.settings.prefs.polestar;
        if !opts.enabled || !self.log.world.in_world {
            return Task::none();
        }
        match action {
            Open(origin, layers) => {
                if !self
                    .log
                    .world
                    .docs
                    .polestar
                    .guide
                    .as_ref()
                    .is_some_and(|g| g.have && !g.none)
                {
                    return Task::none();
                }
                let task = if self.page == Page::Room(MAP) {
                    Task::none()
                } else {
                    self.show(Page::Room(MAP))
                };
                self.rooms.quests.expand(origin, layers);
                task
            }
            Return(origin) => {
                self.rooms.quests.collapse();
                match origin {
                    Origin::Guide => {
                        self.rooms
                            .quests
                            .open_polestar(&self.log.world.docs.polestar);
                        self.show(Page::Room(QUESTS))
                    }
                    Origin::Home => self.show(Page::Home),
                    Origin::Map => Task::none(),
                }
            }
            Inline => self.update_settings(Event::Preference(Preference::InlineMap(!opts.inline))),
            Layer(layer) => self.update_settings(Event::Preference(Preference::MapLayer(
                layer,
                !opts.shows(layer),
            ))),
        }
    }

    fn sync_polestar(&mut self) {
        let options = self.settings.prefs.polestar;
        self.rooms.quests.configure(options, &self.log.world);
        self.room_map.sync_guide(options, &self.log.world.docs);
        self.dashboard_map.sync_guide(options, &self.log.world.docs);
        self.dashboard
            .sync_guide(&self.log.world.docs, options.enabled);
        self.dashboard.nearby_available = self.rooms.quests.nearby_available(&self.log.world.docs);
        if !self.dashboard.nearby_available {
            self.rooms.quests.dismiss_nearby();
        }
        self.dashboard.nearby_error = self.rooms.quests.nearby_error().map(str::to_owned);
    }

    fn refresh_dashboard_map(&mut self) {
        let map = &self.log.world.fields["map"];
        let zoom = self
            .settings
            .bottom
            .preferences()
            .minimap_zoom(map["indoors"].as_bool() == Some(true));
        let visible = self.log.world.in_world
            && (self.display == Display::Single
                || self.inline_guide_map()
                || (!matches!(self.page, Page::Room(_)) && !self.settings.prefs.lighter));
        if !visible && self.log.world.in_world && !self.settings.prefs.lighter {
            return;
        }
        self.dashboard_map.refresh_minimap(
            self.terrain.as_ref(),
            if visible { map } else { &Value::Null },
            zoom,
        );
    }

    fn refresh(&mut self) -> Task<Message> {
        let was_in_world = self.log.world.in_world;
        let nearby_was_open = self.rooms.quests.nearby_open();
        let previous_bags = &self.log.world.fields["bagsctl"];
        use crate::input_controls::bags::Mode;
        let was_searching = Mode::parse(previous_bags) == Some(Mode::Search);
        let bags_were_open = previous_bags["on"] == true;
        let was_trashing = previous_bags["trash"] == true;
        let grid_position = |bulk: &Value| (bulk["sel"].as_u64(), bulk["xs"].as_u64());
        let previous_grid = grid_position(&previous_bags["bulk"]);
        let previous_bag_cursor = crate::input_controls::bags::Slot::parse(&previous_bags["cur"]);
        let previous_space = self
            .log
            .world
            .docs
            .interact
            .as_ref()
            .and_then(|d| d.craft.as_ref())
            .and_then(|d| d.cursor.clone());
        let covered = self.covered();
        let npc_open = rooms::npc::window(&self.log.world).is_some();
        let changed = self.poll_log();
        if changed && self.page == Page::Room(SPELLBOOK) {
            self.rooms.book.follow(&self.log.world.fields);
        }
        self.sync_combat_overlay();
        let paused = self.combat_overlay.blocks_page();
        let modal_scroll = self.refresh_modal();
        if covered != self.covered() {
            self.clear_spellbook_input();
            if !covered {
                // The dialog takes the release event away from Hold to Talk.
                self.interrupt_chat();
            }
            self.sync_local_pad();
        }
        let opened = std::mem::take(&mut self.log.world.profession_opened)
            && rooms::professions::active(&self.log.world).is_some();
        if !paused && opened && self.page == Page::Room(PROFESSIONS) {
            self.rooms.professions.enter(&self.log.world);
        }
        if !paused
            && (!self.log.world.in_world || self.log.world.fields["actionbar"]["hudS"]["c"] == true)
        {
            if self.context.take().is_some() {
                self.release_controller();
            }
            self.log.world.docs.polestar.menu = None;
        } else if !paused
            && self.controls.is_none()
            && let Some(menu) = self.log.world.docs.polestar.menu.take()
        {
            self.context = None;
            if !menu.again && menu.valid_unit() && self.can_open_context() {
                self.context = Some(context::Wheel::new(menu));
            }
        }
        if changed && self.page == Page::Room(MACROS) {
            self.rooms.macros.sync(&self.log.world.fields["macros"]);
        }
        if changed || was_in_world != self.log.world.in_world {
            self.sync_polestar();
            self.rooms.professions.tracker.sync(&self.log.world);
            self.dashboard
                .set_task(self.rooms.professions.tracker.home(&self.log.world));
        }
        self.pause.polestar = self.settings.prefs.polestar.enabled
            && self
                .log
                .world
                .docs
                .polestar
                .guide
                .as_ref()
                .is_some_and(|g| g.have);
        self.pause.questie = self
            .log
            .world
            .docs
            .questie
            .header
            .as_ref()
            .is_some_and(|h| h.ok);
        self.pause.legacy_lock =
            rooms::legacy::locked(&self.log.world.docs.legacy).map(str::to_owned);
        let current_bags = &self.log.world.fields["bagsctl"];
        let searching = Mode::parse(current_bags) == Some(Mode::Search);
        if !paused && self.page == Page::Room(BAGS) && searching != was_searching {
            self.rooms
                .bag_search_mode(&self.log.world.fields, searching);
        }
        let bulk = &current_bags["bulk"];
        let follow_grid = if paused {
            Task::none()
        } else if self.page == Page::Room(BAGS)
            && bulk.is_object()
            && previous_grid != grid_position(bulk)
        {
            rooms::follow_disenchant(bulk).map(Message::Room)
        } else if self.page == Page::Room(PROFESSIONS)
            && let Some(space) = self
                .log
                .world
                .docs
                .interact
                .as_ref()
                .and_then(|d| d.craft.as_ref())
            && previous_space != space.cursor
        {
            rooms::professions::follow_space(space).map(Message::Room)
        } else {
            Task::none()
        };
        let bags_opened = !bags_were_open && current_bags["on"] == true;
        let bags_closed = bags_were_open && current_bags["note"] == "left-B";
        if !paused
            && !self.rooms.bag_item_open()
            && (previous_bag_cursor
                != crate::input_controls::bags::Slot::parse(&current_bags["cur"])
                || bags_opened
                || (!was_trashing && current_bags["trash"] == true))
        {
            self.rooms.follow_bag_cursor();
        }

        if let Some(deadline) = self.closing_at {
            if self.ready_to_exit() || Instant::now() >= deadline {
                return iced::exit();
            }
            return Task::none();
        }

        let in_world = self.log.world.in_world;
        let chat = &mut self.rooms.chat;
        let character_changed = (changed || was_in_world != in_world)
            && self
                .settings
                .bottom
                .character_changed(&self.log.world.fields, chat);
        if changed || was_in_world != in_world {
            chat.observe(
                &self.log.world.fields["chat"],
                self.page == Page::Room(CHAT),
            );
            chat.game_words(&self.log.world.fields);
        }
        let before = chat.preferences().talk.clone();
        chat.sync(self.controls.as_mut());
        if chat.preferences().talk != before {
            self.settings.bottom.save_chat(chat.preferences());
        }
        self.keyboard.refresh();
        self.trackpad.refresh();
        if character_changed && self.rooms.book.local_binding() {
            if self.rooms.book.local_saving()
                && let Some(controls) = &mut self.controls
            {
                controls.cancel_spell_request();
            }
            self.rooms.book.leave();
            self.clear_spellbook_input();
        }
        if character_changed || !in_world {
            self.dashboard.editor.dismiss();
        }
        if character_changed || !in_world || self.log.world.docs.cast_layout.is_none() {
            self.settings.cast = None;
        }
        if self.display == Display::Single && !in_world {
            self.single.leave();
        }
        let page_focus = if self.display == Display::Single
            && in_world
            && !single::allowed(self.page, single::combat(&self.log.world))
        {
            self.show(Page::Home)
        } else if let Page::EditHome(origin) = self.page
            && (character_changed || !in_world)
        {
            self.show(origin.return_page())
        } else if paused {
            Task::none()
        } else if !npc_open
            && !self.pad_focus.direct()
            && in_world
            && rooms::npc::window(&self.log.world).is_some()
            && matches!(self.page, Page::Home | Page::Room(_))
            && self.wheel.is_none()
            && !self.keyboard.is_open()
            && !self.trackpad.is_open()
            && self.power == Power::Idle
        {
            self.before_npc = Some(self.page);
            self.release_controller();
            self.show(Page::Room(NPC))
        } else if was_in_world != in_world && self.power != Power::Waiting {
            self.keyboard.close();
            self.trackpad.close();
            self.wheel = None;
            self.settings.game_exit_confirmation = false;
            if self.page == Page::Settings && self.display != Display::Single {
                Task::none()
            } else if self.page == Page::Home {
                self.focus_page()
            } else {
                self.show(Page::Home)
            }
        } else if self.covered() {
            Task::none()
        } else if opened
            && (self.page == Page::Home
                || matches!(self.page, Page::Room(room) if matches!(room.key, "spellbook" | "controller")))
        {
            self.show(Page::Room(PROFESSIONS))
        } else if self.page == Page::Room(NPC) && rooms::npc::window(&self.log.world).is_none() {
            let before = self.before_npc.take().unwrap_or(Page::Home);
            self.show(before)
        } else if self.page == Page::Room(BUFFS) {
            if self.rooms.auras.selected.is_some()
                && self.log.world.visible_auras().is_none_or(|(a, _)| {
                    a.buffs.is_empty() && a.debuffs.is_empty() && a.enchants.is_empty()
                })
            {
                self.aura_event(AuraEvent::Close)
            } else if changed {
                self.rooms
                    .auras
                    .sync(&self.log.world, self.viewport, None)
                    .map(Message::Room)
            } else {
                Task::none()
            }
        } else if self.controller_room()
            && self
                .controls
                .as_ref()
                .is_some_and(|c| c.controller_released() || c.bar_added())
        {
            self.show(Page::Home)
        } else if matches!(self.page, Page::Room(LEGACY | COLLECTIONS | MACROS | CHAT))
            && self.controls.as_mut().is_some_and(InputControls::book_back)
        {
            self.show(Page::Home)
        } else if bags_closed && matches!(self.page, Page::Room(room) if room.key == "bags") {
            self.show(if self.rooms.professions.from_craft() {
                Page::Room(PROFESSIONS)
            } else {
                Page::Home
            })
        } else if bags_opened && self.controls.is_some() && self.page == Page::Home {
            self.show(Page::Room(BAGS))
        } else {
            Task::none()
        };
        let npc_focus = if !paused
            && self.page == Page::Room(NPC)
            && let Some(w) = rooms::npc::window(&self.log.world)
        {
            self.rooms.npc.sync(w).map(Message::Room)
        } else {
            Task::none()
        };
        let dungeon_focus = self.dungeon_navigation();
        let sheet_focus = if changed && self.single.sheet != single::Sheet::Closed {
            let previous = self.rooms.auras.selected;
            let task = self
                .rooms
                .auras
                .sync(&self.log.world, rooms::auras::MAP_COLUMN, None);
            if previous != self.rooms.auras.selected
                && matches!(
                    self.single.sheet,
                    single::Sheet::Auras | single::Sheet::AuraDetail
                )
            {
                self.single.sheet = single::Sheet::Map;
                if let Some(controls) = &mut self.controls {
                    controls.leave_auras();
                }
            }
            task.map(Message::Room)
        } else {
            Task::none()
        };
        if let Some(worker) = &self.terrain {
            worker.observe_map(if in_world {
                &self.log.world.fields["map"]
            } else {
                &Value::Null
            });
        }
        self.refresh_dashboard_map();
        let map = &self.log.world.fields["map"];
        let spot = self.rooms.journal_map(&self.log.world.docs);
        let room_open = self.page == Page::Room(MAP) || spot.is_some();
        self.room_map.refresh(
            self.terrain.as_ref(),
            MapView::Room,
            spot.as_ref()
                .unwrap_or(if room_open && self.rooms.quest_room("map") {
                    map
                } else {
                    &Value::Null
                }),
        );
        let now = Instant::now();
        if was_in_world != in_world || (in_world && changed) {
            self.dashboard
                .update(&self.log.world.fields, &self.log.world.docs, now);
        }
        if in_world {
            self.dashboard.tick(now);
            if !paused {
                self.sync_belt_edit();
            }
            if let Some(terrain) = &self.terrain {
                self.icons.poll(terrain);
            }
        }

        let secondary = self.secondary_display();
        let sync_bag_slot = self.page == Page::Room(BAGS)
            && self.display != Display::Single
            && !paused
            && !self.covered();
        if let Some(controls) = &mut self.controls {
            let arranging = controls.arranging_bar();
            controls.tick(in_world);
            if let Some(result) = controls.take_spell_save_result() {
                self.rooms.book.finish_save(result, &self.log.world.fields);
            }
            if arranging && !controls.arranging_bar() && !controls.spell_status().is_empty() {
                self.dashboard.editor.hint(controls.spell_status());
            }
            controls.advance_professions(&self.log.world);
            if let Some(reply) = controls.skill_reset_reply() {
                self.settings.feedback = match reply {
                    Ok(owner) if self.log.world.fields["professions"]["who"] == owner => {
                        for book in self
                            .log
                            .world
                            .last_books
                            .values_mut()
                            .chain(std::iter::once(&mut self.log.world.fields["recipes"]))
                        {
                            if let Some(book) = book.as_object_mut() {
                                book.remove("fav");
                            }
                        }
                        "Skills and recipe favorites reset. Reload the WoW interface to refresh bindings.".into()
                    }
                    Ok(_) => "WoW confirmed the previous character’s reset.".into(),
                    Err(why) => format!("Skill reset unconfirmed. {why}"),
                };
            }
            if in_world {
                controls.refresh_shop(self.page == Page::HomeMenu && self.pause.shop_page());
                let bottom = &self.settings.bottom;
                let layout = bottom.layout();
                controls.sync_bars(
                    self.controller.display().cooldown_numbers,
                    bottom
                        .has_character()
                        .then_some(crate::input_controls::CombatBars {
                            top: layout.combat == bottom::Combat::Top,
                            cast: layout.cast_top,
                            swing: bottom.preferences().swing_timer,
                            app: self.wings.ready()
                                && self.display == Display::Lower
                                && bottom.preferences().app_wings
                                && secondary,
                        }),
                );
            }
            if self.page == Page::Room(BUFFS) || self.single.sheet == single::Sheet::AuraDetail {
                controls.advance_aura(self.log.world.visible_auras().map(|(a, _)| a));
            }
            if in_world {
                let guide_visible =
                    self.page == Page::Room(QUESTS) && self.rooms.quest_room("quests");
                self.rooms.quests.advance_guide(
                    guide_visible,
                    self.dashboard.guide_card(),
                    self.page == Page::Home
                        || (self.page == Page::Room(MAP) && self.rooms.quest_room("map")),
                    &self.log.world.docs.polestar,
                    controls,
                    now,
                );
            }
            if in_world && room_open {
                self.rooms.quests.keep_route(&self.log.world.docs, controls);
            }
            if in_world {
                controls.advance_bags(
                    &self.log.world.fields["bags"],
                    self.log.world.live_bags && self.page == Page::Room(BAGS),
                );
                if sync_bag_slot
                    && let Some(rooms::Message::BagCommand(intent)) =
                        self.rooms.bag_slot_sync(&self.log.world, controls)
                {
                    controls.bag_action(intent, &self.log.world.fields["bags"]);
                }
            }
            if self.power == Power::Waiting
                && let Some(error) = controls.quit_error()
            {
                self.power = Power::Failed(error.into());
            }
            self.rooms.spell_status = controls.spell_status().into();
            if let Some((requested, error)) = controls.take_portrait_error() {
                self.rooms.portrait.transport_failed(requested, error);
            }
        }
        self.dashboard.nearby_error = self.rooms.quests.nearby_error().map(str::to_owned);
        self.pause.shop_lock = match &self.controls {
            Some(c) => c.shop_lock(),
            None => Some(match &self.log.world.docs.shop {
                Some(crate::world::Shop::Off(line)) => line.to_owned(),
                _ => "Start WoW with Respec to open Shop.".into(),
            }),
        };
        let mut transition = Task::none();
        if in_world
            && !paused
            && let Some(controls) = &mut self.controls
        {
            if self.page == Page::Room(PROFESSIONS)
                && let Some(intent) = controls.take_profession_disenchant()
                && self
                    .rooms
                    .professions
                    .start_disenchant(&self.log.world, intent)
            {
                transition = self.show(Page::Room(BAGS));
            } else if self
                .rooms
                .professions
                .advance_trip(&self.log.world, controls)
            {
                transition = self.show(Page::Room(PROFESSIONS));
            }
        }
        let hud = if self.display == Display::Single && self.single.ready && in_world {
            if let Some(controls) = &mut self.controls {
                controls.sync_single(true);
                controls.sync_hud(HudPlacement::Companion {
                    minimap: true,
                    controller: false,
                });
            }
            Task::none()
        } else if secondary && (self.controls.is_some() || self.dashboard.top.app_capable) {
            let display = self.display;
            if display == Display::GamingMode {
                platform::gamescope_bottom_window(self.window)
                    .map(move |ok| Message::HudWindowConfirmed(display, ok, None))
            } else {
                platform::lower_fullscreen(self.window).map(move |output| {
                    Message::HudWindowConfirmed(display, output.is_some(), output)
                })
            }
        } else {
            self.hud_restored();
            self.update_wings(None)
        };
        let mut navigation = Task::none();
        let mut relayed = false;
        if let Some(controls) = &mut self.controls {
            for press in controls.profession_presses() {
                if self.page != Page::Room(PROFESSIONS) || self.pad_focus.direct() {
                    break;
                }
                navigation = navigation.chain(self.navigate_pad(press));
            }
        }
        if self.page == Page::Room(SOCIAL) {
            self.rooms
                .social
                .sync(&self.log.world.fields["social"], self.controls.as_mut());
        }
        if self.page == Page::Room(COLLECTIONS) {
            self.rooms
                .collections
                .sync(&self.log.world.docs.collections, self.controls.as_mut());
        }
        if matches!(self.page, Page::Room(COLLECTIONS | CHAT))
            && let Some(controls) = &mut self.controls
        {
            let page = self.page;
            for press in controls.book_presses() {
                if self.page != page || self.pad_focus.direct() {
                    break;
                }
                navigation = navigation.chain(self.navigate_pad(press));
            }
        }
        while let Some(event) = self
            .controls
            .as_mut()
            .and_then(InputControls::take_armada_pad)
        {
            if !self.pad_focus.direct() {
                relayed = true;
                let release_only_accept =
                    event == PadEvent::Press(PadPress::Navigate(PadButton::Accept));
                if release_only_accept
                    && self.page == Page::Room(SPELLBOOK)
                    && self.rooms.book.local_reviewing()
                {
                    continue;
                }
                navigation = navigation.chain(self.handle_pad(event));
            }
        }
        if !relayed
            && !self.pad_focus.active()
            && !self.game_has_spellbook_pad()
            && !(self.page == Page::Room(NPC)
                && self.controls.is_some()
                && !self.rooms.npc.search_open()
                && rooms::npc::window(&self.log.world).is_some_and(|w| w.held))
            && !(matches!(
                self.page,
                Page::Room(LEGACY | COLLECTIONS | PROFESSIONS | MACROS | CHAT)
            ) && self.controls.is_some())
            && !(matches!(self.page, Page::Room(room) if room.key == "bags")
                && self.log.world.fields["bagsctl"]["on"] == true
                && self.controls.is_some())
            && let Some((button, down, at)) = self.pad.as_ref().and_then(|pad| {
                pad.take_edge(self.spellbook_pad_input()).or_else(|| {
                    self.quest_repeat()
                        .then(|| {
                            pad.held_direction()
                                .map(|button| (button, true, Instant::now()))
                        })
                        .flatten()
                })
            })
        {
            if self.spellbook_pad_input() && matches!(button, PadButton::Accept | PadButton::Back) {
                if !down || self.rooms.book.accepts_pad_press(at) {
                    navigation = self.spellbook_pad_edge(button, down);
                }
            } else if down {
                let preview_open = self
                    .wheel
                    .as_ref()
                    .is_some_and(|wheel| wheel.preview.is_some());
                let press = match (preview_open, button) {
                    (true, PadButton::Left) => PadPress::PageLeft,
                    (true, PadButton::Right) => PadPress::PageRight,
                    _ => PadPress::Navigate(button),
                };
                navigation = self.navigate_pad(press);
            }
        }
        let portrait = self
            .rooms
            .portrait
            .read(&self.screenshots)
            .map(|(requested, image)| Message::PortraitLoaded(requested, image));
        let journal = if let Page::Room(room) = self.page {
            self.rooms
                .poll_journal(room.key, &self.log.world.docs)
                .map(Message::Room)
        } else {
            Task::none()
        };
        Task::batch([
            page_focus
                .chain(dungeon_focus)
                .chain(transition)
                .chain(navigation),
            modal_scroll,
            self.refresh_tip(),
            sheet_focus,
            hud,
            portrait,
            journal,
            follow_grid,
            npc_focus,
            if nearby_was_open
                && !self.rooms.quests.nearby_open()
                && self.page == Page::Home
                && self.dashboard.nearby_available
            {
                focus::set("nearby")
            } else {
                Task::none()
            },
        ])
    }

    fn dungeon_navigation(&mut self) -> Task<Message> {
        let docs = &self.log.world.docs;
        let map = self.rooms.atlas_run(docs);
        if !self.log.world.in_world {
            self.dungeon_visit = Default::default();
            return Task::none();
        }
        if self.dungeon_visit.before.is_some() && self.rooms.quest_room("map") {
            self.dungeon_visit.moved();
        }
        let blocked = self.combat_overlay.blocks_page()
            || self.wheel.is_some()
            || self.context.is_some()
            || self.dashboard.editor.editing()
            || self.keyboard.is_open()
            || self.trackpad.is_open()
            || matches!(
                self.page,
                Page::Settings
                    | Page::EditHome(_)
                    | Page::HomeMenu
                    | Page::Room(LEGACY | COLLECTIONS | PROFESSIONS | MACROS | CHAT)
            )
            || self
                .controls
                .as_ref()
                .is_some_and(InputControls::busy_in_game)
            || self.log.world.fields["actionbar"]["hudS"]["c"] == true
            || self.log.world.fields["bagsctl"]["on"] == true
            || docs
                .dialogs
                .as_ref()
                .is_some_and(|d| !d.list.is_empty() || !d.rolls.is_empty())
            || docs.interact.as_ref().is_some_and(|d| d.open || d.fighting);
        let Some(next) = self.dungeon_visit.observe(map, blocked) else {
            return Task::none();
        };
        if map.is_none() {
            self.rooms.close_journal();
            return self.show(next);
        }
        let before = self.dungeon_visit.before.unwrap_or(self.page);
        let task = self.show(next);
        self.dungeon_visit.before = Some(before);
        task.chain(self.rooms.open_journal(&self.log.world).map(Message::Room))
    }

    fn controller_room(&self) -> bool {
        matches!(self.page, Page::Room(room) if room.key == "controller")
    }

    fn game_has_spellbook_pad(&self) -> bool {
        let ctl = &self.log.world.fields["spellsctl"];
        self.page == Page::Room(SPELLBOOK)
            && !self.rooms.book.local_binding()
            && crate::input_controls::spellbook::book_room(ctl)
            && ctl["on"] == true
    }

    fn interrupt_chat(&mut self) {
        self.rooms.chat.cancel_talk();
        if let Some(controls) = &mut self.controls {
            controls.cancel_chat();
        }
    }

    fn sync_local_pad(&self) {
        if let Some(pad) = &self.pad {
            pad.set_active(
                self.focused
                    && !self.covered()
                    && !self.combat_overlay.blocks_page()
                    && !self.pad_focus.active()
                    && !((self.controller_room() || self.page == Page::Room(MACROS))
                        && self.controls.is_some()),
            );
        }
    }

    fn can_open_context(&self) -> bool {
        self.log.world.in_world
            && self.page == Page::Home
            && self.power == Power::Idle
            && !self.covered()
            && self.wheel.is_none()
            && self.context.is_none()
            && !self.dashboard.editor.is_interacting()
            && self.pause_tool().is_none()
            && self.log.world.fields["actionbar"]["hudS"]["c"] != true
    }

    fn handle_pad(&mut self, event: PadEvent) -> Task<Message> {
        if self.combat_overlay.blocks_page() {
            match event {
                PadEvent::Released => self.pad_focus = PadFocus::Game,
                PadEvent::Acquired
                | PadEvent::Browse
                | PadEvent::Touch
                | PadEvent::HomeBags
                | PadEvent::Context => {
                    if let Some(controls) = &mut self.controls {
                        controls.close_armada_pad();
                    }
                }
                _ => {}
            }
            return Task::none();
        }
        if self.covered() {
            if event == PadEvent::Released {
                self.pad_focus = PadFocus::Game;
                self.context = None;
            }
            return Task::none();
        }
        match event {
            PadEvent::Browse => {
                if !self.can_browse()
                    || self.keyboard.is_open()
                    || self.trackpad.is_open()
                    || self.power != Power::Idle
                    || self.wheel.is_some()
                {
                    if let Some(controls) = &mut self.controls {
                        controls.close_armada_pad();
                    }
                    return Task::none();
                }
                self.pad_focus = PadFocus::Addon;
                self.sync_local_pad();
                if self.page == Page::Home {
                    self.show(self.navigation.last)
                } else {
                    Task::none()
                }
            }
            PadEvent::HomeBags => {
                if let Some(controls) = &mut self.controls {
                    controls.close_armada_pad();
                }
                Task::none()
            }
            PadEvent::Context => {
                if self.can_open_context()
                    && let Some(menu) = self.log.world.docs.polestar.menu.take()
                    && !menu.again
                    && menu.valid_unit()
                {
                    self.context = Some(context::Wheel::new(menu));
                    self.pad_focus = PadFocus::Addon;
                    self.sync_local_pad();
                    if let Some(controls) = &mut self.controls {
                        controls.clear_touch_placement();
                    }
                } else if let Some(controls) = &mut self.controls {
                    controls.close_armada_pad();
                }
                Task::none()
            }
            PadEvent::Aim(sector) if self.context.is_some() => {
                self.context_action(context::Action::Aim(sector.index()))
            }
            PadEvent::Touch
                if self.display == Display::Single
                    && single::pod(self.page)
                    && !matches!(self.page, Page::Room(BAGS | CHAT))
                    && self.log.world.in_world =>
            {
                self.pad_focus = PadFocus::Addon;
                self.sync_local_pad();
                Task::none()
            }
            PadEvent::Acquired | PadEvent::Touch => {
                if !self.log.world.in_world
                    || self.controller_room()
                    || matches!(self.page, Page::EditHome(_))
                    || self.keyboard.is_open()
                    || self.trackpad.is_open()
                    || (event == PadEvent::Touch && self.page != Page::HomeMenu)
                    || self.power != Power::Idle
                {
                    if let Some(controls) = &mut self.controls {
                        controls.release_armada_pad();
                    }
                    return Task::none();
                }
                self.pad_focus = PadFocus::Addon;
                self.sync_local_pad();
                self.show(Page::HomeMenu)
            }
            PadEvent::Released if self.pad_focus.active() => {
                self.pad_focus = PadFocus::Game;
                self.sync_local_pad();
                if self.context.take().is_some() || self.close_tools() {
                    return self.focus_page();
                }
                self.return_from_relayed_pad()
            }
            PadEvent::Press(press) if self.pad_focus.active() => self.navigate_pad(press),
            PadEvent::Repeat(button) if self.pad_focus.active() && self.quest_repeat() => {
                self.navigate_pad(PadPress::Navigate(button))
            }
            PadEvent::OpenerUp if self.pad_focus.active() && self.page == Page::HomeMenu => {
                if self.controller.rules(WheelKind::Pause).open == controller::Open::Hold {
                    self.close_wheel()
                } else {
                    Task::none()
                }
            }
            PadEvent::Aim(sector)
                if self.pad_focus.active()
                    && self.page == Page::HomeMenu
                    && self.power == Power::Idle =>
            {
                self.pause.aim_stick(sector);
                Task::none()
            }
            PadEvent::Center(sector) if self.pad_focus.active() && self.page == Page::HomeMenu => {
                let picks = self.power == Power::Idle
                    && self.controller.rules(WheelKind::Pause).pick == controller::Pick::Release;
                self.pause
                    .center_stick(sector, picks)
                    .map_or_else(Task::none, |control| self.select_pause(control))
            }
            PadEvent::Shortcut(shortcut)
                if self.pad_focus.active() && self.page == Page::HomeMenu =>
            {
                self.wheel_shortcut(shortcut)
            }
            _ => Task::none(),
        }
    }

    fn return_from_relayed_pad(&mut self) -> Task<Message> {
        if self.game_has_spellbook_pad()
            || matches!(self.page, Page::Room(room) if room.key == "bags")
            || matches!(self.page, Page::Room(room) if room.key == "spellbook")
                && self
                    .controls
                    .as_ref()
                    .is_some_and(InputControls::spell_request_pending)
        {
            Task::none()
        } else {
            self.show(Page::Home)
        }
    }

    fn quest_repeat(&self) -> bool {
        self.wheel.is_none()
            && self.power == Power::Idle
            && matches!(self.page, Page::Room(room) if self.rooms.quest_room(room.key))
    }

    fn navigate_pad(&mut self, press: PadPress) -> Task<Message> {
        if self.covered() || self.combat_overlay.blocks_page() {
            return Task::none();
        }
        use PadPress::Navigate;

        if self.context.is_some() {
            return self.context_action(context::Action::Press(press));
        }
        if self.power != Power::Idle {
            return match press {
                Navigate(PadButton::Back) => self.update_power(PowerAction::Cancel),
                Navigate(PadButton::Accept) => self.update_power(PowerAction::Close),
                _ => Task::none(),
            };
        }
        if self.wheel.is_some() {
            return self.wheel_pad(press);
        }
        if self.nearby_surface() {
            use rooms::quests::NearbyEvent::*;
            if self.rooms.quests.nearby_open() {
                let event = match press {
                    Navigate(PadButton::Up) => Move(true),
                    Navigate(PadButton::Down) => Move(false),
                    Navigate(PadButton::Accept) => Accept,
                    Navigate(PadButton::Back) => Back,
                    PadPress::PageLeft => Page(false),
                    PadPress::PageRight => Page(true),
                    _ => return Task::none(),
                };
                return self.handle(nearby_message(event));
            }
            if press == PadPress::FaceLeft && self.dashboard.nearby_available {
                return self.handle(nearby_message(Open));
            }
        }
        if let Some(tool) = self.pause_tool() {
            return self.navigate_tool(tool, press);
        }
        if let Page::Room(room) = self.page
            && press != Navigate(PadButton::Back)
            && let Some(task) = self.rooms.navigate_search(room.key, press)
        {
            return task.map(Message::Room);
        }
        if self.page == Page::Settings
            && let Some(task) = self.settings_press(press)
        {
            return task;
        }
        if self.can_browse() {
            match press {
                PadPress::Start => return self.open_wheel(WheelKind::Pause, false),
                PadPress::Select => {
                    return self.show(if self.page == Page::Home {
                        self.navigation.last
                    } else {
                        Page::Home
                    });
                }
                PadPress::PageLeft | PadPress::PageRight
                    if matches!(
                        self.page,
                        Page::Home
                            | Page::Settings
                            | Page::Room(CHARACTER | QUESTS | SPELLBOOK | BAGS | SOCIAL)
                    ) && !(self.page == Page::Room(QUESTS)
                        && (!self.rooms.quest_room("quests")
                            || self.rooms.quests.owns_bumpers())) =>
                {
                    return self.change_room(press == PadPress::PageRight);
                }
                _ => {}
            }
        }
        if self.page == Page::Room(BAGS) && self.display != Display::Single {
            if let Some(message) =
                self.rooms
                    .bag_press(press, &self.log.world, self.controls.as_ref())
            {
                return self.update(Message::Room(message));
            }
            if press == Navigate(PadButton::Accept)
                && self
                    .rooms
                    .bag_commands(&self.log.world, self.controls.as_ref())
                    .a
                    .is_none()
            {
                return Task::none();
            }
        }
        if self.page == Page::Room(CHAT) || self.rooms.chat.menu_open() {
            if let Some(event) = self.rooms.chat.navigate(press) {
                return self.update(Message::Room(rooms::Message::Chat(event)));
            }
            if self.rooms.chat.menu_open() {
                return Task::none();
            }
        }
        if self.page == Page::Room(PROFESSIONS)
            && let Some(event) = self.rooms.professions.shortcut(press, &self.log.world)
        {
            return self.update(Message::Room(rooms::Message::Profession(event)));
        }
        if self.page == Page::Room(SOCIAL) {
            if press == Navigate(PadButton::Back) {
                return self.back();
            }
            return self
                .rooms
                .social
                .navigate(
                    press,
                    &self.log.world.fields["social"],
                    self.controls.as_ref(),
                )
                .map(Message::Room);
        }
        if self.page == Page::Room(NPC)
            && self.rooms.npc.search_open()
            && press == Navigate(PadButton::Back)
        {
            return self.back();
        }
        if self.display == Display::Single
            && single::pod(self.page)
            && let Some(task) = self.pod_press(press)
        {
            return task;
        }
        if self.page == Page::Room(SPELLBOOK) {
            if !self.rooms.book.local_binding()
                && self
                    .controls
                    .as_ref()
                    .is_some_and(InputControls::spell_request_pending)
            {
                return Task::none();
            }
            if let Some(message) = self.rooms.book.press(&self.log.world.fields, press) {
                return self.update(Message::Room(message));
            }
            if press != Navigate(PadButton::Back) || self.rooms.book.binding(&self.log.world.fields)
            {
                return Task::none();
            }
        }
        if self.page == Page::Room(COLLECTIONS) {
            if press == Navigate(PadButton::Back) {
                return self.back();
            }
            self.rooms.collections.navigate(
                press,
                &self.log.world.docs.collections,
                self.controls.as_mut(),
            );
            return Task::none();
        }
        if self.page == Page::Room(BUFFS) {
            let button = match press {
                Navigate(PadButton::Back) => return self.back(),
                Navigate(PadButton::Accept) => {
                    if let Some(AuraKey::Buff(id)) = self.rooms.auras.selected {
                        return self.aura_event(AuraEvent::Remove(id));
                    }
                    self.rooms.auras.details();
                    return Task::none();
                }
                PadPress::PageLeft | PadPress::PageRight => {
                    self.rooms.auras.details();
                    if press == PadPress::PageRight {
                        PadButton::Down
                    } else {
                        PadButton::Up
                    }
                }
                Navigate(button) => button,
                _ => return Task::none(),
            };
            return self
                .rooms
                .auras
                .navigate(&self.log.world, self.viewport, button)
                .map(Message::Room);
        }
        if let Page::Room(room) = self.page
            && matches!(room.key, "map" | "quests")
        {
            if self.rooms.quest_room(room.key) {
                if let Some(message) = self.rooms.quests.press(room.key, &self.log.world, press) {
                    return self.update(Message::Room(message));
                }
            } else if press == Navigate(PadButton::Back) {
                return self.back();
            } else if matches!(
                press,
                PadPress::PageLeft
                    | PadPress::PageRight
                    | Navigate(PadButton::Left | PadButton::Right)
            ) && let Some(message) = self.rooms.step_floor(
                &self.log.world.docs,
                matches!(press, PadPress::PageRight | Navigate(PadButton::Right)),
            ) {
                return self.update(Message::Room(message));
            }
        }
        match press {
            Navigate(PadButton::Back) if self.page == Page::Room(BAGS) => self.back(),
            Navigate(PadButton::Back) if self.pad_focus.active() => {
                self.release_controller();
                self.return_from_relayed_pad()
            }
            Navigate(PadButton::Back) => self.back(),
            Navigate(PadButton::Accept) => self.accept(),
            Navigate(PadButton::Up | PadButton::Left) => self.move_focus(true),
            Navigate(PadButton::Down | PadButton::Right) => self.move_focus(false),
            PadPress::PageLeft
            | PadPress::PageRight
            | PadPress::TriggerLeft
            | PadPress::TriggerRight
            | PadPress::Start
            | PadPress::Select
            | PadPress::FaceLeft
            | PadPress::FaceTop
            | PadPress::CancelAim => Task::none(),
        }
    }

    fn accept(&self) -> Task<Message> {
        match self.page {
            Page::Room(_) | Page::Home => Task::batch([
                focus::activate(),
                focus::activate::<rooms::Message>().map(Message::Room),
            ]),
            _ => focus::activate(),
        }
    }

    fn secondary_display(&self) -> bool {
        (self.display == Display::GamingMode
            || (self.display == Display::Lower && self.monitor_count > 1))
            && self.log.world.in_world
    }

    fn begin_close(&mut self) -> Task<Message> {
        self.release_controller();
        self.rooms.book.leave();
        self.rooms.chat.cancel_talk();
        self.close_tools();
        if let Some(controls) = &mut self.controls {
            controls.cancel_settings();
            controls.book_page(None);
            controls.release_armada_pad();
            if matches!(self.page, Page::Room(room) if matches!(room.key, "spellbook" | "controller"))
            {
                controls.leave_spellbook();
            } else if matches!(self.page, Page::Room(room) if room.key == "bags") {
                controls.leave_bags();
            } else if self.page == Page::Room(PROFESSIONS) {
                controls.profession_visit(ProfessionAction::Free);
            }
        }
        if let Some(pad) = &self.pad {
            pad.set_active(false);
        }
        self.closing_at = Some(Instant::now() + HUD_CLOSE_TIME);
        if self.ready_to_exit() {
            return iced::exit();
        }
        window::change_mode(self.window, window::Mode::Hidden)
    }

    fn ready_to_exit(&mut self) -> bool {
        let released = self.controls.as_mut().is_none_or(|controls| {
            let spellbook_released = controls.finish_spellbook();
            let pad_releasing = controls.service_pad_release();
            let tip_releasing = controls.tip_stick(false);
            let single_released = self.display != Display::Single
                || !self.log.world.in_world
                || controls.sync_single(false);
            spellbook_released
                && controls.finish_book()
                && controls.finish_bags()
                && controls.finish_professions(&self.log.world)
                && !pad_releasing
                && !tip_releasing
                && single_released
        });
        released
            && self
                .controls
                .as_mut()
                .is_none_or(InputControls::release_wings)
            && self.hud_restored()
    }

    fn hud_restored(&mut self) -> bool {
        self.controls
            .as_mut()
            .is_none_or(|controls| controls.sync_hud(HudPlacement::Game))
    }

    fn show(&mut self, requested: Page) -> Task<Message> {
        self.rooms.chat.dismiss_menu();
        if requested == Page::Room(CHAT) {
            self.rooms.chat.mark_read();
        }
        let page = if !self.log.world.in_world && requested != Page::Settings {
            Page::Home
        } else {
            requested
        };
        if self.display == Display::Single
            && !single::allowed(page, single::combat(&self.log.world))
        {
            self.single.hint("Unavailable in combat");
            return Task::none();
        }
        if self.page == page {
            return Task::none();
        }
        self.rooms.quests.dismiss_nearby();
        if self.single.sheet != single::Sheet::Closed
            && let Some(controls) = &mut self.controls
        {
            controls.leave_auras();
        }
        self.single.leave();
        if self.context.take().is_some() {
            self.release_controller();
        }
        if let Some(controls) = &mut self.controls {
            controls.clear_touch_placement();
        }
        if page == Page::Room(SOCIAL) {
            self.rooms.social.enter(self.controls.as_mut());
        } else if self.page == Page::Room(SOCIAL)
            && let Some(controls) = &mut self.controls
        {
            controls.clear_social();
        }
        let book = match page {
            Page::Room(MACROS) => {
                self.rooms.macros.sync(&self.log.world.fields["macros"]);
                Some(BookPage::Macros)
            }
            Page::Room(CHAT) => Some(BookPage::Chat),
            Page::Room(LEGACY) => {
                self.rooms.legacy = Default::default();
                self.rooms.legacy.from_talents = self.page == Page::Room(TALENTS);
                Some(BookPage::Legacy)
            }
            Page::Room(COLLECTIONS) => {
                self.rooms.collections = Default::default();
                self.rooms
                    .collections
                    .sync(&self.log.world.docs.collections, None);
                Some(BookPage::Collections)
            }
            _ => None,
        };
        if book.is_some() && !self.pad_focus.direct() {
            self.release_controller();
        }
        if (book.is_some() || matches!(self.page, Page::Room(LEGACY | COLLECTIONS | MACROS | CHAT)))
            && let Some(controls) = &mut self.controls
        {
            controls.book_page(book);
        }
        self.dungeon_visit.moved();
        if self.page == Page::Room(BUFFS)
            && let Some(controls) = &mut self.controls
        {
            controls.leave_auras();
        }
        if self.page == Page::Room(PROFESSIONS)
            && let Some(controls) = &mut self.controls
        {
            controls.profession_visit(
                if page == Page::Room(BAGS) && self.rooms.professions.from_craft() {
                    ProfessionAction::Free
                } else {
                    ProfessionAction::Close
                },
            );
        }
        if page == Page::Room(PROFESSIONS) {
            if !self.pad_focus.direct() {
                self.release_controller();
            }
            if self.page == Page::Room(BAGS) && self.rooms.professions.from_craft() {
                self.rooms.professions.resume();
            } else {
                self.rooms.professions.enter(&self.log.world);
            }
            if let Some(controls) = &mut self.controls {
                controls.profession_visit(
                    if rooms::professions::active(&self.log.world).is_some() {
                        ProfessionAction::Page
                    } else {
                        ProfessionAction::Book
                    },
                );
            }
        }
        if !matches!(page, Page::Room(PROFESSIONS | BAGS)) {
            self.rooms.professions.leave_trip();
        }
        if self.page == Page::Room(NPC) {
            self.before_npc = None;
            self.rooms.npc = Default::default();
            if let Some(c) = &mut self.controls {
                c.leave_npc();
            }
        }
        if page == Page::Room(BUFFS) {
            self.rooms.auras = Default::default();
            self.rooms.auras.from_map = self.page == Page::Room(MAP);
        }
        if let Page::Room(room) = self.page {
            if matches!(room.key, "spellbook" | "controller")
                && let Some(controls) = &mut self.controls
            {
                controls.leave_spellbook();
            } else if room.key == "bags"
                && self.pad_focus.uses_bag_controls()
                && let Some(controls) = &mut self.controls
            {
                if self.log.world.fields["bagsctl"]["note"] != "left-B" {
                    controls.leave_bags();
                }
            }
            self.rooms.chat.cancel_talk();
            self.rooms.leave_room(room.key);
        }
        self.dashboard.editor.dismiss();
        if self.page == Page::Home
            && let Some(controls) = &mut self.controls
            && controls.arranging_bar()
        {
            controls.cancel_spell_request();
        }
        self.close_tools();
        self.wheel = None;
        self.power = Power::Idle;
        if self.page == Page::Settings {
            self.settings.bottom.dismiss_confirmation();
            self.settings.cast = None;
            self.settings.game_exit_confirmation = false;
        }
        if matches!(self.page, Page::EditHome(_)) {
            self.settings.bottom.close_editor();
        }
        if matches!(page, Page::Room(room) if room.key == "controller") {
            if !self.pad_focus.direct() {
                self.pad_focus = PadFocus::Game;
            }
            self.rooms.spell_status.clear();
            if let Some(controls) = &mut self.controls {
                controls.enter_controller();
            }
        }
        if page == Page::Room(SPELLBOOK) {
            self.rooms.book.follow(&self.log.world.fields);
            self.rooms.spell_status.clear();
            if let Some(controls) = &mut self.controls {
                controls.enter_spellbook();
            }
        }
        if page == Page::Room(BAGS) {
            if self.display == Display::Single {
                self.release_controller();
            }
            self.rooms.follow_bag_cursor();
            use crate::input_controls::bags::Mode;
            if Mode::parse(&self.log.world.fields["bagsctl"]) == Some(Mode::Search) {
                self.rooms.bag_search_mode(&self.log.world.fields, true);
            }
            if self.pad_focus.uses_bag_controls()
                && let Some(controls) = &mut self.controls
            {
                controls.enter_bags();
            }
        }
        let capture_pod =
            self.display == Display::Single && matches!(page, Page::Room(MAP | QUESTS));
        let from_menu = self.pad_focus.active()
            && self.page == Page::HomeMenu
            && matches!(page, Page::Room(_) | Page::Settings | Page::EditHome(_));
        if (capture_pod || from_menu)
            && !self.pad_focus.direct()
            && let Some(controls) = &mut self.controls
        {
            controls.set_armada_pad_phase(PadPhase::Room);
        } else if self.page != Page::HomeMenu && page == Page::Home {
            self.release_controller();
        }
        self.clear_spellbook_input();
        self.navigation
            .enter(self.page, page, !self.reduced_motion());
        self.page = page;
        if page == Page::Home || self.inline_guide_map() {
            self.refresh_dashboard_map();
        }
        self.sync_local_pad();
        if page == Page::HomeMenu {
            if !self.pad_focus.direct()
                && let Some(controls) = &mut self.controls
            {
                controls.set_armada_pad_phase(PadPhase::Wheel);
            }
            self.pause.direct = self.pad_focus.direct();
            self.pause.open();
            self.sync_wheel_screens();
            self.wheel = Some(self.new_wheel(WheelKind::Pause, false));
        }
        if page == Page::Room(BUFFS) {
            self.rooms
                .auras
                .sync(&self.log.world, self.viewport, None)
                .map(Message::Room)
        } else if page == Page::Settings {
            self.settings.enter(&self.log_path)
        } else {
            self.focus_page()
        }
    }

    fn focus_page(&self) -> Task<Message> {
        let id = match self.page {
            Page::Home if self.trackpad.is_open() => "trackpad-close",
            Page::Home if self.pause_tool() == Some(PauseTool::Keyboard) => return Task::none(),
            Page::Home if self.keyboard.is_open() => "keyboard-close",
            Page::Home if self.display == Display::Single => "single-home",
            Page::Room(CHAT) if self.display == Display::Single => rooms::chat::POD_TYPE_FOCUS,
            // Quests and Map drive a model cursor. Unfocus the underlying hub.
            Page::Room(MAP | QUESTS) if self.display == Display::Single => "single-cursor",
            Page::Home if self.log.world.in_world => "dashboard-zone",
            Page::Home => "waiting-menu",
            Page::Settings => return self.settings.focus(),
            Page::EditHome(_) => "edit-home-cancel",
            Page::HomeMenu => return Task::none(),
            Page::Room(room) if matches!(room.key, "map" | "quests") => {
                return Task::none();
            }
            Page::Room(_) => return focus::clear(),
        };
        focus::set(id)
    }

    fn nearby_surface(&self) -> bool {
        self.log.world.in_world
            && (self.page == Page::Home
                || (self.page == Page::Room(MAP) && self.rooms.quest_room("map")))
            && self.wheel.is_none()
            && self.context.is_none()
            && !self.covered()
    }

    fn with_nearby<'a>(&'a self, main: Element<'a, Message>, top: f32) -> Element<'a, Message> {
        if !self.nearby_surface() {
            return main;
        }
        let Some(nearby) = self.rooms.quests.nearby_overlay(
            &self.log.world.docs,
            self.controls.is_some(),
            self.controller.display(),
        ) else {
            return main;
        };
        stack![
            main,
            container(nearby.map(Message::Room))
                .padding(iced::Padding::default().top(top).left(15.))
        ]
        .into()
    }

    fn back(&mut self) -> Task<Message> {
        if self.nearby_surface() && self.rooms.quests.nearby_open() {
            return self.handle(nearby_message(rooms::quests::NearbyEvent::Back));
        }
        if self.rooms.chat.cancel_talk()
            || self.rooms.chat.dismiss_menu()
            || self.dashboard.editor.dismiss()
        {
            return Task::none();
        }
        if self.display == Display::Single
            && let Some(task) = self.single_back()
        {
            return task;
        }
        if self.wheel.is_some() {
            return self.back_wheel();
        }
        if self.page == Page::Settings
            && let Some(task) = self.settings.cancel_prompt()
        {
            return task;
        }
        if let Page::EditHome(origin) = self.page {
            return self.show(origin.return_page());
        }
        if self.close_tools() {
            self.release_controller();
            return self.focus_page();
        }
        if self.page == Page::Room(NPC) {
            if let Some(w) = rooms::npc::window(&self.log.world)
                && let Some(c) = &mut self.controls
            {
                c.npc_action(w, crate::input_controls::npc::Action::Back);
                return Task::none();
            }
            let before = self.before_npc.take().unwrap_or(Page::Home);
            return self.show(before);
        }
        if self.page == Page::Room(SPELLBOOK) && self.rooms.book.binding(&self.log.world.fields) {
            if let Some(message) = self.rooms.book.local_back(&self.log.world.fields) {
                return self.update(Message::Room(message));
            }
            return self.navigate_pad(PadPress::Navigate(PadButton::Back));
        }
        if self.controller_room()
            && let Some(cursor) = self.log.world.docs.pad_tabs.as_ref()
            && cursor.on
            && cursor.focus.as_deref() != Some("tabs")
            && let Some(revision) = cursor.revision
            && let Some(controls) = &mut self.controls
            && let Some(capture) = controls.controller_capture()
        {
            use crate::input_controls::spellbook::{Edit, SpellAction};
            let _ = controls.spell_action(SpellAction::EditButton {
                capture,
                revision,
                edit: Edit::Back,
            });
            return Task::none();
        }
        if matches!(self.page, Page::Room(room) if room.key == "bags") {
            use crate::input_controls::bags::{Action, Intent, Mode};
            let ctl = &self.log.world.fields["bagsctl"];
            if let Some(mode) = Mode::parse(ctl) {
                let action = if mode == Mode::Search {
                    Some(Action::EndSearch)
                } else if mode != Mode::Grid {
                    Some(Action::Back(mode))
                } else if ctl["pick"].is_object() {
                    Some(Action::Drop)
                } else {
                    None
                };
                if let Some(action) = action
                    && self.log.world.live_bags
                    && let Some(controls) = &mut self.controls
                {
                    controls.bag_action(Intent::new(ctl, action), &self.log.world.fields["bags"]);
                    return Task::none();
                }
            }
        }
        if self.page == Page::Room(BAGS) && self.rooms.professions.from_craft() {
            return self.show(Page::Room(PROFESSIONS));
        }
        if self.page == Page::Room(PROFESSIONS)
            && let Some(controls) = &mut self.controls
            && self.rooms.professions.back_space(&self.log.world, controls)
        {
            return Task::none();
        }
        if self.page == Page::Room(BUFFS) {
            return if self.rooms.auras.back() {
                Task::none()
            } else {
                self.aura_event(AuraEvent::Close)
            };
        }
        if self.page == Page::Home
            && let Some(controls) = &mut self.controls
        {
            if controls.shop_owned() {
                controls.shop(false);
                return Task::none();
            }
            controls.close_collection_window();
        }
        if self.page == Page::Room(MACROS)
            && let Some(controls) = &mut self.controls
            && controls.macro_back(&self.log.world.fields["macros"])
        {
            return Task::none();
        }
        if self.page == Page::Room(SOCIAL) && self.rooms.social.back(self.controls.as_mut()) {
            return Task::none();
        }
        if self.page == Page::Room(COLLECTIONS) && self.rooms.collections.back() {
            return Task::none();
        }
        if self.page == Page::Room(LEGACY) {
            if self
                .rooms
                .legacy
                .back(&self.log.world.docs.legacy, self.controls.as_mut())
            {
                return Task::none();
            }
            if self.rooms.legacy.from_talents {
                return self
                    .show(Page::Room(TALENTS))
                    .chain(focus::set("talents-legacy"));
            }
        }
        if let Page::Room(room) = self.page {
            if let Some(task) = self.rooms.back_journal(room.key, &self.log.world) {
                return task.map(Message::Room);
            }
            if self.rooms.quest_room(room.key)
                && let Some(message) = self.rooms.quests.back_action(room.key)
            {
                return self.update(Message::Room(message));
            }
            if self.rooms.dismiss_detail(room.key) {
                return Task::none();
            }
        }
        self.show(Page::Home)
    }

    fn move_focus(&mut self, backwards: bool) -> Task<Message> {
        if backwards {
            focus_previous()
        } else {
            focus_next()
        }
    }

    fn sync_wheel_screens(&mut self) {
        let screens = if matches!(self.display, Display::GamingMode | Display::Single)
            || !platform::can_split_setup()
        {
            Screens::Unavailable
        } else if self.display == Display::GameOverlay {
            Screens::ToLower
        } else {
            Screens::ToUpper
        };
        self.pause.set_screens(screens);
    }

    fn select_pause(&mut self, control: WheelControl) -> Task<Message> {
        if self.power != Power::Idle {
            return Task::none();
        }
        match control {
            WheelControl::Power => {
                self.pause.cancel_stick();
                self.power = Power::Confirm;
                Task::none()
            }
            WheelControl::EditHome => self.update_bottom(bottom::Event::EditHome),
            WheelControl::Screens => {
                self.sync_wheel_screens();
                self.display = match self.pause.screens() {
                    Screens::ToUpper => Display::GameOverlay,
                    Screens::ToLower => Display::Lower,
                    Screens::Unavailable => return Task::none(),
                };
                self.hud_restored();
                Task::batch([
                    self.close_wheel(),
                    platform::place(self.window, self.display.name()).discard(),
                ])
            }
            WheelControl::Resume => self.back_wheel(),
            WheelControl::Previous | WheelControl::Next => {
                self.navigation
                    .turn(control == WheelControl::Next, !self.reduced_motion());
                self.pause.turn(if control == WheelControl::Previous {
                    -1
                } else {
                    1
                });
                Task::none()
            }
            WheelControl::Emotes => {
                self.pause.emotes();
                Task::none()
            }
            WheelControl::SitStand => self.post_pause_action(PauseAction::SitStand),
            WheelControl::Trackpad => self.open_pause_tool(PauseTool::TrackPad),
            WheelControl::Keyboard => self.open_pause_tool(PauseTool::Keyboard),
            WheelControl::Slice(index) => {
                if self.pause.shop(index) {
                    if self.controls.as_mut().is_some_and(|c| c.shop(true)) {
                        return self.close_wheel();
                    }
                    return Task::none();
                }
                if let Some(action) = self.pause.action(index) {
                    self.post_pause_action(action)
                } else {
                    self.pause
                        .destination(index)
                        .map_or_else(Task::none, |destination| self.visit(destination))
                }
            }
        }
    }

    fn wheel_shortcut(&mut self, shortcut: WheelShortcut) -> Task<Message> {
        self.select_pause(match shortcut {
            WheelShortcut::Emotes => WheelControl::Emotes,
            WheelShortcut::SitStand => WheelControl::SitStand,
            WheelShortcut::Trackpad => WheelControl::Trackpad,
            WheelShortcut::Keyboard => WheelControl::Keyboard,
        })
    }

    fn pause_tool(&self) -> Option<PauseTool> {
        if self.log.world.in_world && self.page == Page::Home {
            if self.trackpad.is_open() {
                return Some(PauseTool::TrackPad);
            }
            if self.keyboard.is_open() {
                return Some(PauseTool::Keyboard);
            }
        }
        None
    }

    fn close_tools(&mut self) -> bool {
        let closed_keyboard = self.keyboard.close();
        self.trackpad.close() || closed_keyboard
    }

    fn open_pause_tool(&mut self, tool: PauseTool) -> Task<Message> {
        if self.pause_tool() == Some(tool) {
            return Task::none();
        }
        let _ = self.show(Page::Home);
        self.close_tools();
        match tool {
            PauseTool::TrackPad => self.trackpad.open(),
            PauseTool::Keyboard => self.keyboard.toggle(),
        }
        if matches!(self.pad_focus, PadFocus::Addon)
            && let Some(controls) = &mut self.controls
        {
            controls.set_armada_pad_phase(PadPhase::Tool);
        }
        self.focus_page()
    }

    fn navigate_tool(&mut self, tool: PauseTool, press: PadPress) -> Task<Message> {
        use PadPress::*;
        use game_keyboard::Message as Key;
        use trackpad::{Direction, Message as Pointer, PointerButton};

        match press {
            Navigate(PadButton::Back) => return self.back(),
            PageLeft => return self.open_pause_tool(PauseTool::TrackPad),
            PageRight => return self.open_pause_tool(PauseTool::Keyboard),
            _ => {}
        }
        match tool {
            PauseTool::Keyboard => match press {
                Navigate(button) => self.keyboard.navigate(button),
                TriggerLeft => self.keyboard.update(Key::Backspace),
                TriggerRight => self.keyboard.update(Key::Shift),
                FaceTop => self.keyboard.update(Key::Character(' ')),
                Start => self.keyboard.update(Key::Enter),
                _ => {}
            },
            PauseTool::TrackPad => {
                let action = match press {
                    Navigate(PadButton::Up) => Pointer::Nudge(Direction::Up),
                    Navigate(PadButton::Down) => Pointer::Nudge(Direction::Down),
                    Navigate(PadButton::Left) => Pointer::Nudge(Direction::Left),
                    Navigate(PadButton::Right) => Pointer::Nudge(Direction::Right),
                    TriggerLeft => Pointer::Click(PointerButton::Left),
                    TriggerRight => Pointer::Click(PointerButton::Right),
                    _ => return Task::none(),
                };
                self.trackpad.update(action);
            }
        }
        Task::none()
    }

    fn pause_tool_view(&self, tool: PauseTool) -> Element<'_, Message> {
        let bumpers = self.controller.display().glyphs.bumpers();
        let tab = |target: PauseTool| {
            let style = if target == tool {
                skin::Button::Selected
            } else {
                skin::Button::Bronze
            };
            let bumper = bumpers[usize::from(target == PauseTool::Keyboard)];
            iced::widget::button(
                row![bumper.view(22.), text(tr(target.label())).size(17)]
                    .spacing(6)
                    .align_y(iced::Alignment::Center),
            )
            .style(move |theme, status| skin::button_style(theme, style, status))
            .on_press(Message::Tool(target))
        };
        let tabs = row![tab(PauseTool::TrackPad), tab(PauseTool::Keyboard)].spacing(8);
        let contents = match tool {
            PauseTool::TrackPad => self.trackpad.view(Message::TrackPad),
            PauseTool::Keyboard => self.keyboard.view(Message::Keyboard),
        }
        .expect("the selected pause tool is open");
        container(column![tabs, contents].spacing(12).width(Fill))
            .padding(12)
            .center(Fill)
            .style(|theme| container::Style::default().background(skin::colors(theme).ink))
            .into()
    }

    fn post_pause_action(&mut self, action: PauseAction) -> Task<Message> {
        if let Some(controls) = &mut self.controls {
            match controls.queue_pause_action_and_release(action) {
                Ok(()) => {
                    if self.pad_focus.direct() {
                        self.release_controller();
                    } else {
                        self.pad_focus = PadFocus::Game;
                        self.sync_local_pad();
                    }
                    return self.show(Page::Home);
                }
                Err(error) => eprintln!("Respec pause action: {error}"),
            }
        }
        self.close_wheel()
    }

    fn view(&self, id: window::Id) -> Element<'_, Message> {
        if id != self.window {
            return self.wings_view();
        }
        let page = stack![self.page_view()]
            .push_maybe(self.tip_view())
            .push_maybe(self.modal_view());
        if self.display == Display::Single {
            return page.into();
        }
        let paused = self.combat_overlay.blocks_page();
        let scale = self.page_scale();
        stack![combat_overlay::page(page.into(), paused, self.focused)]
            .push_maybe(paused.then(|| {
                self.dashboard.combat_overlay(
                    scale,
                    self.controller.display(),
                    self.settings.bottom.preferences(),
                    self.combat_overlay.progress(),
                    self.combat_overlay.started.filter(|_| {
                        self.controls
                            .as_ref()
                            .is_some_and(InputControls::can_touch_cast)
                    }),
                )
            }))
            .push_maybe(
                (self.display == Display::GamingMode && self.pad_focus.active())
                    .then(focus_cue::halo),
            )
            .into()
    }

    fn page_scale(&self) -> f32 {
        (self.viewport.width / 1240.0)
            .min(self.viewport.height / 960.0)
            .clamp(0.01, 1.0)
    }

    fn page_view(&self) -> Element<'_, Message> {
        if self.display == Display::Single
            && let Some(view) = self.single_view()
        {
            return stack![self.with_nearby(view, 52.)]
                .push_maybe(
                    self.rooms
                        .chat
                        .overlay()
                        .map(|menu| menu.map(Message::Room)),
                )
                .into();
        }
        if self.power != Power::Idle {
            return self.power_view();
        }
        if let Some(context) = &self.context {
            return context.view(self);
        }
        if let Some(wheel) = &self.wheel {
            if let Some(preview) = &wheel.preview {
                return preview.view(wheel.input.kind, self.viewport.width, |id| {
                    self.rooms.icon(&self.assets, id)
                });
            }
            let footer = if self.display == Display::Single {
                container(self.pause.shortcuts(self.page_scale()))
                    .center_x(Fill)
                    .into()
            } else {
                self.room_bar(self.page_scale(), false, true)
            };
            return column![
                self.reveal_room(self.pause.ring(), self.page_scale()),
                footer
            ]
            .height(Fill)
            .into();
        }
        if let Some(tool) = self.pause_tool() {
            return self.pause_tool_view(tool);
        }
        let scale = self.page_scale();
        if matches!(self.page, Page::EditHome(_)) {
            return self.edit_home_view(scale);
        }
        let layout = self.settings.bottom.layout();
        let back = match self.page {
            Page::Room(MACROS)
                if self.controls.is_some()
                    && self.log.world.fields["macros"]["mode"]
                        .as_str()
                        .is_some_and(|mode| mode != "grid") =>
            {
                Some("Back")
            }
            Page::Room(room) => self.rooms.back_label(room.key),
            _ => None,
        };
        let binding = self.binding();
        let main = match self.page {
            Page::Settings => self.settings_view(),
            Page::Room(room) => container(
                rooms::view(
                    room.key,
                    &self.log.world,
                    &self.assets,
                    &self.rooms,
                    if self.inline_guide_map() {
                        &self.dashboard_map
                    } else {
                        &self.room_map
                    },
                    self.controller.display(),
                    self.ui_scale,
                    self.viewport,
                    self.display == Display::Single,
                    self.controls.as_ref(),
                    self.settings.prefs.typing,
                    !self.reduced_motion(),
                )
                .map(Message::Room),
            )
            .padding(
                if self.destination()
                    == navigation::Destination::Quests(rooms::quests::Tab::Polestar)
                {
                    0.
                } else {
                    8. * scale
                },
            )
            .width(Fill)
            .height(Fill)
            .into(),
            _ if self.log.world.in_world => self.dashboard.view(
                &self.dashboard_map,
                scale,
                self.controller.display(),
                layout,
                self.settings.bottom.preferences(),
                self.rooms
                    .aura_widget(&self.log.world, &self.assets)
                    .map(|widget| widget.map(Message::Room)),
                self.start(scale),
                DashboardMode::Play {
                    record_map_size: self.reduced_motion() || !self.navigation.compact.moving(),
                    reveal: if self.reduced_motion() {
                        1.
                    } else {
                        1. - self.navigation.compact.eased()
                    },
                    compact: if self.reduced_motion() || self.full_wings() {
                        0.
                    } else {
                        self.navigation.compact.eased()
                    },
                    menus: self.controls.is_some(),
                    height: self.viewport.height / scale - Navigation::height(layout.xp_bar),
                    touch_cast: self.page == Page::Home
                        && self
                            .controls
                            .as_ref()
                            .is_some_and(InputControls::can_touch_cast),
                },
            ),
            _ => self.waiting(scale),
        };
        let main = self.with_nearby(
            main,
            if self.page == Page::Home {
                102. * scale
            } else {
                46. * scale
            },
        );
        let room = self.log.world.in_world
            && !binding
            && matches!(self.page, Page::Room(_) | Page::Settings);
        let home = self.page == Page::Home && self.log.world.in_world;
        let track = if self.reduced_motion() {
            if home { 1. } else { 0. }
        } else {
            1. - self.navigation.compact.eased()
        };
        let page = column![]
            .push_maybe((home || room).then(|| self.masthead(scale)))
            .push(self.reveal_room(main, scale))
            .push_maybe(
                (self.page == Page::Home
                    && self
                        .controls
                        .as_ref()
                        .is_some_and(InputControls::shop_owned))
                .then(|| {
                    self.red_action(
                        "Close Shop",
                        Message::Back,
                        None,
                        152. * scale,
                        46. * scale,
                        19. * scale,
                    )
                }),
            )
            .push_maybe(room.then(|| {
                self.room_bar(scale, back.is_some() || self.page == Page::Settings, false)
            }))
            .push_maybe(((home || room) && layout.xp_bar && track > 0.02).then(|| {
                self.dashboard
                    .dock_track(Navigation::TRACK * scale * track, false)
            }))
            .height(Fill);
        let page = if room && self.page != Page::Settings && !self.inline_guide_map() {
            self.navigation.backdrop(page.into())
        } else {
            page.into()
        };
        stack![page]
            .push_maybe(
                (self.page == Page::Home
                    && self.log.world.in_world
                    && layout.belt != bottom::Belt::Off)
                    .then(|| {
                        canvas(dashboard::belt::Overlay {
                            dashboard: &self.dashboard,
                            numbers: self.controller.display().cooldown_numbers,
                        })
                        .width(Fill)
                        .height(Fill)
                    }),
            )
            .push_maybe(
                self.rooms
                    .chat
                    .overlay()
                    .map(|menu| menu.map(Message::Room)),
            )
            .into()
    }

    fn waiting(&self, scale: f32) -> Element<'_, Message> {
        let height = 98.0 * scale;
        let status = tooltip(
            container(
                text(tr(WAITING_MESSAGE))
                    .size(31.0 * scale)
                    .font(Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .center(),
            )
            .center_x(Fill)
            .center_y(height)
            .style(|theme| {
                let colors = skin::colors(theme);
                let fill = if skin::is_classic(theme) {
                    Color::from_rgb8(29, 23, 15)
                } else {
                    colors.panel
                };
                container::Style::default().background(fill).border(Border {
                    color: colors.edge,
                    width: 1.5,
                    radius: 4.0.into(),
                })
            }),
            text(tr(&self.log.status)).size(13),
            tooltip::Position::Top,
        );
        let strip = row![
            self.red_action(
                "Menu",
                Message::Pick(Page::Settings),
                Some("waiting-menu"),
                196.0 * scale,
                height,
                32.0 * scale,
            ),
            status,
            self.red_action(
                "Keyboard",
                Message::KeyboardToggle,
                None,
                196.0 * scale,
                height,
                32.0 * scale
            ),
        ]
        .spacing(21.0 * scale)
        .align_y(iced::Alignment::Center);
        let mut content = column![Space::with_height(Fill)]
            .spacing(10)
            .padding(35.0 * scale);
        if let Some(keyboard) = self.keyboard.view(Message::Keyboard) {
            content = content.push(opaque(container(keyboard).style(skin::panel).padding(12)));
        }
        stack![
            self.loading
                .view(Screen::Single, self.settings.theme.presentation.art_light),
            content.push(strip)
        ]
        .width(Fill)
        .height(Fill)
        .into()
    }
    fn red_action(
        &self,
        label: &'static str,
        message: Message,
        id: Option<&'static str>,
        width: f32,
        height: f32,
        size: f32,
    ) -> Element<'static, Message> {
        let label = if matches!(message, Message::Back) {
            format!("{}  {}", self.pause.back_badge().0.symbol, tr(label))
        } else {
            tr(label).into()
        };
        focus::button_with_id(
            self.button_art
                .button(
                    text(label)
                        .shaping(text::Shaping::Advanced)
                        .size(size)
                        .center()
                        .width(Fill)
                        .height(Fill),
                    1,
                    |theme, status| skin::button_style(theme, skin::Button::Red, status),
                )
                .width(width)
                .height(height),
            message,
            id,
        )
    }
}

#[cfg(test)]
mod dungeon_tests {
    use super::*;

    #[test]
    fn dungeon_entry_waits_and_manual_navigation_cancels_the_return() {
        let mut visit = DungeonVisit::default();
        assert_eq!(visit.observe(Some(33), true), None);
        assert_eq!(visit.observe(None, false), None);
        assert_eq!(visit.observe(Some(33), true), None);
        assert_eq!(visit.observe(Some(33), false), Some(Page::Room(MAP)));
        visit.before = Some(Page::Room(CHAT));
        assert_eq!(visit.observe(Some(33), false), None);
        assert_eq!(visit.observe(Some(389), false), Some(Page::Room(MAP)));
        assert_eq!(visit.observe(None, true), None);
        assert_eq!(visit.observe(None, false), Some(Page::Room(CHAT)));
        assert_eq!(visit.observe(Some(33), false), Some(Page::Room(MAP)));
        visit.before = Some(Page::Home);
        visit.moved();
        assert_eq!(visit.observe(Some(33), false), None);
        assert_eq!(visit.observe(None, false), None);
    }
}

#[cfg(test)]
mod combat_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn live_combat_pauses_a_room_without_navigating_away() {
        let dir = tempfile::tempdir().unwrap();
        let (mut companion, _) = Companion::new(
            dir.path().into(),
            Display::Windowed,
            Display::Windowed,
            dir.path().into(),
            false,
            None,
            REFERENCE_LAYOUT_SIZE,
            settings::State::new(None),
        );
        companion.log.world.in_world = true;
        companion.log.world.fields = json!({
            "actionbar": {"hudS": {"c": false, "aa": true}},
            "padmap": {"fight": true}
        });
        let _ = companion.update(Message::Show(Page::Room(BAGS)));
        assert!(!companion.combat_overlay.blocks_page());

        companion.log.world.fields["actionbar"]["hudS"]["c"] = json!(true);
        companion.sync_combat_overlay();
        assert!(companion.combat_overlay.blocks_page());
        let _ = companion.update(Message::Show(Page::Home));
        assert_eq!(companion.page, Page::Room(BAGS));
        let _ = companion.navigate_pad(PadPress::Navigate(PadButton::Back));
        assert_eq!(companion.page, Page::Room(BAGS));

        companion.log.world.fields["actionbar"]["hudS"]["c"] = json!(false);
        companion.sync_combat_overlay();
        companion
            .combat_overlay
            .tick(Instant::now() + Duration::from_millis(240));
        assert_eq!(companion.page, Page::Room(BAGS));
        let _ = companion.update(Message::Show(Page::Home));
        assert_eq!(companion.page, Page::Home);

        companion.log.world.fields["actionbar"]["hudS"]["c"] = json!(true);
        companion.sync_combat_overlay();
        assert!(!companion.combat_overlay.blocks_page());
        companion.display = Display::Single;
        companion.page = Page::Room(MAP);
        companion.sync_combat_overlay();
        assert!(!companion.combat_overlay.blocks_page());
    }
}

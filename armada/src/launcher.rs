mod addons;
mod artwork;
mod lower;
mod session;
mod view;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, mpsc};
use std::thread;
use std::time::Duration;

use iced::keyboard::{self, Key, key::Named};
use iced::widget::text_input;
use iced::{Settings as IcedSettings, Size, Subscription, Task, event, time, window};
use regex::Regex;

use crate::appearance::{Appearance, Presentation};
use crate::appimage::{self, AppImage, RestartNotice};
use crate::companion::controller::Display as ControllerDisplay;
use crate::launch::{
    self, EnhancementSlot, Game, LaunchChoice, LaunchPreferences, LoginCredentials, PlayDisplay,
    ProtonInstallations, Region, Settings, StartupDisplays, vela,
};
use crate::loading::LoadingScene;
use crate::localization::{tr, tr_format};
use crate::platform::{self, PadButton, PadInput};
use crate::skin;

use lower::LowerWindow;
use session::{
    ArtHarvest, Event, MISSING_SAVED_FOLDER, Opening, Operation, Outcome, Paths, Preparation,
    Request, SetupError,
};

const WINDOW_SIZE: Size = Size::new(960.0, 720.0);

pub(crate) use lower::{LOWER_STATUS_ARG, run_lower_status};

pub struct LauncherOptions {
    pub game_root: Option<PathBuf>,
    pub region: Option<Region>,
    pub choose: bool,
    pub download: bool,
    pub update: bool,
}

pub fn run(options: LauncherOptions, assets: PathBuf) -> Result<(), String> {
    let (restart, restarted) = mpsc::channel();
    iced::daemon(Launcher::title, Launcher::update, view::render)
        .settings(IcedSettings {
            id: Some(skin::APP_ID.into()),
            ..IcedSettings::default()
        })
        .theme(|launcher: &Launcher, _| launcher.appearance.theme.clone())
        .subscription(Launcher::subscription)
        .run_with(move || Launcher::start(options, assets, restart))
        .map_err(|error| error.to_string())?;
    // Keep the original AppImage invocation alive for Steam and extract-and-run.
    if let Ok(mut child) = restarted.try_recv() {
        let status = child.wait().map_err(|error| error.to_string())?;
        if !status.success() {
            return Err(format!("Respec restarted but exited with {status}."));
        }
    }
    Ok(())
}

impl Region {
    fn label(self) -> &'static str {
        match self {
            Self::Us => "US",
            Self::Eu => "EU",
            Self::Kr => "Korea",
            Self::Tw => "Taiwan",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Folder,
    Email,
    Password,
}

impl Field {
    fn id(self) -> text_input::Id {
        text_input::Id::new(match self {
            Self::Folder => "launcher-folder",
            Self::Email => "launcher-email",
            Self::Password => "launcher-password",
        })
    }
}

#[derive(Clone)]
struct Edit {
    field: Field,
    value: String,
}

impl fmt::Debug for Edit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Edit")
            .field("field", &self.field)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Install,
    Choose,
    ConfigureLogin,
    BrowserLogin,
    PasswordLogin,
    ManualLogin,
    Update,
    UpdateApp,
    SkipAppUpdate,
    Retry,
    CancelSetup,
    Play,
    ExitLauncher,
    PlayAnyway,
    Addon(addons::Input),
    Graphics,
    Experimental,
    Pick(Setting),
    Region(Region),
    ProtonVersion,
    ProtonChoice(Option<usize>),
    Enhancements(bool),
    Polestar,
    SmartGraphics,
    LaunchChoice(LaunchChoice),
    Edit(Field),
    Browse,
    UseFolder,
    UseOnce,
    SaveLogin,
    ForgetLogin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shortcut {
    ReturnToGame,
    DismissOverlay,
    ParentSettings,
    Addon(addons::Input),
    CancelSetup,
    SkipAppUpdate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    Game,
    Addons,
    BattleNet,
    Settings,
}

impl Category {
    const ALL: [Self; 4] = [Self::Game, Self::Addons, Self::BattleNet, Self::Settings];

    fn adjacent(self, right: bool) -> Self {
        let index = Self::ALL
            .iter()
            .position(|&category| category == self)
            .unwrap();
        let count = Self::ALL.len();
        let offset = if right { 1 } else { count - 1 };
        Self::ALL[(index + offset) % count]
    }
}

#[derive(Clone, Debug)]
enum Message {
    Action(Action),
    Shortcut(u64, Shortcut),
    Category(Category),
    Artwork(artwork::Asset, Option<iced::widget::image::Handle>),
    Addons(addons::Ticket, addons::Event),
    Edit(Edit),
    FolderSelected(u64, Option<PathBuf>),
    LoginStored(Result<Option<PathBuf>, String>),
    VelaDetected(u64, Option<vela::Capabilities>),
    Key(window::Id, PadButton),
    WindowOpened(window::Id),
    RestartWindowDrawn(window::Id),
    WindowResized(window::Id, Size),
    WindowFocused(window::Id, bool),
    CloseRequested(window::Id),
    LowerPlaced(window::Id, bool),
    Animate,
    Tick,
}

enum Page {
    AppUpdate { request: Request, state: AppUpdate },
    Folder(String),
    Working,
    Opening { show_startup_hint: bool },
    Ready,
    Addons(addons::Manager),
    Settings(SettingsPage),
    Failed(String),
    RuntimeFailed(String),
    UpdateRequired(String),
    UpdateCheckFailed,
}

impl Page {
    fn category(&self, overlay: Option<&Overlay>) -> Option<Category> {
        match (self, overlay) {
            (Self::Ready, None) => Some(Category::Game),
            (Self::Addons(manager), None) if matches!(manager.phase, addons::Phase::Browse) => {
                Some(Category::Addons)
            }
            (Self::Ready, Some(Overlay::Login(form))) if !form.password_form && !form.busy => {
                Some(Category::BattleNet)
            }
            (Self::Settings(SettingsPage::Root(_)), None) => Some(Category::Settings),
            _ => None,
        }
    }
}

enum SettingsPage {
    Root(Option<PathBuf>),
    Graphics,
    Experimental,
    Picker(Setting),
    Proton(ProtonPicker),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setting {
    FrameLimit,
    VideoMemory,
    LowMemory,
    Vela,
    RenderScale,
    Enhancements,
    Region,
}

struct ProtonPicker {
    installed: Result<ProtonInstallations, String>,
    saved: Option<PathBuf>,
    return_error: Option<String>,
}

impl ProtonPicker {
    fn directories(&self) -> &[PathBuf] {
        self.installed
            .as_ref()
            .map_or(&[], ProtonInstallations::directories)
    }
}

enum AppUpdate {
    Checking(mpsc::Receiver<io::Result<Option<appimage::Update>>>),
    Available(appimage::Update),
    Installing(mpsc::Receiver<io::Result<Child>>),
    Failed(String),
}

impl AppUpdate {
    fn skip_label(&self) -> &'static str {
        match self {
            Self::Failed(_) => "Continue",
            _ => "Skip for this launch",
        }
    }
}

enum Overlay {
    Folder {
        path: String,
        error: Option<&'static str>,
    },
    Login(LoginForm),
}

#[derive(Default)]
struct LoginForm {
    password_form: bool,
    email: String,
    password: String,
    notice: Option<String>,
    confirm_forget: bool,
    busy: bool,
}

#[derive(Clone)]
enum Login {
    Discover,
    Manual,
    Once(PathBuf, Arc<LoginCredentials>),
    Saved(PathBuf),
    Browser(PathBuf),
}

struct Active {
    request: Request,
    cancel: Arc<AtomicBool>,
    events: mpsc::Receiver<Event>,
    opening: Option<Opening>,
}

enum SignIn {
    Browser,
    InGame,
    Saved,
    Once,
}

#[derive(Default)]
struct Checks {
    status: String,
    progress: Option<f32>,
}

struct Launcher {
    paths: Arc<Paths>,
    appearance: Presentation,
    scene: LoadingScene,
    artwork: [Option<iced::widget::image::Handle>; 5],
    main_window: Option<window::Id>,
    logo_window: Option<window::Id>,
    main_size: Size,
    desktop_split: bool,
    lower: Option<LowerWindow>,
    art: Option<PathBuf>,
    page_epoch: u64,
    displays: StartupDisplays,
    quit_after_play: bool,
    input: Option<PadInput>,
    pad_display: ControllerDisplay,
    focus: Option<Action>,
    slide: Option<(std::time::Instant, f32)>,
    page: Page,
    overlay: Option<Overlay>,
    folder_dialog: Option<u64>,
    next_dialog: u64,
    region: Option<Region>,
    region_selected: bool,
    enhancements: bool,
    settings_error: Option<String>,
    polestar: bool,
    smart_graphics: bool,
    launch_preferences: Option<LaunchPreferences>,
    vela: Option<vela::Capabilities>,
    vela_probe: u64,
    ready_game: Option<Game>,
    saved_for: Option<PathBuf>,
    last_request: Option<Request>,
    checked_build: Option<crate::installer::CheckedBuild>,
    art_harvest: Option<ArtHarvest>,
    active: Option<Active>,
    login: Login,
    checks: Checks,
    restart: mpsc::Sender<Child>,
    restart_notice: Option<RestartNotice>,
}

impl Launcher {
    fn start(
        options: LauncherOptions,
        assets: PathBuf,
        restart: mpsc::Sender<Child>,
    ) -> (Self, Task<Message>) {
        let paths = Arc::new(Paths::new(assets));
        let stored = Settings::read(&paths.settings());
        let configured = options
            .game_root
            .clone()
            .or_else(|| stored.as_ref().map(|settings| settings.root.clone()));
        let root = configured.clone().unwrap_or_else(|| paths.game());
        let region = match (options.region, &stored) {
            (Some(region), _) => Ok(region),
            (None, Some(settings)) => Region::parse(&settings.region),
            (None, None) => Ok(Region::default()),
        };
        let art = crate::art::cached_art(&paths.expand_root(&root));
        let displays = StartupDisplays::detect();
        let mut launcher =
            Self::from_profile(paths, &options, stored, region.ok(), art, displays, restart);
        launcher.configure_lower_display();
        let windows = Task::batch([
            launcher.open_windows(),
            artwork::load(),
            crate::skin::load_fonts(launcher.art.as_deref()),
        ]);
        if options.update && configured.is_none() {
            launcher
                .ask_folder("Choose an existing managed WoW Forever installation before updating.");
            return (launcher, windows);
        }
        let request = Request::startup(&options, configured, launcher.paths.game());
        if let Err(reason) = region {
            launcher.last_request = Some(request);
            launcher.ask_folder(reason);
            return (launcher, windows);
        }
        if launcher.restart_notice.is_none()
            && Request::checks_app_update(&options)
            && let Some(image) = AppImage::running(&launcher.paths.assets)
        {
            match session::start_app_update_job(move || image.check()) {
                Ok(result) => {
                    launcher.show_app_update(request, AppUpdate::Checking(result));
                    return (launcher, windows);
                }
                Err(error) => eprintln!("Could not start Respec’s update check: {error}"),
            }
        }
        let setup = launcher.begin(request);
        (launcher, Task::batch([windows, setup]))
    }

    fn from_profile(
        paths: Arc<Paths>,
        options: &LauncherOptions,
        stored: Option<Settings>,
        region: Option<Region>,
        art: Option<PathBuf>,
        displays: StartupDisplays,
        restart: mpsc::Sender<Child>,
    ) -> Self {
        let steam = launch::launched_by_steam();
        let mut scene = LoadingScene::new(&paths.assets);
        scene.set_art(art.as_deref());
        let enhancements = displays.enhancement_slot().read(&paths.settings());
        Self {
            paths,
            appearance: Appearance::read().presentation(),
            scene,
            artwork: Default::default(),
            main_window: None,
            logo_window: None,
            main_size: WINDOW_SIZE,
            desktop_split: false,
            lower: None,
            page_epoch: 0,
            displays,
            quit_after_play: steam
                || options.game_root.is_some()
                || options.download
                || options.update,
            input: None,
            pad_display: ControllerDisplay::for_launcher(),
            focus: None,
            slide: None,
            page: Page::Working,
            overlay: None,
            folder_dialog: None,
            next_dialog: 0,
            region,
            region_selected: options.region.is_some()
                || stored
                    .as_ref()
                    .is_some_and(|settings| settings.region_selected),
            enhancements,
            settings_error: None,
            polestar: stored.as_ref().is_some_and(|settings| settings.polestar),
            smart_graphics: stored
                .as_ref()
                .is_some_and(|settings| settings.smart_graphics),
            launch_preferences: None,
            vela: None,
            vela_probe: 0,
            ready_game: None,
            saved_for: None,
            last_request: None,
            checked_build: None,
            art_harvest: None,
            active: None,
            login: Login::Discover,
            checks: Checks::default(),
            art,
            restart,
            restart_notice: RestartNotice::from_env(),
        }
    }

    fn title(&self, id: window::Id) -> String {
        if self.logo_window == Some(id) {
            tr("Respec status").into()
        } else {
            skin::APP_TITLE.into()
        }
    }

    fn configure_lower_display(&mut self) {
        if !self.enhancements {
            self.lower = None;
            self.desktop_split = false;
            return;
        }
        let bottom = self.displays.steam_bottom.as_deref();
        self.desktop_split = bottom.is_none() && platform::can_split_setup();
        self.lower = bottom.and_then(LowerWindow::open);
    }

    fn window_settings(&self) -> window::Settings {
        window::Settings {
            size: WINDOW_SIZE,
            icon: Some(skin::WINDOW_ICON.clone()),
            decorations: !self.desktop_split && !launch::launched_by_steam(),
            exit_on_close_request: false,
            platform_specific: window::settings::PlatformSpecific {
                application_id: skin::APP_ID.into(),
                ..Default::default()
            },
            ..window::Settings::default()
        }
    }

    fn open_logo_window(&mut self) -> Task<Message> {
        if !self.desktop_split {
            return Task::none();
        }
        let (id, open) = window::open(self.window_settings());
        self.logo_window = Some(id);
        open.map(Message::WindowOpened)
    }

    fn open_windows(&mut self) -> Task<Message> {
        self.input = Some(PadInput::launcher());
        self.scene.advance();
        let checks = self.open_logo_window();
        let (id, open) = window::open(self.window_settings());
        self.main_window = Some(id);
        checks.chain(open.map(Message::WindowOpened))
    }

    fn set_enhancements(&mut self, enabled: bool) -> Task<Message> {
        if enabled == self.enhancements {
            self.return_from_settings();
            return Task::none();
        }
        if let Err(error) = self
            .displays
            .enhancement_slot()
            .save(&self.paths.settings(), enabled)
        {
            self.settings_error = Some(error);
            return Task::none();
        }
        self.enhancements = enabled;
        self.return_from_settings();
        self.configure_lower_display();
        let windows = if enabled {
            let checks = self.open_logo_window();
            if let Some(id) = self.main_window.filter(|_| self.desktop_split) {
                return checks.chain(
                    platform::place(id, "upper")
                        .discard()
                        .chain(window::gain_focus(id)),
                );
            }
            checks
        } else {
            self.logo_window
                .take()
                .map_or_else(Task::none, window::close)
        };
        windows
    }

    fn hide_windows(&mut self) -> Task<Message> {
        self.input = None;
        Task::batch(
            [self.main_window.take(), self.logo_window.take()]
                .into_iter()
                .flatten()
                .map(window::close),
        )
    }

    fn subscription(&self) -> Subscription<Message> {
        let input = event::listen_with(|event, status, id| match event {
            iced::Event::Window(window::Event::CloseRequested) => Some(Message::CloseRequested(id)),
            iced::Event::Window(window::Event::Resized(size)) => {
                Some(Message::WindowResized(id, size))
            }
            iced::Event::Window(window::Event::Focused) => Some(Message::WindowFocused(id, true)),
            iced::Event::Window(window::Event::Unfocused) => {
                Some(Message::WindowFocused(id, false))
            }
            iced::Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(key),
                modifiers,
                ..
            }) => {
                let button = match key {
                    Named::Tab if modifiers.shift() => PadButton::Up,
                    Named::Tab => PadButton::Down,
                    Named::Escape => PadButton::Back,
                    Named::ArrowUp if status == event::Status::Ignored => PadButton::Up,
                    Named::ArrowDown if status == event::Status::Ignored => PadButton::Down,
                    Named::ArrowLeft if status == event::Status::Ignored => PadButton::Left,
                    Named::ArrowRight if status == event::Status::Ignored => PadButton::Right,
                    Named::Enter | Named::Space if status == event::Status::Ignored => {
                        PadButton::Accept
                    }
                    _ => return None,
                };
                Some(Message::Key(id, button))
            }
            _ => None,
        });
        if self.main_window.is_some() {
            let redraw = if self.restart_notice.is_some() {
                event::listen_raw(|event, _, id| {
                    matches!(
                        event,
                        iced::Event::Window(window::Event::RedrawRequested(_))
                    )
                    .then_some(Message::RestartWindowDrawn(id))
                })
            } else {
                Subscription::none()
            };
            Subscription::batch([
                input,
                redraw,
                if self.slide.is_some() {
                    time::every(Duration::from_millis(16)).map(|_| Message::Animate)
                } else if self.scene.has_art()
                    && self.artwork[artwork::Asset::Masthead as usize].is_none()
                    && matches!(self.page, Page::Working | Page::Opening { .. })
                {
                    self.scene.frames().map(|_| Message::Animate)
                } else {
                    Subscription::none()
                },
                time::every(Duration::from_millis(90)).map(|_| Message::Tick),
            ])
        } else if self.active.is_some() {
            time::every(Duration::from_millis(160)).map(|_| Message::Tick)
        } else {
            input
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::WindowOpened(id) if self.logo_window == Some(id) => {
                platform::place_lower_setup(id).map(move |placed| Message::LowerPlaced(id, placed))
            }
            Message::WindowOpened(id) if self.main_window == Some(id) => {
                if self.desktop_split {
                    platform::place(id, "upper")
                        .discard()
                        .chain(window::gain_focus(id))
                } else if launch::launched_by_steam() {
                    window::change_mode(id, window::Mode::Fullscreen)
                } else {
                    Task::none()
                }
            }
            Message::WindowOpened(_) => Task::none(),
            Message::RestartWindowDrawn(id) => {
                if self.main_window == Some(id)
                    && let Some(notice) = self.restart_notice.take()
                    && let Err(error) = notice.ready(&self.paths.assets)
                {
                    eprintln!("Could not confirm that Respec restarted: {error}");
                    return iced::exit();
                }
                Task::none()
            }
            Message::WindowResized(id, size) => {
                if self.main_window == Some(id) {
                    self.main_size = size;
                    return view::reveal_focus();
                }
                Task::none()
            }
            Message::WindowFocused(id, focused) => {
                if self.main_window == Some(id)
                    && let Some(input) = &self.input
                {
                    input.set_active(focused);
                }
                Task::none()
            }
            Message::CloseRequested(id) | Message::LowerPlaced(id, false)
                if self.logo_window == Some(id) =>
            {
                self.desktop_split = false;
                self.logo_window = None;
                window::close(id)
            }
            Message::CloseRequested(id) if self.main_window == Some(id) => self.close(),
            Message::CloseRequested(_) | Message::LowerPlaced(..) => Task::none(),
            Message::Key(id, button) if self.main_window == Some(id) => self.navigate(button),
            Message::Key(_, _) => Task::none(),
            Message::Action(action) => Task::batch([self.activate(action), view::reveal_focus()]),
            Message::Shortcut(epoch, shortcut) if epoch == self.page_epoch => {
                self.activate_shortcut(shortcut)
            }
            Message::Shortcut(..) => Task::none(),
            Message::Category(category) => self.select_category(category),
            Message::Artwork(asset, handle) => {
                self.artwork[asset as usize] = handle;
                Task::none()
            }
            Message::Addons(ticket, event) => {
                let (None, Page::Addons(manager), Some(game)) =
                    (&self.overlay, &mut self.page, &self.ready_game)
                else {
                    return Task::none();
                };
                let (task, preference) = manager.update(ticket, event, game);
                if let Some((addon, enabled)) = preference {
                    match addon {
                        launch::OptionalAddon::Polestar => self.polestar = enabled,
                        launch::OptionalAddon::SmartGraphics => self.smart_graphics = enabled,
                    }
                }
                if !matches!(self.focus, Some(Action::Addon(input)) if manager.current(input)) {
                    self.focus = manager.preferred().map(Action::Addon);
                    return Task::batch([task, view::reveal_focus()]);
                }
                task
            }
            Message::VelaDetected(probe, capabilities) => {
                if self.vela_probe == probe {
                    self.vela = capabilities;
                    return view::reveal_focus();
                }
                Task::none()
            }
            Message::Edit(Edit { field, value }) => {
                match (&mut self.overlay, field) {
                    (Some(Overlay::Folder { path, error }), Field::Folder) => {
                        *path = value;
                        *error = None;
                    }
                    (Some(Overlay::Login(form)), Field::Email) => form.email = value,
                    (Some(Overlay::Login(form)), Field::Password) => form.password = value,
                    _ => return Task::none(),
                }
                self.focus = Some(Action::Edit(field));
                Task::none()
            }
            Message::FolderSelected(dialog, selected) => {
                if self.folder_dialog == Some(dialog) {
                    self.folder_dialog = None;
                    if let Some(root) = selected {
                        return self.begin(Request::new(root, Operation::Check));
                    }
                }
                Task::none()
            }
            Message::LoginStored(result) => {
                if let Some(Overlay::Login(form)) = &mut self.overlay {
                    match result {
                        Ok(saved_for) => {
                            self.login = saved_for.clone().map_or(Login::Manual, Login::Saved);
                            self.saved_for = saved_for;
                            self.show(Page::Ready);
                        }
                        Err(error) => {
                            form.notice = Some(error);
                            form.busy = false;
                            form.confirm_forget = false;
                        }
                    }
                }
                Task::none()
            }
            Message::Animate => {
                if self
                    .slide
                    .is_some_and(|(started, _)| started.elapsed() >= Duration::from_millis(160))
                {
                    self.slide = None;
                }
                self.scene.advance();
                Task::none()
            }
            Message::Tick => {
                let mut tasks = vec![self.poll_app_update(), self.poll_worker(), self.poll_art()];
                if let Some(lower) = &mut self.lower
                    && let Err(error) = lower
                        .poll()
                        .and_then(|()| lower.set_visible(self.main_window.is_some()))
                {
                    eprintln!("Lower-screen logo is unavailable: {error}");
                    self.lower = None;
                }
                while let Some(button) = self.input.as_ref().and_then(PadInput::take) {
                    tasks.push(self.navigate(button));
                }
                self.open_game_when_ready();
                Task::batch(tasks)
            }
        }
    }

    fn split(&self) -> bool {
        self.logo_window.is_some() || self.lower.as_ref().is_some_and(LowerWindow::ready)
    }

    fn sign_in(&self) -> SignIn {
        match self.login {
            Login::Discover | Login::Manual => SignIn::InGame,
            Login::Once(..) => SignIn::Once,
            Login::Browser(_) => SignIn::Browser,
            Login::Saved(_) => SignIn::Saved,
        }
    }

    fn category(&self) -> Option<Category> {
        self.page.category(self.overlay.as_ref())
    }

    fn select_category(&mut self, category: Category) -> Task<Message> {
        let Some(current) = self.category() else {
            return Task::none();
        };
        if current == category || (category != Category::Game && self.ready_game.is_none()) {
            return Task::none();
        }
        let direction = if current.adjacent(true) == category {
            1.0
        } else {
            -1.0
        };
        self.slide = Some((std::time::Instant::now(), direction));
        match category {
            Category::Game => self.show(Page::Ready),
            Category::Addons => return self.open_addons(),
            Category::BattleNet => {
                self.show(Page::Ready);
                self.configure_login();
            }
            Category::Settings => self.show(self.settings_root()),
        }
        view::reveal_focus()
    }

    fn settings_root(&self) -> Page {
        let proton = Settings::proton_directory(&self.paths.settings());
        Page::Settings(SettingsPage::Root(proton))
    }

    fn focused_action(&self) -> Option<Action> {
        self.focus.or_else(|| {
            if self.overlay.is_some() {
                return None;
            }
            match self.page {
                Page::AppUpdate { ref state, .. } => match state {
                    AppUpdate::Available(_) => Some(Action::UpdateApp),
                    AppUpdate::Checking(_) | AppUpdate::Failed(_) => Some(Action::SkipAppUpdate),
                    _ => None,
                },
                Page::Folder(_) => Some(if self.region.is_some() {
                    Action::Install
                } else {
                    Action::Region(Region::ALL[0])
                }),
                Page::Ready => Some(Action::Play),
                Page::Addons(_) => None,
                Page::Settings(ref page) => view::settings::preferred(self, page),
                Page::Failed(_) | Page::RuntimeFailed(_) | Page::UpdateCheckFailed => {
                    Some(Action::Retry)
                }
                Page::UpdateRequired(_) => Some(Action::Update),
                Page::Working if !self.cancelled() => Some(Action::CancelSetup),
                Page::Working | Page::Opening { .. } => None,
            }
        })
    }

    fn back_shortcut(&self) -> Option<(Shortcut, &'static str)> {
        match (&self.page, &self.overlay) {
            (_, Some(Overlay::Login(form))) if form.busy => None,
            (Page::Ready, Some(Overlay::Login(form))) if !form.password_form => {
                Some((Shortcut::ReturnToGame, "Back"))
            }
            (_, Some(_)) => Some((Shortcut::DismissOverlay, "Cancel")),
            (Page::Settings(SettingsPage::Root(_)), None) => Some((Shortcut::ReturnToGame, "Back")),
            (Page::Settings(_), None) => Some((Shortcut::ParentSettings, "Back")),
            (Page::Addons(manager), None) => manager
                .back_shortcut()
                .map(|(input, label)| (Shortcut::Addon(input), label)),
            (Page::Working, None) if !self.cancelled() => Some((Shortcut::CancelSetup, "Cancel")),
            (Page::AppUpdate { state, .. }, None) => match state {
                AppUpdate::Installing(_) => None,
                _ => Some((Shortcut::SkipAppUpdate, state.skip_label())),
            },
            _ => None,
        }
    }

    fn activate_shortcut(&mut self, shortcut: Shortcut) -> Task<Message> {
        if !self
            .back_shortcut()
            .is_some_and(|(current, _)| current == shortcut)
        {
            return Task::none();
        }
        let task = match shortcut {
            Shortcut::ReturnToGame => return self.select_category(Category::Game),
            Shortcut::DismissOverlay => {
                self.dismiss_overlay();
                return view::reveal_focus();
            }
            Shortcut::ParentSettings => {
                self.return_from_settings();
                return view::reveal_focus();
            }
            Shortcut::Addon(input) if input.command == addons::Command::Exit => {
                return self.select_category(Category::Game);
            }
            Shortcut::Addon(input) => return self.activate_addon(input),
            Shortcut::CancelSetup => self.close(),
            Shortcut::SkipAppUpdate => self.skip_app_update(),
        };
        Task::batch([task, view::reveal_focus()])
    }

    fn navigate(&mut self, button: PadButton) -> Task<Message> {
        if button == PadButton::Back {
            return self
                .back_shortcut()
                .map_or_else(Task::none, |(shortcut, _)| self.activate_shortcut(shortcut));
        }
        if matches!(button, PadButton::Left | PadButton::Right) {
            if let Some(current) = self.category() {
                return self.select_category(current.adjacent(button == PadButton::Right));
            }
            if matches!(self.page, Page::Settings(_)) {
                return Task::none();
            }
        }
        let actions = view::actions(self);
        if actions.is_empty() {
            return Task::none();
        }
        let current = self
            .focused_action()
            .and_then(|action| actions.iter().position(|candidate| *candidate == action));
        let next = match button {
            PadButton::Accept => {
                return Task::batch([
                    self.activate(actions[current.unwrap_or(0)]),
                    view::reveal_focus(),
                ]);
            }
            PadButton::Up | PadButton::Left => current.map_or(actions.len() - 1, |index| {
                (index + actions.len() - 1) % actions.len()
            }),
            PadButton::Down | PadButton::Right => {
                current.map_or(0, |index| (index + 1) % actions.len())
            }
            PadButton::Back => unreachable!(),
        };
        self.focus = Some(actions[next]);
        let field = match actions[next] {
            Action::Edit(field) => field.id(),
            _ => text_input::Id::new("launcher-no-text-field"),
        };
        Task::batch([text_input::focus(field), view::reveal_focus()])
    }

    fn activate(&mut self, action: Action) -> Task<Message> {
        if !view::actions(self).contains(&action) {
            return Task::none();
        }
        if matches!(self.page, Page::Settings(_)) {
            self.focus = Some(action);
        }
        match action {
            Action::Install => self.begin(Request::new(self.paths.game(), Operation::Install)),
            Action::Choose => {
                let root = self.ready_game.as_ref().map(|game| &game.root).or_else(|| {
                    self.last_request.as_ref().and_then(|request| {
                        (request.missing_folder == Some(MISSING_SAVED_FOLDER))
                            .then_some(&request.root)
                    })
                });
                self.open_overlay(Overlay::Folder {
                    path: root.map_or_else(String::new, |root| root.display().to_string()),
                    error: None,
                });
                self.focus = Some(Action::Edit(Field::Folder));
                text_input::focus(Field::Folder.id())
            }
            Action::ConfigureLogin => {
                self.configure_login();
                Task::none()
            }
            Action::BrowserLogin => {
                if let Some(game) = &self.ready_game {
                    self.login = Login::Browser(game.executable.clone());
                    self.show(Page::Ready);
                }
                Task::none()
            }
            Action::PasswordLogin => {
                self.open_overlay(Overlay::Login(LoginForm {
                    password_form: true,
                    ..LoginForm::default()
                }));
                self.focus = Some(Action::Edit(Field::Email));
                text_input::focus(Field::Email.id())
            }
            Action::ManualLogin => {
                self.login = Login::Manual;
                self.show(Page::Ready);
                Task::none()
            }
            Action::Update if matches!(self.page, Page::UpdateRequired(_)) => {
                let root = self
                    .last_request
                    .as_ref()
                    .map(|request| request.root.clone());
                root.map_or_else(Task::none, |root| {
                    self.begin(Request::new(root, Operation::Update))
                })
            }
            Action::Update => self.begin_ready(Operation::Update),
            Action::UpdateApp => self.install_app_update(),
            Action::SkipAppUpdate => self.skip_app_update(),
            Action::Retry => self
                .last_request
                .clone()
                .map_or_else(Task::none, |request| self.begin(request)),
            Action::CancelSetup | Action::ExitLauncher => self.close(),
            Action::Play => self.begin_ready(Operation::Play),
            Action::PlayAnyway => self
                .last_request
                .clone()
                .map_or_else(Task::none, |request| {
                    self.begin(Request {
                        operation: Operation::PlayAnyway,
                        play: true,
                        ..request
                    })
                }),
            Action::Addon(input) => self.activate_addon(input),
            Action::Graphics => {
                self.launch_preferences = self
                    .ready_game
                    .as_ref()
                    .and_then(|game| LaunchPreferences::read(&self.paths.settings(), &game.root));
                self.show(Page::Settings(SettingsPage::Graphics));
                self.vela_probe = self.page_epoch;
                self.vela = None;
                let probe = self.vela_probe;
                Task::perform(
                    async {
                        tokio::task::spawn_blocking(vela::Capabilities::detect)
                            .await
                            .ok()
                    },
                    move |capabilities| Message::VelaDetected(probe, capabilities),
                )
            }
            Action::Experimental => {
                self.show(Page::Settings(SettingsPage::Experimental));
                Task::none()
            }
            Action::Pick(setting) => {
                self.show(Page::Settings(SettingsPage::Picker(setting)));
                Task::none()
            }
            Action::Region(region) => {
                if matches!(self.page, Page::Settings(_)) {
                    if let Err(error) = launch::edit_profile(&self.paths.settings(), |profile| {
                        profile.insert("region".into(), region.code().into());
                        profile.insert("region_selected".into(), true.into());
                        Ok(())
                    }) {
                        self.settings_error =
                            Some(format!("{} {error}", tr("Could not save the game region.")));
                        return Task::none();
                    }
                    self.region = Some(region);
                    self.region_selected = true;
                    self.return_from_settings();
                    return Task::none();
                }
                if self.region.is_none() {
                    self.ask_folder("");
                }
                self.focus = Some(action);
                self.region = Some(region);
                self.region_selected = true;
                Task::none()
            }
            Action::ProtonVersion => {
                let return_error = match &self.page {
                    Page::RuntimeFailed(error) => Some(error.clone()),
                    _ => None,
                };
                let picker = ProtonPicker {
                    installed: ProtonInstallations::discover(&self.paths.home),
                    saved: Settings::proton_directory(&self.paths.settings()),
                    return_error,
                };
                self.show(Page::Settings(SettingsPage::Proton(picker)));
                Task::none()
            }
            Action::ProtonChoice(index) => {
                let Page::Settings(SettingsPage::Proton(picker)) = &self.page else {
                    return Task::none();
                };
                let directory = index.map(|index| picker.directories()[index].clone());
                let save = || {
                    if let Some(directory) = &directory {
                        ProtonInstallations::discover(&self.paths.home)?.installed(directory)?;
                    }
                    Settings::set_proton_directory(&self.paths.settings(), directory.as_deref())
                };
                if let Err(error) = save() {
                    self.settings_error = Some(error);
                    return Task::none();
                }
                self.return_from_settings();
                Task::none()
            }
            Action::Enhancements(enabled) => self.set_enhancements(enabled),
            Action::Polestar => {
                self.focus = Some(action);
                self.polestar = !self.polestar;
                Task::none()
            }
            Action::SmartGraphics => {
                self.focus = Some(action);
                self.smart_graphics = !self.smart_graphics;
                Task::none()
            }
            Action::LaunchChoice(choice) => {
                if let Some(game) = &self.ready_game {
                    match LaunchPreferences::update(&self.paths.settings(), &game.root, choice) {
                        Ok(preferences) => {
                            self.launch_preferences = Some(preferences);
                            self.settings_error = None;
                            if matches!(self.page, Page::Settings(SettingsPage::Picker(_))) {
                                self.return_from_settings();
                                return Task::none();
                            }
                        }
                        Err(error) => self.settings_error = Some(error),
                    }
                }
                Task::none()
            }
            Action::Edit(field) => {
                self.focus = Some(action);
                text_input::focus(field.id())
            }
            Action::Browse => self.browse(),
            Action::UseFolder => {
                let Some(Overlay::Folder { path, error }) = &mut self.overlay else {
                    return Task::none();
                };
                if path.trim().is_empty() {
                    *error = Some("Enter the path to the folder containing .build.info and Data.");
                    return text_input::focus(Field::Folder.id());
                }
                let root = PathBuf::from(path.as_str());
                self.begin(Request::new(root, Operation::Check))
            }
            Action::UseOnce | Action::SaveLogin => self.submit_login(action == Action::SaveLogin),
            Action::ForgetLogin => self.forget_login(),
        }
    }

    fn open_addons(&mut self) -> Task<Message> {
        let Some(game) = &self.ready_game else {
            return Task::none();
        };
        let manager = addons::Manager::new(
            game,
            self.paths.config.join("addon-options.json"),
            addons::LaunchAddons {
                polestar: self.polestar,
                smart_graphics: self.smart_graphics,
            },
            self.page_epoch + 1,
            self.paths.lock_session(),
        );
        let notices = manager.check_updates();
        let focus = manager.preferred().map(Action::Addon);
        self.show(Page::Addons(manager));
        self.focus = focus;
        Task::batch([notices, view::reveal_focus()])
    }

    fn configure_login(&mut self) {
        self.open_overlay(Overlay::Login(LoginForm::default()));
        self.focus = view::actions(self).first().copied();
    }

    fn browse(&mut self) -> Task<Message> {
        let Some(Overlay::Folder { path, .. }) = &self.overlay else {
            return Task::none();
        };
        let directory = self.paths.expand_root(Path::new(path));
        let mut dialog = rfd::AsyncFileDialog::new().set_title(tr("Select WoW Forever folder"));
        if directory.is_dir() {
            dialog = dialog.set_directory(directory);
        }
        let id = self.next_dialog;
        self.next_dialog += 1;
        self.folder_dialog = Some(id);
        Task::perform(
            async move {
                dialog
                    .pick_folder()
                    .await
                    .map(|folder| folder.path().to_path_buf())
            },
            move |path| Message::FolderSelected(id, path),
        )
    }

    fn submit_login(&mut self, save: bool) -> Task<Message> {
        let (Some(Overlay::Login(form)), Some(game)) = (&mut self.overlay, &self.ready_game) else {
            return Task::none();
        };
        let credentials = LoginCredentials {
            email: form.email.clone(),
            password: form.password.clone(),
            account: None,
        };
        if let Err(error) = credentials.validate() {
            form.notice = Some(error);
            return Task::none();
        }
        let executable = game.executable.clone();
        if save {
            form.busy = true;
            form.notice = Some("Opening Respec’s password storage…".into());
            Self::store_login(move || {
                crate::keyring::save(executable.clone(), credentials)?;
                Ok(Some(executable))
            })
        } else {
            self.login = Login::Once(executable, Arc::new(credentials));
            self.show(Page::Ready);
            Task::none()
        }
    }

    fn forget_login(&mut self) -> Task<Message> {
        let Some(Overlay::Login(form)) = &mut self.overlay else {
            return Task::none();
        };
        if !form.confirm_forget {
            form.confirm_forget = true;
            form.notice = Some(
                "Press Forget saved login again to remove it from Respec’s password storage."
                    .into(),
            );
            return Task::none();
        }
        form.email.clear();
        form.password.clear();
        form.busy = true;
        form.notice = Some("Opening Respec’s password storage…".into());
        let marker = self.paths.config.join("use-saved-login");
        Self::store_login(move || crate::keyring::forget(&marker).map(|()| None))
    }

    fn store_login(
        operation: impl FnOnce() -> Result<Option<PathBuf>, String> + Send + 'static,
    ) -> Task<Message> {
        Task::perform(
            async move {
                tokio::task::spawn_blocking(operation).await
                    .unwrap_or_else(|_| Err("Could not access system password storage. Sign in in the game instead.".into()))
            },
            Message::LoginStored,
        )
    }

    fn activate_addon(&mut self, input: addons::Input) -> Task<Message> {
        let (Page::Addons(manager), Some(game)) = (&mut self.page, &self.ready_game) else {
            return Task::none();
        };
        let task = manager.activate(input.command, game);
        self.focus = manager.preferred().map(Action::Addon);
        Task::batch([task, view::reveal_focus()])
    }

    fn dismiss_overlay(&mut self) {
        let Some(overlay) = self.overlay.take() else {
            return;
        };
        self.page_epoch += 1;
        self.folder_dialog = None;
        self.focus = Some(match overlay {
            Overlay::Folder { .. } => Action::Choose,
            Overlay::Login(form) if form.password_form => {
                self.open_overlay(Overlay::Login(LoginForm::default()));
                Action::PasswordLogin
            }
            Overlay::Login(_) => Action::ConfigureLogin,
        });
    }

    fn return_from_settings(&mut self) {
        let (destination, parent) = match &self.page {
            Page::Settings(SettingsPage::Graphics) => (self.settings_root(), Action::Graphics),
            Page::Settings(SettingsPage::Experimental) => {
                (self.settings_root(), Action::Experimental)
            }
            Page::Settings(SettingsPage::Picker(Setting::Enhancements))
                if self.displays.enhancement_slot() == EnhancementSlot::Single =>
            {
                (
                    Page::Settings(SettingsPage::Experimental),
                    Action::Pick(Setting::Enhancements),
                )
            }
            Page::Settings(SettingsPage::Picker(
                setting @ (Setting::Region | Setting::Enhancements),
            )) => (self.settings_root(), Action::Pick(*setting)),
            Page::Settings(SettingsPage::Picker(setting)) => (
                Page::Settings(SettingsPage::Graphics),
                Action::Pick(*setting),
            ),
            Page::Settings(SettingsPage::Proton(picker)) => (
                picker
                    .return_error
                    .clone()
                    .map_or_else(|| self.settings_root(), Page::RuntimeFailed),
                Action::ProtonVersion,
            ),
            _ => return,
        };
        self.show(destination);
        self.focus = Some(parent);
    }

    fn close(&mut self) -> Task<Message> {
        if let Page::Addons(manager) = &mut self.page
            && manager.busy()
        {
            manager.cancel_download();
            self.focus = manager.preferred().map(Action::Addon);
            return Task::none();
        }
        if matches!(&self.overlay, Some(Overlay::Login(form)) if form.busy)
            || matches!(
                self.page,
                Page::AppUpdate {
                    state: AppUpdate::Installing(_),
                    ..
                }
            )
        {
            return Task::none();
        }
        if let Some(active) = &self.active {
            if !matches!(self.page, Page::Opening { .. }) {
                active.cancel.store(true, Ordering::Relaxed);
                self.checks.status =
                    "Stopping setup. Downloaded data is kept for the next attempt.".into();
            }
            Task::none()
        } else {
            iced::exit()
        }
    }

    fn open_overlay(&mut self, overlay: Overlay) {
        self.page_epoch += 1;
        self.overlay = Some(overlay);
    }

    fn show(&mut self, page: Page) {
        self.page_epoch += 1;
        self.page = page;
        self.settings_error = None;
        self.overlay = None;
        self.folder_dialog = None;
        self.focus = None;
    }

    fn ask_folder(&mut self, detail: &str) {
        self.show(Page::Folder(detail.into()));
    }

    fn show_app_update(&mut self, request: Request, state: AppUpdate) {
        self.checks.status = match state {
            AppUpdate::Checking(_) => "Checking GitHub for Respec updates…",
            AppUpdate::Available(_) => "Choose whether to update Respec on the upper screen.",
            AppUpdate::Installing(_) => "Updating Respec: Forever",
            AppUpdate::Failed(_) => "See the upper screen for error details.",
        }
        .into();
        self.show(Page::AppUpdate { request, state });
    }

    fn install_app_update(&mut self) -> Task<Message> {
        let Page::AppUpdate {
            request,
            state: AppUpdate::Available(update),
        } = std::mem::replace(&mut self.page, Page::Working)
        else {
            unreachable!("UpdateApp is available only when there is an update");
        };
        let state = match session::start_app_update_job(move || update.install()) {
            Ok(result) => AppUpdate::Installing(result),
            Err(error) => AppUpdate::Failed(error.to_string()),
        };
        self.show_app_update(request, state);
        Task::none()
    }

    fn skip_app_update(&mut self) -> Task<Message> {
        if let Page::AppUpdate { request, .. } = &self.page {
            return self.begin(request.clone());
        }
        Task::none()
    }

    fn poll_app_update(&mut self) -> Task<Message> {
        let Page::AppUpdate { request, state } = &self.page else {
            return Task::none();
        };
        let state = match state {
            AppUpdate::Checking(result) => match result.try_recv() {
                Ok(Ok(Some(update))) => AppUpdate::Available(update),
                Ok(Ok(None)) => return self.skip_app_update(),
                Ok(Err(error)) => {
                    eprintln!("Could not check for Respec updates: {error}");
                    return self.skip_app_update();
                }
                Err(mpsc::TryRecvError::Disconnected) => return self.skip_app_update(),
                Err(mpsc::TryRecvError::Empty) => return Task::none(),
            },
            AppUpdate::Installing(result) => match result.try_recv() {
                Ok(Ok(child)) => {
                    let _ = self.restart.send(child);
                    return iced::exit();
                }
                Ok(Err(error)) => AppUpdate::Failed(error.to_string()),
                Err(mpsc::TryRecvError::Disconnected) => {
                    AppUpdate::Failed("The Respec update worker stopped unexpectedly.".into())
                }
                Err(mpsc::TryRecvError::Empty) => return Task::none(),
            },
            _ => return Task::none(),
        };
        self.show_app_update(request.clone(), state);
        Task::none()
    }

    fn begin_ready(&mut self, operation: Operation) -> Task<Message> {
        self.ready_game
            .as_ref()
            .map(|game| {
                let mut request = Request::new(game.root.clone(), operation);
                if operation == Operation::Play {
                    request.missing_folder = Some(MISSING_SAVED_FOLDER);
                }
                request
            })
            .map_or_else(Task::none, |request| self.begin(request))
    }

    fn begin(&mut self, mut request: Request) -> Task<Message> {
        let Some(region) = self.region else {
            return Task::none();
        };
        if self.active.is_some() {
            return Task::none();
        }
        request.root = self.paths.expand_root(&request.root);
        let login = self.login.clone();
        let settings = Settings {
            root: request.root.clone(),
            region: region.code().into(),
            region_selected: self.region_selected,
            polestar: self.polestar,
            smart_graphics: self.smart_graphics,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (sender, events) = mpsc::channel();
        let mut preparation = Preparation {
            enhancements: self.enhancements,
            checked_build: self.checked_build.take(),
            harvest: self.art_harvest.take(),
        };
        if !request.operation.plays_existing() {
            preparation.harvest = None;
        }
        let retry_operation = if request.operation == Operation::PlayAnyway {
            Operation::Play
        } else {
            request.operation
        };
        self.last_request = Some(Request {
            operation: retry_operation,
            ..request.clone()
        });
        self.active = Some(Active {
            request: request.clone(),
            cancel: cancel.clone(),
            events,
            opening: None,
        });
        self.checks.progress = None;
        self.checks.status.clear();
        self.show(Page::Working);

        let display = PlayDisplay::detect(&self.displays);
        let paths = self.paths.clone();
        let worker = thread::Builder::new()
            .name("respec-setup".into())
            .spawn(move || {
                let send = |event| {
                    let _ = sender.send(event);
                };
                let result = session::setup(
                    &paths,
                    &request,
                    settings,
                    &login,
                    display,
                    preparation,
                    &cancel,
                    &send,
                );
                send(Event::Done(result));
            });
        match worker {
            Ok(_) => Task::none(),
            Err(error) => self.finish(Err(tr_format(
                "Could not start setup: {error}",
                &[("error", &error)],
            )
            .into())),
        }
    }

    fn poll_worker(&mut self) -> Task<Message> {
        // Hide and Done can arrive in the same tick after a short game session.
        let mut tasks = Vec::new();
        while let Some(active) = &self.active {
            let result = match active.events.try_recv() {
                Ok(Event::Done(result)) => result,
                Ok(event) => {
                    tasks.push(self.session_event(event));
                    continue;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err("The setup worker stopped unexpectedly.".into())
                }
            };
            return Task::batch(tasks).chain(Task::batch([self.finish(result)]));
        }
        Task::batch(tasks)
    }

    fn cancelled(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.cancel.load(Ordering::Relaxed))
    }

    fn poll_art(&mut self) -> Task<Message> {
        if self.art_harvest.as_ref().is_some_and(ArtHarvest::finished) {
            self.art_harvest = None;
            let pack = self
                .ready_game
                .as_ref()
                .and_then(|game| crate::art::cached_art(&game.root));
            return self.set_art(pack);
        }
        Task::none()
    }

    fn set_art(&mut self, pack: Option<PathBuf>) -> Task<Message> {
        if self.art == pack {
            return Task::none();
        }
        self.art = pack;
        self.scene.set_art(self.art.as_deref());
        crate::skin::load_fonts(self.art.as_deref())
    }

    fn session_event(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Progress(message) if !self.cancelled() => {
                self.checks.progress = progress_fraction(&message);
                self.checks.status = message;
            }
            Event::Progress(_) => {}
            Event::Art(pack) => return self.set_art(pack),
            Event::Opening(opening) => {
                if let Some(active) = &mut self.active {
                    active.opening = Some(opening);
                }
            }
            Event::Hide => return self.hide_windows(),
            Event::Done(_) => unreachable!(),
        }
        Task::none()
    }

    fn open_game_when_ready(&mut self) {
        let cancelled = self.cancelled();
        // The companion can reuse the paused shell as soon as the status window opens.
        if !cancelled && self.lower.as_ref().is_some_and(|lower| !lower.ready()) {
            return;
        }
        let Some(opening) = self
            .active
            .as_mut()
            .and_then(|active| active.opening.take())
        else {
            return;
        };
        if !cancelled {
            if matches!(self.login, Login::Once(..)) {
                self.login = Login::Manual;
            }
            self.checks.status = "Opening the game…".into();
            self.show(Page::Opening {
                show_startup_hint: opening.show_startup_hint,
            });
        }
        let _ = opening.ready.send(!cancelled);
    }

    fn finish(&mut self, result: Result<Outcome, SetupError>) -> Task<Message> {
        let cancelled = self.cancelled();
        let active = self.active.take();
        let opened = matches!(self.page, Page::Opening { .. });
        if (cancelled && !opened)
            || (self.quit_after_play && matches!(result, Ok(Outcome::Played(_))))
        {
            return iced::exit();
        }
        if opened
            && let Some(active) = active
            && let Ok(root) = active.request.root.canonicalize()
            && let Some(settings) = Settings::read(&self.paths.settings())
            && settings.root == root
        {
            self.polestar = settings.polestar;
            self.smart_graphics = settings.smart_graphics;
        }
        self.checks.progress = None;
        match result {
            Ok(Outcome::ChinaSignIn) => {
                self.ready_game = None;
                self.last_request = None;
                self.region = None;
                self.ask_folder(launch::CHINA_SIGN_IN);
            }
            Ok(Outcome::Missing(detail)) => {
                self.ready_game = None;
                self.ask_folder(detail);
            }
            Ok(Outcome::Ready {
                game,
                saved_login,
                checked_build,
            }) => {
                self.checked_build = checked_build;
                self.art_harvest = ArtHarvest::start(&self.paths, &game.root);
                self.login = if saved_login.as_ref() == Some(&game.executable) {
                    Login::Saved(game.executable.clone())
                } else {
                    Login::Manual
                };
                self.ready_game = Some(game);
                self.saved_for = saved_login;
                self.show(Page::Ready);
            }
            Ok(Outcome::PowerOff) => return iced::exit(),
            Ok(Outcome::Played(game)) => {
                self.ready_game = Some(game);
                self.show(Page::Ready);
            }
            Err(error) => match error {
                SetupError::Failure(message) => {
                    eprintln!("{message}");
                    self.show(Page::Failed(message));
                }
                SetupError::Runtime(message) => {
                    eprintln!("{message}");
                    self.show(Page::RuntimeFailed(message));
                }
                SetupError::UpdateRequired(message) => {
                    self.show(Page::UpdateRequired(message));
                }
                SetupError::UpdateCheckFailed(message) => {
                    eprintln!("Could not check for a new build: {message}");
                    self.show(Page::UpdateCheckFailed);
                }
            },
        }
        if self.main_window.is_none() {
            self.open_windows()
        } else {
            Task::none()
        }
    }
}

fn progress_fraction(message: &str) -> Option<f32> {
    static FRACTION: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(\d+)\s*(?:%|/\s*(\d+))").unwrap());
    let capture = FRACTION.captures(message)?;
    let amount = capture[1].parse::<f32>().ok()?;
    let total = capture
        .get(2)
        .map_or(Some(100.0), |total| total.as_str().parse::<f32>().ok())?;
    (total > 0.0).then(|| (amount / total).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    use PadButton::{Accept, Back, Down, Left, Right, Up};
    use std::fs;

    fn ready(directory: &Path) -> Launcher {
        ready_with_displays(directory, 2, None)
    }

    fn ready_with_displays(
        directory: &Path,
        monitor_count: u32,
        steam_bottom: Option<PathBuf>,
    ) -> Launcher {
        let paths = Paths::for_test(directory);
        let root = directory.join("game");
        fs::create_dir_all(root.join("Data")).unwrap();
        fs::create_dir_all(root.join("_forever_")).unwrap();
        fs::write(root.join(".build.info"), "Product!STRING:0\nwowf\n").unwrap();
        fs::write(root.join("_forever_/Wow-arm64.exe"), "").unwrap();
        let game = launch::game_at(&root).unwrap().unwrap();
        let stored = Settings {
            root: game.root.clone(),
            region: "eu".into(),
            region_selected: true,
            polestar: false,
            smart_graphics: false,
        };
        stored.write(&paths.settings()).unwrap();
        let options = LauncherOptions {
            game_root: None,
            region: None,
            choose: false,
            download: false,
            update: false,
        };
        let mut launcher = Launcher::from_profile(
            Arc::new(paths),
            &options,
            Some(stored),
            Some(Region::Eu),
            None,
            StartupDisplays {
                monitor_count,
                steam_bottom,
            },
            mpsc::channel().0,
        );
        launcher.ready_game = Some(game);
        launcher.show(Page::Ready);
        launcher
    }

    fn navigate(launcher: &mut Launcher, keys: &[PadButton]) -> Action {
        for key in keys {
            let _ = launcher.navigate(*key);
        }
        launcher.focused_action().expect("one focused command")
    }

    #[test]
    fn setup_and_failure_screens_offer_exit_without_starting_or_retrying() {
        let dir = tempfile::tempdir().unwrap();
        let mut launcher = ready(dir.path());
        launcher.show(Page::Folder(String::new()));
        assert_eq!(navigate(&mut launcher, &[Down, Down]), Action::ExitLauncher);
        launcher.region = None;
        for page in [
            Page::Folder(String::new()),
            Page::Failed(String::new()),
            Page::RuntimeFailed(String::new()),
            Page::UpdateRequired(String::new()),
            Page::UpdateCheckFailed,
        ] {
            launcher.show(page);
            assert_eq!(navigate(&mut launcher, &[Up]), Action::ExitLauncher);
        }
    }

    #[test]
    fn first_run_offers_optional_addons_with_enhancements_off() {
        let dir = tempfile::tempdir().unwrap();
        let mut launcher = ready_with_displays(dir.path(), 1, None);
        launcher.ready_game = None;
        launcher.show(Page::Folder(String::new()));
        assert!(!launcher.enhancements);
        let actions = view::actions(&launcher);
        assert!(actions.contains(&Action::Polestar));
        assert!(actions.contains(&Action::SmartGraphics));
        assert!(!launcher.polestar);
        assert!(!launcher.smart_graphics);
        let _ = launcher.activate(Action::Polestar);
        let _ = launcher.activate(Action::SmartGraphics);
        assert!(launcher.polestar);
        assert!(launcher.smart_graphics);
    }

    #[test]
    fn browsing_each_graphics_picker_leaves_the_profile_alone_until_confirm() {
        let dir = tempfile::tempdir().unwrap();
        let mut launcher = ready(dir.path());
        let path = launcher.paths.settings();
        let root = launcher.ready_game.as_ref().unwrap().root.clone();
        assert_eq!(
            navigate(&mut launcher, &[Left, Accept]),
            Action::Pick(Setting::Vela)
        );
        assert_eq!(
            navigate(&mut launcher, &[Accept]),
            Action::LaunchChoice(LaunchChoice::Vela(vela::Mode::Off))
        );
        assert_eq!(
            navigate(&mut launcher, &[Down]),
            Action::LaunchChoice(LaunchChoice::Vela(vela::Mode::Off))
        );
        assert_eq!(
            navigate(&mut launcher, &[Back]),
            Action::Pick(Setting::Vela)
        );

        for (setting, choice) in [
            (
                Setting::RenderScale,
                LaunchChoice::GameResolution(launch::GameResolution::P720),
            ),
            (Setting::FrameLimit, LaunchChoice::FrameLimit(Some(30))),
            (
                Setting::VideoMemory,
                LaunchChoice::VideoMemoryLimit(Some(2048)),
            ),
            (Setting::LowMemory, LaunchChoice::LowMemoryGraphics(true)),
        ] {
            let before = fs::read(&path).unwrap();
            assert_eq!(navigate(&mut launcher, &[Down]), Action::Pick(setting));
            assert_eq!(
                navigate(&mut launcher, &[Accept, Down]),
                Action::LaunchChoice(choice)
            );
            assert_eq!(
                navigate(&mut launcher, &[Right]),
                Action::LaunchChoice(choice)
            );
            assert_eq!(
                navigate(&mut launcher, &[Left]),
                Action::LaunchChoice(choice)
            );
            assert_eq!(navigate(&mut launcher, &[Back]), Action::Pick(setting));
            assert_eq!(fs::read(&path).unwrap(), before);
            assert_eq!(
                navigate(&mut launcher, &[Accept, Down, Accept]),
                Action::Pick(setting)
            );
            assert!(
                LaunchPreferences::read(&path, &root)
                    .unwrap()
                    .selected(choice)
            );
            assert_eq!(
                navigate(&mut launcher, &[Accept]),
                Action::LaunchChoice(choice)
            );
            assert_eq!(navigate(&mut launcher, &[Back]), Action::Pick(setting));
        }
        assert_eq!(navigate(&mut launcher, &[Back]), Action::Graphics);
    }

    #[test]
    fn region_and_enhancements_cancel_and_save_to_their_own_rows() {
        let dir = tempfile::tempdir().unwrap();
        let mut launcher = ready(dir.path());
        let path = launcher.paths.settings();
        let before = fs::read(&path).unwrap();
        assert_eq!(
            navigate(&mut launcher, &[Left, Down, Down, Down, Accept]),
            Action::Region(Region::Eu)
        );
        assert_eq!(
            navigate(&mut launcher, &[Down, Back]),
            Action::Pick(Setting::Region)
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(
            navigate(&mut launcher, &[Accept, Down, Accept]),
            Action::Pick(Setting::Region)
        );
        assert_eq!(Settings::read(&path).unwrap().region, "kr");
        assert_eq!(
            navigate(&mut launcher, &[Up, Accept]),
            Action::Enhancements(true)
        );
        assert_eq!(
            navigate(&mut launcher, &[Up, Back]),
            Action::Pick(Setting::Enhancements)
        );
        assert!(EnhancementSlot::Dual.read(&path));
        assert_eq!(
            navigate(&mut launcher, &[Accept, Up, Accept]),
            Action::Pick(Setting::Enhancements)
        );
        let saved = Settings::read(&path).unwrap();
        assert!(!EnhancementSlot::Dual.read(&path));
        assert_eq!(saved.region, "kr");
        assert_eq!(navigate(&mut launcher, &[Back]), Action::Play);
    }

    #[test]
    fn single_screen_enhancements_are_opt_in_and_restore_focus_after_back_or_save() {
        let dir = tempfile::tempdir().unwrap();
        let launcher = ready_with_displays(dir.path(), 1, None);
        let path = launcher.paths.settings();
        EnhancementSlot::Dual.save(&path, true).unwrap();
        let mut launcher = ready_with_displays(dir.path(), 1, None);
        let before = fs::read(&path).unwrap();
        let picker = Action::Pick(Setting::Enhancements);
        assert_eq!(
            navigate(&mut launcher, &[Left, Down, Down]),
            Action::Experimental
        );
        assert_eq!(navigate(&mut launcher, &[Accept]), picker);
        assert_eq!(view::actions(&launcher), vec![picker]);
        assert_eq!(
            navigate(&mut launcher, &[Accept]),
            Action::Enhancements(false)
        );
        assert_eq!(navigate(&mut launcher, &[Down, Back]), picker);
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(navigate(&mut launcher, &[Accept, Down, Accept]), picker);
        assert_eq!(navigate(&mut launcher, &[Back]), Action::Experimental);
        assert_eq!(
            navigate(&mut launcher, &[Down]),
            Action::Pick(Setting::Region)
        );
        assert_eq!(navigate(&mut launcher, &[Back]), Action::Play);

        let mut launcher = ready_with_displays(dir.path(), 1, None);
        assert_eq!(
            navigate(&mut launcher, &[Left, Down, Down, Accept, Accept]),
            Action::Enhancements(true)
        );
        assert_eq!(navigate(&mut launcher, &[Up, Accept]), picker);
        assert_eq!(navigate(&mut launcher, &[Back, Back]), Action::Play);

        let mut launcher = ready_with_displays(dir.path(), 1, None);
        assert_eq!(
            navigate(&mut launcher, &[Left, Down, Down, Accept, Accept]),
            Action::Enhancements(false)
        );
        let mut launcher = ready(dir.path());
        assert_eq!(
            navigate(&mut launcher, &[Left, Down, Down, Accept]),
            Action::Enhancements(true)
        );
    }

    #[test]
    fn steam_bottom_display_keeps_the_dual_picker_when_one_monitor_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let mut launcher =
            ready_with_displays(dir.path(), 1, Some(dir.path().join("gamescope-secondary")));
        assert!(!launcher.desktop_split);
        assert_eq!(
            navigate(&mut launcher, &[Left, Down, Down, Accept]),
            Action::Enhancements(true)
        );
        assert_eq!(
            navigate(&mut launcher, &[Up, Accept]),
            Action::Pick(Setting::Enhancements)
        );
        assert!(!EnhancementSlot::Dual.read(&launcher.paths.settings()));
        assert!(!EnhancementSlot::Single.read(&launcher.paths.settings()));
    }

    #[test]
    fn proton_picker_restores_the_runtime_error_on_cancel_and_save() {
        let dir = tempfile::tempdir().unwrap();
        let mut launcher = ready(dir.path());
        let path = launcher.paths.settings();
        let steam = dir
            .path()
            .join(".local/share/Steam/compatibilitytools.d/armada-proton");
        fs::create_dir_all(&steam).unwrap();
        std::os::unix::fs::symlink("/bin/true", steam.join("proton")).unwrap();
        Settings::set_proton_directory(&path, Some(&steam)).unwrap();
        launcher.show(Page::RuntimeFailed("Runtime failed".into()));
        assert_eq!(
            navigate(&mut launcher, &[Down, Accept]),
            Action::ProtonChoice(Some(0))
        );
        assert_eq!(navigate(&mut launcher, &[Up, Back]), Action::ProtonVersion);
        assert_eq!(Settings::proton_directory(&path), Some(steam));
        assert_eq!(
            navigate(&mut launcher, &[Accept, Up, Accept]),
            Action::ProtonVersion
        );
        assert_eq!(Settings::proton_directory(&path), None);
        assert!(
            matches!(launcher.page, Page::RuntimeFailed(ref error) if error == "Runtime failed")
        );
    }

    #[test]
    fn failed_graphics_save_keeps_the_picker_and_the_saved_value() {
        let dir = tempfile::tempdir().unwrap();
        let mut launcher = ready(dir.path());
        let path = launcher.paths.settings();
        let before = fs::read(&path).unwrap();
        let _ = navigate(&mut launcher, &[Left, Accept, Down, Down, Accept, Down]);
        fs::remove_file(path.with_extension("lock")).unwrap();
        fs::create_dir(path.with_extension("lock")).unwrap();
        assert_eq!(
            navigate(&mut launcher, &[Accept]),
            Action::LaunchChoice(LaunchChoice::FrameLimit(Some(30)))
        );
        assert!(launcher.settings_error.is_some());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(
            navigate(&mut launcher, &[Back, Accept]),
            Action::LaunchChoice(LaunchChoice::FrameLimit(None))
        );
        assert!(launcher.settings_error.is_none());
    }

    #[test]
    fn setup_region_remains_pending_until_install_or_folder_selection() {
        let dir = tempfile::tempdir().unwrap();
        let mut launcher = ready(dir.path());
        let path = launcher.paths.settings();
        fs::remove_file(&path).unwrap();
        launcher.ready_game = None;
        launcher.region = None;
        launcher.ask_folder("");
        assert_eq!(
            navigate(&mut launcher, &[Down, Accept]),
            Action::Region(Region::Eu)
        );
        assert_eq!(launcher.region, Some(Region::Eu));
        assert!(view::actions(&launcher).contains(&Action::Install));
        assert!(!path.exists());
    }

    #[test]
    fn category_navigation_wraps_in_tab_order() {
        let order = [
            Category::Game,
            Category::Addons,
            Category::BattleNet,
            Category::Settings,
            Category::Game,
        ];
        for pair in order.windows(2) {
            assert_eq!(pair[0].adjacent(true), pair[1]);
            assert_eq!(pair[1].adjacent(false), pair[0]);
        }
    }

    fn exits(task: Task<Message>) -> bool {
        use iced::futures::{StreamExt, executor::block_on};

        iced_runtime::task::into_stream(task).is_some_and(|stream| {
            block_on(
                stream.any(|action| async move { matches!(action, iced_runtime::Action::Exit) }),
            )
        })
    }

    #[test]
    fn game_wraps_between_play_and_exit_and_only_accept_exits() {
        let dir = tempfile::tempdir().unwrap();
        let mut launcher = ready(dir.path());
        assert_eq!(
            view::actions(&launcher),
            [Action::Play, Action::Choose, Action::ExitLauncher]
        );
        let root = &launcher.ready_game.as_ref().unwrap().root;
        fs::write(root.join(".ds-streamed"), "").unwrap();
        assert_eq!(
            view::actions(&launcher),
            [
                Action::Play,
                Action::Update,
                Action::Choose,
                Action::ExitLauncher
            ]
        );
        assert_eq!(navigate(&mut launcher, &[Up]), Action::ExitLauncher);
        assert!(!exits(launcher.navigate(Back)));
        assert_eq!(navigate(&mut launcher, &[Down]), Action::Play);
        assert_eq!(navigate(&mut launcher, &[Up]), Action::ExitLauncher);
        assert!(exits(launcher.navigate(Accept)));

        let _ = launcher.activate(Action::Choose);
        assert!(!exits(
            launcher.update(Message::Action(Action::ExitLauncher))
        ));
        assert!(matches!(launcher.overlay, Some(Overlay::Folder { .. })));
    }

    #[test]
    fn settings_without_enabled_choices_only_offers_the_back_shortcut() {
        let dir = tempfile::tempdir().unwrap();
        let mut launcher = ready(dir.path());
        assert_eq!(
            navigate(&mut launcher, &[Left, Up]),
            Action::Pick(Setting::Region)
        );
        assert_eq!(
            navigate(&mut launcher, &[Down, Accept]),
            Action::Pick(Setting::Vela)
        );
        launcher.launch_preferences = None;
        let _ = launcher.navigate(Accept);
        assert!(view::actions(&launcher).is_empty());
        for key in [Up, Down, Left, Right, Accept] {
            let _ = launcher.navigate(key);
            assert!(launcher.focused_action().is_none());
            assert!(matches!(
                launcher.page,
                Page::Settings(SettingsPage::Picker(Setting::Vela))
            ));
        }
        let (shortcut, label) = launcher.back_shortcut().unwrap();
        assert_eq!(label, "Back");
        let _ = launcher.update(Message::Shortcut(launcher.page_epoch, shortcut));
        assert_eq!(launcher.focused_action(), Some(Action::Pick(Setting::Vela)));
        let _ = launcher.navigate(Back);
        assert_eq!(launcher.focused_action(), Some(Action::Graphics));
        assert_eq!(navigate(&mut launcher, &[Back]), Action::Play);
    }

    #[test]
    fn back_dismisses_forms_and_restores_focus() {
        let dir = tempfile::tempdir().unwrap();
        let mut launcher = ready(dir.path());
        launcher.ask_folder("");
        let _ = launcher.activate(Action::Choose);
        assert_eq!(navigate(&mut launcher, &[Up]), Action::Browse);
        let (shortcut, label) = launcher.back_shortcut().unwrap();
        assert_eq!(label, "Cancel");
        let footer = Message::Shortcut(launcher.page_epoch, shortcut);
        let _ = launcher.update(footer.clone());
        assert_eq!(launcher.focused_action(), Some(Action::Choose));
        assert!(matches!(launcher.page, Page::Folder(_)));
        let _ = launcher.activate(Action::Choose);
        let _ = launcher.update(footer);
        assert!(matches!(launcher.overlay, Some(Overlay::Folder { .. })));
        assert_eq!(navigate(&mut launcher, &[Back]), Action::Choose);

        launcher.show(Page::Ready);
        let _ = launcher.select_category(Category::BattleNet);
        assert_eq!(navigate(&mut launcher, &[Up]), Action::PasswordLogin);
        assert_eq!(
            navigate(&mut launcher, &[Accept]),
            Action::Edit(Field::Email)
        );
        assert_eq!(navigate(&mut launcher, &[Up]), Action::UseOnce);
        let (shortcut, _) = launcher.back_shortcut().unwrap();
        let footer = Message::Shortcut(launcher.page_epoch, shortcut);
        let Some(Overlay::Login(form)) = &mut launcher.overlay else {
            panic!()
        };
        form.busy = true;
        let _ = launcher.update(footer);
        let _ = launcher.navigate(Back);
        assert!(
            matches!(&launcher.overlay, Some(Overlay::Login(form)) if form.busy && form.password_form)
        );
        assert!(launcher.back_shortcut().is_none());
        let Some(Overlay::Login(form)) = &mut launcher.overlay else {
            panic!()
        };
        form.busy = false;
        assert_eq!(navigate(&mut launcher, &[Back]), Action::PasswordLogin);
        assert_eq!(navigate(&mut launcher, &[Back]), Action::Play);
    }

    #[test]
    fn stale_addon_footer_cannot_leave_a_new_phase() {
        let dir = tempfile::tempdir().unwrap();
        let mut launcher = ready(dir.path());
        let _ = launcher.select_category(Category::Addons);
        let (browse_back, _) = launcher.back_shortcut().unwrap();
        let Some(Action::Addon(open)) = launcher.focused_action() else {
            panic!("Expected an add-on to be focused on the browse page");
        };
        let _ = launcher.navigate(Accept);
        let (detail_back, _) = launcher.back_shortcut().unwrap();
        let footer = Message::Shortcut(launcher.page_epoch, detail_back);
        let _ = launcher.update(Message::Shortcut(launcher.page_epoch, browse_back));
        assert_eq!(launcher.category(), None);
        let _ = launcher.update(footer.clone());
        assert_eq!(launcher.category(), Some(Category::Addons));
        assert!(matches!(
            launcher.focused_action(),
            Some(Action::Addon(current)) if current.command == open.command
        ));
        let _ = launcher.navigate(Accept);
        let _ = launcher.update(footer);
        assert_eq!(launcher.category(), None);
        let _ = launcher.navigate(Back);
        assert_eq!(navigate(&mut launcher, &[Back]), Action::Play);
    }

    #[test]
    fn busy_setup_keeps_cancel_available_until_requested() {
        let dir = tempfile::tempdir().unwrap();
        let mut launcher = ready(dir.path());
        let (_tx, events) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        launcher.active = Some(Active {
            request: Request::new(dir.path().into(), Operation::Install),
            cancel: Arc::clone(&cancel),
            events,
            opening: None,
        });
        launcher.show(Page::Working);
        assert_eq!(launcher.focused_action(), Some(Action::CancelSetup));
        assert!(!exits(launcher.navigate(Back)));
        assert!(cancel.load(Ordering::Relaxed));
        assert!(view::actions(&launcher).is_empty());
        assert!(launcher.back_shortcut().is_none());
    }

    #[test]
    fn app_update_shortcut_is_available_until_installing() {
        let dir = tempfile::tempdir().unwrap();
        let mut launcher = ready(dir.path());
        let (_tx, rx) = mpsc::channel();
        let request = Request::new(dir.path().into(), Operation::Check);
        for (state, label) in [
            (AppUpdate::Checking(rx), "Skip for this launch"),
            (AppUpdate::Failed("Update failed".into()), "Continue"),
        ] {
            launcher.show(Page::AppUpdate {
                request: request.clone(),
                state,
            });
            assert_eq!(launcher.focused_action(), Some(Action::SkipAppUpdate));
            assert_eq!(
                launcher.back_shortcut(),
                Some((Shortcut::SkipAppUpdate, label))
            );
        }
        let (_tx, rx) = mpsc::channel();
        launcher.show(Page::AppUpdate {
            request,
            state: AppUpdate::Installing(rx),
        });
        assert!(launcher.back_shortcut().is_none());
    }

    #[test]
    fn categories_are_available_only_on_root_screens() {
        let login = Overlay::Login(LoginForm::default());
        let password = Overlay::Login(LoginForm {
            password_form: true,
            ..LoginForm::default()
        });
        let busy_login = Overlay::Login(LoginForm {
            busy: true,
            ..LoginForm::default()
        });
        let folder = Overlay::Folder {
            path: String::new(),
            error: None,
        };

        assert_eq!(Page::Ready.category(None), Some(Category::Game));
        assert_eq!(
            Page::Settings(SettingsPage::Root(None)).category(None),
            Some(Category::Settings)
        );
        assert_eq!(
            Page::Ready.category(Some(&login)),
            Some(Category::BattleNet)
        );
        assert_eq!(Page::Ready.category(Some(&password)), None);
        assert_eq!(Page::Ready.category(Some(&busy_login)), None);
        assert_eq!(Page::Ready.category(Some(&folder)), None);
        assert_eq!(
            Page::Settings(SettingsPage::Picker(Setting::Region)).category(None),
            None
        );
        assert_eq!(Page::Settings(SettingsPage::Graphics).category(None), None);
        assert_eq!(Page::Working.category(None), None);
        assert_eq!(Page::Failed(String::new()).category(Some(&login)), None);
    }
}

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
use serde::{Deserialize, Serialize};

use crate::appearance::{Appearance, Presentation};
use crate::appimage::{self, AppImage, RestartNotice};
use crate::companion::controller::Display as ControllerDisplay;
use crate::launch::{
    self, Game, LaunchChoice, LaunchPreferences, LoginCredentials, ProtonInstallations, Region,
    Settings, vela,
};
use crate::loading::LoadingScene;
use crate::localization::{tr, tr_format};
use crate::platform::{self, PadButton, PadInput};
use crate::skin::{self, ButtonArt};

use lower::{Context, LowerWindow, Press, Shortcut, SignIn, Snapshot, Status};
use session::{
    ArtHarvest, Event, MISSING_SAVED_FOLDER, Opening, Operation, Outcome, Paths, Preparation,
    Request, SetupError, Step,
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
    ManualLogin,
    Update,
    UpdateApp,
    SkipAppUpdate,
    Retry,
    CancelSetup,
    Play,
    PlayAnyway,
    Menu,
    Back,
    Graphics,
    Vela,
    Region(Region),
    ProtonVersion,
    ProtonChoice(Option<usize>),
    Enhancements,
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

#[derive(Clone, Debug)]
enum Message {
    Action(Action),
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
    Shortcut(Press),
    Animate,
    Tick,
}

enum Page {
    AppUpdate {
        request: Request,
        state: AppUpdate,
    },
    Folder(String),
    Working,
    Opening {
        show_startup_hint: bool,
    },
    Ready,
    Menu,
    Graphics,
    ProtonVersion(ProtonPicker),
    Vela,
    Failed(String),
    RuntimeFailed(String),
    UpdateRequired(String),
    UpdateCheckFailed,
}

struct ProtonPicker {
    installed: Result<ProtonInstallations, String>,
    saved: Option<PathBuf>,
    error: Option<String>,
    return_error: Option<String>,
}

impl ProtonPicker {
    fn directories(&self) -> &[PathBuf] {
        self.installed
            .as_ref()
            .map_or(&[], ProtonInstallations::directories)
    }

    fn selected(&self, index: Option<usize>) -> bool {
        self.saved.as_deref() == index.map(|index| self.directories()[index].as_path())
    }
}

enum AppUpdate {
    Checking(mpsc::Receiver<io::Result<Option<appimage::Update>>>),
    Available(appimage::Update),
    Installing(mpsc::Receiver<io::Result<Child>>),
    Failed(String),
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
}

struct Active {
    request: Request,
    cancel: Arc<AtomicBool>,
    events: mpsc::Receiver<Event>,
    opening: Option<Opening>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
enum CheckState {
    Idle,
    Running,
    Failed,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Checks {
    step: Step,
    state: CheckState,
    art_ready: bool,
    status: String,
    progress: Option<f32>,
}

struct Launcher {
    paths: Arc<Paths>,
    appearance: Presentation,
    scene: LoadingScene,
    button_art: ButtonArt,
    main_window: Option<window::Id>,
    checks_window: Option<window::Id>,
    main_size: Size,
    checks_size: Size,
    desktop_split: bool,
    lower: Option<LowerWindow>,
    art: Option<PathBuf>,
    shortcut_epoch: u64,
    monitor_count: u32,
    quit_after_play: bool,
    input: Option<PadInput>,
    pad_display: ControllerDisplay,
    focus: Option<Action>,
    page: Page,
    overlay: Option<Overlay>,
    folder_dialog: Option<u64>,
    next_dialog: u64,
    region: Option<Region>,
    region_selected: bool,
    enhancements: bool,
    enhancements_error: Option<String>,
    polestar: bool,
    smart_graphics: bool,
    launch_preferences: Option<LaunchPreferences>,
    graphics_error: Option<String>,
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
        let steam = launch::launched_by_steam();
        let art = crate::art::cached_art(&paths.expand_root(&root));
        let mut scene = LoadingScene::new(&paths.assets);
        scene.set_art(art.as_deref());
        let mut launcher = Self {
            paths,
            appearance: Appearance::read().presentation(),
            scene,
            button_art: ButtonArt::load(art.as_deref(), 1.0),
            main_window: None,
            checks_window: None,
            main_size: WINDOW_SIZE,
            checks_size: WINDOW_SIZE,
            desktop_split: false,
            lower: None,
            shortcut_epoch: 0,
            monitor_count: platform::monitor_count(),
            quit_after_play: steam
                || options.game_root.is_some()
                || options.download
                || options.update,
            input: None,
            pad_display: ControllerDisplay::for_launcher(),
            focus: None,
            page: Page::Working,
            overlay: None,
            folder_dialog: None,
            next_dialog: 0,
            region: region.ok(),
            region_selected: options.region.is_some()
                || stored
                    .as_ref()
                    .is_some_and(|settings| settings.region_selected),
            enhancements: stored
                .as_ref()
                .map_or_else(launch::enhancements_default, |settings| {
                    settings.enhancements
                }),
            enhancements_error: None,
            polestar: stored.as_ref().is_some_and(|settings| settings.polestar),
            smart_graphics: stored
                .as_ref()
                .is_some_and(|settings| settings.smart_graphics),
            launch_preferences: None,
            graphics_error: None,
            vela: None,
            vela_probe: 0,
            ready_game: None,
            saved_for: None,
            last_request: None,
            checked_build: None,
            art_harvest: None,
            active: None,
            login: Login::Discover,
            checks: Checks {
                step: Step::Folder,
                state: CheckState::Idle,
                art_ready: art.is_some(),
                status: String::new(),
                progress: None,
            },
            art: art.clone(),
            restart,
            restart_notice: RestartNotice::from_env(),
        };

        launcher.configure_lower_display();
        let windows = Task::batch([
            launcher.open_windows(),
            crate::skin::load_fonts(art.as_deref()),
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

    fn title(&self, id: window::Id) -> String {
        if self.checks_window == Some(id) {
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
        let bottom = launch::launched_by_steam()
            .then(platform::bottom_display)
            .flatten();
        self.desktop_split = bottom.is_none() && platform::can_split_setup();
        self.lower = bottom.as_deref().and_then(LowerWindow::open);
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

    fn open_checks_window(&mut self) -> Task<Message> {
        if !self.desktop_split {
            return Task::none();
        }
        let (id, open) = window::open(self.window_settings());
        self.checks_window = Some(id);
        open.map(Message::WindowOpened)
    }

    fn open_windows(&mut self) -> Task<Message> {
        self.input = Some(PadInput::launcher());
        self.scene.advance();
        let checks = self.open_checks_window();
        let (id, open) = window::open(self.window_settings());
        self.main_window = Some(id);
        checks.chain(open.map(Message::WindowOpened))
    }

    fn toggle_enhancements(&mut self) -> Task<Message> {
        self.focus = Some(Action::Enhancements);
        let enabled = !self.enhancements;
        if let Err(error) = Settings::set_enhancements(&self.paths.settings(), enabled) {
            self.enhancements_error = Some(error);
            return Task::none();
        }
        self.enhancements_error = None;
        self.enhancements = enabled;
        self.configure_lower_display();
        if enabled {
            let checks = self.open_checks_window();
            if let Some(id) = self.main_window.filter(|_| self.desktop_split) {
                return checks.chain(
                    platform::place(id, "upper")
                        .discard()
                        .chain(window::gain_focus(id)),
                );
            }
            checks
        } else {
            self.checks_window
                .take()
                .map_or_else(Task::none, window::close)
        }
    }

    fn hide_windows(&mut self) -> Task<Message> {
        self.input = None;
        Task::batch(
            [self.main_window.take(), self.checks_window.take()]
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
                self.scene.frames().map(|_| Message::Animate),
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
            Message::WindowOpened(id) if self.checks_window == Some(id) => {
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
                } else if self.checks_window == Some(id) {
                    self.checks_size = size;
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
                if self.checks_window == Some(id) =>
            {
                self.desktop_split = false;
                self.checks_window = None;
                window::close(id)
            }
            Message::CloseRequested(id) if self.main_window == Some(id) => self.close(),
            Message::CloseRequested(_) | Message::LowerPlaced(..) => Task::none(),
            Message::Shortcut(press) => self.shortcut(press),
            Message::Key(id, button) if self.main_window == Some(id) => self.navigate(button),
            Message::Key(_, _) => Task::none(),
            Message::Action(action) => self.activate(action),
            Message::VelaDetected(probe, capabilities) => {
                if self.vela_probe == probe {
                    self.vela = capabilities;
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
                self.scene.advance();
                Task::none()
            }
            Message::Tick => {
                let mut tasks = vec![
                    self.poll_app_update(),
                    self.poll_worker(),
                    self.poll_art(),
                ];
                match self.lower.as_mut().map(LowerWindow::poll) {
                    Some(Ok(presses)) => {
                        for press in presses {
                            tasks.push(self.shortcut(press));
                        }
                    }
                    Some(Err(error)) => {
                        eprintln!("Lower-screen status is unavailable: {error}");
                        self.lower = None;
                    }
                    None => {}
                }
                while let Some(button) = self.input.as_ref().and_then(PadInput::take) {
                    tasks.push(self.navigate(button));
                }
                self.open_game_when_ready();
                self.publish_status();
                Task::batch(tasks)
            }
        }
    }

    fn split(&self) -> bool {
        self.checks_window.is_some() || self.lower.as_ref().is_some_and(LowerWindow::ready)
    }

    fn sign_in(&self) -> SignIn {
        match self.login {
            Login::Discover | Login::Manual => SignIn::InGame,
            Login::Once(..) => SignIn::Once,
            Login::Saved(_) => SignIn::Saved,
        }
    }

    fn status(&self) -> Status {
        let context = match (&self.overlay, &self.page) {
            (Some(Overlay::Folder { .. }), _) => Context::FolderEntry,
            (Some(Overlay::Login(form)), _) => Context::BattleNet { busy: form.busy },
            (None, Page::Folder(_)) if self.region.is_some() => Context::Folder,
            (None, Page::Ready) => Context::Ready,
            (None, Page::Opening { .. }) => Context::Opening,
            (None, Page::Failed(_) | Page::RuntimeFailed(_)) => Context::Failed,
            (None, Page::UpdateRequired(_)) => Context::UpdateRequired,
            (None, Page::UpdateCheckFailed) => Context::UpdateCheckFailed,
            _ => Context::Checks,
        };
        Status {
            context,
            sign_in: self.ready_game.as_ref().map(|_| self.sign_in()),
            epoch: self.shortcut_epoch,
        }
    }

    fn shortcut(&mut self, press: Press) -> Task<Message> {
        let Some(id) = self.main_window else {
            return Task::none();
        };
        if !self.status().accepts(press) {
            return Task::none();
        }
        let action = match press.shortcut {
            Shortcut::Play => Action::Play,
            Shortcut::PlayAnyway => Action::PlayAnyway,
            Shortcut::BattleNet => Action::ConfigureLogin,
            Shortcut::ChooseFolder => Action::Choose,
            Shortcut::Retry => Action::Retry,
        };
        Task::batch([window::gain_focus(id), self.activate(action)])
    }

    fn publish_status(&mut self) {
        if self.lower.is_none() {
            return;
        }
        let snapshot = self.main_window.map(|_| Snapshot {
            status: self.status(),
            checks: self.checks.clone(),
            art: self
                .art
                .as_ref()
                .map(|path| path.as_os_str().as_encoded_bytes().to_vec()),
        });
        if let Some(lower) = &mut self.lower
            && let Err(error) = lower.publish(snapshot)
        {
            eprintln!("Could not send lower-screen status: {error}");
            self.lower = None;
        }
    }

    fn focused_action(&self) -> Option<Action> {
        self.focus.or_else(|| {
            if self.overlay.is_some() {
                return None;
            }
            match self.page {
                Page::AppUpdate { ref state, .. } => match state {
                    AppUpdate::Available(_) => Some(Action::UpdateApp),
                    AppUpdate::Checking(_) | AppUpdate::Failed(_) => {
                        Some(Action::SkipAppUpdate)
                    }
                    _ => None,
                },
                Page::Folder(_) => Some(if self.region.is_some() {
                    Action::Install
                } else {
                    Action::Region(Region::ALL[0])
                }),
                Page::Ready => Some(Action::Play),
                Page::Menu => Some(Action::Choose),
                Page::Graphics => Some(Action::Vela),
                Page::Vela => Some(Action::LaunchChoice(LaunchChoice::Vela(vela::Mode::Off))),
                Page::ProtonVersion(_) => Some(Action::ProtonChoice(None)),
                Page::Failed(_) | Page::RuntimeFailed(_) | Page::UpdateCheckFailed => {
                    Some(Action::Retry)
                }
                Page::UpdateRequired(_) => Some(Action::Update),
                Page::Working if !self.cancelled() => Some(Action::CancelSetup),
                Page::Working | Page::Opening { .. } => None,
            }
        })
    }

    fn navigate(&mut self, button: PadButton) -> Task<Message> {
        let actions = view::actions(self);
        if button == PadButton::Back {
            return view::back_shortcut(&self.page, self.overlay.is_some(), &actions)
                .map_or_else(Task::none, |(action, _)| {
                    Task::batch([self.activate(action), view::reveal_focus()])
                });
        }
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
                self.open_overlay(Overlay::Login(LoginForm::default()));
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
            Action::CancelSetup => self.close(),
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
            Action::Menu => {
                self.show(Page::Menu);
                Task::none()
            }
            Action::Back => self.back(),
            Action::Graphics => {
                self.graphics_error = None;
                self.launch_preferences = self
                    .ready_game
                    .as_ref()
                    .and_then(|game| LaunchPreferences::read(&self.paths.settings(), &game.root));
                self.show(Page::Graphics);
                self.vela_probe = self.shortcut_epoch;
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
            Action::Vela => {
                self.graphics_error = None;
                self.show(Page::Vela);
                let mode = self.launch_preferences.unwrap_or_default().vela;
                if view::vela_mode_enabled(self, mode) {
                    self.focus = Some(Action::LaunchChoice(LaunchChoice::Vela(mode)));
                }
                Task::none()
            }
            Action::Region(region) => {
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
                    error: None,
                    return_error,
                };
                let selected = picker
                    .directories()
                    .iter()
                    .position(|directory| Some(directory) == picker.saved.as_ref());
                self.show(Page::ProtonVersion(picker));
                self.focus = Some(Action::ProtonChoice(selected));
                view::reveal_focus()
            }
            Action::ProtonChoice(index) => {
                let Page::ProtonVersion(picker) = &mut self.page else {
                    return Task::none();
                };
                let directory = index.map(|index| picker.directories()[index].clone());
                let save = || {
                    if let Some(directory) = &directory {
                        ProtonInstallations::discover(&self.paths.home)?.installed(directory)?;
                    }
                    Settings::set_proton_directory(&self.paths.settings(), directory.as_deref())
                };
                match save() {
                    Ok(()) => {
                        picker.saved = directory;
                        picker.error = None;
                    }
                    Err(error) => picker.error = Some(error),
                }
                self.focus = Some(action);
                Task::none()
            }
            Action::Enhancements => self.toggle_enhancements(),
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
                            self.graphics_error = None;
                        }
                        Err(error) => self.graphics_error = Some(error),
                    }
                }
                self.focus = Some(action);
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

    fn back(&mut self) -> Task<Message> {
        if let Some(overlay) = self.overlay.take() {
            self.shortcut_epoch += 1;
            self.folder_dialog = None;
            self.focus = Some(match overlay {
                Overlay::Folder { .. } => Action::Choose,
                Overlay::Login(_) => Action::ConfigureLogin,
            });
        } else if matches!(self.page, Page::Vela) {
            self.show(Page::Graphics);
            self.focus = Some(Action::Vela);
        } else if matches!(self.page, Page::Graphics) {
            self.show(Page::Menu);
            self.focus = Some(Action::Graphics);
        } else if let Page::ProtonVersion(picker) = &self.page {
            let page = picker
                .return_error
                .as_ref()
                .map_or(Page::Menu, |error| Page::RuntimeFailed(error.clone()));
            self.show(page);
            self.focus = Some(Action::ProtonVersion);
        } else if matches!(self.page, Page::Menu) {
            self.show(Page::Ready);
            self.focus = Some(Action::Menu);
        }
        Task::none()
    }

    fn close(&mut self) -> Task<Message> {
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
        self.shortcut_epoch += 1;
        self.overlay = Some(overlay);
    }

    fn show(&mut self, page: Page) {
        self.shortcut_epoch += 1;
        self.page = page;
        self.overlay = None;
        self.folder_dialog = None;
        self.focus = None;
        if matches!(self.page, Page::Ready) {
            self.checks.status = "Ready".into();
        }
    }

    fn ask_folder(&mut self, detail: &str) {
        self.checks.step = Step::Folder;
        self.checks.state = CheckState::Idle;
        self.checks.art_ready = false;
        self.checks.status = "Waiting for the game folder".into();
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
            enhancements: self.enhancements,
            polestar: self.polestar,
            smart_graphics: self.smart_graphics,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (sender, events) = mpsc::channel();
        let mut preparation = Preparation {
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
        self.checks.step = Step::Folder;
        self.checks.state = CheckState::Running;
        self.checks.art_ready = false;
        self.checks.progress = None;
        self.checks.status.clear();
        self.show(Page::Working);

        let monitor_count = self.monitor_count;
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
                    monitor_count,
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
        self.checks.art_ready = pack.is_some();
        if self.art == pack {
            return Task::none();
        }
        self.art = pack;
        self.scene.set_art(self.art.as_deref());
        self.button_art = ButtonArt::load(self.art.as_deref(), 1.0);
        crate::skin::load_fonts(self.art.as_deref())
    }

    fn session_event(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Stage(step) => {
                self.checks.step = step;
                self.checks.progress = None;
            }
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
                self.checks.state = CheckState::Idle;
                self.checks.step = Step::Addons;
                self.show(Page::Ready);
            }
            Ok(Outcome::PowerOff) => return iced::exit(),
            Ok(Outcome::Played(game)) => {
                self.ready_game = Some(game);
                self.checks.state = CheckState::Idle;
                self.checks.step = Step::Finished;
                self.show(Page::Ready);
            }
            Err(error) => {
                self.checks.state = CheckState::Failed;
                self.checks.status = "Setup needs attention".into();
                match error {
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
                }
            }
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

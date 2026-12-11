use std::fs::{self, DirBuilder, OpenOptions, TryLockError};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::{LauncherOptions, Login};
use crate::installer::{CheckedBuild, UpdateCheck};
use crate::launch::{self, Game, LaunchPreferences, LoginCredentials, Settings};
use crate::localization::tr_format;
use crate::platform;

pub(super) struct Paths {
    pub(super) assets: PathBuf,
    home: PathBuf,
    data: PathBuf,
    pub(super) config: PathBuf,
    state: PathBuf,
}

impl Paths {
    pub(super) fn new(assets: PathBuf) -> Self {
        let home = glib::home_dir();
        let storage = |variable, fallback: &str| {
            std::env::var_os(variable)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| home.join(fallback))
                .join("ds-forever-armada")
        };
        Self {
            assets,
            data: storage("XDG_DATA_HOME", ".local/share"),
            config: Settings::config_dir(),
            state: storage("XDG_STATE_HOME", ".local/state"),
            home,
        }
    }

    pub(super) fn game(&self) -> PathBuf {
        self.data.join("game")
    }

    pub(super) fn settings(&self) -> PathBuf {
        self.config.join("settings.json")
    }

    fn create_storage(&self) -> Result<(), String> {
        for directory in [&self.data, &self.config, &self.state] {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(directory)
                .map_err(|error| format!("Could not open {}: {error}", directory.display()))?;
        }
        Ok(())
    }

    pub(super) fn expand_root(&self, root: &Path) -> PathBuf {
        root.strip_prefix("~")
            .map(|tail| self.home.join(tail))
            .unwrap_or_else(|_| root.to_owned())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Operation {
    Check,
    Install,
    Update,
    Play,
}

impl Operation {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Check => "Checking WoW Forever",
            Self::Install => "Installing WoW Forever",
            Self::Update => "Updating WoW Forever",
            Self::Play => "Preparing WoW Forever",
        }
    }
}

#[derive(Clone)]
pub(super) struct Request {
    pub(super) root: PathBuf,
    pub(super) operation: Operation,
    pub(super) play: bool,
    pub(super) missing_folder: Option<&'static str>,
}

impl Request {
    pub(super) fn new(root: PathBuf, operation: Operation) -> Self {
        Self {
            root,
            operation,
            play: operation == Operation::Play,
            missing_folder: None,
        }
    }

    pub(super) fn startup(
        options: &LauncherOptions,
        configured: Option<PathBuf>,
        default: PathBuf,
    ) -> Self {
        let play =
            !options.choose && (options.game_root.is_some() || options.download || options.update);
        let operation = if options.download {
            Operation::Install
        } else if options.update {
            Operation::Update
        } else if play {
            Operation::Play
        } else {
            Operation::Check
        };
        let missing_folder = (operation == Operation::Check).then_some(if configured.is_some() {
            MISSING_SAVED_FOLDER
        } else {
            ""
        });
        let root = if options.download {
            default
        } else {
            configured.unwrap_or(default)
        };
        Self {
            root,
            operation,
            play,
            missing_folder,
        }
    }
}

pub(super) const MISSING_SAVED_FOLDER: &str =
    "The saved WoW Forever folder is unavailable. Choose its new location or install the game.";

pub(super) struct Preparation {
    pub(super) checked_build: Option<CheckedBuild>,
    pub(super) harvest: Option<ArtHarvest>,
}

pub(super) struct ArtHarvest {
    root: PathBuf,
    cancel: Arc<AtomicBool>,
    finished: mpsc::Receiver<()>,
}

impl ArtHarvest {
    pub(super) fn start(paths: &Paths, root: &Path) -> Option<Self> {
        if !paths.assets.join("harvest/dsf-casc-read").is_file()
            || crate::art::cached_art(root).is_some()
        {
            return None;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let (sender, finished) = mpsc::channel();
        let worker_cancel = cancel.clone();
        let game_root = root.to_owned();
        let assets = paths.assets.clone();
        thread::Builder::new()
            .name("armada-art".into())
            .spawn(move || {
                prepare_art(&game_root, &assets, &worker_cancel, |_| {});
                let _ = sender.send(());
            })
            .inspect_err(|error| eprintln!("Could not start local art preparation: {error}"))
            .ok()?;
        Some(Self {
            root: root.to_owned(),
            cancel,
            finished,
        })
    }

    pub(super) fn finished(&self) -> bool {
        !matches!(self.finished.try_recv(), Err(mpsc::TryRecvError::Empty))
    }

    fn wait(self, cancel: &AtomicBool) {
        while !cancel.load(Ordering::Relaxed)
            && matches!(
                self.finished.recv_timeout(Duration::from_millis(100)),
                Err(mpsc::RecvTimeoutError::Timeout)
            )
        {}
    }
}

impl Drop for ArtHarvest {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn prepare_art(
    root: &Path,
    assets: &Path,
    cancel: &AtomicBool,
    progress: impl Fn(&str),
) -> Option<PathBuf> {
    crate::art::prepare_art_cancellable(root, assets, cancel, progress)
        .inspect_err(|error| {
            if !cancel.load(Ordering::Relaxed) {
                eprintln!("Local game art could not be prepared: {error}");
            }
        })
        .ok()
        .flatten()
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub(super) enum Step {
    Folder,
    Build,
    Art,
    Runtime,
    Addons,
    Game,
    Finished,
}

pub(super) enum Event {
    Stage(Step),
    Progress(String),
    Art(Option<PathBuf>),
    Opening(Opening),
    Hide,
    Done(Result<Outcome, SetupError>),
}

pub(super) struct Opening {
    pub(super) ready: mpsc::Sender<bool>,
    pub(super) show_startup_hint: bool,
}

enum PlayDisplay {
    SteamLower(PathBuf),
    Companion,
    SteamSingle,
    GamescopeSingle,
}

impl PlayDisplay {
    fn detect(monitor_count: u32) -> Self {
        if !launch::launched_by_steam() {
            Self::Companion
        } else if let Some(bottom) = platform::bottom_display() {
            Self::SteamLower(bottom)
        } else if monitor_count > 1 {
            Self::Companion
        } else if std::env::var_os("GAMESCOPE_WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty())
        {
            Self::GamescopeSingle
        } else {
            Self::SteamSingle
        }
    }

    fn waits_for_gamescope(&self) -> bool {
        matches!(self, Self::SteamLower(_) | Self::GamescopeSingle)
    }
}

pub(super) enum Outcome {
    Missing(&'static str),
    Ready {
        game: Game,
        saved_login: Option<PathBuf>,
        checked_build: Option<CheckedBuild>,
    },
    Played(Game),
    PowerOff,
}

pub(super) enum SetupError {
    Failure(String),
    UpdateRequired(String),
}

impl From<String> for SetupError {
    fn from(message: String) -> Self {
        Self::Failure(message)
    }
}

impl From<&str> for SetupError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

pub(super) fn setup(
    paths: &Paths,
    request: &Request,
    mut settings: Settings,
    login: &Login,
    monitor_count: u32,
    preparation: Preparation,
    cancel: &AtomicBool,
    send: &impl Fn(Event),
) -> Result<Outcome, SetupError> {
    let progress = |message: &str| {
        println!("{message}");
        send(Event::Progress(message.into()));
    };
    let check_cancelled = || {
        (!cancel.load(Ordering::Relaxed))
            .then_some(())
            .ok_or("Setup cancelled.")
    };
    paths.create_storage()?;
    let lock = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(paths.state.join("session.lock"))
        .map_err(|error| {
            tr_format(
                "Could not open Armada’s session lock: {error}",
                &[("error", &error)],
            )
        })?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Err("DS Forever is already running.".into()),
        Err(TryLockError::Error(error)) => {
            return Err(tr_format(
                "Could not lock Armada’s session: {error}",
                &[("error", &error)],
            )
            .into());
        }
    }
    check_cancelled()?;
    if request.operation == Operation::Install {
        send(Event::Stage(Step::Build));
        crate::installer::install(&request.root, &settings.region, false, cancel, &progress)?;
    } else if request.operation == Operation::Update {
        send(Event::Stage(Step::Build));
        crate::installer::install(&request.root, &settings.region, true, cancel, &progress)?;
    } else if fs::symlink_metadata(request.root.join(".dsf-update")).is_ok() {
        return Err(SetupError::UpdateRequired(
            "An interrupted update needs to finish before you can play.".into(),
        ));
    }
    let Some(game) = launch::game_at(&request.root)? else {
        if let Some(detail) = request.missing_folder {
            return Ok(Outcome::Missing(detail));
        }
        if request.operation == Operation::Update {
            return Err("Could not find the updated game client.".into());
        }
        return Err("Choose the folder that contains .build.info, Data, and the Windows ARM64 Forever client.".into());
    };
    send(Event::Stage(Step::Build));
    let mut checked_build = None;
    if matches!(request.operation, Operation::Check | Operation::Play)
        && game.root.join(".ds-streamed").is_file()
    {
        match crate::installer::update_available(
            &game.root,
            &settings.region,
            cancel,
            preparation.checked_build,
            || progress("Checking Blizzard’s WoW Forever build…"),
        )? {
            UpdateCheck::Current(checked) => checked_build = Some(checked),
            UpdateCheck::Available(version) => {
                return Err(SetupError::UpdateRequired(tr_format(
                    "WoW Forever {version} is available.",
                    &[("version", &version)],
                )));
            }
            UpdateCheck::Unavailable(error) => {
                eprintln!("Could not check for a new build: {error}")
            }
        }
    }
    check_cancelled()?;

    send(Event::Stage(Step::Art));
    let mut pack = crate::art::cached_art(&game.root);
    if pack.is_none() && request.play && paths.assets.join("harvest/dsf-casc-read").is_file() {
        if let Some(harvest) = preparation.harvest.filter(|job| job.root == game.root) {
            progress("Preparing the game’s local art…");
            harvest.wait(cancel);
            pack = crate::art::cached_art(&game.root);
        } else {
            pack = prepare_art(&game.root, &paths.assets, cancel, &progress);
        }
    }
    check_cancelled()?;
    send(Event::Art(pack.clone()));
    send(Event::Stage(Step::Runtime));
    progress("Checking Armada’s ARM64 Proton…");
    let runtime = launch::runtime_at(&paths.home)?;
    let preferences = LaunchPreferences::read(&paths.settings(), &game.root).unwrap_or_default();
    if request.play {
        send(Event::Stage(Step::Addons));
        progress("Installing the DS Forever add-ons…");
        launch::install_bundled_addons_for_region(
            &paths.assets.join("assets"),
            &game,
            &settings.region,
            settings.region_selected,
            preferences,
        )?;
        if game.product == "wowf" {
            if let Err(error) = crate::dependencies::install_dependencies(
                game.flavor(),
                settings.polestar,
                settings.smart_graphics,
                cancel,
                &progress,
            ) {
                check_cancelled()?;
                eprintln!("Optional add-ons could not be prepared: {error}");
            }
        }
    }
    check_cancelled()?;
    settings.root = game.root.clone();
    settings.write(&paths.settings())?;
    let changed_client = match login {
        Login::Saved(path) | Login::Once(path, _) => path != &game.executable,
        _ => false,
    };
    let saved =
        if !request.play || changed_client || matches!(login, Login::Discover | Login::Saved(_)) {
            crate::keyring::lookup().unwrap_or_else(|error| {
                eprintln!("{error}");
                None
            })
        } else {
            None
        };
    let saved_credentials = saved
        .as_ref()
        .and_then(|item| item.for_executable(&game.executable));
    if !request.play
        || changed_client
        || (matches!(login, Login::Saved(_)) && saved_credentials.is_none())
    {
        return Ok(Outcome::Ready {
            game,
            saved_login: saved.map(|item| item.executable),
            checked_build,
        });
    }
    let credentials = match login {
        Login::Manual => None,
        Login::Once(_, credentials) => Some(credentials.as_ref()),
        Login::Discover | Login::Saved(_) => saved_credentials,
    };

    send(Event::Stage(Step::Game));
    progress("Starting World of Warcraft with Armada’s Proton…");
    check_cancelled()?;
    let display = PlayDisplay::detect(monitor_count);
    let (ready, opening) = mpsc::channel();
    send(Event::Opening(Opening {
        ready,
        show_startup_hint: display.waits_for_gamescope(),
    }));
    if !matches!(opening.recv(), Ok(true)) {
        return Err("Setup cancelled.".into());
    }
    let power_off = play_game(
        paths,
        &game,
        &runtime,
        credentials,
        display,
        pack.as_deref(),
        preferences,
        send,
    )?;
    Ok(if power_off {
        Outcome::PowerOff
    } else {
        Outcome::Played(game)
    })
}

fn play_game(
    paths: &Paths,
    game: &Game,
    runtime: &launch::Runtime,
    credentials: Option<&LoginCredentials>,
    display: PlayDisplay,
    pack: Option<&Path>,
    preferences: LaunchPreferences,
    send: &impl Fn(Event),
) -> Result<bool, String> {
    let steam = launch::launched_by_steam();
    let _gamepad = (!steam).then(platform::desktop_gamepad).flatten();
    let prefix = paths.data.join("compatdata");
    let log = paths.state.join("session.log");
    let mut login = credentials
        .map(|credentials| launch::stage_login(game, credentials))
        .transpose()?;
    let mut game_process = if let Some(login) = &mut login {
        login.spawn_game(runtime, game, &prefix, &log, preferences)?
    } else {
        launch::spawn_game(runtime, game, &prefix, &log, preferences)?
    };
    let game_open = match display {
        PlayDisplay::SteamSingle => true,
        PlayDisplay::Companion => launch::wait_for_game_window(&mut game_process, game, &prefix),
        PlayDisplay::GamescopeSingle | PlayDisplay::SteamLower(_) => {
            launch::wait_for_gamescope_window(&mut game_process, game, &prefix, |saving| {
                let status = if saving {
                    "Saving game data…"
                } else {
                    "Opening the game…"
                };
                send(Event::Progress(status.into()));
            })
        }
    };
    let running = matches!(game_process.try_wait(), Ok(None));
    let mut companion = match display {
        PlayDisplay::SteamLower(_) | PlayDisplay::Companion if game_open && running => {
            let bottom = match &display {
                PlayDisplay::SteamLower(bottom) => Some(bottom.as_path()),
                _ => None,
            };
            launch::launch_session_companion(game, bottom, pack, &log)
                .inspect_err(|error| eprintln!("Could not open the companion: {error}"))
                .ok()
        }
        _ => None,
    };
    if game_open && running {
        send(Event::Hide);
    }
    let result = game_process.wait();
    let game_exited = result.as_ref().is_ok_and(ExitStatus::success);
    let companion_status = companion
        .as_mut()
        .and_then(|child| stop_companion(child, game_exited));
    let status = result
        .map_err(|error| tr_format("Could not wait for Proton: {error}", &[("error", &error)]))?;
    if !status.success() {
        let code = status
            .code()
            .map_or_else(|| status.to_string(), |code| code.to_string());
        return Err(tr_format(
            "Proton exited with status {code}. See {path}.",
            &[("code", &code), ("path", &log.display())],
        ));
    }
    Ok(companion_status.and_then(|status| status.code()) == Some(launch::COMPANION_POWER_EXIT))
}

fn stop_companion(child: &mut std::process::Child, game_exited: bool) -> Option<ExitStatus> {
    if let Some(status) = child.try_wait().ok()? {
        return Some(status);
    }
    // The launcher owns this unreaped child, so its PID cannot be reused here.
    let signal = if game_exited {
        libc::SIGUSR1
    } else {
        libc::SIGTERM
    };
    let _ = unsafe { libc::kill(child.id() as libc::pid_t, signal) };
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().ok()? {
            return Some(status);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    child.wait().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_requires_play_except_for_explicit_cli_requests() {
        let default = PathBuf::from("/managed");
        let saved = PathBuf::from("/previous-client");
        let mut options = LauncherOptions {
            game_root: None,
            region: None,
            choose: false,
            download: false,
            update: false,
        };
        let startup = Request::startup(&options, Some(saved.clone()), default.clone());
        assert!(!startup.play);
        assert!(startup.operation == Operation::Check);
        assert_eq!(startup.root, saved);
        assert_eq!(startup.missing_folder, Some(MISSING_SAVED_FOLDER));
        assert!(!Request::new(default.clone(), Operation::Install).play);
        assert!(!Request::new(saved.clone(), Operation::Update).play);
        assert!(Request::new(saved.clone(), Operation::Play).play);

        options.game_root = Some(saved.clone());
        let cli = Request::startup(&options, Some(saved.clone()), default.clone());
        assert!(cli.play);
        assert_eq!(cli.missing_folder, None);
        options.choose = true;
        assert!(!Request::startup(&options, Some(saved.clone()), default.clone()).play);
        options.choose = false;
        options.update = true;
        assert!(Request::startup(&options, Some(saved.clone()), default.clone()).play);
        options.update = false;
        options.download = true;
        let download = Request::startup(&options, Some(saved), default.clone());
        assert!(download.play);
        assert!(download.operation == Operation::Install);
        assert_eq!(download.root, default);
    }

    #[test]
    fn missing_saved_folder_returns_to_setup_and_interrupted_update_can_recover() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let paths = Paths {
            assets: root.join("assets"),
            home: root.join("home"),
            data: root.join("data"),
            config: root.join("config"),
            state: root.join("state"),
        };
        let mut request = Request::new(root.join("game"), Operation::Check);
        request.missing_folder = Some(MISSING_SAVED_FOLDER);
        let settings = Settings {
            root: request.root.clone(),
            region: "us".into(),
            region_selected: false,
            polestar: false,
            smart_graphics: false,
        };
        let run = |paths: &Paths| {
            setup(
                paths,
                &request,
                settings.clone(),
                &Login::Manual,
                1,
                Preparation {
                    checked_build: None,
                    harvest: None,
                },
                &AtomicBool::new(false),
                &|_| {},
            )
        };
        assert!(matches!(
            run(&paths),
            Ok(Outcome::Missing(MISSING_SAVED_FOLDER))
        ));
        assert!(!paths.settings().exists());
        fs::create_dir_all(request.root.join(".dsf-update")).unwrap();
        let recovery = Paths {
            state: root.join("recovery-state"),
            ..paths
        };
        assert!(matches!(run(&recovery), Err(SetupError::UpdateRequired(_))));
        assert!(request.root.join(".dsf-update").is_dir());
    }
}

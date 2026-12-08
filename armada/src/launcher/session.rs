use std::fs::{DirBuilder, OpenOptions, TryLockError};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::Login;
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
    pub(super) missing_ok: bool,
}

impl Request {
    pub(super) fn new(root: PathBuf, operation: Operation) -> Self {
        Self {
            root,
            operation,
            play: operation == Operation::Play,
            missing_ok: false,
        }
    }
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
}

pub(super) enum Outcome {
    Missing,
    Ready(Game, Option<PathBuf>),
    Played(Game),
    PowerOff,
}

pub(super) enum SetupError {
    Failure(String),
    UpdateRequired(Game, String),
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
    }
    let Some(mut game) = launch::game_at(&request.root)? else {
        if request.missing_ok && request.operation == Operation::Check {
            return Ok(Outcome::Missing);
        }
        return Err("Choose the folder that contains .build.info, Data, and the Windows ARM64 Forever client.".into());
    };
    send(Event::Stage(Step::Build));
    if request.operation == Operation::Update {
        crate::installer::install(&game.root, &settings.region, true, cancel, &progress)?;
        game = launch::game_at(&request.root)?.ok_or("Could not find the updated game client.")?;
    } else if request.operation != Operation::Install && game.root.join(".ds-streamed").is_file() {
        if game.root.join(".dsf-update").exists() {
            return Err(SetupError::UpdateRequired(
                game,
                "An interrupted update needs to finish before you can play.".into(),
            ));
        }
        progress("Checking Blizzard’s WoW Forever build…");
        if let Ok(Some(version)) =
            crate::installer::update_available(&game.root, &settings.region, cancel)
        {
            return Err(SetupError::UpdateRequired(
                game,
                tr_format(
                    "WoW Forever {version} is available.",
                    &[("version", &version)],
                ),
            ));
        }
    }
    check_cancelled()?;

    send(Event::Stage(Step::Art));
    progress("Preparing the game’s local art…");
    let pack =
        match crate::art::prepare_art_cancellable(&game.root, &paths.assets, cancel, &progress) {
            Ok(pack) => pack,
            Err(error) => {
                eprintln!("Local game art could not be prepared: {error}");
                None
            }
        };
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
        return Ok(Outcome::Ready(game, saved.map(|item| item.executable)));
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
        show_startup_hint: matches!(display, PlayDisplay::GamescopeSingle),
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
        PlayDisplay::SteamLower(_) | PlayDisplay::SteamSingle => true,
        PlayDisplay::Companion => launch::wait_for_game_window(&mut game_process, game, &prefix),
        PlayDisplay::GamescopeSingle => {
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

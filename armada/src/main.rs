mod appearance;
mod appimage;
mod art;
mod companion;
mod dependencies;
mod input_controls;
mod installer;
mod keyboard;
mod keyring;
mod launch;
mod launcher;
mod loading;
mod localization;
mod platform;
mod rooms;
mod skin;
mod terrain;
mod terrain_view;
mod world;

use std::env;
use std::path::PathBuf;

use clap::{CommandFactory, FromArgMatches, Parser, ValueEnum};

#[derive(Clone, Copy, ValueEnum)]
enum DisplayMode {
    Lower,
    Upper,
    Windowed,
    GamingMode,
    Single,
}

impl DisplayMode {
    fn name(self) -> &'static str {
        match self {
            Self::Lower => "lower",
            Self::Upper => "upper",
            Self::Windowed => "windowed",
            Self::GamingMode => "gaming-mode",
            Self::Single => "single",
        }
    }
}

#[derive(Parser)]
#[command(
    name = "respec",
    version,
    about = "Respec: Forever, a WoW launcher and companion for Armada Linux"
)]
struct Options {
    /// Use an existing WoW Forever installation.
    #[arg(long, group = "companion_game")]
    game_root: Option<PathBuf>,

    /// Select the game region (us, eu, kr, tw).
    #[arg(long, value_parser = launch::Region::parse, conflicts_with = "companion_only")]
    region: Option<launch::Region>,

    /// Open setup before starting the game.
    #[arg(long, group = "setup", conflicts_with = "companion_only")]
    choose: bool,

    /// Download WoW Forever to the default location.
    #[arg(long, group = "setup", conflicts_with = "companion_only")]
    download: bool,

    /// Update the selected managed installation.
    #[arg(long, group = "setup", conflicts_with = "companion_only")]
    update: bool,

    /// Start the companion without the launcher.
    #[arg(long, requires = "companion_game")]
    companion_only: bool,

    /// WoW flavor directory containing Logs/.
    #[arg(
        value_name = "GAME_FLAVOR",
        requires = "companion_only",
        group = "companion_game"
    )]
    game_flavor: Option<PathBuf>,

    /// Choose the companion display.
    #[arg(long, value_enum, requires = "companion_only")]
    display: Option<DisplayMode>,

    /// Enable game controls for a launcher-owned companion.
    #[arg(long, requires = "companion_only")]
    game_controls: bool,

    #[arg(long, hide = true, requires_all = ["game_controls", "game_root"])]
    session_padding_fd: Option<std::os::fd::RawFd>,

    #[arg(long, hide = true, requires_all = ["game_controls", "game_root", "session_vela_mode"])]
    session_vela_status: Option<PathBuf>,

    #[arg(long, hide = true, value_enum, requires = "session_vela_status")]
    session_vela_mode: Option<launch::vela::Mode>,
}

fn main() {
    // The launcher and its children create private profile and game session files.
    unsafe { libc::umask(0o077) };
    if env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--login-guardian")
    {
        std::process::exit(launch::login_guardian(env::args_os().skip(2)));
    }

    env_logger::init();
    let result = if env::args_os().nth(1).as_deref() == Some(launcher::LOWER_STATUS_ARG.as_ref()) {
        localization::init();
        assets_dir().and_then(launcher::run_lower_status)
    } else {
        let assets = assets_dir();
        let mut command = Options::command();
        if let Some(version) = assets.as_deref().ok().and_then(appimage::package_version) {
            command = command.version(version.to_string());
        }
        let options =
            Options::from_arg_matches_mut(&mut command.get_matches()).unwrap_or_else(|e| e.exit());
        assets.and_then(|assets| run(options, assets))
    };
    match result {
        Ok(()) => {}
        Err(message) => {
            eprintln!("Respec: {message}");
            std::process::exit(1);
        }
    }
}

fn run(options: Options, assets: PathBuf) -> Result<(), String> {
    if matches!(options.display, Some(DisplayMode::Single)) {
        platform::ensure_single_overlay_scale().map_err(|error| error.to_string())?;
    }
    localization::init();
    if options.companion_only {
        let flavor = match (options.game_flavor, options.game_root) {
            (Some(flavor), None) => flavor,
            (None, Some(root)) => launch::game_at(&root)?
                .ok_or_else(|| format!("No WoW Forever installation in {}", root.display()))?
                .flavor()
                .to_path_buf(),
            _ => return Err("Choose a single game folder for the companion".into()),
        };
        let display = options.display.map(|display| display.name().to_owned());
        let padding_log = options
            .session_padding_fd
            .and_then(launch::take_session_padding_log);
        let vela_status = options
            .session_vela_status
            .zip(options.session_vela_mode)
            .filter(|(_, mode)| *mode != launch::vela::Mode::Off)
            .map(|(path, mode)| launch::vela::StatusFile { path, mode });
        if companion::run(
            flavor,
            display,
            assets,
            options.game_controls,
            padding_log,
            vela_status,
        )? {
            std::process::exit(launch::COMPANION_POWER_EXIT);
        }
        return Ok(());
    }

    let options = launcher::LauncherOptions {
        game_root: options.game_root,
        region: options.region,
        choose: options.choose,
        download: options.download,
        update: options.update,
    };
    launcher::run(options, assets)
}

fn assets_dir() -> Result<PathBuf, String> {
    let executable = env::current_exe().map_err(|error| error.to_string())?;
    if let Some(parent) = executable
        .parent()
        .filter(|path| path.join("harvest/kit.json").is_file())
    {
        return Ok(parent.to_path_buf());
    }

    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let target = option_env!("CARGO_TARGET_DIR")
        .map(|path| source.join(path))
        .unwrap_or_else(|| source.join("target"));
    if target
        .canonicalize()
        .is_ok_and(|target| executable.starts_with(target))
        && source.join("harvest/kit.json").is_file()
    {
        return Ok(source);
    }

    Err("Application assets are missing. Reinstall Respec: Forever.".into())
}

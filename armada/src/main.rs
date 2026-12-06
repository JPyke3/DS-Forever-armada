mod art;
mod companion;
mod dependencies;
mod input_controls;
mod installer;
mod keyboard;
mod keyring;
mod launch;
mod launcher;
mod layer_shell;
mod loading;
mod platform;
mod rooms;
mod terrain;
mod terrain_view;
mod theme;
mod world;

use std::env;
use std::path::PathBuf;

use clap::{Parser, ValueEnum};

#[derive(Clone, Copy, ValueEnum)]
enum DisplayMode {
    Lower,
    Upper,
    Windowed,
    GamingMode,
}

impl DisplayMode {
    fn name(self) -> &'static str {
        match self {
            Self::Lower => "lower",
            Self::Upper => "upper",
            Self::Windowed => "windowed",
            Self::GamingMode => "gaming-mode",
        }
    }
}

#[derive(Parser)]
#[command(
    name = "ds-forever-armada",
    version,
    about = "DS Forever Armada game launcher and companion"
)]
struct Options {
    /// Use an existing WoW Forever installation.
    #[arg(long, group = "companion_game")]
    game_root: Option<PathBuf>,

    /// Select the game region.
    #[arg(long, value_parser = ["us", "eu", "kr", "tw"], conflicts_with = "companion_only")]
    region: Option<String>,

    /// Open setup before starting the game.
    #[arg(long, group = "setup", conflicts_with = "companion_only")]
    choose: bool,

    /// Download WoW Forever to the default location.
    #[arg(long, group = "setup", conflicts_with = "companion_only")]
    download: bool,

    /// Update the selected managed installation.
    #[arg(long, group = "setup", conflicts_with = "companion_only")]
    update: bool,

    /// Start the second-screen companion without the launcher.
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

    let options = Options::parse();
    match run(options) {
        Ok(code) => std::process::exit(i32::from(code)),
        Err(message) => {
            eprintln!("DS Forever Armada: {message}");
            std::process::exit(1);
        }
    }
}

fn run(options: Options) -> Result<gtk::glib::ExitCode, String> {
    let assets = assets_dir()?;
    if options.companion_only {
        if options.game_controls && !matches!(options.display, Some(DisplayMode::GamingMode)) {
            layer_shell::preload(&assets)
                .map_err(|error| format!("Could not prepare the companion display: {error}"))?;
        }
        let flavor = match (options.game_flavor, options.game_root) {
            (Some(flavor), None) => flavor,
            (None, Some(root)) => launch::game_at(&root)?
                .ok_or_else(|| format!("No WoW Forever installation in {}", root.display()))?
                .flavor()
                .to_path_buf(),
            _ => return Err("Choose a single game folder for the companion".into()),
        };
        let display = options.display.map(|display| display.name().to_owned());
        return Ok(companion::run(
            flavor,
            display,
            assets,
            options.game_controls,
        ));
    }

    let options = launcher::LauncherOptions {
        game_root: options.game_root,
        region: options.region,
        choose: options.choose,
        download: options.download,
        update: options.update,
    };
    Ok(launcher::run(options, assets))
}

fn assets_dir() -> Result<PathBuf, String> {
    let executable = env::current_exe().map_err(|error| error.to_string())?;
    if let Some(parent) = executable
        .parent()
        .filter(|path| path.join("theme.css").is_file())
    {
        return Ok(parent.to_path_buf());
    }

    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if executable.starts_with(source.join("target")) && source.join("theme.css").is_file() {
        return Ok(source);
    }

    Err("Application assets are missing. Reinstall DS Forever Armada.".into())
}

use std::{
    env,
    ffi::OsStr,
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        LazyLock,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize};

mod addons;
mod login;
#[cfg(test)]
mod tests;

pub use addons::install_bundled_addons_for_region;
pub use login::{LoginCredentials, check_manual_login, login_guardian, stage_login};

const FLAVORS: [(&str, &str, &str); 2] = [
    ("_forever_", "wowf", "Wow-arm64.exe"),
    ("_classic_beta_", "wow_classic_beta", "WowB-ARM64.exe"),
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Game {
    pub root: PathBuf,
    pub product: String,
    pub executable: PathBuf,
}

impl Game {
    pub fn flavor(&self) -> &Path {
        self.executable
            .parent()
            .expect("game executable has a parent")
    }
}

pub fn game_at(root: &Path) -> Result<Option<Game>, String> {
    let game = || -> io::Result<Option<Game>> {
        let root = match root.canonicalize() {
            Ok(root) => root,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let build = root.join(".build.info");
        if !build.is_file() || !root.join("Data").is_dir() {
            return Ok(None);
        }
        let info = fs::read_to_string(build)?;
        let mut rows = info.trim_start_matches('\u{feff}').lines();
        let Some(index) = rows.next().and_then(|header| {
            header
                .split('|')
                .position(|column| column.split('!').next() == Some("Product"))
        }) else {
            return Ok(None);
        };
        let products: Vec<_> = rows.filter_map(|row| row.split('|').nth(index)).collect();
        for (flavor, product, filename) in FLAVORS {
            let flavor = root.join(flavor);
            if !products.contains(&product) || !flavor.is_dir() {
                continue;
            }
            for entry in flavor.read_dir()? {
                let entry = entry?;
                if entry.file_name().eq_ignore_ascii_case(filename) && entry.file_type()?.is_file()
                {
                    return Ok(Some(Game {
                        root,
                        product: product.into(),
                        executable: entry.path(),
                    }));
                }
            }
        }
        Ok(None)
    };
    game().map_err(|error| format!("Could not inspect the selected game directory. {error}"))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Runtime {
    pub steam: PathBuf,
    pub proton: PathBuf,
    pub container: Option<PathBuf>,
}

pub fn runtime_at(home: &Path) -> Result<Runtime, String> {
    find_runtime(
        home,
        Path::new("/usr/share/steam/compatibilitytools.d"),
        env::var_os("DSF_PROTON").as_deref(),
    )
}

fn find_runtime(
    home: &Path,
    system_tools: &Path,
    override_dir: Option<&OsStr>,
) -> Result<Runtime, String> {
    let steam = [home.join(".local/share/Steam"), home.join(".steam/steam")]
        .into_iter()
        .find(|directory| directory.is_dir())
        .ok_or("Open Steam on Armada once so it can set up its runtime.")?;
    let common = steam.join("steamapps/common");
    let runner = common.join("SteamLinuxRuntime_4-arm64/run");
    let container = executable(&runner).then_some(runner);
    let mut tools = Vec::new();
    if let Some(path) = override_dir.filter(|value| !value.is_empty()) {
        let path = Path::new(path);
        let path = match path.strip_prefix("~") {
            Ok(suffix) => home.join(suffix),
            Err(_) => path.to_path_buf(),
        };
        tools.extend(path.canonicalize().ok());
    } else {
        if container.is_some() {
            tools.extend([
                steam.join("compatibilitytools.d/proton-11.0-2e-arm64-fix"),
                common.join("Proton Experimental (ARM64)"),
                common.join("Proton 11.0 (ARM64)"),
            ]);
        }
        if let Ok(entries) = system_tools.read_dir() {
            let mut installed: Vec<_> = entries
                .filter_map(Result::ok)
                .filter(|entry| {
                    let name = entry.file_name();
                    let name = name.as_bytes();
                    !name.starts_with(b".") && name.windows(6).any(|part| part == b"-arm64")
                })
                .map(|entry| entry.path())
                .collect();
            installed.sort_unstable_by(|left, right| right.cmp(left));
            tools.extend(installed);
        }
    }
    let proton = tools
        .into_iter()
        .map(|tool| tool.join("proton"))
        .find(|path| executable(path))
        .ok_or("No ARM64 Proton found. Install Armada’s ARM64 Proton through Steam.")?;
    Ok(Runtime {
        steam,
        proton,
        container,
    })
}

fn executable(path: &Path) -> bool {
    use std::ffi::CString;

    path.is_file()
        && CString::new(path.as_os_str().as_bytes())
            .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 })
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Settings {
    #[serde(rename = "game_root")]
    pub root: PathBuf,
    pub region: String,
    #[serde(default, deserialize_with = "literal_true")]
    pub polestar: bool,
    #[serde(default, deserialize_with = "literal_true")]
    pub smart_graphics: bool,
}

fn literal_true<'de, D: Deserializer<'de>>(value: D) -> Result<bool, D::Error> {
    Ok(serde_json::Value::deserialize(value)?.as_bool() == Some(true))
}

impl Settings {
    pub fn read(path: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    pub fn write(&self, path: &Path) -> Result<(), String> {
        let mut data = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        data.push(b'\n');
        atomic_write(path, &data, None).map_err(|error| format!("Could not save settings. {error}"))
    }
}

fn atomic_write(path: &Path, data: &[u8], mode: Option<u32>) -> io::Result<()> {
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let parent = path.parent().unwrap_or(Path::new("."));
    let (temporary, mut file) = loop {
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let temporary = parent.join(format!(".dsf-{}-{serial}.tmp", std::process::id()));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)
        {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        file.write_all(data)?;
        if let Some(mode) = mode {
            file.set_permissions(fs::Permissions::from_mode(mode))?;
        }
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn steam_game_id(value: Option<&OsStr>) -> bool {
    match value.map(OsStrExt::as_bytes) {
        Some([b'1'..=b'9', rest @ ..]) => rest.iter().all(u8::is_ascii_digit),
        _ => false,
    }
}

pub fn launched_by_steam() -> bool {
    steam_game_id(env::var_os("SteamGameId").as_deref())
}

pub(crate) fn proton_command(runtime: &Runtime, game: &Game, prefix: &Path) -> io::Result<Command> {
    let mut dirs = fs::DirBuilder::new();
    dirs.recursive(true).mode(0o700).create(prefix)?;
    let mut command = if let Some(container) = &runtime.container {
        let mut command = Command::new(container);
        let tools = env::join_paths([
            runtime.proton.parent().unwrap(),
            container.parent().unwrap(),
        ])
        .map_err(io::Error::other)?;
        command
            .arg("--")
            .arg(&runtime.proton)
            .env("STEAM_COMPAT_TOOL_PATHS", tools);
        command
    } else {
        Command::new(&runtime.proton)
    };
    if env::var_os("DSF_GTK_TU_DEBUG").as_deref() == Some(OsStr::new("flushall"))
        && env::var_os("TU_DEBUG").as_deref() == Some(OsStr::new("flushall"))
    {
        command.env_remove("TU_DEBUG");
    }
    command
        .env_remove("DSF_GTK_TU_DEBUG")
        .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", &runtime.steam)
        .env("STEAM_COMPAT_DATA_PATH", prefix)
        .env("STEAM_COMPAT_INSTALL_PATH", &game.root)
        .args([
            OsStr::new("waitforexitandrun"),
            game.executable.as_os_str(),
            OsStr::new("-d3d11"),
        ])
        .current_dir(game.flavor());
    if !launched_by_steam() {
        command.env("SteamAppId", "0").env("SteamGameId", "0");
    }
    crate::layer_shell::clean_child_environment(&mut command);
    Ok(command)
}

pub fn spawn_game(
    runtime: &Runtime,
    game: &Game,
    prefix: &Path,
    log: &Path,
) -> Result<Child, String> {
    check_manual_login(game)?;
    spawn_proton(runtime, game, prefix, log)
}

fn spawn_proton(
    runtime: &Runtime,
    game: &Game,
    prefix: &Path,
    log: &Path,
) -> Result<Child, String> {
    let launch = || -> io::Result<Child> {
        let mut command = proton_command(runtime, game, prefix)?;
        let output = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(log)?;
        command
            .stdout(Stdio::from(output.try_clone()?))
            .stderr(Stdio::from(output))
            .spawn()
    };
    launch()
        .map_err(|error| format!("Could not start World of Warcraft with ARM64 Proton. {error}"))
}

fn companion_command(game: &Game, art: Option<&Path>) -> io::Result<Command> {
    let mut command = Command::new(env::current_exe()?);
    command
        .args(["--companion-only", "--game-root"])
        .arg(&game.root)
        .arg("--game-controls");
    if let Some(art) = art {
        command.env("DSF_ART_DIR", art);
    }
    Ok(command)
}

pub fn launch_companion(game: &Game) -> Result<Child, String> {
    companion_command(game, None)
        .and_then(|mut command| command.spawn())
        .map_err(|error| format!("Could not start the companion. {error}"))
}

pub fn launch_session_companion_with_art(
    game: &Game,
    monitor_count: u32,
    art: Option<&Path>,
) -> Result<Option<Child>, String> {
    let steam = launched_by_steam();
    let bottom = steam.then(crate::platform::bottom_display).flatten();
    if bottom.is_none() && steam && monitor_count < 2 {
        return Ok(None);
    }
    if bottom.is_none() && art.is_none() {
        return launch_companion(game).map(Some);
    }
    let launch = || -> io::Result<Child> {
        let mut command = companion_command(game, art)?;
        if let Some(bottom) = bottom {
            command.args(["--display", "gaming-mode"]);
            crate::platform::bottom_environment(&mut command, &bottom);
        }
        command.spawn()
    };
    launch()
        .map(Some)
        .map_err(|error| format!("Could not start the companion. {error}"))
}

fn xprop(args: &[&str]) -> Option<String> {
    let child = Command::new("timeout")
        .args(["1s", "xprop", "-notype"])
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    child
        .status
        .success()
        .then(|| String::from_utf8_lossy(&child.stdout).into_owned())
}

pub fn wait_for_game_window(child: &mut Child, game: &Game, prefix: &Path) -> bool {
    static WINDOW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"0x[0-9a-f]+").unwrap());
    static PID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\A_NET_WM_PID = ([1-9][0-9]*)\s*\z").unwrap());
    let running = |child: &mut Child| matches!(child.try_wait(), Ok(None));
    if env::var_os("DISPLAY").is_none_or(|value| value.is_empty()) {
        return running(child);
    }
    let mut prefix_entry = b"STEAM_COMPAT_DATA_PATH=".to_vec();
    prefix_entry.extend_from_slice(prefix.as_os_str().as_bytes());
    let deadline = Instant::now() + Duration::from_secs(55);
    while running(child) && Instant::now() < deadline {
        let Some(clients) = xprop(&["-root", "_NET_CLIENT_LIST"]) else {
            break;
        };
        for window in WINDOW.find_iter(&clients) {
            let Some(value) = xprop(&["-id", window.as_str(), "_NET_WM_PID"]) else {
                continue;
            };
            let Some(pid) = PID.captures(&value) else {
                continue;
            };
            let proc = Path::new("/proc").join(&pid[1]);
            let expected = game.executable.file_name().unwrap();
            if fs::read_to_string(proc.join("comm"))
                .is_ok_and(|name| OsStr::new(name.trim()).eq_ignore_ascii_case(expected))
                && fs::read(proc.join("environ")).is_ok_and(|data| {
                    data.split(|byte| *byte == 0)
                        .any(|entry| entry == prefix_entry)
                })
            {
                return true;
            }
            if Instant::now() >= deadline {
                break;
            }
        }
        thread::sleep(Duration::from_millis(350));
    }
    running(child)
}

use std::{
    env,
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::fd::{AsRawFd, FromRawFd, RawFd},
    os::unix::{
        ffi::OsStrExt,
        fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
        process::CommandExt,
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

use crate::localization::{tr, tr_format};

mod addons;
pub(crate) mod browser;
mod game_config;
mod game_window;
mod login;
mod smart_graphics;
#[cfg(test)]
mod tests;
pub(crate) mod vela;

pub(crate) use addons::prepare_for_launch;
pub(crate) use game_window::wait_for_gamescope_window;
pub use login::{LoginCredentials, check_manual_login, login_guardian, stage_login};
pub(crate) use smart_graphics::smart_mode_seen;

const FLAVORS: [(&str, &str, &str); 2] = [
    ("_forever_", "wowf", "Wow-arm64.exe"),
    ("_classic_beta_", "wow_classic_beta", "WowB-ARM64.exe"),
];

pub(crate) const CHINA_SIGN_IN: &str = "Mainland China (CN) requires NetEase browser sign-in. WoW’s in-game sign-in screen cannot complete it.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Region {
    #[default]
    Us,
    Eu,
    Kr,
    Tw,
}

impl Region {
    pub(crate) const ALL: [Self; 4] = [Self::Us, Self::Eu, Self::Kr, Self::Tw];

    pub(crate) fn parse(code: &str) -> Result<Self, &'static str> {
        let code = code.trim();
        if code.eq_ignore_ascii_case("cn") {
            return Err(CHINA_SIGN_IN);
        }
        Self::ALL
            .into_iter()
            .find(|region| code.eq_ignore_ascii_case(region.code()))
            .ok_or("Unsupported game region. Choose US, EU, Korea, or Taiwan.")
    }

    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Us => "us",
            Self::Eu => "eu",
            Self::Kr => "kr",
            Self::Tw => "tw",
        }
    }

    fn portal(self) -> &'static str {
        match self {
            Self::Tw => "kr",
            Self::Us | Self::Eu | Self::Kr => self.code(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Game {
    pub root: PathBuf,
    pub product: String,
    branch: Option<String>,
    build: Option<u32>,
    locale: String,
    pub executable: PathBuf,
}

impl Game {
    pub fn flavor(&self) -> &Path {
        self.executable
            .parent()
            .expect("game executable has a parent")
    }

    pub(crate) fn needs_china_sign_in(&self, region_selected: bool) -> Result<bool, String> {
        if self.product != "wowf" {
            return Ok(false);
        }
        if self.branch.as_deref() == Some("cn") {
            return Ok(true);
        }
        if region_selected {
            return Ok(false);
        }
        addons::has_china_portal(self)
            .map_err(|error| format!("Could not read Config.wtf. {error}"))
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
        let Some(header) = rows.next() else {
            return Ok(None);
        };
        let column = |name| {
            header
                .split('|')
                .position(|field| field.split('!').next() == Some(name))
        };
        let Some(index) = column("Product") else {
            return Ok(None);
        };
        let branch = column("Branch");
        let active = column("Active");
        for (flavor, product, filename) in FLAVORS {
            let Some(row) = rows
                .clone()
                .filter(|row| row.split('|').nth(index) == Some(product))
                .max_by_key(|row| {
                    active.is_some_and(|index| row.split('|').nth(index) == Some("1"))
                })
            else {
                continue;
            };
            let flavor = root.join(flavor);
            if !flavor.is_dir() {
                continue;
            }
            let resolved_flavor = flavor.canonicalize()?;
            for entry in resolved_flavor.read_dir()? {
                let entry = entry?;
                if entry.file_name().eq_ignore_ascii_case(filename) && entry.file_type()?.is_file()
                {
                    return Ok(Some(Game {
                        root,
                        product: product.into(),
                        branch: branch
                            .and_then(|index| row.split('|').nth(index))
                            .map(|code| code.trim().to_ascii_lowercase()),
                        build: column("Version")
                            .and_then(|i| row.split('|').nth(i))
                            .and_then(|v| v.rsplit('.').next()?.parse().ok())
                            .filter(|&n| n > 0 && n <= i32::MAX as u32),
                        locale: column("Tags")
                            .and_then(|i| row.split('|').nth(i))
                            .and_then(|tags| {
                                tags.split_whitespace().find(|tag| {
                                    let b = tag.as_bytes();
                                    b.len() == 4
                                        && b[..2].iter().all(u8::is_ascii_lowercase)
                                        && b[2..].iter().all(u8::is_ascii_uppercase)
                                })
                            })
                            .unwrap_or("enUS")
                            .into(),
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

pub(crate) fn runtime_at(home: &Path, profile: &Path) -> Result<Runtime, String> {
    ProtonInstallations::discover(home)?.runtime(Settings::proton_directory(profile).as_deref())
}

pub(crate) struct ProtonInstallations {
    steam: PathBuf,
    container: Option<PathBuf>,
    directories: Vec<PathBuf>,
    override_dir: Option<Result<PathBuf, String>>,
}

impl ProtonInstallations {
    pub(crate) fn discover(home: &Path) -> Result<Self, String> {
        Self::scan(
            home,
            Path::new("/usr/share/steam/compatibilitytools.d"),
            env::var_os("DSF_PROTON").as_deref(),
        )
    }

    fn scan(
        home: &Path,
        system_tools: &Path,
        override_dir: Option<&OsStr>,
    ) -> Result<Self, String> {
        let steam = [home.join(".local/share/Steam"), home.join(".steam/steam")]
            .into_iter()
            .find(|directory| directory.is_dir())
            .ok_or_else(|| {
                tr("Open Steam on Armada once so it can set up its runtime.").to_owned()
            })?;
        let common = steam.join("steamapps/common");
        let runner = common.join("SteamLinuxRuntime_4-arm64/run");
        let container = executable(&runner).then_some(runner);
        let custom_tools = steam.join("compatibilitytools.d");
        let store_proton = custom_tools.join("armada-proton");
        let mut directories = Vec::new();
        if executable(&store_proton.join("proton")) {
            directories.push(store_proton);
        }
        directories.extend(installed_proton_dirs(system_tools, &[]));
        if container.is_some() {
            directories.extend(installed_proton_dirs(
                &custom_tools,
                &["proton-11.0-2e-arm64-fix"],
            ));
            directories.extend(installed_proton_dirs(
                &common,
                &["Proton Experimental (ARM64)", "Proton 11.0 (ARM64)"],
            ));
        }
        let override_dir = override_dir.filter(|value| !value.is_empty()).map(|value| {
            let path = Path::new(value);
            let directory = path
                .strip_prefix("~")
                .map_or_else(|_| path.to_owned(), |suffix| home.join(suffix));
            directory
                .canonicalize()
                .ok()
                .filter(|directory| executable(&directory.join("proton")))
                .ok_or_else(|| {
                    tr_format(
                        "DSF_PROTON points to {path}, which has no executable Proton.",
                        &[("path", &directory.display())],
                    )
                })
        });
        Ok(Self {
            steam,
            container,
            directories,
            override_dir,
        })
    }

    pub(crate) fn has_override(&self) -> bool {
        self.override_dir.is_some()
    }

    pub(crate) fn directories(&self) -> &[PathBuf] {
        &self.directories
    }

    pub(crate) fn installed(&self, directory: &Path) -> Result<&Path, String> {
        self.directories
            .iter()
            .find(|path| *path == directory)
            .map(PathBuf::as_path)
            .ok_or_else(|| {
                tr_format(
                    "Proton at {path} is unavailable. Choose Automatic or another installed version.",
                    &[("path", &directory.display())],
                )
            })
    }

    pub(crate) fn effective_directory(&self, saved: Option<&Path>) -> Result<&Path, String> {
        if let Some(directory) = &self.override_dir {
            return directory.as_deref().map_err(String::clone);
        }
        if let Some(directory) = saved {
            return self.installed(directory);
        }
        self.directories
            .first()
            .map(PathBuf::as_path)
            .ok_or_else(|| {
                tr("No ARM64 Proton found. Install Armada’s ARM64 Proton through Steam.").to_owned()
            })
    }

    fn runtime(self, saved: Option<&Path>) -> Result<Runtime, String> {
        let proton = self.effective_directory(saved)?.join("proton");
        Ok(Runtime {
            steam: self.steam,
            proton,
            container: self.container,
        })
    }
}

fn installed_proton_dirs(parent: &Path, preferred: &[&str]) -> Vec<PathBuf> {
    let Ok(entries) = parent.read_dir() else {
        return Vec::new();
    };
    let mut directories: Vec<_> = entries
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.as_bytes();
            !name.starts_with(b".")
                && name
                    .split(|byte| !byte.is_ascii_alphanumeric())
                    .any(|part| {
                        part.eq_ignore_ascii_case(b"arm64")
                            || part.eq_ignore_ascii_case(b"arm64ec")
                            || part.eq_ignore_ascii_case(b"aarch64")
                    })
        })
        .map(|entry| entry.path())
        .filter(|path| executable(&path.join("proton")))
        .collect();
    let priority = |directory: &Path| {
        preferred
            .iter()
            .position(|name| directory.file_name() == Some(OsStr::new(name)))
            .unwrap_or(preferred.len())
    };
    directories.sort_unstable_by(|left, right| {
        priority(left)
            .cmp(&priority(right))
            .then_with(|| right.cmp(left))
    });
    directories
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
    pub region_selected: bool,
    #[serde(default, deserialize_with = "literal_true")]
    pub polestar: bool,
    #[serde(default, deserialize_with = "literal_true")]
    pub smart_graphics: bool,
}

fn literal_true<'de, D: Deserializer<'de>>(value: D) -> Result<bool, D::Error> {
    Ok(serde_json::Value::deserialize(value)?.as_bool() == Some(true))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EnhancementSlot {
    Single,
    Dual,
}

impl EnhancementSlot {
    fn key(self) -> &'static str {
        match self {
            Self::Single => "single_screen_enhancements",
            Self::Dual => "enhancements",
        }
    }

    fn enabled(self, profile: &Profile) -> bool {
        profile
            .get(self.key())
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(self == Self::Dual)
    }

    pub(crate) fn read(self, path: &Path) -> bool {
        let profile = fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        self.enabled(&profile)
    }

    pub(crate) fn save(self, path: &Path, enabled: bool) -> Result<(), String> {
        edit_profile(path, |profile| {
            profile.insert(self.key().into(), enabled.into());
            Ok(())
        })
        .map_err(|error| {
            tr_format(
                "Could not save Respec enhancements. {error}",
                &[("error", &error)],
            )
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum OptionalAddon {
    Polestar,
    SmartGraphics,
}

impl Settings {
    pub(crate) fn config_dir() -> PathBuf {
        env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| glib::home_dir().join(".config"))
            .join("ds-forever-armada")
    }

    pub(crate) fn path() -> PathBuf {
        Self::config_dir().join("settings.json")
    }

    pub fn read(path: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    pub(crate) fn proton_directory(path: &Path) -> Option<PathBuf> {
        let profile: Profile = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        profile.get("proton_directory")?.as_str().map(PathBuf::from)
    }

    pub(crate) fn set_proton_directory(
        path: &Path,
        directory: Option<&Path>,
    ) -> Result<(), String> {
        edit_profile(path, |profile| {
            if let Some(directory) = directory {
                profile.insert("proton_directory".into(), serde_json::to_value(directory)?);
            } else {
                profile.remove("proton_directory");
            }
            Ok(())
        })
        .map_err(|error| {
            tr_format(
                "Could not save the Proton version. {error}",
                &[("error", &error)],
            )
        })
    }

    pub(crate) fn remember_addon(
        game: &Game,
        addon: OptionalAddon,
        enabled: bool,
    ) -> Result<(), String> {
        let path = Self::path();
        if !path.is_file() {
            return Ok(());
        }
        let key = match addon {
            OptionalAddon::Polestar => "polestar",
            OptionalAddon::SmartGraphics => "smart_graphics",
        };
        edit_profile(&path, |profile| {
            if matches_root(profile, &game.root) {
                profile.insert(key.into(), enabled.into());
            }
            Ok(())
        })
        .map_err(|error| format!("Could not update the launcher’s add-on preference. {error}"))
    }

    pub fn write(&self, path: &Path) -> Result<(), String> {
        edit_profile(path, |profile| {
            let serde_json::Value::Object(changes) = serde_json::to_value(self)? else {
                unreachable!("Settings always serializes to an object");
            };
            profile.extend(changes);
            Ok(())
        })
        .map_err(|error| format!("Could not save settings. {error}"))
    }
}

type Profile = serde_json::Map<String, serde_json::Value>;

fn matches_root(profile: &Profile, root: &Path) -> bool {
    profile
        .get("game_root")
        .and_then(serde_json::Value::as_str)
        .map(Path::new)
        == Some(root)
}

pub(crate) fn edit_profile<T>(
    path: &Path,
    edit: impl FnOnce(&mut Profile) -> io::Result<T>,
) -> io::Result<T> {
    // Share the lock with the GTK launcher and companion.
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path.with_extension("lock"))?;
    lock.lock()?;
    let mut profile: Profile = match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Default::default(),
        Err(error) => return Err(error),
    };
    let result = edit(&mut profile)?;
    let mut data = serde_json::to_vec(&profile)?;
    data.push(b'\n');
    atomic_write(path, &data, None)?;
    Ok(result)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LaunchPreferences {
    pub frame_limit: Option<u32>,
    pub video_memory_limit: Option<u32>,
    pub low_memory_graphics: bool,
    pub vela: vela::Mode,
    pub game_resolution: Option<GameResolution>,
    pub ask_game_account: bool,
    pub frame_limit_aside: bool,
    frame_limit_with_smart: bool,
    apply_fidelityfx: bool,
    reticle_tooltip: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) enum GameResolution {
    #[default]
    #[serde(rename = "default")]
    Default,
    #[serde(rename = "720p")]
    P720,
    #[serde(rename = "540p")]
    P540,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LaunchChoice {
    RecommendedGraphics,
    FrameLimit(Option<u32>),
    VideoMemoryLimit(Option<u32>),
    LowMemoryGraphics(bool),
    Vela(vela::Mode),
    GameResolution(GameResolution),
    AskGameAccount(bool),
    ReticleTooltip(bool),
}

impl LaunchChoice {
    pub const RECOMMENDED_LABEL: &str = "Use recommended settings";
    pub const RECOMMENDED_SUMMARY: &str =
        "Sets 30 FPS, low-memory graphics, and FidelityFX on the next game start.";
    pub const FRAME: [(&'static str, Self); 5] = [
        ("Default", Self::FrameLimit(None)),
        ("30 FPS", Self::FrameLimit(Some(RECOMMENDED_FRAME_LIMIT))),
        ("40 FPS", Self::FrameLimit(Some(40))),
        ("60 FPS", Self::FrameLimit(Some(60))),
        ("Off", Self::FrameLimit(Some(0))),
    ];
    pub const VIDEO_MEMORY: [(&'static str, Self); 4] = [
        ("Default", Self::VideoMemoryLimit(None)),
        ("2 GB", Self::VideoMemoryLimit(Some(2048))),
        ("3 GB", Self::VideoMemoryLimit(Some(3072))),
        ("4 GB", Self::VideoMemoryLimit(Some(4096))),
    ];
    pub const LOW_MEMORY: [(&'static str, Self); 2] = [
        ("Off", Self::LowMemoryGraphics(false)),
        ("On", Self::LowMemoryGraphics(true)),
    ];
    pub const GAME_RESOLUTION: [(&'static str, Self); 3] = [
        ("WoW default", Self::GameResolution(GameResolution::Default)),
        ("67%", Self::GameResolution(GameResolution::P720)),
        ("50%", Self::GameResolution(GameResolution::P540)),
    ];
}

const RECOMMENDED_FRAME_LIMIT: u32 = 30;
const FRAME_LIMITS: [u32; 4] = [RECOMMENDED_FRAME_LIMIT, 40, 60, 0];
const VIDEO_MEMORY_LIMITS: [u32; 3] = [2048, 3072, 4096];

impl LaunchPreferences {
    pub fn selected(self, choice: LaunchChoice) -> bool {
        match choice {
            LaunchChoice::RecommendedGraphics => false,
            LaunchChoice::FrameLimit(value) => self.frame_limit == value,
            LaunchChoice::VideoMemoryLimit(value) => self.video_memory_limit == value,
            LaunchChoice::LowMemoryGraphics(value) => self.low_memory_graphics == value,
            LaunchChoice::Vela(mode) => self.vela == mode,
            LaunchChoice::GameResolution(resolution) => {
                self.game_resolution.unwrap_or_default() == resolution
            }
            LaunchChoice::AskGameAccount(value) => self.ask_game_account == value,
            LaunchChoice::ReticleTooltip(enabled) => self.reticle_tooltip() == enabled,
        }
    }

    pub(crate) fn reticle_tooltip(self) -> bool {
        self.reticle_tooltip.unwrap_or(true)
    }

    pub(crate) fn frame_limit_note(self) -> Option<&'static str> {
        if self.frame_limit_aside {
            Some("Frame limit: set aside while smart mode is on")
        } else if self.frame_limit_with_smart {
            Some("The 30 FPS cap stays on in Smart mode.")
        } else {
            None
        }
    }

    pub fn read(path: &Path, root: &Path) -> Option<Self> {
        let profile = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        Self::current(&profile, root)
    }

    pub fn update(path: &Path, root: &Path, choice: LaunchChoice) -> Result<Self, String> {
        let limit = |value: Option<u32>, allowed: &[u32]| {
            if value.is_some_and(|value| !allowed.contains(&value)) {
                Err("Choose an available performance setting.".to_owned())
            } else {
                Ok(serde_json::Value::from(value))
            }
        };
        let change = match choice {
            LaunchChoice::RecommendedGraphics => None,
            LaunchChoice::FrameLimit(value) => Some(("frame_limit", limit(value, &FRAME_LIMITS)?)),
            LaunchChoice::VideoMemoryLimit(value) => {
                Some(("video_memory_limit", limit(value, &VIDEO_MEMORY_LIMITS)?))
            }
            LaunchChoice::LowMemoryGraphics(enabled) => {
                Some(("low_memory_graphics", enabled.into()))
            }
            LaunchChoice::Vela(mode) => Some(("vela", mode.code().into())),
            LaunchChoice::GameResolution(resolution) => {
                Some(("game_resolution", serde_json::json!(resolution)))
            }
            LaunchChoice::AskGameAccount(enabled) => Some(("ask_game_account", enabled.into())),
            LaunchChoice::ReticleTooltip(enabled) => Some(("reticle_tooltip", enabled.into())),
        };
        edit_profile(path, |profile| {
            if !matches_root(profile, root) {
                return Err(io::Error::other(
                    "Set up this game in the Respec launcher first.",
                ));
            }
            if let Some((key, value)) = change {
                if matches!(choice, LaunchChoice::FrameLimit(_)) {
                    profile.remove("frame_limit_with_smart");
                }
                profile.insert(key.into(), value);
            } else {
                profile.insert("frame_limit".into(), RECOMMENDED_FRAME_LIMIT.into());
                profile.insert("low_memory_graphics".into(), true.into());
                profile.insert("frame_limit_with_smart".into(), true.into());
                profile.insert("apply_fidelityfx".into(), true.into());
            }
            Ok(Self::current(profile, root).expect("launch options preserve the game root"))
        })
        .map_err(|error| format!("Could not save game launch settings. {error}"))
    }

    fn configure(self, command: &mut Command, game: &Game) {
        if let Some(limit) = self.frame_limit.filter(|_| !self.frame_limit_aside) {
            command.env("DXVK_FRAME_RATE", limit.to_string());
        }
        if let Some(limit) = self.video_memory_limit {
            let mut config = env::var_os("DXVK_CONFIG").unwrap_or_default();
            if !config.is_empty() {
                config.push(";");
            }
            let executable = game.executable.file_name().unwrap().to_string_lossy();
            config.push(format!(
                "[{executable}];dxgi.maxDeviceMemory={limit};dxgi.maxSharedMemory={limit}"
            ));
            command.env("DXVK_CONFIG", config);
        }
    }

    fn current(profile: &Profile, root: &Path) -> Option<Self> {
        let mut preferences = Self::from_profile(profile, root)?;
        if let Ok(Some(game)) = game_at(root) {
            preferences.update_smart_frame_limit(&game, profile);
        }
        Some(preferences)
    }

    fn from_profile(profile: &Profile, root: &Path) -> Option<Self> {
        if !matches_root(profile, root) {
            return None;
        }
        let limit = |key, allowed: &[u32]| {
            let value = u32::try_from(profile.get(key)?.as_u64()?).ok()?;
            allowed.contains(&value).then_some(value)
        };
        let flag = |key| profile.get(key).and_then(serde_json::Value::as_bool);
        let frame_limit = limit("frame_limit", &FRAME_LIMITS);
        let frame_limit_with_smart = frame_limit == Some(RECOMMENDED_FRAME_LIMIT)
            && flag("frame_limit_with_smart") == Some(true);
        Some(Self {
            frame_limit,
            video_memory_limit: limit("video_memory_limit", &VIDEO_MEMORY_LIMITS),
            low_memory_graphics: flag("low_memory_graphics") == Some(true),
            vela: profile
                .get("vela")
                .and_then(serde_json::Value::as_str)
                .map_or_else(vela::Mode::default, vela::Mode::from_setting),
            game_resolution: profile
                .get("game_resolution")
                .and_then(|value| GameResolution::deserialize(value).ok()),
            ask_game_account: flag("ask_game_account") == Some(true),
            frame_limit_with_smart,
            frame_limit_aside: false,
            apply_fidelityfx: flag("apply_fidelityfx") == Some(true),
            reticle_tooltip: flag("reticle_tooltip"),
        })
    }

    fn update_smart_frame_limit(&mut self, game: &Game, profile: &Profile) {
        let smart_on = profile
            .get("smart_mode")
            .and_then(serde_json::Value::as_bool)
            == Some(true);
        self.frame_limit_aside = self.frame_limit.is_some()
            && !self.frame_limit_with_smart
            && smart_graphics::frame_limit_aside(game.flavor(), smart_on);
    }

    /// Remember the smart mode the companion last saw. Returns whether the
    /// profile changed. A profile for another game, or one that already
    /// records this mode, is left untouched.
    pub(crate) fn note_smart_mode(path: &Path, root: &Path, on: bool) -> io::Result<bool> {
        let Ok(bytes) = fs::read(path) else {
            return Ok(false);
        };
        let Ok(profile) = serde_json::from_slice::<Profile>(&bytes) else {
            return Ok(false);
        };
        if !matches_root(&profile, root)
            || profile
                .get("smart_mode")
                .and_then(serde_json::Value::as_bool)
                == Some(on)
        {
            return Ok(false);
        }
        edit_profile(path, |profile| {
            profile.insert("smart_mode".into(), on.into());
            Ok(())
        })?;
        Ok(true)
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

pub(crate) fn proton_command(
    runtime: &Runtime,
    game: &Game,
    prefix: &Path,
    pad: Option<&crate::platform::pad_link::Session>,
    browser: Option<&browser::Session>,
) -> io::Result<Command> {
    let mut dirs = fs::DirBuilder::new();
    dirs.recursive(true).mode(0o700).create(prefix)?;
    let program = runtime.container.as_ref().unwrap_or(&runtime.proton);
    let mut command = match pad {
        Some(session) => session.game_command(program),
        None => Command::new(program),
    };
    if let Some(container) = &runtime.container {
        let tools = env::join_paths([
            runtime.proton.parent().unwrap(),
            container.parent().unwrap(),
        ])
        .map_err(io::Error::other)?;
        command
            .arg("--")
            .arg(&runtime.proton)
            .env("STEAM_COMPAT_TOOL_PATHS", tools);
    }
    command
        .env("STEAM_COMPAT_CLIENT_INSTALL_PATH", &runtime.steam)
        .env("STEAM_COMPAT_DATA_PATH", prefix)
        .env("STEAM_COMPAT_INSTALL_PATH", &game.root)
        .arg("waitforexitandrun")
        .current_dir(game.flavor());
    if let Some(session) = browser {
        session.configure(&mut command, game)?;
    } else {
        command.arg(&game.executable);
    }
    command.arg("-d3d11");
    if !launched_by_steam() {
        command.env("SteamAppId", "0").env("SteamGameId", "0");
    }
    Ok(command)
}

pub(crate) struct GameProcess {
    pub(crate) child: Child,
    pub(crate) vela: Option<vela::Session>,
}

pub fn spawn_game(
    runtime: &Runtime,
    game: &Game,
    prefix: &Path,
    log: &Path,
    preferences: LaunchPreferences,
    pad: Option<&crate::platform::pad_link::Session>,
    browser: Option<&browser::Session>,
) -> Result<GameProcess, String> {
    check_manual_login(game)?;
    spawn_proton(runtime, game, prefix, log, preferences, pad, browser)
}

fn spawn_proton(
    runtime: &Runtime,
    game: &Game,
    prefix: &Path,
    log: &Path,
    preferences: LaunchPreferences,
    pad: Option<&crate::platform::pad_link::Session>,
    browser: Option<&browser::Session>,
) -> Result<GameProcess, String> {
    let launch = || -> io::Result<GameProcess> {
        let mut command = proton_command(runtime, game, prefix, pad, browser)?;
        preferences.configure(&mut command, game);
        let state = log.parent().unwrap_or(Path::new("."));
        let (description, vela) = vela::configure(&mut command, preferences.vela, state);
        let mut output = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .custom_flags(libc::O_APPEND)
            .mode(0o600)
            .open(log)?;
        let _ = writeln!(
            output,
            "Respec Vela: saved={}, {description}",
            preferences.vela.code()
        );
        if let Some(session) = &vela {
            let _ = writeln!(
                output,
                "Respec Vela status: {}",
                session.status.path.display()
            );
        }
        let child = command
            .stdout(Stdio::from(output.try_clone()?))
            .stderr(Stdio::from(output))
            .spawn()?;
        Ok(GameProcess { child, vela })
    };
    launch()
        .map_err(|error| format!("Could not start World of Warcraft with ARM64 Proton. {error}"))
}

pub(crate) const COMPANION_POWER_EXIT: i32 = 42;

pub(crate) struct StartupDisplays {
    pub(crate) monitor_count: u32,
    pub(crate) steam_bottom: Option<PathBuf>,
}

impl StartupDisplays {
    pub(crate) fn detect() -> Self {
        Self {
            monitor_count: crate::platform::monitor_count(),
            steam_bottom: launched_by_steam()
                .then(crate::platform::bottom_display)
                .flatten(),
        }
    }

    pub(crate) fn enhancement_slot(&self) -> EnhancementSlot {
        if self.monitor_count > 1 || self.steam_bottom.is_some() {
            EnhancementSlot::Dual
        } else {
            EnhancementSlot::Single
        }
    }
}

pub(crate) enum PlayDisplay {
    SteamLower(PathBuf),
    Companion,
    SteamSingle,
    GamescopeSingle,
}

impl PlayDisplay {
    pub(crate) fn detect(displays: &StartupDisplays) -> Self {
        if !launched_by_steam() {
            Self::Companion
        } else if let Some(bottom) = &displays.steam_bottom {
            Self::SteamLower(bottom.clone())
        } else if displays.monitor_count > 1 {
            Self::Companion
        } else if std::env::var_os("GAMESCOPE_WAYLAND_DISPLAY").is_some_and(|name| !name.is_empty())
        {
            Self::GamescopeSingle
        } else {
            Self::SteamSingle
        }
    }

    pub(crate) fn waits_for_gamescope(&self) -> bool {
        matches!(self, Self::SteamLower(_) | Self::GamescopeSingle)
    }
}

fn companion_command(
    game: &Game,
    proton_directory: &Path,
    display: &PlayDisplay,
    art: Option<&Path>,
    vela: Option<&vela::StatusFile>,
) -> io::Result<Command> {
    let mut command = Command::new(env::current_exe()?);
    command
        .args(["--companion-only", "--game-root"])
        .arg(&game.root)
        .arg("--game-controls")
        .env("DSF_PROTON", proton_directory);
    match display {
        PlayDisplay::SteamLower(bottom) => {
            command.args(["--display", "gaming-mode"]);
            crate::platform::bottom_environment(&mut command, bottom);
        }
        PlayDisplay::SteamSingle | PlayDisplay::GamescopeSingle => {
            command.args(["--display", "single"]);
            crate::platform::single_environment(&mut command);
        }
        PlayDisplay::Companion => {}
    }
    if let Some(art) = art {
        command.env("DSF_ART_DIR", art);
    }
    if let Some(status) = vela {
        command
            .arg("--session-vela-status")
            .arg(&status.path)
            .arg("--session-vela-mode")
            .arg(status.mode.code());
    }
    Ok(command)
}

pub(crate) fn launch_session_companion(
    game: &Game,
    runtime: &Runtime,
    display: &PlayDisplay,
    art: Option<&Path>,
    log: &Path,
    pad: Option<std::os::unix::net::UnixDatagram>,
    vela: Option<&vela::Session>,
) -> Result<Child, String> {
    let launch = || -> io::Result<Child> {
        let mut command = companion_command(
            game,
            runtime.proton.parent().unwrap(),
            display,
            art,
            vela.map(|session| &session.status),
        )?;
        if let Some(socket) = pad {
            crate::platform::pad_link::attach(&mut command, socket);
        }
        if env::var_os("DSF_RECLAIM_LOG_PADDING").as_deref() == Some(OsStr::new("1"))
            && game.product == "wowf"
            && game.flavor() == game.root.join("_forever_")
            && crate::installer::validate_managed_install(&game.root).is_ok()
            && let Some(file) =
                crate::world::open_session_log(&game.flavor().join("Logs/General.log"))
        {
            command
                .arg("--session-padding-fd")
                .arg(file.as_raw_fd().to_string());
            // Keep the log handle alive in the parent until exec and inherit it in this child only.
            unsafe {
                command.pre_exec(move || {
                    if libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        let output = OpenOptions::new().append(true).open(log)?;
        command.stdout(output.try_clone()?).stderr(output).spawn()
    };
    launch().map_err(|error| format!("Could not start the companion. {error}"))
}

pub(crate) fn take_session_padding_log(fd: RawFd) -> Option<File> {
    if fd < 3 {
        return None;
    }
    // This descriptor is transferred exclusively to the companion by its launcher.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || flags & libc::O_ACCMODE != libc::O_RDWR {
        return None;
    }
    let file = unsafe { File::from_raw_fd(fd) };
    if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } == -1 {
        return None;
    }
    Some(file)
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
            if pid[1]
                .parse()
                .is_ok_and(|pid| game_window::is_game_process(pid, game, prefix))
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

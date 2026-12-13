use std::{
    collections::BTreeMap,
    env,
    ffi::{OsStr, OsString},
    fs::{self, OpenOptions, Permissions},
    io::Read,
    num::NonZeroU32,
    os::unix::{
        ffi::OsStrExt,
        fs::{OpenOptionsExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::SystemTime,
};

use serde::Deserialize;

const ADD_LAYER_PATH: &str = "VK_ADD_IMPLICIT_LAYER_PATH";
const ENABLE: &str = "VELA_NPUSR";
const DISABLE: &str = "DISABLE_VELA_NPUSR";
const LIBRARY: &str = "libVkLayer_VELA_npusr.so";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Mode {
    #[default]
    Off,
    Enhance,
    Cunny,
}

impl Mode {
    pub(crate) const ALL: [Self; 3] = [Self::Off, Self::Enhance, Self::Cunny];

    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Enhance => "enhance",
            Self::Cunny => "cunny",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Enhance => "Enhance",
            Self::Cunny => "CuNNy",
        }
    }

    pub(super) fn from_setting(value: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|mode| mode.code() == value)
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Npu {
    LayerMissing,
    UnsupportedChip,
    ServiceFailed,
    CuNNyUnavailable,
    Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Blocker {
    External,
    LayerMissing,
    LoaderOverride,
    NpuUnavailable,
}

#[derive(Clone, Debug)]
pub(crate) struct Capabilities {
    pub(crate) device: Option<String>,
    pub(crate) version: Option<String>,
    pub(crate) npu: Npu,
    layer_path: Result<OsString, Blocker>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Launch<'a> {
    Off,
    Request(Mode, &'a OsStr),
    Unavailable(Blocker),
}

pub(crate) struct Session {
    _directory: tempfile::TempDir,
    pub(super) status: StatusFile,
}

pub(crate) struct StatusFile {
    pub(crate) path: PathBuf,
    pub(crate) mode: Mode,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Dimensions {
    pub(crate) in_w: NonZeroU32,
    pub(crate) in_h: NonZeroU32,
    pub(crate) out_w: NonZeroU32,
    pub(crate) out_h: NonZeroU32,
}

#[derive(Deserialize)]
struct Report {
    state: String,
    mode: String,
    #[serde(flatten)]
    dimensions: Dimensions,
    ts: u64,
}

impl StatusFile {
    pub(crate) fn active_dimensions(&self, now: SystemTime) -> Option<Dimensions> {
        const MAX_BYTES: u64 = 4096;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&self.path)
            .ok()?;
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > MAX_BYTES {
            return None;
        }
        let report: Report = serde_json::from_slice(&bytes).ok()?;
        let age = now
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()?
            .as_secs()
            .checked_sub(report.ts)?;
        (report.state == "active" && report.mode == self.mode.code() && age <= 5)
            .then_some(report.dimensions)
    }
}

type Environment = BTreeMap<OsString, OsString>;

impl Capabilities {
    pub(crate) fn detect() -> Self {
        let mut capabilities =
            Self::probe(&glib::home_dir(), Path::new("/"), &env::vars_os().collect());
        if capabilities.npu == Npu::CuNNyUnavailable && service_failed() {
            capabilities.npu = Npu::ServiceFailed;
        }
        capabilities
    }

    fn probe(home: &Path, system: &Path, environment: &Environment) -> Self {
        let plugin = home.join("homebrew/plugins/upscale");
        let assets = plugin.join("assets/npu");
        let tree = system.join("proc/device-tree");
        let device = fs::read_to_string(tree.join("model"))
            .ok()
            .map(|model| model.trim_matches('\0').trim().to_owned())
            .filter(|model| !model.is_empty());
        let version = read_json(&plugin.join("package.json"))
            .and_then(|package| package["version"].as_str().map(str::to_owned))
            .filter(|version| !version.is_empty());
        let layer_found = layer_found(&assets);
        let npu = if !layer_found {
            Npu::LayerMissing
        } else if !supported_chip(system, &tree) {
            Npu::UnsupportedChip
        } else if fs::read_to_string(system.join("proc/net/unix"))
            .is_ok_and(|sockets| sockets.lines().any(cunny_listener))
        {
            Npu::Ready
        } else {
            Npu::CuNNyUnavailable
        };
        let layer_path = if externally_managed(environment) {
            Err(Blocker::External)
        } else if !layer_found {
            Err(Blocker::LayerMissing)
        } else if environment.contains_key(OsStr::new("VK_IMPLICIT_LAYER_PATH")) {
            Err(Blocker::LoaderOverride)
        } else {
            let mut paths: Vec<_> = environment
                .get(OsStr::new(ADD_LAYER_PATH))
                .filter(|paths| !paths.is_empty())
                .into_iter()
                .flat_map(env::split_paths)
                .collect();
            if !paths.contains(&assets) {
                paths.push(assets);
            }
            env::join_paths(paths).map_err(|_| Blocker::LoaderOverride)
        };
        Self {
            device,
            version,
            npu,
            layer_path,
        }
    }

    pub(crate) fn next_launch(&self, mode: Mode) -> Launch<'_> {
        match (&self.layer_path, mode) {
            (Err(Blocker::External), _) => Launch::Unavailable(Blocker::External),
            (_, Mode::Off) => Launch::Off,
            (Err(blocker), _) => Launch::Unavailable(*blocker),
            (Ok(_), Mode::Cunny) if self.npu != Npu::Ready => {
                Launch::Unavailable(Blocker::NpuUnavailable)
            }
            (Ok(paths), mode) => Launch::Request(mode, paths),
        }
    }
}

fn read_json(path: &Path) -> Option<serde_json::Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn layer_found(assets: &Path) -> bool {
    let Some(manifest) = read_json(&assets.join("VkLayer_VELA_npusr.json")) else {
        return false;
    };
    let layer = &manifest["layer"];
    let library = assets.join(LIBRARY);
    library.is_file()
        && layer["name"] == "VK_LAYER_VELA_npusr"
        && layer["type"] == "GLOBAL"
        && layer["enable_environment"][ENABLE] == "1"
        && layer["disable_environment"][DISABLE] == "1"
        && layer["library_path"]
            .as_str()
            .is_some_and(|path| assets.join(path) == library)
}

fn supported_chip(system: &Path, tree: &Path) -> bool {
    fs::read_to_string(tree.join("compatible")).is_ok_and(|compatible| {
        compatible.split('\0').any(|name| {
            matches!(
                name,
                "qcom,sm8550"
                    | "qcom,qcs8550"
                    | "qcom,sm8650"
                    | "qcom,qcs8650"
                    | "qcom,sm8650p"
                    | "qcom,sm8650q"
                    | "qcom,sm8650-q"
                    | "qcom,sm8750"
                    | "qcom,sm8850"
                    | "qcom,kaanapali"
                    | "qcom,canoe"
                    | "qcom,canoep"
            )
        })
    }) || fs::read_to_string(system.join("sys/devices/soc0/soc_id")).is_ok_and(|id| {
        matches!(
            id.trim(),
            "519"
                | "536"
                | "603"
                | "557"
                | "577"
                | "657"
                | "658"
                | "682"
                | "618"
                | "639"
                | "706"
                | "660"
                | "661"
        )
    })
}

fn cunny_listener(record: &str) -> bool {
    let mut fields = record.split_ascii_whitespace();
    let listening = fields
        .nth(3)
        .and_then(|flags| u32::from_str_radix(flags, 16).ok())
        .is_some_and(|flags| flags & 0x0001_0000 != 0);
    listening
        && fields
            .nth(3)
            .is_some_and(|path| path.starts_with("@fsr4npud_cunny"))
}

fn service_failed() -> bool {
    [false, true].into_iter().any(|user| {
        let mut command = Command::new("timeout");
        command.args(["1s", "systemctl"]);
        if user {
            command.arg("--user");
        }
        command
            .args(["is-failed", "--quiet", "vela-npu.service"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

fn externally_managed(environment: &Environment) -> bool {
    environment.keys().any(|name| {
        let name = name.as_bytes();
        !matches!(name, b"VELA_LAUNCH_DONE" | b"VELA_LAUNCH_STDERR")
            && (name.starts_with(b"VELA_") || name.starts_with(b"DISABLE_VELA_"))
    }) || [
        "VK_INSTANCE_LAYERS",
        "VK_LOADER_LAYERS_ENABLE",
        "VK_LOADER_LAYERS_DISABLE",
    ]
    .into_iter()
    .filter_map(|name| environment.get(OsStr::new(name)))
    .any(|value| value.to_string_lossy().contains("VK_LAYER_VELA"))
}

pub(super) fn configure(
    command: &mut Command,
    mode: Mode,
    state: &Path,
) -> (&'static str, Option<Session>) {
    let environment = env::vars_os().collect();
    let capabilities;
    let launch = if mode == Mode::Off {
        if externally_managed(&environment) {
            Launch::Unavailable(Blocker::External)
        } else {
            Launch::Off
        }
    } else {
        capabilities = Capabilities::probe(&glib::home_dir(), Path::new("/"), &environment);
        capabilities.next_launch(mode)
    };
    launch.apply(command, &environment, state)
}

impl Launch<'_> {
    fn apply(
        self,
        command: &mut Command,
        environment: &Environment,
        state: &Path,
    ) -> (&'static str, Option<Session>) {
        let description = match self {
            Self::Off => "off",
            Self::Unavailable(Blocker::External) => "managed externally",
            Self::Unavailable(Blocker::LayerMissing) => {
                "Vela Vulkan layer unavailable. Launching without it."
            }
            Self::Unavailable(Blocker::LoaderOverride) => {
                "custom Vulkan loader paths. Launching with the existing paths."
            }
            Self::Unavailable(Blocker::NpuUnavailable) => {
                "CuNNy NPU model unavailable. Launching without Vela."
            }
            Self::Request(mode, paths) => {
                let Ok(directory) = tempfile::Builder::new()
                    .prefix("vela-")
                    .permissions(Permissions::from_mode(0o700))
                    .tempdir_in(state)
                else {
                    return (
                        "Cannot create a private Vela directory. Launching without Vela.",
                        None,
                    );
                };
                command
                    .env(ADD_LAYER_PATH, paths)
                    .env(ENABLE, "1")
                    .env("VELA_NPUSR_MODEL", mode.code())
                    .env("VELA_NPUSR_RES", "game")
                    .env("VELA_NPUSR_SHARP", "0")
                    .env("VELA_NPUSR_EDGEAA", "2")
                    .env("VELA_NPUSR_LIVE_FILE", directory.path().join("npusr.ini"))
                    .env("VELA_NPUSR_LOG_FILE", directory.path().join("npusr.log"));
                for key in ["ENABLE_GAMESCOPE_WSI", "GAMESCOPE_WSI_FORCE_BYPASS"] {
                    if !environment.contains_key(OsStr::new(key)) {
                        command.env(key, "1");
                    }
                }
                let status = StatusFile {
                    path: directory.path().join("npusr.status.json"),
                    mode,
                };
                return (
                    "requested",
                    Some(Session {
                        _directory: directory,
                        status,
                    }),
                );
            }
        };
        (description, None)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    struct Fixture {
        directory: tempfile::TempDir,
        environment: Environment,
    }

    impl Fixture {
        fn new() -> Self {
            Self {
                directory: tempfile::tempdir().unwrap(),
                environment: Environment::new(),
            }
        }

        fn root(&self) -> &Path {
            self.directory.path()
        }

        fn write(&self, name: &str, contents: &str) {
            let path = self.root().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        }

        fn install(&self) {
            self.write(
                "homebrew/plugins/upscale/package.json",
                r#"{"version":"0.27.0"}"#,
            );
            self.write(
                "homebrew/plugins/upscale/assets/npu/VkLayer_VELA_npusr.json",
                r#"{"layer": {
                    "name": "VK_LAYER_VELA_npusr",
                    "type": "GLOBAL",
                    "library_path": "./libVkLayer_VELA_npusr.so",
                    "enable_environment": {"VELA_NPUSR": "1"},
                    "disable_environment": {"DISABLE_VELA_NPUSR": "1"}
                }}"#,
            );
            self.write(
                "homebrew/plugins/upscale/assets/npu/libVkLayer_VELA_npusr.so",
                "",
            );
        }

        fn detect(&self) -> Capabilities {
            Capabilities::probe(self.root(), self.root(), &self.environment)
        }

        fn environment_at_launch(&self, mode: Mode) -> Vec<String> {
            let mut command = Command::new("/usr/bin/env");
            command.env_clear().envs(&self.environment);
            let _configuration =
                self.detect()
                    .next_launch(mode)
                    .apply(&mut command, &self.environment, self.root());
            let output = command.output().unwrap();
            assert!(output.status.success());
            String::from_utf8(output.stdout)
                .unwrap()
                .lines()
                .map(str::to_owned)
                .collect()
        }
    }

    #[test]
    fn enhance_is_opt_in_and_only_added_to_the_game_command() {
        let mut fixture = Fixture::new();
        fixture.install();
        fixture.write("proc/device-tree/compatible", "qcom,sm7435\0");
        fixture
            .environment
            .insert(ADD_LAYER_PATH.into(), "/existing one:/existing/two".into());
        fixture
            .environment
            .insert("ENABLE_GAMESCOPE_WSI".into(), "0".into());
        assert_eq!(fixture.detect().npu, Npu::UnsupportedChip);
        let enhance = fixture.environment_at_launch(Mode::Enhance);
        let layer_path = fixture.root().join("homebrew/plugins/upscale/assets/npu");
        assert!(enhance.contains(&format!(
            "{ADD_LAYER_PATH}=/existing one:/existing/two:{}",
            layer_path.display()
        )));
        for value in [
            "VELA_NPUSR=1",
            "VELA_NPUSR_MODEL=enhance",
            "VELA_NPUSR_RES=game",
            "VELA_NPUSR_EDGEAA=2",
            "ENABLE_GAMESCOPE_WSI=0",
            "GAMESCOPE_WSI_FORCE_BYPASS=1",
        ] {
            assert!(enhance.contains(&value.to_owned()), "{value}");
        }
        assert!(!enhance.iter().any(|entry| entry.starts_with("VELA_NPUFG")));
        let off = fixture.environment_at_launch(Mode::Off);
        assert_eq!(off.len(), fixture.environment.len());
        assert!(off.contains(&format!("{ADD_LAYER_PATH}=/existing one:/existing/two")));
    }

    #[test]
    fn missing_session_directory_leaves_the_game_command_unchanged() {
        let fixture = Fixture::new();
        fixture.install();
        let mut command = Command::new("proton");
        let (_, session) = fixture.detect().next_launch(Mode::Enhance).apply(
            &mut command,
            &fixture.environment,
            &fixture.root().join("missing"),
        );
        assert!(session.is_none());
        assert_eq!(command.get_envs().count(), 0);
    }

    #[test]
    fn each_managed_request_owns_its_private_vela_files() {
        let fixture = Fixture::new();
        fixture.install();
        let capabilities = fixture.detect();
        let start = |mode| {
            let mut command = Command::new("proton");
            let (_, session) = capabilities.next_launch(mode).apply(
                &mut command,
                &fixture.environment,
                fixture.root(),
            );
            (command, session)
        };
        assert!(start(Mode::Off).1.is_none());
        assert!(start(Mode::Cunny).1.is_none());

        let (command, session) = start(Mode::Enhance);
        let session = session.unwrap();
        let status = session.status.path.clone();
        let directory = status.parent().unwrap();
        let settings = directory.join("npusr.ini");
        let log = directory.join("npusr.log");
        let environment: BTreeMap<_, _> = command.get_envs().collect();
        assert_eq!(
            environment[OsStr::new("VELA_NPUSR_LIVE_FILE")],
            Some(settings.as_os_str())
        );
        assert_eq!(
            environment[OsStr::new("VELA_NPUSR_LOG_FILE")],
            Some(log.as_os_str())
        );
        assert_eq!(
            directory.metadata().unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(status.file_name().unwrap(), "npusr.status.json");
        assert!(!settings.exists() && !status.exists() && !log.exists());

        let second = start(Mode::Enhance).1.unwrap();
        assert_ne!(status, second.status.path);
        fs::write(&status, b"status").unwrap();
        fs::write(log, b"log").unwrap();
        drop(session);
        assert!(!directory.exists());
        assert!(second.status.path.parent().unwrap().is_dir());
    }

    #[test]
    fn only_fresh_active_status_for_the_requested_vela_mode_confirms_dimensions() {
        let fixture = Fixture::new();
        let file = StatusFile {
            path: fixture.root().join("npusr.status.json"),
            mode: Mode::Enhance,
        };
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1797158895);
        let sample = r#"{"state":"active","mode":"enhance","inW":1280,"inH":720,"outW":1920,"outH":1080,"npuMs":0.00,"graph":"ewa_jinc2_0ms","override":0,"ts":1797158890}"#;
        assert!(file.active_dimensions(now).is_none());

        fs::write(&file.path, sample).unwrap();
        let dimensions = file.active_dimensions(now).unwrap();
        assert_eq!((dimensions.in_w.get(), dimensions.in_h.get()), (1280, 720));
        assert_eq!(
            (dimensions.out_w.get(), dimensions.out_h.get()),
            (1920, 1080)
        );
        assert!(
            file.active_dimensions(now + Duration::from_secs(1))
                .is_none()
        );
        assert!(
            file.active_dimensions(now - Duration::from_secs(6))
                .is_none()
        );

        for sample in [
            sample.replace("enhance", "cunny"),
            sample.replace("active", "inactive"),
            sample.replace("1280", "0"),
            sample.replace("\"outH\":1080,", ""),
            sample.strip_suffix('}').unwrap().to_owned(),
        ] {
            fs::write(&file.path, sample).unwrap();
            assert!(file.active_dimensions(now).is_none());
        }
        fs::write(&file.path, sample.replace("enhance", "cunny")).unwrap();
        let file = StatusFile {
            mode: Mode::Cunny,
            ..file
        };
        assert!(file.active_dimensions(now).is_some());
    }

    #[test]
    fn missing_layer_and_external_settings_leave_the_command_alone() {
        let mut fixture = Fixture::new();
        assert_eq!(
            fixture.detect().next_launch(Mode::Enhance),
            Launch::Unavailable(Blocker::LayerMissing)
        );
        assert!(fixture.environment_at_launch(Mode::Enhance).is_empty());
        fixture.install();
        fixture
            .environment
            .insert("VK_IMPLICIT_LAYER_PATH".into(), "/custom".into());
        assert_eq!(
            fixture.detect().next_launch(Mode::Enhance),
            Launch::Unavailable(Blocker::LoaderOverride)
        );
        assert_eq!(
            fixture.environment_at_launch(Mode::Enhance),
            ["VK_IMPLICIT_LAYER_PATH=/custom"]
        );
        fixture.environment.clear();
        fixture
            .environment
            .insert("VELA_NPUSR_MODEL".into(), "cunny_hq".into());
        fixture.environment.insert("VELA_NPUFG".into(), "1".into());
        fixture
            .environment
            .insert(ADD_LAYER_PATH.into(), "/managed/vela".into());
        let existing = [
            "VELA_NPUFG=1",
            "VELA_NPUSR_MODEL=cunny_hq",
            "VK_ADD_IMPLICIT_LAYER_PATH=/managed/vela",
        ];
        for mode in Mode::ALL {
            let mut actual = fixture.environment_at_launch(mode);
            actual.sort();
            assert_eq!(actual, existing);
        }
    }

    #[test]
    fn wrapper_done_marker_alone_keeps_own_vela_modes_available() {
        let mut fixture = Fixture::new();
        fixture
            .environment
            .insert("VELA_LAUNCH_DONE".into(), "1".into());
        assert_eq!(fixture.detect().next_launch(Mode::Off), Launch::Off);
        assert_eq!(
            fixture.detect().next_launch(Mode::Enhance),
            Launch::Unavailable(Blocker::LayerMissing)
        );
        fixture.install();
        let off = fixture.environment_at_launch(Mode::Off);
        assert_eq!(off, ["VELA_LAUNCH_DONE=1"]);
        assert!(
            fixture
                .environment_at_launch(Mode::Enhance)
                .contains(&"VELA_NPUSR=1".into())
        );
        fixture.environment.insert(ENABLE.into(), "0".into());
        assert_eq!(
            fixture.detect().next_launch(Mode::Enhance),
            Launch::Unavailable(Blocker::External)
        );
        assert_eq!(
            fixture.environment_at_launch(Mode::Enhance),
            ["VELA_LAUNCH_DONE=1", "VELA_NPUSR=0"]
        );
    }

    #[test]
    fn cunny_requires_a_supported_chip_and_a_listening_model() {
        let fixture = Fixture::new();
        fixture.install();
        fixture.write("proc/device-tree/compatible", "ayn,thor\0qcom,sm8550\0");
        fixture.write(
            "proc/net/unix",
            "0: 00000003 00000000 00000000 0005 03 12345 @fsr4npud_cunny_m2x_540_d2s2\n",
        );
        let capabilities = fixture.detect();
        assert_eq!(capabilities.npu, Npu::CuNNyUnavailable);
        assert_eq!(
            capabilities.next_launch(Mode::Cunny),
            Launch::Unavailable(Blocker::NpuUnavailable)
        );
        assert!(fixture.environment_at_launch(Mode::Cunny).is_empty());
        fixture.write(
            "proc/net/unix",
            "0: 00000002 00000000 00010000 0005 01 12345 @fsr4npud_cunny_m2x_540_d2s2\n",
        );
        assert_eq!(fixture.detect().npu, Npu::Ready);
        assert!(
            fixture
                .environment_at_launch(Mode::Cunny)
                .contains(&"VELA_NPUSR_MODEL=cunny".into())
        );
        fixture.write("proc/device-tree/compatible", "qcom,sm7435\0");
        assert_eq!(fixture.detect().npu, Npu::UnsupportedChip);
        assert!(fixture.environment_at_launch(Mode::Cunny).is_empty());
    }
}

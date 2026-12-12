//! Armada display placement, Gamescope shell handoff, and controller integration.

mod display;
mod gamepad;
pub(crate) mod overlay;
pub(crate) mod touch;

pub(crate) use display::{
    UpperOutput, WingsSurface, can_split_setup, gamescope_bottom_window, lower_fullscreen,
    monitor_count, place, place_lower_setup, wayland_output_size, wings_handle,
};
pub(crate) use gamepad::{PadButton, PadInput, desktop_gamepad, steam_face_swap};

use iced::{Subscription, futures::stream};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs, io,
    os::unix::{ffi::OsStrExt, fs::FileTypeExt},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

const BOTTOM_SHELL: &str = "armada-bottom-screen.service";
const PLASMA_SESSION: &str = "/usr/libexec/armada/armada-plasma-session";

/// Find the Gamescope secondary socket when Armada's Plasma helper is installed.
pub(crate) fn bottom_display() -> Option<PathBuf> {
    let runtime_dir = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
    let gamescope = env::var_os("GAMESCOPE_WAYLAND_DISPLAY")?;
    find_bottom_display(&runtime_dir, &gamescope, Path::new(PLASMA_SESSION))
}

fn find_bottom_display(
    runtime_dir: &Path,
    gamescope: &OsStr,
    plasma_session: &Path,
) -> Option<PathBuf> {
    if !runtime_dir.is_absolute() || gamescope.is_empty() || !plasma_session.is_file() {
        return None;
    }
    let socket = runtime_dir.join("gamescope-secondary");
    fs::metadata(&socket)
        .ok()?
        .file_type()
        .is_socket()
        .then_some(socket)
}

/// Validate that the Gaming Mode companion inherited the secondary display.
pub(crate) fn require_bottom_display() -> io::Result<PathBuf> {
    bottom_display()
        .filter(|socket| {
            // An inherited descriptor takes precedence over the named Wayland socket.
            env::var_os("WAYLAND_SOCKET").is_none()
                && env::var_os("WAYLAND_DISPLAY").as_deref() == Some(socket.as_os_str())
        })
        .ok_or_else(|| io::Error::other("The Gaming Mode companion needs Armada’s bottom display."))
}

/// Route a companion command to Gamescope's secondary display and leave the overlay with WoW.
pub(crate) fn bottom_environment(command: &mut Command, socket: &Path) {
    command.env("WAYLAND_DISPLAY", socket);
    companion_environment(command);
}

/// X Shape and Gamescope's external overlay belong to the root XWayland server.
pub(crate) fn single_environment(command: &mut Command) {
    single_environment_with(command, |key| env::var_os(key), |_| false);
}

fn single_environment_with(
    command: &mut Command,
    variable: impl Fn(&str) -> Option<OsString>,
    _is_root_display: impl FnOnce(&str) -> bool,
) {
    command.env_remove("WAYLAND_DISPLAY");
    if variable("DISPLAY").is_none_or(|name| name.is_empty())
        && let Some(display) = variable("STEAM_GAME_DISPLAY_0")
    {
        command.env("DISPLAY", display);
    }
    companion_environment(command);
}

fn companion_environment(command: &mut Command) {
    let preload = command
        .get_envs()
        .find(|(key, _)| *key == "LD_PRELOAD")
        .map_or_else(
            || env::var_os("LD_PRELOAD"),
            |(_, value)| value.map(OsStr::to_os_string),
        );
    command
        .env("DISABLE_GAMESCOPE_WSI", "1")
        .env_remove("WAYLAND_SOCKET")
        .env_remove("SteamOverlayGameId");
    if let Some(preload) = preload.filter(|value| !value.is_empty()) {
        command.env("LD_PRELOAD", without_overlay(&preload));
    }
}

fn without_overlay(preload: &OsStr) -> OsString {
    let libraries: Vec<_> = preload
        .as_bytes()
        .split(|byte| *byte == b':' || *byte == b' ')
        .filter(|library| !library.is_empty())
        .filter(|library| {
            Path::new(OsStr::from_bytes(library)).file_name()
                != Some(OsStr::new("gameoverlayrenderer.so"))
        })
        .collect();
    OsStr::from_bytes(&libraries.join(&b':')).to_os_string()
}

/// Request restoration by systemd before stopping the shell. An inactive shell
/// already has an owner or was disabled, so a companion handoff leaves it alone.
pub(crate) fn pause_bottom_shell() -> io::Result<()> {
    pause_shell_with(|program, args, timeout| {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        if let Err(error) = wait_with_timeout(&mut child, timeout) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        let output = child.wait_with_output()?;
        Ok((output.status, output.stdout))
    })
}

fn pause_shell_with(
    mut run: impl FnMut(&str, &[&str], Duration) -> io::Result<(ExitStatus, Vec<u8>)>,
) -> io::Result<()> {
    let quick = Duration::from_secs(5);
    let (status, output) = run(
        "systemctl",
        &[
            "--user",
            "show",
            "--property=ActiveState",
            "--value",
            BOTTOM_SHELL,
        ],
        quick,
    )?;
    check_status(status, "query Armada’s bottom screen shell")?;
    let state = std::str::from_utf8(&output)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
        .trim();
    if matches!(state, "inactive" | "failed") {
        return Ok(());
    }
    let (status, _) = run(
        "systemctl",
        &["--user", "is-enabled", "--quiet", BOTTOM_SHELL],
        quick,
    )?;
    if !status.success() {
        return Err(io::Error::other(
            "Armada’s bottom screen shell is running outside its enabled service.",
        ));
    }
    let pid = std::process::id().to_string();
    let unit = format!("--unit=ds-forever-restore-bottom-{pid}");
    let (status, _) = run(
        "systemd-run",
        &[
            "--user",
            "--quiet",
            "--collect",
            &unit,
            PLASMA_SESSION,
            "--restore-bottom",
            &pid,
        ],
        quick,
    )?;
    check_status(status, "register Armada’s bottom screen restore service")?;
    let (status, _) = run(
        "systemctl",
        &["--user", "stop", BOTTOM_SHELL],
        Duration::from_secs(15),
    )?;
    check_status(status, "stop Armada’s bottom screen shell")
}

fn check_status(status: ExitStatus, action: &str) -> io::Result<()> {
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("Could not {action} ({status}).")))
    }
}

fn wait_with_timeout(child: &mut Child, timeout: Duration) -> io::Result<ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Platform command timed out",
            ));
        }
        thread::sleep(left.min(Duration::from_millis(20)));
    }
}

pub(crate) fn termination() -> Subscription<()> {
    Subscription::run(|| signal_stream(tokio::signal::unix::SignalKind::terminate()))
}

pub(crate) fn game_exit_signal() -> Subscription<()> {
    Subscription::run(|| signal_stream(tokio::signal::unix::SignalKind::user_defined1()))
}

fn signal_stream(kind: tokio::signal::unix::SignalKind) -> impl iced::futures::Stream<Item = ()> {
    let signals = tokio::signal::unix::signal(kind)
        .map_err(|error| eprintln!("Could not listen for the shutdown signal: {error}"))
        .ok();
    stream::unfold(signals, |signals| async move {
        let mut signals = signals?;
        signals.recv().await?;
        Some(((), Some(signals)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::os::unix::{net::UnixListener, process::ExitStatusExt};

    #[test]
    fn secondary_display_requires_gamescope_and_a_socket() {
        let temp = tempfile::tempdir().unwrap();
        let runtime = temp.path();
        let helper = runtime.join("armada-plasma-session");
        let socket = runtime.join("gamescope-secondary");
        fs::write(&helper, "").unwrap();
        fs::write(&socket, "").unwrap();
        let discover =
            |gamescope: &str| find_bottom_display(runtime, OsStr::new(gamescope), &helper);
        assert_eq!(discover("gamescope-0"), None);

        fs::remove_file(&socket).unwrap();
        let _listener = UnixListener::bind(&socket).unwrap();
        assert_eq!(discover("gamescope-0"), Some(socket));
        assert_eq!(discover(""), None);
        fs::remove_file(&helper).unwrap();
        assert_eq!(discover("gamescope-0"), None);
    }

    #[test]
    fn single_companion_uses_gamescopes_root_display() {
        let runtime = tempfile::tempdir().unwrap();
        fs::write(
            runtime.path().join("gamescope-environment"),
            "DISPLAY=:49\nGAMESCOPE_WAYLAND_DISPLAY=gamescope-0\n",
        )
        .unwrap();
        let mut command = Command::new("companion");
        single_environment_with(
            &mut command,
            |key| match key {
                "XDG_RUNTIME_DIR" => Some(runtime.path().as_os_str().to_owned()),
                "GAMESCOPE_WAYLAND_DISPLAY" => Some("gamescope-0".into()),
                "DISPLAY" => Some(":50".into()),
                _ => None,
            },
            |display| display == ":49",
        );
        let env: BTreeMap<_, _> = command.get_envs().collect();
        assert_eq!(
            env.get(OsStr::new("DISPLAY")),
            Some(&Some(OsStr::new(":49")))
        );
    }

    #[test]
    fn child_environment_leaves_steam_overlay_on_the_primary_display() {
        let mut command = Command::new("companion");
        command.env("SteamGameId", "123").env(
            "LD_PRELOAD",
            "/usr/lib/libXrandr.so.2 /steam/gameoverlayrenderer.so:/other.so",
        );
        bottom_environment(
            &mut command,
            Path::new("/run/user/1000/gamescope-secondary"),
        );
        let env: BTreeMap<_, _> = command.get_envs().collect();
        assert_eq!(env[OsStr::new("SteamGameId")], Some(OsStr::new("123")));
        assert_eq!(
            env[OsStr::new("WAYLAND_DISPLAY")],
            Some(OsStr::new("/run/user/1000/gamescope-secondary"))
        );
        assert_eq!(
            env[OsStr::new("LD_PRELOAD")],
            Some(OsStr::new("/usr/lib/libXrandr.so.2:/other.so"))
        );
        assert_eq!(env[OsStr::new("WAYLAND_SOCKET")], None);
        assert_eq!(env[OsStr::new("SteamOverlayGameId")], None);
    }

    #[test]
    fn restore_is_registered_before_stop_and_kept_across_the_handoff() {
        let mut state = "activating";
        let mut operations = Vec::new();
        let mut systemd = |program: &str, args: &[&str], _| {
            operations.push((
                program.to_owned(),
                args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>(),
            ));
            let output = match args[1] {
                "show" => state.as_bytes().to_vec(),
                "stop" => {
                    state = "inactive";
                    Vec::new()
                }
                _ => Vec::new(),
            };
            Ok((ExitStatus::from_raw(0), output))
        };
        pause_shell_with(&mut systemd).unwrap();
        pause_shell_with(&mut systemd).unwrap();
        let steps: Vec<_> = operations
            .iter()
            .map(|(program, args)| (program.as_str(), args[1].as_str()))
            .collect();
        assert_eq!(
            steps,
            [
                ("systemctl", "show"),
                ("systemctl", "is-enabled"),
                ("systemd-run", "--quiet"),
                ("systemctl", "stop"),
                ("systemctl", "show"),
            ]
        );
        assert_eq!(operations[2].1[5], "--restore-bottom");
        assert_eq!(operations[2].1[6], std::process::id().to_string());
    }

    #[test]
    fn cannot_stop_the_shell_if_restore_registration_fails() {
        let error = pause_shell_with(|program, args, _| {
            assert_ne!(args[1], "stop");
            if program == "systemd-run" {
                return Ok((ExitStatus::from_raw(1 << 8), Vec::new()));
            }
            Ok((ExitStatus::from_raw(0), b"active\n".to_vec()))
        })
        .unwrap_err();
        assert!(error.to_string().contains("restore service"));
    }
}

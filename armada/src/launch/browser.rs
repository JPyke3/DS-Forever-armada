use std::{
    fs,
    io::{self, Read},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use super::{Game, Region, check_manual_login};

const START: &str = "Could not start Battle.net sign-in. Try game sign-in instead.";
const HANDOFF: &str = "The Proton sign-in helper stopped before WoW started.";
const MISSING: &str = "Browser sign-in needs Python 3, PyGObject and WebKitGTK 6.0 on the host. You can use game sign-in instead.";

pub(crate) struct Session {
    host: Child,
    directory: tempfile::TempDir,
}

fn failure(code: Option<i32>) -> &'static str {
    match code {
        Some(2) => "Battle.net sign-in cancelled.",
        Some(3) => MISSING,
        Some(4) => "Could not connect to Battle.net. Check your connection and try again.",
        Some(5) => "Battle.net could not complete sign-in. Check your region or use game sign-in.",
        Some(6) => "Battle.net sign-in timed out.",
        _ => START,
    }
}

fn windows_path(path: &Path) -> io::Result<String> {
    let path = path
        .to_str()
        .filter(|s| s.starts_with('/') && !s.contains(['\\', ':']))
        .ok_or_else(|| io::Error::other("Wine cannot access this path."))?;
    Ok(format!("Z:{}", path.replace('/', "\\")))
}

impl Session {
    pub(crate) fn start(
        game: &Game,
        region: Region,
        assets: &Path,
        state: &Path,
    ) -> Result<Self, String> {
        check_manual_login(game)?;
        let build = game
            .build
            .filter(|_| game.product == "wowf")
            .ok_or("Browser sign-in needs a WoW Forever build number in .build.info.")?;
        let tools = assets.join("battlenet");
        let directory = tempfile::Builder::new()
            .prefix("bnet-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(state)
            .map_err(|_| START)?;
        let request = directory.path().join("request");
        // The AppImage mount may be outside the Steam runtime's filesystem.
        fs::copy(
            tools.join("wow-session-bridge.exe"),
            directory.path().join("wow-session-bridge.exe"),
        )
        .map_err(
            |_| "This build does not include the Battle.net helper. Use game sign-in instead.",
        )?;
        let mut host = Command::new("/usr/bin/python3")
            .args(["-I", "-B"])
            .arg(tools.join("signin.py"))
            .arg(&request)
            .arg(region.code())
            .arg(build.to_string())
            .arg(&game.locale)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| MISSING)?;
        let mut output = host.stdout.take().unwrap();
        let mut session = Self { host, directory };
        let (send, receive) = mpsc::channel();
        thread::spawn(move || {
            let mut line = [0; 6];
            let _ = send.send(output.read_exact(&mut line).is_ok() && &line == b"READY\n");
        });
        match receive.recv_timeout(Duration::from_secs(15)) {
            Ok(true) if request.is_file() => {}
            Ok(false) => {
                // EOF can precede the process becoming waitable by a few ticks.
                for _ in 0..25 {
                    if let Ok(Some(status)) = session.host.try_wait() {
                        return Err(failure(status.code()).into());
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                return Err(START.into());
            }
            _ => return Err(START.into()),
        }
        Ok(session)
    }

    pub(super) fn configure(&self, command: &mut Command, game: &Game) -> io::Result<()> {
        command
            .arg(self.directory.path().join("wow-session-bridge.exe"))
            .arg(windows_path(&self.directory.path().join("request"))?)
            .arg(windows_path(&game.executable)?)
            .args(["-launcherlogin", "-uid", "wowf"]);
        Ok(())
    }

    pub(crate) fn wait(mut self, proton: &mut Child) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(16 * 60);
        loop {
            if let Some(status) = self.host.try_wait().map_err(|_| START)? {
                if status.success() {
                    return Ok(());
                }
                return Err(failure(status.code()).into());
            }
            if proton.try_wait().map_err(|_| HANDOFF)?.is_some() {
                return Err(HANDOFF.into());
            }
            if Instant::now() >= deadline {
                return Err(failure(Some(6)).into());
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.host.kill();
        let _ = self.host.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::{Runtime, game_at, proton_command, tests::Fixture};

    #[test]
    fn private_request_uses_active_build_and_never_stages_a_password() {
        let fixture = Fixture::new();
        let game = fixture.game();
        let root = fixture.path();
        let start = |game| Session::start(game, Region::Eu, root, root);
        assert!(start(&game).err().unwrap().contains("build number"));
        fs::write(root.join(".build.info"),
            "Product|Active|Version|Tags\nwowf|0|1.2.3.4|enUS\nwowf|1|1.2.3.12345|Windows arm64 EU? frFR text?\n").unwrap();
        let game = game_at(root).unwrap().unwrap();
        let tools = root.join("battlenet");
        fs::create_dir(&tools).unwrap();
        fs::write(tools.join("wow-session-bridge.exe"), []).unwrap();
        fs::write(
            tools.join("signin.py"),
            r#"
import sys, pathlib
request = pathlib.Path(sys.argv[1])
assert sys.argv[2:] == ['eu', '12345', 'frFR']
assert request.parent.stat().st_mode & 0o077 == 0
request.write_text('fixture')
print('READY', flush=True)
"#,
        )
        .unwrap();
        let browser = start(&game).unwrap();
        let path = browser.directory.path().to_owned();
        let runtime = Runtime {
            steam: root.into(),
            proton: root.join("proton"),
            container: None,
        };
        let cmd =
            proton_command(&runtime, &game, &root.join("prefix"), None, Some(&browser)).unwrap();
        let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(args[0], "waitforexitandrun");
        assert!(args[1].ends_with("wow-session-bridge.exe"));
        assert_eq!(args[2], windows_path(&path.join("request")).unwrap());
        assert_eq!(args[3], windows_path(&game.executable).unwrap());
        assert_eq!(args[4..], ["-launcherlogin", "-uid", "wowf", "-d3d11"]);
        let mut child = Command::new("sleep").arg("10").spawn().unwrap();
        let result = browser.wait(&mut child);
        let _ = child.kill();
        child.wait().unwrap();
        result.unwrap();
        assert!(!path.exists());
        let existing = game.flavor().join("login.txt");
        assert!(!existing.exists());
        fs::write(&existing, "keep").unwrap();
        assert!(start(&game).err().unwrap().contains("login.txt"));
        assert_eq!(fs::read_to_string(existing).unwrap(), "keep");
    }

    #[test]
    fn missing_webkit_reports_the_fallback_and_cleans_up() {
        let fixture = Fixture::new();
        let mut game = fixture.game();
        game.build = Some(12345);
        let root = fixture.path();
        let tools = root.join("battlenet");
        fs::create_dir(&tools).unwrap();
        fs::write(tools.join("wow-session-bridge.exe"), []).unwrap();
        fs::write(tools.join("signin.py"), "raise SystemExit(3)").unwrap();
        assert_eq!(
            Session::start(&game, Region::Us, root, root).err().unwrap(),
            MISSING
        );
        assert!(!root.read_dir().unwrap().any(|e| {
            e.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("bnet-")
        }));
    }
}

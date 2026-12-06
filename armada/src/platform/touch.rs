use super::wait_with_timeout;
use std::{
    env,
    ffi::{CString, OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
            process::CommandExt,
        },
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const POST_TIME: Duration = Duration::from_secs(3);
const PATH_CHARS: usize = 1024;
const PATH_OFFSET: usize = 56;
const PACKET_SIZE: usize = PATH_OFFSET + 2 * PATH_CHARS;

#[derive(Clone, Copy)]
pub(crate) struct TouchAim {
    pub width: u32,
    pub height: u32,
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

pub(crate) enum TouchKey {
    Character(char),
    Backspace,
    Tab,
    Enter,
    Escape,
}

const KEYBOARD_BUSY: &str = "WoW’s keyboard is busy. Reopen it before typing again.";
const KEYBOARD_CLOSED: &str = "WoW’s keyboard is closed.";
const KEYBOARD_FAILED: &str = "The game keyboard could not reach the running WoW window.";

struct KeyPress {
    key: TouchKey,
    started: SystemTime,
}

pub(crate) struct GameKeys {
    pending: SyncSender<KeyPress>,
    closed: Arc<AtomicBool>,
    failures: Receiver<&'static str>,
}

impl GameKeys {
    /// Open a route for a selected flavor and the launcher's compatibility data.
    /// The game may still be starting. Verify the session on the first key.
    pub(crate) fn open(flavor: &Path, prefix: &Path, packaged_helper: &Path) -> io::Result<Self> {
        if !packaged_helper.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "This build does not include the WoW keyboard transport.",
            ));
        }
        let (pending, presses) = mpsc::sync_channel(12);
        let (failed, failures) = mpsc::channel();
        let closed = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&closed);
        let flavor = flavor.to_owned();
        let prefix = prefix.to_owned();
        let helper = packaged_helper.to_owned();
        thread::Builder::new()
            .name("dsf-game-keys".into())
            .spawn(move || {
                let bind = || bind_selected_game(&flavor, &prefix, &helper);
                if run_keyboard(presses, &cancelled, bind).is_err()
                    && !cancelled.swap(true, Ordering::AcqRel)
                {
                    let _ = failed.send(KEYBOARD_FAILED);
                }
            })?;
        Ok(Self {
            pending,
            closed,
            failures,
        })
    }

    /// Queue without blocking. A full queue closes the route and cancels pending keys.
    pub(crate) fn send(&self, key: TouchKey) -> Result<(), &'static str> {
        if self.closed.load(Ordering::Acquire) {
            return Err(KEYBOARD_CLOSED);
        }
        match self.pending.try_send(KeyPress {
            key,
            started: SystemTime::now(),
        }) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                self.close();
                Err(KEYBOARD_BUSY)
            }
            Err(TrySendError::Disconnected(_)) => Err(KEYBOARD_CLOSED),
        }
    }

    pub(crate) fn take_error(&self) -> Option<&'static str> {
        self.failures.try_recv().ok()
    }

    /// Cancel pending keys and let the worker close and reap its helper.
    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }
}

impl Drop for GameKeys {
    fn drop(&mut self) {
        self.close();
    }
}

pub(crate) fn bind_selected_game(
    flavor: &Path,
    prefix: &Path,
    helper: &Path,
) -> io::Result<WinePost> {
    let flavor = flavor.canonicalize()?;
    let root = flavor
        .parent()
        .ok_or_else(|| io::Error::other("The WoW installation is unavailable."))?;
    let game = crate::launch::game_at(root)
        .map_err(io::Error::other)?
        .filter(|game| game.flavor() == flavor)
        .ok_or_else(|| {
            io::Error::other("The WoW Forever client no longer matches this companion.")
        })?;
    let home = glib::home_dir();
    let runtime = crate::launch::runtime_at(&home).map_err(io::Error::other)?;
    let command = crate::launch::proton_command(&runtime, &game, prefix)?;
    WinePost::bind(&command, helper)
}

fn run_keyboard(
    pending: Receiver<KeyPress>,
    closed: &AtomicBool,
    bind: impl FnOnce() -> io::Result<WinePost>,
) -> io::Result<()> {
    let next_key = || {
        while !closed.load(Ordering::Acquire) {
            match pending.recv_timeout(Duration::from_millis(250)) {
                Ok(key) => return Some(key),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        None
    };
    let Some(mut event) = next_key() else {
        return Ok(());
    };
    let post = bind()?;
    if closed.load(Ordering::Acquire) {
        return Ok(());
    }
    let mut keyboard = post.keyboard()?;
    while !closed.load(Ordering::Acquire) {
        keyboard.send(event.key, event.started, event.started + POST_TIME)?;
        let Some(key) = next_key() else { break };
        event = key;
    }
    Ok(())
}

struct Process {
    path: PathBuf,
    start: Vec<u8>,
    game_path: Vec<u16>,
}

/// Input transport bound to one live WoW process and its user-owned Wine server.
pub(crate) struct WinePost {
    process: Process,
    prefix: PathBuf,
    uid: u32,
    runner: OsString,
    args: Vec<OsString>,
    env: Vec<(OsString, Option<OsString>)>,
    runtime_dir: Option<PathBuf>,
}

impl WinePost {
    /// Verify the actual Proton play command and find exactly one matching WoW
    /// process. Stage the packaged helper in this command's compatibility data.
    pub(crate) fn bind(launch: &Command, packaged_helper: &Path) -> io::Result<Self> {
        let uid = unsafe { libc::getuid() };
        if uid == 0 || unsafe { libc::geteuid() } != uid {
            return Err(io::Error::other("WoW input requires an unprivileged user."));
        }
        let args: Vec<_> = launch.get_args().collect();
        let index = args
            .iter()
            .position(|arg| *arg == "waitforexitandrun")
            .ok_or_else(|| io::Error::other("The WoW launch command is unavailable."))?;
        let game = args
            .get(index + 1)
            .map(Path::new)
            .ok_or_else(|| io::Error::other("The WoW executable is unavailable."))?
            .canonicalize()?;
        if !matches!(&args[index + 2..], [] | [_])
            || args.get(index + 2).is_some_and(|arg| *arg != "-d3d11")
            || game.parent().and_then(Path::file_name) != Some(OsStr::new("_forever_"))
            || !game
                .file_name()
                .and_then(OsStr::to_str)
                .is_some_and(|name| name.eq_ignore_ascii_case("Wow-ARM64.exe"))
            || !game.is_file()
        {
            return Err(io::Error::other("The WoW launch command is invalid."));
        }
        let compat = command_env(launch, "STEAM_COMPAT_DATA_PATH")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| io::Error::other("Proton compatibility data is unavailable."))?;
        let prefix = compat.join("pfx").canonicalize()?;
        if prefix.join("dosdevices/z:").canonicalize()? != Path::new("/") {
            return Err(io::Error::other(
                "The WoW Proton prefix has no host Z: drive.",
            ));
        }

        let mut matching = fs::read_dir("/proc")?
            .filter_map(Result::ok)
            .filter_map(|entry| verify_process(entry.path(), &game, &prefix, uid).ok());
        let process = matching
            .next()
            .filter(|_| matching.next().is_none())
            .ok_or_else(|| {
                io::Error::other("No unique WoW Forever process in this Proton prefix.")
            })?;

        let staging = tempfile::Builder::new()
            .prefix(".dsf-post-")
            .tempdir_in(&compat)?;
        let staged = staging.path().join("post.exe");
        let helper = compat.join(".dsf-post.exe");
        fs::copy(packaged_helper, &staged)?;
        fs::rename(staged, &helper)?;

        let runner = launch.get_program().to_owned();
        let mut runner_args: Vec<_> = args[..index].iter().map(|arg| (*arg).to_owned()).collect();
        runner_args.extend([OsString::from("runinprefix"), helper.into_os_string()]);
        let env = launch
            .get_envs()
            .map(|(key, value)| (key.to_owned(), value.map(OsStr::to_os_string)))
            .collect();
        let runtime_dir = command_env(launch, "XDG_RUNTIME_DIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        Ok(Self {
            process,
            prefix,
            uid,
            runner,
            args: runner_args,
            env,
            runtime_dir,
        })
    }

    fn spawn_helper(&self, pipe: &Path) -> io::Result<Helper> {
        let name = pipe
            .to_str()
            .ok_or_else(|| io::Error::other("The WoW input path is not UTF-8."))?;
        let mut invocation = Command::new(&self.runner);
        invocation
            .args(&self.args)
            .arg(format!("Z:{}", name.replace('/', "\\")))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        for (key, value) in &self.env {
            if let Some(value) = value {
                invocation.env(key, value);
            } else {
                invocation.env_remove(key);
            }
        }
        invocation.spawn().map(Helper)
    }

    fn compatibility_data(&self) -> &Path {
        self.prefix
            .parent()
            .expect("canonical Proton pfx has a parent")
    }

    fn check_server(&self) -> io::Result<()> {
        if process_start(&self.process.path)? != self.process.start {
            return Err(io::Error::other("WoW's Proton session has closed."));
        }
        let metadata = self.prefix.metadata()?;
        let socket = format!("server-{:x}-{:x}/socket", metadata.dev(), metadata.ino());
        let mut roots = vec![PathBuf::from(format!("/tmp/.wine-{}", self.uid))];
        if let Some(runtime_dir) = &self.runtime_dir {
            roots.push(runtime_dir.join("wine"));
        }
        if roots.iter().any(|root| {
            root.join(&socket).metadata().is_ok_and(|metadata| {
                metadata.file_type().is_socket() && metadata.uid() == self.uid
            })
        }) {
            Ok(())
        } else {
            Err(io::Error::other("WoW's Proton server is unavailable."))
        }
    }

    /// Post one click using the caller's validated TapPad geometry and expiry.
    /// Run off the GTK thread. An expired or uncertain post must not be retried.
    pub(crate) fn post(
        &self,
        aim: TouchAim,
        published: SystemTime,
        expires: SystemTime,
    ) -> io::Result<()> {
        self.check_server()?;
        let mut packet = make_packet(published, expires, &self.process.game_path)?;
        packet[16..20].copy_from_slice(&aim.width.to_le_bytes());
        packet[20..24].copy_from_slice(&aim.height.to_le_bytes());
        for (bytes, coordinate) in packet[24..PATH_OFFSET]
            .chunks_exact_mut(8)
            .zip([aim.left, aim.top, aim.right, aim.bottom])
        {
            bytes.copy_from_slice(&coordinate.to_le_bytes());
        }

        let directory = tempfile::Builder::new()
            .prefix(".dsf-input-")
            .tempdir_in(self.compatibility_data())?;
        let pipe = directory.path().join("input");
        let mut channel = open_fifo(&pipe)?;
        write_packet(&mut channel, &packet)?;
        let mut helper = self.spawn_helper(&pipe)?;
        let status = wait_with_timeout(&mut helper.0, POST_TIME)?;
        match status.code() {
            Some(0) => Ok(()),
            Some(2) => Err(io::Error::other(
                "WoW click expired or the request was invalid.",
            )),
            Some(3) => Err(io::Error::other("No unique WoW client window.")),
            Some(4) => Err(io::Error::other(
                "WoW client does not match the TapPad geometry.",
            )),
            Some(5) => Err(io::Error::other("WoW click could not be posted.")),
            Some(6) => Err(io::Error::other(
                "WoW changed after the press. Release was not confirmed.",
            )),
            _ => Err(io::Error::other(
                "Proton could not run the WoW click helper.",
            )),
        }
    }

    /// Open one private keyboard channel. Dropping it closes its FIFOs and reaps
    /// the helper. Open and drop it on the input worker.
    pub(crate) fn keyboard(&self) -> io::Result<TouchKeyboard<'_>> {
        self.check_server()?;
        let directory = tempfile::Builder::new()
            .prefix(".dsf-input-")
            .tempdir_in(self.compatibility_data())?;
        let pipe = directory.path().join("input");
        let requests = open_fifo(&pipe)?;
        let replies = open_fifo(&pipe.with_extension("ack"))?;
        let helper = self.spawn_helper(&pipe)?;
        Ok(TouchKeyboard {
            owner: self,
            requests,
            replies,
            _helper: KeyboardHelper(helper),
            _directory: directory,
        })
    }
}

fn command_env(command: &Command, name: &str) -> Option<OsString> {
    command
        .get_envs()
        .find(|(key, _)| *key == name)
        .map_or_else(
            || env::var_os(name),
            |(_, value)| value.map(OsStr::to_os_string),
        )
}

fn process_start(proc_path: &Path) -> io::Result<Vec<u8>> {
    let stat = fs::read(proc_path.join("stat"))?;
    let name_end = stat
        .windows(2)
        .rposition(|pair| pair == b") ")
        .ok_or_else(|| io::Error::other("Invalid WoW process stat."))?;
    stat[name_end + 2..]
        .split(|byte| byte.is_ascii_whitespace())
        .filter(|value| !value.is_empty())
        .nth(19)
        .map(<[u8]>::to_vec)
        .ok_or_else(|| io::Error::other("Invalid WoW process start time."))
}

fn verify_process(path: PathBuf, game: &Path, prefix: &Path, uid: u32) -> io::Result<Process> {
    let invalid = || io::Error::other("Cannot bind to the running WoW Forever Proton session.");
    if !path
        .file_name()
        .and_then(OsStr::to_str)
        .and_then(|name| name.parse::<u32>().ok())
        .is_some_and(|pid| pid > 1)
        || path.metadata()?.uid() != uid
        || !fs::read_to_string(path.join("comm"))?
            .trim()
            .eq_ignore_ascii_case("Wow-ARM64.exe")
    {
        return Err(invalid());
    }
    let start = process_start(&path)?;
    let env = fs::read(path.join("environ"))?;
    let wine = env
        .split(|byte| *byte == 0)
        .find_map(|line| line.strip_prefix(b"WINEPREFIX="))
        .ok_or_else(invalid)?;
    if Path::new(OsStr::from_bytes(wine)).canonicalize()? != prefix {
        return Err(invalid());
    }
    let cmdline = fs::read(path.join("cmdline"))?;
    let arg = cmdline
        .split(|byte| *byte == 0)
        .next()
        .ok_or_else(invalid)?;
    let windows = std::str::from_utf8(arg).map_err(|_| invalid())?;
    if !windows.starts_with("Z:\\")
        || Path::new(&windows[2..].replace('\\', "/")).canonicalize()? != game
        || process_start(&path)? != start
    {
        return Err(invalid());
    }
    let game_path: Vec<_> = windows.encode_utf16().collect();
    if game_path.len() >= PATH_CHARS {
        return Err(invalid());
    }
    Ok(Process {
        path,
        start,
        game_path,
    })
}

pub(crate) struct TouchKeyboard<'a> {
    owner: &'a WinePost,
    requests: File,
    replies: File,
    // Fields drop in order. Close both FIFOs before waiting for the helper.
    _helper: KeyboardHelper,
    _directory: tempfile::TempDir,
}

impl TouchKeyboard<'_> {
    /// Send one key and wait for its acknowledgement up to the event's expiry.
    pub(crate) fn send(
        &mut self,
        key: TouchKey,
        pressed: SystemTime,
        expires: SystemTime,
    ) -> io::Result<()> {
        self.owner.check_server()?;
        let (kind, value): (u32, u32) = match key {
            TouchKey::Character(character)
                if !character.is_control() && (character == ' ' || !character.is_whitespace()) =>
            {
                (0, character.into())
            }
            TouchKey::Character(_) => return Err(io::Error::other("Unsupported keyboard key.")),
            TouchKey::Backspace => (1, 8),
            TouchKey::Tab => (1, 9),
            TouchKey::Enter => (1, 13),
            TouchKey::Escape => (1, 27),
        };
        let mut packet = make_packet(pressed, expires, &self.owner.process.game_path)?;
        packet[16..20].copy_from_slice(&0x4453_4b42_u32.to_le_bytes());
        packet[20..24].copy_from_slice(&kind.to_le_bytes());
        packet[24..28].copy_from_slice(&value.to_le_bytes());
        write_packet(&mut self.requests, &packet)?;
        wait_for_ack(&mut self.replies, expires)
    }
}

fn wait_for_ack(replies: &mut File, expires: SystemTime) -> io::Result<()> {
    let timed_out = || {
        io::Error::new(
            io::ErrorKind::TimedOut,
            "WoW’s keyboard did not respond in time.",
        )
    };
    let mut poll = libc::pollfd {
        fd: replies.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        let remaining = expires
            .duration_since(SystemTime::now())
            .map_err(|_| timed_out())?;
        let milliseconds = remaining.as_millis().clamp(1, i32::MAX as u128) as i32;
        match unsafe { libc::poll(&mut poll, 1, milliseconds) } {
            0 => return Err(timed_out()),
            ready if ready > 0 => {
                let mut result = [0];
                replies.read_exact(&mut result)?;
                return if result[0] == 0 {
                    Ok(())
                } else {
                    Err(io::Error::other("WoW’s keyboard target was not available."))
                };
            }
            _ => {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
        }
    }
}

fn filetime(time: SystemTime) -> io::Result<u64> {
    const WINDOWS_EPOCH: u128 = 116_444_736_000_000_000;
    let ticks = time
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos()
        / 100;
    (WINDOWS_EPOCH + ticks).try_into().map_err(io::Error::other)
}

fn make_packet(
    published: SystemTime,
    expires: SystemTime,
    game_path: &[u16],
) -> io::Result<[u8; PACKET_SIZE]> {
    if SystemTime::now() >= expires {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "WoW input request expired.",
        ));
    }
    let mut packet = [0; PACKET_SIZE];
    packet[..8].copy_from_slice(&filetime(published)?.to_le_bytes());
    packet[8..16].copy_from_slice(&filetime(expires)?.to_le_bytes());
    for (bytes, unit) in packet[PATH_OFFSET..].chunks_exact_mut(2).zip(game_path) {
        bytes.copy_from_slice(&unit.to_le_bytes());
    }
    Ok(packet)
}

fn write_packet(channel: &mut File, packet: &[u8; PACKET_SIZE]) -> io::Result<()> {
    if channel.write(packet)? == packet.len() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::WriteZero,
            "Incomplete WoW input packet.",
        ))
    }
}

fn open_fifo(path: &Path) -> io::Result<File> {
    let name = CString::new(path.as_os_str().as_bytes())?;
    if unsafe { libc::mkfifo(name.as_ptr(), 0o600) } != 0 {
        return Err(io::Error::last_os_error());
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
}

struct Helper(Child);

impl Drop for Helper {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            unsafe { libc::kill(-(self.0.id() as libc::pid_t), libc::SIGKILL) };
            let _ = self.0.wait();
        }
    }
}

struct KeyboardHelper(Helper);

impl Drop for KeyboardHelper {
    fn drop(&mut self) {
        let _ = wait_with_timeout(&mut self.0.0, POST_TIME);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::{
        fs::{PermissionsExt, symlink},
        net::UnixListener,
    };

    const KEYBOARD_HELPER: &str = r#"
set -eu
pipe=$(printf '%s' "${1#Z:}" | tr '\134' '/')
exec 3<"$pipe" 4>"$pipe.ack"
while :; do
    dd iflag=fullblock bs=2104 count=1 <&3 > "$CAPTURE.packet" 2>/dev/null
    [ -s "$CAPTURE.packet" ] || break
    cat "$CAPTURE.packet" >> "$CAPTURE"
    printf '\000' >&4
done
printf 'closed\n' > "$CAPTURE.closed"
"#;

    #[test]
    fn keyboard_worker_posts_ordered_keys_to_one_helper_and_reaps_it() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let game = root.join("_forever_/Wow-ARM64.exe");
        fs::create_dir(game.parent().unwrap()).unwrap();
        fs::write(&game, "").unwrap();
        let prefix = root.join("pfx");
        fs::create_dir_all(prefix.join("dosdevices")).unwrap();
        symlink("/", prefix.join("dosdevices/z:")).unwrap();

        let proc = root.join("42");
        fs::create_dir(&proc).unwrap();
        let windows = format!("Z:{}", game.to_str().unwrap().replace('/', "\\"));
        fs::write(proc.join("comm"), "Wow-ARM64.exe\n").unwrap();
        fs::write(proc.join("cmdline"), format!("{windows}\0")).unwrap();
        fs::write(
            proc.join("environ"),
            format!("WINEPREFIX={}\0", prefix.display()),
        )
        .unwrap();
        let stat = |started| format!("42 (Wow-ARM64.exe) R {}{started} 0\n", "0 ".repeat(18));
        fs::write(proc.join("stat"), stat(50)).unwrap();
        let uid = unsafe { libc::getuid() };
        let process = verify_process(proc.clone(), &game, &prefix, uid).unwrap();
        let metadata = prefix.metadata().unwrap();
        let socket = root.join(format!(
            "wine/server-{:x}-{:x}/socket",
            metadata.dev(),
            metadata.ino()
        ));
        fs::create_dir_all(socket.parent().unwrap()).unwrap();
        let _listener = UnixListener::bind(&socket).unwrap();
        let helper = root.join("keyboard-fixture.sh");
        fs::write(&helper, KEYBOARD_HELPER).unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        let capture = root.join("packets");
        let (keys, pending) = mpsc::sync_channel(12);
        let now = SystemTime::now();
        keys.send(KeyPress {
            key: TouchKey::Character('é'),
            started: now,
        })
        .unwrap();
        keys.send(KeyPress {
            key: TouchKey::Backspace,
            started: now,
        })
        .unwrap();
        drop(keys);
        let post = WinePost {
            process,
            prefix,
            uid,
            runner: "/bin/sh".into(),
            args: vec![helper.into_os_string()],
            env: vec![("CAPTURE".into(), Some(capture.clone().into_os_string()))],
            runtime_dir: Some(root.to_owned()),
        };
        let mut post = Some(post);
        run_keyboard(pending, &AtomicBool::new(false), || {
            Ok(post.take().unwrap())
        })
        .unwrap();
        assert_eq!(
            fs::read_to_string(capture.with_extension("closed")).unwrap(),
            "closed\n"
        );
        let packets = fs::read(capture).unwrap();
        assert_eq!(packets.len(), 2 * PACKET_SIZE);
        for (packet, (kind, value)) in packets
            .chunks_exact(PACKET_SIZE)
            .zip([(0_u32, 233_u32), (1, 8)])
        {
            assert_eq!(packet[16..20], 0x4453_4b42_u32.to_le_bytes());
            assert_eq!(packet[20..24], kind.to_le_bytes());
            assert_eq!(packet[24..28], value.to_le_bytes());
            let decoded: Vec<_> = packet[PATH_OFFSET..]
                .chunks_exact(2)
                .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
                .take_while(|unit| *unit != 0)
                .collect();
            assert_eq!(String::from_utf16(&decoded).unwrap(), windows);
        }
        assert!(!root.read_dir().unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".dsf-input-")
        }));

        fs::write(proc.join("environ"), "WINEPREFIX=/tmp\0").unwrap();
        assert!(
            verify_process(proc.clone(), &game, Path::new("/tmp/no-such-prefix"), uid).is_err()
        );
    }
}

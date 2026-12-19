use super::{game_x11_environment, wait_with_timeout};
use std::{
    collections::VecDeque,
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
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const POST_TIME: Duration = Duration::from_secs(3);
const MAX_ROW_CELLS: usize = 24;
const PATH_CHARS: usize = 1024;
const PATH_OFFSET: usize = 56;
const PACKET_SIZE: usize = PATH_OFFSET + 2 * PATH_CHARS;
const KEYBOARD_TAG: u32 = 0x4453_4b42;
const POINTER_TAG: u32 = 0x4453_5054;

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

#[derive(Clone, Copy, Debug)]
pub(crate) enum PointerButton {
    Left,
    Right,
}

#[derive(Clone, Copy)]
pub(crate) struct PointerPosition {
    pub x: u16,
    pub y: u16,
}

#[derive(Clone, Copy)]
enum PointerAction {
    Move,
    Click(PointerButton),
}

struct PointerEvent {
    position: PointerPosition,
    action: PointerAction,
    started: SystemTime,
}

const POINTER_BUSY: &str = "WoW’s Track Pad is busy. Try the click again.";
const POINTER_CLOSED: &str = "WoW’s Track Pad is closed.";
const POINTER_FAILED: &str =
    "The Track Pad could not reach the running WoW window. Reopen it to try again.";

struct PointerQueue {
    events: Mutex<Option<VecDeque<PointerEvent>>>,
    ready: Condvar,
}

impl PointerQueue {
    fn new() -> Self {
        Self {
            events: Mutex::new(Some(VecDeque::new())),
            ready: Condvar::new(),
        }
    }

    fn send(&self, position: PointerPosition, action: PointerAction) -> Result<(), &'static str> {
        let mut pending = self.events.lock().unwrap();
        let events = pending.as_mut().ok_or(POINTER_CLOSED)?;
        let event = PointerEvent {
            position,
            action,
            started: SystemTime::now(),
        };
        if matches!(action, PointerAction::Move)
            && let Some(last) = events.back_mut()
            && matches!(last.action, PointerAction::Move)
        {
            *last = event;
        } else {
            if events.len() >= 12 && matches!(action, PointerAction::Click(_)) {
                return Err(POINTER_BUSY);
            }
            events.push_back(event);
        }
        self.ready.notify_one();
        Ok(())
    }

    fn receive(&self) -> Option<PointerEvent> {
        let mut pending = self.events.lock().unwrap();
        loop {
            if let Some(event) = pending.as_mut()?.pop_front() {
                return Some(event);
            }
            pending = self.ready.wait(pending).unwrap();
        }
    }

    fn close(&self) -> bool {
        let was_open = self.events.lock().unwrap().take().is_some();
        self.ready.notify_one();
        was_open
    }

    fn is_open(&self) -> bool {
        self.events.lock().unwrap().is_some()
    }
}

pub(crate) struct GamePointer {
    pending: Arc<PointerQueue>,
    failures: Receiver<&'static str>,
}

impl GamePointer {
    pub(crate) fn open(flavor: &Path, prefix: &Path, packaged_helper: &Path) -> io::Result<Self> {
        if !packaged_helper.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "This build does not include the WoW Track Pad transport.",
            ));
        }
        let pending = Arc::new(PointerQueue::new());
        let queue = Arc::clone(&pending);
        let (failed, failures) = mpsc::channel();
        let flavor = flavor.to_owned();
        let prefix = prefix.to_owned();
        let helper = packaged_helper.to_owned();
        thread::Builder::new()
            .name("dsf-game-pointer".into())
            .spawn(move || {
                let bind = || bind_selected_game(&flavor, &prefix, &helper);
                if run_pointer(&queue, bind).is_err() && queue.close() {
                    let _ = failed.send(POINTER_FAILED);
                }
            })?;
        Ok(Self { pending, failures })
    }

    pub(crate) fn move_to(&self, position: PointerPosition) -> Result<(), &'static str> {
        self.pending.send(position, PointerAction::Move)
    }

    pub(crate) fn click(
        &self,
        position: PointerPosition,
        button: PointerButton,
    ) -> Result<(), &'static str> {
        self.pending.send(position, PointerAction::Click(button))
    }

    pub(crate) fn take_error(&self) -> Option<&'static str> {
        self.failures.try_recv().ok()
    }
}

impl Drop for GamePointer {
    fn drop(&mut self) {
        self.pending.close();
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
    let runtime = crate::launch::runtime_at(&home, &crate::launch::Settings::path())
        .map_err(io::Error::other)?;
    let mut command = crate::launch::proton_command(&runtime, &game, prefix, None, None)?;
    game_x11_environment(&mut command, |key| env::var_os(key));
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
    let mut channel = post.channel()?;
    while !closed.load(Ordering::Acquire) {
        channel.send_key(event.key, event.started, event.started + POST_TIME)?;
        let Some(key) = next_key() else { break };
        event = key;
    }
    Ok(())
}

fn run_pointer(
    queue: &PointerQueue,
    bind: impl FnOnce() -> io::Result<WinePost>,
) -> io::Result<()> {
    let Some(mut event) = queue.receive() else {
        return Ok(());
    };
    let post = bind()?;
    if !queue.is_open() {
        return Ok(());
    }
    let mut channel = post.channel()?;
    while queue.is_open() {
        channel.send_pointer(event)?;
        let Some(next) = queue.receive() else { break };
        event = next;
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

        self.run_packet(&packet, POST_TIME)
    }

    pub(crate) fn post_sequence(
        &self,
        cells: &[TouchAim],
        published: SystemTime,
        expires: SystemTime,
    ) -> io::Result<()> {
        self.check_server()?;
        let Some(first) = cells.first() else {
            return Err(io::Error::other("Empty WoW input sequence."));
        };
        if cells.len() > MAX_ROW_CELLS
            || cells.iter().any(|cell| {
                cell.top != first.top
                    || cell.bottom != first.bottom
                    || cell.width != first.width
                    || cell.height != first.height
            })
        {
            return Err(io::Error::other(
                "WoW input sequence does not fit one TapPad row.",
            ));
        }
        let mut packet = make_packet(published, expires, &self.process.game_path)?.to_vec();
        packet[16..20].copy_from_slice(b"DSFR");
        packet[20..24].copy_from_slice(&(cells.len() as u32).to_le_bytes());
        packet[24..28].copy_from_slice(&first.width.to_le_bytes());
        packet[28..32].copy_from_slice(&first.height.to_le_bytes());
        packet[32..40].copy_from_slice(&first.top.to_le_bytes());
        packet[40..48].copy_from_slice(&first.bottom.to_le_bytes());
        for cell in cells {
            packet.extend_from_slice(&cell.left.to_le_bytes());
            packet.extend_from_slice(&cell.right.to_le_bytes());
        }
        let remaining = expires
            .duration_since(SystemTime::now())
            .map_err(io::Error::other)?;
        self.run_packet(&packet, remaining.min(Duration::from_secs(8)) + POST_TIME)
    }

    fn run_packet(&self, packet: &[u8], timeout: Duration) -> io::Result<()> {
        let directory = tempfile::Builder::new()
            .prefix(".dsf-input-")
            .tempdir_in(self.compatibility_data())?;
        let pipe = directory.path().join("input");
        let mut channel = open_fifo(&pipe)?;
        write_packet(&mut channel, packet)?;
        let mut helper = self.spawn_helper(&pipe)?;
        let status = wait_with_timeout(&mut helper.0, timeout)?;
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

    pub(crate) fn post_key(
        &self,
        key: TouchKey,
        started: SystemTime,
        expires: SystemTime,
    ) -> io::Result<()> {
        self.channel()?.send_key(key, started, expires)
    }

    fn channel(&self) -> io::Result<PostChannel<'_>> {
        self.check_server()?;
        let directory = tempfile::Builder::new()
            .prefix(".dsf-input-")
            .tempdir_in(self.compatibility_data())?;
        let pipe = directory.path().join("input");
        let requests = open_fifo(&pipe)?;
        let replies = open_fifo(&pipe.with_extension("ack"))?;
        let helper = self.spawn_helper(&pipe)?;
        Ok(PostChannel {
            owner: self,
            requests,
            replies,
            _helper: ChannelHelper(helper),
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

struct PostChannel<'a> {
    owner: &'a WinePost,
    requests: File,
    replies: File,
    // Fields drop in order. Close both FIFOs before waiting for the helper.
    _helper: ChannelHelper,
    _directory: tempfile::TempDir,
}

impl PostChannel<'_> {
    fn send_key(
        &mut self,
        key: TouchKey,
        started: SystemTime,
        expires: SystemTime,
    ) -> io::Result<()> {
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
        self.send(started, expires, &[KEYBOARD_TAG, kind, value])
    }

    fn send_pointer(&mut self, event: PointerEvent) -> io::Result<()> {
        let kind = match event.action {
            PointerAction::Move => 0,
            PointerAction::Click(PointerButton::Left) => 1,
            PointerAction::Click(PointerButton::Right) => 2,
        };
        self.send(
            event.started,
            event.started + POST_TIME,
            &[
                POINTER_TAG,
                kind,
                event.position.x.into(),
                event.position.y.into(),
            ],
        )
    }

    fn send(&mut self, started: SystemTime, expires: SystemTime, words: &[u32]) -> io::Result<()> {
        self.owner.check_server()?;
        let mut packet = make_packet(started, expires, &self.owner.process.game_path)?;
        for (bytes, word) in packet[16..PATH_OFFSET].chunks_exact_mut(4).zip(words) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        write_packet(&mut self.requests, &packet)?;
        wait_for_ack(&mut self.replies, expires)
    }
}

fn wait_for_ack(replies: &mut File, expires: SystemTime) -> io::Result<()> {
    let timed_out = || {
        io::Error::new(
            io::ErrorKind::TimedOut,
            "The WoW input helper did not respond in time.",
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
                    Err(io::Error::other("The WoW input target was not available."))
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

fn write_packet(channel: &mut File, packet: &[u8]) -> io::Result<()> {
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

struct ChannelHelper(Helper);

impl Drop for ChannelHelper {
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

    const ACK_HELPER: &str = r#"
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

    struct Fixture {
        scratch: tempfile::TempDir,
        post: WinePost,
        capture: PathBuf,
        windows: String,
        _listener: UnixListener,
    }

    fn fixture() -> Fixture {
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
        let listener = UnixListener::bind(&socket).unwrap();
        let helper = root.join("post-fixture.sh");
        fs::write(&helper, ACK_HELPER).unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        let capture = root.join("packets");
        let post = WinePost {
            process,
            prefix,
            uid,
            runner: "/bin/sh".into(),
            args: vec![helper.into_os_string()],
            env: vec![("CAPTURE".into(), Some(capture.clone().into_os_string()))],
            runtime_dir: Some(root.to_owned()),
        };
        Fixture {
            scratch,
            post,
            capture,
            windows,
            _listener: listener,
        }
    }

    #[test]
    fn one_helper_receives_the_entire_row_in_order() {
        let f = fixture();
        let helper = f.scratch.path().join("post-fixture.sh");
        fs::write(
            helper,
            r#"
set -eu
pipe=$(printf '%s' "${1#Z:}" | tr '\134' '/')
dd if="$pipe" bs=4096 count=1 status=none >> "$CAPTURE"
"#,
        )
        .unwrap();
        let a = TouchAim {
            width: 1280,
            height: 720,
            left: 760.,
            right: 766.,
            top: 18.,
            bottom: 20.,
        };
        let b = TouchAim {
            left: 766.,
            right: 772.,
            ..a
        };
        let now = SystemTime::now();
        assert!(
            f.post
                .post_sequence(&[a, TouchAim { top: 20., ..b }], now, now + POST_TIME)
                .is_err()
        );
        assert!(!f.capture.exists());
        f.post
            .post_sequence(&[a, b, a], now, now + POST_TIME)
            .unwrap();
        let packet = fs::read(f.capture).unwrap();
        assert_eq!(packet.len(), 2104 + 3 * 16);
        assert_eq!(&packet[16..20], b"DSFR");
        assert_eq!(&packet[20..24], &3u32.to_le_bytes());
        assert_eq!(&packet[32..40], &18f64.to_le_bytes());
        for (cell, aim) in packet[2104..].chunks_exact(16).zip([a, b, a]) {
            assert_eq!(cell[..8], aim.left.to_le_bytes());
            assert_eq!(cell[8..], aim.right.to_le_bytes());
        }
    }

    #[test]
    fn keyboard_worker_posts_ordered_keys_to_one_helper_and_reaps_it() {
        let Fixture {
            scratch,
            post,
            capture,
            windows,
            _listener,
        } = fixture();
        let root = scratch.path();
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
        run_keyboard(pending, &AtomicBool::new(false), || Ok(post)).unwrap();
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

        let proc = root.join("42");
        let game = root.join("_forever_/Wow-ARM64.exe");
        fs::write(proc.join("environ"), "WINEPREFIX=/tmp\0").unwrap();
        assert!(verify_process(proc, &game, &root.join("pfx"), unsafe { libc::getuid() }).is_err());
    }

    #[test]
    fn trackpad_posts_clicks_and_latest_adjacent_movements_in_order() {
        use PointerAction::{Click, Move};
        use PointerButton::{Left, Right};

        let fixture = fixture();
        let queue = PointerQueue::new();
        for (x, y, action) in [
            (11, 16, Move),
            (14, 19, Move),
            (14, 19, Click(Left)),
            (24, 29, Move),
            (33, 34, Move),
            (33, 34, Click(Right)),
            (47, 49, Move),
        ] {
            queue.send(PointerPosition { x, y }, action).unwrap();
        }
        let mut channel = fixture.post.channel().unwrap();
        let expected = [
            [0, 14, 19],
            [1, 14, 19],
            [0, 33, 34],
            [2, 33, 34],
            [0, 47, 49],
        ];
        assert_eq!(
            queue.events.lock().unwrap().as_ref().unwrap().len(),
            expected.len()
        );
        for _ in expected {
            channel.send_pointer(queue.receive().unwrap()).unwrap();
        }
        drop(channel);
        let packets = fs::read(&fixture.capture).unwrap();
        assert_eq!(packets.len(), expected.len() * PACKET_SIZE);
        for (packet, [kind, x, y]) in packets.chunks_exact(PACKET_SIZE).zip(expected) {
            for (word, field) in [POINTER_TAG, kind, x, y]
                .into_iter()
                .zip(packet[16..32].chunks_exact(4))
            {
                assert_eq!(field, word.to_le_bytes());
            }
        }
        assert_eq!(
            fs::read_to_string(fixture.capture.with_extension("closed")).unwrap(),
            "closed\n"
        );
    }
}

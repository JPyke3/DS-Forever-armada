use std::{
    env,
    ffi::{CString, OsString},
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Write},
    mem,
    os::{
        fd::{AsRawFd, FromRawFd, RawFd},
        unix::{
            fs::{MetadataExt, OpenOptionsExt},
            process::CommandExt,
        },
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use super::{Game, GameProcess, LaunchPreferences, Runtime, spawn_proton};

const FILE_NAME: &str = "login.txt";
const LIFETIME: Duration = Duration::from_secs(300);
const ACCESS_GRACE: Duration = Duration::from_secs(20);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(2);
const CONFLICT: &str =
    "A login.txt already exists. Resolve the conflict before launching, then sign in manually.";
const CHECK: &str = "Could not check the game directory for login.txt.";
const PRIVATE: &str = "Could not verify a private temporary login file. Use manual sign-in.";
const START: &str = "Could not start temporary login cleanup. Use manual sign-in.";
const WRITE: &str = "Could not write the temporary login file. Use manual sign-in.";
const EXPIRED: &str = "The temporary login expired before launch. Use manual sign-in.";

#[derive(serde::Deserialize, serde::Serialize)]
pub struct LoginCredentials {
    pub email: String,
    pub password: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
}

impl std::fmt::Debug for LoginCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginCredentials").finish_non_exhaustive()
    }
}

#[must_use = "keep the temporary login alive while the game runs"]
pub struct LoginFile {
    directory: File,
    file: File,
    guardian: Option<Child>,
    deadline: Duration,
    used: bool,
}

fn field<'a>(value: &'a str, name: &str) -> Result<&'a str, String> {
    if value.is_empty() || value.contains(['\r', '\n', '\0']) {
        return Err(format!(
            "{name} must be nonempty text without line breaks or NUL characters."
        ));
    }
    Ok(value)
}

impl LoginCredentials {
    pub(crate) fn validate(&self) -> Result<(), String> {
        let email = field(&self.email, "Email")?.trim();
        if email.is_empty() {
            return Err("Email must not be blank.".into());
        }
        field(&self.password, "Password")?;
        if self.account.is_some() {
            return Err(
                "Leave the game account field empty and choose the account in the game.".into(),
            );
        }
        Ok(())
    }
}

fn descriptor_path(fd: RawFd) -> PathBuf {
    Path::new("/proc/self/fd").join(fd.to_string())
}

fn login_path(directory: &File) -> PathBuf {
    descriptor_path(directory.as_raw_fd()).join(FILE_NAME)
}

fn open_directory(game: &Game) -> Result<File, String> {
    let directory = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(game.flavor())
        .map_err(|_| CHECK)?;
    check_executable(game, &directory)?;
    Ok(directory)
}

fn check_executable(game: &Game, directory: &File) -> Result<(), String> {
    let opened_flavor = descriptor_path(directory.as_raw_fd())
        .read_link()
        .map_err(|_| CHECK)?;
    if opened_flavor != game.flavor() {
        return Err("The selected game folder changed. Choose the folder again.".into());
    }
    let executable =
        descriptor_path(directory.as_raw_fd()).join(game.executable.file_name().ok_or(CHECK)?);
    if !executable.symlink_metadata().map_err(|_| CHECK)?.is_file() {
        return Err(
            "Select the actual game executable rather than a symlink or other special file.".into(),
        );
    }
    Ok(())
}

fn check_conflict(directory: &File, staged: bool) -> Result<(), String> {
    let entries = descriptor_path(directory.as_raw_fd())
        .read_dir()
        .map_err(|_| CHECK)?;
    for entry in entries {
        let name = entry.map_err(|_| CHECK)?.file_name();
        if name.eq_ignore_ascii_case(FILE_NAME) && !(staged && name == FILE_NAME) {
            return Err(CONFLICT.into());
        }
    }
    Ok(())
}

pub fn check_manual_login(game: &Game) -> Result<(), String> {
    check_conflict(&open_directory(game)?, false)
}

fn same_inode(left: &Metadata, right: &Metadata) -> bool {
    left.dev() == right.dev() && left.ino() == right.ino()
}

fn private_directory(directory: &File) -> io::Result<bool> {
    let data = directory.metadata()?;
    Ok(data.is_dir() && data.uid() == unsafe { libc::geteuid() } && data.mode() & 0o022 == 0)
}

fn private_login(directory: &File, file: &File) -> io::Result<bool> {
    let held = file.metadata()?;
    let named = login_path(directory).symlink_metadata()?;
    Ok(held.is_file()
        && held.mode() & 0o7777 == 0o600
        && held.uid() == unsafe { libc::geteuid() }
        && held.nlink() == 1
        && same_inode(&named, &held))
}

fn clean_up(directory: &File, file: &File) -> io::Result<()> {
    let name = login_path(directory);
    let held = file.metadata()?;
    let truncate = file.set_len(0);
    // Linux has no conditional unlink. Restrict these operations to the held
    // directory and recheck the name immediately before removing it.
    let unlink = match name.symlink_metadata() {
        Ok(named) if same_inode(&held, &named) => fs::remove_file(name),
        Ok(_) => Ok(()),
        Err(error) => Err(error),
    };
    match unlink {
        Err(error) if error.kind() == io::ErrorKind::NotFound => truncate,
        result => truncate.and(result),
    }
}

pub fn stage_login(game: &Game, credentials: &LoginCredentials) -> Result<LoginFile, String> {
    credentials.validate()?;
    let email = credentials.email.trim();
    let password = &credentials.password;
    let directory = open_directory(game)?;
    check_conflict(&directory, false)?;
    if !private_directory(&directory).map_err(|_| CHECK)? {
        return Err("Automatic sign-in needs a game directory owned by you and writable only by you. Use manual sign-in.".into());
    }
    let deadline = monotonic().map_err(|_| START)? + LIFETIME;
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(login_path(&directory))
        .map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                CONFLICT
            } else {
                WRITE
            }
        })?;
    let mut staged = LoginFile {
        directory,
        file,
        guardian: None,
        deadline,
        used: false,
    };
    staged.start_guardian()?;
    staged.verify()?;
    check_executable(game, &staged.directory)?;
    for line in [email, password] {
        if monotonic().map_err(|_| EXPIRED)? >= deadline {
            return Err(EXPIRED.into());
        }
        staged
            .file
            .write_all(line.as_bytes())
            .and_then(|()| staged.file.write_all(b"\n"))
            .map_err(|_| WRITE)?;
    }
    staged.verify()?;
    Ok(staged)
}

impl LoginFile {
    pub fn spawn_game(
        &mut self,
        runtime: &Runtime,
        game: &Game,
        prefix: &Path,
        log: &Path,
        preferences: LaunchPreferences,
        pad: Option<&crate::platform::pad_link::Session>,
    ) -> Result<GameProcess, String> {
        if self.used {
            return Err("This temporary login has already been used.".into());
        }
        self.verify()?;
        let selected = game.flavor().metadata().map_err(|_| CHECK)?;
        if !same_inode(&selected, &self.directory.metadata().map_err(|_| CHECK)?) {
            return Err(PRIVATE.into());
        }
        check_executable(game, &self.directory)?;
        self.used = true;
        spawn_proton(runtime, game, prefix, log, preferences, pad, None)
    }

    fn verify(&mut self) -> Result<(), String> {
        if monotonic().map_err(|_| EXPIRED)? >= self.deadline
            || !matches!(self.guardian.as_mut().ok_or(START)?.try_wait(), Ok(None))
        {
            return Err(EXPIRED.into());
        }
        check_conflict(&self.directory, true)?;
        if !private_directory(&self.directory).unwrap_or(false)
            || !private_login(&self.directory, &self.file).unwrap_or(false)
        {
            return Err(PRIVATE.into());
        }
        Ok(())
    }

    fn start_guardian(&mut self) -> Result<(), String> {
        let dir_fd = self.directory.as_raw_fd();
        let file_fd = self.file.as_raw_fd();
        let program = env::current_exe().map_err(|_| START)?;
        let mut command = Command::new(program);
        command
            .arg("--login-guardian")
            .arg(dir_fd.to_string())
            .arg(file_fd.to_string())
            .arg(self.deadline.as_millis().to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .env_clear();
        // Only async-signal-safe syscalls run between fork and exec.
        unsafe {
            command.pre_exec(move || {
                if libc::setsid() < 0
                    || libc::fcntl(dir_fd, libc::F_SETFD, 0) < 0
                    || libc::fcntl(file_fd, libc::F_SETFD, 0) < 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        self.guardian = Some(command.spawn().map_err(|_| START)?);
        let mut ready = self
            .guardian
            .as_mut()
            .and_then(|child| child.stdout.take())
            .ok_or(START)?;
        let mut signal = [0];
        let until = (monotonic().map_err(|_| START)? + STARTUP_TIMEOUT).min(self.deadline);
        if !poll(&mut [poll_read(ready.as_raw_fd())], until).unwrap_or(false)
            || ready.read_exact(&mut signal).is_err()
            || signal != *b"R"
        {
            return Err(START.into());
        }
        Ok(())
    }
}

impl Drop for LoginFile {
    fn drop(&mut self) {
        if let Some(mut child) = self.guardian.take() {
            drop(child.stdin.take());
            let until = Instant::now() + Duration::from_secs(1);
            loop {
                match child.try_wait() {
                    Ok(Some(status)) if status.success() => return,
                    Ok(None) if Instant::now() < until => thread::sleep(Duration::from_millis(10)),
                    Ok(Some(_)) => break,
                    _ => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break;
                    }
                }
            }
        }
        if clean_up(&self.directory, &self.file).is_err() {
            let _ = writeln!(
                io::stderr(),
                "Could not clean up the temporary login file. Check for login.txt before launching again."
            );
        }
    }
}

fn monotonic() -> io::Result<Duration> {
    let mut now = mem::MaybeUninit::uninit();
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, now.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let now = unsafe { now.assume_init() };
    Ok(Duration::new(now.tv_sec as u64, now.tv_nsec as u32))
}

fn poll_read(fd: RawFd) -> libc::pollfd {
    libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    }
}

fn poll(fds: &mut [libc::pollfd], deadline: Duration) -> io::Result<bool> {
    loop {
        let remaining = deadline.saturating_sub(monotonic()?);
        if remaining.is_zero() {
            return Ok(false);
        }
        let timeout = remaining
            .as_nanos()
            .div_ceil(1_000_000)
            .min(i32::MAX as u128) as i32;
        let result = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
        if result >= 0 {
            return Ok(result > 0);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

fn watch_access(file: &File) -> io::Result<File> {
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let watch = unsafe { File::from_raw_fd(fd) };
    let path = CString::new(format!("/proc/self/fd/{}", file.as_raw_fd())).unwrap();
    if unsafe { libc::inotify_add_watch(fd, path.as_ptr(), libc::IN_ACCESS | libc::IN_ONESHOT) } < 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(watch)
}

fn guard(file: &File, mut deadline: Duration) -> io::Result<()> {
    let mut watcher = watch_access(file)?;
    let mut fds = [
        poll_read(libc::STDIN_FILENO),
        poll_read(watcher.as_raw_fd()),
    ];
    if monotonic()? >= deadline {
        return Err(io::Error::other("expired before cleanup became ready"));
    }
    io::stdout().write_all(b"R")?;
    io::stdout().flush()?;
    while poll(&mut fds, deadline)? {
        if fds[0].revents != 0 {
            return Ok(());
        }
        if fds[1].revents != 0 {
            let mut buffer = [0; 256];
            let count = watcher.read(&mut buffer)?;
            // File watches have no filename, so events are fixed at 16 bytes.
            if buffer[..count]
                .chunks_exact(mem::size_of::<libc::inotify_event>())
                .any(|event| {
                    u32::from_ne_bytes(event[4..8].try_into().unwrap()) & libc::IN_ACCESS != 0
                })
            {
                deadline = deadline.min(monotonic()? + ACCESS_GRACE);
            } else {
                return Err(io::Error::other("temporary login watch ended unexpectedly"));
            }
            fds[1].fd = -1;
        }
    }
    Ok(())
}

pub fn login_guardian(args: impl IntoIterator<Item = OsString>) -> i32 {
    let mut args = args.into_iter();
    let parse = |value: Option<OsString>| -> Option<u64> { value?.to_str()?.parse().ok() };
    let Some((dir_fd, file_fd)) = parse(args.next())
        .and_then(|fd| RawFd::try_from(fd).ok())
        .zip(parse(args.next()).and_then(|fd| RawFd::try_from(fd).ok()))
    else {
        return 1;
    };
    let Some(deadline) = parse(args.next()).map(Duration::from_millis) else {
        return 1;
    };
    if dir_fd < 3
        || file_fd < 3
        || dir_fd == file_fd
        || args.next().is_some()
        || unsafe { libc::fcntl(dir_fd, libc::F_GETFD) } < 0
        || unsafe { libc::fcntl(file_fd, libc::F_GETFD) } < 0
    {
        return 1;
    }
    let directory = unsafe { File::from_raw_fd(dir_fd) };
    let file = unsafe { File::from_raw_fd(file_fd) };
    if !private_directory(&directory).unwrap_or(false)
        || !private_login(&directory, &file).unwrap_or(false)
    {
        return 1;
    }
    let result = guard(&file, deadline);
    i32::from(clean_up(&directory, &file).and(result).is_err())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn cleanup_truncates_held_inode_and_leaves_replacement_intact() {
        let fixture = super::super::tests::Fixture::new();
        let game = fixture.game();
        let directory = open_directory(&game).unwrap();
        let path = login_path(&directory);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .unwrap();
        file.write_all(b"test credential fixture").unwrap();
        let alias = game.flavor().join("original");
        fs::rename(&path, &alias).unwrap();
        let target = game.flavor().join("keep");
        fs::write(&target, b"replacement target").unwrap();
        symlink(&target, &path).unwrap();

        assert!(!private_login(&directory, &file).unwrap());
        clean_up(&directory, &file).unwrap();
        assert_eq!(path.read_link().unwrap(), target);
        assert_eq!(fs::read(target).unwrap(), b"replacement target");
        assert_eq!(alias.metadata().unwrap().len(), 0);
    }
}

use std::{
    ffi::OsStr,
    io,
    os::{
        fd::{FromRawFd, OwnedFd},
        unix::{ffi::OsStrExt, net::UnixDatagram, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use iced::{Element, Size, Subscription, Task, event, time, window};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{Checks, Message, WINDOW_SIZE, view};
use crate::{
    appearance::{Appearance, Presentation},
    loading::LoadingScene,
    platform, skin,
};

pub(crate) const LOWER_STATUS_ARG: &str = "--lower-launcher-status";
const PACKET_SIZE: usize = 32 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(super) enum SignIn {
    InGame,
    Saved,
    Once,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(super) enum Shortcut {
    Play,
    PlayAnyway,
    BattleNet,
    ChooseFolder,
    Retry,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(super) enum Context {
    Checks,
    Folder,
    FolderEntry,
    BattleNet { busy: bool },
    Ready,
    Opening,
    Failed,
    UpdateRequired,
    UpdateCheckFailed,
}

impl Context {
    pub(super) fn shortcuts(self) -> &'static [Shortcut] {
        match self {
            Self::Ready => &[Shortcut::Play, Shortcut::BattleNet],
            Self::Folder => &[Shortcut::ChooseFolder],
            Self::Failed => &[Shortcut::Retry],
            Self::UpdateCheckFailed => &[Shortcut::Retry, Shortcut::PlayAnyway],
            _ => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(super) struct Status {
    pub(super) context: Context,
    pub(super) sign_in: Option<SignIn>,
    pub(super) epoch: u64,
}

impl Status {
    pub(super) fn accepts(self, press: Press) -> bool {
        self.epoch == press.epoch && self.context.shortcuts().contains(&press.shortcut)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(super) struct Press {
    pub(super) epoch: u64,
    pub(super) shortcut: Shortcut,
}

#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub(super) struct Snapshot {
    pub(super) status: Status,
    pub(super) checks: Checks,
    pub(super) art: Option<Vec<u8>>,
}

#[derive(Deserialize, PartialEq, Serialize)]
enum Display {
    Show(Snapshot),
    Hide,
}

#[derive(Deserialize, Serialize)]
enum Reply {
    Opened,
    Shortcut(Press),
}

fn send(socket: &UnixDatagram, value: &impl Serialize) -> io::Result<bool> {
    let packet = serde_json::to_vec(value)?;
    if packet.len() > PACKET_SIZE {
        return Err(io::Error::other("Launcher status packet is too large"));
    }
    match socket.send(&packet) {
        Ok(size) if size == packet.len() => Ok(true),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::WriteZero,
            "Incomplete status packet",
        )),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(false),
        Err(error) => Err(error),
    }
}

fn receive<T: DeserializeOwned>(socket: &UnixDatagram) -> io::Result<Option<T>> {
    let mut buffer = [0; PACKET_SIZE];
    match socket.recv(&mut buffer) {
        Ok(size) => Ok(Some(serde_json::from_slice(&buffer[..size])?)),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
        Err(error) => Err(error),
    }
}

// The process stays alive with its window closed while the companion owns the display.
// Its systemd restore service can then wait for the launcher to finish with the display.
pub(super) struct LowerWindow {
    child: Child,
    socket: UnixDatagram,
    sent: Option<Display>,
    started: Instant,
    ready: bool,
}

impl LowerWindow {
    pub(super) fn open(display: &Path) -> Option<Self> {
        Self::spawn(display)
            .inspect_err(|error| eprintln!("Could not start lower-screen status: {error}"))
            .ok()
    }

    fn spawn(display: &Path) -> io::Result<Self> {
        let (socket, peer) = UnixDatagram::pair()?;
        socket.set_nonblocking(true)?;
        peer.set_nonblocking(true)?;
        let mut command = Command::new(std::env::current_exe()?);
        command
            .arg(LOWER_STATUS_ARG)
            .env_remove("DISPLAY")
            .stdin(Stdio::from(OwnedFd::from(peer)));
        platform::bottom_environment(&mut command, display);
        let parent = std::process::id() as libc::pid_t;
        // Steam can kill the launcher without running its destructors.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                if libc::getppid() != parent {
                    return Err(io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }
        Ok(Self {
            child: command.spawn()?,
            socket,
            sent: None,
            started: Instant::now(),
            ready: false,
        })
    }

    pub(super) fn ready(&self) -> bool {
        self.ready
    }

    pub(super) fn poll(&mut self) -> io::Result<Vec<Press>> {
        if let Some(status) = self.child.try_wait()? {
            return Err(io::Error::other(format!("Status window exited ({status})")));
        }
        let mut presses = Vec::new();
        while let Some(reply) = receive(&self.socket)? {
            match reply {
                Reply::Opened => self.ready = true,
                Reply::Shortcut(press) => presses.push(press),
            }
        }
        if !self.ready && self.started.elapsed() > Duration::from_secs(30) {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Status window did not open",
            ));
        }
        Ok(presses)
    }

    pub(super) fn publish(&mut self, snapshot: Option<Snapshot>) -> io::Result<()> {
        let display = snapshot.map_or(Display::Hide, Display::Show);
        if self.sent.as_ref() != Some(&display) && send(&self.socket, &display)? {
            self.sent = Some(display);
        }
        Ok(())
    }
}

impl Drop for LowerWindow {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

struct Surface {
    socket: UnixDatagram,
    appearance: Presentation,
    scene: LoadingScene,
    size: Size,
    window: Option<window::Id>,
    snapshot: Option<Snapshot>,
}

impl Surface {
    fn update(&mut self, message: Message) -> Task<Message> {
        let result = match message {
            Message::Tick => self.tick(),
            Message::WindowOpened(id) => {
                return platform::gamescope_bottom_window(id)
                    .map(move |placed| Message::LowerPlaced(id, placed));
            }
            Message::LowerPlaced(id, true) => send(&self.socket, &Reply::Opened)
                .map(|_| window::change_mode(id, window::Mode::Fullscreen)),
            Message::LowerPlaced(_, false) => {
                eprintln!("The lower-screen status window needs a Wayland surface.");
                return iced::exit();
            }
            Message::WindowResized(_, size) => {
                self.size = size;
                return Task::none();
            }
            Message::CloseRequested(id) if self.window == Some(id) => return iced::exit(),
            Message::Shortcut(press) => {
                send(&self.socket, &Reply::Shortcut(press)).map(|_| Task::none())
            }
            Message::Animate => {
                self.scene.advance();
                return Task::none();
            }
            _ => return Task::none(),
        };
        result.unwrap_or_else(|error| {
            eprintln!("Lost the lower-screen status connection: {error}");
            iced::exit()
        })
    }

    fn tick(&mut self) -> io::Result<Task<Message>> {
        let mut latest = None;
        while let Some(display) = receive(&self.socket)? {
            latest = Some(display);
        }
        let Some(display) = latest else {
            return Ok(Task::none());
        };
        let mut task = Task::none();
        match display {
            Display::Show(snapshot) => {
                if self
                    .snapshot
                    .as_ref()
                    .and_then(|previous| previous.art.as_ref())
                    != snapshot.art.as_ref()
                {
                    let pack = snapshot
                        .art
                        .as_deref()
                        .map(OsStr::from_bytes)
                        .map(Path::new);
                    self.scene.set_art(pack);
                    task = skin::load_fonts(pack);
                }
                self.snapshot = Some(snapshot);
                if self.window.is_none() {
                    let (id, open) = window::open(window::Settings {
                        size: self.size,
                        icon: Some(skin::WINDOW_ICON.clone()),
                        decorations: false,
                        exit_on_close_request: false,
                        platform_specific: window::settings::PlatformSpecific {
                            application_id: skin::APP_ID.into(),
                            ..Default::default()
                        },
                        ..window::Settings::default()
                    });
                    self.window = Some(id);
                    task = task.chain(open.map(Message::WindowOpened));
                }
            }
            Display::Hide => {
                if let Some(id) = self.window.take() {
                    task = window::close(id);
                }
            }
        }
        Ok(task)
    }

    fn view(&self, _: window::Id) -> Element<'_, Message> {
        if let Some(snapshot) = &self.snapshot {
            view::lower(
                &self.scene,
                &self.appearance,
                self.size,
                &snapshot.checks,
                snapshot.status,
            )
        } else {
            self.scene
                .view(crate::loading::Screen::Bottom, self.appearance.art_light)
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        let frames = if self.window.is_some() {
            self.scene.frames().map(|_| Message::Animate)
        } else {
            Subscription::none()
        };
        Subscription::batch([
            frames,
            time::every(Duration::from_millis(90)).map(|_| Message::Tick),
            event::listen_with(|event, _, id| match event {
                iced::Event::Window(window::Event::CloseRequested) => {
                    Some(Message::CloseRequested(id))
                }
                iced::Event::Window(window::Event::Resized(size)) => {
                    Some(Message::WindowResized(id, size))
                }
                _ => None,
            }),
        ])
    }
}

pub(crate) fn run_lower_status(assets: PathBuf) -> Result<(), String> {
    // The parent uses stdin to pass one socket, and this process is its sole owner.
    let fd = libc::STDIN_FILENO;
    if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } == -1 {
        return Err(io::Error::last_os_error().to_string());
    }
    let socket = UnixDatagram::from(unsafe { OwnedFd::from_raw_fd(fd) });
    socket.peer_addr().map_err(|error| error.to_string())?;
    platform::require_bottom_display().map_err(|error| error.to_string())?;
    let size = platform::wayland_output_size().unwrap_or(WINDOW_SIZE);
    platform::pause_bottom_shell().map_err(|error| error.to_string())?;
    iced::daemon(
        crate::localization::tr("Respec status"),
        Surface::update,
        Surface::view,
    )
    .theme(|surface: &Surface, _| surface.appearance.theme.clone())
    .subscription(Surface::subscription)
    .run_with(move || {
        (
            Surface {
                socket,
                appearance: Appearance::read().presentation(),
                scene: LoadingScene::new(&assets),
                size,
                window: None,
                snapshot: None,
            },
            skin::load_fonts::<Message>(None),
        )
    })
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_packets_only_apply_to_the_screen_that_offered_them() {
        let (upper, lower) = UnixDatagram::pair().unwrap();
        upper.set_nonblocking(true).unwrap();
        assert!(receive::<Reply>(&upper).unwrap().is_none());

        let ready = Status {
            epoch: 11,
            context: Context::Ready,
            sign_in: Some(SignIn::InGame),
        };
        let play = Press {
            epoch: ready.epoch,
            shortcut: Shortcut::Play,
        };
        assert!(send(&lower, &Reply::Shortcut(play)).unwrap());
        let Some(Reply::Shortcut(press)) = receive(&upper).unwrap() else {
            panic!("expected a Play shortcut");
        };

        assert!(ready.accepts(press));
        let overlay = Status {
            context: Context::BattleNet { busy: false },
            ..ready
        };
        assert!(!overlay.accepts(press));
        let later_ready = Status { epoch: 13, ..ready };
        assert!(!later_ready.accepts(press));

        let check_failed = Status {
            context: Context::UpdateCheckFailed,
            ..ready
        };
        let play_anyway = Press {
            shortcut: Shortcut::PlayAnyway,
            ..play
        };
        assert!(check_failed.accepts(play_anyway));
        assert!(!check_failed.accepts(play));
        assert!(!ready.accepts(play_anyway));
        assert!(
            !Status {
                context: Context::UpdateRequired,
                ..check_failed
            }
            .accepts(play_anyway)
        );
    }
}

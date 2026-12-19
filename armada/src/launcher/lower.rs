use std::{
    io,
    os::{
        fd::{FromRawFd, OwnedFd},
        unix::{net::UnixDatagram, process::CommandExt},
    },
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use super::{Message, WINDOW_SIZE};
use crate::{platform, skin};
use iced::{Element, Size, Subscription, Task, event, time, window};

pub(crate) const LOWER_STATUS_ARG: &str = "--lower-launcher-status";

fn receive(socket: &UnixDatagram) -> io::Result<Option<bool>> {
    let mut byte = [0];
    match socket.recv(&mut byte) {
        Ok(1) => Ok(Some(byte[0] != 0)),
        Ok(_) => Err(io::Error::other("Empty lower-screen message")),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
        Err(error) => Err(error),
    }
}

// The process stays alive with its window closed while the companion owns the display.
// Its systemd restore service can then wait for the launcher to finish with the display.
pub(super) struct LowerWindow {
    child: Child,
    socket: UnixDatagram,
    visible: bool,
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
            visible: false,
            started: Instant::now(),
            ready: false,
        })
    }

    pub(super) fn ready(&self) -> bool {
        self.ready
    }

    pub(super) fn poll(&mut self) -> io::Result<()> {
        if let Some(status) = self.child.try_wait()? {
            return Err(io::Error::other(format!("Status window exited ({status})")));
        }
        while let Some(opened) = receive(&self.socket)? {
            self.ready = opened;
        }
        if !self.ready && self.started.elapsed() > Duration::from_secs(30) {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Status window did not open",
            ));
        }
        Ok(())
    }

    pub(super) fn set_visible(&mut self, visible: bool) -> io::Result<()> {
        if self.visible != visible {
            match self.socket.send(&[u8::from(visible)]) {
                Ok(_) => self.visible = visible,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => (),
                Err(error) => return Err(error),
            }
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
    size: Size,
    window: Option<window::Id>,
}

impl Surface {
    fn update(&mut self, message: Message) -> Task<Message> {
        let result = match message {
            Message::Tick => self.tick(),
            Message::WindowOpened(id) => {
                return platform::gamescope_bottom_window(id)
                    .map(move |placed| Message::LowerPlaced(id, placed));
            }
            Message::LowerPlaced(id, true) => self
                .socket
                .send(&[1])
                .map(|_| window::change_mode(id, window::Mode::Fullscreen)),
            Message::LowerPlaced(_, false) => {
                eprintln!("The lower-screen status window needs a Wayland surface.");
                return iced::exit();
            }
            Message::CloseRequested(id) if self.window == Some(id) => return iced::exit(),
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
        match (display, self.window) {
            (true, None) => {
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
                Ok(open.map(Message::WindowOpened))
            }
            (false, Some(id)) => {
                self.window = None;
                Ok(window::close(id))
            }
            _ => Ok(Task::none()),
        }
    }

    fn view(&self, _: window::Id) -> Element<'_, Message> {
        skin::idle_logo()
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            time::every(Duration::from_millis(90)).map(|_| Message::Tick),
            event::listen_with(|event, _, id| match event {
                iced::Event::Window(window::Event::CloseRequested) => {
                    Some(Message::CloseRequested(id))
                }
                _ => None,
            }),
        ])
    }
}

pub(crate) fn run_lower_status() -> Result<(), String> {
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
    .subscription(Surface::subscription)
    .run_with(move || {
        (
            Surface {
                socket,
                size,
                window: None,
            },
            Task::none(),
        )
    })
    .map_err(|error| error.to_string())
}

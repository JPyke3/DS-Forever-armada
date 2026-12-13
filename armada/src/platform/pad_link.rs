use evdev::InputEvent;
use iced::{
    Subscription,
    futures::{StreamExt, stream},
};
use std::{
    io,
    os::{
        fd::{AsFd, AsRawFd, OwnedFd},
        unix::net::UnixDatagram,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use super::gamepad::route::Route;

const ENDPOINT: &str = "DSF_PAD_SOCKET";
const KEEP_ALIVE: u32 = 0;
const TIMEOUT: Duration = Duration::from_secs(2);

/// The launcher keeps the same game-facing pad from Proton startup to exit.
pub(crate) struct Session {
    source: PathBuf,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Session {
    pub(crate) fn start() -> io::Result<(Self, UnixDatagram)> {
        let (route, source) = Route::open()?;
        let (host, peer) = UnixDatagram::pair()?;
        host.set_nonblocking(true)?;
        peer.set_nonblocking(true)?;
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let worker = thread::Builder::new()
            .name("steam-pad".into())
            .spawn(move || {
                if let Err(error) = forward(route, host, &signal) {
                    eprintln!("Controller routing stopped: {error}");
                }
            })?;
        Ok((
            Self {
                source,
                stop,
                worker: Some(worker),
            },
            peer,
        ))
    }

    pub(crate) fn game_command(&self, program: &Path) -> Command {
        // Wine enumerates the Steam pad through udev even when SDL ignores it.
        let mut command = Command::new("/usr/bin/bwrap");
        command
            .args(["--dev-bind", "/", "/", "--tmpfs"])
            .arg(&self.source)
            .arg("--")
            .arg(program)
            .env("SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD", "1")
            .env("SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT", "0x28de/0x11ff");
        command
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(crate) fn attach(command: &mut Command, socket: UnixDatagram) {
    command
        .env(ENDPOINT, "1")
        .stdin(Stdio::from(OwnedFd::from(socket)));
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Packet {
    pub turn: u32,
    pub event: InputEvent,
}

impl Packet {
    fn bytes(self) -> [u8; 12] {
        let mut bytes = [0; 12];
        bytes[..4].copy_from_slice(&self.turn.to_ne_bytes());
        bytes[4..6].copy_from_slice(&self.event.event_type().0.to_ne_bytes());
        bytes[6..8].copy_from_slice(&self.event.code().to_ne_bytes());
        bytes[8..].copy_from_slice(&self.event.value().to_ne_bytes());
        bytes
    }
    fn decode(bytes: [u8; 12]) -> Self {
        let turn = u32::from_ne_bytes(bytes[..4].try_into().unwrap());
        let kind = u16::from_ne_bytes(bytes[4..6].try_into().unwrap());
        let code = u16::from_ne_bytes(bytes[6..8].try_into().unwrap());
        let value = i32::from_ne_bytes(bytes[8..].try_into().unwrap());
        Self {
            turn,
            event: InputEvent::new(kind, code, value),
        }
    }
}

fn forward(mut route: Route, socket: UnixDatagram, stop: &AtomicBool) -> io::Result<()> {
    let mut turn = 1u32;
    let mut deadline = Instant::now();
    let mut reset = false;
    while !stop.load(Ordering::Relaxed) {
        if let Some(source) = route.source() {
            let mut fds = [source, socket.as_fd()].map(|fd| libc::pollfd {
                fd: fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            // Both descriptors stay open and fds is writable throughout poll.
            if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 100) } < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
        }
        if reset && socket.send(&[0; 12]).is_ok() {
            reset = false;
        }
        let mut ack = [0; 4];
        while let Ok(4) = socket.recv(&mut ack) {
            match u32::from_ne_bytes(ack) {
                KEEP_ALIVE => deadline = Instant::now() + TIMEOUT,
                release if release == turn && route.captured() => {
                    route.release();
                    turn = turn.wrapping_add(1).max(1);
                }
                _ => {}
            }
        }
        let ready = !reset && Instant::now() < deadline;
        let mut lost = !ready;
        route.poll(|event| {
            if !lost {
                lost = socket.send(&Packet { turn, event }.bytes()).is_err();
            }
        })?;
        if lost && route.captured() {
            route.release();
            turn = turn.wrapping_add(1).max(1);
            reset = socket.send(&[0; 12]).is_err();
        }
    }
    Ok(())
}

pub(crate) struct Link(Arc<UnixDatagram>);

impl Link {
    #[cfg(test)]
    pub(crate) fn pair() -> (Self, UnixDatagram) {
        let (app, host) = UnixDatagram::pair().unwrap();
        host.set_nonblocking(true).unwrap();
        (Self(Arc::new(app)), host)
    }

    pub(crate) fn inherited() -> Option<Self> {
        if std::env::var_os(ENDPOINT)?.as_encoded_bytes() != b"1" {
            return None;
        }
        let socket = UnixDatagram::from(io::stdin().as_fd().try_clone_to_owned().ok()?);
        socket.peer_addr().ok()?;
        socket.set_nonblocking(true).ok()?;
        eprintln!("Controller focus connected. Armada owns Start and Select.");
        Some(Self(Arc::new(socket)))
    }

    pub(crate) fn keep_alive(&self) -> bool {
        self.0.send(&KEEP_ALIVE.to_ne_bytes()).is_ok()
    }

    pub(crate) fn release(&self, turn: u32) {
        let _ = self.0.send(&turn.to_ne_bytes());
    }

    pub(crate) fn events(&self) -> Subscription<Packet> {
        let socket = self.0.clone();
        let events = stream::once(async move {
            socket
                .try_clone()
                .and_then(tokio::net::UnixDatagram::from_std)
                .ok()
        })
        .flat_map(|reader| {
            stream::unfold(reader, |reader| async move {
                let reader = reader?;
                let mut bytes = [0; 12];
                if reader.recv(&mut bytes).await.ok()? != bytes.len() {
                    return None;
                }
                Some((Packet::decode(bytes), Some(reader)))
            })
        });
        Subscription::run_with_id(std::any::TypeId::of::<Link>(), events)
    }
}

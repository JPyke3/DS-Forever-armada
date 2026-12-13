use evdev::{
    AbsInfo, AbsoluteAxisCode as Axis, AbsoluteAxisEvent, AttributeSet, AttributeSetRef, BusType,
    EventSummary, EventType, InputEvent, InputId, KeyCode as Key, KeyEvent, SynchronizationCode,
    UinputAbsSetup, raw_stream::RawDevice, uinput::VirtualDevice,
};
use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    fs::{self, OpenOptions},
    io,
    os::fd::{AsFd, BorrowedFd},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

const STEAM_PREFIX: &str = "Microsoft X-Box 360 pad ";
const STEAM_ID: (u16, u16) = (0x28de, 0x11ff);
pub(super) const MIRROR_NAME: &str = "Armada Xbox 360 Gamepad";

const MAX_READS: usize = 16;
const MAX_FRAME_EVENTS: usize = 256;

pub(crate) struct Route {
    active: Option<ActiveRoute>,
    release_error: Option<io::Error>,
}

impl Route {
    pub(crate) fn open() -> io::Result<(Self, PathBuf)> {
        let (sysfs, node) = steam_event_node(Path::new("/sys/devices/virtual/input"))?;
        let source = open_input(&Path::new("/dev/input").join(node))?;
        let id = source.input_id();
        if !source.name().is_some_and(steam_pad_name) || (id.vendor(), id.product()) != STEAM_ID {
            return Err(io::Error::other(
                "Steam controller changed during discovery",
            ));
        }
        Ok((Self::from_source(source)?, sysfs))
    }

    pub(crate) fn source(&self) -> Option<BorrowedFd<'_>> {
        self.active.as_ref().map(|route| route.source.as_fd())
    }

    fn from_source(source: RawDevice) -> io::Result<Self> {
        Ok(Self {
            active: Some(ActiveRoute::open(source)?),
            release_error: None,
        })
    }

    /// Reads available controller frames. A fatal I/O error closes both devices before returning.
    pub(crate) fn poll(&mut self, emit: impl FnMut(InputEvent)) -> io::Result<()> {
        if let Some(error) = self.release_error.take() {
            return Err(error);
        }
        let active = self.active.as_mut().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotConnected, "controller route closed")
        })?;
        let result = active.poll(emit);
        if result.is_err() {
            self.active = None;
        }
        result
    }

    /// Returns gameplay ownership after discarding controller input queued during capture.
    /// The caller clears any held companion actions when returning control.
    pub(crate) fn release(&mut self) {
        if let Some(active) = &mut self.active
            && active.routing.destination == Destination::Companion
        {
            active.routing.destination = Destination::Draining;
            if let Err(error) = active.poll(|_| {}) {
                self.active = None;
                self.release_error = Some(error);
            }
        }
    }

    pub(crate) fn captured(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.routing.destination == Destination::Companion)
    }
}

fn numbered_node(name: &OsStr, prefix: &[u8]) -> bool {
    name.as_encoded_bytes()
        .strip_prefix(prefix)
        .is_some_and(|suffix| !suffix.is_empty() && suffix.iter().all(u8::is_ascii_digit))
}

fn steam_pad_name(name: &str) -> bool {
    name.strip_prefix(STEAM_PREFIX)
        .is_some_and(|slot| matches!(slot, "0" | "1" | "2" | "3"))
}

fn steam_event_node(virtual_inputs: &Path) -> io::Result<(PathBuf, OsString)> {
    let mut slot = None;
    for entry in fs::read_dir(virtual_inputs)? {
        let entry = entry?;
        if !numbered_node(&entry.file_name(), b"input") {
            continue;
        }
        let path = entry.path();
        let matches_slot = (|| {
            Ok::<_, io::Error>(
                steam_pad_name(fs::read_to_string(path.join("name"))?.trim_end())
                    && fs::read_to_string(path.join("id/vendor"))?.trim_end() == "28de"
                    && fs::read_to_string(path.join("id/product"))?.trim_end() == "11ff",
            )
        })();
        match matches_slot {
            Ok(true) if slot.is_none() => slot = Some(path),
            Ok(true) => {
                return Err(io::Error::other(
                    "connect only one Steam gamepad for controller focus",
                ));
            }
            Ok(false) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }

    let slot = slot.ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "Steam virtual gamepad not found")
    })?;
    let mut node = None;
    for entry in fs::read_dir(&slot)? {
        let name = entry?.file_name();
        if numbered_node(&name, b"event") && node.replace(name).is_some() {
            return Err(io::Error::other(
                "multiple event nodes for Steam virtual slot 0",
            ));
        }
    }
    node.map(|node| (slot, node))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Steam slot 0 has no evdev node"))
}

fn open_input(path: &Path) -> io::Result<RawDevice> {
    RawDevice::from_fd(
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
            .open(path)?
            .into(),
    )
}

fn reserved(key: Key) -> bool {
    matches!(key, Key::BTN_START | Key::BTN_SELECT)
}

fn gamepad_key(key: Key) -> bool {
    (Key::BTN_SOUTH.0..=Key::BTN_THUMBR.0).contains(&key.0)
        || (Key::BTN_DPAD_UP.0..=Key::BTN_DPAD_RIGHT.0).contains(&key.0)
        || (Key::BTN_TRIGGER_HAPPY1.0..=Key::BTN_TRIGGER_HAPPY4.0).contains(&key.0)
}

fn mirror_keys(source: Option<&AttributeSetRef<Key>>) -> io::Result<&AttributeSetRef<Key>> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "expected Steam Xbox gamepad keys",
        )
    };
    let source = source.ok_or_else(invalid)?;
    if [
        Key::BTN_SOUTH,
        Key::BTN_EAST,
        Key::BTN_START,
        Key::BTN_SELECT,
    ]
    .into_iter()
    .any(|key| !source.contains(key))
        || source.iter().any(|key| !gamepad_key(key))
    {
        return Err(invalid());
    }
    // Wine indexes the Steam pad by key position. Removing the two reserved
    // capabilities turns the stick clicks into Back and Start.
    Ok(source)
}

struct ActiveRoute {
    mirror: VirtualDevice,
    source: RawDevice,
    routing: Routing,
    frame: Vec<InputEvent>,
    game: Vec<InputEvent>,
    companion: Vec<InputEvent>,
}

impl ActiveRoute {
    fn open(mut source: RawDevice) -> io::Result<Self> {
        let keys = mirror_keys(source.supported_keys())?;
        let mut mirror = VirtualDevice::builder()?
            .name(MIRROR_NAME)
            // Steam remaps other IDs as a second physical gamepad, creating a feedback loop.
            .input_id(InputId::new(BusType::BUS_USB, STEAM_ID.0, STEAM_ID.1, 1))
            .with_keys(keys)?;
        let mut axes = HashMap::new();
        for (code, info) in source.get_absinfo()? {
            let axis = AxisState::new(code, info)?;
            mirror = mirror.with_absolute_axis(&UinputAbsSetup::new(
                code,
                AbsInfo::new(
                    0,
                    info.minimum(),
                    info.maximum(),
                    0, // The source has already applied its kernel fuzz filter.
                    info.flat(),
                    info.resolution(),
                ),
            ))?;
            axes.insert(code, axis);
        }
        if [Axis::ABS_X, Axis::ABS_Y, Axis::ABS_RX, Axis::ABS_RY]
            .into_iter()
            .any(|axis| !axes.contains_key(&axis))
            || source.supported_relative_axes().is_some()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "expected Steam Xbox gamepad axes",
            ));
        }

        source.grab()?;
        let down = source.get_key_state()?;
        for (code, info) in source.get_absinfo()? {
            axes.get_mut(&code).unwrap().current = info.value();
        }
        let mut active = Self {
            mirror: mirror.build()?,
            source,
            routing: Routing {
                destination: Destination::Draining,
                down,
                blocked: AttributeSet::new(),
                axes,
            },
            frame: Vec::new(),
            game: Vec::new(),
            companion: Vec::new(),
        };
        active.poll(|_| {})?;
        Ok(active)
    }

    fn poll(&mut self, mut emit: impl FnMut(InputEvent)) -> io::Result<()> {
        for _ in 0..MAX_READS {
            let mut events = match self.source.fetch_events() {
                Ok(events) => events.peekable(),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if self.routing.destination == Destination::Draining && self.frame.is_empty() {
                        self.routing.block_held();
                        self.routing.destination = Destination::Game;
                    }
                    return Ok(());
                }
                Err(error) => return Err(error),
            };
            if events.peek().is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "controller disconnected",
                ));
            }
            for event in events {
                match event.destructure() {
                    EventSummary::Synchronization(_, SynchronizationCode::SYN_REPORT, _) => {
                        self.routing
                            .dispatch(&self.frame, &mut self.game, &mut self.companion);
                        self.frame.clear();
                        if !self.game.is_empty() {
                            self.mirror.emit(&self.game)?;
                            self.game.clear();
                        }
                        if !self.companion.is_empty() {
                            self.companion.drain(..).for_each(&mut emit);
                            emit(event);
                        }
                    }
                    EventSummary::Synchronization(_, SynchronizationCode::SYN_DROPPED, _) => {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "controller frame lost",
                        ));
                    }
                    _ if matches!(event.event_type(), EventType::KEY | EventType::ABSOLUTE) => {
                        if self.frame.len() == MAX_FRAME_EVENTS {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "oversized controller frame",
                            ));
                        }
                        self.frame.push(event);
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Destination {
    Game,
    Companion,
    Draining,
}

struct AxisState {
    flat: u32,
    current: i32,
    blocked: bool,
}

impl AxisState {
    fn new(code: Axis, info: AbsInfo) -> io::Result<Self> {
        let low = info.minimum();
        let high = info.maximum();
        let flat = match code {
            Axis::ABS_X | Axis::ABS_Y | Axis::ABS_RX | Axis::ABS_RY if low < 0 && high > 0 => {
                info.flat().max(0) as u32
            }
            Axis::ABS_Z | Axis::ABS_RZ if low == 0 && high > 0 => 0,
            Axis::ABS_HAT0X | Axis::ABS_HAT0Y if low == -1 && high == 1 => 0,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected Steam Xbox gamepad axis",
                ));
            }
        };
        Ok(Self {
            flat,
            current: info.value(),
            blocked: false,
        })
    }

    fn at_rest(&self) -> bool {
        self.current.unsigned_abs() <= self.flat
    }
}

struct Routing {
    destination: Destination,
    down: AttributeSet<Key>,
    blocked: AttributeSet<Key>,
    axes: HashMap<Axis, AxisState>,
}

impl Routing {
    fn block_held(&mut self) {
        self.blocked.clone_from(&self.down);
        for axis in self.axes.values_mut() {
            axis.blocked = !axis.at_rest();
        }
    }

    fn opener(&self, frame: &[InputEvent]) -> Option<usize> {
        let mut held = self.down.clone();
        frame.iter().position(|event| match event.destructure() {
            EventSummary::Key(_, key, 0) if reserved(key) => {
                held.remove(key);
                false
            }
            EventSummary::Key(_, key, 1) if reserved(key) => !held.contains(key),
            _ => false,
        })
    }

    fn claim_frame(&mut self, frame: &[InputEvent], game: &mut Vec<InputEvent>) -> Option<usize> {
        if self.destination != Destination::Game {
            return None;
        }
        let open = self.opener(frame)?;
        self.block_held();
        self.destination = Destination::Companion;
        game.extend(
            self.down
                .iter()
                .filter(|&key| !reserved(key))
                .map(|key| InputEvent::from(KeyEvent::new(key, 0))),
        );
        game.extend(
            self.axes
                .keys()
                .map(|&code| InputEvent::from(AbsoluteAxisEvent::new(code, 0))),
        );
        Some(open)
    }

    fn dispatch(
        &mut self,
        frame: &[InputEvent],
        game: &mut Vec<InputEvent>,
        companion: &mut Vec<InputEvent>,
    ) {
        let opener = self.claim_frame(frame, game);
        if let Some(open) = opener {
            companion.push(frame[open]);
        }
        for (index, &event) in frame.iter().enumerate() {
            match event.destructure() {
                EventSummary::Key(_, key, value) => {
                    if !self.observe_key(key, value) || Some(index) == opener {
                        continue;
                    }
                    if reserved(key) {
                        if opener.is_some() && value == 1 {
                            self.blocked.insert(key);
                            continue;
                        }
                        if self.destination != Destination::Companion {
                            continue;
                        }
                    }
                }
                EventSummary::AbsoluteAxis(_, code, value) => {
                    let Some(axis) = self.axes.get_mut(&code) else {
                        continue;
                    };
                    axis.current = value;
                    if axis.blocked {
                        axis.blocked = !axis.at_rest();
                        continue;
                    }
                }
                _ => continue,
            }
            match self.destination {
                Destination::Game => game.push(event),
                Destination::Companion => companion.push(event),
                Destination::Draining => {}
            }
        }
    }

    fn observe_key(&mut self, key: Key, value: i32) -> bool {
        let held = self.down.contains(key);
        let blocked = self.blocked.contains(key);
        match value {
            0 => {
                self.down.remove(key);
                self.blocked.remove(key);
                held && !blocked
            }
            1 => {
                self.down.insert(key);
                !held && !blocked
            }
            2 => held && !blocked && !reserved(key),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests;

use evdev::{AbsInfo, AbsoluteAxisCode, Device, EventSummary, InputEvent, KeyCode};
use glib::prelude::*;
use iced::Subscription;
use iced::futures::{Stream, channel::oneshot, future, stream};
use regex::Regex;
use std::{
    collections::{HashMap, VecDeque},
    env, fs, io,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    thread,
    time::{Duration, Instant, SystemTime},
};

use unicode_casefold::UnicodeCaseFold;

pub(crate) mod route;

const SERVICE: &str = "org.shadowblip.InputPlumber";
const INPUT_DEVICE: &str = "org.shadowblip.Input.DBusDevice";
const TARGET_PATH: &str = "/org/shadowblip/InputPlumber/devices/target/dbus";
const COMPOSITE: &str = "org.shadowblip.Input.CompositeDevice";
const OUTPUT: &str = "org.shadowblip.Input.Target";
const MANAGER: &str = "/org/shadowblip/InputPlumber";

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum PadButton {
    Accept,
    Back,
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum LauncherInput {
    Navigate(PadButton),
    Previous,
    Next,
    Start,
    StickReleased,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TriggerLayer {
    Base,
    Left,
    Right,
    Both,
}

pub(crate) fn trigger_layers() -> Subscription<Option<TriggerLayer>> {
    Subscription::run(trigger_layer_stream)
}

fn trigger_layer_stream() -> impl Stream<Item = Option<TriggerLayer>> {
    let steam = crate::launch::launched_by_steam();
    stream::unfold(
        (EvdevPads::new(), None),
        move |(mut pads, previous)| async move {
            loop {
                pads.poll(None);
                let layer = pads.trigger_layer(steam);
                if layer != previous {
                    return Some((layer, (pads, layer)));
                }
                tokio::time::sleep(if pads.devices.is_empty() {
                    pads.scan_at.saturating_duration_since(Instant::now())
                } else {
                    EVDEV_POLL
                })
                .await;
            }
        },
    )
}

fn button_event(path: &str, payload: &glib::Variant) -> Option<(LauncherInput, bool)> {
    let target = path.strip_prefix(TARGET_PATH)?;
    if target.is_empty() || !target.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    let (name, value) = payload.get::<(String, f64)>()?;
    if !matches!(value, 0.0 | 1.0) {
        return None;
    }
    use LauncherInput::*;
    let button = match name.strip_prefix("DBus:").unwrap_or(&name) {
        "ui_accept" => Navigate(PadButton::Accept),
        "ui_back" => Navigate(PadButton::Back),
        "ui_up" => Navigate(PadButton::Up),
        "ui_down" => Navigate(PadButton::Down),
        "ui_left" => Navigate(PadButton::Left),
        "ui_right" => Navigate(PadButton::Right),
        "ui_l1" => Previous,
        "ui_r1" => Next,
        "ui_option" => Start,
        _ => return None,
    };
    Some((button, value == 1.0))
}

pub(crate) struct PadInput {
    queue: Arc<Mutex<PadQueue>>,
    _shutdown: oneshot::Sender<()>,
}

impl PadInput {
    pub(crate) fn new() -> Self {
        Self::start(false)
    }

    pub(crate) fn launcher() -> Self {
        Self::start(true)
    }

    fn start(launcher: bool) -> Self {
        let (shutdown, closed) = oneshot::channel();
        let queue = Arc::new(Mutex::new(PadQueue::default()));
        let receiver_queue = queue.clone();
        if let Err(error) = thread::Builder::new()
            .name(
                if launcher {
                    "launcher-gamepad"
                } else {
                    "inputplumber"
                }
                .into(),
            )
            .spawn(move || {
                // GIO delivers D-Bus signals on the subscribing thread's GLib context.
                // Iced's event loop does not iterate that context.
                glib::MainContext::new().block_on(async {
                    let input_plumber = receive_buttons(receiver_queue.clone(), launcher);
                    if launcher {
                        let input = future::join(input_plumber, receive_evdev(receiver_queue));
                        future::select(Box::pin(input), closed).await;
                    } else {
                        future::select(Box::pin(input_plumber), closed).await;
                    }
                });
            })
        {
            eprintln!("Could not watch controller input: {error}");
        }
        Self {
            queue,
            _shutdown: shutdown,
        }
    }

    pub(crate) fn set_active(&self, active: bool) {
        self.queue.lock().unwrap().set_active(active);
    }

    pub(crate) fn held_direction(&self) -> Option<PadButton> {
        self.queue.lock().unwrap().repeat(Instant::now())
    }

    pub(crate) fn take_launcher(&self) -> Option<LauncherInput> {
        self.queue.lock().unwrap().launcher.pop_front()
    }

    pub(crate) fn take_edge(&self, release: bool) -> Option<(PadButton, bool, Instant)> {
        let mut queue = self.queue.lock().unwrap();
        while let Some(edge @ (_, down, _)) = queue.buttons.pop_front() {
            if down || release {
                return Some(edge);
            }
        }
        None
    }
}

async fn receive_buttons(queue: Arc<Mutex<PadQueue>>, launcher: bool) {
    let Ok(bus) = gio::bus_get_future(gio::BusType::System).await else {
        return;
    };
    let _subscription = bus.subscribe_to_signal(
        Some(SERVICE),
        Some(INPUT_DEVICE),
        Some("InputEvent"),
        None,
        None,
        gio::DBusSignalFlags::NONE,
        move |signal| {
            if let Some((button, down)) = button_event(signal.object_path, signal.parameters) {
                let now = Instant::now();
                let mut queue = queue.lock().unwrap();
                if launcher {
                    if down {
                        queue.launcher_press(button, PadSource::InputPlumber, now);
                    }
                } else if let LauncherInput::Navigate(button) = button {
                    queue.edge(button, down, now);
                }
            }
        },
    );
    future::pending::<()>().await;
}

const MAX_PENDING_BUTTONS: usize = 32;

#[derive(Default)]
struct PadQueue {
    active: bool,
    buttons: VecDeque<(PadButton, bool, Instant)>,
    held: Option<(PadButton, Instant)>,
    focused_since: Option<SystemTime>,
    launcher: VecDeque<LauncherInput>,
    last_press: HashMap<LauncherInput, (PadSource, Instant)>,
}

impl PadQueue {
    fn set_active(&mut self, active: bool) {
        if active != self.active {
            self.focused_since = active.then(SystemTime::now);
        }
        self.active = active;
        if !active {
            self.buttons.clear();
            self.held = None;
            self.launcher.clear();
            self.last_press.clear();
        }
    }

    fn launcher_press(&mut self, button: LauncherInput, source: PadSource, now: Instant) {
        if !self.active || self.launcher.len() >= MAX_PENDING_BUTTONS {
            return;
        }
        // InputPlumber can publish the same press on D-Bus and on an evdev target.
        if self
            .last_press
            .get(&button)
            .is_some_and(|&(previous, time)| {
                previous != source && now.duration_since(time) < Duration::from_millis(100)
            })
        {
            return;
        }
        self.last_press.insert(button, (source, now));
        self.launcher.push_back(button);
    }

    fn evdev_press(&mut self, button: LauncherInput, event_time: SystemTime) {
        if self.focused_since.is_some_and(|focus| event_time >= focus) {
            self.launcher_press(button, PadSource::Evdev, Instant::now());
        }
    }

    fn edge(&mut self, button: PadButton, down: bool, now: Instant) {
        if down && self.active {
            self.held = matches!(button, PadButton::Up | PadButton::Down)
                .then_some((button, now + Duration::from_millis(400)));
            self.push(button, true, now);
        } else if !down {
            if self.held.is_some_and(|(key, _)| key == button) {
                self.held = None;
            }
            if matches!(button, PadButton::Accept | PadButton::Back) {
                self.push(button, false, now);
            }
        }
    }

    fn repeat(&mut self, now: Instant) -> Option<PadButton> {
        let (button, due) = self.held.as_mut()?;
        if now < *due {
            return None;
        }
        *due = now + Duration::from_millis(150);
        Some(*button)
    }

    fn push(&mut self, button: PadButton, down: bool, now: Instant) {
        if self.active && self.buttons.len() < MAX_PENDING_BUTTONS {
            self.buttons.push_back((button, down, now));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PadSource {
    InputPlumber,
    Evdev,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum PadControl {
    Key(KeyCode),
    Axis(AbsoluteAxisCode),
}

#[derive(Default)]
struct PadControls {
    axes: HashMap<AbsoluteAxisCode, AbsInfo>,
    pressed: HashMap<PadControl, LauncherInput>,
    stick: [f64; 2],
    direction: Option<PadButton>,
}

impl PadControls {
    fn event(&mut self, event: InputEvent) -> Option<LauncherInput> {
        use AbsoluteAxisCode as Axis;
        use KeyCode as Key;
        use LauncherInput::*;

        let (control, button) = match event.destructure() {
            EventSummary::Key(_, key, value @ (0 | 1)) => {
                let button = match key {
                    Key::BTN_SOUTH => Navigate(PadButton::Accept),
                    Key::BTN_EAST => Navigate(PadButton::Back),
                    Key::BTN_TL => Previous,
                    Key::BTN_TR => Next,
                    Key::BTN_START => Start,
                    Key::BTN_DPAD_UP => Navigate(PadButton::Up),
                    Key::BTN_DPAD_DOWN => Navigate(PadButton::Down),
                    Key::BTN_DPAD_LEFT => Navigate(PadButton::Left),
                    Key::BTN_DPAD_RIGHT => Navigate(PadButton::Right),
                    _ => return None,
                };
                (PadControl::Key(key), (value == 1).then_some(button))
            }
            EventSummary::AbsoluteAxis(_, axis, value) => {
                let (low, high) = match axis {
                    Axis::ABS_X | Axis::ABS_Y => return self.stick_event(axis, value),
                    Axis::ABS_HAT0X => (PadButton::Left, PadButton::Right),
                    Axis::ABS_HAT0Y => (PadButton::Up, PadButton::Down),
                    _ => return None,
                };
                let button = match value.cmp(&0) {
                    std::cmp::Ordering::Less => Some(Navigate(low)),
                    std::cmp::Ordering::Equal => None,
                    std::cmp::Ordering::Greater => Some(Navigate(high)),
                };
                (PadControl::Axis(axis), button)
            }
            _ => return None,
        };
        if let Some(button) = button {
            let already_pressed = self.pressed.values().any(|pressed| *pressed == button);
            self.pressed.insert(control, button);
            (!already_pressed).then_some(button)
        } else {
            self.pressed.remove(&control);
            None
        }
    }

    fn stick_event(&mut self, axis: AbsoluteAxisCode, value: i32) -> Option<LauncherInput> {
        let range = self.axes.get(&axis)?;
        let min = f64::from(range.minimum());
        let max = f64::from(range.maximum());
        let offset = f64::from(value) - (max + min) / 2.;
        self.stick[usize::from(axis == AbsoluteAxisCode::ABS_Y)] =
            if offset.abs() <= f64::from(range.flat()) || max <= min {
                0.
            } else {
                2. * offset / (max - min)
            };
        let [x, y] = self.stick;
        let magnitude = x.hypot(y);
        if magnitude <= 0.33 {
            return self.direction.take().map(|_| LauncherInput::StickReleased);
        }
        if magnitude <= 0.5 {
            return None;
        }
        let direction = if x.abs() > y.abs() {
            if x > 0. {
                PadButton::Right
            } else {
                PadButton::Left
            }
        } else if y > 0. {
            PadButton::Down
        } else {
            PadButton::Up
        };
        (self.direction.replace(direction) != Some(direction))
            .then_some(LauncherInput::Navigate(direction))
    }
}

struct EvdevPad {
    device: Device,
    controls: PadControls,
    triggers: Option<PadTriggers>,
}

const GAMEPAD_KEYS: [KeyCode; 2] = [KeyCode::BTN_SOUTH, KeyCode::BTN_EAST];

fn sysfs_has_gamepad_keys(path: &Path, sysfs_devices: &Path) -> Option<bool> {
    if !cfg!(target_pointer_width = "64") {
        return None;
    }
    let metadata = fs::metadata(path).ok()?;
    if !metadata.file_type().is_char_device() {
        return None;
    }
    let device = metadata.rdev();
    let entry = format!("{}:{}", libc::major(device), libc::minor(device));
    let capabilities =
        fs::read_to_string(sysfs_devices.join(entry).join("device/capabilities/key")).ok()?;
    bitmap_has_gamepad_keys(&capabilities)
}

fn bitmap_has_gamepad_keys(capabilities: &str) -> Option<bool> {
    const WORD_BITS: usize = u64::BITS as usize;
    let mut words = capabilities.split_ascii_whitespace().rev().peekable();
    words.peek()?;

    // Linux sysfs prints kernel unsigned longs from most to least significant.
    let mut supported = 0;
    for (index, word) in words.enumerate() {
        if word.len() > 16 || !word.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let bits = u64::from_str_radix(word, 16).ok()?;
        for key in GAMEPAD_KEYS {
            let code = usize::from(key.0);
            if index == code / WORD_BITS && bits & (1 << (code % WORD_BITS)) != 0 {
                supported += 1;
            }
        }
    }
    Some(supported == GAMEPAD_KEYS.len())
}

impl EvdevPad {
    fn open(path: &Path) -> Option<Self> {
        if sysfs_has_gamepad_keys(path, Path::new("/sys/dev/char")) == Some(false) {
            return None;
        }
        let device = Device::open(path).ok()?;
        let keys = device.supported_keys()?;
        if !GAMEPAD_KEYS.into_iter().all(|key| keys.contains(key)) {
            return None;
        }
        device.set_nonblocking(true).ok()?;
        let down = device.get_key_state().ok()?;
        let mut controls = PadControls::default();
        for key in down.iter() {
            controls.event(evdev::KeyEvent::new(key, 1).into());
        }
        for (axis, range) in device.get_absinfo().ok()? {
            controls.axes.insert(axis, range);
            controls.event(evdev::AbsoluteAxisEvent::new(axis, range.value()).into());
        }
        let triggers = PadTriggers::new(keys, &down, &controls.axes);
        Some(Self {
            device,
            controls,
            triggers,
        })
    }

    fn poll(&mut self, queue: Option<&Mutex<PadQueue>>) -> bool {
        match self.device.fetch_events() {
            Ok(events) => {
                for event in events {
                    if let Some(queue) = queue
                        && let Some(button) = self.controls.event(event)
                    {
                        queue.lock().unwrap().evdev_press(button, event.timestamp());
                    }
                    if let Some(triggers) = &mut self.triggers {
                        triggers.observe(event);
                    }
                }
                true
            }
            Err(error) => matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            ),
        }
    }
}

const EVDEV_POLL: Duration = Duration::from_millis(20);

struct EvdevPads {
    devices: HashMap<PathBuf, EvdevPad>,
    scan_at: Instant,
}

impl EvdevPads {
    fn new() -> Self {
        Self {
            devices: HashMap::new(),
            scan_at: Instant::now(),
        }
    }

    fn poll(&mut self, queue: Option<&Mutex<PadQueue>>) {
        let now = Instant::now();
        if now >= self.scan_at {
            self.scan_at = now + Duration::from_millis(750);
            for entry in fs::read_dir("/dev/input").into_iter().flatten().flatten() {
                if !entry.file_name().as_encoded_bytes().starts_with(b"event") {
                    continue;
                }
                let path = entry.path();
                if !self.devices.contains_key(&path)
                    && let Some(pad) = EvdevPad::open(&path)
                {
                    self.devices.insert(path, pad);
                }
            }
        }
        self.devices.retain(|_, pad| pad.poll(queue));
    }

    fn trigger_layer(&self, steam: bool) -> Option<TriggerLayer> {
        let pad = match self.devices.len() {
            0 => None,
            1 => self.devices.values().next(),
            _ if steam => {
                // Steam Input can leave the physical source visible beside its virtual gamepad.
                if let Some(mirror) = self
                    .devices
                    .values()
                    .find(|pad| pad.device.name() == Some(route::MIRROR_NAME))
                {
                    return mirror.triggers.as_ref().map(PadTriggers::layer);
                }
                let mut virtual_pads = self.devices.values().filter(|pad| {
                    let id = pad.device.input_id();
                    (id.vendor(), id.product()) == (0x28de, 0x11ff)
                });
                let pad = virtual_pads.next()?;
                virtual_pads.next().is_none().then_some(pad)
            }
            _ => None,
        }?;
        pad.triggers.as_ref().map(PadTriggers::layer)
    }
}

async fn receive_evdev(queue: Arc<Mutex<PadQueue>>) {
    let mut pads = EvdevPads::new();
    loop {
        pads.poll(Some(&queue));
        glib::timeout_future(EVDEV_POLL).await;
    }
}

struct PadTriggers {
    left: Trigger,
    right: Trigger,
}

impl PadTriggers {
    fn new(
        keys: &evdev::AttributeSetRef<KeyCode>,
        down: &evdev::AttributeSetRef<KeyCode>,
        axes: &HashMap<AbsoluteAxisCode, AbsInfo>,
    ) -> Option<Self> {
        use AbsoluteAxisCode as Axis;
        Some(Self {
            left: Trigger::new(
                KeyCode::BTN_TL2,
                [Axis::ABS_HAT2Y, Axis::ABS_BRAKE, Axis::ABS_Z],
                keys,
                down,
                axes,
            )?,
            right: Trigger::new(
                KeyCode::BTN_TR2,
                [Axis::ABS_HAT2X, Axis::ABS_GAS, Axis::ABS_RZ],
                keys,
                down,
                axes,
            )?,
        })
    }

    fn observe(&mut self, event: InputEvent) {
        let event = event.destructure();
        self.left.observe(&event);
        self.right.observe(&event);
    }

    fn layer(&self) -> TriggerLayer {
        match (self.left.down, self.right.down) {
            (false, false) => TriggerLayer::Base,
            (true, false) => TriggerLayer::Left,
            (false, true) => TriggerLayer::Right,
            (true, true) => TriggerLayer::Both,
        }
    }
}

enum TriggerControl {
    Key(KeyCode),
    Axis(AbsoluteAxisCode, AbsInfo),
}

struct Trigger {
    control: TriggerControl,
    down: bool,
}

impl Trigger {
    fn new(
        key: KeyCode,
        axis_codes: [AbsoluteAxisCode; 3],
        keys: &evdev::AttributeSetRef<KeyCode>,
        down: &evdev::AttributeSetRef<KeyCode>,
        axes: &HashMap<AbsoluteAxisCode, AbsInfo>,
    ) -> Option<Self> {
        for code in axis_codes {
            if let Some(&range) = axes
                .get(&code)
                .filter(|range| range.minimum() >= 0 && range.maximum() > range.minimum())
            {
                return Some(Self {
                    control: TriggerControl::Axis(code, range),
                    down: Self::pressed(range, range.value(), false),
                });
            }
        }
        keys.contains(key).then(|| Self {
            control: TriggerControl::Key(key),
            down: down.contains(key),
        })
    }

    fn observe(&mut self, event: &EventSummary) {
        match (&self.control, event) {
            (TriggerControl::Key(code), EventSummary::Key(_, key, value @ (0 | 1)))
                if code == key =>
            {
                self.down = *value == 1;
            }
            (TriggerControl::Axis(code, range), EventSummary::AbsoluteAxis(_, axis, value))
                if code == axis =>
            {
                self.down = Self::pressed(*range, *value, self.down);
            }
            _ => {}
        }
    }

    fn pressed(range: AbsInfo, value: i32, down: bool) -> bool {
        let min = f64::from(range.minimum());
        let span = f64::from(range.maximum()) - min;
        let threshold = if down { 0.40 } else { 0.50 };
        f64::from(value) - min >= span * threshold
    }
}

type Interfaces = HashMap<String, HashMap<String, glib::Variant>>;
type ManagedObjects = HashMap<glib::variant::ObjectPath, Interfaces>;

#[derive(Debug, PartialEq, Eq)]
struct ThorTargets {
    path: String,
    types: Vec<String>,
}

fn thor_targets(objects: &ManagedObjects) -> Option<ThorTargets> {
    let mut devices = objects.iter().filter_map(|(path, interfaces)| {
        let device = interfaces.get(COMPOSITE)?;
        (device.get("Name")?.str()? == "AYN Thor").then_some((path, device))
    });
    let (path, device) = devices.next()?;
    if devices.next().is_some() || device.get("InterceptMode")?.get::<u32>() != Some(0) {
        return None;
    }
    let targets = device.get("TargetDevices")?.get::<Vec<String>>()?;
    if targets.is_empty() {
        return None;
    }
    let types: Option<Vec<_>> = targets
        .iter()
        .map(|target| {
            let target = glib::variant::ObjectPath::try_from(target.as_str()).ok()?;
            let kind = objects
                .get(&target)?
                .get(OUTPUT)?
                .get("DeviceType")?
                .str()?;
            (!kind.is_empty()).then(|| kind.to_owned())
        })
        .collect();
    Some(ThorTargets {
        path: path.as_str().to_owned(),
        types: types?,
    })
}

fn read_targets(bus: &gio::DBusConnection) -> Option<ThorTargets> {
    let reply = bus
        .call_sync(
            Some(SERVICE),
            MANAGER,
            "org.freedesktop.DBus.ObjectManager",
            "GetManagedObjects",
            None,
            None,
            gio::DBusCallFlags::NONE,
            1500,
            gio::Cancellable::NONE,
        )
        .ok()?;
    let (objects,) = reply.get::<(ManagedObjects,)>()?;
    thor_targets(&objects)
}

fn change_targets(bus: &gio::DBusConnection, path: &str, types: &[String]) -> bool {
    bus.call_sync(
        Some(SERVICE),
        path,
        COMPOSITE,
        "SetTargetDevices",
        Some(&(types,).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        2000,
        gio::Cancellable::NONE,
    )
    .is_ok()
}

/// Own the temporary Xbox target. Restore the original list if the same Thor
/// still has exactly the targets we requested.
#[must_use]
pub(crate) struct DesktopGamepad {
    bus: gio::DBusConnection,
    original: ThorTargets,
    running: Vec<String>,
}

impl Drop for DesktopGamepad {
    fn drop(&mut self) {
        if let Some(mut live) = read_targets(&self.bus)
            && live.path == self.original.path
        {
            live.types.sort_unstable();
            if live.types == self.running {
                change_targets(&self.bus, &self.original.path, &self.original.types);
            }
        }
    }
}

/// Switch an un-intercepted Thor from the desktop Deck profile to Xbox for the
/// duration of play. Call this on the launch worker only for non-Steam sessions.
pub(crate) fn desktop_gamepad() -> Option<DesktopGamepad> {
    if !env::var("XDG_CURRENT_DESKTOP")
        .ok()?
        .split(':')
        .any(|name| name == "KDE")
    {
        return None;
    }
    let bus = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).ok()?;
    let original = read_targets(&bus)?;
    let mut running = xbox_targets(&original.types)?;
    if !change_targets(&bus, &original.path, &running) {
        return None;
    }
    running.sort_unstable();
    Some(DesktopGamepad {
        bus,
        original,
        running,
    })
}

fn xbox_targets(types: &[String]) -> Option<Vec<String>> {
    if types.iter().filter(|kind| *kind == "deck-uhid").count() != 1
        || types.iter().any(|kind| kind == "xb360")
    {
        return None;
    }
    Some(
        types
            .iter()
            .map(|kind| {
                if kind == "deck-uhid" {
                    "xb360".to_owned()
                } else {
                    kind.clone()
                }
            })
            .collect(),
    )
}

static STEAM_ACCOUNT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?m)^[ \t]*"([0-9]{17})"\s*\{\s*"AccountName"[ \t]+"([^"\r\n]+)""#).unwrap()
});
static STEAM_FACE_SWAP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?m)^[ \t]*"reverse_button_diamond_layout_v2"[ \t]+"([01])"[ \t]*\r?$"#).unwrap()
});

fn primary_gamepad(info: &str) -> Option<(u16, u16)> {
    let mut primary = false;
    let mut found = false;
    let mut vid = None;
    let mut pid = None;
    for line in info.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if let Some(section) = line.strip_prefix('[').and_then(|line| line.split_once(']')) {
            primary = section.0 == "slot 0";
            if primary && std::mem::replace(&mut found, true) {
                return None;
            }
        } else if primary && let Some((key, value)) = line.split_once(['=', ':']) {
            let id = match key.trim().to_ascii_lowercase().as_str() {
                "vid" => &mut vid,
                "pid" => &mut pid,
                _ => continue,
            };
            let value = value.trim();
            let hex = value
                .strip_prefix("0x")
                .or_else(|| value.strip_prefix("0X"))
                .unwrap_or(value);
            if id.replace(u16::from_str_radix(hex, 16).ok()?).is_some() {
                return None;
            }
        }
    }
    match (vid?, pid?) {
        (0, _) | (_, 0) => None,
        pair => Some(pair),
    }
}

/// Read the launch account's Steam override for slot 0's face layout.
/// No override means the companion uses its default Nintendo labels.
pub(crate) fn steam_face_swap() -> Option<bool> {
    if env::var_os("SteamClientLaunch").as_deref()? != "1" {
        return None;
    }
    load_steam_face_swap(
        &PathBuf::from(env::var_os("SteamVirtualGamepadInfo")?),
        &env::var("SteamAppUser").ok()?,
    )
}

fn load_steam_face_swap(gamepad_info: &Path, user: &str) -> Option<bool> {
    if !gamepad_info.is_absolute() || user.is_empty() {
        return None;
    }

    let config = gamepad_info.parent()?;
    let (vid, pid) = primary_gamepad(&fs::read_to_string(gamepad_info).ok()?)?;
    let users = fs::read_to_string(config.join("loginusers.vdf")).ok()?;
    let steam_id = STEAM_ACCOUNT
        .captures_iter(users.trim_start_matches('\u{feff}'))
        .find(|entry| entry[2].case_fold().eq(user.case_fold()))?[1]
        .parse::<u64>()
        .ok()?;
    let account = steam_id as u32;
    let path = config
        .parent()?
        .join("steamapps/common/Steam Controller Configs")
        .join(account.to_string())
        .join("config")
        .join(format!("preferences_{vid:x}-{pid:x}-{account:x}.vdf"));
    let preference = fs::read_to_string(path).ok()?;
    let value = STEAM_FACE_SWAP.captures(preference.trim_start_matches('\u{feff}'))?;
    Some(&value[1] == "1")
}

#[cfg(test)]
mod tests {
    use super::LauncherInput::*;
    use super::*;
    use glib::variant::ObjectPath;

    #[test]
    fn sysfs_key_bitmap_requires_both_face_buttons() {
        for (bitmap, expected) in [
            ("3000000000000 0 0 0 0\n", Some(true)),
            ("1 3000000000000 f 00 aBc ffffffffffffffff\n", Some(true)),
            ("1000000000000 0 0 0 0\n", Some(false)),
            ("2000000000000 0 0 0 0\n", Some(false)),
            ("3000000000000 0 0 0 0 0\n", Some(false)),
            ("3000000000000 0 0 0\n", Some(false)),
            ("0\n", Some(false)),
            ("\n", None),
            ("invalid 0 0 0 0 0\n", None),
            ("3000000000000 0 0 0 +0\n", None),
            ("3000000000000 0 0 0 10000000000000000\n", None),
        ] {
            assert_eq!(bitmap_has_gamepad_keys(bitmap), expected, "{bitmap:?}");
        }
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn sysfs_prefilter_reads_current_metadata_for_the_device_number() {
        let sysfs = tempfile::tempdir().unwrap();
        let node = sysfs.path().join("event7");
        std::os::unix::fs::symlink("/dev/null", &node).unwrap();
        let capabilities = sysfs.path().join("1:3/device/capabilities");
        let check = || sysfs_has_gamepad_keys(&node, sysfs.path());
        assert_eq!(check(), None);

        fs::create_dir_all(&capabilities).unwrap();
        let keys = capabilities.join("key");
        fs::write(&keys, "0\n").unwrap();
        assert_eq!(check(), Some(false));
        fs::write(&keys, "3000000000000 0 0 0 0\n").unwrap();
        assert_eq!(check(), Some(true));
        fs::remove_file(keys).unwrap();
        assert_eq!(check(), None);
    }

    #[test]
    fn input_plumber_dispatches_only_navigation_button_edges() {
        let path = format!("{TARGET_PATH}12");
        assert_eq!(
            button_event(&path, &("DBus:ui_down", 1.0_f64).to_variant()),
            Some((Navigate(PadButton::Down), true))
        );
        assert_eq!(
            button_event(&path, &("DBus:ui_option", 1.0_f64).to_variant()),
            Some((Start, true))
        );
        assert_eq!(
            button_event(&path, &("ui_accept", 1.0_f64).to_variant()),
            Some((Navigate(PadButton::Accept), true))
        );
        assert_eq!(
            button_event(&path, &("ui_accept", 0.0_f64).to_variant()),
            Some((Navigate(PadButton::Accept), false))
        );
        assert_eq!(button_event(&path, &("ui_accept", true).to_variant()), None);
        assert_eq!(
            button_event(&path, &("ui_screenshot", 1.0_f64).to_variant()),
            None
        );
        assert_eq!(
            button_event(TARGET_PATH, &("ui_accept", 1.0_f64).to_variant()),
            None
        );
    }

    #[test]
    fn quest_list_repeats_only_held_vertical_directions() {
        let mut queue = PadQueue::default();
        let start = Instant::now();
        queue.set_active(true);
        queue.edge(PadButton::Right, true, start);
        assert_eq!(queue.repeat(start + Duration::from_secs(1)), None);
        queue.edge(PadButton::Down, true, start);
        assert_eq!(queue.repeat(start), None);
        assert_eq!(
            queue.repeat(start + Duration::from_millis(410)),
            Some(PadButton::Down)
        );
        queue.edge(PadButton::Down, false, start + Duration::from_millis(420));
        assert_eq!(queue.repeat(start + Duration::from_secs(1)), None);
        queue.edge(PadButton::Up, true, start);
        queue.set_active(false);
        assert_eq!(queue.repeat(start + Duration::from_secs(1)), None);
    }

    #[test]
    fn pad_input_discards_unfocused_and_excess_presses() {
        let mut queue = PadQueue::default();
        let now = Instant::now();
        queue.push(PadButton::Back, true, now);
        assert!(queue.buttons.is_empty());

        queue.set_active(true);
        queue.push(PadButton::Accept, true, now);
        for _ in 0..MAX_PENDING_BUTTONS {
            queue.push(PadButton::Down, true, now);
        }
        assert_eq!(queue.buttons.len(), MAX_PENDING_BUTTONS);
        assert_eq!(
            queue.buttons.pop_front(),
            Some((PadButton::Accept, true, now))
        );

        queue.set_active(false);
        queue.push(PadButton::Back, true, now);
        queue.set_active(true);
        assert!(queue.buttons.is_empty());
    }

    #[test]
    fn launcher_pad_combines_direction_controls_and_ignores_stick_drift() {
        use AbsoluteAxisCode as Axis;
        let mut controls = PadControls {
            axes: HashMap::from([(Axis::ABS_X, AbsInfo::new(128, 0, 255, 0, 16, 0))]),
            ..PadControls::default()
        };
        let axis = |code, value| evdev::AbsoluteAxisEvent::new(code, value).into();
        let key = |code, value| evdev::KeyEvent::new(code, value).into();

        assert_eq!(controls.event(axis(Axis::ABS_X, 165)), None);
        assert_eq!(
            controls.event(axis(Axis::ABS_X, 220)),
            Some(Navigate(PadButton::Right))
        );
        assert_eq!(controls.event(axis(Axis::ABS_X, 175)), None);
        assert_eq!(controls.event(axis(Axis::ABS_X, 220)), None);
        assert_eq!(
            controls.event(axis(Axis::ABS_X, 20)),
            Some(Navigate(PadButton::Left))
        );
        assert_eq!(controls.event(axis(Axis::ABS_X, 128)), Some(StickReleased));

        assert_eq!(
            controls.event(key(KeyCode::BTN_DPAD_UP, 1)),
            Some(Navigate(PadButton::Up))
        );
        assert_eq!(controls.event(axis(Axis::ABS_HAT0Y, -1)), None);
        assert_eq!(controls.event(key(KeyCode::BTN_DPAD_UP, 0)), None);
        assert_eq!(controls.event(axis(Axis::ABS_HAT0Y, 0)), None);
        assert_eq!(
            controls.event(axis(Axis::ABS_HAT0Y, -1)),
            Some(Navigate(PadButton::Up))
        );

        assert_eq!(
            controls.event(key(KeyCode::BTN_SOUTH, 1)),
            Some(Navigate(PadButton::Accept))
        );
        assert_eq!(controls.event(key(KeyCode::BTN_SOUTH, 2)), None);
        assert_eq!(
            controls.event(key(KeyCode::BTN_EAST, 1)),
            Some(Navigate(PadButton::Back))
        );
        assert_eq!(controls.event(key(KeyCode::KEY_ENTER, 1)), None);
    }

    #[test]
    fn launcher_bumpers_start_and_stick_release_are_distinct_from_dpad() {
        use AbsoluteAxisCode as Axis;
        let range = AbsInfo::new(0, -100, 100, 0, 0, 0);
        let mut pad = PadControls {
            axes: HashMap::from([(Axis::ABS_X, range), (Axis::ABS_Y, range)]),
            ..PadControls::default()
        };
        let key = |code, value| evdev::KeyEvent::new(code, value).into();
        let axis = |code, value| evdev::AbsoluteAxisEvent::new(code, value).into();
        for (code, input) in [
            (KeyCode::BTN_START, Start),
            (KeyCode::BTN_TL, Previous),
            (KeyCode::BTN_TR, Next),
        ] {
            assert_eq!(pad.event(key(code, 1)), Some(input));
            assert_eq!(pad.event(key(code, 0)), None);
        }
        assert_eq!(
            pad.event(axis(Axis::ABS_HAT0X, 1)),
            Some(Navigate(PadButton::Right))
        );
        assert_eq!(pad.event(axis(Axis::ABS_HAT0X, 0)), None);
        assert_eq!(
            pad.event(axis(Axis::ABS_X, 65)),
            Some(Navigate(PadButton::Right))
        );
        assert_eq!(
            pad.event(axis(Axis::ABS_Y, -90)),
            Some(Navigate(PadButton::Up))
        );
        assert_eq!(pad.event(axis(Axis::ABS_X, 0)), None);
        assert_eq!(pad.event(axis(Axis::ABS_Y, 0)), Some(StickReleased));
        assert_eq!(pad.event(axis(Axis::ABS_Y, 4)), None);
    }

    #[test]
    fn launcher_pad_delivers_each_press_once_while_focused() {
        let mut queue = PadQueue::default();
        let now = Instant::now();
        queue.launcher_press(Navigate(PadButton::Accept), PadSource::InputPlumber, now);
        queue.set_active(true);
        queue.evdev_press(Navigate(PadButton::Accept), SystemTime::UNIX_EPOCH);
        assert!(queue.launcher.is_empty());

        queue.launcher_press(Navigate(PadButton::Down), PadSource::Evdev, now);
        queue.launcher_press(Navigate(PadButton::Down), PadSource::InputPlumber, now);
        queue.launcher_press(Navigate(PadButton::Down), PadSource::Evdev, now);
        queue.launcher_press(Navigate(PadButton::Back), PadSource::InputPlumber, now);
        queue.launcher_press(Navigate(PadButton::Back), PadSource::Evdev, now);
        assert_eq!(
            queue.launcher.drain(..).collect::<Vec<_>>(),
            [
                Navigate(PadButton::Down),
                Navigate(PadButton::Down),
                Navigate(PadButton::Back)
            ]
        );

        queue.launcher_press(
            Navigate(PadButton::Back),
            PadSource::Evdev,
            now + Duration::from_millis(120),
        );
        assert_eq!(
            queue.launcher.front().copied(),
            Some(Navigate(PadButton::Back))
        );
        queue.set_active(false);
        queue.set_active(true);
        queue.evdev_press(Navigate(PadButton::Accept), SystemTime::now());
        assert_eq!(
            queue.launcher.drain(..).collect::<Vec<_>>(),
            [Navigate(PadButton::Accept)]
        );
    }

    #[test]
    fn digital_trigger_edges_select_layers_without_navigating() {
        use KeyCode as Key;
        use TriggerLayer::*;
        let mut keys = evdev::AttributeSet::new();
        keys.insert(Key::BTN_TL2);
        keys.insert(Key::BTN_TR2);
        let mut down = evdev::AttributeSet::new();
        down.insert(Key::BTN_TR2);
        let mut triggers = PadTriggers::new(&keys, &down, &HashMap::new()).unwrap();
        let mut navigation = PadControls::default();
        assert_eq!(triggers.layer(), Right);
        for (code, value, expected) in [
            (Key::BTN_TL2, 1, Both),
            (Key::BTN_TL2, 2, Both),
            (Key::BTN_TR2, 0, Left),
            (Key::BTN_TL2, 0, Base),
        ] {
            let event = evdev::KeyEvent::new(code, value).into();
            triggers.observe(event);
            assert_eq!(triggers.layer(), expected);
            assert_eq!(navigation.event(event), None);
        }
    }

    #[test]
    fn centered_stick_axes_cannot_force_a_trigger_layer() {
        use AbsoluteAxisCode as Axis;
        let centered = AbsInfo::new(0, -127, 127, 0, 15, 0);
        let axes = HashMap::from([(Axis::ABS_Z, centered), (Axis::ABS_RZ, centered)]);
        let mut keys = evdev::AttributeSet::new();
        let down = evdev::AttributeSet::new();
        assert!(PadTriggers::new(&keys, &down, &axes).is_none());

        keys.insert(KeyCode::BTN_TL2);
        keys.insert(KeyCode::BTN_TR2);
        let mut triggers = PadTriggers::new(&keys, &down, &axes).unwrap();
        assert_eq!(triggers.layer(), TriggerLayer::Base);
        triggers.observe(evdev::KeyEvent::new(KeyCode::BTN_TL2, 1).into());
        assert_eq!(triggers.layer(), TriggerLayer::Left);
    }

    #[test]
    fn analog_trigger_layers_follow_the_controller_range_with_release_hysteresis() {
        use AbsoluteAxisCode as Axis;
        use TriggerLayer::*;
        for (left, right) in [
            (Axis::ABS_Z, Axis::ABS_RZ),
            (Axis::ABS_HAT2Y, Axis::ABS_HAT2X),
            (Axis::ABS_BRAKE, Axis::ABS_GAS),
        ] {
            let keys = evdev::AttributeSet::new();
            let axes = HashMap::from([
                (left, AbsInfo::new(100, 100, 1100, 0, 0, 0)),
                (right, AbsInfo::new(0, 0, 255, 0, 0, 0)),
            ]);
            let mut triggers = PadTriggers::new(&keys, &keys, &axes).unwrap();
            for (code, value, expected) in [
                (left, 599, Base),
                (left, 600, Left),
                (left, 530, Left),
                (right, 255, Both),
                (left, 499, Right),
                (left, 530, Right),
                (right, 0, Base),
            ] {
                triggers.observe(evdev::AbsoluteAxisEvent::new(code, value).into());
                assert_eq!(triggers.layer(), expected);
            }
        }
    }

    #[test]
    fn xbox_switch_preserves_the_others_and_refuses_an_intercepted_thor() {
        let thor = ObjectPath::try_from("/thor").unwrap();
        let devices = [
            ("keyboard", "/target/keyboard"),
            ("deck-uhid", "/target/uhid"),
            ("mouse", "/target/mouse"),
        ];
        let paths: Vec<_> = devices.iter().map(|(_, path)| *path).collect();
        let mut objects: ManagedObjects = devices
            .into_iter()
            .map(|(kind, path)| {
                (
                    ObjectPath::try_from(path).unwrap(),
                    HashMap::from([(
                        OUTPUT.to_owned(),
                        HashMap::from([("DeviceType".to_owned(), kind.to_variant())]),
                    )]),
                )
            })
            .collect();
        objects.insert(
            thor.clone(),
            HashMap::from([(
                COMPOSITE.to_owned(),
                HashMap::from([
                    ("Name".to_owned(), "AYN Thor".to_variant()),
                    ("InterceptMode".to_owned(), 0_u32.to_variant()),
                    ("TargetDevices".to_owned(), paths.to_variant()),
                ]),
            )]),
        );
        let reply = (objects,).to_variant();
        let (mut objects,) = reply.get::<(ManagedObjects,)>().unwrap();
        let current = thor_targets(&objects).unwrap();
        assert_eq!(current.path, "/thor");
        assert_eq!(current.types, ["keyboard", "deck-uhid", "mouse"]);
        assert_eq!(
            xbox_targets(&current.types).unwrap(),
            ["keyboard", "xb360", "mouse"]
        );
        objects
            .get_mut(&thor)
            .unwrap()
            .get_mut(COMPOSITE)
            .unwrap()
            .insert("InterceptMode".to_owned(), 1_u32.to_variant());
        assert_eq!(thor_targets(&objects), None);
    }

    #[test]
    fn steam_layout_uses_the_launch_account_and_primary_slot() {
        let steam = tempfile::tempdir().unwrap();
        let config = steam.path().join("config");
        fs::create_dir(&config).unwrap();
        let info = config.join("virtualgamepadinfo.txt");
        fs::write(
            &info,
            "\u{feff}[slot 0]\nVID=0x28de\nPID=0x12f0\n[slot 1]\nVID=0x045e\nPID=0x028e\n",
        )
        .unwrap();
        fs::write(
            config.join("loginusers.vdf"),
            concat!(
                "\"users\"\n{\n \"76561197960265729\"\n {\n \"AccountName\" \"other\"\n }\n",
                " \"76561197960265730\"\n {\n \"AccountName\" \"player\"\n }\n}\n",
            ),
        )
        .unwrap();
        let accounts = steam
            .path()
            .join("steamapps/common/Steam Controller Configs");
        let active = accounts.join("2/config/preferences_28de-12f0-2.vdf");
        let secondary = accounts.join("2/config/preferences_45e-28e-2.vdf");
        let other = accounts.join("1/config/preferences_28de-12f0-1.vdf");
        for path in [other, secondary] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "\"reverse_button_diamond_layout_v2\" \"1\"\n").unwrap();
        }
        let layout = || load_steam_face_swap(&info, "PLAYER");
        assert_eq!(layout(), None);
        for (flag, expected) in [("0", Some(false)), ("1", Some(true)), ("-1", None)] {
            fs::write(
                &active,
                format!("\"reverse_button_diamond_layout_v2\" \"{flag}\"\r\n"),
            )
            .unwrap();
            assert_eq!(layout(), expected);
        }
    }
}

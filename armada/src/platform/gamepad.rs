use glib::prelude::*;
use iced::futures::{channel::oneshot, future};
use regex::Regex;
use std::{
    collections::{HashMap, VecDeque},
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    thread,
    time::{Duration, Instant},
};

use unicode_casefold::UnicodeCaseFold;

const SERVICE: &str = "org.shadowblip.InputPlumber";
const INPUT_DEVICE: &str = "org.shadowblip.Input.DBusDevice";
const TARGET_PATH: &str = "/org/shadowblip/InputPlumber/devices/target/dbus";
const COMPOSITE: &str = "org.shadowblip.Input.CompositeDevice";
const OUTPUT: &str = "org.shadowblip.Input.Target";
const MANAGER: &str = "/org/shadowblip/InputPlumber";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PadButton {
    Accept,
    Back,
    Up,
    Down,
    Left,
    Right,
}

fn button_event(path: &str, payload: &glib::Variant) -> Option<(PadButton, bool)> {
    let target = path.strip_prefix(TARGET_PATH)?;
    if target.is_empty() || !target.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    let (name, value) = payload.get::<(String, f64)>()?;
    if !matches!(value, 0.0 | 1.0) {
        return None;
    }
    let button = match name.strip_prefix("DBus:").unwrap_or(&name) {
        "ui_accept" => Some(PadButton::Accept),
        "ui_back" => Some(PadButton::Back),
        "ui_up" => Some(PadButton::Up),
        "ui_down" => Some(PadButton::Down),
        "ui_left" => Some(PadButton::Left),
        "ui_right" => Some(PadButton::Right),
        _ => None,
    }?;
    Some((button, value == 1.0))
}

/// InputPlumber's system-bus receiver for an Iced window.
pub(crate) struct PadInput {
    queue: Arc<Mutex<PadQueue>>,
    _shutdown: oneshot::Sender<()>,
}

impl PadInput {
    pub(crate) fn new() -> Self {
        let (shutdown, closed) = oneshot::channel();
        let queue = Arc::new(Mutex::new(PadQueue::default()));
        let receiver_queue = queue.clone();
        if let Err(error) = thread::Builder::new()
            .name("inputplumber".into())
            .spawn(move || {
                // GIO delivers D-Bus signals on the subscribing thread's GLib context.
                // Iced's event loop does not iterate that context.
                glib::MainContext::new().block_on(async {
                    future::select(Box::pin(receive_buttons(receiver_queue)), closed).await;
                });
            })
        {
            eprintln!("Could not watch InputPlumber: {error}");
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

    pub(crate) fn take(&self) -> Option<PadButton> {
        self.queue.lock().unwrap().buttons.pop_front()
    }
}

async fn receive_buttons(queue: Arc<Mutex<PadQueue>>) {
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
                queue.lock().unwrap().edge(button, down, Instant::now());
            }
        },
    );
    future::pending::<()>().await;
}

const MAX_PENDING_BUTTONS: usize = 32;

#[derive(Default)]
struct PadQueue {
    active: bool,
    buttons: VecDeque<PadButton>,
    held: Option<(PadButton, Instant)>,
}

impl PadQueue {
    fn set_active(&mut self, active: bool) {
        self.active = active;
        if !active {
            self.buttons.clear();
            self.held = None;
        }
    }

    fn edge(&mut self, button: PadButton, down: bool, now: Instant) {
        if down && self.active {
            self.held = matches!(button, PadButton::Up | PadButton::Down)
                .then_some((button, now + Duration::from_millis(400)));
            self.push(button);
        } else if self.held.is_some_and(|(key, _)| key == button) {
            self.held = None;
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

    fn push(&mut self, button: PadButton) {
        if self.active && self.buttons.len() < MAX_PENDING_BUTTONS {
            self.buttons.push_back(button);
        }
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
    use super::*;
    use glib::variant::ObjectPath;

    #[test]
    fn input_plumber_dispatches_only_navigation_button_edges() {
        let path = format!("{TARGET_PATH}12");
        assert_eq!(
            button_event(&path, &("DBus:ui_down", 1.0_f64).to_variant()),
            Some((PadButton::Down, true))
        );
        assert_eq!(
            button_event(&path, &("ui_accept", 1.0_f64).to_variant()),
            Some((PadButton::Accept, true))
        );
        assert_eq!(
            button_event(&path, &("ui_accept", 0.0_f64).to_variant()),
            Some((PadButton::Accept, false))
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
        queue.push(PadButton::Back);
        assert!(queue.buttons.is_empty());

        queue.set_active(true);
        queue.push(PadButton::Accept);
        for _ in 0..MAX_PENDING_BUTTONS {
            queue.push(PadButton::Down);
        }
        assert_eq!(queue.buttons.len(), MAX_PENDING_BUTTONS);
        assert_eq!(queue.buttons.pop_front(), Some(PadButton::Accept));

        queue.set_active(false);
        queue.push(PadButton::Back);
        queue.set_active(true);
        assert!(queue.buttons.is_empty());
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

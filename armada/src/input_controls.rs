use std::io;
use std::mem::MaybeUninit;
use std::path::Path;
use std::sync::{
    LazyLock,
    mpsc::{self, Receiver, SyncSender, TryRecvError},
};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use regex::bytes::Regex;
use serde_json::{Map, Value};

use crate::platform::touch::{TouchAim, bind_selected_game};

const FRESH_TIME: Duration = Duration::from_secs(20);
const COOLDOWN: Duration = Duration::from_millis(300);
const POST_TIME: Duration = Duration::from_secs(3);
const HUD_SETTLE_TIME: Duration = Duration::from_secs(3);
const HUD_REPLY_TIME: Duration = Duration::from_secs(20);
pub(crate) const HUD_CLOSE_TIME: Duration =
    HUD_REPLY_TIME.saturating_mul(2).saturating_add(POST_TIME);
const HUD_BIT: u32 = 1 << 1;

static LOG_TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^([0-9]{1,2})/([0-9]{1,2}) +([0-9]{2}):([0-9]{2}):([0-9]{2})\.([0-9]{3}) +\[N\]\[Lua\] +WCB1\|",
    )
    .unwrap()
});

#[derive(Clone, Copy)]
pub(crate) enum Action {
    ShowPlayer = 0,
    HidePlayer = 1,
    ShowTarget = 2,
    HideTarget = 3,
}

impl Action {
    const ALL: [Self; 4] = [
        Self::ShowPlayer,
        Self::HidePlayer,
        Self::ShowTarget,
        Self::HideTarget,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::ShowPlayer => "PLAYER_SHOW",
            Self::HidePlayer => "PLAYER_HIDE",
            Self::ShowTarget => "TARGET_SHOW",
            Self::HideTarget => "TARGET_HIDE",
        }
    }
}

struct Tap {
    aim: TouchAim,
    published: SystemTime,
    expires: SystemTime,
}

#[derive(Clone, Copy)]
enum PostOrigin {
    Switch,
    Hud,
}

pub(crate) struct InputControls {
    state: ControlState,
    requests: SyncSender<Tap>,
    replies: Receiver<io::Result<()>>,
    pending: Option<PostOrigin>,
    press_result: Option<io::Result<()>>,
}

impl InputControls {
    pub(crate) fn open(flavor: &Path, prefix: &Path, packaged_helper: &Path) -> io::Result<Self> {
        let started = SystemTime::now();
        if !packaged_helper.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "This build does not include the WoW touch transport.",
            ));
        }
        let flavor = flavor.canonicalize()?;
        let prefix = prefix.to_owned();
        let helper = packaged_helper.to_owned();
        let mut session = None;
        Self::with_transport(started, move |tap| {
            let bound = match &session {
                Some(bound) => bound,
                None => session.insert(bind_selected_game(&flavor, &prefix, &helper).map_err(
                    |error| {
                        io::Error::other(format!(
                            "The running WoW Forever session could not be verified. {error}"
                        ))
                    },
                )?),
            };
            bound.post(tap.aim, tap.published, tap.expires)
        })
    }

    fn with_transport(
        started: SystemTime,
        mut post: impl FnMut(Tap) -> io::Result<()> + Send + 'static,
    ) -> io::Result<Self> {
        let (requests, taps) = mpsc::sync_channel(1);
        let (reply, replies) = mpsc::channel();
        thread::Builder::new()
            .name("dsf-touch-controls".into())
            .spawn(move || {
                for tap in taps {
                    if reply.send(post(tap)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            state: ControlState::new(started),
            requests,
            replies,
            pending: None,
            press_result: None,
        })
    }

    /// Observe a decoded WCB document and the log line that completed it.
    pub(crate) fn observe(&mut self, doc: &Map<String, Value>, line: &[u8]) {
        self.state.observe(doc, line, Clock::now());
    }

    pub(crate) fn reset_log(&mut self) {
        self.state.reset_log();
    }

    /// A read error or sequence gap makes the most recent geometry unusable.
    pub(crate) fn invalidate_log(&mut self) {
        self.state.hub = None;
    }

    /// Admit one switch tap. Poll its transport result separately.
    pub(crate) fn press(&mut self, action: Action) -> io::Result<()> {
        self.press_at(action, Clock::now())
    }

    fn press_at(&mut self, action: Action, now: Clock) -> io::Result<()> {
        self.collect_reply();
        if self.pending.is_some() {
            return Err(io::Error::other("Touch transport is busy"));
        }
        let tap = self
            .state
            .switch_tap(action, now)
            .map_err(io::Error::other)?;
        self.post(tap, PostOrigin::Switch, now.steady)
    }

    pub(crate) fn take_press_result(&mut self) -> Option<io::Result<()>> {
        self.collect_reply();
        self.press_result.take()
    }

    /// Return true when the desired HUD state is observed or no restore is owed.
    pub(crate) fn sync_hud(&mut self, hide: bool) -> bool {
        self.sync_hud_at(hide, Clock::now())
    }

    fn sync_hud_at(&mut self, hide: bool, now: Clock) -> bool {
        self.collect_reply();
        if !hide && self.state.hud_attempt.is_none() {
            return true;
        }
        if self.pending.is_some() || self.state.settled_at.is_some_and(|at| now.steady < at) {
            return false;
        }
        match self.state.sync_hud(hide, now) {
            HudSync::Done => true,
            HudSync::Waiting => false,
            HudSync::Post(tap, attempt) => {
                match self.post(tap, PostOrigin::Hud, now.steady) {
                    Ok(()) => self.state.hud_attempt = Some(attempt),
                    Err(error) => eprintln!("DS Forever controller HUD: {error}"),
                }
                false
            }
        }
    }

    fn post(&mut self, tap: Tap, origin: PostOrigin, now: Instant) -> io::Result<()> {
        self.requests
            .try_send(tap)
            .map_err(|_| io::Error::other("WoW touch transport is unavailable"))?;
        self.pending = Some(origin);
        self.state.next = Some(now + COOLDOWN);
        Ok(())
    }

    fn collect_reply(&mut self) {
        let Some(origin) = self.pending else {
            return;
        };
        let result = match self.replies.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err(io::Error::other("WoW touch transport is unavailable"))
            }
        };
        self.pending = None;
        match origin {
            PostOrigin::Switch => self.press_result = Some(result),
            PostOrigin::Hud => {
                if let Err(error) = result {
                    eprintln!("DS Forever controller HUD: {error}");
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Clock {
    wall: SystemTime,
    steady: Instant,
}

impl Clock {
    fn now() -> Self {
        Self {
            wall: SystemTime::now(),
            steady: Instant::now(),
        }
    }
}

#[derive(PartialEq)]
enum WorldPhase {
    Ready,
    Loading,
    LoggedOut,
}

#[derive(Clone, Copy)]
struct HudAttempt {
    hidden: bool,
    count: u8,
    reply_by: Instant,
}

enum HudSync {
    Done,
    Waiting,
    Post(Tap, HudAttempt),
}

struct ControlState {
    started: SystemTime,
    phase: WorldPhase,
    boot: Option<u32>,
    hub: Option<FreshHub>,
    hud_attempt: Option<HudAttempt>,
    next: Option<Instant>,
    settled_at: Option<Instant>,
}

impl ControlState {
    fn new(started: SystemTime) -> Self {
        Self {
            started,
            phase: WorldPhase::Ready,
            boot: None,
            hub: None,
            hud_attempt: None,
            next: None,
            settled_at: None,
        }
    }

    fn reset_log(&mut self) {
        self.phase = WorldPhase::Ready;
        self.hub = None;
        self.settled_at = None;
    }

    fn observe(&mut self, doc: &Map<String, Value>, line: &[u8], now: Clock) {
        let started = self.started;
        let stamp =
            || publication_time(line, now.wall).filter(|at| started <= *at && *at <= now.wall);
        match doc.get("type").and_then(Value::as_str) {
            Some("hello") => {
                self.reset_log();
                if stamp().is_some() {
                    self.settled_at = Some(now.steady + HUD_SETTLE_TIME);
                }
            }
            Some("bye") => {
                self.reset_log();
                self.phase = WorldPhase::LoggedOut;
                if doc.get("boot").and_then(boot_number) == self.boot {
                    self.hud_attempt = None;
                }
            }
            Some("load") => {
                if let Some(on) = doc.get("on").and_then(Value::as_bool) {
                    self.hub = None;
                    if self.phase != WorldPhase::LoggedOut {
                        self.phase = if on {
                            WorldPhase::Loading
                        } else {
                            WorldPhase::Ready
                        };
                    }
                    if !on && stamp().is_some() {
                        self.settled_at = Some(now.steady + HUD_SETTLE_TIME);
                    }
                }
            }
            Some("hub") => {
                self.hub = None;
                let Some(stamp) = stamp().filter(|_| self.phase != WorldPhase::LoggedOut) else {
                    return;
                };
                let Ok(age) = now.wall.duration_since(stamp) else {
                    return;
                };
                if age >= FRESH_TIME {
                    return;
                }

                let hub = doc.get("hub").unwrap_or(&Value::Null);
                let boot = boot_number(&hub["boot"]);
                if boot.is_some() && boot != self.boot {
                    self.boot = boot;
                    self.hud_attempt = None;
                }
                self.hub = Some(FreshHub {
                    published: stamp,
                    expires: now.steady + FRESH_TIME - age,
                    switches: Switches::parse(hub),
                    layout: boot.and_then(|_| HudLayout::parse(hub)),
                });
            }
            _ => {}
        }
    }

    fn fresh_hub(&self, now: Clock) -> Result<&FreshHub, &'static str> {
        self.hub
            .as_ref()
            .filter(|hub| {
                self.phase == WorldPhase::Ready
                    && now.steady < hub.expires
                    && now
                        .wall
                        .duration_since(hub.published)
                        .is_ok_and(|age| age < FRESH_TIME)
            })
            .ok_or("Waiting for fresh WoW TapPad data")
    }

    fn switch_tap(&self, action: Action, now: Clock) -> Result<Tap, &'static str> {
        let hub = self.fresh_hub(now)?;
        let aim = hub
            .switches
            .as_ref()
            .map_err(|reason| *reason)?
            .aim(action)?;
        if self.next.is_some_and(|next| now.steady < next) {
            return Err("Touch transport is cooling down");
        }
        Ok(hub.tap(aim, now))
    }

    fn sync_hud(&mut self, hide: bool, now: Clock) -> HudSync {
        let Ok(hub) = self.fresh_hub(now) else {
            return HudSync::Waiting;
        };
        let Some(layout) = &hub.layout else {
            return HudSync::Waiting;
        };
        let hidden = layout.mask & HUD_BIT != 0;
        if self
            .hud_attempt
            .is_some_and(|attempt| hidden != attempt.hidden && now.steady < attempt.reply_by)
        {
            return HudSync::Waiting;
        }
        if hidden == hide {
            if !hide {
                self.hud_attempt = None;
            }
            return HudSync::Done;
        }
        let count = self
            .hud_attempt
            .filter(|attempt| attempt.hidden == hide)
            .map_or(0, |attempt| attempt.count);
        if count >= 2 || self.next.is_some_and(|next| now.steady < next) {
            return HudSync::Waiting;
        }
        let column = layout.mask ^ HUD_BIT;
        let Some(aim) = layout.row.as_ref().and_then(|row| row.aim(column).ok()) else {
            return HudSync::Waiting;
        };
        HudSync::Post(
            hub.tap(aim, now),
            HudAttempt {
                hidden: hide,
                count: count + 1,
                reply_by: now.steady + HUD_REPLY_TIME,
            },
        )
    }
}

struct FreshHub {
    published: SystemTime,
    expires: Instant,
    switches: Result<Switches, &'static str>,
    layout: Option<HudLayout>,
}

impl FreshHub {
    fn tap(&self, aim: TouchAim, now: Clock) -> Tap {
        let lifetime = POST_TIME.min(self.expires - now.steady);
        Tap {
            aim,
            published: self.published,
            expires: (now.wall + lifetime).min(self.published + FRESH_TIME),
        }
    }
}

struct Switches {
    advertised: u32,
    row: Result<TapRow, &'static str>,
}

impl Switches {
    fn parse(hub: &Value) -> Result<Self, &'static str> {
        if hub["typing"].as_bool() != Some(false) || hub["combat"].as_bool() != Some(false) {
            return Err("WoW is typing or in combat");
        }
        let switch = &hub["sw"];
        let mut advertised = 0;
        if switch["row"].as_str() == Some("uisw") {
            for action in Action::ALL {
                let column = action as u32;
                if switch["cols"][action.key()].as_u64() == Some(u64::from(column)) {
                    advertised |= 1 << column;
                }
            }
        }
        Ok(Self {
            advertised,
            row: TapRow::parse(&hub["pad"], "uisw"),
        })
    }

    fn aim(&self, action: Action) -> Result<TouchAim, &'static str> {
        let column = action as u32;
        if self.advertised & (1 << column) == 0 {
            return Err("WoW did not advertise this control");
        }
        self.row.as_ref().map_err(|reason| *reason)?.aim(column)
    }
}

struct HudLayout {
    mask: u32,
    row: Option<TapRow>,
}

impl HudLayout {
    fn parse(hub: &Value) -> Option<Self> {
        let hs = &hub["hs"];
        let pad = &hub["pad"];
        if hub["row"].as_str() != Some("ui")
            || pad["rows"]["ui"].as_u64() != Some(1)
            || integer(&pad["sizes"]["ui"], 32, 40).is_none()
            || hs["v"].as_str() != Some("hs2")
            || hs.get("c").is_some()
            || hub["pending"].as_bool() != Some(false)
        {
            return None;
        }
        let controller_hidden = match hs.get("ch") {
            None => false,
            Some(value) => value.as_bool()?,
        };
        let elements = hub["els"].as_array()?;
        if !(1..=5).contains(&elements.len()) {
            return None;
        }
        let mut seen = 0;
        let mut mask = 0;
        let mut has_hud = false;
        for element in elements {
            let bit = 1 << integer(&element["bit"], 0, 4)?;
            let hidden = element["hidden"].as_bool()?;
            if seen & bit != 0 {
                return None;
            }
            seen |= bit;
            if element["id"].as_str() == Some("hud") {
                if bit != HUD_BIT || hidden != controller_hidden {
                    return None;
                }
                has_hud = true;
            }
            if hidden {
                mask |= bit;
            }
        }
        let wanted = match hub.get("want") {
            None => mask,
            Some(value) => integer(value, 0, 31)?,
        };
        if !has_hud || (wanted ^ mask) & !HUD_BIT != 0 {
            return None;
        }
        Some(Self {
            mask,
            row: TapRow::parse(pad, "ui").ok(),
        })
    }
}

const BAD_CELL: &str = "WoW did not publish a unique TapPad cell";
const UNSAFE_CELL: &str = "TapPad cell is outside its safe band";

struct TapRow {
    width: u32,
    height: u32,
    columns: u32,
    x: f64,
    top: f64,
    cell_width: f64,
    cell_height: f64,
}

impl TapRow {
    fn parse(pad: &Value, row: &str) -> Result<Self, &'static str> {
        let get = || {
            let rows = pad["rows"].as_object()?;
            let index = integer(rows.get(row)?, 0, 55)?;
            let total = integer(&pad["cols"], 1, 40)?;
            let size = integer(&pad["sizes"][row], 1, total)?;
            let unique = rows
                .values()
                .filter(|other| other.as_u64() == Some(u64::from(index)))
                .count()
                == 1;
            (pad["v"].as_str() == Some("pad27") && unique).then_some((index, size))
        };
        let (index, columns) = get().ok_or(BAD_CELL)?;

        let dimensions = || {
            Some((
                integer(&pad["pw"], 100, 16384)?,
                integer(&pad["ph"], 100, 16384)?,
            ))
        };
        let (width, height) = dimensions().ok_or("WoW published invalid screen dimensions")?;
        let (w, h) = (f64::from(width), f64::from(height));
        let geometry = || {
            Some((
                number(&pad["x"], 0., w)?,
                number(&pad["y"], 0., h)?,
                number(&pad["cw"], 2., w)?,
                number(&pad["ch"], 2., h)?,
                number(&pad["popupTop"], 0., h)?,
            ))
        };
        let (x, y, cell_width, cell_height, popup) =
            geometry().ok_or("WoW published invalid TapPad geometry")?;
        let offset = match pad.get("off") {
            None => None,
            Some(value) => value
                .as_object()
                .ok_or("WoW published invalid TapPad offsets")?
                .get(row),
        };
        let top = match offset {
            None => y + f64::from(index) * cell_height,
            Some(value) => number(value, 0., h).ok_or(UNSAFE_CELL)?,
        };
        if top + cell_height > popup {
            return Err(UNSAFE_CELL);
        }
        Ok(Self {
            width,
            height,
            columns,
            x,
            top,
            cell_width,
            cell_height,
        })
    }

    fn aim(&self, column: u32) -> Result<TouchAim, &'static str> {
        if column >= self.columns {
            return Err(BAD_CELL);
        }
        let left = self.x + f64::from(column) * self.cell_width;
        let right = left + self.cell_width;
        if right > f64::from(self.width) {
            return Err(UNSAFE_CELL);
        }
        Ok(TouchAim {
            width: self.width,
            height: self.height,
            left,
            top: self.top,
            right,
            bottom: self.top + self.cell_height,
        })
    }
}

fn boot_number(value: &Value) -> Option<u32> {
    integer(value, 0, (1 << 30) - 1)
}

fn integer(value: &Value, first: u32, last: u32) -> Option<u32> {
    let integer = u32::try_from(value.as_u64()?).ok()?;
    (first..=last).contains(&integer).then_some(integer)
}

fn number(value: &Value, first: f64, last: f64) -> Option<f64> {
    let number = value.as_f64()?;
    (first..=last).contains(&number).then_some(number)
}

fn publication_time(line: &[u8], now: SystemTime) -> Option<SystemTime> {
    let fields = LOG_TIME.captures(line)?;
    let parse = |index: usize| {
        std::str::from_utf8(fields.get(index)?.as_bytes())
            .ok()?
            .parse::<i32>()
            .ok()
    };
    let (month, day, hour, minute, second, millis) = (
        parse(1)?,
        parse(2)?,
        parse(3)?,
        parse(4)?,
        parse(5)?,
        parse(6)?,
    );
    let local = local_time(now)?;
    (local.tm_year - 1..=local.tm_year + 1)
        .filter_map(|year| {
            [-1, 0, 1]
                .into_iter()
                .filter_map(|is_dst| {
                    let mut date = libc::tm {
                        tm_year: year,
                        tm_mon: month - 1,
                        tm_mday: day,
                        tm_hour: hour,
                        tm_min: minute,
                        tm_sec: second,
                        tm_isdst: is_dst,
                        ..local
                    };
                    // mktime converts a local calendar time and normalizes date.
                    let secs = u64::try_from(unsafe { libc::mktime(&mut date) }).ok()?;
                    if (
                        date.tm_year,
                        date.tm_mon,
                        date.tm_mday,
                        date.tm_hour,
                        date.tm_min,
                        date.tm_sec,
                    ) != (year, month - 1, day, hour, minute, second)
                    {
                        return None;
                    }
                    UNIX_EPOCH.checked_add(Duration::new(secs, millis as u32 * 1_000_000))
                })
                .min()
        })
        .min_by_key(|at| {
            at.duration_since(now)
                .unwrap_or_else(|error| error.duration())
        })
}

fn local_time(at: SystemTime) -> Option<libc::tm> {
    let seconds = at
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs()
        .try_into()
        .ok()?;
    let mut local = MaybeUninit::<libc::tm>::uninit();
    // localtime_r initializes the supplied structure on success.
    if unsafe { libc::localtime_r(&seconds, local.as_mut_ptr()) }.is_null() {
        return None;
    }
    Some(unsafe { local.assume_init() })
}

#[cfg(test)]
mod tests;

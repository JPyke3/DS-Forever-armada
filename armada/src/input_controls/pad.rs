use std::collections::VecDeque;
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Map, Value};

use crate::platform::PadButton;
use crate::world::PlayerMenu;

use super::{Clock, TapRow, TouchAim, boot_number, integer};

const VERSION: &str = "ap2";
const ROW: &str = "pause";
const RENEW: u32 = 40;
const RELEASE: u32 = 41;
const ROOM: u32 = 42;
const TOOL: u32 = 43;
const WHEEL: u32 = 44;
const CLOSE: u32 = 45;
const HOME_BAGS: u32 = 40;
const HOME_TIP: u32 = 41;
const COLUMNS: u32 = 60;
const EVENT_AGE: Duration = Duration::from_secs(2);
const RENEW_EVERY: Duration = Duration::from_secs(2);
const MAX_EVENTS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sector(u32);

impl Sector {
    pub(crate) fn from_index(index: usize) -> Option<Self> {
        (index < 8).then_some(Self(index as u32))
    }

    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PauseAction {
    SitStand,
    Emote(Sector),
}

impl PauseAction {
    fn column(self) -> u32 {
        match self {
            Self::SitStand => 0,
            Self::Emote(sector) => sector.0 + 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WheelShortcut {
    Emotes,
    SitStand,
    Trackpad,
    Keyboard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PadEvent {
    Acquired,
    Browse,
    Context,
    Touch,
    HomeBags,
    TipScroll { down: bool },
    Released,
    OpenerUp,
    Press(PadPress),
    Repeat(PadButton),
    Shortcut(WheelShortcut),
    Aim(Sector),
    Center(Sector),
    StickNeutral,
}

impl PadEvent {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let event = match (
            doc.get("event")?.as_str()?,
            doc.get("key"),
            doc.get("sector"),
        ) {
            ("acquired", None, None) => Self::Acquired,
            ("browse", None, None) => Self::Browse,
            ("touch", None, None) => Self::Touch,
            ("homebags", None, None) => Self::HomeBags,
            ("tipup", None, None) => Self::TipScroll { down: false },
            ("tipdown", None, None) => Self::TipScroll { down: true },
            ("released", None, None) => Self::Released,
            ("openerup", None, None) => Self::OpenerUp,
            ("neutral", None, None) => Self::StickNeutral,
            ("aim", None, Some(sector)) => Self::Aim(Sector(integer(sector, 0, 7)?)),
            ("center", None, Some(sector)) => Self::Center(Sector(integer(sector, 0, 7)?)),
            ("dpad", Some(key), None) => Self::Shortcut(match key.as_str()? {
                "PADDUP" => WheelShortcut::Emotes,
                "PADDDOWN" => WheelShortcut::SitStand,
                "PADDLEFT" => WheelShortcut::Trackpad,
                "PADDRIGHT" => WheelShortcut::Keyboard,
                _ => return None,
            }),
            ("repeat", Some(key), None) if key == "PADDUP" => Self::Repeat(PadButton::Up),
            ("repeat", Some(key), None) if key == "PADDDOWN" => Self::Repeat(PadButton::Down),
            ("press", Some(key), None) => Self::Press(PadPress::parse(key.as_str()?)?),
            _ => return None,
        };
        Some(event)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PadPress {
    Navigate(PadButton),
    PageLeft,
    PageRight,
    TriggerLeft,
    TriggerRight,
    Start,
    Select,
    FaceLeft,
    FaceTop,
    CancelAim,
}

impl PadPress {
    pub(super) fn parse(key: &str) -> Option<Self> {
        Some(match key {
            "PAD1" => PadPress::Navigate(PadButton::Accept),
            "PAD2" => PadPress::Navigate(PadButton::Back),
            "PADDUP" => PadPress::Navigate(PadButton::Up),
            "PADDDOWN" => PadPress::Navigate(PadButton::Down),
            "PADDLEFT" => PadPress::Navigate(PadButton::Left),
            "PADDRIGHT" => PadPress::Navigate(PadButton::Right),
            "PADLSHOULDER" => PadPress::PageLeft,
            "PADRSHOULDER" => PadPress::PageRight,
            "PADLTRIGGER" => PadPress::TriggerLeft,
            "PADRTRIGGER" => PadPress::TriggerRight,
            "PADFORWARD" => PadPress::Start,
            "PADBACK" => PadPress::Select,
            "PAD3" => PadPress::FaceLeft,
            "PAD4" => PadPress::FaceTop,
            "PADRSTICK" => PadPress::CancelAim,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PadPhase {
    Room,
    Tool,
    Wheel,
    HomeBags,
    HomeTip,
}

#[derive(Clone, Copy)]
pub(super) enum PadTap {
    Renew,
    Release,
    Close,
    Phase(PadPhase),
    Action(PauseAction),
}

impl PadTap {
    fn column(self) -> u32 {
        match self {
            Self::Renew => RENEW,
            Self::Release => RELEASE,
            Self::Close => CLOSE,
            Self::Phase(PadPhase::Room) => ROOM,
            Self::Phase(PadPhase::Tool) => TOOL,
            Self::Phase(PadPhase::Wheel) => WHEEL,
            Self::Phase(PadPhase::HomeBags) => HOME_BAGS,
            Self::Phase(PadPhase::HomeTip) => HOME_TIP,
            Self::Action(action) => action.column(),
        }
    }
}

pub(super) struct PadLayout {
    row: TapRow,
    home: Option<TapRow>,
}

impl PadLayout {
    pub(super) fn parse(hub: &Value) -> Option<Self> {
        let marker = &hub["armadapad"];
        let pad = &hub["pad"];
        if marker["v"].as_str() != Some(VERSION)
            || marker["row"].as_str() != Some(ROW)
            || pad["rows"][ROW].as_u64() != Some(10)
            || [
                ("renew", RENEW),
                ("release", RELEASE),
                ("room", ROOM),
                ("tool", TOOL),
                ("wheel", WHEEL),
                ("close", CLOSE),
            ]
            .into_iter()
            .any(|(name, col)| marker[name].as_u64() != Some(u64::from(col)))
        {
            return None;
        }
        let row = TapRow::parse(pad, ROW).ok()?;
        if row.columns != COLUMNS || row.aim(CLOSE).is_err() {
            return None;
        }
        let home = &marker["home"];
        let home = match home["row"].as_str() {
            Some("bagsort") if pad["rows"]["bagsort"] == 36 => TapRow::parse(pad, "bagsort").ok(),
            Some("bmvq") if pad["rows"]["bmvq"] == 37 => TapRow::parse(pad, "bmvq").ok(),
            _ => None,
        }
        .filter(|r| {
            home["bags"] == HOME_BAGS
                && home["tip"] == HOME_TIP
                && r.columns == 42
                && r.aim(HOME_TIP).is_ok()
        });
        Some(Self { row, home })
    }

    pub(super) fn aim(&self, tap: PadTap) -> Option<TouchAim> {
        let row = match tap {
            PadTap::Phase(PadPhase::HomeBags | PadPhase::HomeTip) => self.home.as_ref()?,
            _ => &self.row,
        };
        row.aim(tap.column()).ok()
    }
}

#[derive(Default)]
pub(super) struct PadRelay {
    events: VecDeque<PadEvent>,
    held: bool,
    pub(super) context: Option<(PlayerMenu, SystemTime)>,
    menu_seen: u32,
    tool: bool,
    seen: u32,
    next_attempt: Option<Instant>,
    lease_reset_posted: bool,
    renewed: bool,
    release: Option<(PadTap, Instant)>,
    intent: Option<(PadTap, Instant)>,
}

impl PadRelay {
    pub(super) fn observe(
        &mut self,
        doc: &Map<String, Value>,
        boot: u32,
        stamp: SystemTime,
        now: Clock,
    ) {
        if doc.get("v").and_then(Value::as_str) != Some(VERSION)
            || doc.get("boot").and_then(boot_number) != Some(boot)
            || now
                .wall
                .duration_since(stamp)
                .map_or(true, |age| age >= EVENT_AGE)
        {
            return;
        }
        let Some(n) = doc.get("n").and_then(|n| integer(n, 1, (1 << 30) - 1)) else {
            return;
        };
        let Some(event) = PadEvent::parse(doc) else {
            return;
        };
        if n <= self.seen {
            return;
        }
        self.seen = n;
        match event {
            PadEvent::Acquired | PadEvent::Browse | PadEvent::Touch | PadEvent::HomeBags
                if !self.held && !self.releasing(now.steady) =>
            {
                self.held = true;
                self.events.push_back(event);
            }
            PadEvent::Released => {
                self.end();
                self.tool = false;
                self.intent = None;
            }
            PadEvent::Acquired | PadEvent::Browse | PadEvent::Touch | PadEvent::HomeBags => {}
            _ if self.held && self.events.len() < MAX_EVENTS => self.events.push_back(event),
            _ if self.held => self.request_release(now.steady),
            _ => {}
        }
    }

    pub(super) fn menu(&mut self, capture: Option<(PlayerMenu, SystemTime)>, now: Clock) {
        if self.context.is_some() {
            self.request_close(now.steady);
        } else if let Some((menu, at)) = capture
            && let Some(n) = menu.capture
            && n > self.menu_seen
            && !self.held
            && !self.releasing(now.steady)
            && now.wall.duration_since(at).is_ok_and(|age| age < EVENT_AGE)
        {
            self.menu_seen = n;
            self.context = Some((menu, at));
            self.held = true;
            self.events.push_back(PadEvent::Context);
        }
    }

    fn end(&mut self) {
        self.context = None;
        if self.held || !self.events.is_empty() {
            self.events.clear();
            self.events.push_back(PadEvent::Released);
            self.held = false;
        }
    }

    pub(super) fn handoff(&mut self) {
        self.context = None;
        self.held = false;
        self.events.clear();
        self.intent = None;
    }

    pub(super) fn take(&mut self) -> Option<PadEvent> {
        self.events.pop_front()
    }

    pub(super) fn invalidate(&mut self, new_boot: bool) {
        self.end();
        self.tool = false;
        self.lease_reset_posted = false;
        self.renewed = false;
        self.next_attempt = None;
        self.release = None;
        self.intent = None;
        if new_boot {
            self.menu_seen = 0;
            self.seen = 0;
        }
    }

    pub(super) fn request_release(&mut self, now: Instant) {
        self.lease_reset_posted = false;
        self.renewed = false;
        self.queue_release(PadTap::Release, now);
    }

    pub(super) fn request_close(&mut self, now: Instant) {
        if !matches!(self.release, Some((PadTap::Release, deadline)) if now < deadline) {
            self.queue_release(PadTap::Close, now);
        }
    }

    fn queue_release(&mut self, command: PadTap, now: Instant) {
        self.end();
        self.intent = None;
        self.release = Some((command, now + super::POST_TIME));
        self.next_attempt = None;
    }

    pub(super) fn request(&mut self, tap: PadTap, now: Instant) {
        if matches!(tap, PadTap::Action(_)) {
            self.request_close(now);
        }
        self.intent = Some((tap, now + EVENT_AGE));
    }

    pub(super) fn tool(&self) -> bool {
        self.tool
    }

    pub(super) fn releasing(&self, now: Instant) -> bool {
        self.release.is_some_and(|(_, deadline)| now < deadline)
    }

    pub(super) fn next_tap(&mut self, renew: bool, now: Instant) -> Option<PadTap> {
        if let Some((tap, deadline)) = self.intent.take() {
            if now >= deadline {
                if matches!(
                    tap,
                    PadTap::Phase(
                        PadPhase::Room | PadPhase::Tool | PadPhase::HomeTip | PadPhase::HomeBags
                    )
                ) {
                    self.request_release(now);
                }
            } else if matches!(
                tap,
                PadTap::Phase(
                    PadPhase::Room | PadPhase::Wheel | PadPhase::HomeBags | PadPhase::HomeTip
                )
            ) && (!self.renewed || self.releasing(now))
            {
                self.intent = Some((tap, deadline));
            } else {
                return Some(tap);
            }
        }
        if (!renew && !self.releasing(now)) || self.next_attempt.is_some_and(|next| now < next) {
            return None;
        }
        self.next_attempt = Some(now + RENEW_EVERY);
        Some(
            if let Some((command, deadline)) = self.release
                && now < deadline
            {
                command
            } else if !self.lease_reset_posted {
                PadTap::Release
            } else {
                PadTap::Renew
            },
        )
    }

    pub(super) fn posted(&mut self, command: PadTap) {
        match command {
            PadTap::Renew => self.renewed = true,
            PadTap::Release => {
                self.tool = false;
                self.renewed = false;
                self.lease_reset_posted = true;
                self.release = None;
                self.next_attempt = None;
            }
            PadTap::Close => {
                self.tool = false;
                if matches!(self.release, Some((PadTap::Close, _))) {
                    self.release = None;
                    self.next_attempt = None;
                }
            }
            PadTap::Phase(phase) => self.tool = phase == PadPhase::Tool,
            PadTap::Action(_) => {}
        }
    }
}

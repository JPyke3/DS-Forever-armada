use std::collections::VecDeque;
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Map, Value};

use crate::platform::PadButton;

use super::{Clock, TapRow, TouchAim, boot_number, integer};

const VERSION: &str = "ap1";
const ROW: &str = "pause";
const RENEW: u32 = 18;
const RELEASE: u32 = 19;
const EVENT_AGE: Duration = Duration::from_secs(2);
const RENEW_EVERY: Duration = Duration::from_secs(2);
const MAX_EVENTS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PadEvent {
    Acquired,
    Released,
    Press(PadPress),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PadPress {
    Navigate(PadButton),
    PageLeft,
    PageRight,
}

#[derive(Clone, Copy)]
pub(super) enum PadTap {
    Renew,
    Release,
}

pub(super) struct PadLayout {
    renew: TouchAim,
    release: TouchAim,
}

impl PadLayout {
    pub(super) fn parse(hub: &Value) -> Option<Self> {
        let marker = &hub["armadapad"];
        let pad = &hub["pad"];
        if marker["v"].as_str() != Some(VERSION)
            || marker["row"].as_str() != Some(ROW)
            || marker["renew"].as_u64() != Some(u64::from(RENEW))
            || marker["release"].as_u64() != Some(u64::from(RELEASE))
            || pad["rows"][ROW].as_u64() != Some(10)
        {
            return None;
        }
        let row = TapRow::parse(pad, ROW).ok()?;
        Some(Self {
            renew: row.aim(RENEW).ok()?,
            release: row.aim(RELEASE).ok()?,
        })
    }

    pub(super) fn aim(&self, tap: PadTap) -> TouchAim {
        match tap {
            PadTap::Renew => self.renew,
            PadTap::Release => self.release,
        }
    }
}

#[derive(Default)]
pub(super) struct PadRelay {
    events: VecDeque<PadEvent>,
    held: bool,
    seen: u32,
    next_attempt: Option<Instant>,
    lease_reset_posted: bool,
    release_by: Option<Instant>,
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
        let event = match (doc.get("event").and_then(Value::as_str), doc.get("key")) {
            (Some("acquired"), None) => PadEvent::Acquired,
            (Some("released"), None) => PadEvent::Released,
            (Some("press"), Some(key)) => PadEvent::Press(match key.as_str() {
                Some("PAD1") => PadPress::Navigate(PadButton::Accept),
                Some("PAD2") => PadPress::Navigate(PadButton::Back),
                Some("PADDUP") => PadPress::Navigate(PadButton::Up),
                Some("PADDDOWN") => PadPress::Navigate(PadButton::Down),
                Some("PADDLEFT") => PadPress::Navigate(PadButton::Left),
                Some("PADDRIGHT") => PadPress::Navigate(PadButton::Right),
                Some("PADLSHOULDER") => PadPress::PageLeft,
                Some("PADRSHOULDER") => PadPress::PageRight,
                _ => return,
            }),
            _ => return,
        };
        if n <= self.seen {
            return;
        }
        self.seen = n;
        match event {
            PadEvent::Acquired if !self.held && self.release_by.is_none() => {
                self.held = true;
                self.events.push_back(event);
            }
            PadEvent::Released => self.end(),
            PadEvent::Press(_) if self.held && self.events.len() < MAX_EVENTS => {
                self.events.push_back(event);
            }
            _ => {}
        }
    }

    fn end(&mut self) {
        if self.held || !self.events.is_empty() {
            self.events.clear();
            self.events.push_back(PadEvent::Released);
            self.held = false;
        }
    }

    pub(super) fn take(&mut self) -> Option<PadEvent> {
        self.events.pop_front()
    }

    pub(super) fn invalidate(&mut self, new_boot: bool) {
        self.end();
        self.lease_reset_posted = false;
        self.next_attempt = None;
        self.release_by = None;
        if new_boot {
            self.seen = 0;
        }
    }

    pub(super) fn request_release(&mut self, now: Instant) {
        self.end();
        self.lease_reset_posted = false;
        self.release_by = Some(now + super::POST_TIME);
        self.next_attempt = None;
    }

    pub(super) fn releasing(&self, now: Instant) -> bool {
        self.release_by.is_some_and(|deadline| now < deadline)
    }

    pub(super) fn next_tap(&mut self, renew: bool, now: Instant) -> Option<PadTap> {
        if (!renew && !self.releasing(now)) || self.next_attempt.is_some_and(|next| now < next) {
            return None;
        }
        self.next_attempt = Some(now + RENEW_EVERY);
        Some(if !self.lease_reset_posted {
            PadTap::Release
        } else {
            PadTap::Renew
        })
    }

    pub(super) fn release_posted(&mut self) {
        self.lease_reset_posted = true;
        self.release_by = None;
        self.next_attempt = None;
    }
}

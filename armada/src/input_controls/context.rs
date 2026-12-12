use super::*;
use crate::world::{MenuEntry, PlayerMenu};

const CHANGED: &str = "That menu has changed.";
pub(crate) const UNAVAILABLE: &str = "Not available here.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    Player,
    Party(u8),
    Pet,
}

impl Unit {
    pub(crate) fn parse(unit: &str) -> Option<Self> {
        match unit {
            "player" => Some(Self::Player),
            "pet" => Some(Self::Pet),
            "party1" | "party2" | "party3" | "party4" => {
                Some(Self::Party(unit.as_bytes()[5] - b'0'))
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
enum Row {
    Quest,
    Focus,
    Party,
}

impl Row {
    fn layout(self, pad: &Value) -> Result<TapRow, &'static str> {
        let (key, index, size) = match self {
            Self::Quest => ("qact", 6, 40),
            Self::Focus => ("pfocus", 13, 33),
            Self::Party => ("party", 12, 40),
        };
        let row = TapRow::parse(pad, key)?;
        (pad["rows"][key] == index && row.columns == size)
            .then_some(row)
            .ok_or(BAD_CELL)
    }
}

impl PlayerMenu {
    pub(crate) fn valid_unit(&self) -> bool {
        let unit = self.unit.as_deref().unwrap_or_default();
        match self.source.as_deref() {
            Some("radial") => unit == "target" || matches!(Unit::parse(unit), Some(Unit::Party(_))),
            Some("party") => Unit::parse(unit).is_some(),
            None | Some("portrait") => unit == "player",
            _ => false,
        }
    }

    fn action(&self, entry: &MenuEntry) -> Option<(Row, Vec<u32>)> {
        if !entry.enabled
            || entry.title
            || !entry.sub.is_empty()
            || self.again
            || entry.app.is_some() && entry.secure.is_some()
            || !self.valid_unit()
        {
            return None;
        }
        let unit = self.unit.as_deref()?;
        let target = self.source.as_deref() == Some("radial");
        match (entry.secure_row.as_deref(), entry.secure, entry.id) {
            (None, None, Some(id @ (0..=61 | 63)))
                if entry.app.as_deref().is_none_or(|app| app == "whisper")
                    && (id != 63 || entry.confirm.is_some() && (unit == "pet" || target)) =>
            {
                let id = id as u32;
                Some((Row::Quest, vec![33 - id / 8, 33 - id % 8]))
            }
            (Some("party"), Some(col), None) if self.source.as_deref() == Some("party") => {
                let member = match Unit::parse(unit)? {
                    Unit::Player => 0,
                    Unit::Party(n) => n,
                    Unit::Pet => return None,
                };
                (col == 12 + i64::from(member)).then_some((Row::Party, vec![col as u32]))
            }
            (None | Some("pfocus"), Some(col), None) if self.focus => {
                let valid = match col {
                    0 => unit == "player",
                    1 => true,
                    2..=4 => target,
                    5 | 6 | 8 | 9 => unit == "pet" || target,
                    10..=19 => (unit == "pet" || target) && entry.auto_slot == Some(col - 9),
                    31 | 32 => entry.confirm.is_some() && !matches!(unit, "player" | "pet"),
                    _ => false,
                };
                valid.then_some((Row::Focus, vec![col as u32]))
            }
            _ => None,
        }
    }

    pub(crate) fn available(&self, entry: &MenuEntry) -> bool {
        entry.enabled
            && (entry.sub.iter().any(|child| !child.title) || self.action(entry).is_some())
    }
}

impl InputControls {
    pub(crate) fn read_menu(&mut self, unit: Unit) -> Result<(), String> {
        self.read_menu_at(unit, Clock::now())
    }

    pub(super) fn read_menu_at(&mut self, unit: Unit, now: Clock) -> Result<(), String> {
        let (row, col) = match unit {
            Unit::Player => (Row::Quest, 34),
            Unit::Party(n @ 1..=4) => (Row::Party, 17 + u32::from(n)),
            Unit::Pet => (Row::Party, 7),
            _ => return Err(UNAVAILABLE.into()),
        };
        self.post_menu(row, &[col], None, now)
    }

    pub(crate) fn run_menu(&mut self, menu: &PlayerMenu, entry: &MenuEntry) -> Result<(), String> {
        self.run_menu_at(menu, entry, Clock::now())
    }

    pub(super) fn run_menu_at(
        &mut self,
        menu: &PlayerMenu,
        entry: &MenuEntry,
        now: Clock,
    ) -> Result<(), String> {
        fn contains(rows: &[MenuEntry], pick: &MenuEntry) -> bool {
            rows.iter()
                .any(|row| row.enabled && !row.title && (row == pick || contains(&row.sub, pick)))
        }
        let (current, at) = self.state.armada_pad.context.as_ref().ok_or(CHANGED)?;
        if current != menu || !contains(&current.entries, entry) {
            return Err(CHANGED.into());
        }
        let (row, columns) = current.action(entry).ok_or(UNAVAILABLE)?;
        self.post_menu(row, &columns, Some(*at + FRESH_TIME), now)
    }

    fn post_menu(
        &mut self,
        row: Row,
        columns: &[u32],
        until: Option<SystemTime>,
        now: Clock,
    ) -> Result<(), String> {
        self.collect_reply();
        if self.pending.is_some() || self.state.setting.is_some() || self.spell_request_pending() {
            return Err("Waiting for the previous game request.".into());
        }
        let hub = self.state.fresh_hub(now)?;
        self.state.settings_ready(hub, now)?;
        if hub.pad_layout.is_none() || until.is_some_and(|at| at <= now.wall) {
            return Err(CHANGED.into());
        }
        let layout = row.layout(&hub.data["pad"])?;
        let mut taps = Vec::new();
        for &col in columns {
            let mut tap = hub.tap(layout.aim(col)?, now);
            if let Some(at) = until {
                tap.expires = tap.expires.min(at);
            }
            taps.push(tap);
        }
        let gap = if matches!(columns, [a,b] if a == b) {
            COOLDOWN
        } else {
            Duration::ZERO
        };
        self.send(
            Dispatch::TapBatch(taps, gap),
            PostOrigin::Context,
            now.steady,
        )
        .map_err(|error| error.to_string())
    }
}

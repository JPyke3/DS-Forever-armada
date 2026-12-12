use super::*;

#[derive(Default)]
struct Mirror {
    reported: Option<bool>,
    sent: Option<(bool, Instant)>,
    tries: u8,
}

impl Mirror {
    pub(super) fn observe(&mut self, value: &Value) {
        self.reported = value.as_u64().filter(|&v| v <= 1).map(|v| v == 1);
        if self.sent.is_some_and(|(on, _)| Some(on) == self.reported) {
            self.tries = 0;
        }
    }

    fn due(&self, want: bool, now: Instant) -> bool {
        if self.reported.is_none_or(|on| on == want) {
            return false;
        }
        self.sent.is_none_or(|(on, at)| {
            on != want || (self.tries < 5 && now.duration_since(at) >= Duration::from_millis(2500))
        })
    }

    fn posted(&mut self, want: bool, now: Instant) {
        if self.sent.is_some_and(|(on, _)| on != want) {
            self.tries = 0;
        }
        self.sent = Some((want, now));
        self.tries += 1;
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CombatBars {
    pub top: bool,
    pub cast: bool,
    pub swing: bool,
}

#[derive(Default)]
pub(super) struct Bars {
    numbers: Mirror,
    top: Mirror,
    cast: Mirror,
    swing: Mirror,
}

impl Bars {
    pub(super) fn observe(&mut self, dpad: &Value) {
        self.numbers.observe(&dpad["cn"]);
        self.top.observe(&dpad["ct"]);
        self.cast.observe(&dpad["cc"]);
        self.swing.observe(&dpad["cs"]);
    }
}

impl InputControls {
    pub(crate) fn sync_bars(&mut self, numbers: bool, combat: Option<CombatBars>) {
        self.sync_bars_at(numbers, combat, Clock::now());
    }

    pub(super) fn sync_bars_at(&mut self, numbers: bool, combat: Option<CombatBars>, now: Clock) {
        if !self.book_idle(now) || !matches!(self.state.quit, Quit::Idle) {
            return;
        }
        let Ok(hub) = self.state.fresh_hub(now) else {
            return;
        };
        if hub.data["typing"] != false {
            return;
        }
        let b = &self.state.bars;
        let (page, base, on) = if b.numbers.due(numbers, now.steady) {
            (0, 35, numbers)
        } else {
            let Some(CombatBars { top, cast, swing }) = combat else {
                return;
            };
            if hub.data["combat"] != false {
                return;
            }
            if b.top.due(top, now.steady) {
                (37, 22, top)
            } else if b.cast.due(top && cast, now.steady) {
                (37, 24, top && cast)
            } else if top && cast && b.swing.due(swing, now.steady) {
                (37, 26, swing)
            } else {
                return;
            }
        };
        let columns = [39, 38, page, base + u32::from(on)];
        let Ok(taps) = book::taps(hub, now, "padtab", &columns) else {
            return;
        };
        if self.post_batch(taps, PostOrigin::Hud, now.steady).is_ok() {
            let b = &mut self.state.bars;
            let mirror = match base {
                35 => &mut b.numbers,
                22 => &mut b.top,
                24 => &mut b.cast,
                _ => &mut b.swing,
            };
            mirror.posted(on, now.steady);
        }
    }

    pub(crate) fn save_cast_position(
        &mut self,
        spot: Option<[f64; 2]>,
    ) -> Result<(), &'static str> {
        self.save_cast_at(spot, Clock::now())
    }

    pub(super) fn save_cast_at(
        &mut self,
        spot: Option<[f64; 2]>,
        now: Clock,
    ) -> Result<(), &'static str> {
        let hub = self.state.fresh_hub(now)?;
        self.state.settings_ready(hub, now)?;
        if !self.book_idle(now) || !matches!(self.state.quit, Quit::Idle) {
            return Err("Waiting for the previous game request.");
        }
        let pad = &hub.data["pad"];
        let row = TapRow::parse(pad, "ui")?;
        if hub.data["castLayout"] != "cb1"
            || pad["rows"]["ui"] != 1
            || row.columns != 60
            || self.state.bars.top.reported != Some(true)
            || self.state.bars.cast.reported != Some(true)
        {
            return Err("Waiting for the top cast bar from WoW.");
        }
        let mut columns = vec![40];
        if let Some(spot) = spot {
            columns[0] = 41;
            // Two alternating banks of nine digits. Each axis has 729 stops.
            for axis in spot {
                if !(0. ..=1.).contains(&axis) {
                    return Err(BAD_CELL);
                }
                let value = (axis * 728.).round() as u32;
                for divisor in [81, 9, 1] {
                    let first = if columns.len() % 2 == 1 { 42 } else { 51 };
                    columns.push(first + value / divisor % 9);
                }
            }
        }
        let taps = columns
            .into_iter()
            .map(|col| Ok(hub.tap(row.aim(col)?, now)))
            .collect::<Result<_, &'static str>>()?;
        // TapPad ignores repeats of a cell for 250 ms. The same bank recurs every other tap.
        self.send(
            Dispatch::TapBatch(taps, Duration::from_millis(150)),
            PostOrigin::Hud,
            now.steady,
        )
        .map_err(|_| "WoW touch transport is unavailable")
    }
}

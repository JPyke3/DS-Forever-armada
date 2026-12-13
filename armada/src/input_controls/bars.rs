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
        self.tries = self.tries.saturating_add(1);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CombatBars {
    pub top: bool,
    pub cast: bool,
    pub swing: bool,
    pub app: bool,
}

#[derive(Default)]
struct Choice {
    reported: Option<i64>,
    sent: Option<(i64, Instant)>,
    tries: u8,
}

impl Choice {
    fn observe(&mut self, value: Option<i64>) {
        self.reported = value;
        if self
            .sent
            .is_some_and(|(code, _)| Some(code) == self.reported)
        {
            self.tries = 0;
        }
    }

    fn due(&self, want: i64, now: Instant) -> bool {
        if self.reported.is_none_or(|code| code == want) {
            return false;
        }
        self.sent.is_none_or(|(code, at)| {
            code != want
                || (self.tries < 5 && now.duration_since(at) >= Duration::from_millis(2500))
        })
    }

    fn posted(&mut self, want: i64, now: Instant) {
        if self.sent.is_some_and(|(code, _)| code != want) {
            self.tries = 0;
        }
        self.sent = Some((want, now));
        self.tries = self.tries.saturating_add(1);
    }
}

#[derive(Default)]
pub(super) struct Bars {
    numbers: Mirror,
    top: Mirror,
    cast: Mirror,
    swing: Mirror,
    wings: Mirror,
    glyphs: Choice,
}

impl Bars {
    pub(super) fn observe(&mut self, dpad: &Value) {
        self.numbers.observe(&dpad["cn"]);
        self.top.observe(&dpad["ct"]);
        self.cast.observe(&dpad["cc"]);
        self.swing.observe(&dpad["cs"]);
        self.wings.observe(&dpad["aw"]);
        self.glyphs
            .observe(dpad["gs"].as_i64().filter(|code| (-1..=2).contains(code)));
    }
}

enum Flag {
    Numbers,
    Top,
    Cast,
    Swing,
}

impl Flag {
    fn setting<'a>(&self, bars: &'a mut Bars) -> (&'a mut Mirror, u32, u32) {
        match self {
            Self::Numbers => (&mut bars.numbers, 0, 35),
            Self::Top => (&mut bars.top, 37, 22),
            Self::Cast => (&mut bars.cast, 37, 24),
            Self::Swing => (&mut bars.swing, 37, 26),
        }
    }
}

impl InputControls {
    pub(crate) fn sync_bars(
        &mut self,
        numbers: bool,
        combat: Option<CombatBars>,
        glyphs: Option<u32>,
    ) {
        self.sync_bars_at(numbers, combat, glyphs, Clock::now());
    }

    pub(super) fn sync_bars_at(
        &mut self,
        numbers: bool,
        combat: Option<CombatBars>,
        glyphs: Option<u32>,
        now: Clock,
    ) {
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
        let app = combat.is_some_and(|c| c.top && c.app) && b.top.reported == Some(true);
        if b.wings.due(app, now.steady)
            || app
                && b.wings.reported == Some(true)
                && b.wings.sent.is_none_or(|(on, at)| {
                    !on || now.steady.duration_since(at) >= Duration::from_secs(600)
                })
        {
            self.send_wings(app, now);
            return;
        }
        // Upstream 28a7b41c (issue 699). None is Automatic: column 13 clears padGlyphs so the
        // add-on follows the layout. 0/1/2 are Nintendo / Xbox / PlayStation (columns 10-12).
        let want = glyphs.map(i64::from).unwrap_or(-1);
        if self.state.bars.glyphs.due(want, now.steady) {
            self.send_glyphs(want, now);
            return;
        }
        let combat = combat.filter(|_| hub.data["combat"] == false);
        let options = [
            (Flag::Numbers, Some(numbers)),
            (Flag::Top, combat.map(|c| c.top)),
            (Flag::Cast, combat.map(|c| c.top && c.cast)),
            (
                Flag::Swing,
                combat.filter(|c| c.top && c.cast).map(|c| c.swing),
            ),
        ];
        for (flag, on) in options {
            let Some(on) = on else { continue };
            let (mirror, page, base) = flag.setting(&mut self.state.bars);
            if !mirror.due(on, now.steady) {
                continue;
            }
            let columns = [39, 38, page, base + u32::from(on)];
            let Ok(hub) = self.state.fresh_hub(now) else {
                return;
            };
            let Ok(taps) = book::taps(hub, now, "padtab", &columns) else {
                return;
            };
            if self.post_batch(taps, PostOrigin::Hud, now.steady).is_ok() {
                flag.setting(&mut self.state.bars).0.posted(on, now.steady);
            }
            return;
        }
    }

    fn send_wings(&mut self, on: bool, now: Clock) {
        let Ok(hub) = self.state.fresh_hub(now) else {
            return;
        };
        if hub.data["typing"] != false {
            return;
        }
        let Ok(taps) = book::taps(hub, now, "padtab", &[39, 38, 0, 33, u32::from(on)]) else {
            return;
        };
        // Returning the lease visits column 0 twice, with column 33 between.
        // Like the Legacy door, leave >250 ms between visits to the same cell.
        let gap = if on {
            Duration::ZERO
        } else {
            Duration::from_millis(150)
        };
        if self
            .send(Dispatch::TapBatch(taps, gap), PostOrigin::Hud, now.steady)
            .is_ok()
        {
            self.state.bars.wings.posted(on, now.steady);
        }
    }

    fn send_glyphs(&mut self, want: i64, now: Clock) {
        let Ok(hub) = self.state.fresh_hub(now) else {
            return;
        };
        if hub.data["typing"] != false {
            return;
        }
        let column = if want < 0 { 13 } else { 10 + want as u32 };
        let Ok(taps) = book::taps(hub, now, "padtab", &[39, 38, 0, 33, column]) else {
            return;
        };
        if self.post_batch(taps, PostOrigin::Hud, now.steady).is_ok() {
            self.state.bars.glyphs.posted(want, now.steady);
        }
    }

    pub(crate) fn release_wings(&mut self) -> bool {
        self.collect_reply();
        let now = Clock::now();
        let wings = &self.state.bars.wings;
        if wings.sent.is_none()
            || self.state.fresh_hub(now).is_err()
            || !matches!(self.state.quit, Quit::Idle)
        {
            return true;
        }
        if !self.book_idle(now) {
            return false;
        }
        if wings.sent.is_some_and(|(on, _)| on) || wings.due(false, now.steady) {
            self.send_wings(false, now);
            return false;
        }
        wings.reported != Some(true) || wings.tries >= 5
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

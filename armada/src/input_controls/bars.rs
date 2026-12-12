use super::*;

#[derive(Default)]
pub(super) struct Mirror {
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

impl InputControls {
    pub(crate) fn sync_numbers(&mut self, on: bool) {
        self.sync_numbers_at(on, Clock::now());
    }

    pub(super) fn sync_numbers_at(&mut self, on: bool, now: Clock) {
        if !self.state.numbers.due(on, now.steady)
            || !self.book_idle(now)
            || !matches!(self.state.quit, Quit::Idle)
        {
            return;
        }
        let Ok(hub) = self.state.fresh_hub(now) else {
            return;
        };
        if hub.data["typing"] != false {
            return;
        }
        let columns = [39, 38, 0, 35 + u32::from(on)];
        let Ok(taps) = book::taps(hub, now, "padtab", &columns) else {
            return;
        };
        if self.post_batch(taps, PostOrigin::Hud, now.steady).is_ok() {
            self.state.numbers.posted(on, now.steady);
        }
    }
}

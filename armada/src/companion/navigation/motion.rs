use std::time::{Duration, Instant};

pub(in crate::companion) struct Motion {
    span: Duration,
    started: Option<Instant>,
    from: f32,
    target: f32,
    value: f32,
}

impl Motion {
    pub(in crate::companion) fn new(milliseconds: u64, value: f32) -> Self {
        Self {
            span: Duration::from_millis(milliseconds),
            started: None,
            from: value,
            target: value,
            value,
        }
    }

    pub(super) fn travel(&mut self, target: f32, now: Instant, animate: bool) {
        self.tick(now);
        if !animate {
            self.value = target;
            self.started = None;
        } else if self.target != target {
            self.started = (self.value != target).then_some(now);
            self.from = self.value;
        }
        self.target = target;
    }

    pub(in crate::companion) fn replay(&mut self, animate: bool) {
        let now = Instant::now();
        self.travel(0., now, false);
        self.travel(1., now, animate);
    }

    pub(in crate::companion) fn moving(&self) -> bool {
        self.started.is_some()
    }

    pub(in crate::companion) fn tick(&mut self, now: Instant) {
        let Some(started) = self.started else { return };
        let elapsed = now.saturating_duration_since(started);
        if elapsed >= self.span {
            self.value = self.target;
            self.started = None;
        } else {
            let t = elapsed.as_secs_f32() / self.span.as_secs_f32();
            self.value = self.target + (self.from - self.target) * (1. - t).powi(3);
        }
    }

    pub(in crate::companion) fn eased(&self) -> f32 {
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverse_in_flight_then_finish_or_snap() {
        let mut wing = Motion::new(400, 0.);
        let start = Instant::now();
        wing.travel(1., start, true);
        let turn = start + Duration::from_millis(100);
        wing.tick(turn);
        let mid = wing.eased();
        assert!(mid > 0.5 && mid < 1.);
        wing.travel(0., turn, true);
        assert_eq!(wing.eased(), mid);
        wing.tick(turn + Duration::from_millis(25));
        assert!(wing.eased() < mid);
        wing.tick(turn + Duration::from_millis(400));
        assert_eq!(wing.eased(), 0.);
        assert!(!wing.moving());
        wing.replay(false);
        assert_eq!(wing.eased(), 1.);
        assert!(!wing.moving());
    }
}

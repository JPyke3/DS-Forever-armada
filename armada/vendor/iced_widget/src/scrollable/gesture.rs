use crate::core::time::{Duration, Instant};
use crate::core::{touch, Point, Vector};

const DRAG_THRESHOLD: f32 = 6.0;
const RELEASE_TIMEOUT: Duration = Duration::from_millis(80);
const MAX_SPEED: f32 = 2400.0;
const STOP_SPEED: f32 = 20.0;
const DECAY: f32 = 10.0;

#[derive(Debug, Clone, Copy)]
pub(super) struct Contact {
    pub id: touch::Finger,
    pub phase: Phase,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Phase {
    Pending { origin: Point, pressed_at: Instant },
    Dragging(Drag),
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Drag {
    position: Point,
    last_move: Instant,
    velocity: Vector,
}

impl Drag {
    pub fn new(position: Point, now: Instant) -> Self {
        Self {
            position,
            last_move: now,
            velocity: Vector::ZERO,
        }
    }

    pub fn move_to(
        &mut self,
        position: Point,
        now: Instant,
        project: impl FnOnce(Vector) -> Vector,
    ) -> Vector {
        let delta = project(self.position - position);
        let elapsed = now.saturating_duration_since(self.last_move);
        // Native events can arrive in a single batch without individual timestamps.
        let seconds = elapsed.as_secs_f32().max(0.008);
        let sample = delta * seconds.recip();
        let velocity = if elapsed > RELEASE_TIMEOUT {
            sample
        } else {
            self.velocity * 0.35 + sample * 0.65
        };
        let speed = velocity.x.hypot(velocity.y);

        self.position = position;
        self.last_move = now;
        self.velocity = if speed > MAX_SPEED {
            velocity * (MAX_SPEED / speed)
        } else {
            velocity
        };

        delta
    }

    pub fn release(self, now: Instant) -> Vector {
        if now.saturating_duration_since(self.last_move) <= RELEASE_TIMEOUT {
            self.velocity
        } else {
            Vector::ZERO
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Fling {
    velocity: Vector,
    last_frame: Instant,
}

impl Fling {
    pub fn new(velocity: Vector, now: Instant) -> Option<Self> {
        (velocity.x.hypot(velocity.y) >= STOP_SPEED).then_some(Self {
            velocity,
            last_frame: now,
        })
    }

    pub fn step(self, now: Instant) -> (Vector, Vector) {
        let seconds =
            now.saturating_duration_since(self.last_frame).as_secs_f32();
        let exponent = -DECAY * seconds;
        let delta = self.velocity * (-exponent.exp_m1() / DECAY);
        let velocity = self.velocity * exponent.exp();

        (delta, velocity)
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Axes {
    pub x: f32,
    pub y: f32,
}

impl Axes {
    pub fn accepts(self, motion: Vector) -> bool {
        let x = motion.x.abs();
        let y = motion.y.abs();

        x.hypot(y) >= DRAG_THRESHOLD
            && ((self.x > 0.0 && (self.y > 0.0 || x >= y))
                || (self.y > 0.0 && y >= x))
    }

    pub fn project(self, delta: Vector) -> Vector {
        Vector::new(
            if self.x > 0.0 { delta.x } else { 0.0 },
            if self.y > 0.0 { delta.y } else { 0.0 },
        )
    }

    pub fn limit(self, offset: Vector, velocity: Vector) -> Vector {
        fn at_bound(offset: f32, max: f32, velocity: f32) -> f32 {
            if max == 0.0
                || (offset <= 0.0 && velocity < 0.0)
                || (offset >= max && velocity > 0.0)
            {
                0.0
            } else {
                velocity
            }
        }

        Vector::new(
            at_bound(offset.x, self.x, velocity.x),
            at_bound(offset.y, self.y, velocity.y),
        )
    }
}

pub(super) fn position(event: touch::Event) -> (touch::Finger, Point) {
    use touch::Event::*;
    match event {
        FingerPressed { id, position }
        | FingerMoved { id, position }
        | FingerLifted { id, position }
        | FingerLost { id, position } => (id, position),
    }
}

pub(super) fn translate(event: touch::Event, by: Vector) -> touch::Event {
    use touch::Event::*;
    match event {
        FingerPressed { id, position } => FingerPressed {
            id,
            position: position + by,
        },
        FingerMoved { id, position } => FingerMoved {
            id,
            position: position + by,
        },
        FingerLifted { id, position } => FingerLifted {
            id,
            position: position + by,
        },
        FingerLost { id, position } => FingerLost {
            id,
            position: position + by,
        },
    }
}

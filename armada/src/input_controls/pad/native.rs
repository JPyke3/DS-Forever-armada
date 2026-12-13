use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use evdev::{
    AbsoluteAxisCode as Axis, EventSummary, InputEvent, KeyCode as Key, SynchronizationCode,
};

use crate::platform::{PadButton, PadModifiers, TriggerLayer};

use super::{PadEvent, PadPhase, PadPress, Sector, WheelShortcut};

const REPEAT_DELAY: Duration = Duration::from_millis(400);
const REPEAT_INTERVAL: Duration = Duration::from_millis(150);
const AIM_LATCH: Duration = Duration::from_millis(90);
const DEAD_IN: f64 = 0.60;
const DEAD_OUT: f64 = 0.45;
const NEUTRAL: f64 = 0.30;
const SECTOR_WIDTH: f64 = 45.0;
const AIM_HYSTERESIS: f64 = 10.0;
const TRIGGER_IN: i32 = 128;
const TRIGGER_OUT: i32 = 102;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Session {
    #[default]
    Idle,
    Opening,
    Active,
    Released,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    Key(Key),
    Axis(Axis),
}

struct DpadHold {
    button: PadButton,
    repeat_at: Instant,
}

#[derive(Default)]
pub(crate) struct NativePad {
    session: Session,
    phase: Option<PadPhase>,
    held: HashMap<Source, PadPress>,
    dpad: Option<DpadHold>,
    sticks: Sticks,
    events: VecDeque<PadEvent>,
}

impl NativePad {
    /// Pass the complete Xbox evdev stream, including SYN_REPORT.
    /// The stream starts at the opening Start or Select press. Reset when ownership ends.
    pub(crate) fn input(
        &mut self,
        event: InputEvent,
        phase: Option<PadPhase>,
        now: Instant,
    ) -> Option<PadEvent> {
        if self.phase != phase {
            self.phase = phase;
            self.dpad = None;
            self.sticks.aim = None;
        }
        let next = match (self.session, event.destructure()) {
            (Session::Released, _) => None,
            (Session::Idle, EventSummary::Key(_, Key::BTN_START, 1)) => {
                self.held
                    .insert(Source::Key(Key::BTN_START), PadPress::Start);
                self.session = Session::Opening;
                Some(PadEvent::Acquired)
            }
            (Session::Idle, EventSummary::Key(_, Key::BTN_SELECT, 1)) => {
                self.held
                    .insert(Source::Key(Key::BTN_SELECT), PadPress::Select);
                self.session = Session::Active;
                Some(PadEvent::Browse)
            }
            (Session::Idle, _) => None,
            (_, EventSummary::Key(_, Key::BTN_THUMBL, 1)) if phase == Some(PadPhase::Wheel) => {
                Some(PadEvent::Press(PadPress::Select))
            }
            (_, EventSummary::Key(_, key, value @ (0 | 1))) => key_press(key)
                .and_then(|press| self.edge(Source::Key(key), (value == 1).then_some(press), now)),
            (_, EventSummary::AbsoluteAxis(_, axis, value)) => self.axis(axis, value, now),
            (_, EventSummary::Synchronization(_, SynchronizationCode::SYN_REPORT, _)) => {
                self.sticks
                    .sample(phase == Some(PadPhase::Wheel), now, &mut self.events);
                None
            }
            _ => None,
        };
        self.events.extend(next);
        self.events.pop_front()
    }

    /// Drain queued events before repeating a held direction in the last supplied phase.
    pub(crate) fn repeat(&mut self, now: Instant) -> Option<PadEvent> {
        if let Some(event) = self.events.pop_front() {
            return Some(event);
        }
        let hold = self.dpad.as_mut()?;
        if self.phase == Some(PadPhase::Room)
            && matches!(hold.button, PadButton::Up | PadButton::Down)
            && now >= hold.repeat_at
        {
            hold.repeat_at = now + REPEAT_INTERVAL;
            Some(PadEvent::Repeat(hold.button))
        } else {
            None
        }
    }

    pub(crate) fn modifiers(&self) -> PadModifiers {
        let down = |button| self.held.values().any(|&held| held == button);
        PadModifiers {
            triggers: TriggerLayer::from_held(
                down(PadPress::TriggerLeft),
                down(PadPress::TriggerRight),
            ),
            shoulders: [down(PadPress::PageLeft), down(PadPress::PageRight)],
        }
    }

    fn axis(&mut self, axis: Axis, value: i32, now: Instant) -> Option<PadEvent> {
        use PadButton::{Down, Left, Right, Up};
        let source = Source::Axis(axis);
        let next = match axis {
            Axis::ABS_HAT0X => hat(value, Left, Right),
            Axis::ABS_HAT0Y => hat(value, Up, Down),
            Axis::ABS_Z | Axis::ABS_RZ => {
                let threshold = if self.held.contains_key(&source) {
                    TRIGGER_OUT
                } else {
                    TRIGGER_IN
                };
                (value >= threshold).then_some(match axis {
                    Axis::ABS_Z => PadPress::TriggerLeft,
                    _ => PadPress::TriggerRight,
                })
            }
            _ => {
                let (side, component) = match axis {
                    Axis::ABS_X => (0, 0),
                    Axis::ABS_Y => (0, 1),
                    Axis::ABS_RX => (1, 0),
                    Axis::ABS_RY => (1, 1),
                    _ => return None,
                };
                self.sticks.axis(side, component, value);
                return None;
            }
        };
        self.edge(source, next, now)
    }

    fn edge(&mut self, source: Source, next: Option<PadPress>, now: Instant) -> Option<PadEvent> {
        let previous = match next {
            Some(press) => self.held.insert(source, press),
            None => self.held.remove(&source),
        };
        if previous == next {
            return None;
        }
        if let Some(press) = next {
            if let Some(PadPress::Navigate(previous_direction)) = previous
                && self
                    .dpad
                    .as_ref()
                    .is_some_and(|hold| hold.button == previous_direction)
            {
                self.dpad = None;
            }
            if self
                .held
                .iter()
                .any(|(&other, &held)| other != source && held == press)
            {
                return None;
            }
            return self.press(press, now);
        }
        let press = previous?;
        if self.held.values().any(|&held| held == press) {
            return None;
        }
        self.lift(press)
    }

    fn release(&mut self) -> Option<PadEvent> {
        self.session = Session::Released;
        self.dpad = None;
        Some(PadEvent::Released)
    }

    fn press(&mut self, press: PadPress, now: Instant) -> Option<PadEvent> {
        use PadButton::{Accept, Back};
        use PadPress::*;
        let wheel = self.phase == Some(PadPhase::Wheel);
        match press {
            Select => self.release(),
            Start if wheel => self.release(),
            Navigate(Accept | Back) => None,
            Navigate(button) if self.phase.is_some() => {
                self.dpad = Some(DpadHold {
                    button,
                    repeat_at: now + REPEAT_DELAY,
                });
                (!wheel).then_some(PadEvent::Press(press))
            }
            Navigate(_) => None,
            TriggerLeft | TriggerRight if wheel => None,
            CancelAim if !wheel => None,
            _ => self.phase.map(|_| PadEvent::Press(press)),
        }
    }

    fn lift(&mut self, press: PadPress) -> Option<PadEvent> {
        use PadButton::{Accept, Back, Down, Left, Right, Up};
        match press {
            PadPress::Start if self.session == Session::Opening => {
                self.session = Session::Active;
                Some(PadEvent::OpenerUp)
            }
            PadPress::Navigate(Accept | Back) => self.phase.map(|_| PadEvent::Press(press)),
            PadPress::Navigate(button)
                if self.dpad.as_ref().is_some_and(|hold| hold.button == button) =>
            {
                self.dpad = None;
                (self.phase == Some(PadPhase::Wheel)).then(|| {
                    PadEvent::Shortcut(match button {
                        Up => WheelShortcut::Emotes,
                        Down => WheelShortcut::SitStand,
                        Left => WheelShortcut::Trackpad,
                        Right => WheelShortcut::Keyboard,
                        Accept | Back => unreachable!(),
                    })
                })
            }
            _ => None,
        }
    }
}

fn key_press(key: Key) -> Option<PadPress> {
    use PadPress::*;
    Some(match key {
        Key::BTN_START => Start,
        Key::BTN_SELECT => Select,
        Key::BTN_SOUTH => Navigate(PadButton::Accept),
        Key::BTN_EAST => Navigate(PadButton::Back),
        // Xbox reports X and Y using Linux's BTN_NORTH and BTN_WEST aliases.
        Key::BTN_NORTH => FaceLeft,
        Key::BTN_WEST => FaceTop,
        Key::BTN_TL => PageLeft,
        Key::BTN_TR => PageRight,
        Key::BTN_TL2 => TriggerLeft,
        Key::BTN_TR2 => TriggerRight,
        Key::BTN_THUMBR => CancelAim,
        Key::BTN_DPAD_UP => Navigate(PadButton::Up),
        Key::BTN_DPAD_DOWN => Navigate(PadButton::Down),
        Key::BTN_DPAD_LEFT => Navigate(PadButton::Left),
        Key::BTN_DPAD_RIGHT => Navigate(PadButton::Right),
        _ => return None,
    })
}

fn hat(value: i32, low: PadButton, high: PadButton) -> Option<PadPress> {
    match value.signum() {
        -1 => Some(PadPress::Navigate(low)),
        1 => Some(PadPress::Navigate(high)),
        _ => None,
    }
}

#[derive(Default)]
struct Sticks {
    axes: [[f64; 2]; 2],
    moved: [bool; 2],
    last: usize,
    deflected: bool,
    aim: Option<StickAim>,
}

struct StickAim {
    side: usize,
    pointed: Sector,
    since: Instant,
    stable: Option<Sector>,
}

impl Sticks {
    fn axis(&mut self, side: usize, axis: usize, value: i32) {
        let value = (f64::from(value) / 32767.0).clamp(-1.0, 1.0);
        if self.axes[side][axis] != value {
            self.axes[side][axis] = value;
            self.moved[side] = true;
            self.last = side;
        }
    }

    fn sample(&mut self, wheel: bool, now: Instant, events: &mut VecDeque<PadEvent>) {
        let moved = std::mem::take(&mut self.moved);
        if !moved.into_iter().any(|changed| changed) {
            return;
        }
        let magnitude = self.axes.map(|[x, y]| x.hypot(y));
        if wheel
            && let Some(side) = [self.last, 1 - self.last]
                .into_iter()
                .find(|&side| moved[side] && magnitude[side] >= DEAD_IN)
                .or_else(|| self.aim.as_ref().map(|aim| aim.side))
            && moved[side]
        {
            events.extend(self.point(side, magnitude[side], now));
        }
        let deflected = magnitude.into_iter().any(|m| m >= NEUTRAL);
        if self.deflected && !deflected {
            events.push_back(PadEvent::StickNeutral);
        }
        self.deflected = deflected;
    }

    fn point(&mut self, side: usize, magnitude: f64, now: Instant) -> Option<PadEvent> {
        let previous = self.aim.take();
        if magnitude < DEAD_OUT {
            let aim = previous?;
            let sector = if now.duration_since(aim.since) < AIM_LATCH {
                aim.stable.unwrap_or(aim.pointed)
            } else {
                aim.pointed
            };
            return Some(PadEvent::Center(sector));
        }
        if magnitude < DEAD_IN {
            self.aim = previous;
            return None;
        }

        let [x, y] = self.axes[side];
        let angle = x.atan2(-y).to_degrees();
        let half_sector = SECTOR_WIDTH / 2.0;
        let index = ((angle + half_sector) / SECTOR_WIDTH).floor() as i32;
        let sector = Sector(index.rem_euclid(8) as u32);
        let same_stick = previous.as_ref().filter(|aim| aim.side == side);
        if let Some(aim) = same_stick {
            let direction = f64::from(aim.pointed.0) * SECTOR_WIDTH;
            let delta = (angle - direction + 180.0).rem_euclid(360.0) - 180.0;
            if delta.abs() <= half_sector + AIM_HYSTERESIS {
                self.aim = previous;
                return None;
            }
        }
        let stable = same_stick.and_then(|aim| {
            if now.duration_since(aim.since) >= AIM_LATCH {
                Some(aim.pointed)
            } else {
                aim.stable
            }
        });
        self.aim = Some(StickAim {
            side,
            pointed: sector,
            since: now,
            stable,
        });
        (previous.is_none_or(|aim| aim.pointed != sector)).then_some(PadEvent::Aim(sector))
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use evdev::{
        AbsoluteAxisCode as Axis, AbsoluteAxisEvent, KeyCode as Key, KeyEvent, SynchronizationCode,
        SynchronizationEvent,
    };

    use crate::input_controls::{NativePad, PadEvent, PadPhase, PadPress, WheelShortcut};
    use crate::platform::{PadButton, PadModifiers, TriggerLayer};

    use super::Sector;
    use PadButton::{Accept, Back, Down, Left, Right, Up};
    use PadEvent::{
        Acquired, Aim, Browse, Center, OpenerUp, Press, Released, Repeat, Shortcut, StickNeutral,
    };
    use PadPhase::{Room, Tool, Wheel};
    use PadPress::Navigate;

    struct Controller {
        pad: NativePad,
        phase: Option<PadPhase>,
        now: Instant,
    }

    impl Controller {
        fn new() -> Self {
            Self {
                pad: NativePad::default(),
                phase: None,
                now: Instant::now(),
            }
        }

        fn entered(phase: PadPhase) -> Self {
            let mut pad = Self::new();
            if phase == Wheel {
                assert_eq!(pad.key(Key::BTN_START, 1), Some(Acquired));
                pad.phase = Some(Wheel);
                assert_eq!(pad.key(Key::BTN_START, 0), Some(OpenerUp));
            } else {
                assert_eq!(pad.key(Key::BTN_SELECT, 1), Some(Browse));
                pad.phase = Some(phase);
                assert_eq!(pad.key(Key::BTN_SELECT, 0), None);
            }
            pad
        }

        fn key(&mut self, key: Key, value: i32) -> Option<PadEvent> {
            self.pad
                .input(KeyEvent::new(key, value).into(), self.phase, self.now)
        }

        fn axis(&mut self, axis: Axis, value: i32) -> Option<PadEvent> {
            self.pad.input(
                AbsoluteAxisEvent::new(axis, value).into(),
                self.phase,
                self.now,
            )
        }

        fn stick(&mut self, [horizontal, vertical]: [Axis; 2], x: i32, y: i32) -> Option<PadEvent> {
            assert_eq!(self.axis(horizontal, x), None);
            assert_eq!(self.axis(vertical, y), None);
            self.pad.input(
                SynchronizationEvent::new(SynchronizationCode::SYN_REPORT, 0).into(),
                self.phase,
                self.now,
            )
        }

        fn repeat_after(&mut self, millis: u64) -> Option<PadEvent> {
            self.now += Duration::from_millis(millis);
            self.pad.repeat(self.now)
        }
    }

    const LEFT_STICK: [Axis; 2] = [Axis::ABS_X, Axis::ABS_Y];
    const RIGHT_STICK: [Axis; 2] = [Axis::ABS_RX, Axis::ABS_RY];

    #[test]
    fn start_opens_on_press_and_signals_one_opener_release_even_while_entering() {
        let mut pad = Controller::new();
        assert_eq!(pad.key(Key::BTN_START, 0), None);
        assert_eq!(pad.key(Key::BTN_START, 2), None);
        assert_eq!(pad.key(Key::BTN_START, 1), Some(Acquired));
        assert_eq!(pad.key(Key::BTN_START, 1), None);
        assert_eq!(pad.key(Key::BTN_START, 2), None);
        assert_eq!(pad.key(Key::BTN_START, 0), Some(OpenerUp));
        assert_eq!(pad.key(Key::BTN_START, 0), None);
        pad.phase = Some(Wheel);
        assert_eq!(pad.key(Key::BTN_START, 1), Some(Released));
        assert_eq!(pad.key(Key::BTN_START, 0), None);
        assert_eq!(pad.key(Key::BTN_START, 1), None);
    }

    #[test]
    fn select_browses_then_releases_and_start_routes_to_each_active_phase() {
        let mut entering = Controller::new();
        assert_eq!(entering.key(Key::BTN_SELECT, 1), Some(Browse));
        assert_eq!(entering.key(Key::BTN_SELECT, 2), None);
        assert_eq!(entering.key(Key::BTN_SELECT, 0), None);
        assert_eq!(entering.key(Key::BTN_SELECT, 1), Some(Released));
        for phase in [Room, Tool, Wheel] {
            let mut pad = Controller::entered(phase);
            if phase != Wheel {
                assert_eq!(pad.key(Key::BTN_START, 1), Some(Press(PadPress::Start)));
                assert_eq!(pad.key(Key::BTN_START, 1), None);
                assert_eq!(pad.key(Key::BTN_START, 2), None);
                assert_eq!(pad.key(Key::BTN_START, 0), None);
            }
            assert_eq!(pad.key(Key::BTN_SELECT, 1), Some(Released));
            assert_eq!(pad.repeat_after(1000), None);
        }
    }

    #[test]
    fn accept_and_back_require_a_press_and_fire_once_on_lift() {
        let mut pad = Controller::entered(Room);
        for (key, button) in [(Key::BTN_SOUTH, Accept), (Key::BTN_EAST, Back)] {
            for value in [0, 1, 1, 2] {
                assert_eq!(pad.key(key, value), None);
            }
            assert_eq!(pad.key(key, 0), Some(Press(Navigate(button))));
            assert_eq!(pad.key(key, 0), None);
        }
    }

    #[test]
    fn routed_shoulders_keep_their_page_presses_while_reporting_held_buttons() {
        let mut pad = Controller::entered(Room);
        assert_eq!(pad.key(Key::BTN_TL, 1), Some(Press(PadPress::PageLeft)));
        assert_eq!(pad.key(Key::BTN_TR, 1), Some(Press(PadPress::PageRight)));
        assert_eq!(pad.pad.modifiers().shoulders, [true, true]);
        assert_eq!(pad.pad.modifiers().triggers, TriggerLayer::Base);
        assert_eq!(pad.key(Key::BTN_TR, 0), None);
        assert_eq!(pad.pad.modifiers().shoulders, [true, false]);
        assert_eq!(pad.key(Key::BTN_TL, 0), None);
        assert_eq!(pad.pad.modifiers(), PadModifiers::default());
    }

    #[test]
    fn xbox_face_bumper_stick_click_and_trigger_edges_keep_their_logical_bindings() {
        let mut pad = Controller::entered(Wheel);
        for (key, press) in [
            (Key::BTN_NORTH, PadPress::FaceLeft),
            (Key::BTN_WEST, PadPress::FaceTop),
            (Key::BTN_TL, PadPress::PageLeft),
            (Key::BTN_TR, PadPress::PageRight),
            (Key::BTN_THUMBR, PadPress::CancelAim),
        ] {
            assert_eq!(pad.key(key, 1), Some(Press(press)));
            assert_eq!(pad.key(key, 2), None);
            assert_eq!(pad.key(key, 0), None);
        }

        pad.phase = Some(Tool);
        for (axis, key, press) in [
            (Axis::ABS_Z, Key::BTN_TL2, PadPress::TriggerLeft),
            (Axis::ABS_RZ, Key::BTN_TR2, PadPress::TriggerRight),
        ] {
            assert_eq!(pad.axis(axis, 127), None);
            assert_eq!(pad.axis(axis, 128), Some(Press(press)));
            assert_eq!(pad.axis(axis, 110), None);
            assert_eq!(pad.axis(axis, 170), None);
            assert_eq!(pad.key(key, 1), None);
            assert_eq!(pad.axis(axis, 0), None);
            assert_eq!(pad.axis(axis, 128), None);
            assert_eq!(pad.key(key, 0), None);
            assert_eq!(pad.axis(axis, 0), None);
            assert_eq!(pad.key(key, 1), Some(Press(press)));
            assert_eq!(pad.key(key, 0), None);
        }
    }

    #[test]
    fn wheel_dpad_shortcuts_fire_on_logical_release_and_hats_can_reverse() {
        let mut pad = Controller::entered(Wheel);
        for (key, axis, value, shortcut) in [
            (Key::BTN_DPAD_UP, Axis::ABS_HAT0Y, -1, WheelShortcut::Emotes),
            (
                Key::BTN_DPAD_DOWN,
                Axis::ABS_HAT0Y,
                1,
                WheelShortcut::SitStand,
            ),
            (
                Key::BTN_DPAD_LEFT,
                Axis::ABS_HAT0X,
                -1,
                WheelShortcut::Trackpad,
            ),
            (
                Key::BTN_DPAD_RIGHT,
                Axis::ABS_HAT0X,
                1,
                WheelShortcut::Keyboard,
            ),
        ] {
            assert_eq!(pad.key(key, 1), None);
            assert_eq!(pad.axis(axis, value), None);
            assert_eq!(pad.repeat_after(700), None);
            assert_eq!(pad.key(key, 0), None);
            assert_eq!(pad.axis(axis, 0), Some(Shortcut(shortcut)));
            assert_eq!(pad.axis(axis, 0), None);
        }
        assert_eq!(pad.axis(Axis::ABS_HAT0X, -1), None);
        assert_eq!(pad.axis(Axis::ABS_HAT0X, 1), None);
        assert_eq!(
            pad.axis(Axis::ABS_HAT0X, 0),
            Some(Shortcut(WheelShortcut::Keyboard))
        );
    }

    #[test]
    fn rooms_repeat_only_the_latest_vertical_direction_without_catching_up() {
        let mut pad = Controller::entered(Room);
        assert_eq!(pad.key(Key::BTN_DPAD_UP, 1), Some(Press(Navigate(Up))));
        assert_eq!(pad.axis(Axis::ABS_HAT0Y, -1), None);
        assert_eq!(pad.repeat_after(399), None);
        assert_eq!(pad.key(Key::BTN_DPAD_UP, 2), None);
        assert_eq!(pad.repeat_after(1), Some(Repeat(Up)));
        assert_eq!(pad.repeat_after(900), Some(Repeat(Up)));
        assert_eq!(pad.repeat_after(0), None);
        assert_eq!(pad.repeat_after(149), None);
        assert_eq!(pad.repeat_after(1), Some(Repeat(Up)));
        assert_eq!(pad.key(Key::BTN_DPAD_UP, 0), None);
        assert_eq!(pad.axis(Axis::ABS_HAT0Y, 1), Some(Press(Navigate(Down))));
        assert_eq!(pad.repeat_after(399), None);
        assert_eq!(pad.repeat_after(1), Some(Repeat(Down)));
        assert_eq!(pad.key(Key::BTN_DPAD_LEFT, 1), Some(Press(Navigate(Left))));
        assert_eq!(pad.repeat_after(400), None);
        assert_eq!(pad.axis(Axis::ABS_HAT0Y, 0), None);
        assert_eq!(pad.axis(Axis::ABS_HAT0Y, 1), Some(Press(Navigate(Down))));
        pad.phase = Some(Tool);
        assert_eq!(pad.axis(Axis::ABS_HAT0X, 1), Some(Press(Navigate(Right))));
        assert_eq!(pad.key(Key::BTN_DPAD_UP, 1), Some(Press(Navigate(Up))));
        assert_eq!(pad.repeat_after(1000), None);
    }

    #[test]
    fn sticks_sample_complete_frames_and_point_clockwise_from_up() {
        for axes in [LEFT_STICK, RIGHT_STICK] {
            let mut pad = Controller::entered(Wheel);
            assert_eq!(pad.stick(axes, 8000, -8000), None);
            assert_eq!(pad.stick(axes, 25000, -25000), Some(Aim(Sector(1))));
            assert_eq!(pad.stick(axes, 24500, -23000), None);
            assert_eq!(pad.stick(axes, 20000, 20000), Some(Aim(Sector(3))));
            assert_eq!(pad.stick(axes, -25000, 25000), Some(Aim(Sector(5))));
            assert_eq!(pad.stick(axes, -25000, -25000), Some(Aim(Sector(7))));
            assert_eq!(pad.stick(axes, 0, 0), Some(Center(Sector(7))));
            assert_eq!(pad.repeat_after(0), Some(StickNeutral));
            assert_eq!(pad.repeat_after(0), None);
        }
    }

    #[test]
    fn center_keeps_the_stable_sector_during_a_release_flick() {
        let mut pad = Controller::entered(Wheel);
        assert_eq!(pad.stick(LEFT_STICK, 0, -30000), Some(Aim(Sector(0))));
        assert_eq!(pad.repeat_after(100), None);
        assert_eq!(pad.stick(LEFT_STICK, 25000, 0), Some(Aim(Sector(2))));
        assert_eq!(pad.repeat_after(20), None);
        assert_eq!(pad.stick(LEFT_STICK, 0, 17000), None);
        assert_eq!(pad.stick(LEFT_STICK, 0, 12000), Some(Center(Sector(0))));
        assert_eq!(pad.repeat_after(0), None);
        assert_eq!(pad.stick(LEFT_STICK, 0, 0), Some(StickNeutral));
        assert_eq!(pad.stick(LEFT_STICK, -30000, 0), Some(Aim(Sector(6))));
        assert_eq!(pad.stick(LEFT_STICK, 30000, 0), Some(Aim(Sector(2))));
        assert_eq!(pad.repeat_after(100), None);
        assert_eq!(pad.stick(LEFT_STICK, 0, 0), Some(Center(Sector(2))));
    }

    #[test]
    fn both_sticks_must_be_neutral_and_queued_events_preserve_order() {
        let mut pad = Controller::entered(Wheel);
        assert_eq!(pad.stick(LEFT_STICK, 30000, 0), Some(Aim(Sector(2))));
        assert_eq!(pad.stick(RIGHT_STICK, 0, 30000), Some(Aim(Sector(4))));
        assert_eq!(pad.stick(RIGHT_STICK, 0, 0), Some(Center(Sector(4))));
        assert_eq!(pad.repeat_after(0), None);
        assert_eq!(pad.stick(LEFT_STICK, 0, 0), Some(StickNeutral));

        assert_eq!(pad.stick(RIGHT_STICK, 30000, 0), Some(Aim(Sector(2))));
        assert_eq!(pad.stick(RIGHT_STICK, 0, 0), Some(Center(Sector(2))));
        assert_eq!(pad.key(Key::BTN_TL, 1), Some(StickNeutral));
        assert_eq!(pad.key(Key::BTN_TL, 0), Some(Press(PadPress::PageLeft)));
        assert_eq!(pad.repeat_after(0), None);
    }

    #[test]
    fn changing_phase_clears_wheel_gestures_but_preserves_the_physical_neutral_edge() {
        let mut pad = Controller::entered(Wheel);
        assert_eq!(pad.key(Key::BTN_DPAD_UP, 1), None);
        assert_eq!(pad.stick(LEFT_STICK, 0, -30000), Some(Aim(Sector(0))));
        pad.phase = Some(Room);
        assert_eq!(pad.key(Key::BTN_DPAD_UP, 0), None);
        assert_eq!(pad.repeat_after(1000), None);
        assert_eq!(pad.stick(LEFT_STICK, 0, 0), Some(StickNeutral));
    }
}

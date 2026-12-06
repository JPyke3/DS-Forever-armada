use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use iced::{
    Alignment, Element, Fill, Point, Rectangle, Renderer, Theme, Vector, mouse, touch,
    widget::{button, canvas, column, container, row, text},
};

use super::{focus, paint};
use crate::{
    keyboard::compatibility_prefix,
    localization::tr,
    platform::touch::{GamePointer, PointerPosition},
    skin,
};

pub(super) use crate::platform::touch::PointerButton;

const CENTER: Point = Point::new(0.5, 0.5);
const TAP_TIME: Duration = Duration::from_millis(220);
const TAP_SLOP: f32 = 6.0;
const SPEED: f32 = 1.6;
const NUDGE: f32 = 1.0 / 64.0;

#[derive(Clone, Copy, Debug)]
pub(super) enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Message {
    Close,
    Click(PointerButton),
    Nudge(Direction),
    Drag(Vector),
}

pub(super) struct Trackpad {
    flavor: PathBuf,
    prefix: PathBuf,
    helper: PathBuf,
    enabled: bool,
    session: Option<Session>,
}

struct Session {
    cursor: Point,
    transport: Option<GamePointer>,
    status: &'static str,
}

impl Session {
    fn position(&self) -> PointerPosition {
        PointerPosition {
            x: (self.cursor.x * f32::from(u16::MAX)).round() as u16,
            y: (self.cursor.y * f32::from(u16::MAX)).round() as u16,
        }
    }

    fn send(&mut self, button: Option<PointerButton>) {
        if let Some(transport) = &self.transport {
            let position = self.position();
            let result = match button {
                Some(button) => transport.click(position, button),
                None => transport.move_to(position),
            };
            self.status = result.err().unwrap_or_default();
        }
    }
}

impl Trackpad {
    pub(super) fn new(flavor: PathBuf, assets: &Path, enabled: bool) -> Self {
        Self {
            flavor,
            prefix: compatibility_prefix(),
            helper: assets.join("touch/post.exe"),
            enabled,
            session: None,
        }
    }

    pub(super) fn open(&mut self) {
        if self.session.is_some() {
            return;
        }
        let mut session = Session {
            cursor: CENTER,
            transport: None,
            status: "",
        };
        if !self.helper.is_file() {
            session.status = "This build does not include the WoW Track Pad transport.";
        } else if !self.enabled {
            session.status = "Start WoW from DS Forever to use the Track Pad.";
        } else {
            match GamePointer::open(&self.flavor, &self.prefix, &self.helper) {
                Ok(transport) => {
                    session.transport = Some(transport);
                    session.send(None);
                }
                Err(_) => session.status = "Could not open the WoW Track Pad.",
            }
        }
        self.session = Some(session);
    }

    pub(super) fn close(&mut self) -> bool {
        self.session.take().is_some()
    }

    pub(super) fn is_open(&self) -> bool {
        self.session.is_some()
    }

    pub(super) fn refresh(&mut self) {
        if let Some(session) = &mut self.session
            && let Some(error) = session.transport.as_ref().and_then(GamePointer::take_error)
        {
            session.status = error;
            session.transport = None;
        }
    }

    pub(super) fn update(&mut self, message: Message) {
        let Some(session) = &mut self.session else {
            return;
        };
        let delta = match message {
            Message::Close => {
                self.close();
                return;
            }
            Message::Click(button) => {
                session.send(Some(button));
                return;
            }
            Message::Drag(delta) => delta,
            Message::Nudge(direction) => match direction {
                Direction::Up => Vector::new(0.0, -NUDGE),
                Direction::Down => Vector::new(0.0, NUDGE),
                Direction::Left => Vector::new(-NUDGE, 0.0),
                Direction::Right => Vector::new(NUDGE, 0.0),
            },
        };
        let cursor = Point::new(
            (session.cursor.x + delta.x).clamp(0.0, 1.0),
            (session.cursor.y + delta.y).clamp(0.0, 1.0),
        );
        if cursor != session.cursor {
            session.cursor = cursor;
            session.send(None);
        }
    }

    pub(super) fn view<'a, M: Clone + 'static>(
        &'a self,
        map: impl Fn(Message) -> M + 'a,
    ) -> Option<Element<'a, M>> {
        let session = self.session.as_ref()?;
        let header = row![
            skin::heading(tr("Track Pad"), 24).width(Fill),
            focus::button_with_id(
                button(text(tr("Close Track Pad")).size(16))
                    .style(|theme, status| skin::button_style(theme, skin::Button::Red, status)),
                Message::Close,
                Some("trackpad-close"),
            ),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        let click = |label, pointer_button| {
            focus::button(
                button(text(tr(label)).size(18).center().width(Fill))
                    .width(Fill)
                    .height(52)
                    .style(|theme, status| skin::button_style(theme, skin::Button::Bronze, status)),
                Message::Click(pointer_button),
            )
        };
        let mut controls = column![header].spacing(8).width(Fill).height(Fill);
        if !session.status.is_empty() {
            controls = controls.push(text(tr(session.status)).size(15).style(skin::muted_text));
        }
        controls = controls
            .push(
                container(
                    canvas::Canvas::new(Pad(session.cursor))
                        .width(Fill)
                        .height(Fill),
                )
                .height(Fill)
                .width(Fill)
                .style(skin::panel),
            )
            .push(
                row![
                    click("Left click", PointerButton::Left),
                    click("Right click", PointerButton::Right),
                ]
                .spacing(8),
            );
        Some(Element::from(controls).map(map))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Contact {
    Mouse,
    Finger(touch::Finger),
}

enum Input {
    Begin(Point),
    Move(Point),
    End(Option<Point>),
}

struct Press {
    contact: Contact,
    last: Point,
    started: Instant,
    dragging: bool,
}

impl Press {
    fn motion(&mut self, point: Point, bounds: Rectangle) -> Option<Message> {
        let delta = point - self.last;
        if !self.dragging && point.distance(self.last) < TAP_SLOP {
            return None;
        }
        self.dragging = true;
        self.last = point;
        (delta != Vector::ZERO && bounds.width > 0.0 && bounds.height > 0.0).then(|| {
            Message::Drag(Vector::new(
                delta.x * SPEED / bounds.width,
                delta.y * SPEED / bounds.height,
            ))
        })
    }
}

struct Pad(Point);

impl canvas::Program<Message> for Pad {
    type State = Option<Press>;

    fn update(
        &self,
        press: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<Message>) {
        use canvas::Event::{Mouse, Touch};
        use canvas::event::Status::{Captured, Ignored};
        use mouse::{Button::Left, Event::*};
        use touch::Event::*;

        let (contact, input) = match event {
            Mouse(ButtonPressed(Left)) => {
                let Some(point) = cursor.position() else {
                    return (Ignored, None);
                };
                (Contact::Mouse, Input::Begin(point))
            }
            Mouse(CursorMoved { position }) => (Contact::Mouse, Input::Move(position)),
            Mouse(ButtonReleased(Left)) => (Contact::Mouse, Input::End(cursor.position())),
            Mouse(CursorLeft) => (Contact::Mouse, Input::End(None)),
            Touch(FingerPressed { id, position }) => (Contact::Finger(id), Input::Begin(position)),
            Touch(FingerMoved { id, position }) => (Contact::Finger(id), Input::Move(position)),
            Touch(FingerLifted { id, position }) => {
                (Contact::Finger(id), Input::End(Some(position)))
            }
            Touch(FingerLost { id, .. }) => (Contact::Finger(id), Input::End(None)),
            _ => return (Ignored, None),
        };
        if let Input::Begin(point) = input {
            if press.is_none() && bounds.contains(point) {
                *press = Some(Press {
                    contact,
                    last: point,
                    started: Instant::now(),
                    dragging: false,
                });
                return (Captured, None);
            }
            return (Ignored, None);
        }
        let Some(active) = press.as_mut().filter(|press| press.contact == contact) else {
            return (Ignored, None);
        };
        let message = match input {
            Input::Move(point) => active.motion(point, bounds),
            Input::End(point) => {
                let message = point.and_then(|point| {
                    active.motion(point, bounds).or_else(|| {
                        (!active.dragging
                            && active.started.elapsed() < TAP_TIME
                            && bounds.contains(point))
                        .then_some(Message::Click(PointerButton::Left))
                    })
                });
                *press = None;
                message
            }
            Input::Begin(_) => None,
        };
        (Captured, message)
    }

    fn mouse_interaction(
        &self,
        _: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor.is_over(bounds) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        _: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let colors = skin::colors(theme);
        let tip = Point::new(
            3.0 + self.0.x * (bounds.width - 19.0).max(0.0),
            3.0 + self.0.y * (bounds.height - 23.0).max(0.0),
        );
        let arrow = paint::polygon(
            [
                (0.0, 0.0),
                (0.0, 16.0),
                (4.0, 12.0),
                (7.0, 18.0),
                (10.0, 16.0),
                (7.0, 10.0),
                (13.0, 10.0),
            ]
            .map(|(x, y)| tip + Vector::new(x, y)),
        );
        frame.fill(&arrow, colors.accent);
        frame.stroke(
            &arrow,
            canvas::Stroke::default()
                .with_color(colors.ink)
                .with_width(1.0),
        );
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::{Size, widget::canvas::Program};

    #[test]
    fn a_touch_tap_clicks_and_another_finger_cannot_move_the_pointer() {
        let mut press = None;
        let pad = Pad(CENTER);
        let bounds = Rectangle::new(Point::new(10.0, 20.0), Size::new(320.0, 200.0));
        let finger = touch::Finger(1);
        let point = Point::new(90.0, 80.0);
        let mut input = |event| {
            pad.update(
                &mut press,
                canvas::Event::Touch(event),
                bounds,
                mouse::Cursor::Unavailable,
            )
        };
        assert!(
            input(touch::Event::FingerPressed {
                id: finger,
                position: point
            })
            .1
            .is_none()
        );
        assert!(
            input(touch::Event::FingerMoved {
                id: touch::Finger(2),
                position: Point::ORIGIN,
            })
            .1
            .is_none()
        );
        assert!(matches!(
            input(touch::Event::FingerLifted {
                id: finger,
                position: point
            })
            .1,
            Some(Message::Click(PointerButton::Left)),
        ));
    }

    #[test]
    fn a_mouse_drag_moves_relative_to_the_pad_and_ends_without_a_click() {
        let mut press = None;
        let pad = Pad(CENTER);
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(320.0, 200.0));
        let start = Point::new(100.0, 100.0);
        let end = Point::new(140.0, 75.0);
        let mut input = |event, point| {
            pad.update(
                &mut press,
                canvas::Event::Mouse(event),
                bounds,
                mouse::Cursor::Available(point),
            )
            .1
        };
        assert!(input(mouse::Event::ButtonPressed(mouse::Button::Left), start).is_none());
        let Some(Message::Drag(delta)) = input(mouse::Event::CursorMoved { position: end }, end)
        else {
            panic!("drag did not move the cursor");
        };
        assert!((delta.x - 0.2).abs() < f32::EPSILON);
        assert!((delta.y + 0.2).abs() < f32::EPSILON);
        assert!(input(mouse::Event::ButtonReleased(mouse::Button::Left), end).is_none());
    }

    #[test]
    fn controller_nudges_and_drags_share_the_bounded_cursor() {
        let assets = tempfile::tempdir().unwrap();
        let mut trackpad = Trackpad::new(PathBuf::new(), assets.path(), false);
        trackpad.open();
        trackpad.update(Message::Nudge(Direction::Right));
        assert_eq!(
            trackpad.session.as_ref().unwrap().cursor,
            Point::new(0.5 + NUDGE, 0.5)
        );
        trackpad.update(Message::Drag(Vector::new(1.0, -1.0)));
        let position = trackpad.session.as_ref().unwrap().position();
        assert_eq!((position.x, position.y), (u16::MAX, 0));
        trackpad.update(Message::Close);
        assert!(!trackpad.is_open());
        trackpad.open();
        assert_eq!(trackpad.session.as_ref().unwrap().cursor, CENTER);
    }
}

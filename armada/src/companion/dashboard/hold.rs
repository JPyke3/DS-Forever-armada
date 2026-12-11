use std::time::{Duration, Instant};

use iced::advanced::layout::{Limits, Node};
use iced::advanced::renderer::Style;
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget};
use iced::widget::canvas;
use iced::{
    Element, Event, Fill, Length, Point, Rectangle, Renderer, Size, Theme, event, mouse, window,
};

use super::hud::Contact;
use crate::companion::{Message, bottom};
use crate::skin;

const START: Duration = Duration::from_millis(150);
const HOLD: Duration = Duration::from_millis(450);

struct Hold<'a> {
    allowed: Box<dyn Fn(Point, Rectangle) -> bool + 'a>,
    target: Option<bottom::Widget>,
    scale: f32,
}

struct Press {
    contact: Contact,
    start: Point,
    at: Instant,
}

pub(super) fn watch(target: Option<bottom::Widget>, scale: f32) -> Element<'static, Message> {
    watch_if(target, scale, |_, _| true)
}

pub(super) fn watch_if<'a>(
    target: Option<bottom::Widget>,
    scale: f32,
    allowed: impl Fn(Point, Rectangle) -> bool + 'a,
) -> Element<'a, Message> {
    Element::new(Hold {
        target,
        scale,
        allowed: Box::new(allowed),
    })
}

impl Widget<Message, Theme, Renderer> for Hold<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Option<Press>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(None::<Press>)
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, Fill)
    }

    fn layout(&self, _: &mut Tree, _: &Renderer, limits: &Limits) -> Node {
        Node::new(limits.max())
    }

    fn on_event(
        &mut self,
        tree: &mut Tree,
        event: Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) -> event::Status {
        use iced::mouse::{Button::Left, Event::*};
        use iced::touch::Event::*;

        let state = tree.state.downcast_mut::<Option<Press>>();
        let bounds = layout.bounds();
        let down = match event {
            Event::Mouse(ButtonPressed(Left)) => cursor.position().map(|p| (Contact::Mouse, p)),
            Event::Touch(FingerPressed { id, position }) => Some((Contact::Finger(id), position)),
            _ => None,
        };
        if let Some((contact, start)) = down {
            *state = (state.is_none()
                && bounds.contains(start)
                && viewport.contains(start)
                && (self.allowed)(start, bounds))
            .then(|| Press {
                contact,
                start,
                at: Instant::now(),
            });
            if state.is_some() {
                shell.request_redraw(window::RedrawRequest::At(Instant::now() + START));
            }
        } else if let Some(press) = state {
            let moved =
                |p: Point| !bounds.contains(p) || p.distance(press.start) > 24.0 * self.scale;
            let cancel = match event {
                Event::Mouse(CursorMoved { position }) if press.contact == Contact::Mouse => {
                    moved(position)
                }
                Event::Mouse(ButtonReleased(Left) | CursorLeft) => press.contact == Contact::Mouse,
                Event::Touch(FingerMoved { id, position }) => {
                    press.contact == Contact::Finger(id) && moved(position)
                }
                Event::Touch(FingerLifted { id, .. } | FingerLost { id, .. }) => {
                    press.contact == Contact::Finger(id)
                }
                Event::Window(window::Event::Unfocused) => true,
                Event::Window(window::Event::RedrawRequested(now)) => {
                    if now >= press.at + HOLD && bounds.contains(press.start) {
                        shell.publish(bottom::Event::Hold(self.target).into());
                        true
                    } else {
                        shell.request_redraw(window::RedrawRequest::NextFrame);
                        !bounds.contains(press.start)
                    }
                }
                _ => false,
            };
            if cancel {
                *state = None;
            }
        }
        event::Status::Ignored
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        use iced::advanced::graphics::geometry::Renderer as _;

        let Some(press) = tree.state.downcast_ref::<Option<Press>>() else {
            return;
        };
        let Some(elapsed) = press.at.elapsed().checked_sub(START) else {
            return;
        };
        let progress = (elapsed.as_secs_f32() / (HOLD - START).as_secs_f32()).min(1.0);
        let bounds = layout.bounds();
        let mut frame = crate::companion::paint::frame(renderer, bounds);
        let path = canvas::Path::new(|p| {
            p.arc(canvas::path::Arc {
                center: press.start - (bounds.position() - Point::ORIGIN),
                radius: self.scale * 36.0,
                start_angle: iced::Radians(-std::f32::consts::FRAC_PI_2),
                end_angle: iced::Radians(std::f32::consts::TAU * (progress - 0.25)),
            })
        });
        frame.stroke(
            &path,
            canvas::Stroke::default()
                .with_width(4.0)
                .with_color(skin::colors(theme).accent),
        );
        renderer.with_translation(bounds.position() - Point::ORIGIN, |renderer| {
            renderer.draw_geometry(frame.into_geometry())
        });
    }
}

//! A translated page keeps its normal layout and hit boxes throughout a slide.
use super::{
    Message, PadPress,
    grid::{Cell, Flight},
};
use iced::advanced::{
    Clipboard, Layout, Renderer as _, Shell, Widget, layout, overlay, renderer,
    widget::{Operation, Tree, tree},
};
use iced::{
    Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, event, mouse, touch,
    window,
};

pub(super) fn surface(
    content: Element<'_, Message>,
    offset: Vector,
    swipe: bool,
) -> Element<'_, Message> {
    reveal(content, offset, swipe, 1.)
}

pub(in crate::companion) fn reveal(
    content: Element<'_, Message>,
    offset: Vector,
    swipe: bool,
    visibility: f32,
) -> Element<'_, Message> {
    Element::new(Surface {
        visibility,
        content,
        offset,
        swipe: swipe.then_some(Message::Command),
        cell: None,
    })
}

pub(crate) fn collection_grid<'a, M: 'a>(
    grid: impl Into<Element<'a, M>>,
    index: usize,
    first: usize,
    columns: usize,
    animate: bool,
) -> Element<'a, M> {
    let content = grid.into();
    if !animate {
        return content;
    }
    Element::new(Surface {
        content,
        visibility: 1.,
        offset: Vector::ZERO,
        swipe: None,
        cell: Some(Cell {
            index,
            first,
            columns,
        }),
    })
}

struct Surface<'a, M> {
    visibility: f32,
    content: Element<'a, M>,
    offset: Vector,
    swipe: Option<fn(PadPress) -> M>,
    cell: Option<Cell>,
}

struct State {
    swipe: Swipe,
    flight: Option<Flight>,
}

#[derive(Default)]
struct Swipe(Option<(touch::Finger, Point)>);

impl Swipe {
    fn page(&mut self, event: &Event, bounds: Rectangle) -> Option<PadPress> {
        use touch::Event::*;
        match *event {
            Event::Touch(FingerPressed { id, position }) => {
                self.0 = (self.0.is_none() && bounds.contains(position)).then_some((id, position));
            }
            Event::Touch(FingerMoved { id, position }) => {
                let (finger, start) = self.0?;
                let distance = position - start;
                if finger != id || distance.y.abs() > bounds.height * 0.12 {
                    self.0 = None;
                }
            }
            Event::Touch(FingerLifted { id, position }) => {
                let (finger, start) = self.0.take()?;
                let distance = position - start;
                if finger == id
                    && distance.x.abs() >= bounds.width * 0.16
                    && distance.x.abs() > 2. * distance.y.abs()
                {
                    return Some(if distance.x < 0. {
                        PadPress::TriggerRight
                    } else {
                        PadPress::TriggerLeft
                    });
                }
            }
            Event::Touch(FingerLost { .. }) | Event::Window(window::Event::Unfocused) => {
                self.0 = None
            }
            _ => {}
        }
        None
    }
}

impl<M> Widget<M, Theme, Renderer> for Surface<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(State {
            swipe: Swipe::default(),
            flight: self.cell.map(Flight::new),
        })
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<State>();
        if self.swipe.is_none() {
            state.swipe.0 = None;
        }
        match (&mut state.flight, self.cell) {
            (Some(flight), Some(cell)) => flight.select(cell),
            _ => state.flight = self.cell.map(Flight::new),
        }
        tree.children[0].diff(&self.content);
    }
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }
    fn layout(
        &self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let child = self
            .content
            .as_widget()
            .layout(&mut tree.children[0], renderer, limits);
        let offset = tree
            .state
            .downcast_ref::<State>()
            .flight
            .as_ref()
            .map_or(self.offset, |f| f.offset(child.size().width));
        layout::Node::with_children(child.size(), vec![child.translate(offset)])
    }
    fn operate(
        &self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content.as_widget().operate(
            &mut tree.children[0],
            layout.children().next().unwrap(),
            renderer,
            operation,
        );
    }
    fn on_event(
        &mut self,
        tree: &mut Tree,
        event: Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) -> event::Status {
        let child = self.content.as_widget_mut();
        let state = &mut tree.children[0];
        let body = layout.children().next().unwrap();
        let motion = tree.state.downcast_mut::<State>();
        if let Event::Window(window::Event::RedrawRequested(now)) = event
            && let Some(flight) = &mut motion.flight
        {
            flight.tick(now, shell);
        }
        if let Some(command) = self.swipe
            && let Some(press) = motion.swipe.page(&event, layout.bounds())
            && let Event::Touch(touch::Event::FingerLifted { id, position }) = event
        {
            // Clear any pending button press without allowing a release on the new page.
            child.on_event(
                state,
                Event::Touch(touch::Event::FingerLost { id, position }),
                body,
                mouse::Cursor::Unavailable,
                renderer,
                clipboard,
                shell,
                viewport,
            );
            shell.publish(command(press));
            return event::Status::Captured;
        }
        child.on_event(
            state, event, body, cursor, renderer, clipboard, shell, viewport,
        )
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let Some(clip) = viewport.intersection(&layout.bounds()) else {
            return;
        };
        let body = layout.children().next().unwrap();
        let draw = |renderer: &mut Renderer| {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                body,
                cursor,
                &clip,
            );
            if let Some(flight) = &tree.state.downcast_ref::<State>().flight {
                flight.draw(body, renderer);
            }
            if self.visibility < 1. {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: body.bounds(),
                        ..Default::default()
                    },
                    iced::Color::from_rgba8(13, 10, 13, 0.8 * (1. - self.visibility)),
                );
            }
        };
        if body.position() == layout.position() {
            draw(renderer);
        } else {
            renderer.with_layer(clip, draw);
        }
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout.children().next().unwrap(),
            cursor,
            viewport,
            renderer,
        )
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout.children().next().unwrap(),
            renderer,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn swipe_has_one_direction_and_does_not_steal_taps_or_scrolls() {
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(760., 460.));
        let mut swipe = Swipe::default();
        let id = touch::Finger(1);
        let press = Event::Touch(touch::Event::FingerPressed {
            id,
            position: Point::new(400., 200.),
        });
        let lift = |x| {
            Event::Touch(touch::Event::FingerLifted {
                id,
                position: Point::new(x, 200.),
            })
        };
        for (x, expected) in [
            (412., None),
            (220., Some(PadPress::TriggerRight)),
            (630., Some(PadPress::TriggerLeft)),
        ] {
            assert_eq!(swipe.page(&press, bounds), None);
            assert_eq!(swipe.page(&lift(x), bounds), expected);
            assert_eq!(swipe.page(&lift(x), bounds), None);
        }
        swipe.page(&press, bounds);
        swipe.page(
            &Event::Touch(touch::Event::FingerMoved {
                id,
                position: Point::new(360., 340.),
            }),
            bounds,
        );
        assert_eq!(swipe.page(&lift(150.), bounds), None);
    }
}

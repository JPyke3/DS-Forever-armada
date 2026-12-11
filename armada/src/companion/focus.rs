use std::any::Any;
use std::time::{Duration, Instant};

use iced::advanced::layout::{Limits, Node};
use iced::advanced::renderer::{Quad, Style};
use iced::advanced::widget::{Id, Operation, Tree, operation, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget};
use iced::widget::Button;
use iced::{
    Color, Element, Event, Length, Rectangle, Renderer, Size, Task, Theme, event, mouse, touch,
    window,
};

pub(crate) fn button<M: Clone + 'static>(button: Button<'_, M>, action: M) -> Element<'_, M> {
    button_with_id(button, action, None)
}

pub(crate) fn button_with_id<'a, M: Clone + 'static>(
    button: Button<'a, M>,
    action: M,
    id: Option<&'static str>,
) -> Element<'a, M> {
    control(button.on_press(action.clone()), action, id)
}

pub(crate) fn hold_button<M: Clone + 'static>(
    button: Button<'_, M>,
    press: M,
    hold: M,
    threshold: Duration,
) -> Element<'_, M> {
    Element::new(FocusControl {
        content: button.on_press(press.clone()).into(),
        action: press,
        hold: Some((threshold, hold)),
        id: None,
    })
}

pub(crate) fn press_button<M: Clone + 'static>(
    button: Button<'_, M>,
    press: M,
    release: M,
) -> Element<'_, M> {
    Element::new(PressControl {
        content: button.into(),
        press,
        release,
    })
}

pub(super) fn control<'a, M: Clone + 'static>(
    content: impl Into<Element<'a, M>>,
    action: M,
    id: Option<&'static str>,
) -> Element<'a, M> {
    Element::new(FocusControl {
        content: content.into(),
        action,
        hold: None,
        id: id.map(Id::new),
    })
}

struct FocusControl<'a, M> {
    content: Element<'a, M>,
    action: M,
    hold: Option<(Duration, M)>,
    id: Option<Id>,
}

struct Activation<M>(Option<M>);

#[derive(Clone, Copy, PartialEq)]
enum Pointer {
    Mouse,
    Touch(touch::Finger),
}

#[derive(Default)]
struct Focus {
    focused: bool,
    pressed: Option<(Pointer, Instant)>,
}

impl operation::Focusable for Focus {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        self.focused = true;
    }

    fn unfocus(&mut self) {
        self.focused = false;
    }
}

impl<M: Clone + 'static> Widget<M, Theme, Renderer> for FocusControl<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Focus>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Focus::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.children[0].diff(&self.content);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(&self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        self.content
            .as_widget()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &self,
        tree: &mut Tree,
        _layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let focus = tree.state.downcast_mut::<Focus>();
        operation.focusable(focus, self.id.as_ref());
        if focus.focused {
            operation.custom(&mut Activation(Some(self.action.clone())), self.id.as_ref());
        }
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
        let state = tree.state.downcast_mut::<Focus>();
        if let Some((threshold, hold)) = &self.hold {
            let bounds = layout.bounds();
            let pointer_event = match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                    Some((Pointer::Mouse, true, cursor.position()))
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    Some((Pointer::Mouse, false, cursor.position()))
                }
                Event::Touch(touch::Event::FingerPressed { id, .. }) => {
                    Some((Pointer::Touch(id), true, cursor.position()))
                }
                Event::Touch(touch::Event::FingerLifted { id, .. }) => {
                    Some((Pointer::Touch(id), false, cursor.position()))
                }
                Event::Touch(touch::Event::FingerLost { id, .. }) => {
                    Some((Pointer::Touch(id), false, None))
                }
                Event::Window(window::Event::Unfocused) => {
                    state.pressed = None;
                    None
                }
                _ => None,
            };
            if let Some((pointer, down, position)) = pointer_event {
                let inside = position
                    .is_some_and(|point| bounds.contains(point) && viewport.contains(point));
                if down && inside && state.pressed.is_none() {
                    state.pressed = Some((pointer, Instant::now()));
                    return event::Status::Captured;
                }
                if !down && state.pressed.is_some_and(|(held, _)| held == pointer) {
                    let (_, started) = state.pressed.take().expect("pressed pointer matched");
                    if inside {
                        let action = if started.elapsed() >= *threshold {
                            hold
                        } else {
                            &self.action
                        };
                        shell.publish(action.clone());
                    }
                    return event::Status::Captured;
                }
                return event::Status::Ignored;
            }
        }
        self.content.as_widget_mut().on_event(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;

        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        if tree.state.downcast_ref::<Focus>().focused {
            renderer.fill_quad(
                Quad {
                    bounds: layout.bounds(),
                    border: iced::Border {
                        color: if crate::skin::is_classic(theme) {
                            theme.palette().primary
                        } else {
                            crate::skin::colors(theme).focus
                        },
                        width: 2.0,
                        radius: 4.0.into(),
                    },
                    ..Quad::default()
                },
                Color::TRANSPARENT,
            );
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
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
}

/// A key that reports a press when the pointer goes down and a release when it
/// lifts, instead of a single click on the lift. The Shift key uses it so the
/// board knows the key is being held.
struct PressControl<'a, M> {
    content: Element<'a, M>,
    press: M,
    release: M,
}

impl<M: Clone + 'static> Widget<M, Theme, Renderer> for PressControl<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Focus>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Focus::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.children[0].diff(&self.content);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(&self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        self.content
            .as_widget()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &self,
        tree: &mut Tree,
        _layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let focus = tree.state.downcast_mut::<Focus>();
        operation.focusable(focus, None);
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
        let state = tree.state.downcast_mut::<Focus>();
        let bounds = layout.bounds();
        let pointer_event = match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                Some((Pointer::Mouse, true, cursor.position()))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                Some((Pointer::Mouse, false, cursor.position()))
            }
            Event::Touch(touch::Event::FingerPressed { id, .. }) => {
                Some((Pointer::Touch(id), true, cursor.position()))
            }
            Event::Touch(touch::Event::FingerLifted { id, .. }) => {
                Some((Pointer::Touch(id), false, cursor.position()))
            }
            Event::Touch(touch::Event::FingerLost { id, .. }) => {
                Some((Pointer::Touch(id), false, None))
            }
            Event::Window(window::Event::Unfocused) => {
                state.pressed = None;
                None
            }
            _ => None,
        };
        if let Some((pointer, down, position)) = pointer_event {
            let inside =
                position.is_some_and(|point| bounds.contains(point) && viewport.contains(point));
            if down && inside && state.pressed.is_none() {
                state.pressed = Some((pointer, Instant::now()));
                shell.publish(self.press.clone());
                return event::Status::Captured;
            }
            if !down && state.pressed.is_some_and(|(held, _)| held == pointer) {
                state.pressed = None;
                shell.publish(self.release.clone());
                return event::Status::Captured;
            }
            return event::Status::Ignored;
        }
        self.content.as_widget_mut().on_event(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;

        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        if tree.state.downcast_ref::<Focus>().focused {
            renderer.fill_quad(
                Quad {
                    bounds: layout.bounds(),
                    border: iced::Border {
                        color: if crate::skin::is_classic(theme) {
                            theme.palette().primary
                        } else {
                            crate::skin::colors(theme).focus
                        },
                        width: 2.0,
                        radius: 4.0.into(),
                    },
                    ..Quad::default()
                },
                Color::TRANSPARENT,
            );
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
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
}

pub(crate) fn activate<M: Clone + Send + 'static>() -> Task<M> {
    struct Activate<M>(Option<M>);

    impl<M: Clone + Send + 'static> Operation<M> for Activate<M> {
        fn container(
            &mut self,
            _id: Option<&Id>,
            _bounds: Rectangle,
            children: &mut dyn FnMut(&mut dyn Operation<M>),
        ) {
            children(self);
        }

        fn custom(&mut self, state: &mut dyn Any, _id: Option<&Id>) {
            if let Some(action) = state.downcast_mut::<Activation<M>>() {
                self.0 = action.0.take();
            }
        }

        fn finish(&self) -> operation::Outcome<M> {
            match &self.0 {
                Some(message) => operation::Outcome::Some(message.clone()),
                None => operation::Outcome::None,
            }
        }
    }

    iced::advanced::widget::operate(Activate(None))
}

pub(super) fn set<M: Send + 'static>(id: &'static str) -> Task<M> {
    iced::advanced::widget::operate(operation::focusable::focus(Id::new(id)))
}

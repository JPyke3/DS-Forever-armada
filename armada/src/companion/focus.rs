use std::any::Any;
use std::time::{Duration, Instant};

use iced::advanced::layout::{Limits, Node};
use iced::advanced::renderer::{Quad, Style};
use iced::advanced::widget::{Id, Operation, Tree, operation, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget};
use iced::widget::{Button, button::Style as ButtonStyle};
use iced::{
    Color, Element, Event, Length, Rectangle, Renderer, Size, Task, Theme, event, mouse, touch,
    window,
};

pub(crate) const CYAN: Color = iced::color!(0x5debff);
pub(crate) const GROUND: Color = iced::color!(0x10475a);

pub(crate) fn border() -> iced::Border {
    iced::border::rounded(5).color(CYAN).width(3)
}

pub(crate) fn style() -> ButtonStyle {
    let wash = iced::gradient::Linear::new(iced::Degrees(105.))
        .add_stop(0., GROUND)
        .add_stop(1., iced::color!(0x081c2d));
    ButtonStyle {
        background: Some(wash.into()),
        text_color: iced::color!(0xe8ffff),
        border: border(),
        ..Default::default()
    }
}

pub(crate) fn highlight<M>(control: Button<'_, M>, focused: bool) -> Button<'_, M> {
    if focused {
        control.style(|_, _| style())
    } else {
        control
    }
}

fn draw_focus(renderer: &mut Renderer, bounds: Rectangle) {
    use iced::advanced::Renderer as _;

    for (edge, tint) in [
        (
            border().color(iced::color!(0x071525)).width(4),
            Color::TRANSPARENT,
        ),
        (border(), CYAN.scale_alpha(0.09)),
    ] {
        renderer.fill_quad(
            Quad {
                bounds,
                border: edge,
                ..Quad::default()
            },
            tint,
        );
    }
}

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
        gesture: Gesture::Hold(threshold, hold),
        id: None,
    })
}

/// A pointer release must confirm the action shown on press, even if the view refreshes.
pub(crate) fn confirm_button<M: Clone + 'static>(
    button: Button<'_, M>,
    action: M,
) -> Element<'_, M> {
    Element::new(FocusControl {
        content: button.on_press(action.clone()).into(),
        action,
        gesture: Gesture::Confirm,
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
        cancel: None,
    })
}

pub(super) fn guarded_press<M: Clone + 'static>(
    button: Button<'_, M>,
    press: M,
    release: M,
    cancel: M,
) -> Element<'_, M> {
    Element::new(PressControl {
        content: button.on_press(press.clone()).into(),
        press,
        release,
        cancel: Some(cancel),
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
        gesture: Gesture::Click,
        id: id.map(Id::new),
    })
}

struct FocusControl<'a, M> {
    content: Element<'a, M>,
    action: M,
    gesture: Gesture<M>,
    id: Option<Id>,
}

enum Gesture<M> {
    Click,
    Hold(Duration, M),
    Confirm,
}

struct Activation<M>(Option<M>);

#[derive(Clone, Copy, PartialEq)]
enum Pointer {
    Mouse,
    Touch(touch::Finger),
}

struct Focus<P = (Pointer, Instant)> {
    focused: bool,
    pressed: Option<P>,
}

impl<M> Default for Focus<M> {
    fn default() -> Self {
        Self {
            focused: false,
            pressed: None,
        }
    }
}

impl<M> operation::Focusable for Focus<M> {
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

type ButtonFocus<M> = Focus<Box<(Pointer, Instant, M)>>;

impl<M: Clone> FocusControl<'_, M> {
    fn pointer_event(
        &self,
        state: &mut ButtonFocus<M>,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) -> Option<event::Status> {
        let pointer_event = match *event {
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
                state.pressed = Some(Box::new((pointer, Instant::now(), self.action.clone())));
                return Some(event::Status::Captured);
            }
            if !down
                && state
                    .pressed
                    .as_deref()
                    .is_some_and(|(held, ..)| *held == pointer)
            {
                let (_, started, original) =
                    *state.pressed.take().expect("pressed pointer matched");
                if inside {
                    let action = match &self.gesture {
                        Gesture::Hold(threshold, hold) if started.elapsed() >= *threshold => {
                            hold.clone()
                        }
                        Gesture::Confirm => original,
                        _ => self.action.clone(),
                    };
                    shell.publish(action);
                }
                return Some(event::Status::Captured);
            }
            return Some(event::Status::Ignored);
        }
        None
    }
}

impl<M: Clone + 'static> Widget<M, Theme, Renderer> for FocusControl<'_, M> {
    fn tag(&self) -> tree::Tag {
        if matches!(self.gesture, Gesture::Confirm) {
            tree::Tag::of::<Gesture<M>>()
        } else {
            tree::Tag::of::<ButtonFocus<M>>()
        }
    }

    fn state(&self) -> tree::State {
        tree::State::new(ButtonFocus::<M>::default())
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
        let focus = tree.state.downcast_mut::<ButtonFocus<M>>();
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
        let state = tree.state.downcast_mut::<ButtonFocus<M>>();
        if !matches!(self.gesture, Gesture::Click)
            && let Some(status) =
                self.pointer_event(state, &event, layout.bounds(), cursor, shell, viewport)
        {
            return status;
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
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        if tree.state.downcast_ref::<ButtonFocus<M>>().focused {
            draw_focus(renderer, layout.bounds());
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
    cancel: Option<M>,
}

impl<M: Clone + 'static> Widget<M, Theme, Renderer> for PressControl<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Focus>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(<Focus>::default())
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
        if let (Some(cancel), Some((held, _))) = (&self.cancel, state.pressed) {
            let inside = |point| bounds.contains(point) && viewport.contains(point);
            let lost = match (held, &event) {
                (Pointer::Mouse, Event::Mouse(mouse::Event::CursorMoved { position })) => {
                    !inside(*position)
                }
                (Pointer::Mouse, Event::Mouse(mouse::Event::CursorLeft)) => true,
                (
                    Pointer::Touch(finger),
                    Event::Touch(touch::Event::FingerMoved { id, position }),
                ) if finger == *id => !inside(*position),
                _ => false,
            };
            if lost {
                state.pressed = None;
                shell.publish(cancel.clone());
            }
        }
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
                let release = if inside {
                    &self.release
                } else {
                    self.cancel.as_ref().unwrap_or(&self.release)
                };
                shell.publish(release.clone());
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
            draw_focus(renderer, layout.bounds());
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

pub(crate) fn set<M: Send + 'static>(id: &'static str) -> Task<M> {
    iced::advanced::widget::operate(operation::focusable::focus(Id::new(id)))
}

pub(super) fn clear<M: Send + 'static>() -> Task<M> {
    iced::advanced::widget::operate(operation::focusable::focus(Id::unique()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::Point;

    #[test]
    fn menu_focus_has_a_legible_label_and_outline_on_the_lightest_stop() {
        let focused = style();
        assert!(crate::appearance::contrast(focused.text_color, GROUND) >= 7.);
        assert!(crate::appearance::contrast(focused.border.color, GROUND) >= 4.5);
    }

    #[test]
    fn confirmation_requires_the_same_pointer_and_keeps_the_pressed_action() {
        let mut state = Focus::default();
        let mut button = FocusControl {
            content: iced::widget::Space::new(24, 24).into(),
            action: 101,
            gesture: Gesture::Confirm,
            id: None,
        };
        let point = Point::new(12., 12.);
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(24., 24.));
        let mut send = |event, action, cursor| {
            button.action = action;
            let mut messages = Vec::new();
            button.pointer_event(
                &mut state,
                &event,
                bounds,
                mouse::Cursor::Available(cursor),
                &mut Shell::new(&mut messages),
                &bounds,
            );
            messages
        };
        let down = || {
            Event::Touch(touch::Event::FingerPressed {
                id: touch::Finger(1),
                position: point,
            })
        };
        let up = |id| {
            Event::Touch(touch::Event::FingerLifted {
                id: touch::Finger(id),
                position: point,
            })
        };
        assert!(send(down(), 101, point).is_empty());
        assert!(send(down(), 102, point).is_empty());
        assert!(send(up(2), 102, point).is_empty());
        assert_eq!(send(up(1), 102, point), [101]);
        assert!(send(up(1), 102, point).is_empty());
        for cancel in [
            Event::Touch(touch::Event::FingerLost {
                id: touch::Finger(1),
                position: point,
            }),
            Event::Window(window::Event::Unfocused),
            up(1),
        ] {
            assert!(send(down(), 101, point).is_empty());
            assert!(send(cancel, 101, Point::new(32., 32.)).is_empty());
            assert!(send(up(1), 101, point).is_empty());
        }
    }
}

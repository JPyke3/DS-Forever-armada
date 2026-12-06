use std::any::Any;

use iced::advanced::layout::{Limits, Node};
use iced::advanced::renderer::{Quad, Style};
use iced::advanced::widget::{Id, Operation, Tree, operation, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::Button;
use iced::{Color, Element, Event, Length, Rectangle, Renderer, Size, Task, Theme, event, mouse};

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

pub(super) fn control<'a, M: Clone + 'static>(
    content: impl Into<Element<'a, M>>,
    action: M,
    id: Option<&'static str>,
) -> Element<'a, M> {
    Element::new(FocusControl {
        content: content.into(),
        action,
        id: id.map(Id::new),
    })
}

struct FocusControl<'a, M> {
    content: Element<'a, M>,
    action: M,
    id: Option<Id>,
}

struct Activation<M>(Option<M>);

#[derive(Default)]
struct Focus(bool);

impl operation::Focusable for Focus {
    fn is_focused(&self) -> bool {
        self.0
    }

    fn focus(&mut self) {
        self.0 = true;
    }

    fn unfocus(&mut self) {
        self.0 = false;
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
        if focus.0 {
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
        if tree.state.downcast_ref::<Focus>().0
            && matches!(
                event,
                Event::Keyboard(keyboard::Event::KeyPressed {
                    key: Key::Named(Named::Enter | Named::Space),
                    modifiers,
                    ..
                }) if modifiers.is_empty()
            )
        {
            shell.publish(self.action.clone());
            return event::Status::Captured;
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
        if tree.state.downcast_ref::<Focus>().0 {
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

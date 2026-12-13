use iced::advanced::layout::{Limits, Node};
use iced::advanced::widget::Tree;
use iced::advanced::{Layout, Widget, renderer};
use iced::{Element, Length, Rectangle, Renderer, Size, Theme, mouse};

use super::Message;

pub(super) struct ReadOnlyPreview<'a>(pub(super) Element<'a, Message>);

impl Widget<Message, Theme, Renderer> for ReadOnlyPreview<'_> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.0)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.0));
    }

    fn size(&self) -> Size<Length> {
        self.0.as_widget().size()
    }

    fn layout(&self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        self.0
            .as_widget()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.0.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            mouse::Cursor::Unavailable,
            viewport,
        );
    }
}

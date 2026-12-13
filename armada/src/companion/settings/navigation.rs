use iced::advanced::widget::{Id, Operation, operate, operation};
use iced::widget::scrollable;
use iced::{Rectangle, Task, Vector};

use super::{Message, PadButton, SCROLL, Tab, focus};

pub(super) fn focus_control(id: &'static str) -> Task<Message> {
    focus::set(id).chain(operate(Reveal::default()))
}

pub(super) fn navigate(tab: Tab, button: PadButton) -> Task<Message> {
    operate(operation::scope(
        Id::new(SCROLL),
        operation::focusable::count(),
    ))
    .then(move |controls| step(tab, button, controls))
}

fn step(tab: Tab, button: PadButton, controls: operation::focusable::Count) -> Task<Message> {
    use PadButton::*;
    let next = || {
        operate(operation::scope(
            Id::new(SCROLL),
            operation::focusable::focus_next(),
        ))
    };
    let step = match (controls.focused, button) {
        (None, Up | Down) => {
            return Task::done(Message::Settings(super::Event::Tab(
                tab.step(button == Down),
            )));
        }
        (None, Left) | (Some(0), Left | Up) => return focus::set(tab.id()),
        (None, Accept | Right) => focus::clear().chain(next()),
        (Some(_), Accept) => return focus::activate(),
        (Some(_), Left | Up) => operate(operation::scope(
            Id::new(SCROLL),
            operation::focusable::focus_previous(),
        )),
        (Some(index), Right | Down) if index + 1 == controls.total => return focus::set(tab.id()),
        (Some(_), Right | Down) => next(),
        (_, Back) => return Task::none(),
    };
    step.chain(operate(Reveal::default()))
}

#[derive(Default)]
struct Reveal {
    viewport: Option<(Rectangle, f32)>,
    parent: Rectangle,
    focused: Option<Rectangle>,
}

impl Operation<Message> for Reveal {
    fn container(
        &mut self,
        _: Option<&Id>,
        bounds: Rectangle,
        children: &mut dyn FnMut(&mut dyn Operation<Message>),
    ) {
        let parent = std::mem::replace(&mut self.parent, bounds);
        children(self);
        self.parent = parent;
    }

    fn focusable(&mut self, state: &mut dyn operation::Focusable, _: Option<&Id>) {
        if state.is_focused() {
            self.focused = Some(self.parent);
        }
    }

    fn scrollable(
        &mut self,
        _: &mut dyn operation::Scrollable,
        id: Option<&Id>,
        bounds: Rectangle,
        _: Rectangle,
        translation: Vector,
    ) {
        if id == Some(&Id::new(SCROLL)) {
            self.viewport = Some((bounds, translation.y));
        }
    }

    fn finish(&self) -> operation::Outcome<Message> {
        let (Some((viewport, offset)), Some(row)) = (self.viewport, self.focused) else {
            return operation::Outcome::None;
        };
        let top = row.y - viewport.y;
        let bottom = top + row.height - viewport.height;
        let y = if top < offset {
            (top - 32.).max(0.)
        } else if bottom > offset {
            (bottom + 8.).min(top)
        } else {
            return operation::Outcome::None;
        };
        operation::Outcome::Chain(Box::new(operation::scrollable::scroll_to(
            Id::new(SCROLL),
            scrollable::AbsoluteOffset { x: 0., y },
        )))
    }
}

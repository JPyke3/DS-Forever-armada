use std::collections::HashSet;
use std::time::Instant;

use iced::advanced::{
    Clipboard, Layout, Shell, Widget, layout, overlay, renderer,
    widget::{Operation, Tree, tree},
};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};
use iced::{event, keyboard, mouse, touch, window};

use super::{Message, dashboard::Slide};

#[derive(Default)]
pub(super) struct CombatOverlay {
    slide: Slide,
    pub(super) started: Option<Instant>,
}

impl CombatOverlay {
    pub(super) fn show(&mut self, visible: bool, now: Instant) -> bool {
        self.slide.set(visible, now);
        if visible && self.started.is_none() {
            self.started = Some(now);
            return true;
        }
        if !visible {
            self.started = None;
        }
        false
    }

    pub(super) fn tick(&mut self, now: Instant) {
        self.slide.tick(now);
    }

    pub(super) fn blocks_page(&self) -> bool {
        self.started.is_some() || self.moving()
    }

    pub(super) fn moving(&self) -> bool {
        self.slide.moving()
    }

    pub(super) fn progress(&self) -> f32 {
        self.slide.eased()
    }
}

pub(super) fn page<'a>(
    content: Element<'a, Message>,
    paused: bool,
    focused: bool,
) -> Element<'a, Message> {
    Element::new(Page {
        content,
        paused,
        focused,
    })
}

struct Page<'a, R = Renderer> {
    content: Element<'a, Message, Theme, R>,
    paused: bool,
    focused: bool,
}

#[derive(Default)]
struct Input {
    paused: bool,
    resumed: bool,
    keys_down: HashSet<keyboard::Key>,
    blocked_keys: HashSet<keyboard::Key>,
    buttons_down: HashSet<mouse::Button>,
    fingers_down: HashSet<touch::Finger>,
}

fn normalized_key(key: &keyboard::Key) -> keyboard::Key {
    match key {
        keyboard::Key::Character(key) => keyboard::Key::Character(key.to_lowercase().into()),
        _ => key.clone(),
    }
}

impl Input {
    fn allows(&mut self, event: &Event) -> bool {
        match event {
            Event::Keyboard(keyboard::Event::KeyPressed { key, .. }) => {
                let key = normalized_key(key);
                if self.paused {
                    self.blocked_keys.insert(key);
                } else if !self.blocked_keys.contains(&key) {
                    self.keys_down.insert(key);
                    return true;
                }
                false
            }
            Event::Keyboard(keyboard::Event::KeyReleased { key, .. }) => {
                let key = normalized_key(key);
                self.keys_down.remove(&key);
                !self.blocked_keys.remove(&key) && !self.paused
            }
            Event::Mouse(mouse::Event::ButtonPressed(button)) if !self.paused => {
                self.buttons_down.insert(*button);
                true
            }
            Event::Mouse(mouse::Event::ButtonReleased(button)) if !self.paused => {
                self.buttons_down.remove(button) || !self.resumed
            }
            Event::Touch(touch::Event::FingerPressed { id, .. }) if !self.paused => {
                self.fingers_down.insert(*id);
                true
            }
            Event::Touch(
                touch::Event::FingerLifted { id, .. } | touch::Event::FingerLost { id, .. },
            ) if !self.paused => self.fingers_down.remove(id) || !self.resumed,
            Event::Touch(touch::Event::FingerMoved { id, .. }) if self.resumed => {
                !self.paused && self.fingers_down.contains(id)
            }
            Event::Window(window::Event::Unfocused) => {
                self.keys_down.clear();
                self.blocked_keys.clear();
                !self.paused
            }
            _ => !self.paused,
        }
    }
}

impl<R: renderer::Renderer> Widget<Message, Theme, R> for Page<'_, R> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Input>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Input::default())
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

    fn layout(&self, tree: &mut Tree, renderer: &R, limits: &layout::Limits) -> layout::Node {
        self.content
            .as_widget()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &R,
        operation: &mut dyn Operation,
    ) {
        if !self.paused {
            self.content
                .as_widget()
                .operate(&mut tree.children[0], layout, renderer, operation);
        }
    }

    fn on_event(
        &mut self,
        tree: &mut Tree,
        event: Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &R,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) -> event::Status {
        let input = tree.state.downcast_mut::<Input>();
        let child = self.content.as_widget_mut();
        let state = &mut tree.children[0];
        if self.paused && !input.paused {
            input.blocked_keys.extend(input.keys_down.drain());
            let cancellations = input
                .buttons_down
                .drain()
                .map(|button| Event::Mouse(mouse::Event::ButtonReleased(button)))
                .chain(input.fingers_down.drain().map(|id| {
                    Event::Touch(touch::Event::FingerLost {
                        id,
                        position: Point::ORIGIN,
                    })
                }))
                .chain([Event::Window(window::Event::Unfocused)]);
            let mut discarded = Vec::new();
            let mut cancel_shell = Shell::new(&mut discarded);
            for event in cancellations {
                child.on_event(
                    state,
                    event,
                    layout,
                    mouse::Cursor::Unavailable,
                    renderer,
                    clipboard,
                    &mut cancel_shell,
                    viewport,
                );
            }
        } else if !self.paused && input.paused {
            input.resumed = true;
            if self.focused {
                child.on_event(
                    state,
                    Event::Window(window::Event::Focused),
                    layout,
                    mouse::Cursor::Unavailable,
                    renderer,
                    clipboard,
                    shell,
                    viewport,
                );
            }
        }
        input.paused = self.paused;
        if input.allows(&event) {
            child.on_event(
                state, event, layout, cursor, renderer, clipboard, shell, viewport,
            )
        } else {
            event::Status::Captured
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut R,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let cursor = if self.paused {
            mouse::Cursor::Unavailable
        } else {
            cursor
        };
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &R,
    ) -> mouse::Interaction {
        if self.paused {
            return mouse::Interaction::None;
        }
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'_>,
        renderer: &R,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, R>> {
        if self.paused {
            return None;
        }
        self.content
            .as_widget_mut()
            .overlay(&mut tree.children[0], layout, renderer, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::clipboard;
    use iced::widget::button;
    use std::time::Duration;

    #[test]
    fn input_stays_paused_until_the_slide_finishes_and_reentry_reverses_it() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut overlay = CombatOverlay::default();
        assert!(!overlay.blocks_page());
        overlay.show(true, at(0));
        assert!(overlay.blocks_page());
        overlay.tick(at(240));
        assert_eq!(overlay.progress(), 1.);

        overlay.show(false, at(240));
        overlay.tick(at(360));
        assert_eq!(overlay.progress(), 0.5);
        assert!(overlay.blocks_page());
        assert!(overlay.started.is_none());

        overlay.show(true, at(360));
        assert_eq!(overlay.progress(), 0.5);
        assert_eq!(overlay.started, Some(at(360)));
        overlay.tick(at(480));
        assert_eq!(overlay.progress(), 1.);
        overlay.show(false, at(480));
        overlay.tick(at(720));
        assert!(!overlay.blocks_page());
    }

    #[test]
    fn held_mouse_touch_and_keyboard_input_cannot_activate_the_restored_page() {
        let mut page = Page {
            content: button("Back").on_press(Message::Back).into(),
            paused: false,
            focused: true,
        };
        let mut tree = Tree::new(&page as &dyn Widget<_, _, ()>);
        let limits = layout::Limits::new(Size::ZERO, Size::new(100., 100.));
        let node = page.layout(&mut tree, &(), &limits);
        let layout = Layout::new(&node);
        let position = layout.bounds().center();
        let cursor = mouse::Cursor::Available(position);
        let send = |page: &mut Page<'_, ()>, tree: &mut Tree, event| {
            let mut messages = Vec::new();
            let status = page.on_event(
                tree,
                event,
                layout,
                cursor,
                &(),
                &mut clipboard::Null,
                &mut Shell::new(&mut messages),
                &layout.bounds(),
            );
            (status, messages)
        };
        let press = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let release = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let key = keyboard::Key::Named(keyboard::key::Named::Enter);
        let key_press = Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key.clone(),
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Enter),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: None,
        });
        let key_release = Event::Keyboard(keyboard::Event::KeyReleased {
            key,
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
        });
        let finger_down = Event::Touch(touch::Event::FingerPressed {
            id: touch::Finger(1),
            position,
        });
        let finger_up = Event::Touch(touch::Event::FingerLifted {
            id: touch::Finger(1),
            position,
        });

        send(&mut page, &mut tree, press.clone());
        send(&mut page, &mut tree, key_press.clone());
        page.paused = true;
        assert_eq!(
            send(&mut page, &mut tree, finger_down.clone()).0,
            event::Status::Captured
        );
        page.paused = false;

        for stale in [
            release.clone(),
            finger_up.clone(),
            key_press.clone(),
            key_release,
        ] {
            let (status, messages) = send(&mut page, &mut tree, stale);
            assert_eq!(status, event::Status::Captured);
            assert!(messages.is_empty());
        }
        assert_eq!(
            send(&mut page, &mut tree, key_press).0,
            event::Status::Ignored
        );
        send(&mut page, &mut tree, press);
        assert!(matches!(
            send(&mut page, &mut tree, release).1.as_slice(),
            [Message::Back]
        ));
        send(&mut page, &mut tree, finger_down);
        assert!(matches!(
            send(&mut page, &mut tree, finger_up).1.as_slice(),
            [Message::Back]
        ));
    }
}

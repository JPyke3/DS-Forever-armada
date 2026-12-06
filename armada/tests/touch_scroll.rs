#![cfg(debug_assertions)]

use iced::advanced::layout::{Layout, Limits, Node};
use iced::advanced::widget::Tree;
use iced::advanced::{Shell, clipboard};
use iced::event::Status;
use iced::mouse::Cursor;
use iced::time::{Duration, Instant};
use iced::touch::{self, Finger};
use iced::widget::scrollable::{Direction, Scrollbar, Viewport};
use iced::widget::{Space, button, checkbox, column, container, scrollable, slider};
use iced::{Element, Event, Point, Size, Theme, window};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Message {
    Scrolled(f32),
    Inner(f32),
    Outer(f32),
    Both(f32, f32),
    Button,
    Checkbox,
    Slider(u32),
}

struct Ui {
    widget: Element<'static, Message, Theme, ()>,
    tree: Tree,
    layout: Node,
}

impl Ui {
    fn new(widget: impl Into<Element<'static, Message, Theme, ()>>) -> Self {
        let widget = widget.into();
        let mut tree = Tree::new(&widget);
        let layout = widget.as_widget().layout(
            &mut tree,
            &(),
            &Limits::new(Size::ZERO, Size::new(200.0, 160.0)),
        );
        Self {
            widget,
            tree,
            layout,
        }
    }

    fn event(&mut self, event: Event) -> (Status, Vec<Message>, Option<window::RedrawRequest>) {
        // Iced can deliver many events with the same, unrelated cursor.
        self.event_at(event, Point::new(3.0, 3.0))
    }

    fn event_at(
        &mut self,
        event: Event,
        cursor: Point,
    ) -> (Status, Vec<Message>, Option<window::RedrawRequest>) {
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        let layout = Layout::new(&self.layout);
        let status = self.widget.as_widget_mut().on_event(
            &mut self.tree,
            event,
            layout,
            Cursor::Available(cursor),
            &(),
            &mut clipboard::Null,
            &mut shell,
            &layout.bounds(),
        );
        let redraw = shell.redraw_request();
        (status, messages, redraw)
    }

    fn touch(&mut self, event: touch::Event) -> (Status, Vec<Message>) {
        let (status, messages, _) = self.event(Event::Touch(event));
        (status, messages)
    }
}

const FINGER: Finger = Finger(1);

fn press(x: f32, y: f32) -> touch::Event {
    touch::Event::FingerPressed {
        id: FINGER,
        position: Point::new(x, y),
    }
}

fn move_to(x: f32, y: f32) -> touch::Event {
    touch::Event::FingerMoved {
        id: FINGER,
        position: Point::new(x, y),
    }
}

fn lift(x: f32, y: f32) -> touch::Event {
    touch::Event::FingerLifted {
        id: FINGER,
        position: Point::new(x, y),
    }
}

fn vertical(viewport: Viewport) -> Message {
    Message::Scrolled(viewport.absolute_offset().y)
}

#[test]
fn touch_drag_uses_each_position_and_fling_decays_on_redraw() {
    let mut ui = Ui::new(
        scrollable(Space::new(180, 800))
            .width(200)
            .height(160)
            .on_scroll(vertical),
    );

    ui.touch(press(70.0, 140.0));
    assert!(ui.touch(move_to(70.0, 138.0)).1.is_empty());
    assert_eq!(
        ui.touch(move_to(70.0, 112.0)),
        (Status::Captured, vec![Message::Scrolled(28.0)])
    );
    assert_eq!(
        ui.touch(move_to(70.0, 80.0)),
        (Status::Captured, vec![Message::Scrolled(60.0)])
    );

    let (_, _, redraw) = ui.event(Event::Touch(lift(70.0, 80.0)));
    assert_eq!(redraw, Some(window::RedrawRequest::NextFrame));

    let now = Instant::now();
    let mut previous = 60.0;
    let mut previous_step = f32::INFINITY;
    for elapsed in [16, 32, 48] {
        let (_, messages, redraw) = ui.event(Event::Window(window::Event::RedrawRequested(
            now + Duration::from_millis(elapsed),
        )));
        let [Message::Scrolled(offset)] = messages.as_slice() else {
            panic!("expected one changed offset, got {messages:?}");
        };
        let step = offset - previous;
        assert!(step > 0.0 && step < previous_step);
        assert_eq!(redraw, Some(window::RedrawRequest::NextFrame));
        previous = *offset;
        previous_step = step;
    }
    assert_eq!(
        ui.event(Event::Window(window::Event::RedrawRequested(
            now + Duration::from_secs(1),
        )))
        .2,
        None
    );
}

#[test]
fn swipe_cancels_pressed_children_and_taps_still_activate() {
    let content = column![
        Space::new(1, 20),
        button(Space::new(110, 55)).on_press(Message::Button),
        checkbox("Setting", false)
            .on_toggle(|_| Message::Checkbox)
            .width(150),
        Space::new(1, 500),
    ];
    let mut ui = Ui::new(scrollable(content).width(200).height(160));

    assert!(ui.touch(press(50.0, 45.0)).1.is_empty());
    assert_eq!(ui.touch(lift(51.0, 45.0)).1, vec![Message::Button]);

    let swipe_start_y = 63.0;
    let swipe_end_y = 48.0;
    assert!(ui.touch(press(50.0, swipe_start_y)).1.is_empty());
    assert_eq!(ui.touch(move_to(50.0, swipe_end_y)).0, Status::Captured);
    assert!(ui.touch(lift(50.0, swipe_end_y)).1.is_empty());

    let checkbox_y = 88.0 - (swipe_start_y - swipe_end_y);
    assert!(ui.touch(press(50.0, checkbox_y)).1.is_empty());
    assert_eq!(ui.touch(lift(50.0, checkbox_y)).1, vec![Message::Checkbox]);

    assert!(ui.touch(press(50.0, checkbox_y)).1.is_empty());
    assert_eq!(ui.touch(move_to(50.0, 58.0)).0, Status::Captured);
    assert!(ui.touch(lift(50.0, 58.0)).1.is_empty());
}

#[test]
fn nested_scrollables_claim_the_dominant_axis_after_translation() {
    let inner = scrollable(Space::new(600, 100))
        .direction(Direction::Horizontal(Scrollbar::new()))
        .width(180)
        .height(100)
        .on_scroll(|viewport| Message::Inner(viewport.absolute_offset().x));
    let content = column![Space::new(1, 180), inner, Space::new(1, 400)];
    let mut ui = Ui::new(
        scrollable(content)
            .width(200)
            .height(160)
            .on_scroll(|viewport| Message::Outer(viewport.absolute_offset().y)),
    );

    ui.touch(press(65.0, 151.0));
    assert_eq!(
        ui.touch(move_to(65.0, -19.0)).1,
        vec![Message::Outer(170.0)]
    );
    ui.touch(touch::Event::FingerLost {
        id: FINGER,
        position: Point::new(65.0, -19.0),
    });

    ui.touch(press(130.0, 55.0));
    assert_eq!(ui.touch(move_to(98.0, 52.0)).1, vec![Message::Inner(32.0)]);
    assert_eq!(ui.touch(move_to(63.0, 35.0)).1, vec![Message::Inner(67.0)]);
    ui.touch(lift(63.0, 35.0));

    ui.touch(press(65.0, 55.0));
    assert_eq!(ui.touch(move_to(60.0, 32.0)).1, vec![Message::Outer(193.0)]);
}

#[test]
fn slider_claims_its_drag_and_ignores_a_second_finger() {
    let content = column![
        container(slider(0..=100, 0, Message::Slider)).width(180),
        Space::new(1, 700),
    ];
    let mut ui = Ui::new(
        scrollable(content)
            .width(200)
            .height(160)
            .on_scroll(vertical),
    );

    let (_, messages) = ui.touch(press(40.0, 8.0));
    assert!(matches!(messages.as_slice(), [Message::Slider(_)]));
    assert!(
        ui.touch(touch::Event::FingerLost {
            id: Finger(2),
            position: Point::new(40.0, 8.0),
        })
        .1
        .is_empty()
    );
    let (_, messages) = ui.touch(move_to(120.0, 35.0));
    assert!(matches!(messages.as_slice(), [Message::Slider(value)] if *value > 50));
}

#[test]
fn both_axes_follow_the_finger_and_clamp_at_reversed_bounds() {
    let mut ui = Ui::new(
        scrollable(Space::new(320, 280))
            .direction(Direction::Both {
                horizontal: Scrollbar::new(),
                vertical: Scrollbar::new(),
            })
            .anchor_right()
            .anchor_bottom()
            .width(200)
            .height(160)
            .on_scroll(|viewport| {
                let offset = viewport.absolute_offset();
                Message::Both(offset.x, offset.y)
            }),
    );

    ui.touch(press(30.0, 45.0));
    assert_eq!(ui.touch(move_to(60.0, 85.0)).1, [Message::Both(30.0, 40.0)]);
    ui.touch(lift(60.0, 85.0));
    let (_, messages, redraw) = ui.event(Event::Window(window::Event::RedrawRequested(
        Instant::now() + Duration::from_millis(500),
    )));
    assert_eq!(messages, [Message::Both(120.0, 120.0)]);
    assert_eq!(redraw, None);
}

#[test]
fn fresh_press_focus_loss_and_mouse_wheel_stop_the_fling() {
    use iced::mouse::{Event as Mouse, ScrollDelta};

    let wheel = Event::Mouse(Mouse::WheelScrolled {
        delta: ScrollDelta::Lines { x: 0.0, y: -1.0 },
    });
    for (stop, expected) in [
        (Event::Touch(press(70.0, 80.0)), vec![]),
        (Event::Window(window::Event::Unfocused), vec![]),
        (wheel, vec![Message::Scrolled(100.0)]),
    ] {
        let mut ui = Ui::new(
            scrollable(Space::new(180, 800))
                .width(200)
                .height(160)
                .on_scroll(vertical),
        );

        ui.touch(press(70.0, 120.0));
        assert_eq!(ui.touch(move_to(70.0, 80.0)).1, [Message::Scrolled(40.0)]);
        assert_eq!(
            ui.event(Event::Touch(lift(70.0, 80.0))).2,
            Some(window::RedrawRequest::NextFrame)
        );

        assert_eq!(ui.event(stop).1, expected);
        let (_, messages, redraw) = ui.event(Event::Window(window::Event::RedrawRequested(
            Instant::now() + Duration::from_millis(16),
        )));
        assert!(messages.is_empty());
        assert_eq!(redraw, None);
    }
}

#[test]
fn touch_scrollbar_tracks_the_grabbing_finger() {
    let mut ui = Ui::new(
        scrollable(Space::new(180, 800))
            .width(200)
            .height(160)
            .on_scroll(vertical),
    );

    assert_eq!(ui.touch(press(195.0, 10.0)).0, Status::Captured);
    assert_eq!(
        ui.touch(touch::Event::FingerMoved {
            id: Finger(2),
            position: Point::new(195.0, 90.0),
        }),
        (Status::Ignored, vec![])
    );
    assert_eq!(
        ui.touch(move_to(195.0, 50.0)),
        (Status::Captured, vec![Message::Scrolled(200.0)])
    );
    assert_eq!(ui.event(Event::Touch(lift(195.0, 50.0))).2, None);
}

#[test]
fn mouse_drags_the_horizontal_scrollbar_and_leaves_content_drag_to_touch() {
    use iced::mouse::{Button, Event as Mouse};

    let mut ui = Ui::new(
        scrollable(Space::new(800, 160))
            .direction(Direction::Horizontal(Scrollbar::new()))
            .width(200)
            .height(160)
            .on_scroll(|viewport| Message::Inner(viewport.absolute_offset().x)),
    );
    let mut mouse = |event, position| ui.event_at(Event::Mouse(event), position);

    let background = Point::new(100.0, 55.0);
    assert_eq!(
        mouse(Mouse::ButtonPressed(Button::Left), background).0,
        Status::Ignored
    );
    let position = Point::new(30.0, 55.0);
    assert_eq!(
        mouse(Mouse::CursorMoved { position }, position).0,
        Status::Ignored
    );
    assert_eq!(
        mouse(Mouse::ButtonReleased(Button::Left), position).0,
        Status::Ignored
    );

    let thumb = Point::new(10.0, 155.0);
    assert_eq!(
        mouse(Mouse::ButtonPressed(Button::Left), thumb).0,
        Status::Captured
    );
    let position = Point::new(85.0, 155.0);
    let (status, messages, _) = mouse(Mouse::CursorMoved { position }, position);
    assert_eq!(status, Status::Captured);
    assert_eq!(messages, [Message::Inner(300.0)]);
    mouse(Mouse::ButtonReleased(Button::Left), position);
    let position = Point::new(190.0, 155.0);
    let (status, messages, _) = mouse(Mouse::CursorMoved { position }, position);
    assert_eq!(status, Status::Ignored);
    assert!(messages.is_empty());
}

use std::time::{Duration, Instant};

use iced::widget::canvas::{self, event::Status};
use iced::{Color, Font, Point, Rectangle, Renderer, Size, Task, Theme, Vector, mouse, touch};
use serde_json::Value;

use super::{
    Dashboard, FRAME_EDGE, Slot,
    hud::{Contact, countdown, slot_label},
};
use crate::companion::{
    CONTROLLER, Companion, Message, Page,
    controller::skills,
    paint::{self, at, bevel, label, outline},
};
use crate::input_controls::spellbook::{BarLayer, BarSlot, BarTarget, SpellAction};
use crate::localization::tr;
use crate::skin;

const HOLD: Duration = Duration::from_millis(500);
const SLIDE: Duration = Duration::from_millis(280);

#[derive(Debug, Clone, Copy)]
pub(in crate::companion) enum Event {
    Down(Contact, Point, BarSlot, Rectangle, Rectangle),
    Move(Contact, Point),
    Up(Contact, Option<Point>),
    Dismiss,
}

#[derive(Clone, Copy)]
struct Press {
    contact: Contact,
    start: Point,
    point: Point,
    at: Instant,
    strip: Rectangle,
    cell: Rectangle,
    target: BarTarget,
    layer: BarLayer,
    content: Content,
}

impl Press {
    fn moved(self, point: Point) -> bool {
        point.distance(self.start) >= self.strip.height * 0.12
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Content {
    Blank,
    CastOnly,
    Movable,
}

#[derive(Clone, Copy)]
struct Wide {
    strip: Rectangle,
    since: Instant,
}

impl Wide {
    fn bar(self, width: f32, now: Instant) -> Rectangle {
        let gap = self.strip.height * 8. / 132.;
        let t = (now.duration_since(self.since).as_secs_f32() / SLIDE.as_secs_f32()).min(1.);
        let k = 1. - (1. - t).powi(3);
        Rectangle {
            x: self.strip.x + k * (gap - self.strip.x),
            width: self.strip.width + k * (width - 2. * gap - self.strip.width),
            ..self.strip
        }
    }

    fn trash(self, width: f32) -> Rectangle {
        let h = self.strip.height * 0.64;
        Rectangle {
            x: width / 2. - h,
            y: if self.strip.y >= h + 4. {
                self.strip.y - h - 4.
            } else {
                self.strip.y + self.strip.height + 4.
            },
            width: 2. * h,
            height: h,
        }
    }
}

#[derive(Default)]
pub(in crate::companion) struct Editor {
    press: Option<Press>,
    armed: Option<(BarTarget, Rectangle)>,
    wide: Option<Wide>,
    hint: Option<(String, Instant)>,
}

#[derive(Debug, PartialEq)]
enum Action {
    Arm,
    Add(BarTarget),
    Cast(BarTarget, BarLayer),
    Drop(BarTarget, Option<BarSlot>),
}

impl Editor {
    pub(in crate::companion) fn editing(&self) -> bool {
        self.wide.is_some() || self.armed.is_some()
    }

    pub(in crate::companion) fn is_interacting(&self) -> bool {
        self.editing() || self.press.is_some()
    }

    pub(in crate::companion) fn dismiss(&mut self) -> bool {
        let active = self.is_interacting();
        *self = Self::default();
        active
    }

    pub(in crate::companion) fn animating(&self) -> bool {
        self.press.is_some() || self.wide.is_some_and(|w| w.since.elapsed() < SLIDE)
    }

    pub(in crate::companion) fn hint(&mut self, message: &str) {
        self.hint = Some((message.into(), Instant::now() + Duration::from_millis(2400)));
    }

    pub(super) fn sync(&mut self, bar: &Value, combat: bool, party: bool) {
        let locked = combat || bar["fight"] == true;
        if locked && (self.wide.is_some() || self.armed.is_some()) || !bar["e"].is_array() {
            self.dismiss();
            return;
        }
        if self.press.is_some_and(|p| {
            bar["armadaRev"] != p.target.revision
                || shown_layer(bar, p.target.slot, combat, party) != p.layer
                || (locked && p.content != Content::CastOnly)
        }) {
            self.press = None;
        }
        if self.armed.is_some_and(|(a, _)| {
            bar["armadaRev"] != a.revision
                || shown_layer(bar, a.slot, combat, party) != BarLayer::Base
        }) {
            self.armed = None;
        }
    }

    pub(super) fn tick(&mut self, now: Instant) {
        if self.hint.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.hint = None;
        }
        if let Some(p) = self.press
            && p.content == Content::Movable
            && self.wide.is_none()
            && now >= p.at + HOLD
        {
            self.wide = Some(Wide {
                strip: p.strip,
                since: now,
            });
            self.hint = None;
        }
    }

    fn event(
        &mut self,
        event: Event,
        bar: &Value,
        combat: bool,
        party: bool,
        width: f32,
        now: Instant,
    ) -> Option<Action> {
        let locked = combat || bar["fight"] == true;
        let revision = bar["armadaRev"].as_u64()?;
        self.tick(now);
        match event {
            Event::Dismiss => {
                self.dismiss();
            }
            Event::Down(contact, start, slot, strip, cell) if self.press.is_none() => {
                let target = BarTarget { slot, revision };
                if !self.armed.is_some_and(|a| a.0 == target) {
                    self.armed = None;
                }
                let layer = shown_layer(bar, slot, combat, party);
                let entry = layer.entry(bar, slot);
                if entry.is_some_and(|e| e["q"] == 1) || !layer.available(bar) || bar["any"] != 1 {
                    return None;
                }
                if locked && entry.is_none() {
                    self.hint("Not in a fight");
                    return None;
                }
                self.press = Some(Press {
                    contact,
                    start,
                    point: start,
                    at: now,
                    strip,
                    cell,
                    target,
                    layer,
                    content: match entry {
                        None => Content::Blank,
                        Some(_) if locked || layer != BarLayer::Base => Content::CastOnly,
                        Some(_) => Content::Movable,
                    },
                });
            }
            Event::Down(..) => {}
            Event::Move(contact, point) => {
                let press = self.press.as_mut().filter(|p| p.contact == contact)?;
                press.point = point;
                if self.wide.is_none() && point.distance(press.start) > press.strip.height * 0.15 {
                    if locked && now >= press.at + HOLD {
                        self.hint("Not in a fight");
                    }
                    self.press = None;
                }
            }
            Event::Up(contact, point) => {
                let p = self.press.filter(|p| p.contact == contact)?;
                self.press = None;
                let point = point?;
                if p.target.revision != revision
                    || p.layer != shown_layer(bar, p.target.slot, combat, party)
                {
                    return None;
                }
                if let Some(wide) = self.wide
                    && p.content != Content::Blank
                {
                    if locked || p.layer != BarLayer::Base || !p.moved(point) {
                        return None;
                    }
                    if wide.trash(width).contains(point) {
                        return Some(Action::Drop(p.target, None));
                    }
                    let dest = slot_at(wide.bar(width, now), 0..8, point)?;
                    if dest != p.target.slot
                        && shown_layer(bar, dest, combat, party) == BarLayer::Base
                        && !BarLayer::Base.entry(bar, dest).is_some_and(|e| e["q"] == 1)
                    {
                        return Some(Action::Drop(p.target, Some(dest)));
                    }
                    return None;
                }
                if !p.cell.contains(point) {
                    return None;
                }
                if p.content != Content::Blank {
                    return Some(Action::Cast(p.target, p.layer));
                }
                if !locked {
                    if self.armed.take().is_some_and(|a| a.0 == p.target) {
                        return Some(Action::Add(p.target));
                    }
                    self.armed = Some((p.target, p.cell));
                    return Some(Action::Arm);
                }
            }
        }
        None
    }
}

fn shown_layer(bar: &Value, slot: BarSlot, combat: bool, party: bool) -> BarLayer {
    if party && bar["ps"] == 1 && BarLayer::Party.entry(bar, slot).is_some() {
        BarLayer::Party
    } else if combat && bar["show"] == 1 && BarLayer::Combat.entry(bar, slot).is_some() {
        BarLayer::Combat
    } else {
        BarLayer::Base
    }
}

impl Companion {
    pub(in crate::companion) fn sync_belt_edit(&mut self) {
        if self.dashboard.editor.editing() {
            self.leave_home_bags();
            if let Some(controls) = &mut self.controls {
                controls.clear_touch_placement();
            }
        }
    }

    pub(in crate::companion) fn belt_event(&mut self, event: Event) -> Task<Message> {
        if self.page != Page::Home
            || !self.log.world.in_world
            || self.wheel.is_some()
            || self.context.is_some()
        {
            return Task::none();
        }
        let dashboard = &mut self.dashboard;
        let action = dashboard.editor.event(
            event,
            &self.log.world.fields["castbar"],
            dashboard.combat,
            dashboard.party_mode,
            self.viewport.width,
            Instant::now(),
        );
        self.sync_belt_edit();
        let editor = &mut self.dashboard.editor;
        match action {
            Some(Action::Arm) if self.settings.bottom.first_cast_hint() => {
                editor.hint("Hold a skill to edit")
            }
            Some(Action::Add(target)) => {
                let task = self.show(Page::Room(CONTROLLER));
                if let Some(controls) = &mut self.controls {
                    controls.add_to_bar(target);
                } else {
                    self.rooms.spell_status =
                        tr("Start WoW with the launcher to bind spells.").into();
                }
                return task;
            }
            Some(Action::Drop(..) | Action::Cast(..)) if self.controls.is_none() => {
                editor.hint("Start WoW with the launcher to bind spells.");
            }
            Some(Action::Drop(from, to)) => {
                if let Some(controls) = &mut self.controls {
                    if let Err(error) = controls.spell_action(SpellAction::Arrange { from, to }) {
                        editor.hint(&error.to_string());
                    }
                }
            }
            Some(Action::Cast(target, layer)) => {
                if let Some(controls) = &mut self.controls
                    && let Err(error) = controls.cast_bar(target, layer)
                {
                    editor.hint(&error.to_string());
                }
            }
            _ => {}
        }
        Task::none()
    }
}

fn slot_bounds(bounds: Rectangle, count: usize, index: usize) -> Rectangle {
    let pitch = ((bounds.width - 16.) / count as f32).max(1.);
    let side = (bounds.height * 0.85).min(pitch * 0.90);
    at(
        Point::new(
            bounds.x + 8. + pitch * (index as f32 + 0.5),
            bounds.center_y(),
        ),
        side,
    )
}

fn slot_at(bounds: Rectangle, range: std::ops::Range<usize>, p: Point) -> Option<BarSlot> {
    let count = range.len();
    range
        .enumerate()
        .find(|(i, _)| slot_bounds(bounds, count, *i).contains(p))
        .map(|(_, i)| BarSlot::ALL[i])
}

fn down(event: canvas::Event, cursor: mouse::Cursor) -> Option<(Contact, Point)> {
    match event {
        canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
            Some((Contact::Mouse, cursor.position()?))
        }
        canvas::Event::Touch(touch::Event::FingerPressed { id, position }) => {
            Some((Contact::Finger(id), position))
        }
        _ => None,
    }
}

#[derive(Clone)]
pub(super) struct CastBelt<'a> {
    pub(super) dashboard: &'a Dashboard,
    pub(super) numbers: bool,
    pub(super) slots: [Option<&'a Slot>; 8],
    pub(super) range: std::ops::Range<usize>,
    pub(super) interactive: bool,
}

impl CastBelt<'_> {
    pub(super) fn slot_at(&self, point: Point, bounds: Rectangle) -> Option<BarSlot> {
        slot_at(bounds, self.range.clone(), point)
    }

    fn paint(&self, frame: &mut canvas::Frame, theme: &Theme, bounds: Rectangle) {
        let colors = skin::colors(theme);
        let edge = if skin::is_classic(theme) {
            FRAME_EDGE
        } else {
            colors.edge
        };

        let rim = bevel(
            Rectangle::new(
                bounds.position() + Vector::new(1., 1.),
                bounds.size() - Size::new(2.0, 2.0),
            ),
            9.0,
        );
        frame.fill(&rim, colors.panel);
        outline(frame, &rim, edge, 2.5);
        for (index, slot) in self.slots[self.range.clone()].iter().enumerate() {
            let cell = slot_bounds(bounds, self.range.len(), index);
            let center = cell.center();
            let size = cell.width;
            let recess = bevel(cell, size * 0.1);
            frame.fill(&recess, colors.ink);
            outline(frame, &recess, edge, 1.6);
            if let Some(ring) = self.dashboard.art.get("ring_square") {
                frame.draw_image(at(center, size), ring);
            }
            let place = BarSlot::ALL[self.range.start + index];
            if !self.interactive
                && self.dashboard.editor.wide.is_some()
                && self
                    .dashboard
                    .editor
                    .press
                    .is_some_and(|p| p.target.slot == place && p.content == Content::Movable)
            {
                continue;
            }
            let Some(slot) = slot else {
                if self
                    .dashboard
                    .editor
                    .armed
                    .is_some_and(|a| a.0.slot == place)
                {
                    label(
                        frame,
                        "+",
                        center,
                        size * 0.64,
                        colors.accent,
                        Font::DEFAULT,
                    );
                }
                continue;
            };
            if let Some(art) = self.dashboard.slot_art(slot) {
                frame.draw_image(at(center, size * 0.82), &art);
            } else {
                slot_label(frame, &slot.label, center, size * 0.18, colors.text);
            }
            if let Some(look) = slot.alert {
                skills::alert(frame, center, size * 0.43, look, false);
            }
            if slot.dimmed {
                frame.fill(&recess, Color::from_rgba(0.0, 0.0, 0.0, 0.55));
            }
            if self.numbers {
                countdown(frame, self.dashboard.now, slot.cooldown, center, size);
            }
            if let Some(count) = slot.count {
                let position = center + Vector::new(size * 0.30, size * 0.31);
                label(
                    frame,
                    &count.to_string(),
                    position,
                    size * 0.2,
                    colors.text,
                    Font::DEFAULT,
                );
            }
        }
    }
}

impl canvas::Program<Message> for CastBelt<'_> {
    type State = ();

    fn update(
        &self,
        _: &mut (),
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (Status, Option<Message>) {
        if self.interactive
            && let Some((contact, point)) = down(event, cursor)
            && let Some(slot) = self.slot_at(point, bounds)
        {
            let cell = slot_bounds(bounds, self.range.len(), slot.index() - self.range.start);
            return (
                Status::Captured,
                Some(Message::Belt(Event::Down(
                    contact, point, slot, bounds, cell,
                ))),
            );
        }
        (Status::Ignored, None)
    }

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = paint::frame(renderer, bounds);
        self.paint(
            &mut frame,
            theme,
            Rectangle::new(Point::ORIGIN, bounds.size()),
        );
        vec![frame.into_geometry()]
    }
}

// Keep the original contact while it moves between panes or off the strip.
pub(in crate::companion) struct Overlay<'a> {
    pub(in crate::companion) dashboard: &'a Dashboard,
    pub(in crate::companion) numbers: bool,
}

impl canvas::Program<Message> for Overlay<'_> {
    type State = ();

    fn update(
        &self,
        _: &mut (),
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (Status, Option<Message>) {
        use canvas::Event::{Mouse, Touch};
        use mouse::{Button::Left, Event::*};
        use touch::Event::*;
        let editor = &self.dashboard.editor;
        if let Some((contact, point)) = down(event.clone(), cursor) {
            if editor.press.is_some() {
                return (Status::Captured, None);
            }
            if let Some(wide) = editor.wide {
                let bar = wide.bar(bounds.width, Instant::now());
                let action = if let Some(slot) = slot_at(bar, 0..8, point) {
                    Event::Down(contact, point, slot, bar, slot_bounds(bar, 8, slot.index()))
                } else if wide.trash(bounds.width).contains(point) || bar.contains(point) {
                    return (Status::Captured, None);
                } else {
                    Event::Dismiss
                };
                return (Status::Captured, Some(Message::Belt(action)));
            }
            if editor.armed.is_some_and(|a| !a.1.contains(point)) {
                return (Status::Ignored, Some(Message::Belt(Event::Dismiss)));
            }
        }
        // Iced can deliver down and up in one batch, before the view sees the press.
        let active = editor.press.is_some() || editor.wide.is_some();
        let action = match event {
            Mouse(CursorMoved { position }) if active => Event::Move(Contact::Mouse, position),
            Touch(FingerMoved { id, position }) if active => {
                Event::Move(Contact::Finger(id), position)
            }
            Mouse(ButtonReleased(Left)) => Event::Up(Contact::Mouse, cursor.position()),
            Mouse(CursorLeft) => Event::Up(Contact::Mouse, None),
            Touch(FingerLifted { id, position }) => Event::Up(Contact::Finger(id), Some(position)),
            Touch(FingerLost { id, .. }) => Event::Up(Contact::Finger(id), None),
            Mouse(_) | Touch(_) if active => return (Status::Captured, None),
            _ => return (Status::Ignored, None),
        };
        (
            if active {
                Status::Captured
            } else {
                Status::Ignored
            },
            Some(Message::Belt(action)),
        )
    }

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let dashboard = self.dashboard;
        let editor = &dashboard.editor;
        let colors = skin::colors(theme);
        let mut frame = paint::frame(renderer, bounds);
        if let Some(wide) = editor.wide
            && let Some(belt) = &dashboard.belt
        {
            let bar = wide.bar(bounds.width, Instant::now());
            let trash = wide.trash(bounds.width);
            let row = Rectangle {
                x: bar.x,
                width: bar.width,
                ..trash
            };
            frame.fill(&bevel(row, 6.), colors.panel);
            let drag = editor.press.filter(|p| p.content == Content::Movable);
            let removing = drag.is_some_and(|p| trash.contains(p.point));
            let red = Color::from_rgb8(174, 49, 35);
            frame.fill(&bevel(trash, 6.), if removing { red } else { colors.ink });
            outline(&mut frame, &bevel(trash, 6.), red, 2.);
            let font = (trash.height * 0.31).min(22.);
            let center = trash.center();
            label(
                &mut frame,
                tr("Remove"),
                center + Vector::new(0., trash.height * 0.23),
                font,
                colors.text,
                Font::DEFAULT,
            );
            let h = trash.height;
            let can = Rectangle::new(
                center - Vector::new(h * 0.14, h * 0.3),
                Size::new(h * 0.28, h * 0.29),
            );
            outline(&mut frame, &bevel(can, 1.), colors.text, 2.);
            frame.fill_rectangle(
                can.position() - Vector::new(h * 0.04, if removing { h * 0.14 } else { h * 0.06 }),
                Size::new(h * 0.36, 2.),
                colors.text,
            );
            label(
                &mut frame,
                tr("Drag a skill to a slot"),
                Point::new((row.x + trash.x) * 0.5, center.y),
                font,
                colors.text,
                Font::DEFAULT,
            );
            let done = Rectangle {
                x: bar.x + bar.width - trash.width,
                ..trash
            };
            outline(&mut frame, &bevel(done, 6.), colors.accent, 2.);
            label(
                &mut frame,
                tr("Done"),
                done.center(),
                font,
                colors.text,
                Font::DEFAULT,
            );
            let slots = belt.visible(dashboard.combat, dashboard.party_mode);
            CastBelt {
                dashboard,
                numbers: self.numbers,
                slots,
                range: 0..8,
                interactive: false,
            }
            .paint(&mut frame, theme, bar);
            if let Some(p) = drag
                && let Some(slot) = slots[p.target.slot.index()]
            {
                if p.moved(p.point)
                    && let Some(dest) = slot_at(bar, 0..8, p.point)
                    && dest != p.target.slot
                {
                    outline(
                        &mut frame,
                        &bevel(slot_bounds(bar, 8, dest.index()), 6.),
                        colors.accent,
                        4.,
                    );
                }
                let side = slot_bounds(bar, 8, 0).width * if removing { 0.34 } else { 1.12 };
                let c = if removing {
                    can.center()
                } else {
                    let margin = side * 0.5 + 2.;
                    Point::new(
                        p.point.x.max(margin).min(bounds.width - margin),
                        p.point.y.max(margin).min(bounds.height - margin),
                    )
                };
                let shape = bevel(at(c, side), 5.);
                frame.fill(&shape, colors.ink);
                if let Some(icon) = dashboard.slot_art(slot) {
                    frame.draw_image(at(c, side * 0.92), &icon);
                } else {
                    slot_label(&mut frame, &slot.label, c, side * 0.2, colors.text);
                }
                outline(&mut frame, &shape, colors.accent, 2.);
            }
        }
        if let Some((hint, _)) = &editor.hint {
            let y = editor
                .wide
                .map(|w| w.trash(bounds.width).y - 26.)
                .or_else(|| editor.armed.map(|(_, cell)| cell.y - 52.))
                .unwrap_or(35.)
                .max(25.);
            let tag = Rectangle::new(
                Point::new(bounds.width * 0.12, y - 21.),
                Size::new(bounds.width * 0.76, 42.),
            );
            frame.fill(&bevel(tag, 6.), colors.ink);
            outline(&mut frame, &bevel(tag, 6.), colors.accent, 1.5);
            label(
                &mut frame,
                tr(hint),
                tag.center(),
                16.,
                colors.text,
                Font::DEFAULT,
            );
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::companion::icons::LiveIcons;
    use iced::widget::canvas::Program;
    use serde_json::json;
    use std::{path::Path, rc::Rc};

    fn bar() -> Value {
        json!({"n":8,"pp":[39,19],"armadaRev":7,"any":1,"e":[{"s":1,"id":331,"c":0},{"s":3,"id":332,"c":2}],
            "fl":1,"show":1,"f":[{"s":1,"id":400,"c":9}],"pl":1,"ps":1,"p":[{"s":1,"id":900,"c":17}]})
    }

    const WIDTH: f32 = 760.;
    const STRIP: Rectangle = Rectangle {
        x: 5.,
        y: 487.,
        width: 372.,
        height: 81.,
    };

    fn press(slot: BarSlot) -> Event {
        let cell = slot_bounds(STRIP, 8, slot.index());
        Event::Down(Contact::Mouse, cell.center(), slot, STRIP, cell)
    }

    #[test]
    fn quick_touch_arms_then_opens_the_same_slot_even_in_one_frame() {
        let dashboard = Dashboard::new(Path::new(""), None, Rc::new(LiveIcons::new(false)), 1.);
        let belt = CastBelt {
            dashboard: &dashboard,
            numbers: false,
            slots: [None; 8],
            range: 0..8,
            interactive: true,
        };
        let point = Point::new(80., 528.);
        let id = touch::Finger(42);
        let down = canvas::Event::Touch(touch::Event::FingerPressed {
            id,
            position: point,
        });
        let up = canvas::Event::Touch(touch::Event::FingerLifted {
            id,
            position: point,
        });
        let (_, Some(Message::Belt(start))) =
            belt.update(&mut (), down, STRIP, mouse::Cursor::Unavailable)
        else {
            panic!()
        };
        let overlay = Overlay {
            dashboard: &dashboard,
            numbers: false,
        };
        let (_, Some(Message::Belt(end))) =
            overlay.update(&mut (), up, STRIP, mouse::Cursor::Unavailable)
        else {
            panic!()
        };
        let mut editor = Editor::default();
        let now = Instant::now();
        for expected in [
            Action::Arm,
            Action::Add(BarTarget {
                slot: BarSlot::new(2).unwrap(),
                revision: 7,
            }),
        ] {
            assert_eq!(editor.event(start, &bar(), false, false, WIDTH, now), None);
            assert_eq!(
                editor.event(end, &bar(), false, false, WIDTH, now),
                Some(expected)
            );
        }
    }

    #[test]
    fn held_skill_moves_swaps_or_leaves_only_through_trash() {
        let mut editor = Editor::default();
        let slot = BarSlot::new(1).unwrap();
        let target = BarTarget { slot, revision: 7 };
        let t = Instant::now();
        for (point, expected) in [
            (Point::new(35., 527.), None),
            (Point::new(400., 180.), None),
            (
                Point::new(243., 526.),
                Some(Action::Drop(target, BarSlot::new(3))),
            ),
            (
                Point::new(700., 526.),
                Some(Action::Drop(target, BarSlot::new(8))),
            ),
            (Point::new(381., 455.), Some(Action::Drop(target, None))),
        ] {
            editor.event(press(slot), &bar(), false, false, WIDTH, t);
            editor.tick(t + HOLD);
            let up = Event::Up(Contact::Mouse, Some(point));
            assert_eq!(
                editor.event(up, &bar(), false, false, WIDTH, t + HOLD + SLIDE),
                expected
            );
            assert_eq!(
                editor.event(up, &bar(), false, false, WIDTH, t + HOLD + SLIDE),
                None
            );
            editor.dismiss();
        }
        for (combat, changed, lost) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            editor.event(press(slot), &bar(), false, false, WIDTH, t);
            editor.tick(t + HOLD);
            let mut state = bar();
            if changed {
                state["armadaRev"] = json!(8);
            }
            editor.sync(&state, combat, false);
            let up = Event::Up(Contact::Mouse, (!lost).then_some(Point::new(381., 455.)));
            assert_eq!(
                editor.event(up, &state, combat, false, WIDTH, t + HOLD),
                None
            );
            editor.dismiss();
        }
    }

    #[test]
    fn displayed_layer_casts_once_and_combat_never_lifts_a_base_skill() {
        let now = Instant::now();
        for (number, combat, party, layer) in [
            (1, false, false, BarLayer::Base),
            (1, true, false, BarLayer::Combat),
            (1, true, true, BarLayer::Party),
            (3, true, false, BarLayer::Base),
        ] {
            let mut editor = Editor::default();
            let slot = BarSlot::new(number).unwrap();
            let start = press(slot);
            let mut act = |event, now| editor.event(event, &bar(), combat, party, WIDTH, now);
            act(start, now);
            let up = Event::Up(
                Contact::Mouse,
                Some(slot_bounds(STRIP, 8, slot.index()).center()),
            );
            let time = if combat { now + HOLD } else { now };
            assert_eq!(
                act(up, time),
                Some(Action::Cast(BarTarget { slot, revision: 7 }, layer))
            );
            assert_eq!(act(up, time), None);
        }
    }
}

use std::time::{Duration, Instant};

use iced::widget::canvas;
use iced::{Color, Font, Point, Rectangle, Renderer, Size, Theme, Vector, mouse, touch};
use serde_json::Value;

use super::{Cast, Dashboard, FRAME_EDGE, Slot, clean_text};
use crate::companion::bottom::Preferences;
use crate::companion::{
    Message,
    controller::{self, Face, skills},
    paint::{self, at, bevel, label, outline, polygon},
};
use crate::input_controls::TouchCast;
use crate::localization::tr;
use crate::skin::{self, Colors};

#[derive(Clone, Copy)]
pub(super) struct ControllerBand<'a> {
    pub(super) dashboard: &'a Dashboard,
    pub(super) scale: f32,
    pub(super) controller: controller::Display,
    pub(super) combat: bool,
    pub(super) grows: bool,
    pub(super) thin: bool,
    pub(super) prefs: Preferences,
    pub(super) touch_cast: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Contact {
    Mouse,
    Finger(touch::Finger),
}

impl ControllerBand<'_> {
    fn slot_bounds(&self, index: usize, width: f32) -> Rectangle {
        let left = index < 4;
        let center = width * if left { 333.0 / 1240.0 } else { 888.0 / 1240.0 };
        let part = index % 4;
        let across = [-1.0, 0.0, 1.0, 0.0][part];
        let down = [0.0, -1.0, 0.0, 1.0][part];
        let (x, y, size) = if self.thin {
            let offset = [-1.5, -0.5, 1.5, 0.5][part];
            let pitch = (width / 12.0).min(104.0);
            (center + offset * pitch, 66.0, 0.91 * pitch)
        } else if self.grows {
            let pitch = (width / 7.0).min(170.0);
            (
                center + across * pitch,
                210.0 + down * 92.0,
                if left { 172.0 } else { 164.0 },
            )
        } else {
            (
                center + across * 96.0,
                106.0 + down * 51.0,
                if left { 93.0 } else { 89.0 },
            )
        };
        at(Point::new(x, y), size)
    }

    pub(super) fn slot_at(&self, point: Point, bounds: Rectangle) -> Option<usize> {
        if !bounds.contains(point) {
            return None;
        }
        let local = Point::new(
            (point.x - bounds.x) / self.scale,
            (point.y - bounds.y) / self.scale,
        );
        let width = bounds.width / self.scale;
        (0..self.dashboard.actions.len()).rev().find_map(|index| {
            let slot = self.slot_bounds(index, width);
            let hit = if index < 4 {
                slot.contains(local)
            } else {
                slot.center().distance(local) <= slot.width / 2.0
            };
            hit.then_some(self.controller.at_position(index))
        })
    }

    fn cast_at(&self, point: Point, bounds: Rectangle) -> Option<TouchCast> {
        self.slot_at(point, bounds)
            .filter(|_| self.touch_cast)
            .and_then(|slot| self.dashboard.actions[slot].touch_cast)
    }
}

impl canvas::Program<Message> for ControllerBand<'_> {
    type State = Option<(Contact, TouchCast)>;

    fn update(
        &self,
        pressed: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<Message>) {
        use canvas::Event::{Mouse, Touch};
        use canvas::event::Status::{Captured, Ignored};
        use mouse::{Button::Left, Event::*};
        use touch::Event::*;

        let (contact, point, down) = match event {
            Mouse(ButtonPressed(Left)) => (Contact::Mouse, cursor.position(), true),
            Mouse(ButtonReleased(Left)) => (Contact::Mouse, cursor.position(), false),
            Mouse(CursorLeft) => (Contact::Mouse, None, false),
            Touch(FingerPressed { id, position }) => (Contact::Finger(id), Some(position), true),
            Touch(FingerLifted { id, position }) => (Contact::Finger(id), Some(position), false),
            Touch(FingerLost { id, .. }) => (Contact::Finger(id), None, false),
            _ => return (Ignored, None),
        };
        let target = point.and_then(|point| self.cast_at(point, bounds));
        if down && pressed.is_none_or(|(active, _)| active == contact) {
            *pressed = target.map(|cell| (contact, cell));
            if pressed.is_some() {
                return (Captured, None);
            }
        }
        if !down && pressed.is_some_and(|(active, _)| active == contact) {
            let (_, cell) = pressed.take().expect("pressed contact matched");
            return (
                Captured,
                target
                    .filter(|&target| target == cell)
                    .map(Message::TouchCast),
            );
        }
        (Ignored, None)
    }

    fn mouse_interaction(
        &self,
        _: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor
            .position()
            .and_then(|point| self.cast_at(point, bounds))
            .is_some()
        {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        _: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let colors = skin::colors(theme);
        let edge = if skin::is_classic(theme) {
            FRAME_EDGE
        } else {
            colors.edge
        };
        let dashboard = self.dashboard;
        let mut frame = paint::frame(renderer, bounds);
        frame.scale(self.scale);
        let width = bounds.width / self.scale;
        let height = bounds.height / self.scale;
        let thin = self.thin;
        if self.combat {
            frame.fill_rectangle(
                Point::ORIGIN,
                Size::new(width, height),
                canvas::Gradient::Linear(
                    canvas::gradient::Linear::new(Point::ORIGIN, Point::new(0.0, height))
                        .add_stop(0.0, Color::from_rgba8(97, 19, 7, 0.46))
                        .add_stop(1.0, Color::TRANSPARENT),
                ),
            );
        }
        let (shoulders, triggers) = self.controller.glyphs.shoulders();
        for (side, color) in [
            (0, Color::from_rgb8(91, 212, 83)),
            (1, Color::from_rgb8(239, 73, 62)),
        ] {
            let right = side == 1;
            let x = |px| if right { width - px } else { px };
            let depth = if thin { 85.0 } else { 99.0 };
            let plate = polygon(
                [
                    (x(4.0), 36.0),
                    (x(37.0), 3.0),
                    (x(126.0), 3.0),
                    (x(126.0), depth),
                    (x(4.0), depth),
                ]
                .map(|(x, y)| Point::new(x, y)),
            );
            frame.fill(
                &plate,
                if skin::is_classic(theme) {
                    Color::from_rgb8(32, 25, 17)
                } else {
                    colors.panel
                },
            );
            outline(&mut frame, &plate, edge, 3.0);
            let center = Point::new(x(65.0), 48.0);
            if dashboard.controller_live {
                outline(&mut frame, &canvas::Path::circle(center, 20.0), color, 4.0);
                for (dx, dy) in [(22.0, 0.0), (-22.0, 0.0), (0.0, 22.0), (0.0, -22.0)] {
                    frame.fill(
                        &canvas::Path::circle(center + Vector::new(dx, dy), 3.8),
                        color,
                    );
                }
            }
            let badge = Point::new(x(114.0), depth - 7.0);
            metal(
                &mut frame,
                Rectangle::new(badge - Vector::new(21.0, 8.0), Size::new(42.0, 16.0)),
                false,
                false,
                false,
                theme,
            );
            label(
                &mut frame,
                shoulders[side],
                badge,
                14.0,
                colors.text,
                Font::DEFAULT,
            );
            if !thin {
                let center = Point::new(x(65.0), 133.0);
                let cap = canvas::Path::new(|path| {
                    path.arc(canvas::path::Arc {
                        center,
                        radius: 24.0,
                        start_angle: std::f32::consts::PI.into(),
                        end_angle: std::f32::consts::TAU.into(),
                    });
                    path.close();
                });
                frame.fill(&cap, colors.ink);
                outline(&mut frame, &cap, edge, 2.0);
                label(
                    &mut frame,
                    triggers[side],
                    center - Vector::new(0.0, 10.0),
                    15.0,
                    colors.muted,
                    Font::DEFAULT,
                );
            }
        }

        for index in 0..dashboard.actions.len() {
            let action_slot = self.controller.at_position(index);
            let slot = &dashboard.actions[action_slot];
            let left = index < 4;
            let part = index % 4;
            let square = self.slot_bounds(index, width);
            let center = square.center();
            let size = square.width;
            if let Some(plate) = dashboard.plates[action_slot]
                .as_ref()
                .filter(|_| dashboard.controller_live)
            {
                frame.draw_image(square, plate);
                if slot.checked {
                    outline(
                        &mut frame,
                        &canvas::Path::circle(center, size / 2.0),
                        colors.accent,
                        3.0,
                    );
                }
            } else {
                metal(
                    &mut frame,
                    square,
                    !left,
                    dashboard.controller_live,
                    slot.checked,
                    theme,
                );
                metal(
                    &mut frame,
                    at(center, size * 0.79),
                    !left,
                    false,
                    false,
                    theme,
                );
            }
            if let Some(art) = dashboard.slot_art(slot) {
                frame.draw_image(at(center, size * 0.57), &art);
            } else {
                slot_label(&mut frame, &slot.label, center, size * 0.17, colors.text);
            }
            if let Some(look) = slot.alert {
                skills::alert(&mut frame, center, size * 0.44, look, false);
            }
            if let Some(alt) = &slot.alternate {
                let badge = center + Vector::new(-size * 0.29, size * 0.29);
                let radius = size * 0.19;
                let ring = canvas::Path::circle(badge, radius);
                frame.fill(&ring, colors.ink);
                outline(&mut frame, &ring, edge, 2.);
                if let Some(icon) = alt.icon.and_then(|id| dashboard.icons.get(id)) {
                    frame.draw_image(at(badge, radius * 1.35), &icon);
                } else {
                    let initial = alt.label.chars().next().unwrap_or('·');
                    label(
                        &mut frame,
                        &initial.to_string(),
                        badge,
                        radius,
                        colors.text,
                        Font::DEFAULT,
                    );
                }
                if let Some(look) = alt.alert {
                    skills::alert(&mut frame, badge, radius, look, true);
                }
            }
            let badge = center + Vector::new(size * 0.31, size * -0.28);
            if left {
                let angle = part as f32 * std::f32::consts::FRAC_PI_2;
                let triangle = [(-1.0, 0.0), (0.66, -0.85), (0.66, 0.85)].map(|(x, y)| {
                    badge
                        + Vector::new(
                            x * angle.cos() - y * angle.sin(),
                            x * angle.sin() + y * angle.cos(),
                        ) * (size * 0.085)
                });
                frame.fill(
                    &polygon(triangle),
                    if dashboard.controller_live {
                        Color::from_rgb8(200, 170, 110)
                    } else {
                        colors.muted
                    },
                );
            } else if let Some(face) = Face::for_slot(action_slot) {
                let glyph = self.controller.glyphs.badge(face);
                if let Some(art) = dashboard.art.get(glyph.art) {
                    frame.draw_image(at(badge, size * 0.44), art);
                } else {
                    metal(&mut frame, at(badge, size * 0.34), true, true, false, theme);
                    label(
                        &mut frame,
                        glyph.symbol,
                        badge,
                        size * 0.23,
                        glyph.ink,
                        Font::DEFAULT,
                    );
                }
            }
            if let Some(fill) = slot.charge.and_then(|c| c.progress(Instant::now())) {
                let radius = size * 0.48;
                let ring = if fill >= 1. {
                    canvas::Path::circle(center, radius)
                } else {
                    canvas::Path::new(|path| {
                        let start = -std::f32::consts::FRAC_PI_2;
                        path.arc(canvas::path::Arc {
                            center,
                            radius,
                            start_angle: start.into(),
                            end_angle: (start + fill * std::f32::consts::TAU).into(),
                        });
                    })
                };
                outline(&mut frame, &ring, skin::GOLD, size * 0.055);
            }
        }

        if !self.grows {
            let x = width / 2.0;
            if dashboard.controller_live {
                label(
                    &mut frame,
                    &dashboard.clock.time,
                    Point::new(x, if thin { 40.0 } else { 42.0 }),
                    if thin { 23.0 } else { 31.0 },
                    colors.text,
                    Font {
                        weight: iced::font::Weight::Bold,
                        ..Font::DEFAULT
                    },
                );
                let badges = dashboard.clock.badges(self.prefs);
                let columns = if thin { 6 } else { 3 };
                let pitch = if thin { 120.0 } else { 110.0 };
                let top = if thin { 115.0 } else { 96.0 };
                for (index, cells) in badges.chunks(columns).enumerate() {
                    let y = top + index as f32 * 47.0;
                    for (column, (caption, value)) in cells.iter().enumerate() {
                        let x = x + (column as f32 - (cells.len() - 1) as f32 * 0.5) * pitch;
                        let caption: String = caption.chars().take(15).collect();
                        label(
                            &mut frame,
                            &caption,
                            Point::new(x, y),
                            14.0,
                            colors.accent,
                            Font::DEFAULT,
                        );
                        label(
                            &mut frame,
                            value,
                            Point::new(x, y + 17.0),
                            15.0,
                            colors.text,
                            Font::DEFAULT,
                        );
                    }
                }
            } else if !thin {
                label(
                    &mut frame,
                    tr("Waiting for controller"),
                    Point::new(x, 82.0),
                    18.0,
                    colors.muted,
                    Font::DEFAULT,
                );
            }
        }
        if self.combat && dashboard.fight && self.prefs.swing_timer {
            let y = if self.grows {
                height - 19.0
            } else {
                height - 33.0
            };
            let width = (width - 6.0) * 0.5;
            for (index, (swing, color)) in dashboard
                .swings
                .iter()
                .zip([
                    Color::from_rgb8(201, 158, 77),
                    Color::from_rgb8(103, 151, 205),
                ])
                .enumerate()
            {
                if let Some(progress) = swing.as_ref().and_then(|swing| swing.progress()) {
                    let x = 3.0 + width * index as f32;
                    frame.fill_rectangle(Point::new(x, y), Size::new(width, 5.0), colors.ink);
                    frame.fill_rectangle(Point::new(x, y), Size::new(width * progress, 5.0), color);
                }
            }
        }
        if let Some((cast, progress)) = dashboard.cast_progress() {
            let y = if self.grows { 4.0 } else { height - 17.0 };
            let lane = if self.grows { 20.0 } else { 12.0 };
            draw_cast(
                &mut frame,
                Rectangle::new(Point::new(3.0, y), Size::new(width - 6.0, lane)),
                cast,
                progress,
                colors,
                edge,
            );
        }
        vec![frame.into_geometry()]
    }
}

#[derive(Clone)]
pub(super) struct CastBelt<'a> {
    pub(super) dashboard: &'a Dashboard,
    pub(super) slots: [Option<&'a Slot>; 8],
    pub(super) range: std::ops::Range<usize>,
}

impl CastBelt<'_> {
    fn slot_bounds(&self, bounds: Rectangle, index: usize) -> Rectangle {
        let pitch = ((bounds.width - 16.0) / self.range.len() as f32).max(1.0);
        let size = (bounds.height * 0.85).min(pitch * 0.90);
        at(
            Point::new(8.0 + pitch * (index as f32 + 0.5), bounds.height / 2.0),
            size,
        )
    }

    pub(super) fn occupied(&self, point: Point, bounds: Rectangle) -> bool {
        let local = point - (bounds.position() - Point::ORIGIN);
        self.slots[self.range.clone()]
            .iter()
            .enumerate()
            .any(|(i, slot)| slot.is_some() && self.slot_bounds(bounds, i).contains(local))
    }
}

impl canvas::Program<Message> for CastBelt<'_> {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let colors = skin::colors(theme);
        let edge = if skin::is_classic(theme) {
            FRAME_EDGE
        } else {
            colors.edge
        };
        let mut frame = paint::frame(renderer, bounds);
        let rim = bevel(
            Rectangle::new(Point::new(1.0, 1.0), bounds.size() - Size::new(2.0, 2.0)),
            9.0,
        );
        frame.fill(&rim, colors.panel);
        outline(&mut frame, &rim, edge, 2.5);
        for (index, slot) in self.slots[self.range.clone()].iter().enumerate() {
            let cell = self.slot_bounds(bounds, index);
            let center = cell.center();
            let size = cell.width;
            let recess = bevel(cell, size * 0.1);
            frame.fill(&recess, colors.ink);
            outline(&mut frame, &recess, edge, 1.6);
            if let Some(ring) = self.dashboard.art.get("ring_square") {
                frame.draw_image(at(center, size), ring);
            }
            let Some(slot) = slot else { continue };
            if let Some(art) = self.dashboard.slot_art(slot) {
                frame.draw_image(at(center, size * 0.82), &art);
            } else {
                slot_label(&mut frame, &slot.label, center, size * 0.18, colors.text);
            }
            if let Some(look) = slot.alert {
                skills::alert(&mut frame, center, size * 0.43, look, false);
            }
            if slot.dimmed {
                frame.fill(&recess, Color::from_rgba(0.0, 0.0, 0.0, 0.55));
            }
            if let Some(count) = slot.count {
                let position = center + Vector::new(size * 0.30, size * 0.31);
                label(
                    &mut frame,
                    &count.to_string(),
                    position,
                    size * 0.2,
                    colors.text,
                    Font::DEFAULT,
                );
            }
        }
        vec![frame.into_geometry()]
    }
}

pub(super) struct DockTrack<'a> {
    pub(super) dashboard: &'a Dashboard,
    pub(super) in_room: bool,
}

impl canvas::Program<Message> for DockTrack<'_> {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let colors = skin::colors(theme);
        let edge = if skin::is_classic(theme) {
            FRAME_EDGE
        } else {
            colors.edge
        };
        let mut frame = paint::frame(renderer, bounds);
        let width = bounds.width;
        let height = bounds.height;
        if self.in_room
            && let Some((cast, progress)) = self.dashboard.cast_progress()
        {
            let track = Rectangle::new(
                Point::new(8.0, height * 0.14),
                Size::new(width - 16.0, height * 0.72),
            );
            draw_cast(&mut frame, track, cast, progress, colors, edge);
        } else if let Some(image) = self.dashboard.tracking.image(bounds.size(), theme) {
            frame.draw_image(Rectangle::with_size(bounds.size()), &image);
        }
        vec![frame.into_geometry()]
    }
}

fn draw_cast(
    frame: &mut canvas::Frame,
    track: Rectangle,
    cast: &Cast,
    progress: f32,
    colors: Colors,
    edge: Color,
) {
    frame.fill_rectangle(track.position(), track.size(), colors.ink);
    frame.fill_rectangle(
        track.position() + Vector::new(2.0, 2.0),
        Size::new((track.width - 4.0) * progress, track.height - 4.0),
        if cast.channel {
            Color::from_rgb8(102, 153, 202)
        } else {
            Color::from_rgb8(193, 155, 83)
        },
    );
    outline(
        frame,
        &canvas::Path::rectangle(track.position(), track.size()),
        edge,
        1.5,
    );
    let center = Point::new(track.x + track.width * 0.25, track.center_y());
    slot_label(frame, &cast.name, center, track.height * 0.85, colors.text);
}

fn metal(
    frame: &mut canvas::Frame,
    bounds: Rectangle,
    round: bool,
    live: bool,
    selected: bool,
    theme: &Theme,
) {
    let colors = skin::colors(theme);
    let classic = skin::is_classic(theme);
    let path = if round {
        canvas::Path::circle(bounds.center(), bounds.height / 2.0)
    } else {
        bevel(bounds, bounds.height * 0.14)
    };
    let top = match (classic, live) {
        (true, true) => Color::from_rgb8(60, 46, 25),
        (true, false) => Color::from_rgb8(43, 36, 27),
        (false, true) => colors.raised,
        (false, false) => colors.panel,
    };
    let edge = if selected {
        colors.accent
    } else if !classic {
        colors.edge
    } else if live {
        Color::from_rgb8(131, 112, 83)
    } else {
        FRAME_EDGE
    };
    frame.fill(
        &path,
        canvas::Gradient::Linear(
            canvas::gradient::Linear::new(
                bounds.position(),
                bounds.position() + Vector::new(0.0, bounds.height),
            )
            .add_stop(0.0, top)
            .add_stop(1.0, colors.ink),
        ),
    );
    outline(frame, &path, edge, 2.3);
}

fn slot_label(frame: &mut canvas::Frame, value: &str, center: Point, size: f32, color: Color) {
    let count = value.chars().count();
    let size = size * (12.0 / count.max(12) as f32).max(0.62);
    let mut value: String = value.chars().take(18).collect();
    if count > 18 {
        value.push('…');
    }
    label(
        frame,
        &value,
        center,
        size,
        color,
        Font {
            weight: iced::font::Weight::Bold,
            ..Font::DEFAULT
        },
    );
}

pub(super) fn active_cast(state: &Value) -> Option<Cast> {
    let cast = &state["cs"];
    let (start, end, game_time) = (
        cast["s"].as_f64()?,
        cast["e"].as_f64()?,
        state["g"].as_f64()?,
    );
    if !(start <= game_time && game_time < end) {
        return None;
    }
    let duration = Duration::try_from_secs_f64(end - start).ok()?;
    let left = Duration::try_from_secs_f64(end - game_time).ok()?;
    let name = clean_text(&cast["nm"]);
    Some(Cast {
        name: if name.is_empty() {
            tr("Casting").into()
        } else {
            name
        },
        ends: Instant::now().checked_add(left)?,
        duration: duration.as_secs_f32(),
        channel: cast["k"].as_str() == Some("h"),
    })
}

#[cfg(test)]
mod tests {
    use std::{path::Path, rc::Rc};

    use iced::widget::canvas::Program as _;
    use serde_json::json;

    use super::*;
    use crate::companion::icons::LiveIcons;

    #[test]
    fn a_room_or_loot_window_keeps_the_wanted_toolbar_but_never_replaces_combat_or_party() {
        let mut dashboard = Dashboard::new(Path::new(""), None, Rc::new(LiveIcons::new(false)), 1.);
        let mut fields = json!({
            "actionbar": {"hud":{"ok":true,"L":{"n":[{"p":1,"n":"Heal","c":0},{"p":2,"n":"Shield"}]}},"hudS":{"bu":1}},
            "padmap":{"dpad":{"on":false,"want":true,"aside":"room","d":{"1":"map"}}}
        });
        for (aside, usable, combat, party, toolbar) in [
            ("room", 1, false, false, true),
            ("LootFrame", 0, false, false, true),
            ("LootFrame", 1, false, false, false),
            ("room", 1, true, false, false),
            ("room", 1, false, true, false),
        ] {
            fields["padmap"]["dpad"]["aside"] = json!(aside);
            fields["actionbar"]["hudS"] = json!({"c":combat,"bu":usable});
            fields["party"] = json!({"on":party});
            dashboard.update(&fields, &Default::default());
            assert_eq!(dashboard.actions[0].art.as_deref() == Some("map"), toolbar);
            assert_eq!(dashboard.actions[0].touch_cast.is_none(), toolbar);
            assert_eq!(dashboard.actions[1].label.is_empty(), toolbar);
        }
    }

    #[test]
    fn alerts_follow_the_matching_place_and_side_even_when_the_belt_shares_the_spell() {
        use crate::world::{Docs, SkillAlerts, SkillLook, SkillPlace};
        let mut dashboard = Dashboard::new(Path::new(""), None, Rc::new(LiveIcons::new(false)), 1.);
        let mut fields = json!({
            "actionbar": {"hud":{"ok":true,"L":{"n":[{"p":5,"k":"spell","id":332},{"p":6,"k":"spell","n":"Inspect","id":500,"c":5}]}},
                "hudS":{"bu":1,"c":true,"fs":[{"i":332,"u":1},{"i":331,"u":0,"cd":1}]}},
            "padmap":{"sets":[{"set":1,"slots":[{"pos":6,"kind":"fixed","cf":{"n":"Flash Heal","id":332},"hc":{"id":331,"n":"Heal"}}]}]},
            "castbar":{"e":[{"s":1,"id":332}]}
        });
        let main = SkillLook::parse(json!({"c":1}).as_object().unwrap());
        let alt = SkillLook::parse(json!({"c":5,"b":1}).as_object().unwrap());
        let docs = Docs {
            alerts: Some(SkillAlerts {
                fight: true,
                missing: vec![331],
                looks: [(332, main)].into(),
                places: vec![SkillPlace {
                    set: 1,
                    position: 6,
                    id: 332,
                    hold_id: 331,
                    press: Some(main),
                    hold: Some(alt),
                }],
            }),
            ..Default::default()
        };
        dashboard.update(&fields, &docs);
        assert_eq!(dashboard.actions[5].label, "Flash Heal");
        assert!(dashboard.actions[5].touch_cast.is_none());
        assert_eq!(dashboard.actions[5].alert, Some(main));
        assert_eq!(
            dashboard.actions[5].alternate.as_ref().unwrap().alert,
            Some(alt)
        );
        assert_eq!(dashboard.actions[4].alert, None);
        assert_eq!(
            dashboard.belt.as_ref().unwrap().base[0]
                .as_ref()
                .unwrap()
                .alert,
            Some(main)
        );
        fields["actionbar"]["hudS"]["fs"][0]["cd"] = json!(1);
        dashboard.update(&fields, &docs);
        assert_eq!(dashboard.actions[5].alert, None);
        fields["actionbar"]["hudS"]["c"] = json!(false);
        dashboard.update(&fields, &docs);
        assert!(dashboard.actions[5].alternate.is_none());
        assert!(dashboard.actions[5].touch_cast.is_some());
        assert_eq!(dashboard.actions[5].alert, None);
    }

    #[test]
    fn finger_lift_on_the_pressed_spell_casts_once() {
        let mut dashboard =
            Dashboard::new(Path::new(""), None, Rc::new(LiveIcons::new(false)), 1.0);
        dashboard.update(
            &json!({
                "actionbar": {
                    "hud": {"ok": true, "L": {"n": [{"p": 1, "n": "Heal", "c": 0}]}},
                    "hudS": {"bu": 1},
                }
            }),
            &Default::default(),
        );
        let band = ControllerBand {
            dashboard: &dashboard,
            scale: 0.5,
            controller: controller::State::new().display(),
            combat: false,
            grows: false,
            thin: false,
            prefs: Preferences::default(),
            touch_cast: true,
        };
        let bounds = Rectangle::new(Point::new(20.0, 10.0), Size::new(620.0, 113.0));
        let position = Point::new(138.5, 63.0);
        let id = touch::Finger(1);
        let mut state = None;
        let mut send = |event| {
            band.update(
                &mut state,
                canvas::Event::Touch(event),
                bounds,
                mouse::Cursor::Unavailable,
            )
            .1
        };
        use touch::Event::*;
        assert!(send(FingerPressed { id, position }).is_none());
        assert!(
            send(FingerLifted {
                id: touch::Finger(2),
                position
            })
            .is_none()
        );
        assert!(matches!(
            send(FingerLifted { id, position }),
            Some(Message::TouchCast(cell)) if Some(cell) == TouchCast::from_report(&json!(0))
        ));
        assert!(send(FingerLifted { id, position }).is_none());
        assert!(send(FingerPressed { id, position }).is_none());
        assert!(send(FingerLost { id, position }).is_none());
        assert!(send(FingerLifted { id, position }).is_none());
    }
}

use std::time::{Duration, Instant};

use iced::widget::canvas;
use iced::{Color, Font, Point, Rectangle, Renderer, Size, Theme, Vector, mouse, touch};
use serde_json::Value;

use super::{Cast, Cooldown, Dashboard, FRAME_EDGE, clean_text};
use crate::companion::bottom::Preferences;
use crate::companion::{
    Message,
    controller::{self, skills},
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
    pub(super) grow: f32,
    pub(super) thin: bool,
    pub(super) prefs: Preferences,
    pub(super) touch_cast: bool,
    pub(super) slide: f32,
    pub(super) compact: f32,
    pub(super) overlay: Option<CombatOverlay>,
}

#[derive(Clone, Copy)]
pub(super) struct CombatOverlay {
    pub(super) progress: f32,
    pub(super) started: Option<Instant>,
}

impl CombatOverlay {
    fn offset(self) -> f32 {
        (self.progress - 1.) * COMBAT_HEIGHT
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::companion) enum Contact {
    Mouse,
    Finger(touch::Finger),
}

pub(super) const COMBAT_HEIGHT: f32 = 416.;

pub(super) fn rest_height(thin: bool) -> f32 {
    if thin { 178. } else { 304. }
}

pub(super) fn band_height(thin: bool, compact: f32) -> f32 {
    let full = rest_height(thin);
    let small = if thin { 146. } else { 190. };
    full + (small - full) * compact
}

impl<'a> ControllerBand<'a> {
    pub(super) fn view(self, height: f32) -> iced::Element<'a, Message> {
        use iced::Fill;
        use iced::advanced::image::{Handle, Image};
        use iced::widget::{Space, canvas, container, stack};
        use std::sync::LazyLock;

        const GRAIN: &[u8] = include_bytes!("../../../art/room_grain.png");
        static TEXTURE: LazyLock<Image> = LazyLock::new(|| {
            Image::new(Handle::from_bytes(GRAIN))
                .opacity(0.14_f32)
                .snap(true)
        });
        static BRONZE: LazyLock<Handle> = LazyLock::new(|| {
            let grain = image::load_from_memory(GRAIN)
                .expect("bundled room grain")
                .into_luma8();
            let (width, height) = (grain.width() * 2, grain.height() / 2);
            let pixels = image::RgbaImage::from_fn(width, height, |x, y| {
                let dx = 2. * x as f32 / width as f32 - 1.;
                let dy = y as f32 / height as f32;
                let radius = ((dx * dx + dy * dy) / 2.).sqrt();
                let (from, to, t) = if radius < 0.52 {
                    ([61., 46., 26.], [23., 20., 20.], radius / 0.52)
                } else {
                    ([23., 20., 20.], [9., 9., 11.], (radius - 0.52) / 0.48)
                };
                let fleck = grain.get_pixel(x % grain.width(), y)[0] as f32;
                let mut pixel = image::Rgba([0, 0, 0, 255]);
                for i in 0..3 {
                    let color = from[i] + t * (to[i] - from[i]);
                    pixel[i] = (color + (fleck - color) * 0.035).round() as u8;
                }
                pixel
            });
            Handle::from_rgba(width, height, pixels.into_raw())
        });

        struct Backdrop {
            compact: f32,
        }

        impl canvas::Program<Message> for Backdrop {
            type State = ();

            fn draw(
                &self,
                _: &(),
                renderer: &Renderer,
                theme: &Theme,
                bounds: Rectangle,
                _: mouse::Cursor,
            ) -> Vec<canvas::Geometry> {
                let mut frame = paint::frame(renderer, bounds);
                let area = Rectangle::with_size(bounds.size());
                if skin::is_classic(theme) {
                    let compact_crop = iced::padding::top(area.height * 2. * self.compact);
                    frame.draw_image(area.expand(compact_crop), &*BRONZE);
                } else {
                    let cover = at(area.center(), area.width.max(area.height));
                    frame.draw_image(cover, TEXTURE.clone());
                }
                vec![frame.into_geometry()]
            }
        }

        let base = container(Space::new(Fill, height)).style(|theme| {
            if skin::is_classic(theme) {
                return container::Style::default();
            }
            let colors = skin::colors(theme);
            container::Style::default().background(
                iced::gradient::Linear::new(iced::Radians(std::f32::consts::PI))
                    .add_stop(0., colors.panel)
                    .add_stop(1., colors.ink),
            )
        });
        let material = canvas(Backdrop {
            compact: self.compact,
        })
        .width(Fill)
        .height(height);
        let divider = container(Space::new(Fill, 1.)).style(|theme| {
            if skin::is_classic(theme) {
                container::Style::default().background(Color::from_rgb8(82, 66, 42))
            } else {
                container::Style::default()
            }
        });
        // Keep the physical button identifiers above the spell art on both renderers.
        stack![
            base,
            material,
            divider,
            canvas(self).width(Fill).height(height)
        ]
        .push_maybe(
            (self.grow < 0.8 && self.slide < 1.)
                .then(|| canvas(Identifiers(self)).width(Fill).height(height)),
        )
        .into()
    }

    fn slot_bounds(&self, index: usize, width: f32) -> Rectangle {
        let left = index < 4;
        let center = width * if left { 333.0 / 1240.0 } else { 888.0 / 1240.0 };
        let part = index % 4;
        let across = [-1.0, 0.0, 1.0, 0.0][part];
        let down = [0.0, -1.0, 0.0, 1.0][part];
        let t = self.compact;
        let offset = [-1.5, -0.5, 1.5, 0.5][part];
        let anchor = |portion| {
            if left {
                width * portion
            } else {
                width * (1. - portion)
            }
        };
        let (x, y, size) = if self.thin {
            let pitch = (width * 0.095).min(124.);
            (anchor(0.202) + offset * pitch, 75., pitch * 0.93)
        } else {
            (
                anchor(0.197) + across * 140.,
                rest_height(false) / 2. + down * 69.,
                131.,
            )
        };
        let (cx, cy, small) = if self.thin {
            let pitch = (width * 0.067).min(97.);
            (anchor(0.146) + offset * pitch, 66., pitch * 0.93)
        } else {
            (
                anchor(0.142) + across * 89.,
                band_height(false, 1.) / 2. + down * 44.,
                84.,
            )
        };
        let (x, y, size) = (
            x + t * (cx - x),
            y + t * (cy - y),
            size + t * (small - size),
        );
        let pitch = (width / 7.0).min(170.0);
        at(
            Point::new(
                self.grown(x, center + across * pitch),
                self.grown(y, 210.0 + down * 92.0),
            ),
            self.grown(size, if left { 172.0 } else { 164.0 }),
        )
    }

    fn grown(&self, rest: f32, fight: f32) -> f32 {
        rest + (fight - rest) * self.grow
    }

    pub(super) fn slot_at(&self, point: Point, bounds: Rectangle) -> Option<usize> {
        if self.slide > 0. || !bounds.contains(point) {
            return None;
        }
        let local = Point::new(
            (point.x - bounds.x) / self.scale,
            (point.y - bounds.y) / self.scale - self.overlay.map_or(0., CombatOverlay::offset),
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
    type State = Option<(Contact, TouchCast, Option<Instant>)>;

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
        let started = self.overlay.and_then(|overlay| overlay.started);
        let target = point.and_then(|point| self.cast_at(point, bounds));
        if pressed.is_some_and(|(_, _, session)| session != started) {
            *pressed = None;
        }
        if down && pressed.is_none_or(|(active, ..)| active == contact) {
            *pressed = target.map(|cell| (contact, cell, started));
            if pressed.is_some() {
                return (Captured, None);
            }
        }
        if !down && pressed.is_some_and(|(active, ..)| active == contact) {
            let (_, cell, started) = pressed.take().expect("pressed contact matched");
            return (
                Captured,
                target
                    .filter(|&target| target == cell)
                    .map(|cell| match started {
                        Some(started) => Message::CombatCast(started, cell),
                        None => Message::TouchCast(cell),
                    }),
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
        let mut height = bounds.height / self.scale;
        if let Some(overlay) = self.overlay {
            frame.fill_rectangle(
                Point::ORIGIN,
                Size::new(width, height),
                Color::BLACK.scale_alpha(0.58 * overlay.progress),
            );
            height = COMBAT_HEIGHT;
            frame.translate(Vector::new(0., overlay.offset()));
            frame.fill_rectangle(Point::ORIGIN, Size::new(width, height), colors.ink);
        }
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
        if self.slide < 1. {
            frame.with_save(|frame| {
                frame.translate(Vector::new(0., -self.slide * rest_height(thin)));
                let painter = BandArt {
                    dashboard,
                    controller: self.controller,
                    theme,
                };
                if self.grow > 0.8 {
                    for side in 0..2 {
                        let x = if side == 0 { 65. } else { width - 65. };
                        painter.shoulder(
                            frame,
                            side,
                            Rectangle::new(
                                Point::new(x - 61., 3.),
                                Size::new(122., self.grown(if thin { 82. } else { 96. }, 96.)),
                            ),
                        );
                        if !thin || self.grow > 0. {
                            painter.trigger(
                                frame,
                                side,
                                Rectangle::new(Point::new(x - 24., 109.), Size::new(48., 24.)),
                            );
                        }
                    }
                }
                for index in 0..dashboard.actions.len() {
                    painter.slot(
                        frame,
                        index,
                        self.slot_bounds(index, width),
                        self.grow < 0.8,
                    );
                }
                if self.grow < 1. && self.compact < 1. {
                    let opacity = (1. - self.grow) * (1. - self.compact);
                    frame.translate(Vector::new(0., 72. * self.compact));
                    let x = width / 2.0;
                    if dashboard.controller_live {
                        use crate::platform::TriggerLayer::*;
                        let triggers = self.controller.glyphs.shoulders().1;
                        let active = dashboard.active_layer;
                        let y = if thin { 32. } else { 67. };
                        for (i, trigger) in triggers.into_iter().enumerate() {
                            let lit = active == Both || active == [Left, Right][i];
                            let point = Point::new(x + [-61., 61.][i], y);
                            let rect =
                                Rectangle::new(point - Vector::new(54., 29.), Size::new(108., 58.));
                            let cap = canvas::Path::rounded_rectangle(
                                rect.position(),
                                rect.size(),
                                12.0.into(),
                            );
                            frame.fill(
                                &cap,
                                (if lit { colors.selected } else { colors.ink })
                                    .scale_alpha(opacity),
                            );
                            outline(
                                frame,
                                &cap,
                                (if lit { colors.accent } else { colors.edge })
                                    .scale_alpha(opacity),
                                2.,
                            );
                            label(
                                frame,
                                trigger,
                                point,
                                26.,
                                colors.text.scale_alpha(opacity),
                                Font {
                                    weight: iced::font::Weight::Bold,
                                    ..Font::DEFAULT
                                },
                            );
                        }
                        let caption = match active {
                            Base => tr("Base"),
                            Left => tr("Left"),
                            Right => tr("Right"),
                            Both => tr("Both"),
                        };
                        label(
                            frame,
                            caption,
                            Point::new(x, y + 55.),
                            35.,
                            colors.text.scale_alpha(opacity),
                            skin::BOOK,
                        );
                        if !thin {
                            label(
                                frame,
                                &dashboard.clock.time,
                                Point::new(x, y + 89.),
                                21.,
                                colors.muted.scale_alpha(opacity),
                                Font::DEFAULT,
                            );
                        }
                        let badges = dashboard.clock.badges(self.prefs);
                        let columns = if thin { 6 } else { 3 };
                        let pitch = if thin { 120.0 } else { 110.0 };
                        let top = if thin { 118.0 } else { 197.0 };
                        for (index, cells) in badges.chunks(columns).enumerate() {
                            let y = top + index as f32 * 47.0;
                            for (column, (caption, value)) in cells.iter().enumerate() {
                                let x =
                                    x + (column as f32 - (cells.len() - 1) as f32 * 0.5) * pitch;
                                let caption: String = caption.chars().take(15).collect();
                                label(
                                    frame,
                                    &caption,
                                    Point::new(x, y),
                                    14.0,
                                    colors.accent.scale_alpha(opacity),
                                    Font::DEFAULT,
                                );
                                label(
                                    frame,
                                    value,
                                    Point::new(x, y + 17.0),
                                    15.0,
                                    colors.text.scale_alpha(opacity),
                                    Font::DEFAULT,
                                );
                            }
                        }
                    } else if !thin {
                        label(
                            frame,
                            tr("Waiting for controller"),
                            Point::new(x, 82.0),
                            18.0,
                            colors.muted.scale_alpha(opacity),
                            Font::DEFAULT,
                        );
                    }
                }
            });
        }
        if self.combat && dashboard.swing_visible(self.prefs) {
            let y = height - self.grown(33., 19.);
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
                if let Some(progress) = swing
                    .as_ref()
                    .and_then(|swing| swing.progress(dashboard.now))
                {
                    let x = 3.0 + width * index as f32;
                    frame.fill_rectangle(Point::new(x, y), Size::new(width, 5.0), colors.ink);
                    frame.fill_rectangle(Point::new(x, y), Size::new(width * progress, 5.0), color);
                }
            }
        }
        if let Some((cast, progress)) = dashboard.cast_progress() {
            let y = self.grown(height - 17., 4.);
            let lane = self.grown(12., 20.);
            draw_cast(
                &mut frame,
                Rectangle::new(Point::new(3.0, y), Size::new(width - 6.0, lane)),
                cast,
                progress,
                colors,
                edge,
            );
        }
        if let Some(overlay) = self.overlay {
            draw_paused_badge(&mut frame, width, overlay.progress, colors, edge);
        }
        vec![frame.into_geometry()]
    }
}

struct Identifiers<'a>(ControllerBand<'a>);

impl canvas::Program<Message> for Identifiers<'_> {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let band = self.0;
        let mut frame = paint::frame(renderer, bounds);
        frame.scale(band.scale);
        frame.translate(Vector::new(0., -band.slide * rest_height(band.thin)));
        for i in 0..band.dashboard.actions.len() {
            let slot = band.slot_bounds(i, bounds.width / band.scale);
            let size = slot.width;
            let intensity = 1. - band.dashboard.flash.eased();
            if intensity > 0. {
                let frame_path = canvas::Path::rounded_rectangle(
                    slot.position(),
                    slot.size(),
                    (size * 0.15).into(),
                );
                let glow = Color::from_rgba8(255, 223, 142, intensity);
                frame.fill(&frame_path, glow.scale_alpha(0.33));
                outline(&mut frame, &frame_path, glow, 4.);
            }
            let center = slot.center() - Vector::new(size * 0.36, size * 0.36);
            let radius = size * (0.174 + 0.034 * band.compact);
            let rim = canvas::Path::circle(center, radius);
            frame.fill(&rim, Color::from_rgb8(13, 11, 11));
            let gold = Color::from_rgb8(233, 194, 118);
            outline(&mut frame, &rim, gold, 1.6);
            if let Some(glyph) = band.controller.button_at(i) {
                glyph.draw_mark(&mut frame, center, radius);
            }
        }
        vec![frame.into_geometry()]
    }
}

fn draw_paused_badge(
    frame: &mut canvas::Frame,
    width: f32,
    progress: f32,
    colors: Colors,
    edge: Color,
) {
    let x = width / 2.;
    frame.fill_rectangle(
        Point::new(0., COMBAT_HEIGHT - 2.),
        Size::new(width, 2.),
        edge,
    );
    frame.fill(
        &polygon([
            Point::new(x - 10., COMBAT_HEIGHT - 3.),
            Point::new(x, COMBAT_HEIGHT - 11.),
            Point::new(x + 10., COMBAT_HEIGHT - 3.),
            Point::new(x, COMBAT_HEIGHT + 5.),
        ]),
        colors.accent,
    );
    let opacity = (2. * progress - 1.).max(0.);
    if opacity == 0. {
        return;
    }
    let y = COMBAT_HEIGHT + 32.;
    let badge = Rectangle::new(Point::new(x - 164., y - 28.), Size::new(328., 56.));
    let badge = canvas::Path::rounded_rectangle(badge.position(), badge.size(), 12.0.into());
    frame.fill(&badge, colors.ink.scale_alpha(opacity));
    outline(frame, &badge, edge.scale_alpha(opacity), 2.);
    for dx in [-138., -126.] {
        frame.fill_rectangle(
            Point::new(x + dx, y - 9.),
            Size::new(5., 18.),
            colors.accent.scale_alpha(opacity),
        );
    }
    label(
        frame,
        tr("Paused in combat"),
        Point::new(x + 16., y),
        24.,
        colors.text.scale_alpha(opacity),
        Font {
            weight: iced::font::Weight::Semibold,
            ..Font::DEFAULT
        },
    );
}

struct BandArt<'a> {
    dashboard: &'a Dashboard,
    controller: controller::Display,
    theme: &'a Theme,
}

impl BandArt<'_> {
    fn edge(&self) -> Color {
        if skin::is_classic(self.theme) {
            FRAME_EDGE
        } else {
            skin::colors(self.theme).edge
        }
    }

    fn shoulder(&self, frame: &mut canvas::Frame, side: usize, rect: Rectangle) {
        let colors = skin::colors(self.theme);
        let x = |u: f32| rect.x + rect.width * if side == 0 { u } else { 1. - u };
        let y = |v: f32| rect.y + rect.height * v;
        let plate = polygon(
            [(0., 0.34), (0.27, 0.), (1., 0.), (1., 1.), (0., 1.)]
                .map(|(u, v)| Point::new(x(u), y(v))),
        );
        frame.fill(
            &plate,
            if skin::is_classic(self.theme) {
                Color::from_rgb8(32, 25, 17)
            } else {
                colors.panel
            },
        );
        outline(frame, &plate, self.edge(), 3.);
        let center = Point::new(x(0.5), y(0.45));
        let k = rect.width / 122.;
        if self.dashboard.controller_live {
            let color = [Color::from_rgb8(91, 212, 83), Color::from_rgb8(239, 73, 62)][side];
            outline(frame, &canvas::Path::circle(center, 20. * k), color, 4. * k);
            for (dx, dy) in [(22., 0.), (-22., 0.), (0., 22.), (0., -22.)] {
                frame.fill(
                    &canvas::Path::circle(center + Vector::new(dx * k, dy * k), 3.8 * k),
                    color,
                );
            }
        }
        let badge = Point::new(x(0.81), y(0.87));
        metal(
            frame,
            Rectangle::new(
                badge - Vector::new(21. * k, 8. * k),
                Size::new(42. * k, 16. * k),
            ),
            false,
            false,
            false,
            self.theme,
        );
        let (shoulders, _) = self.controller.glyphs.shoulders();
        label(
            frame,
            shoulders[side],
            badge,
            14. * k,
            colors.text,
            Font::DEFAULT,
        );
    }

    fn trigger(&self, frame: &mut canvas::Frame, side: usize, rect: Rectangle) {
        let center = Point::new(rect.center_x(), rect.y + rect.height);
        let radius = rect.width * 0.5;
        let cap = canvas::Path::new(|path| {
            path.arc(canvas::path::Arc {
                center,
                radius,
                start_angle: std::f32::consts::PI.into(),
                end_angle: std::f32::consts::TAU.into(),
            });
            path.close();
        });
        let colors = skin::colors(self.theme);
        frame.fill(&cap, colors.ink);
        outline(frame, &cap, self.edge(), 2.);
        let (_, triggers) = self.controller.glyphs.shoulders();
        label(
            frame,
            triggers[side],
            center - Vector::new(0., radius * 0.42),
            radius * 0.625,
            colors.muted,
            Font::DEFAULT,
        );
    }

    fn slot(&self, frame: &mut canvas::Frame, index: usize, square: Rectangle, simple: bool) {
        let theme = self.theme;
        let colors = skin::colors(theme);
        let edge = self.edge();
        let dashboard = self.dashboard;
        let controller = self.controller;

        let slot = &dashboard.actions[controller.at_position(index)];
        let left = index < 4;
        let part = index % 4;

        let center = square.center();
        let size = square.width;
        if simple {
            for (pad, alpha) in [(6., 0.16), (3., 0.34)] {
                let rect = square.expand(pad) + Vector::new(0., 4.);
                let shade = canvas::Path::rounded_rectangle(
                    rect.position(),
                    rect.size(),
                    (size * 0.15 + pad).into(),
                );
                frame.fill(&shade, Color::BLACK.scale_alpha(alpha));
            }
            let plate = canvas::Path::rounded_rectangle(
                square.position(),
                square.size(),
                (size * 0.15).into(),
            );
            frame.fill(&plate, colors.ink);
            if slot.checked || dashboard.slot_art(slot).is_none() {
                outline(
                    frame,
                    &plate,
                    if slot.checked {
                        colors.accent
                    } else {
                        colors.edge
                    },
                    if slot.checked { 5. } else { 2. },
                );
            }
        } else if let Some(plate) = dashboard.plates[controller.artwork_at(index)]
            .as_ref()
            .filter(|_| dashboard.controller_live)
        {
            frame.draw_image(square, plate);
            if slot.checked {
                outline(
                    frame,
                    &canvas::Path::circle(center, size / 2.0),
                    colors.accent,
                    3.0,
                );
            }
        } else {
            metal(
                frame,
                square,
                !left,
                dashboard.controller_live,
                slot.checked,
                theme,
            );
            metal(frame, at(center, size * 0.79), !left, false, false, theme);
        }
        if let Some(art) = dashboard.slot_art(slot) {
            if simple {
                frame.draw_image(square, &skin::icon::framed(art));
            } else {
                frame.draw_image(at(center, size * 0.57), &art);
            }
        } else {
            slot_label(frame, &slot.label, center, size * 0.17, colors.text);
        }
        if controller.cooldown_numbers {
            countdown(frame, dashboard.now, slot.cooldown, center, size);
        }
        if let Some(look) = slot.alert {
            skills::alert(frame, center, size * 0.44, look, false);
        }
        if let Some(alt) = &slot.alternate {
            let badge = center + Vector::new(-size * 0.29, size * 0.29);
            let radius = size * 0.19;
            let ring = canvas::Path::circle(badge, radius);
            frame.fill(&ring, colors.ink);
            outline(frame, &ring, edge, 2.);
            if let Some(icon) = alt.icon.and_then(|id| dashboard.icons.get(id)) {
                frame.draw_image(at(badge, radius * 1.35), &icon);
            } else {
                let initial = alt.label.chars().next().unwrap_or('·');
                label(
                    frame,
                    &initial.to_string(),
                    badge,
                    radius,
                    colors.text,
                    Font::DEFAULT,
                );
            }
            if controller.cooldown_numbers {
                countdown(frame, dashboard.now, alt.cooldown, badge, radius * 2.);
            }
            if let Some(look) = alt.alert {
                skills::alert(frame, badge, radius, look, true);
            }
        }
        let badge = center + Vector::new(size * 0.31, size * -0.28);
        if !simple && left {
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
        } else if !simple && let Some(glyph) = controller.badge_at(index) {
            if let Some(art) = dashboard.art.get(glyph.art) {
                frame.draw_image(at(badge, size * 0.44), art);
            } else {
                metal(frame, at(badge, size * 0.34), true, true, false, theme);
                controller::ButtonGlyph::Face(glyph).draw_mark(frame, badge, size * 0.17);
            }
        }
        if let Some(fill) = slot.charge.and_then(|c| c.progress(dashboard.now)) {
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
            outline(frame, &ring, skin::GOLD, size * 0.055);
        }
    }
}

pub(in crate::companion) struct UpperBand<'a> {
    pub dashboard: &'a Dashboard,
    pub controller: controller::Display,
    pub pieces: Option<super::Pieces>,
}

impl canvas::Program<Message> for UpperBand<'_> {
    type State = ();
    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let Some(pieces) = self.pieces else {
            return vec![];
        };
        let mut frame = paint::frame(renderer, bounds);
        frame.scale_nonuniform(Vector::new(
            bounds.width / pieces.screen.width,
            bounds.height / pieces.screen.height,
        ));
        let painter = BandArt {
            dashboard: self.dashboard,
            controller: self.controller,
            theme,
        };
        for (i, rect) in pieces.boxes.iter().enumerate() {
            let Some(rect) = *rect else { continue };
            match i {
                0..8 => painter.slot(&mut frame, i, rect, false),
                8 | 9 => painter.shoulder(&mut frame, i - 8, rect),
                _ => painter.trigger(&mut frame, i - 10, rect),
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

pub(super) fn countdown(
    frame: &mut canvas::Frame,
    now: Instant,
    cooldown: Option<Cooldown>,
    center: Point,
    size: f32,
) {
    let Some(words) = cooldown.and_then(|cd| cd.label(now)) else {
        return;
    };
    let font = Font {
        weight: iced::font::Weight::Bold,
        ..Font::DEFAULT
    };
    let height = size * if words.len() > 2 { 0.24 } else { 0.32 };
    let offset = (height * 0.065).max(1.);
    for (x, y) in [(-offset, 0.), (offset, 0.), (0., offset), (0., -offset)] {
        label(
            frame,
            &words,
            center + Vector::new(x, y),
            height,
            Color::BLACK,
            font,
        );
    }
    label(frame, &words, center, height, Color::WHITE, font);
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

pub(super) fn slot_label(
    frame: &mut canvas::Frame,
    value: &str,
    center: Point,
    size: f32,
    color: Color,
) {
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

pub(super) fn active_cast(state: &Value, now: Instant) -> Option<Cast> {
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
        ends: now.checked_add(left)?,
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
    use crate::companion::{Companion, Display, Page, REFERENCE_LAYOUT_SIZE, settings};
    use crate::platform::TriggerLayer;

    #[test]
    fn gaming_mode_hud_follows_local_trigger_press_and_release_before_wow_reports_them() {
        let dir = tempfile::tempdir().unwrap();
        let (mut companion, _) = Companion::new(
            dir.path().into(),
            Display::GamingMode,
            Display::GamingMode,
            dir.path().into(),
            false,
            None,
            REFERENCE_LAYOUT_SIZE,
            settings::State::new(None),
        );
        companion.log.world.in_world = true;
        companion.log.world.fields = json!({
            "actionbar": {
                "activeLayer": "n",
                "hud": {"ok": true, "L": {
                    "n": [{"p": 1, "n": "Heal", "c": 0}],
                    "lt": [{"p": 1, "n": "Shield", "c": 8}],
                    "rt": [{"p": 1, "n": "Smite", "c": 16}],
                    "lr": [{"p": 1, "n": "Renew", "c": 24}]
                }},
                "hudS": {"bu": 1}
            }
        });
        let report = |companion: &mut Companion| {
            companion.dashboard.update(
                &companion.log.world.fields,
                &companion.log.world.docs,
                Instant::now(),
            );
        };
        report(&mut companion);
        assert_eq!(companion.dashboard.actions[0].label, "Heal");

        for (layer, label, cell) in [
            (TriggerLayer::Left, "Shield", 8),
            (TriggerLayer::Both, "Renew", 24),
            (TriggerLayer::Right, "Smite", 16),
        ] {
            let _ = companion.update(Message::TriggerLayer(Some(layer)));
            assert_eq!(companion.dashboard.actions[0].label, label);
            assert_eq!(
                companion.dashboard.actions[0].touch_cast,
                TouchCast::from_report(&json!(cell))
            );
            assert_eq!(companion.log.world.fields["actionbar"]["activeLayer"], "n");
        }
        companion.log.world.fields["actionbar"]["activeLayer"] = json!("lt");
        report(&mut companion);
        assert_eq!(companion.dashboard.actions[0].label, "Smite");

        let _ = companion.update(Message::TriggerLayer(Some(TriggerLayer::Base)));
        assert_eq!(companion.dashboard.actions[0].label, "Heal");
        report(&mut companion);
        assert_eq!(companion.dashboard.actions[0].label, "Heal");
        assert_eq!(companion.page, Page::Home);

        let _ = companion.update(Message::TriggerLayer(None));
        assert_eq!(companion.dashboard.actions[0].label, "Shield");
    }

    #[test]
    fn unusable_bars_show_only_the_base_layer_even_with_a_trigger_held() {
        let mut dashboard = Dashboard::new(Path::new(""), None, Rc::new(LiveIcons::new(false)), 1.);
        let mut fields = json!({
            "actionbar": {
                "activeLayer": "lt",
                "hud": {"ok": true, "L": {
                    "n": [{"p": 1, "n": "Heal"}],
                    "lt": [{"p": 1, "n": "Shield"}]
                }},
                "hudS": {"bu": 0}
            }
        });
        let docs = Default::default();
        dashboard.update(&fields, &docs, Instant::now());
        dashboard.set_trigger_layer(Some(TriggerLayer::Left), &fields, &docs);
        assert_eq!(dashboard.actions[0].label, "Heal");

        fields["actionbar"]["hudS"]["bu"] = json!(1);
        dashboard.update(&fields, &docs, Instant::now());
        assert_eq!(dashboard.actions[0].label, "Shield");

        fields["actionbar"]["hudS"]["bu"] = json!(0);
        dashboard.update(&fields, &docs, Instant::now());
        assert_eq!(dashboard.actions[0].label, "Heal");
    }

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
            dashboard.update(&fields, &Default::default(), Instant::now());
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
        dashboard.update(&fields, &docs, Instant::now());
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
        dashboard.update(&fields, &docs, Instant::now());
        assert_eq!(dashboard.actions[5].alert, None);
        fields["actionbar"]["hudS"]["c"] = json!(false);
        dashboard.update(&fields, &docs, Instant::now());
        assert!(dashboard.actions[5].alternate.is_none());
        assert!(dashboard.actions[5].touch_cast.is_some());
        assert_eq!(dashboard.actions[5].alert, None);
    }

    #[test]
    fn compact_and_full_wings_share_their_hit_boxes_during_motion() {
        let dashboard = Dashboard::new(Path::new(""), None, Rc::new(LiveIcons::new(false)), 1.);
        let controller = controller::State::new().display();
        for thin in [true, false] {
            for compact in [0., 0.25, 0.5, 0.75, 1.] {
                let band = ControllerBand {
                    dashboard: &dashboard,
                    scale: 0.5,
                    controller,
                    combat: false,
                    grow: 0.,
                    thin,
                    prefs: Preferences::default(),
                    touch_cast: true,
                    slide: 0.,
                    compact,
                    overlay: None,
                };
                let bounds = Rectangle::new(Point::new(4., 20.), Size::new(620., 152.));
                for i in 0..8 {
                    let slot = band.slot_bounds(i, 1240.);
                    if !thin && i == 1 {
                        let bottom = band.slot_bounds(3, 1240.);
                        let margin = band_height(false, compact) - bottom.y - bottom.height;
                        assert!((slot.y - margin).abs() < 0.001);
                    }
                    let center = bounds.position() + (slot.center() - Point::ORIGIN) * 0.5;
                    assert_eq!(
                        band.slot_at(center, bounds),
                        Some(controller.at_position(i))
                    );
                    if compact == 1. {
                        assert!(slot.x + slot.width < 375. || slot.x > 865.);
                    }
                }
            }
        }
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
            Instant::now(),
        );
        let band = ControllerBand {
            dashboard: &dashboard,
            scale: 0.5,
            controller: controller::State::new().display(),
            combat: false,
            grow: 0.,
            thin: false,
            prefs: Preferences::default(),
            touch_cast: true,
            slide: 0.,
            compact: 0.,
            overlay: None,
        };
        let bounds = Rectangle::new(Point::new(20.0, 10.0), Size::new(620.0, 113.0));
        let position = Point::new(72.14, 81.5);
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

    #[test]
    fn the_sliding_band_casts_the_visible_spell_only_in_its_own_combat_session() {
        let mut dashboard =
            Dashboard::new(Path::new(""), None, Rc::new(LiveIcons::new(false)), 1.0);
        let now = Instant::now();
        dashboard.update(
            &json!({
                "actionbar": {
                    "hud": {"ok": true, "L": {"n": [{"p": 1, "n": "Heal", "c": 20}]}},
                    "hudS": {"bu": 1, "c": true},
                }
            }),
            &Default::default(),
            now,
        );
        let band = ControllerBand {
            dashboard: &dashboard,
            scale: 1.,
            controller: controller::State::new().display(),
            combat: true,
            grow: 1.,
            thin: false,
            prefs: Preferences::default(),
            touch_cast: true,
            slide: 0.,
            compact: 0.,
            overlay: Some(CombatOverlay {
                progress: 0.75,
                started: Some(now),
            }),
        };
        let bounds = Rectangle::new(Point::ORIGIN, Size::new(1240., 1080.));
        let id = touch::Finger(1);
        let position = Point::new(163., 106.);
        let mut state = None;
        let mut send = |band: ControllerBand<'_>, event| {
            band.update(
                &mut state,
                canvas::Event::Touch(event),
                bounds,
                mouse::Cursor::Unavailable,
            )
        };
        use touch::Event::*;
        assert_eq!(
            send(band, FingerPressed { id, position }).0,
            canvas::event::Status::Captured
        );
        let restarted = ControllerBand {
            overlay: Some(CombatOverlay {
                started: Some(now + Duration::from_secs(1)),
                ..band.overlay.unwrap()
            }),
            ..band
        };
        assert!(send(restarted, FingerLifted { id, position }).1.is_none());
        send(band, FingerPressed { id, position });
        assert!(matches!(
            send(band, FingerLifted { id, position }).1,
            Some(Message::CombatCast(started, cell))
                if started == now && Some(cell) == TouchCast::from_report(&json!(20))
        ));
        assert!(send(band, FingerLifted { id, position }).1.is_none());
    }
}

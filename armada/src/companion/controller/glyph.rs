use super::{Badge, Display};
use crate::companion::paint::{self, label, outline, polygon};
use iced::widget::canvas::{self, Path};
use iced::{Color, Element, Font, Point, Rectangle, Renderer, Theme, Vector, mouse};

#[derive(Clone, Copy)]
pub(crate) enum ButtonGlyph {
    Direction(usize),
    Face(Badge),
    Key(&'static str),
}

impl Display {
    pub(crate) fn button_at(self, position: usize) -> Option<ButtonGlyph> {
        match position {
            0..=3 => Some(ButtonGlyph::Direction(position)),
            8 => Some(ButtonGlyph::Key("L3")),
            9 => Some(ButtonGlyph::Key("R3")),
            _ => self.badge_at(position).map(ButtonGlyph::Face),
        }
    }
}

impl ButtonGlyph {
    fn ink(self) -> Color {
        match self {
            Self::Face(badge) => badge.ink,
            _ => Color::from_rgb8(255, 238, 201),
        }
    }

    pub(crate) fn view<'a, M: 'a>(self, diameter: f32) -> Element<'a, M> {
        canvas::Canvas::new(self)
            .width(diameter)
            .height(diameter)
            .into()
    }

    pub(in crate::companion) fn draw_badge(
        self,
        frame: &mut canvas::Frame,
        center: Point,
        radius: f32,
    ) {
        let rim = Path::circle(center, radius);
        frame.fill(&rim, Color::from_rgba8(13, 11, 11, 0.68));
        outline(frame, &rim, self.ink().scale_alpha(0.85), 1.);
        self.draw_mark(frame, center, radius);
    }

    pub(in crate::companion) fn draw_mark(
        self,
        frame: &mut canvas::Frame,
        center: Point,
        radius: f32,
    ) {
        let ink = self.ink();
        let at = |x: f32, y: f32| center + Vector::new(x, y) * radius;
        let stroke = |frame: &mut canvas::Frame, path: Path| {
            outline(frame, &path, ink, radius * 0.15);
        };
        let letters = |frame: &mut canvas::Frame, value, size| {
            label(
                frame,
                value,
                center,
                radius * size,
                ink,
                Font {
                    weight: iced::font::Weight::Bold,
                    ..Font::DEFAULT
                },
            );
        };
        match self {
            Self::Direction(index) => {
                let (sin, cos) = (index as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
                let arrow = [
                    (-1., 0.),
                    (-0.12, -0.75),
                    (-0.12, -0.23),
                    (0.89, -0.23),
                    (0.89, 0.23),
                    (-0.12, 0.23),
                    (-0.12, 0.75),
                ]
                .map(|(x, y)| at((x * cos - y * sin) * 0.65, (x * sin + y * cos) * 0.65));
                frame.fill(&polygon(arrow), ink);
            }
            Self::Key(name) => letters(frame, name, 1.04),
            Self::Face(badge) => match badge.symbol {
                "□" => stroke(
                    frame,
                    Path::rectangle(
                        at(-0.44, -0.44),
                        iced::Size::new(radius * 0.88, radius * 0.88),
                    ),
                ),
                "△" => stroke(
                    frame,
                    polygon([at(0., -0.56), at(0.55, 0.41), at(-0.55, 0.41)]),
                ),
                "○" => stroke(frame, Path::circle(center, radius * 0.49)),
                "×" => {
                    for x in [-0.43, 0.43] {
                        stroke(frame, Path::line(at(x, -0.43), at(-x, 0.43)));
                    }
                }
                letter => letters(frame, letter, 1.39),
            },
        }
    }
}

impl<M> canvas::Program<M> for ButtonGlyph {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = paint::frame(renderer, bounds);
        let center = Point::new(bounds.width / 2., bounds.height / 2.);
        let radius = (center.x.min(center.y) - 0.5).max(0.);
        self.draw_badge(&mut frame, center, radius);
        vec![frame.into_geometry()]
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Shoulder {
    label: &'static str,
    right: bool,
    trigger: bool,
    opacity: f32,
}

impl super::Glyphs {
    pub(crate) fn bumpers(self) -> [Shoulder; 2] {
        Shoulder::pair(self.shoulders().0, false)
    }

    pub(crate) fn triggers(self) -> [Shoulder; 2] {
        Shoulder::pair(self.shoulders().1, true)
    }

    pub(crate) fn layers(self) -> [String; 4] {
        let [left, right] = self.shoulders().1;
        [
            "Base".into(),
            left.into(),
            right.into(),
            format!("{left} + {right}"),
        ]
    }
}

impl Shoulder {
    fn pair(labels: [&'static str; 2], trigger: bool) -> [Self; 2] {
        std::array::from_fn(|i| Self {
            label: labels[i],
            right: i == 1,
            trigger,
            opacity: 1.,
        })
    }

    pub(crate) fn opacity(self, opacity: f32) -> Self {
        Self { opacity, ..self }
    }

    fn width(self, height: f32) -> f32 {
        height * if self.trigger { 1.12 } else { 1.65 }
    }

    pub(crate) fn view<'a, M: 'a>(self, height: f32) -> Element<'a, M> {
        canvas::Canvas::new(self)
            .width(self.width(height))
            .height(height)
            .into()
    }

    pub(in crate::companion) fn paint(self, frame: &mut canvas::Frame, center: Point, height: f32) {
        let width = self.width(height);
        let at = |x: f32, y: f32| {
            let x = if self.right { 1. - x } else { x };
            center + Vector::new((x - 0.5) * width, (y - 0.5) * height)
        };
        let cap = Path::new(|path| {
            path.move_to(at(0.05, 0.78));
            if self.trigger {
                path.line_to(at(0.10, 0.32));
                path.quadratic_curve_to(at(0.12, 0.06), at(0.38, 0.06));
                path.line_to(at(0.61, 0.06));
                path.quadratic_curve_to(at(0.80, 0.06), at(0.85, 0.32));
                path.line_to(at(0.95, 0.78));
            } else {
                path.quadratic_curve_to(at(0.06, 0.06), at(0.56, 0.06));
                path.line_to(at(0.87, 0.06));
                path.quadratic_curve_to(at(0.95, 0.06), at(0.95, 0.20));
                path.line_to(at(0.95, 0.78));
            }
            path.quadratic_curve_to(at(0.95, 0.92), at(0.85, 0.92));
            path.line_to(at(0.15, 0.92));
            path.quadratic_curve_to(at(0.05, 0.92), at(0.05, 0.78));
            path.close();
        });
        let tint = |color: Color| color.scale_alpha(self.opacity);
        let face = canvas::gradient::Linear::new(at(0.5, 0.), at(0.5, 1.))
            .add_stop(0., tint(iced::color!(0xfff8df)))
            .add_stop(0.78, tint(iced::color!(0xe9d5ac)))
            .add_stop(0.86, tint(iced::color!(0xb59465)));
        frame.fill(&cap, canvas::Gradient::Linear(face));
        outline(frame, &cap, tint(iced::color!(0x291c12)), height * 0.054);
        label(
            frame,
            self.label,
            if self.trigger {
                at(0.49, 0.50)
            } else {
                at(0.56, 0.48)
            },
            height * if self.trigger { 0.49 } else { 0.60 },
            tint(iced::color!(0x25190e)),
            Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            },
        );
    }
}

impl<M> canvas::Program<M> for Shoulder {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = paint::frame(renderer, bounds);
        let center = Point::new(bounds.width / 2., bounds.height / 2.);
        self.paint(
            &mut frame,
            center,
            bounds.height.min(bounds.width / self.width(1.)),
        );
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::super::Glyphs;

    #[test]
    fn room_bumpers_and_page_triggers_follow_the_glyph_layout() {
        for (layout, bumpers, triggers, both) in [
            (Glyphs::Auto, ["L", "R"], ["ZL", "ZR"], "ZL + ZR"),
            (Glyphs::Nintendo, ["L", "R"], ["ZL", "ZR"], "ZL + ZR"),
            (Glyphs::Xbox, ["LB", "RB"], ["LT", "RT"], "LT + RT"),
            (Glyphs::PlayStation, ["L1", "R1"], ["L2", "R2"], "L2 + R2"),
        ] {
            assert_eq!(layout.bumpers().map(|key| key.label), bumpers);
            assert_eq!(layout.triggers().map(|key| key.label), triggers);
            assert_eq!(layout.layers(), ["Base", triggers[0], triggers[1], both]);
        }
    }
}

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
        let rim = Path::circle(center, radius);
        frame.fill(&rim, Color::from_rgba8(13, 11, 11, 0.68));
        outline(&mut frame, &rim, self.ink().scale_alpha(0.85), 1.);
        self.draw_mark(&mut frame, center, radius);
        vec![frame.into_geometry()]
    }
}

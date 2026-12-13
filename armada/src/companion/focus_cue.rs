use iced::widget::canvas;
use iced::{Color, Element, Fill, Point, Rectangle, Renderer, Size, Theme, color, mouse};
use tiny_skia::{
    FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, SpreadMode, Transform,
};

use super::Message;

const ICE: Color = color!(0xe8ffff);
const CYAN: Color = color!(0x5debff);
const BLUE: Color = color!(0x0082ef);

pub(super) fn halo() -> Element<'static, Message> {
    canvas(Halo).width(Fill).height(Fill).into()
}

struct Halo;

impl canvas::Program<Message> for Halo {
    type State = canvas::Cache;

    fn draw(
        &self,
        cache: &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        vec![cache.draw(renderer, bounds.size(), |frame| {
            let (w, h) = (bounds.width, bounds.height);
            let depth = 14.;
            let horizontal = Size::new(w, depth);
            let vertical = Size::new(depth, h);
            for (size, start, end) in [
                (horizontal, Point::ORIGIN, Point::new(0., depth)),
                (horizontal, Point::new(0., h), Point::new(0., h - depth)),
                (vertical, Point::ORIGIN, Point::new(depth, 0.)),
                (vertical, Point::new(w, 0.), Point::new(w - depth, 0.)),
            ] {
                let origin = Point::new(start.x.min(end.x), start.y.min(end.y));
                let glow = canvas::gradient::Linear::new(start, end)
                    .add_stop(0., CYAN)
                    .add_stop(0.06, ICE)
                    .add_stop(0.135, CYAN)
                    .add_stop(0.19, BLUE.scale_alpha(0.78))
                    .add_stop(0.32, BLUE.scale_alpha(0.36))
                    .add_stop(0.55, BLUE.scale_alpha(0.12))
                    .add_stop(0.8, BLUE.scale_alpha(0.035))
                    .add_stop(1., BLUE.scale_alpha(0.));
                frame.fill_rectangle(origin, size, glow);
            }
        })]
    }
}

pub(super) fn arrow(width: u32, height: u32) -> Pixmap {
    let mut pixmap = Pixmap::new(width, height).expect("valid focus arrow dimensions");
    let scale = (width as f32 / 192.).min(height as f32 / 76.);
    let transform = Transform::from_scale(scale, scale)
        .post_translate(width as f32 / 2., height as f32 - 76. * scale);

    let mut facet = |radius: f32, y: f32, top: f32, tip: f32, light, shade| {
        let mid = radius / 2.;
        let bend = (radius - 14.).max(0.) * 0.075;
        let upper = (y + top) / 2. + bend;
        let lower = (y + tip) / 2. - bend;
        let mut path = PathBuilder::new();
        path.move_to(-radius, y);
        path.quad_to(-mid, upper, 0., top);
        path.quad_to(mid, upper, radius, y);
        path.quad_to(mid, lower, 0., tip);
        path.quad_to(-mid, lower, -radius, y);
        path.close();

        let stop = |offset, color: Color| {
            let [r, g, b, a] = color.into_rgba8();
            GradientStop::new(offset, tiny_skia::Color::from_rgba8(r, g, b, a))
        };
        let paint = Paint {
            shader: LinearGradient::new(
                tiny_skia::Point::from_xy(0., y),
                tiny_skia::Point::from_xy(mid, y),
                vec![stop(0., light), stop(1., shade)],
                SpreadMode::Reflect,
                Transform::identity(),
            )
            .unwrap(),
            ..Paint::default()
        };
        pixmap.fill_path(
            &path.finish().unwrap(),
            &paint,
            FillRule::Winding,
            transform,
            None,
        );
    };

    let ink = color!(0x071525);
    let gold = color!(0xffbc49);
    let rim = color!(0xfff2ba);
    let bronze = color!(0x9b4612);
    let deep = color!(0x003b86);

    facet(73., 5., 23., 76., ink, ink);
    facet(65., 10., 27., 72., gold, bronze);
    facet(65., 10., 27., 67., rim, gold);
    facet(65., 10., 27., 33., ICE, rim);
    facet(56., 15., 30., 65., ink, ink);
    facet(50., 19., 32., 61., BLUE, deep);
    facet(50., 19., 32., 52., CYAN, BLUE);
    facet(50., 19., 32., 42., ICE, CYAN);

    facet(14., 22., 2., 42., ink, ink);
    facet(11., 22., 6., 38., rim, gold);
    facet(8.5, 22., 10., 34., deep, ink);
    facet(7., 22., 12., 32., CYAN, BLUE);
    facet(7., 22., 12., 25., ICE, CYAN);
    facet(2., 22., 12., 28., ICE, ICE);
    pixmap
}

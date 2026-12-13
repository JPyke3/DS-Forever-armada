use super::*;
use std::sync::LazyLock;
use tiny_skia::{
    FillRule, GradientStop, Paint, PathBuilder, Pixmap, RadialGradient, SpreadMode, Transform,
};

pub(super) struct Backdrop<'a>(pub(super) &'a PauseWheel);

struct Tile {
    offset: Vector,
    size: Size,
    handle: image::Handle,
}

fn radial_in_path_bounds(path: tiny_skia::Path, radius: f32, stops: &[(f32, [u8; 4])]) -> Tile {
    let bounds = path.bounds();
    let rect = bounds.round_out().unwrap();
    let mut pixels = Pixmap::new(rect.width(), rect.height()).unwrap();
    let center = tiny_skia::Point::from_xy(0.5, 0.5);
    let paint = Paint {
        shader: RadialGradient::new(
            center,
            center,
            radius,
            stops
                .iter()
                .map(|&(t, [r, g, b, a])| {
                    GradientStop::new(t, tiny_skia::Color::from_rgba8(r, g, b, a))
                })
                .collect(),
            SpreadMode::Pad,
            Transform::from_scale(bounds.width(), bounds.height())
                .post_translate(bounds.x(), bounds.y()),
        )
        .unwrap(),
        ..Paint::default()
    };
    let offset = Vector::new(rect.x() as f32, rect.y() as f32);
    pixels.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::from_translate(-offset.x, -offset.y),
        None,
    );
    let rgba = pixels
        .pixels()
        .iter()
        .flat_map(|p| {
            let p = p.demultiply();
            [p.red(), p.green(), p.blue(), p.alpha()]
        })
        .collect::<Vec<_>>();
    Tile {
        offset,
        size: Size::new(rect.width() as f32, rect.height() as f32),
        handle: image::Handle::from_rgba(rect.width(), rect.height(), rgba),
    }
}

static SECTORS: LazyLock<[Tile; 8]> = LazyLock::new(|| {
    let layout = WheelLayout::pause(PAUSE_REFERENCE_SIZE);
    std::array::from_fn(|index| {
        let mut path = PathBuilder::new();
        let mut points = layout.wedge(index as f32 * FRAC_PI_4 - FRAC_PI_2, false);
        let start = points.next().unwrap() - layout.center;
        path.move_to(start.x, start.y);
        for p in points {
            let offset = p - layout.center;
            path.line_to(offset.x, offset.y);
        }
        path.close();
        radial_in_path_bounds(
            path.finish().unwrap(),
            0.5,
            &[
                (0., [23, 14, 11, 255]),
                (0.47, [73, 55, 39, 255]),
                (0.89, [33, 25, 32, 255]),
                (1., [88, 67, 47, 255]),
            ],
        )
    })
});

static HUB_ART: LazyLock<Tile> = LazyLock::new(|| {
    radial_in_path_bounds(
        PathBuilder::from_circle(0., 0., HUB).unwrap(),
        0.5,
        &[(0., [46, 41, 35, 255]), (1., [21, 18, 19, 255])],
    )
});

static SHADOW: LazyLock<Tile> = LazyLock::new(|| {
    radial_in_path_bounds(
        PathBuilder::from_circle(0., 6., OUTER + 45.).unwrap(),
        0.5,
        &[
            (0., [2, 3, 5, 166]),
            (0.78, [2, 3, 5, 166]),
            (0.87, [2, 3, 5, 83]),
            (0.93, [2, 3, 5, 14]),
            (1., [2, 3, 5, 0]),
        ],
    )
});

static VIGNETTE: LazyLock<Tile> = LazyLock::new(|| {
    let square = tiny_skia::Rect::from_xywh(0., 0., 256., 256.).unwrap();
    radial_in_path_bounds(
        PathBuilder::from_rect(square),
        std::f32::consts::FRAC_1_SQRT_2,
        &[
            (0., [48, 34, 22, 51]),
            (0.64, [9, 14, 19, 170]),
            (1., [10, 11, 14, 240]),
        ],
    )
});

pub(super) fn prepare() {
    LazyLock::force(&SECTORS);
    LazyLock::force(&HUB_ART);
    LazyLock::force(&SHADOW);
    LazyLock::force(&VIGNETTE);
}

impl canvas::Program<Message> for Backdrop<'_> {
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
        let layout = WheelLayout::pause(bounds.size());
        frame.draw_image(
            Rectangle::new(Point::ORIGIN, bounds.size()),
            &VIGNETTE.handle,
        );
        let mut draw = |tile: &Tile, opacity: f32| {
            frame.draw_image(
                Rectangle::new(
                    layout.center + tile.offset * layout.scale,
                    tile.size * layout.scale,
                ),
                iced::advanced::image::Image::new(tile.handle.clone()).opacity(opacity),
            );
        };
        draw(&SHADOW, 1.);
        if skin::is_classic(theme) {
            for (i, sector) in SECTORS.iter().enumerate() {
                draw(sector, if self.0.selectable(i) { 1. } else { 0.35 });
            }
            draw(&HUB_ART, 1.);
        }
        vec![frame.into_geometry()]
    }
}

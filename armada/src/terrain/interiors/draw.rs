use super::Scene;
use super::model::{Bounds, Floors, Level, Placement, Raster};
use crate::terrain::{
    FrameResult, Framing, MINIMAP_MAX_PX, MapFrame, MapProjection, MapRequest, RgbaImage,
};
use iced::widget::image::Handle;
use tiny_skia::{Color, FilterQuality, Pixmap, PixmapPaint, Transform};

pub(super) fn render(scene: &Scene, request: MapRequest) -> FrameResult {
    let Some(mut projection) = request.projection_for(Some(scene.extent()))? else {
        return Ok(None);
    };
    let (mut width, mut height) = (request.width as u32, request.height as u32);
    if let Framing::Minimap(zoom) = request.framing
        && let Some(wider) = zoom.step(1)
    {
        let coverage = f64::from(wider.yards());
        let scale =
            (coverage / projection.width()).min(MINIMAP_MAX_PX / f64::from(width.max(height)));
        projection = projection.with_width(coverage);
        width = (f64::from(width) * scale).round() as u32;
        height = (f64::from(height) * scale).round() as u32;
    }

    let mut frame = Pixmap::new(width, height).ok_or("Allocate interior frame")?;
    let mut floor = Pixmap::new(width, height).ok_or("Allocate interior floor")?;
    frame.fill(Color::from_rgba8(23, 19, 15, 255));
    let mut layer = |level: &Level, opacity: f32| {
        if opacity == 1.0 {
            draw_level(&mut frame, level, scene.placement, projection);
        } else {
            floor.fill(Color::TRANSPARENT);
            draw_level(&mut floor, level, scene.placement, projection);
            frame.draw_pixmap(
                0,
                0,
                floor.as_ref(),
                &PixmapPaint {
                    opacity,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }
    };
    let levels = &scene.model.levels;
    match scene.floors {
        Floors::One(index) => layer(&levels[index], 1.0),
        Floors::Stairs(a, b, blend) => {
            // A floor that fades out can expose a different footprint on the way upstairs.
            let u = f32::from(blend) / 16.0;
            floor.fill(Color::from_rgba8(23, 19, 15, 255));
            draw_level(&mut frame, &levels[a], scene.placement, projection);
            draw_level(&mut floor, &levels[b], scene.placement, projection);
            frame.draw_pixmap(
                0,
                0,
                floor.as_ref(),
                &PixmapPaint {
                    opacity: u,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }
        Floors::Uncertain => {
            let opacity = 0.4 / (levels.len() as f32).sqrt();
            for level in levels {
                layer(level, opacity);
            }
        }
    }

    // Interior frames are opaque so tiny-skia's premultiplied bytes are already RGBA.
    Ok(Some(MapFrame {
        image: RgbaImage {
            handle: Handle::from_rgba(width, height, frame.take()),
        },
        map_id: request.map_id(),
        projection,
        interior: Some(scene.id),
    }))
}

fn draw_level(frame: &mut Pixmap, level: &Level, placement: Placement, projection: MapProjection) {
    for Raster {
        bounds: Bounds(x0, x1, y0, y1),
        image,
    } in std::iter::once(&level.plan).chain(&level.art)
    {
        let pixel = |x, y| {
            let (sx, sy) = projection.project(placement.world(x, y, projection.center.continent));
            (
                (sx * f64::from(frame.width())) as f32,
                (sy * f64::from(frame.height())) as f32,
            )
        };
        let (left, top) = pixel(*x0, *y1);
        let (right, rt_y) = pixel(*x1, *y1);
        let (lb_x, bottom) = pixel(*x0, *y0);
        let transform = Transform::from_row(
            (right - left) / image.width() as f32,
            (rt_y - top) / image.width() as f32,
            (lb_x - left) / image.height() as f32,
            (bottom - top) / image.height() as f32,
            left,
            top,
        );
        frame.draw_pixmap(
            0,
            0,
            image.as_ref(),
            &PixmapPaint {
                quality: FilterQuality::Bilinear,
                ..Default::default()
            },
            transform,
            None,
        );
    }
}

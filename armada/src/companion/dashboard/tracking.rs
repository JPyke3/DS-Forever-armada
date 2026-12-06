use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use iced::widget::image::Handle;
use iced::{Color, Size, Theme};
use serde_json::Value;
use tiny_skia::{
    FillRule, FilterQuality, IntRect, IntSize, Mask, Paint, PathBuilder, Pixmap, PixmapPaint, Rect,
    Stroke, Transform,
};

use super::clean_text;
use crate::skin;

const HEIGHT: f32 = 34.0;
const HOME_GAP: f32 = 144.0;
const SEGMENTS: u32 = 10;
const CAP: u32 = 44;

#[derive(Clone, Copy, PartialEq)]
enum Fill {
    Xp,
    Rested,
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
}

impl Fill {
    fn texture(self) -> &'static str {
        match self {
            Self::Xp => "track_xp",
            Self::Rested => "track_rested",
            Self::Red => "track_red",
            Self::Orange => "track_orange",
            Self::Yellow => "track_yellow",
            Self::Green => "track_green",
            Self::Blue => "track_blue",
        }
    }

    fn color(self) -> [u8; 3] {
        match self {
            Self::Xp => [150, 70, 170],
            Self::Rested => [60, 90, 220],
            Self::Red => [200, 50, 40],
            Self::Orange => [230, 110, 40],
            Self::Yellow => [200, 160, 20],
            Self::Green => [50, 190, 60],
            Self::Blue => [30, 170, 230],
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Track {
    kind: Fill,
    progress: f32,
    reach: f32,
}

#[derive(Clone, Copy, Default)]
struct Progress {
    current: f64,
    max: f64,
}

impl Progress {
    fn read(value: &Value, previous: Self) -> Self {
        Self {
            current: value["cur"].as_f64().unwrap_or(previous.current),
            max: value["max"].as_f64().unwrap_or(previous.max),
        }
    }

    fn fraction(self, bonus: f64) -> f32 {
        if self.max > 0.0 {
            ((self.current + bonus) / self.max).clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    }
}

#[derive(Default)]
struct Experience {
    show: bool,
    progress: Progress,
    track: Option<Track>,
    detail: String,
}

#[derive(Clone, Copy)]
struct Reputation {
    id: Option<u64>,
    progress: Progress,
    track: Track,
}

pub(super) struct TrackingBars {
    xp: Experience,
    reputation: Option<Reputation>,
    textures: HashMap<&'static str, TrackTexture>,
    gaps: bool,
    raster_scale: f32,
    rendered: RefCell<Option<(TrackFrame, Handle)>>,
}

impl TrackingBars {
    pub(super) fn new(pack: Option<&Path>, raster_scale: f32) -> Self {
        let kit = pack.map(|root| root.join("ui/kit"));
        let textures = [
            "track_ground",
            "track_frame",
            "track_reach",
            Fill::Xp.texture(),
            Fill::Rested.texture(),
            Fill::Red.texture(),
            Fill::Orange.texture(),
            Fill::Yellow.texture(),
            Fill::Green.texture(),
            Fill::Blue.texture(),
        ]
        .into_iter()
        .filter_map(|name| {
            let path = kit.as_ref()?.join(format!("{name}.png"));
            Some((name, TrackTexture::load(&path)?))
        })
        .collect();
        let gaps =
            kit.is_some_and(|kit| image::image_dimensions(kit.join("track_pip.png")).is_ok());
        Self {
            xp: Experience::default(),
            reputation: None,
            textures,
            gaps,
            raster_scale,
            rendered: RefCell::default(),
        }
    }

    pub(super) fn update(&mut self, character: &Value) {
        let xp = &character["xp"];
        if xp.is_object() {
            let progress = Progress::read(xp, self.xp.progress);
            let show = xp["show"].as_bool().unwrap_or(self.xp.show);
            self.xp = Experience {
                show,
                progress,
                track: show.then(|| Track {
                    kind: if xp["state"].as_u64() == Some(1) {
                        Fill::Rested
                    } else {
                        Fill::Xp
                    },
                    progress: progress.fraction(0.0),
                    reach: xp["rest"]
                        .as_f64()
                        .filter(|rest| *rest > 0.0)
                        .map_or(0.0, |rest| progress.fraction(rest)),
                }),
                detail: clean_text(&xp["text"]),
            };
        } else {
            self.xp = Experience::default();
        }

        let watch = &character["watch"];
        self.reputation = watch.as_object().map(|_| {
            let id = watch["id"].as_u64();
            let bar = &watch["bar"];
            let previous = self
                .reputation
                .filter(|previous| previous.id == id)
                .map_or(Progress::default(), |previous| previous.progress);
            let progress = Progress::read(bar, previous);
            Reputation {
                id,
                progress,
                track: Track {
                    kind: match bar["col"].as_str() {
                        Some("1" | "2") => Fill::Red,
                        Some("3") => Fill::Orange,
                        Some("4") => Fill::Yellow,
                        Some("blue") => Fill::Blue,
                        _ => Fill::Green,
                    },
                    progress: progress.fraction(0.0),
                    reach: 0.0,
                },
            }
        });
    }

    pub(super) fn detail(&self) -> Option<&str> {
        self.xp.show.then_some(self.xp.detail.as_str())
    }

    pub(super) fn image(&self, size: Size, theme: &Theme) -> Option<Handle> {
        let size = size * self.raster_scale;
        let colors = skin::colors(theme);
        let frame = TrackFrame {
            size: IntSize::from_wh(size.width.round() as u32, size.height.round() as u32)?,
            xp: self.xp.track,
            reputation: self.reputation.map(|rep| rep.track),
            panel: colors.panel,
            edge: if skin::is_classic(theme) {
                Color::from_rgb8(200, 170, 110)
            } else {
                colors.edge
            },
            edge_dim: colors.edge_dim,
        };
        let mut rendered = self.rendered.borrow_mut();
        if let Some((previous, image)) = rendered.as_ref()
            && *previous == frame
        {
            return Some(image.clone());
        }

        // Compose once per size, theme or progress change. Iced's canvas batches its
        // images separately from paths, so it cannot interleave these layers and clips.
        let mut surface = Pixmap::new(frame.size.width(), frame.size.height())?;
        let [r, g, b, _] = frame.panel.into_rgba8();
        surface.fill(tiny_skia::Color::from_rgba8(r, g, b, 255));
        let height = surface.height() as f32;
        let width = surface.width() as f32;
        let scale = height / HEIGHT;
        if let (Some(rep), Some(xp)) = (frame.reputation, frame.xp) {
            self.draw_track(
                &mut surface,
                Rect::from_xywh(0.0, 0.0, width, height / 2.0)?,
                scale,
                Some(rep),
                &frame,
            );
            self.draw_track(
                &mut surface,
                Rect::from_xywh(0.0, height / 2.0, width, height / 2.0)?,
                scale,
                Some(xp),
                &frame,
            );
        } else {
            self.draw_track(
                &mut surface,
                Rect::from_xywh(0.0, 0.0, width, height)?,
                scale,
                frame.xp.or(frame.reputation),
                &frame,
            );
        }
        let image = Handle::from_rgba(surface.width(), surface.height(), surface.take());
        *rendered = Some((frame, image.clone()));
        Some(image)
    }

    fn draw_track(
        &self,
        surface: &mut Pixmap,
        bounds: Rect,
        scale: f32,
        track: Option<Track>,
        frame: &TrackFrame,
    ) {
        let gap = (HOME_GAP * scale).min(bounds.width());
        let at = |progress: f32| {
            (bounds.width() - gap) * progress + if progress > 0.5 { gap } else { 0.0 }
        };
        let top = bounds.top();
        let bottom = bounds.bottom();
        let mut paint = Paint::default();

        let Some(ground) = self.textures.get("track_ground") else {
            rect(
                surface,
                &mut paint,
                0.0,
                top,
                bounds.right(),
                bottom,
                [20, 18, 20],
            );
            if let Some(track) = track {
                rect(
                    surface,
                    &mut paint,
                    0.0,
                    top + 2.0 * scale,
                    at(track.progress),
                    bottom - 2.0 * scale,
                    track.kind.color(),
                );
            }
            let [r, g, b, _] = frame.edge_dim.into_rgba8();
            paint.set_color_rgba8(r, g, b, 255);
            surface.stroke_path(
                &PathBuilder::from_rect(bounds),
                &paint,
                &Stroke {
                    width: 1.5 * scale,
                    ..Stroke::default()
                },
                Transform::identity(),
                None,
            );
            return;
        };

        ground.draw(surface, bounds, scale, None);
        if let Some(track) = track {
            let fill = self
                .textures
                .get(track.kind.texture())
                .or_else(|| self.textures.get("track_green"));
            let reach = (track.reach > track.progress)
                .then(|| self.textures.get("track_reach"))
                .flatten();
            for (texture, amount) in [(reach, track.reach), (fill, track.progress)] {
                if let Some(texture) = texture
                    && let Some(clip) = Rect::from_ltrb(0.0, top, at(amount), bottom)
                    && clip.width() > 0.0
                    && let Some(mut mask) = Mask::new(surface.width(), surface.height())
                {
                    mask.fill_path(
                        &PathBuilder::from_rect(clip),
                        FillRule::Winding,
                        false,
                        Transform::identity(),
                    );
                    texture.draw(surface, bounds, scale, Some(&mask));
                }
            }
        }

        if self.gaps {
            let [r, g, b, _] = frame.edge.into_rgba8();
            for segment in 1..SEGMENTS {
                if segment * 2 == SEGMENTS {
                    continue;
                }
                let x = at(segment as f32 / SEGMENTS as f32);
                let left = x - 5.0 * scale;
                let right = x + 5.0 * scale;
                let edge = 1.5 * scale;
                rect(
                    surface,
                    &mut paint,
                    left,
                    top + 2.0 * scale,
                    right,
                    bottom - 2.0 * scale,
                    [10, 8, 6],
                );
                for left in [left, right - edge] {
                    rect(
                        surface,
                        &mut paint,
                        left,
                        top + 3.0 * scale,
                        left + edge,
                        bottom - 3.0 * scale,
                        [r, g, b],
                    );
                }
            }
        }
        if let Some(frame) = self.textures.get("track_frame") {
            frame.draw(surface, bounds, scale, None);
        }
        if let Some(track) = track.filter(|track| track.reach > track.progress) {
            let x = at(track.reach);
            let mut marker = PathBuilder::new();
            marker.move_to(x - 7.0 * scale, top - 2.0 * scale);
            marker.line_to(x + 7.0 * scale, top - 2.0 * scale);
            marker.line_to(x, top + 9.0 * scale);
            marker.close();
            if let Some(marker) = marker.finish() {
                paint.set_color_rgba8(90, 150, 255, 255);
                surface.fill_path(
                    &marker,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
                paint.set_color_rgba8(10, 20, 60, 255);
                surface.stroke_path(
                    &marker,
                    &paint,
                    &Stroke {
                        width: 1.5 * scale,
                        ..Stroke::default()
                    },
                    Transform::identity(),
                    None,
                );
            }
        }
    }
}

#[derive(PartialEq)]
struct TrackFrame {
    size: IntSize,
    xp: Option<Track>,
    reputation: Option<Track>,
    panel: Color,
    edge: Color,
    edge_dim: Color,
}

struct TrackTexture([Pixmap; 3]);

impl TrackTexture {
    fn load(path: &Path) -> Option<Self> {
        let image = image::open(path).ok()?.into_rgba8();
        let (width, height) = image.dimensions();
        let middle = width.checked_sub(2 * CAP)?;
        let mut pixels = image.into_raw();
        for rgba in pixels.chunks_exact_mut(4) {
            let pixel =
                tiny_skia::ColorU8::from_rgba(rgba[0], rgba[1], rgba[2], rgba[3]).premultiply();
            rgba[..3].copy_from_slice(&[pixel.red(), pixel.green(), pixel.blue()]);
        }
        let source = Pixmap::from_vec(pixels, IntSize::from_wh(width, height)?)?;
        let piece = |x, width| source.clone_rect(IntRect::from_xywh(x, 0, width, height)?);
        Some(Self([
            piece(0, CAP)?,
            piece(CAP as i32, middle)?,
            piece((width - CAP) as i32, CAP)?,
        ]))
    }

    fn draw(&self, surface: &mut Pixmap, bounds: Rect, scale: f32, clip: Option<&Mask>) {
        let [left, middle, right] = &self.0;
        let y_scale = bounds.height() / left.height() as f32;
        let cap = (CAP as f32 * y_scale).min(bounds.width() / 2.0);
        let seam = 0.5 * scale;
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..PixmapPaint::default()
        };
        for (piece, x, width) in [
            (left, 0.0, cap),
            (right, bounds.width() - cap, cap),
            (middle, cap - seam, bounds.width() - 2.0 * cap + 2.0 * seam),
        ] {
            let transform = Transform::from_scale(width / piece.width() as f32, y_scale)
                .post_translate(x, bounds.top());
            surface.draw_pixmap(0, 0, piece.as_ref(), &paint, transform, clip);
        }
    }
}

fn rect(
    surface: &mut Pixmap,
    paint: &mut Paint<'_>,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    [r, g, b]: [u8; 3],
) {
    if let Some(rect) = Rect::from_ltrb(left, top, right, bottom)
        && rect.width() > 0.0
        && rect.height() > 0.0
    {
        paint.set_color_rgba8(r, g, b, 255);
        surface.fill_rect(rect, paint, Transform::identity(), None);
    }
}

use std::cell::RefCell;
use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iced::advanced::image::{self, Renderer as _};
use iced::advanced::{Layout, Widget, layout, renderer, widget::Tree};
use iced::{Element, Fill, Length, Rectangle, Renderer, Size, Subscription, Theme, mouse, time};
use tiny_skia::{
    Color, FilterQuality, GradientStop, IntSize, Mask, MaskType, Paint, Pixmap, PixmapPaint, Point,
    RadialGradient, Rect, SpreadMode, Transform,
};
use zip::ZipArchive;

const CANVAS: (f32, f32) = (1920., 2300.);
const SINGLE: (f32, f32) = (1240., 1080.);
const FRAME_INTERVAL: Duration = Duration::from_millis(33);
const INTERVAL: f32 = 5.6;
const LEAD: f32 = 1.5;
const MOTE_LIFETIME: f32 = 0.9;
const TAIL_TIME: f32 = 0.55;
const BLUE: [f32; 3] = [0.25, 0.55, 1.];
const WHITE: [f32; 3] = [1.; 3];
const PAINTINGS: [u32; 8] = [
    7963776, 7963779, 7950679, 7963775, 7963777, 7963781, 7963782, 8423398,
];

#[derive(Clone, Copy, Default)]
#[repr(usize)]
pub enum Screen {
    Top,
    Bottom,
    #[default]
    Single,
}

impl Screen {
    fn region(self) -> (f32, f32, f32, f32) {
        match self {
            Self::Top => (0., 0., 1920., 1080.),
            Self::Bottom => (340., 1220., 1240., 1080.),
            Self::Single => (0., 0., SINGLE.0, SINGLE.1),
        }
    }
}

pub struct LoadingScene(RefCell<Scene>);

struct Scene {
    fields: Option<Fields>,
    started: Instant,
    frame_time: Instant,
    seed: u64,
    arrivals: [f32; 257],
    paths: Vec<PathBuf>,
    pictures: VecDeque<(PathBuf, Option<std::rc::Rc<Picture>>)>,
    rendered: [Option<Rendered>; 3],
}

struct Rendered {
    time: Instant,
    size: (u32, u32),
    image: image::Handle,
}

impl LoadingScene {
    pub fn new(assets: &Path) -> Self {
        let fields = Fields::open(&assets.join("art/loading_fields.zip"))
            .inspect_err(|error| eprintln!("Respec: loading animation unavailable: {error}"))
            .ok();
        let mut arrivals = [0.; 257];
        for step in 0..256 {
            let e = ((step as f32 + 0.5) / 256. - 0.2).max(0.) / 0.8;
            arrivals[step + 1] = arrivals[step] + (6.2 / 256.) / (1. + 1.6 * e * e * (3. - 2. * e));
        }
        let seed = (u64::from(glib::random_int()) << 32) | u64::from(glib::random_int());
        let started = Instant::now();
        Self(RefCell::new(Scene {
            fields,
            started,
            frame_time: started,
            seed,
            arrivals,
            paths: Vec::new(),
            pictures: VecDeque::new(),
            rendered: [None, None, None],
        }))
    }

    pub fn view<Message: 'static>(&self, screen: Screen, light: f32) -> Element<'_, Message> {
        Element::new(LoadingView {
            scene: self,
            screen,
            light,
        })
    }

    pub fn frames(&self) -> Subscription<Instant> {
        if self.0.borrow().fields.is_some() {
            time::every(FRAME_INTERVAL)
        } else {
            Subscription::none()
        }
    }

    pub fn advance(&mut self) {
        self.0.get_mut().frame_time = Instant::now();
    }

    pub fn set_art(&mut self, pack: Option<&Path>) {
        let scene = self.0.get_mut();
        let paths: Vec<_> = pack
            .into_iter()
            .flat_map(|pack| {
                PAINTINGS
                    .into_iter()
                    .map(move |id| pack.join(format!("ui/kit/scene_{id}.png")))
            })
            .filter(|path| path.is_file())
            .collect();
        if scene.paths != paths {
            scene.paths = paths;
            scene.pictures.clear();
            scene.rendered.fill_with(|| None);
        }
    }
}

struct LoadingView<'a> {
    scene: &'a LoadingScene,
    screen: Screen,
    light: f32,
}

impl<Message> Widget<Message, Theme, Renderer> for LoadingView<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(Fill, Fill)
    }

    fn layout(
        &self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::atomic(limits, Fill, Fill)
    }

    fn draw(
        &self,
        _state: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let scale = (620. / bounds.width.max(bounds.height)).min(1.);
        let size = (
            (bounds.width * scale).ceil().max(1.) as u32,
            (bounds.height * scale).ceil().max(1.) as u32,
        );
        if let Some(image) = self.scene.0.borrow_mut().render(self.screen, size) {
            renderer.draw_image(image::Image::new(image).opacity(self.light), bounds);
        }
    }
}
struct Picture {
    pixels: Pixmap,
    tint: [f32; 3],
}

impl Picture {
    fn read(path: &Path) -> Option<Self> {
        let (_, width, height) = gdk_pixbuf::Pixbuf::file_info(path)?;
        if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
            return None;
        }
        let pixbuf = gdk_pixbuf::Pixbuf::from_file_at_scale(path, 1240, 1080, true).ok()?;
        let small = pixbuf.scale_simple(8, 8, gdk_pixbuf::InterpType::Bilinear)?;
        let pixels = small.read_pixel_bytes();
        let mut tint = [0.; 3];
        for y in 0..8 {
            for x in 0..8 {
                let offset = (y * small.rowstride() + x * small.n_channels()) as usize;
                for (channel, sum) in tint.iter_mut().enumerate() {
                    *sum += f32::from(pixels[offset + channel]) / 64.;
                }
            }
        }
        let base = tint.into_iter().fold(f32::INFINITY, f32::min);
        let peak = tint.into_iter().fold(0.255, f32::max);
        let tint =
            tint.map(|channel| 0.25 + 0.75 * (channel - base) / (0.001 * peak).max(peak - base));
        let max = tint.into_iter().fold(0., f32::max);
        let width = pixbuf.width() as usize;
        let height = pixbuf.height() as usize;
        let channels = pixbuf.n_channels() as usize;
        let bytes = pixbuf.read_pixel_bytes();
        let mut rgba = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            let line = &bytes[y * pixbuf.rowstride() as usize..];
            for rgb in line[..width * channels].chunks_exact(channels) {
                let alpha = u32::from(rgb.get(3).copied().unwrap_or(255));
                rgba.extend(
                    rgb[..3]
                        .iter()
                        .map(|channel| (u32::from(*channel) * alpha * 4 / (255 * 5)) as u8),
                );
                rgba.push(alpha as u8);
            }
        }
        Some(Self {
            pixels: Pixmap::from_vec(rgba, IntSize::from_wh(width as u32, height as u32)?)?,
            tint: tint.map(|channel| channel / max),
        })
    }
}

struct Fields {
    archive: ZipArchive<File>,
    size: i32,
    last_light: u32,
    last_tail: u32,
    head: [(f32, f32); 201],
    masks: VecDeque<((&'static str, u32), Pixmap)>,
}

impl Fields {
    fn open(path: &Path) -> io::Result<Self> {
        let mut archive = ZipArchive::new(File::open(path)?)?;
        let mut bytes = [0_u8; 1616 + 4];
        let mut header = archive.by_name("head")?;
        if header.size() != bytes.len() as u64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid loading field header",
            ));
        }
        header.read_exact(&mut bytes)?;
        drop(header);
        let word = |offset| u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap());
        let size = word(0);
        if !(1..=512).contains(&size) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid loading field size",
            ));
        }
        let head = std::array::from_fn(|index| {
            (
                f32::from_bits(word(12 + index * 8)),
                f32::from_bits(word(16 + index * 8)),
            )
        });
        Ok(Self {
            archive,
            size: size as i32,
            last_light: word(4),
            last_tail: word(8),
            head,
            masks: VecDeque::new(),
        })
    }

    fn texture(&mut self, name: &'static str, frame: u32) -> Option<&Pixmap> {
        let frame = frame.min(if name == "light" {
            self.last_light
        } else {
            self.last_tail
        });
        if let Some(index) = self.masks.iter().position(|(key, _)| *key == (name, frame)) {
            let entry = self.masks.remove(index)?;
            self.masks.push_back(entry);
            return self.masks.back().map(|(_, pixels)| pixels);
        }
        let mut entry = self.archive.by_name(&format!("{name}/{frame}")).ok()?;
        let size = self.size as usize;
        if entry.size() != (size * size) as u64 {
            return None;
        }
        let mut pixels = vec![0_u8; size * size];
        entry.read_exact(&mut pixels).ok()?;
        let rgba = pixels.into_iter().flat_map(|alpha| [alpha; 4]).collect();
        let texture = Pixmap::from_vec(rgba, IntSize::from_wh(size as u32, size as u32)?)?;
        if self.masks.len() >= 8 {
            self.masks.pop_front();
        }
        self.masks.push_back(((name, frame), texture));
        self.masks.back().map(|(_, pixels)| pixels)
    }

    fn position(&self, pass: &Pass, fraction: f32) -> (f32, f32) {
        let sample = fraction * (self.head.len() - 1) as f32;
        let index = (sample as usize).min(self.head.len() - 2);
        let mix = sample - index as f32;
        let (x, y) = self.head[index];
        let (nx, ny) = self.head[index + 1];
        let middle = self.size as f32 / 2.;
        let x = (x + (nx - x) * mix - middle) * pass.scale * pass.mirror;
        let y = (y + (ny - y) * mix - middle) * pass.scale;
        let (sin, cos) = pass.angle.sin_cos();
        (
            pass.center.0 + x * cos - y * sin,
            pass.center.1 + x * sin + y * cos,
        )
    }
}

struct JavaRandom(u64);

impl JavaRandom {
    fn new(seed: u64) -> Self {
        Self((seed ^ 0x5deece66d) & ((1 << 48) - 1))
    }

    fn bits(&mut self, count: u32) -> u64 {
        self.0 = self.0.wrapping_mul(0x5deece66d).wrapping_add(11) & ((1 << 48) - 1);
        self.0 >> (48 - count)
    }

    fn fraction(&mut self) -> f32 {
        self.bits(24) as f32 / (1_u32 << 24) as f32
    }
}

struct Pass {
    number: u64,
    center: (f32, f32),
    angle: f32,
    mirror: f32,
    scale: f32,
    elapsed: f32,
}

impl Pass {
    fn new(seed: u64, number: u64, solo: bool, elapsed: f32) -> Self {
        let mut rng = JavaRandom::new(seed.wrapping_mul(1_000_003).wrapping_add(number * 7919));
        let (width, height) = if solo { SINGLE } else { CANVAS };
        let center = (
            width * (0.5 + (rng.fraction() * 2. - 1.) * 0.08),
            height * (0.5 + (rng.fraction() * 2. - 1.) * 0.08),
        );
        let angle = rng.fraction() * TAU;
        let mirror = if rng.bits(1) != 0 { -1. } else { 1. };
        let scale = 4000. / 280. * if solo { 0.55 } else { 1. };
        Self {
            number,
            center,
            angle,
            mirror,
            scale,
            elapsed,
        }
    }
}

fn along(arrivals: &[f32; 257], elapsed: f32) -> f32 {
    let index = arrivals
        .partition_point(|time| *time <= elapsed)
        .saturating_sub(1);
    if index >= 256 {
        return 1.;
    }
    (index as f32 + (elapsed - arrivals[index]) / (arrivals[index + 1] - arrivals[index])) / 256.
}

fn color([red, green, blue]: [f32; 3], alpha: f32) -> Color {
    Color::from_rgba(red, green, blue, alpha).unwrap()
}

struct Surface {
    pixels: Pixmap,
    transform: Transform,
}

impl Surface {
    fn mask(
        &self,
        fields: &mut Fields,
        pass: &Pass,
        name: &'static str,
        frame: u32,
    ) -> Option<Mask> {
        let texture = fields.texture(name, frame)?;
        let middle = texture.width() as f32 / 2. + if name == "light" { 0.5 } else { 0. };
        let transform = self
            .transform
            .pre_translate(pass.center.0, pass.center.1)
            .pre_concat(Transform::from_rotate(pass.angle.to_degrees()))
            .pre_scale(pass.scale * pass.mirror, pass.scale)
            .pre_translate(-middle, -middle);
        let mut pixels = Pixmap::new(self.pixels.width(), self.pixels.height())?;
        pixels.draw_pixmap(
            0,
            0,
            texture.as_ref(),
            &PixmapPaint {
                quality: FilterQuality::Bilinear,
                ..PixmapPaint::default()
            },
            transform,
            None,
        );
        Some(Mask::from_pixmap(pixels.as_ref(), MaskType::Alpha))
    }

    fn painting(&mut self, picture: &Picture, (width, height): (f32, f32), mask: Option<&Mask>) {
        let tw = picture.pixels.width() as f32;
        let th = picture.pixels.height() as f32;
        let fit = (width / tw).max(height / th);
        let transform = self
            .transform
            .pre_translate((width - tw * fit) / 2., (height - th * fit) / 2.)
            .pre_scale(fit, fit);
        self.pixels.draw_pixmap(
            0,
            0,
            picture.pixels.as_ref(),
            &PixmapPaint {
                quality: FilterQuality::Bilinear,
                ..PixmapPaint::default()
            },
            transform,
            mask,
        );
    }

    fn fill(&mut self, tint: [f32; 3], alpha: f32, width: f32, height: f32, mask: &Mask) {
        let mut paint = Paint::default();
        paint.set_color(color(tint, alpha));
        if let Some(bounds) = Rect::from_xywh(0., 0., width, height) {
            self.pixels
                .fill_rect(bounds, &paint, self.transform, Some(mask));
        }
    }

    fn gradient(
        &mut self,
        (x, y): (f32, f32),
        radius: f32,
        y_scale: f32,
        stops: [GradientStop; 3],
    ) {
        let origin = Point::from_xy(0., 0.);
        let Some(shader) = RadialGradient::new(
            origin,
            origin,
            radius,
            stops.to_vec(),
            SpreadMode::Pad,
            Transform::from_scale(1., y_scale).post_translate(x, y),
        ) else {
            return;
        };
        let ry = radius * y_scale;
        if let Some(bounds) = Rect::from_xywh(x - radius, y - ry, 2. * radius, 2. * ry) {
            let paint = Paint {
                shader,
                ..Paint::default()
            };
            self.pixels.fill_rect(bounds, &paint, self.transform, None);
        }
    }
}

impl Scene {
    fn picture(&mut self, number: u64) -> Option<std::rc::Rc<Picture>> {
        if self.paths.is_empty() {
            return None;
        }
        let path =
            self.paths[(self.seed.wrapping_add(number) % self.paths.len() as u64) as usize].clone();
        if let Some(index) = self.pictures.iter().position(|(cached, _)| cached == &path) {
            let entry = self.pictures.remove(index)?;
            let picture = entry.1.clone();
            self.pictures.push_back(entry);
            return picture;
        }
        let picture = Picture::read(&path).map(std::rc::Rc::new);
        if self.pictures.len() >= 3 {
            self.pictures.pop_front();
        }
        self.pictures.push_back((path, picture.clone()));
        picture
    }

    fn render(&mut self, screen: Screen, size: (u32, u32)) -> Option<image::Handle> {
        let index = screen as usize;
        if let Some(frame) = &self.rendered[index]
            && frame.size == size
            && (self.fields.is_none() || frame.time == self.frame_time)
        {
            return Some(frame.image.clone());
        }
        let surface = self.draw(screen, size)?;
        let image = image::Handle::from_rgba(size.0, size.1, surface.take());
        self.rendered[index] = Some(Rendered {
            time: self.frame_time,
            size,
            image: image.clone(),
        });
        Some(image)
    }

    fn draw(&mut self, screen: Screen, (width, height): (u32, u32)) -> Option<Pixmap> {
        let solo = matches!(screen, Screen::Single);
        let (left, top, w, h) = screen.region();
        let scale = (width as f32 / w, height as f32 / h);
        let transform = Transform::from_scale(scale.0, scale.1).pre_translate(-left, -top);
        let mut pixels = Pixmap::new(width, height)?;
        pixels.fill(Color::BLACK);
        let mut surface = Surface { pixels, transform };

        let elapsed = self.frame_time.duration_since(self.started).as_secs_f32() + LEAD;
        let number = (elapsed / INTERVAL) as u64;
        let canvas = if solo { SINGLE } else { CANVAS };
        let settled = self.arrivals[256] + 3.7;
        let settled_pass = ((elapsed - settled) / INTERVAL).floor();
        if settled_pass >= 0.
            && let Some(picture) = self.picture(settled_pass as u64)
        {
            surface.painting(&picture, canvas, None);
        }
        for index in number.saturating_sub(1)..=number {
            let pass = Pass::new(self.seed, index, solo, elapsed - index as f32 * INTERVAL);
            let picture = self.picture(index);
            let Some(fields) = self.fields.as_mut() else {
                break;
            };
            let frame = (pass.elapsed / FRAME_INTERVAL.as_secs_f32()).round() as u32;
            if pass.elapsed < settled
                && let Some(picture) = picture.as_ref()
                && let Some(mask) = surface.mask(fields, &pass, "light", frame)
            {
                surface.painting(picture, canvas, Some(&mask));
            }
            let tint = picture.map_or(BLUE, |picture| picture.tint);
            sparks(
                &mut surface,
                fields,
                &self.arrivals,
                &pass,
                tint,
                scale.0 / scale.1,
                canvas,
            );
        }
        Some(surface.pixels)
    }
}
fn sparks(
    surface: &mut Surface,
    fields: &mut Fields,
    arrivals: &[f32; 257],
    pass: &Pass,
    tint: [f32; 3],
    y_scale: f32,
    (width, height): (f32, f32),
) {
    let journey = arrivals[256];
    if pass.elapsed > journey + MOTE_LIFETIME {
        return;
    }
    let scale = pass.scale / (4000. / 280.);
    if pass.elapsed <= journey + TAIL_TIME {
        let frame = (pass.elapsed / FRAME_INTERVAL.as_secs_f32()).round() as u32;
        if let Some(mask) = surface.mask(fields, pass, "tail", frame) {
            surface.fill(tint, 0.5, width, height, &mask);
        }
    }
    if pass.elapsed <= journey {
        let fraction = along(arrivals, pass.elapsed);
        let position = fields.position(pass, fraction);
        let radius = (210. + 280. * fraction) * scale;
        let glow = tint.map(|channel| 0.35 * channel + 0.3);
        surface.gradient(
            position,
            radius,
            y_scale,
            [
                GradientStop::new(0., color(glow, 1.)),
                GradientStop::new(0.25, color(glow, 0.47)),
                GradientStop::new(1., color(glow, 0.)),
            ],
        );
        surface.gradient(
            position,
            radius * 0.16,
            y_scale,
            [
                GradientStop::new(0., color(WHITE, 0.92)),
                GradientStop::new(0.4, color(WHITE, 0.43)),
                GradientStop::new(1., color(WHITE, 0.)),
            ],
        );
    }
    let first = ((pass.elapsed - MOTE_LIFETIME) * 36.) as u64;
    let last = (pass.elapsed.min(journey) * 36.) as u64;
    for index in first..=last {
        let born = index as f32 / 36.;
        let age = pass.elapsed - born;
        if age >= MOTE_LIFETIME {
            continue;
        }
        let (x, y) = fields.position(pass, along(arrivals, born));
        let mut rng = JavaRandom::new(pass.number * 92_821 + index * 31 + 17);
        let (sin, cos) = (rng.fraction() * TAU).sin_cos();
        let travel = (100. + 225. * rng.fraction()) * age * scale;
        let strength = 1. - age / MOTE_LIFETIME;
        surface.gradient(
            (x + cos * travel, y + sin * travel),
            (25. * strength + 3.) * 2.5 * scale,
            y_scale,
            [
                GradientStop::new(0., color(WHITE, 0.6 * strength)),
                GradientStop::new(0.35, color(tint, 0.3 * strength)),
                GradientStop::new(1., color(tint, 0.)),
            ],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_animates_on_black_and_reveals_cached_paintings() {
        let mut scene = LoadingScene::new(Path::new(env!("CARGO_MANIFEST_DIR")));
        scene.0.get_mut().seed = 13;
        let frame = |scene: &mut LoadingScene, elapsed| {
            let scene = scene.0.get_mut();
            scene.frame_time = scene.started + elapsed;
            let image::Handle::Rgba { pixels, .. } =
                scene.render(Screen::Single, (124, 108)).unwrap()
            else {
                panic!("expected a rendered frame");
            };
            pixels
        };

        let elapsed = Duration::from_millis(7500);
        let fallback = frame(&mut scene, elapsed);
        let is_black = |pixel: &[u8]| pixel == [0, 0, 0, 255];
        assert!(fallback.chunks_exact(4).any(is_black));
        assert!(fallback.chunks_exact(4).any(|pixel| !is_black(pixel)));
        assert_ne!(frame(&mut scene, elapsed + FRAME_INTERVAL), fallback);

        let packs = tempfile::tempdir().unwrap();
        let corrupt = packs.path().join("corrupt");
        let cached = packs.path().join("cached");
        let relative = format!("ui/kit/scene_{}.png", PAINTINGS[0]);
        for pack in [&corrupt, &cached] {
            std::fs::create_dir_all(pack.join("ui/kit")).unwrap();
        }
        std::fs::write(corrupt.join(&relative), b"broken").unwrap();
        scene.set_art(Some(&corrupt));
        assert_eq!(frame(&mut scene, elapsed), fallback);

        ::image::RgbaImage::from_pixel(8, 6, ::image::Rgba([160, 0, 0, 255]))
            .save(cached.join(relative))
            .unwrap();
        scene.set_art(Some(&cached));
        let revealed = frame(&mut scene, elapsed);
        assert!(
            revealed
                .chunks_exact(4)
                .any(|pixel| { pixel[0] > 0 && pixel[1..] == [0, 0, 255] })
        );

        scene.set_art(None);
        assert_eq!(frame(&mut scene, elapsed), fallback);
    }
}

use std::cell::RefCell;
use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{gdk, glib, graphene, gsk};
use zip::ZipArchive;

const CANVAS: (f32, f32) = (1920., 2300.);
const SINGLE: (f32, f32) = (1240., 1080.);
const FRAME_MS: f32 = 33.;
const INTERVAL: f32 = 5.6;
const LEAD: f32 = 1.5;
const MOTE_LIFETIME: f32 = 0.9;
const TAIL_TIME: f32 = 0.55;
const BLUE: [f32; 3] = [0.25, 0.55, 1.];
const WHITE: [f32; 3] = [1.; 3];
const BLACK: [f32; 3] = [0.; 3];
const PAINTINGS: [u32; 8] = [
    7963776, 7963779, 7950679, 7963775, 7963777, 7963781, 7963782, 8423398,
];

#[derive(Clone, Copy, Default)]
pub enum Screen {
    Top,
    Bottom,
    #[default]
    Single,
}

impl Screen {
    fn region(self, solo: bool) -> Option<(f32, f32, f32, f32)> {
        match (self, solo) {
            (Self::Top, true) => None,
            (Self::Top, false) => Some((0., 0., 1920., 1080.)),
            (Self::Bottom, false) => Some((340., 1220., 1240., 1080.)),
            _ => Some((0., 0., SINGLE.0, SINGLE.1)),
        }
    }
}

#[derive(Clone)]
pub struct LoadingScene(Rc<RefCell<Scene>>);

struct Scene {
    fields: Option<Fields>,
    started: Instant,
    last_top: Option<Instant>,
    seed: u64,
    arrivals: [f32; 257],
    paths: Vec<PathBuf>,
    pictures: VecDeque<(PathBuf, Option<Picture>)>,
}

impl LoadingScene {
    pub fn new(assets: &Path) -> Self {
        let fields = Fields::open(&assets.join("art/loading_fields.zip"))
            .inspect_err(|error| {
                eprintln!("DS Forever Armada: loading animation unavailable: {error}")
            })
            .ok();
        let mut arrivals = [0.; 257];
        for step in 0..256 {
            let e = ((step as f32 + 0.5) / 256. - 0.2).max(0.) / 0.8;
            arrivals[step + 1] = arrivals[step] + (6.2 / 256.) / (1. + 1.6 * e * e * (3. - 2. * e));
        }
        let seed = (u64::from(glib::random_int()) << 32) | u64::from(glib::random_int());
        Self(Rc::new(RefCell::new(Scene {
            fields,
            started: Instant::now(),
            last_top: None,
            seed,
            arrivals,
            paths: Vec::new(),
            pictures: VecDeque::new(),
        })))
    }

    pub fn widget(&self, screen: Screen) -> gtk::Widget {
        let widget: SceneWidget = glib::Object::builder()
            .property("hexpand", true)
            .property("vexpand", true)
            .property("can-target", false)
            .build();
        widget.imp().state.replace(Some((self.clone(), screen)));
        let last_frame = std::cell::Cell::new(0);
        widget.add_tick_callback(move |widget, clock| {
            let now = clock.frame_time();
            if now.saturating_sub(last_frame.get()) >= 30_000 {
                last_frame.set(now);
                widget.queue_draw();
            }
            glib::ControlFlow::Continue
        });
        widget.upcast()
    }

    pub fn set_art(&self, pack: Option<&Path>) {
        let mut scene = self.0.borrow_mut();
        let mut paths = Vec::new();
        if let Some(pack) = pack {
            let kit = pack.join("ui/kit");
            for id in PAINTINGS {
                let path = kit.join(format!("scene_{id}.png"));
                if path.is_file() {
                    paths.push(path);
                }
            }
        }
        if scene.paths != paths {
            scene.paths = paths;
            scene.pictures.clear();
        }
    }
}

mod widget {
    use super::{LoadingScene, Screen};
    use gtk::subclass::prelude::*;
    use gtk::{glib, prelude::*};
    use std::cell::RefCell;

    #[derive(Default)]
    pub struct SceneWidget {
        pub state: RefCell<Option<(LoadingScene, Screen)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SceneWidget {
        const NAME: &'static str = "DsfLoadingScene";
        type Type = super::SceneWidget;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for SceneWidget {}

    impl WidgetImpl for SceneWidget {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let Some((scene, screen)) = self.state.borrow().as_ref().cloned() else {
                return;
            };
            let widget = self.obj();
            scene
                .0
                .borrow_mut()
                .draw(snapshot, screen, widget.width(), widget.height());
        }
    }
}

glib::wrapper! {
    pub struct SceneWidget(ObjectSubclass<widget::SceneWidget>)
        @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

use gtk::subclass::prelude::ObjectSubclassIsExt;

#[derive(Clone)]
struct Picture {
    texture: gdk::Texture,
    tint: [f32; 3],
}

impl Picture {
    fn read(path: &Path) -> Option<Self> {
        let (_, width, height) = gtk::gdk_pixbuf::Pixbuf::file_info(path)?;
        if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
            return None;
        }
        let pixbuf = gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(path, 1240, 1080, true).ok()?;
        let small = pixbuf.scale_simple(8, 8, gtk::gdk_pixbuf::InterpType::Bilinear)?;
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
        Some(Self {
            texture: gdk::Texture::for_pixbuf(&pixbuf),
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
    masks: VecDeque<((&'static str, u32), gdk::Texture)>,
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

    fn texture(&mut self, name: &'static str, frame: u32) -> Option<gdk::Texture> {
        let frame = frame.min(if name == "light" {
            self.last_light
        } else {
            self.last_tail
        });
        if let Some(index) = self.masks.iter().position(|(key, _)| *key == (name, frame)) {
            let entry = self.masks.remove(index)?;
            let texture = entry.1.clone();
            self.masks.push_back(entry);
            return Some(texture);
        }
        let mut entry = self.archive.by_name(&format!("{name}/{frame}")).ok()?;
        let size = self.size as usize;
        if entry.size() != (size * size) as u64 {
            return None;
        }
        let mut pixels = vec![0_u8; size * size];
        entry.read_exact(&mut pixels).ok()?;
        let texture = gdk::MemoryTexture::new(
            self.size,
            self.size,
            gdk::MemoryFormat::A8,
            &glib::Bytes::from_owned(pixels),
            size,
        )
        .upcast::<gdk::Texture>();
        if self.masks.len() >= 8 {
            self.masks.pop_front();
        }
        self.masks.push_back(((name, frame), texture.clone()));
        Some(texture)
    }

    fn mask(
        &mut self,
        snapshot: &gtk::Snapshot,
        pass: &Pass,
        name: &'static str,
        frame: u32,
    ) -> bool {
        let Some(texture) = self.texture(name, frame) else {
            return false;
        };
        snapshot.push_mask(gsk::MaskMode::Alpha);
        snapshot.save();
        snapshot.translate(&point(pass.center));
        snapshot.rotate(pass.angle.to_degrees());
        snapshot.scale(pass.scale * pass.mirror, pass.scale);
        let middle = self.size as f32 / 2. + if name == "light" { 0.5 } else { 0. };
        snapshot.append_texture(
            &texture,
            &rect(-middle, -middle, self.size as f32, self.size as f32),
        );
        snapshot.restore();
        snapshot.pop();
        true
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

fn point((x, y): (f32, f32)) -> graphene::Point {
    graphene::Point::new(x, y)
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> graphene::Rect {
    graphene::Rect::new(x, y, width, height)
}

fn color([red, green, blue]: [f32; 3], alpha: f32) -> gdk::RGBA {
    gdk::RGBA::new(red, green, blue, alpha)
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

fn gradient(
    snapshot: &gtk::Snapshot,
    position: (f32, f32),
    radius: f32,
    y_scale: f32,
    stops: [gsk::ColorStop; 3],
) {
    let (x, y) = position;
    let ry = radius * y_scale;
    snapshot.append_radial_gradient(
        &rect(x - radius, y - ry, radius * 2., ry * 2.),
        &point(position),
        radius,
        ry,
        0.,
        1.,
        &stops,
    );
}

fn painting(snapshot: &gtk::Snapshot, picture: &Picture, (width, height): (f32, f32)) {
    let tw = picture.texture.width() as f32;
    let th = picture.texture.height() as f32;
    let fit = (width / tw).max(height / th);
    let (w, h) = (tw * fit, th * fit);
    let bounds = rect((width - w) / 2., (height - h) / 2., w, h);
    snapshot.append_texture(&picture.texture, &bounds);
    snapshot.append_color(&color(BLACK, 0.2), &bounds);
}

impl Scene {
    fn picture(&mut self, number: u64) -> Option<Picture> {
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
        let picture = Picture::read(&path);
        if self.pictures.len() >= 3 {
            self.pictures.pop_front();
        }
        self.pictures.push_back((path, picture.clone()));
        picture
    }

    fn draw(&mut self, snapshot: &gtk::Snapshot, screen: Screen, width: i32, height: i32) {
        if width <= 0 || height <= 0 {
            return;
        }
        let now = Instant::now();
        if matches!(screen, Screen::Top) {
            self.last_top = Some(now);
        }
        let solo = matches!(screen, Screen::Single)
            || matches!(screen, Screen::Bottom)
                && self
                    .last_top
                    .is_some_and(|top| now.duration_since(top) > Duration::from_millis(400));
        let Some((left, top, w, h)) = screen.region(solo) else {
            return;
        };
        let bounds = rect(0., 0., width as f32, height as f32);
        snapshot.append_color(&color(BLACK, 1.), &bounds);
        if self.fields.is_none() {
            return;
        }
        let elapsed = now.duration_since(self.started).as_secs_f32() + LEAD;
        let number = (elapsed / INTERVAL) as u64;
        let canvas = if solo { SINGLE } else { CANVAS };
        let settled = self.arrivals[256] + 3.7;
        let settled_pass = ((elapsed - settled) / INTERVAL).floor();
        let y_scale = (width as f32 / w) / (height as f32 / h);

        snapshot.push_clip(&bounds);
        snapshot.save();
        snapshot.scale(width as f32 / w, height as f32 / h);
        snapshot.translate(&point((-left, -top)));
        if settled_pass >= 0.
            && let Some(picture) = self.picture(settled_pass as u64)
        {
            painting(snapshot, &picture, canvas);
        }
        for index in number.saturating_sub(1)..=number {
            let pass = Pass::new(self.seed, index, solo, elapsed - index as f32 * INTERVAL);
            let picture = self.picture(index);
            let fields = self.fields.as_mut().expect("loading fields were opened");
            let frame = (pass.elapsed * 1000. / FRAME_MS).round() as u32;
            if pass.elapsed < settled
                && let Some(picture) = picture.as_ref()
                && fields.mask(snapshot, &pass, "light", frame)
            {
                painting(snapshot, picture, canvas);
                snapshot.pop();
            }
            let tint = picture.map_or(BLUE, |picture| picture.tint);
            sparks(
                snapshot,
                fields,
                &self.arrivals,
                &pass,
                tint,
                y_scale,
                canvas,
            );
        }
        snapshot.restore();
        snapshot.pop();
    }
}

fn sparks(
    snapshot: &gtk::Snapshot,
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
        let frame = (pass.elapsed * 1000. / FRAME_MS).round() as u32;
        if fields.mask(snapshot, pass, "tail", frame) {
            snapshot.append_color(&color(tint, 0.5), &rect(0., 0., width, height));
            snapshot.pop();
        }
    }
    if pass.elapsed <= journey {
        let fraction = along(arrivals, pass.elapsed);
        let position = fields.position(pass, fraction);
        let radius = (210. + 280. * fraction) * scale;
        let glow = tint.map(|channel| 0.35 * channel + 0.3);
        gradient(
            snapshot,
            position,
            radius,
            y_scale,
            [
                gsk::ColorStop::new(0., color(glow, 1.)),
                gsk::ColorStop::new(0.25, color(glow, 0.47)),
                gsk::ColorStop::new(1., color(glow, 0.)),
            ],
        );
        gradient(
            snapshot,
            position,
            radius * 0.16,
            y_scale,
            [
                gsk::ColorStop::new(0., color(WHITE, 0.92)),
                gsk::ColorStop::new(0.4, color(WHITE, 0.43)),
                gsk::ColorStop::new(1., color(WHITE, 0.)),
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
        gradient(
            snapshot,
            (x + cos * travel, y + sin * travel),
            (25. * strength + 3.) * 2.5 * scale,
            y_scale,
            [
                gsk::ColorStop::new(0., color(WHITE, 0.6 * strength)),
                gsk::ColorStop::new(0.35, color(tint, 0.3 * strength)),
                gsk::ColorStop::new(1., color(tint, 0.)),
            ],
        );
    }
}

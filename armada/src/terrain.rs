//! Local CASC terrain for the dashboard and Map room.
//!
//! Share one [TerrainWorker] per game install. Build a [MapRequest] from the
//! live map and canvas dimensions, then submit it to its [MapView].
//! Submit `None` when the view closes or loses the player's position.
//! Poll [TerrainWorker::take_frame] on the UI thread. Keep the last image
//! during movement and clear it when the world or map changes, or when a
//! completed request returns no terrain. Use the frame's projection for both
//! the image and overlays. A minimap frame includes terrain beyond its viewport
//! where the terrain limits allow it.
//!
//! Use [RgbaImage::handle] to draw the image with Iced. The worker handles all
//! game reads, decoding, and scaling.

mod interior;
mod loose;
mod render;

use render::Terrain;

use crate::art::{HarvestControl, casc, live_cache, pixels};
use gdk_pixbuf::{InterpType, Pixbuf};
use iced::widget::image::Handle;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const MAP_DB2: u32 = 1349477;
const ROOM_YARDS: f64 = 400.0;
const ROOM_MAX_PX: f64 = 720.0;
const MINIMAP_MAX_PX: f64 = 1600.0;
const MAX_ICON_QUEUE: usize = 32;
const MAX_ICON_IDS: usize = 512;
const RETRY: Duration = Duration::from_secs(15);
const SESSION_TIMEOUT: Duration = Duration::from_secs(30);
const SESSION_IDLE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq)]
struct WorldPoint {
    continent: u32,
    north: f64,
    west: f64,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
struct MapRect(u32, f64, f64, f64, f64);

impl MapRect {
    fn from_map(place: &Value) -> Option<Self> {
        let rect = &place["rect"];
        let result = Self(
            id(&rect["c"])?,
            rect["t"].as_f64()?,
            rect["b"].as_f64()?,
            rect["l"].as_f64()?,
            rect["r"].as_f64()?,
        );
        result.valid().then_some(result)
    }

    fn valid(self) -> bool {
        let Self(_, top, bottom, left, right) = self;
        [top, bottom, left, right].into_iter().all(f64::is_finite)
            && top - bottom > 1.0
            && left - right > 1.0
    }

    fn project(self, x: f64, y: f64) -> Option<WorldPoint> {
        let Self(continent, top, bottom, left, right) = self;
        (unit(x) && unit(y)).then_some(WorldPoint {
            continent,
            north: top - y * (top - bottom),
            west: left - x * (left - right),
        })
    }
}

pub(crate) fn map_dimensions(place: &Value) -> Option<(f64, f64)> {
    let MapRect(_, top, bottom, left, right) = MapRect::from_map(place)?;
    Some((left - right, top - bottom))
}

#[derive(Deserialize)]
struct Recipe {
    rects: HashMap<u32, MapRect>,
    #[serde(default)]
    assign: HashMap<u32, serde::de::IgnoredAny>,
}

static RECTS: LazyLock<Result<HashMap<u32, MapRect>, String>> = LazyLock::new(|| {
    let Recipe { mut rects, assign } = serde_json::from_str(include_str!("../maps/worldmap.json"))
        .map_err(|err| format!("Read world map rectangles: {err}"))?;
    rects.retain(|id, _| !assign.contains_key(id));
    if rects.values().any(|rect| !rect.valid()) {
        return Err("Invalid world map rectangle".into());
    }
    Ok(rects)
});

fn unit(value: f64) -> bool {
    (0.0..=1.0).contains(&value)
}

fn id(value: &Value) -> Option<u32> {
    let value = value.as_f64()?;
    (value.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&value)).then_some(value as u32)
}

fn round(value: f64, digits: f64) -> f64 {
    (value * digits).round() / digits
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "u16")]
pub(crate) struct MinimapZoom(u16);

impl MinimapZoom {
    pub(crate) const OVERVIEW: Self = Self(600);
    pub(crate) const OUTDOORS: Self = Self(120);
    pub(crate) const INDOORS: Self = Self(60);
    const STEPS: [u16; 12] = [20, 30, 40, 60, 80, 120, 160, 250, 400, 600, 1000, 1600];

    pub(crate) fn yards(self) -> u16 {
        self.0
    }

    pub(crate) fn step(self, offset: isize) -> Option<Self> {
        let index = Self::STEPS.binary_search(&self.0).ok()?;
        Self::STEPS
            .get(index.checked_add_signed(offset)?)
            .copied()
            .map(Self)
    }
}

impl TryFrom<u16> for MinimapZoom {
    type Error = &'static str;

    fn try_from(yards: u16) -> Result<Self, Self::Error> {
        if Self::STEPS.contains(&yards) {
            Ok(Self(yards))
        } else {
            Err("Unknown minimap range")
        }
    }
}

fn minimap_width(zoom: MinimapZoom, rect: Option<MapRect>) -> f64 {
    let yards = f64::from(zoom.yards());
    rect.map_or(yards, |MapRect(_, _, _, left, right)| {
        let zone_width = left - right;
        // Android clamps compact mode to between 1/160 and all of the zone.
        yards.clamp(zone_width / 160.0, zone_width)
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Framing {
    Minimap(MinimapZoom),
    Room { zoom: f64, offset: (f64, f64) },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MapRequest {
    map_id: Option<u32>,
    position: Option<(f64, f64)>,
    world: Option<WorldPoint>,
    rect: Option<MapRect>,
    width: i32,
    height: i32,
    framing: Framing,
    indoors: bool,
}

impl MapRequest {
    pub(crate) fn map_id(self) -> Option<u32> {
        self.map_id
    }

    pub(crate) fn minimap(
        place: &Value,
        width: i32,
        height: i32,
        zoom: MinimapZoom,
    ) -> Option<Self> {
        Self::from_map(place, width, height, Framing::Minimap(zoom))
    }

    /// The offset moves the image right and down by a fraction of the viewport.
    pub(crate) fn room(
        place: &Value,
        width: i32,
        height: i32,
        zoom: f64,
        offset: (f64, f64),
    ) -> Option<Self> {
        Self::from_map(place, width, height, Framing::Room { zoom, offset })
    }

    fn from_map(place: &Value, width: i32, height: i32, framing: Framing) -> Option<Self> {
        if width < 2 || height < 2 || place["ok"].as_bool() == Some(false) {
            return None;
        }
        let world = match (
            id(&place["cont"]),
            place["wx"].as_f64(),
            place["wy"].as_f64(),
        ) {
            (Some(continent), Some(north), Some(west)) => Some(WorldPoint {
                continent,
                north: round(north, 10.0),
                west: round(west, 10.0),
            }),
            _ => None,
        };
        let position = place["x"]
            .as_f64()
            .zip(place["y"].as_f64())
            .filter(|&(x, y)| unit(x) && unit(y))
            .map(|(x, y)| (round(x, 100_000.0), round(y, 100_000.0)));
        let map_id = id(&place["mapID"]);
        if world.is_none() && (map_id.is_none() || position.is_none()) {
            return None;
        }
        let max_px = match framing {
            Framing::Minimap(_) => MINIMAP_MAX_PX,
            Framing::Room { .. } => ROOM_MAX_PX,
        };
        let factor = (max_px / f64::from(width.max(height))).min(1.0);
        Some(Self {
            map_id,
            position,
            world,
            rect: MapRect::from_map(place),
            width: ((f64::from(width) * factor) as i32).max(2),
            height: ((f64::from(height) * factor) as i32).max(2),
            framing,
            indoors: place["indoors"] == true,
        })
    }

    pub(crate) fn projection(self) -> Result<Option<MapProjection>, String> {
        let rect = self.rect.or_else(|| {
            let recipe = RECTS.as_ref().ok()?;
            recipe.get(&self.map_id?).copied()
        });
        if self.world.is_none() && self.rect.is_none() {
            RECTS.as_ref().map_err(Clone::clone)?;
        }
        let Some(player) = self.world.or_else(|| {
            let (x, y) = self.position?;
            rect?.project(x, y)
        }) else {
            return Ok(None);
        };
        let (width, offset) = match self.framing {
            Framing::Room { zoom, offset } => (ROOM_YARDS / zoom, offset),
            Framing::Minimap(zoom) => (minimap_width(zoom, rect), (0.0, 0.0)),
        };
        if !offset.0.is_finite() || !offset.1.is_finite() {
            return Err("Invalid terrain pan".into());
        }
        let height = width * f64::from(self.height) / f64::from(self.width);
        let center = WorldPoint {
            west: player.west + offset.0 * width,
            north: player.north + offset.1 * height,
            ..player
        };
        Ok(Some(MapProjection {
            center,
            player,
            rect,
            width,
            height,
        }))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct MapProjection {
    center: WorldPoint,
    player: WorldPoint,
    rect: Option<MapRect>,
    width: f64,
    height: f64,
}

#[derive(Clone, Copy)]
pub(crate) struct MinimapLayout {
    pub header: f32,
    pub range: f64,
    pub bottom: f32,
}

impl MinimapLayout {
    pub fn coverage(self, viewport: iced::Size) -> iced::Size {
        // The raster is centered on the player, even when only the bottom extends under the UI.
        iced::Size::new(viewport.width, viewport.height + 2. * self.bottom)
    }
}

impl MapProjection {
    pub(crate) fn width(self) -> f64 {
        self.width
    }

    pub(crate) fn fit_minimap(
        self,
        viewport: iced::Size,
        layout: MinimapLayout,
    ) -> (Self, iced::Size) {
        let width = f64::from(viewport.width);
        let height = f64::from(viewport.height);
        let coverage = layout.coverage(viewport);
        let pixels_per_yard =
            (width / layout.range.min(self.width)).max(f64::from(coverage.height) / self.height);
        let visible = Self {
            width: width / pixels_per_yard,
            height: height / pixels_per_yard,
            ..self
        };
        let raster = iced::Size::new(
            (self.width * pixels_per_yard) as f32,
            (self.height * pixels_per_yard) as f32,
        );
        (visible, raster)
    }

    pub(crate) fn with_width(self, width: f64) -> Self {
        let scale = width / self.width;
        Self {
            width,
            height: self.height * scale,
            center: WorldPoint {
                west: self.player.west + (self.center.west - self.player.west) * scale,
                north: self.player.north + (self.center.north - self.player.north) * scale,
                ..self.center
            },
            ..self
        }
    }

    pub(crate) fn player(self) -> (f64, f64) {
        self.project(self.player)
    }

    pub(crate) fn marker(self, x: f64, y: f64) -> Option<(f64, f64)> {
        let point = self.rect?.project(x, y)?;
        (point.continent == self.center.continent).then(|| self.project(point))
    }

    pub(crate) fn world_marker(self, continent: i64, north: f64, west: f64) -> Option<(f64, f64)> {
        let continent = u32::try_from(continent).ok()?;
        (continent == self.center.continent).then(|| {
            self.project(WorldPoint {
                continent,
                north,
                west,
            })
        })
    }

    pub(crate) fn scale(self, yards: f64) -> (f64, f64) {
        (yards / self.width, yards / self.height)
    }

    pub(crate) fn grid_origin(self, interval: f64) -> (f64, f64) {
        // The north and west coordinates decrease as screen x and y increase.
        (
            (self.center.west + self.width / 2.0).rem_euclid(interval) / self.width,
            (self.center.north + self.height / 2.0).rem_euclid(interval) / self.height,
        )
    }

    fn project(self, point: WorldPoint) -> (f64, f64) {
        (
            0.5 + (self.center.west - point.west) / self.width,
            0.5 + (self.center.north - point.north) / self.height,
        )
    }
}

#[derive(Clone)]
pub(crate) struct RgbaImage {
    handle: Handle,
}

impl RgbaImage {
    fn from_skia(image: tiny_skia::Pixmap) -> Self {
        let rgba: Vec<_> = image
            .pixels()
            .iter()
            .map(|p| {
                let p = p.demultiply();
                [p.red(), p.green(), p.blue(), p.alpha()]
            })
            .collect();
        Self {
            handle: Handle::from_rgba(image.width(), image.height(), rgba.into_flattened()),
        }
    }

    fn from_pixbuf(image: Pixbuf) -> Self {
        let width = image.width();
        let height = image.height();
        let stride = image.rowstride() as usize;
        let row_len = width as usize * 4;
        let bytes = image.read_pixel_bytes();
        let mut rgba = Vec::with_capacity(row_len * height as usize);
        for row in bytes.chunks(stride).take(height as usize) {
            rgba.extend_from_slice(&row[..row_len]);
        }
        Self {
            handle: Handle::from_rgba(width as u32, height as u32, rgba),
        }
    }

    pub(crate) fn handle(&self) -> Handle {
        self.handle.clone()
    }
}

pub(crate) struct MapFrame {
    pub(crate) image: RgbaImage,
    pub(crate) map_id: Option<u32>,
    pub(crate) projection: MapProjection,
    pub(crate) interior: Option<interior::FloorId>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MapView {
    Dashboard,
    Room,
}

type FrameResult = Result<Option<MapFrame>, String>;

#[derive(Default)]
struct MapSlot {
    request: Option<MapRequest>,
    generation: u64,
    interior_epoch: u64,
    result: Option<FrameResult>,
    retry_at: Option<Instant>,
}

#[derive(Default)]
struct Queue {
    maps: [MapSlot; 2],
    pending_maps: VecDeque<MapView>,
    pending_icons: VecDeque<u32>,
    icon_ids: HashSet<u32>,
    icons: VecDeque<(u32, Option<RgbaImage>)>,
    interior_map: Option<(Option<u32>, Option<u32>)>,
    interior_epoch: u64,
}

enum Job {
    Map(MapView, u64, u64, MapRequest),
    Icon(u32),
}

impl Queue {
    fn pop(&mut self) -> Option<Job> {
        if let Some(view) = self.pending_maps.pop_front() {
            let slot = &self.maps[view as usize];
            return slot
                .request
                .map(|request| Job::Map(view, slot.generation, slot.interior_epoch, request));
        }
        self.pending_icons.pop_front().map(Job::Icon)
    }
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    ready: Condvar,
    cancelled: AtomicBool,
}

pub(crate) struct TerrainWorker {
    shared: Arc<Shared>,
}

impl TerrainWorker {
    pub(crate) fn start(game_root: &Path, assets: &Path) -> io::Result<Self> {
        let helper = assets.join("harvest/respec-casc-read");
        let root = game_root.to_path_buf();
        let shared = Arc::new(Shared::default());
        let thread_state = shared.clone();
        thread::Builder::new()
            .name("respec-terrain".into())
            .spawn(move || {
                run(
                    &thread_state,
                    &helper,
                    &root,
                    crate::art::cache_root().as_deref(),
                )
            })?;
        Ok(Self { shared })
    }

    pub(crate) fn observe_map(&self, place: &Value) {
        let interior = (place["indoors"] == true && place["ok"] != false)
            .then(|| (id(&place["mapID"]), id(&place["cont"])));
        let mut queue = self.shared.queue.lock().unwrap();
        if queue.interior_map != interior {
            queue.interior_map = interior;
            queue.interior_epoch = queue.interior_epoch.wrapping_add(1);
        }
    }

    /// Replace the pending request for this view. Repeated requests avoid duplicate renders.
    pub(crate) fn request_frame(&self, view: MapView, request: Option<MapRequest>) {
        let mut queue = self.shared.queue.lock().unwrap();
        let epoch = queue.interior_epoch;
        let slot = &mut queue.maps[view as usize];
        if slot.request == request
            && (slot.interior_epoch == epoch || !request.is_some_and(|request| request.indoors))
            && slot.retry_at.is_none_or(|time| Instant::now() < time)
        {
            return;
        }
        slot.request = request;
        slot.interior_epoch = epoch;
        slot.generation = slot.generation.wrapping_add(1);
        slot.result = None;
        slot.retry_at = None;
        queue
            .pending_maps
            .retain(|&pending| pending as usize != view as usize);
        if request.is_some() {
            queue.pending_maps.push_back(view);
            self.shared.ready.notify_one();
        }
    }

    /// Take the latest completion. `Some(Ok(None))` means no visible art.
    pub(crate) fn take_frame(&self, view: MapView) -> Option<FrameResult> {
        self.shared.queue.lock().unwrap().maps[view as usize]
            .result
            .take()
    }

    /// Returns true when the worker has accepted this icon or already has it in flight.
    pub(crate) fn request_icon(&self, fid: u32) -> bool {
        let mut queue = self.shared.queue.lock().unwrap();
        if queue.icon_ids.contains(&fid) {
            return true;
        }
        if fid == 0
            || queue.pending_icons.len() >= MAX_ICON_QUEUE
            || queue.icon_ids.len() >= MAX_ICON_IDS
        {
            return false;
        }
        queue.icon_ids.insert(fid);
        queue.pending_icons.push_back(fid);
        self.shared.ready.notify_one();
        true
    }

    /// Drain icon completions from one consumer. A missing icon has no image.
    pub(crate) fn take_icon(&self) -> Option<(u32, Option<RgbaImage>)> {
        let mut queue = self.shared.queue.lock().unwrap();
        let icon = queue.icons.pop_front()?;
        queue.icon_ids.remove(&icon.0);
        Some(icon)
    }
}

impl Drop for TerrainWorker {
    fn drop(&mut self) {
        let _queue = self.shared.queue.lock().unwrap();
        self.shared.cancelled.store(true, Ordering::Relaxed);
        self.shared.ready.notify_one();
    }
}

impl Shared {
    fn next_job(&self, idle: Option<Duration>) -> Option<Job> {
        let pending = |queue: &mut Queue| {
            !self.cancelled.load(Ordering::Relaxed)
                && queue.pending_maps.is_empty()
                && queue.pending_icons.is_empty()
        };
        let queue = self.queue.lock().unwrap();
        let mut queue = match idle {
            Some(idle) => {
                self.ready
                    .wait_timeout_while(queue, idle, pending)
                    .unwrap()
                    .0
            }
            None => self.ready.wait_while(queue, pending).unwrap(),
        };
        if self.cancelled.load(Ordering::Relaxed) {
            return None;
        }
        queue.pop()
    }
}

fn run(shared: &Shared, helper: &Path, root: &Path, cache_root: Option<&Path>) {
    let loose_cache = cache_root.map(|dir| dir.join("map-objects"));
    let cache = loose_cache.as_deref();
    let mut live = cache_root.and_then(|dir| live_cache::Cache::open(dir, root));
    let mut build = None;
    let mut terrain = Terrain::default();
    let mut interior_epoch = 0;
    let mut open_error: Option<(Instant, String)> = None;
    let mut attempted = HashSet::new();
    while let Some(mut job) = shared.next_job(None) {
        let control = HarvestControl {
            deadline: Instant::now() + SESSION_TIMEOUT,
            cancelled: &shared.cancelled,
        };
        let mut reader = None;
        loop {
            let current = live_cache::Build::read(root);
            if build != current {
                build = current;
                reader = None;
                open_error = None;
                attempted.clear();
                terrain = Terrain::default();
            }
            let mut read = |fid| {
                control.check()?;
                if let Some(data) = live
                    .as_ref()
                    .zip(build.as_ref())
                    .and_then(|(cache, build)| cache.read(build, fid))
                {
                    return Ok(Some(data));
                }
                if reader.is_none() {
                    if let Some((retry_at, err)) = &open_error
                        && Instant::now() < *retry_at
                    {
                        return Err(err.clone());
                    }
                    match casc::Reader::open(helper, root, cache, &control) {
                        Ok(new) => {
                            reader = Some(new);
                            open_error = None;
                        }
                        Err(err) => {
                            open_error = Some((Instant::now() + RETRY, err.clone()));
                            return Err(err);
                        }
                    }
                }
                let mut result = reader.as_mut().unwrap().read(fid);
                if let (Ok(Err(missing)), Some(cache)) = (&result, cache)
                    && let Some((_, key)) = loose::object_path(missing)
                    && attempted.len() < 12
                    && attempted.insert(key.to_owned())
                    && crate::installer::cache_map_object(root, cache, key, &shared.cancelled)
                {
                    result = reader.as_mut().unwrap().read(fid);
                }
                match result {
                    Ok(Ok(blob)) => {
                        if let Some((cache, build)) = live.as_mut().zip(build.as_ref())
                            && live_cache::Build::read(root).as_ref() == Some(build)
                        {
                            let _ = cache.store(build, fid, &blob.data);
                        }
                        Ok(Some(blob.data))
                    }
                    Ok(Err(missing)) if fid == MAP_DB2 => loose::map_sections(cache, &missing)
                        .map(Some)
                        .map_err(|err| format!("Read Map.db2: {missing}. {err}")),
                    Ok(Err(_)) => Ok(None),
                    Err(err) => {
                        reader = None;
                        Err(err)
                    }
                }
            };
            match job {
                Job::Map(view, generation, epoch, request) => {
                    if interior_epoch != epoch {
                        terrain.reset_interior();
                        interior_epoch = epoch;
                    }
                    let result = terrain.render(request, &mut read);
                    let mut queue = shared.queue.lock().unwrap();
                    let current_interior = queue.interior_epoch == epoch;
                    let slot = &mut queue.maps[view as usize];
                    if slot.generation == generation && (!request.indoors || current_interior) {
                        if !matches!(&result, Ok(Some(_))) {
                            slot.retry_at = Some(Instant::now() + RETRY);
                        }
                        slot.result = Some(result);
                    }
                }
                Job::Icon(fid) => {
                    let icon = read(fid).ok().flatten().and_then(|data| {
                        pixels::blp(&data)
                            .ok()?
                            .scale_simple(48, 48, InterpType::Bilinear)
                            .map(RgbaImage::from_pixbuf)
                    });
                    shared.queue.lock().unwrap().icons.push_back((fid, icon));
                }
            }
            let remaining = control.deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let Some(next) = shared.next_job(Some(remaining.min(SESSION_IDLE))) else {
                break;
            };
            job = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    const ICON: u32 = 42;

    #[test]
    fn minimap_resize_keeps_markers_on_an_undistorted_raster() {
        let place = serde_json::json!({
            "mapID":27,"x":0.5,"y":0.5,
            "rect":{"c":0,"t":1000,"b":-1000,"l":1000,"r":-1000}
        });
        let frame = MapRequest::minimap(&place, 360, 360, MinimapZoom::OVERVIEW)
            .unwrap()
            .projection()
            .unwrap()
            .unwrap();
        for (size, bottom) in [
            (iced::Size::new(712., 232.), 0.),
            (iced::Size::new(360., 480.), 0.),
            (iced::Size::new(712., 232.), 64.),
            (iced::Size::new(360., 360.), 60.),
        ] {
            let (view, raster) = frame.fit_minimap(
                size,
                MinimapLayout {
                    header: 0.,
                    range: 600.,
                    bottom,
                },
            );
            assert_eq!(raster.width, raster.height);
            assert!(raster.width >= size.width && raster.height >= size.height + 2. * bottom);
            let (x, y) = view.marker(0.55, 0.55).unwrap();
            let offset = f64::from(raster.width) / 6.;
            assert!(((x - 0.5) * f64::from(size.width) - offset).abs() < 0.001);
            assert!(((y - 0.5) * f64::from(size.height) - offset).abs() < 0.001);
        }
    }

    struct IconFixture {
        root: tempfile::TempDir,
        game: PathBuf,
        helper: PathBuf,
    }

    impl IconFixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let game = root.path().join("game");
            let helper = root.path().join("respec-casc-read");
            fs::create_dir(&game).unwrap();
            fs::write(game.join(".build.info"), b"build one").unwrap();
            fs::write(
                &helper,
                b"#!/bin/sh\nprintf 'ready\\n'\nwhile IFS= read -r fid; do cat \"$1/response\"; done\n",
            )
            .unwrap();
            fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
            Self { root, game, helper }
        }

        fn offer_icon(&self, [r, g, b, a]: [u8; 4]) {
            let mut blp = vec![0; 152];
            blp[..9].copy_from_slice(b"BLP2\x01\0\0\0\x03");
            for (offset, value) in [(12, 1u32), (16, 1), (20, 148), (84, 4)] {
                blp[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            }
            blp[148..].copy_from_slice(&[b, g, r, a]);
            let mut response = format!("ok {} {:x}\n", blp.len(), md5::compute(&blp)).into_bytes();
            response.extend(blp);
            fs::write(self.game.join("response"), response).unwrap();
        }

        fn worker_icon(&self, helper: &Path, fid: u32) -> Option<[u8; 4]> {
            thread::scope(|scope| {
                let worker = TerrainWorker {
                    shared: Arc::new(Shared::default()),
                };
                let shared = worker.shared.clone();
                scope.spawn(move || run(&shared, helper, &self.game, Some(self.root.path())));
                worker.request_icon(fid);
                let deadline = Instant::now() + Duration::from_secs(5);
                loop {
                    if let Some((id, image)) = worker.take_icon() {
                        assert_eq!(id, fid);
                        let Handle::Rgba { pixels, .. } = image?.handle() else {
                            panic!("expected a decoded icon");
                        };
                        return Some(pixels[..4].try_into().unwrap());
                    }
                    assert!(Instant::now() < deadline, "icon worker did not finish");
                    thread::sleep(Duration::from_millis(5));
                }
            })
        }
    }

    #[test]
    fn off_page_inventory_icons_load_even_when_the_queue_fills() {
        let worker = TerrainWorker {
            shared: Arc::new(Shared::default()),
        };
        let icons = crate::companion::icons::LiveIcons::new(true);
        let ids = 1..241u32;
        icons.inventory(ids.clone().collect(), |id| {
            icons.get(id);
        });
        for _ in 0..=ids.len().div_ceil(MAX_ICON_QUEUE) {
            icons.poll(&worker);
            let mut queue = worker.shared.queue.lock().unwrap();
            if queue.pending_icons.is_empty() {
                break;
            }
            while let Some(Job::Icon(id)) = queue.pop() {
                let image = RgbaImage {
                    handle: Handle::from_rgba(1, 1, vec![0; 4]),
                };
                queue.icons.push_back((id, Some(image)));
            }
        }
        for id in ids {
            assert!(icons.get(id).is_some(), "icon {id} was never loaded");
        }
    }

    #[test]
    fn cached_icon_survives_worker_restart_and_tracks_build_and_file_id() {
        let fixture = IconFixture::new();
        let absent_helper = fixture.root.path().join("absent");
        let previous = [12, 34, 56, 255];
        fixture.offer_icon(previous);
        assert_eq!(fixture.worker_icon(&fixture.helper, ICON), Some(previous));
        assert_eq!(fixture.worker_icon(&absent_helper, ICON), Some(previous));
        assert_eq!(fixture.worker_icon(&absent_helper, ICON + 1), None);

        fs::write(fixture.game.join(".build.info"), b"build two").unwrap();
        assert_eq!(fixture.worker_icon(&absent_helper, ICON), None);
        let updated = [65, 43, 21, 255];
        fixture.offer_icon(updated);
        assert_eq!(fixture.worker_icon(&fixture.helper, ICON), Some(updated));
        assert_eq!(fixture.worker_icon(&absent_helper, ICON), Some(updated));
    }

    #[test]
    fn missing_icon_can_be_loaded_on_the_next_worker() {
        let fixture = IconFixture::new();
        fs::write(
            fixture.game.join("response"),
            b"error missing fixture icon\n",
        )
        .unwrap();
        assert_eq!(fixture.worker_icon(&fixture.helper, ICON), None);
        let icon = [12, 34, 56, 255];
        fixture.offer_icon(icon);
        assert_eq!(fixture.worker_icon(&fixture.helper, ICON), Some(icon));
    }
}

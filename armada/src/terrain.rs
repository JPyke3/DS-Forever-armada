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

mod game;
mod interiors;
mod loose;
mod render;

use game::GameFiles;
use render::Terrain;

use crate::art::{HarvestControl, pixels};
use gdk_pixbuf::{InterpType, Pixbuf};
use iced::widget::image::Handle;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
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

#[derive(Clone, Copy)]
struct RoomExtent {
    north: (f64, f64),
    west: (f64, f64),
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
    on_taxi: bool,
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
            on_taxi: place["onTaxi"] == true || place["onTaxi"].as_f64() == Some(1.0),
        })
    }

    pub(crate) fn projection(self) -> Result<Option<MapProjection>, String> {
        self.projection_for(None)
    }

    fn projection_for(self, interior: Option<RoomExtent>) -> Result<Option<MapProjection>, String> {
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
        let aspect = f64::from(self.height) / f64::from(self.width);
        let (width, offset, anchor) = match self.framing {
            Framing::Room { zoom, offset } => {
                let (span, anchor) = interior.map_or((ROOM_YARDS, player), |extent| {
                    let span = (extent.west.1 - extent.west.0)
                        .max((extent.north.1 - extent.north.0) / aspect);
                    let anchor = WorldPoint {
                        north: (extent.north.0 + extent.north.1) / 2.0,
                        west: (extent.west.0 + extent.west.1) / 2.0,
                        ..player
                    };
                    ((span * 1.25).max(45.0), anchor)
                });
                (span / zoom, offset, anchor)
            }
            Framing::Minimap(zoom) => {
                let width = if interior.is_some() {
                    f64::from(zoom.yards())
                } else {
                    minimap_width(zoom, rect)
                };
                (width, (0.0, 0.0), player)
            }
        };
        if !offset.0.is_finite() || !offset.1.is_finite() {
            return Err("Invalid terrain pan".into());
        }
        let height = width * aspect;
        let center = WorldPoint {
            west: anchor.west + offset.0 * width,
            north: anchor.north + offset.1 * height,
            ..anchor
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

impl MapProjection {
    pub(crate) fn width(self) -> f64 {
        self.width
    }

    pub(crate) fn with_width(self, width: f64) -> Self {
        Self {
            width,
            height: self.height * (width / self.width),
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
    pub(crate) interior: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MapView {
    Dashboard,
    Room,
}

type FrameResult = Result<Option<MapFrame>, String>;

#[derive(Clone, PartialEq)]
struct FrameRequest {
    map: MapRequest,
    interior: Option<interiors::Scene>,
}

#[derive(Default)]
struct MapSlot {
    request: Option<FrameRequest>,
    generation: u64,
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
}

enum Job {
    Map(MapView, u64, FrameRequest),
    Icon(u32),
}

impl Queue {
    fn pop(&mut self) -> Option<Job> {
        if let Some(view) = self.pending_maps.pop_front() {
            let slot = &self.maps[view as usize];
            return slot
                .request
                .clone()
                .map(|request| Job::Map(view, slot.generation, request));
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
    interiors: Option<interiors::Worker>,
}

impl TerrainWorker {
    pub(crate) fn start(game_root: &Path, assets: &Path) -> io::Result<Self> {
        Self::start_with_cache(game_root, assets, crate::art::cache_root())
    }

    fn start_with_cache(
        game_root: &Path,
        assets: &Path,
        cache_root: Option<PathBuf>,
    ) -> io::Result<Self> {
        let helper = assets.join("harvest/dsf-casc-read");
        let root = game_root.to_path_buf();
        let interiors = interiors::Worker::start(
            assets.join("harvest/dsf-interiors"),
            helper.clone(),
            root.clone(),
            cache_root.clone(),
        );
        let shared = Arc::new(Shared::default());
        let thread_state = shared.clone();
        thread::Builder::new()
            .name("armada-terrain".into())
            .spawn(move || run(&thread_state, &helper, &root, cache_root.as_deref()))?;
        Ok(Self { shared, interiors })
    }

    pub(crate) fn update_interior_position(&self, place: &Value) {
        self.observe_interior_position(place, Instant::now());
    }

    pub(crate) fn observe_interior_position(&self, place: &Value, at: Instant) {
        if let Some(worker) = &self.interiors {
            worker.update(place, at);
        }
    }

    pub(crate) fn interior_active(&self) -> bool {
        self.interiors
            .as_ref()
            .is_some_and(interiors::Worker::active)
    }

    pub(crate) fn interior_id(&self, request: MapRequest) -> Option<u64> {
        self.interiors
            .as_ref()?
            .scene(request)
            .map(|scene| scene.id)
    }

    /// Replace the pending request for this view. Repeated requests avoid duplicate renders.
    pub(crate) fn request_frame(&self, view: MapView, request: Option<MapRequest>) {
        let request = request.map(|map| FrameRequest {
            map,
            interior: self.interiors.as_ref().and_then(|worker| worker.scene(map)),
        });
        let pending = request.is_some();
        let mut queue = self.shared.queue.lock().unwrap();
        let slot = &mut queue.maps[view as usize];
        if slot.request == request && slot.retry_at.is_none_or(|time| Instant::now() < time) {
            return;
        }
        slot.request = request;
        slot.generation = slot.generation.wrapping_add(1);
        slot.result = None;
        slot.retry_at = None;
        queue
            .pending_maps
            .retain(|&pending| pending as usize != view as usize);
        if pending {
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

    /// Queue an icon for the shared worker. A full queue can accept a later request.
    pub(crate) fn request_icon(&self, fid: u32) {
        let mut queue = self.shared.queue.lock().unwrap();
        if fid != 0
            && queue.pending_icons.len() < MAX_ICON_QUEUE
            && queue.icon_ids.len() < MAX_ICON_IDS
            && queue.icon_ids.insert(fid)
        {
            queue.pending_icons.push_back(fid);
            self.shared.ready.notify_one();
        }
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
    let mut files = GameFiles::new(helper, root, cache_root);
    let mut terrain = Terrain::default();
    while let Some(mut job) = shared.next_job(None) {
        let control = HarvestControl {
            deadline: Instant::now() + SESSION_TIMEOUT,
            cancelled: &shared.cancelled,
        };
        let mut session = files.session(&control);
        loop {
            if session.refresh_build() {
                terrain = Terrain::default();
            }
            let mut read = |fid| session.read(fid);
            match job {
                Job::Map(view, generation, request) => {
                    let interior = request
                        .interior
                        .as_ref()
                        .and_then(|scene| scene.render(request.map).ok().flatten());
                    let use_terrain = interior.is_none();
                    let result = if let Some(frame) = interior {
                        Ok(Some(frame))
                    } else {
                        terrain.render(request.map, &mut read)
                    };
                    let mut queue = shared.queue.lock().unwrap();
                    let slot = &mut queue.maps[view as usize];
                    if slot.generation == generation {
                        if !matches!(&result, Ok(Some(_)))
                            || (use_terrain && request.interior.is_some())
                        {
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

    struct IconFixture {
        root: tempfile::TempDir,
        game: PathBuf,
        helper: PathBuf,
    }

    impl IconFixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let game = root.path().join("game");
            let helper = root.path().join("dsf-casc-read");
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
                    interiors: None,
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

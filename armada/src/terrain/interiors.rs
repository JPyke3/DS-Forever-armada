mod art;
mod draw;
mod model;
mod native;

use self::model::{Bounds, Floors, Model, Placement, Tracker};
use super::{FrameResult, MapRequest, MinimapZoom, RoomExtent, WorldPoint, game};
use crate::art::{HarvestControl, live_cache};
use serde::Deserialize;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const CELL: f64 = 32.0;
const RETRY: Duration = Duration::from_secs(20);
const RESCAN: Duration = Duration::from_secs(4);
const MAX_RESIDENT: usize = 96 << 20;
const MAX_NEARBY: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Scope {
    map: Option<u32>,
    continent: u32,
    city_only: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    scope: Scope,
    point: WorldPoint,
}

impl Pose {
    fn from_map(place: &Value) -> Option<Self> {
        let request = MapRequest::minimap(place, 2, 2, MinimapZoom::INDOORS)?;
        if request.on_taxi {
            return None;
        }
        let point = request.projection().ok().flatten()?.player;
        let city_only = if request.indoors {
            None
        } else {
            match (point.continent, request.map_id()) {
                (0, Some(1455)) => Some(7801267),
                (0, Some(1458)) => Some(7675285),
                _ => return None,
            }
        };
        Some(Self {
            point,
            scope: Scope {
                map: request.map_id(),
                continent: point.continent,
                city_only,
            },
        })
    }

    fn cell(self) -> (i32, i32) {
        (
            (self.point.north / CELL).floor() as i32,
            (self.point.west / CELL).floor() as i32,
        )
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
struct Candidate {
    key: String,
    fid: u32,
    dset: u16,
    #[serde(flatten)]
    placement: Placement,
    #[serde(rename = "box")]
    bounds: Bounds,
}

impl Candidate {
    fn valid(&self) -> bool {
        self.fid != 0
            && self.placement.valid()
            && self.bounds.valid()
            && (1..=80).contains(&self.key.len())
            && self
                .key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }

    fn distance(&self, point: WorldPoint) -> f64 {
        let (x, y) = self.placement.local(point);
        self.bounds.distance(x, y) * self.placement.scale
    }
}

#[derive(Clone)]
struct Located {
    candidate: Candidate,
    model: Arc<Model>,
}

impl Located {
    fn contact(&self, point: WorldPoint) -> bool {
        let placement = self.candidate.placement;
        let (x, y) = placement.local(point);
        self.candidate.bounds.distance(x, y) * placement.scale <= 1.0
            && self.model.grid.contact(x, y)
    }
}

#[derive(Clone)]
pub(super) struct Scene {
    pub id: u64,
    model: Arc<Model>,
    placement: Placement,
    bounds: Bounds,
    floors: Floors,
}

impl Scene {
    fn extent(&self) -> RoomExtent {
        let Bounds(x0, x1, y0, y1) = self.bounds;
        let center = self.placement.world((x0 + x1) / 2.0, (y0 + y1) / 2.0, 0);
        let (s, c) = self.placement.yaw.sin_cos();
        let dx = (x1 - x0) * self.placement.scale / 2.0;
        let dy = (y1 - y0) * self.placement.scale / 2.0;
        let n = c.abs() * dx + s.abs() * dy;
        let w = s.abs() * dx + c.abs() * dy;
        RoomExtent {
            north: (center.north - n, center.north + n),
            west: (center.west - w, center.west + w),
        }
    }

    pub(super) fn render(&self, request: MapRequest) -> FrameResult {
        draw::render(self, request)
    }
}

impl PartialEq for Scene {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.floors == other.floors
    }
}

#[derive(Default)]
struct Front {
    pose: Option<Pose>,
    active: Option<Located>,
    tracker: Tracker,
    id: u64,
}

impl Front {
    fn update(&mut self, pose: Option<Pose>, nearby: &[Located], now: Instant) {
        let next = pose.and_then(|p| {
            let same = self.pose.is_some_and(|old| old.scope == p.scope);
            let current = same.then_some(self.active.as_ref()).flatten();
            current
                .and_then(|active| {
                    nearby
                        .iter()
                        .find(|item| same_place(active, item) && item.contact(p.point))
                })
                .or_else(|| {
                    nearby
                        .iter()
                        .filter(|item| item.contact(p.point))
                        .min_by(|a, b| {
                            let area = |item: &Located| {
                                item.candidate.bounds.area()
                                    * item.candidate.placement.scale.powi(2)
                            };
                            area(a).total_cmp(&area(b))
                        })
                })
                .cloned()
        });
        let same = match (&self.active, &next) {
            (Some(a), Some(b)) => {
                same_place(a, b) && self.pose.map(|p| p.scope) == pose.map(|p| p.scope)
            }
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.tracker = Tracker::default();
            self.id = self.id.wrapping_add(1);
        }
        self.active = next;
        self.pose = pose;
        if let Some((item, pose)) = self.active.as_ref().zip(pose) {
            self.tracker.observe(
                &item.model.grid,
                item.candidate.placement.local(pose.point),
                now,
            );
        }
    }

    fn scene(&self, request: MapRequest) -> Option<Scene> {
        let item = self.active.as_ref()?;
        let pose = self.pose?;
        if request.on_taxi
            || request.indoors != pose.scope.city_only.is_none()
            || request.map_id() != pose.scope.map
            || request.projection().ok().flatten()?.player != pose.point
        {
            return None;
        }
        Some(Scene {
            id: self.id,
            model: Arc::clone(&item.model),
            placement: item.candidate.placement,
            bounds: item.candidate.bounds,
            floors: item.model.display(self.tracker.height()),
        })
    }
}

fn same_place(a: &Located, b: &Located) -> bool {
    a.candidate == b.candidate && Arc::ptr_eq(&a.model, &b.model)
}

#[derive(Default)]
struct State {
    pose: Option<Pose>,
    updated: u64,
    cancelled: Arc<AtomicBool>,
    closed: bool,
    nearby: Vec<Located>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

pub(super) struct Worker {
    shared: Arc<Shared>,
    front: RefCell<Front>,
}

impl Worker {
    pub(super) fn start(
        helper: PathBuf,
        casc_helper: PathBuf,
        root: PathBuf,
        cache_root: Option<PathBuf>,
    ) -> Option<Self> {
        let helper = helper.canonicalize().ok()?;
        let shared = Arc::new(Shared::default());
        let thread_state = Arc::clone(&shared);
        thread::Builder::new()
            .name("armada-interiors".into())
            .spawn(move || {
                run(
                    &thread_state,
                    &helper,
                    &casc_helper,
                    &root,
                    cache_root.as_deref(),
                )
            })
            .ok()?;
        Some(Self {
            shared,
            front: RefCell::default(),
        })
    }

    pub(super) fn update(&self, place: &Value, at: Instant) {
        let pose = Pose::from_map(place);
        let mut state = self.shared.state.lock().unwrap();
        if state.pose != pose {
            let previous = state.pose;
            state.pose = pose;
            state.updated = state.updated.wrapping_add(1);
            if previous.map(|p| (p.scope, p.cell())) != pose.map(|p| (p.scope, p.cell())) {
                state.cancelled.store(true, Ordering::Relaxed);
                state.cancelled = Arc::default();
            }
            if previous.map(|p| p.scope) != pose.map(|p| p.scope) {
                state.nearby.clear();
            }
            self.shared.wake.notify_one();
        }
        self.front.borrow_mut().update(pose, &state.nearby, at);
    }

    pub(super) fn scene(&self, request: MapRequest) -> Option<Scene> {
        self.front.borrow().scene(request)
    }

    pub(super) fn active(&self) -> bool {
        self.front.borrow().active.is_some()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let mut state = self.shared.state.lock().unwrap();
        state.closed = true;
        state.cancelled.store(true, Ordering::Relaxed);
        self.shared.wake.notify_one();
    }
}

fn publish(shared: &Shared, cancelled: &Arc<AtomicBool>, item: Located) {
    let mut state = shared.state.lock().unwrap();
    if !Arc::ptr_eq(cancelled, &state.cancelled) || state.closed {
        return;
    }
    state
        .nearby
        .retain(|existing| existing.candidate != item.candidate);
    state.nearby.push(item);
    if let Some(pose) = state.pose {
        state.nearby.sort_by(|a, b| {
            a.candidate
                .distance(pose.point)
                .total_cmp(&b.candidate.distance(pose.point))
        });
    }
    while state.nearby.len() > MAX_NEARBY
        || state
            .nearby
            .iter()
            .map(|item| item.model.bytes())
            .sum::<usize>()
            > MAX_RESIDENT
    {
        state.nearby.pop();
    }
}

fn run(shared: &Shared, helper: &Path, casc_helper: &Path, root: &Path, cache_root: Option<&Path>) {
    let mut files = game::GameFiles::new(casc_helper, root, cache_root);
    let mut cache = cache_root.and_then(|dir| live_cache::Cache::open_interiors(dir, root));
    let mut wdts = None;
    let mut art = None;
    let mut next_art = Instant::now();
    let mut models: VecDeque<(String, Arc<Model>)> = VecDeque::new();
    let mut failures = HashMap::new();
    let mut query = None;
    let mut candidates = Vec::new();
    let mut retry = None;
    let mut updated = 0;
    let mut build_checked = None;
    loop {
        let (pose, cancelled) = {
            let state = shared.state.lock().unwrap();
            let (state, _) = shared
                .wake
                .wait_timeout_while(state, RESCAN, |s| s.updated == updated && !s.closed)
                .unwrap();
            if state.closed {
                break;
            }
            updated = state.updated;
            let Some(pose) = state.pose else {
                query = None;
                continue;
            };
            (pose, Arc::clone(&state.cancelled))
        };
        let now = Instant::now();
        let here = Some((pose.scope, pose.cell()));
        let check_build = here != query
            || build_checked.is_none_or(|at| now.saturating_duration_since(at) >= RESCAN);
        if check_build {
            build_checked = Some(now);
            if files.refresh_build() {
                shared.state.lock().unwrap().nearby.clear();
                wdts = None;
                art = None;
                next_art = now;
                models.clear();
                query = None;
            }
        }
        if query != here || retry.is_some_and(|at| now >= at) {
            query = here;
            failures.clear();
            files.reset_download_budget();
            let control = HarvestControl {
                deadline: now + Duration::from_secs(18),
                cancelled: &cancelled,
            };
            let mut session = files.session(&control);
            let result = discover(helper, &mut wdts, pose, &control, |fid| session.read(fid));
            candidates = result.unwrap_or_default();
            retry = candidates.is_empty().then(|| now + RETRY);
        }

        let mut need = candidates
            .iter()
            .filter(|candidate| candidate.distance(pose.point) <= 1.0)
            .collect::<Vec<_>>();
        need.sort_by(|a, b| a.bounds.area().total_cmp(&b.bounds.area()));
        for candidate in need {
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            let loaded = {
                let state = shared.state.lock().unwrap();
                state.nearby.iter().any(|item| item.candidate == *candidate)
            };
            if loaded
                || failures
                    .get(&candidate.key)
                    .is_some_and(|&at| Instant::now() < at)
            {
                continue;
            }
            let model = if let Some(i) = models.iter().position(|(key, _)| key == &candidate.key) {
                let entry = models.remove(i).unwrap();
                let model = Arc::clone(&entry.1);
                models.push_back(entry);
                model
            } else {
                files.reset_download_budget();
                let build = files.build();
                let now = Instant::now();
                let control = HarvestControl {
                    deadline: now + Duration::from_secs(45),
                    cancelled: &cancelled,
                };
                let mut session = files.session(&control);
                let mut read = |fid| session.read(fid);
                let key = build.map(|build| build.key(candidate.key.as_bytes()));
                let stored = cache
                    .as_ref()
                    .zip(key.as_ref())
                    .and_then(|(cache, key)| cache.read_key(key))
                    .and_then(|bytes| Model::decode(&bytes).ok());
                let model = if let Some(model) = stored {
                    Ok(model)
                } else {
                    bake(helper, candidate, &control, &mut read).and_then(|bytes| {
                        let model = Model::decode(&bytes)?;
                        if control.check().is_ok()
                            && live_cache::Build::read(root) == build
                            && let Some((cache, key)) = cache.as_mut().zip(key.as_ref())
                        {
                            let _ = cache.store_key(key, &bytes);
                        }
                        Ok(model)
                    })
                };
                let Ok(mut model) = model else {
                    failures.insert(candidate.key.clone(), Instant::now() + RETRY);
                    continue;
                };
                if art.is_none() && now >= next_art && control.check().is_ok() {
                    art = art::Index::load(&mut |fid| session.read_local(fid));
                    next_art = Instant::now() + RETRY;
                }
                if let Some(art) = &art {
                    art.apply(&mut model, &mut |fid| session.read_local(fid));
                }
                if cancelled.load(Ordering::Relaxed) || live_cache::Build::read(root) != build {
                    break;
                }
                let model = Arc::new(model);
                models.push_back((candidate.key.clone(), Arc::clone(&model)));
                while models.len() > MAX_NEARBY
                    || models.iter().map(|(_, m)| m.bytes()).sum::<usize>() > MAX_RESIDENT
                {
                    models.pop_front();
                }
                model
            };
            publish(
                shared,
                &cancelled,
                Located {
                    candidate: candidate.clone(),
                    model,
                },
            );
        }
    }
}

fn discover(
    helper: &Path,
    wdts: &mut Option<HashMap<u32, u32>>,
    pose: Pose,
    control: &HarvestControl<'_>,
    mut read: impl FnMut(u32) -> Result<Option<Vec<u8>>, String>,
) -> Result<Vec<Candidate>, String> {
    if wdts.is_none() {
        *wdts = Some(game::map_wdts(&mut read)?);
    }
    let Some(&wdt) = wdts
        .as_ref()
        .unwrap()
        .get(&pose.scope.continent)
        .filter(|&&fid| fid != 0)
    else {
        return Ok(Vec::new());
    };
    let (n, w) = pose.cell();
    let data = native::run(
        helper,
        [
            "discover",
            &wdt.to_string(),
            &(CELL * (f64::from(n) + 0.5)).to_string(),
            &(CELL * (f64::from(w) + 0.5)).to_string(),
        ],
        control,
        read,
    )?;
    let mut candidates: Vec<Candidate> =
        serde_json::from_slice(&data).map_err(|err| format!("Read interior placements: {err}"))?;
    if candidates.len() > 24 {
        return Err("Too many nearby interior units".into());
    }
    candidates.retain(|c| c.valid() && pose.scope.city_only.is_none_or(|fid| fid == c.fid));
    Ok(candidates)
}

fn bake(
    helper: &Path,
    candidate: &Candidate,
    control: &HarvestControl<'_>,
    read: impl FnMut(u32) -> Result<Option<Vec<u8>>, String>,
) -> Result<Vec<u8>, String> {
    native::run(
        helper,
        [
            "bake",
            &candidate.fid.to_string(),
            &candidate.dset.to_string(),
            &candidate.key,
        ],
        control,
        read,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::{MapView, TerrainWorker};
    use iced::widget::image::Handle;
    use serde_json::json;
    use std::fs;
    use std::os::unix::fs::symlink;

    fn building() -> Located {
        Located {
            candidate: Candidate {
                key: "fixture".into(),
                fid: 10,
                dset: 0,
                placement: Placement {
                    uid: 17,
                    north: -100.0,
                    west: 100.0,
                    yaw: std::f64::consts::FRAC_PI_2,
                    scale: 2.0,
                },
                bounds: Bounds(0., 12., 0., 6.),
            },
            model: Arc::new(Model::decode(&model::fixture_bundle()).unwrap()),
        }
    }

    fn place(point: WorldPoint, indoors: bool) -> Value {
        json!({"mapID": 1429, "cont": point.continent, "wx": point.north, "wy": point.west, "indoors": indoors})
    }

    #[test]
    fn first_overlap_is_uncertain_and_stair_history_resets_on_exit() {
        let item = building();
        let mut front = Front::default();
        let start = Instant::now();
        let indoors = |x| place(item.candidate.placement.world(x, 0.5, 0), true);
        let mut update = |at: usize, map: &Value| {
            front.update(
                Pose::from_map(map),
                std::slice::from_ref(&item),
                start + Duration::from_millis((at * 100) as u64),
            );
            front.scene(MapRequest::room(map, 150, 100, 1.0, (0., 0.)).unwrap())
        };
        let unknown = update(0, &indoors(7.5)).unwrap();
        assert_eq!(unknown.floors, Floors::Uncertain);
        let outside = place(item.candidate.placement.world(7.5, 0.5, 0), false);
        assert!(update(1, &outside).is_none());
        let base = update(2, &indoors(0.5)).unwrap();
        assert_ne!(base.id, unknown.id);
        assert_eq!(base.floors, Floors::One(0));
        for step in 1..=7 {
            let scene = update(2 + step, &indoors(step as f64 + 0.5)).unwrap();
            assert_eq!(scene.id, base.id);
            if step == 4 {
                assert!(matches!(scene.floors, Floors::Stairs(0, 1, 1..=15)));
            }
            if step == 7 {
                assert_eq!(scene.floors, Floors::One(1));
            }
        }
        assert_eq!(update(35, &indoors(8.5)).unwrap().floors, Floors::Uncertain);
        let mut taxi = indoors(0.5);
        taxi["onTaxi"] = json!(1);
        assert!(update(36, &taxi).is_none());
    }

    fn pixel(frame: &crate::terrain::MapFrame, position: WorldPoint) -> [u8; 4] {
        let Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } = frame.image.handle()
        else {
            panic!("expected a raster frame");
        };
        let (x, y) = frame
            .projection
            .world_marker(i64::from(position.continent), position.north, position.west)
            .unwrap();
        let offset = (((y * f64::from(height)) as usize * width as usize)
            + (x * f64::from(width)) as usize)
            * 4;
        pixels[offset..offset + 4].try_into().unwrap()
    }

    #[test]
    fn rotated_scaled_plan_art_and_marker_share_both_projections() {
        let mut item = building();
        let model = Arc::get_mut(&mut item.model).unwrap();
        let mut art = tiny_skia::Pixmap::new(2, 2).unwrap();
        art.fill(tiny_skia::Color::from_rgba8(40, 130, 60, 255));
        model.levels[0].art.push(model::Raster {
            bounds: Bounds(0., 2., 0., 2.),
            image: art,
        });

        let placement = item.candidate.placement;
        let map = place(placement.world(1., 0.5, 0), true);
        let mut front = Front::default();
        front.update(
            Pose::from_map(&map),
            std::slice::from_ref(&item),
            Instant::now(),
        );
        let room = MapRequest::room(&map, 300, 250, 1.0, (0.08, -0.05)).unwrap();
        let minimap = MapRequest::minimap(&map, 220, 185, MinimapZoom::INDOORS).unwrap();
        for request in [room, minimap] {
            let frame = front
                .scene(request)
                .unwrap()
                .render(request)
                .unwrap()
                .unwrap();
            assert_eq!(
                pixel(&frame, placement.world(1., 1., 0)),
                [40, 130, 60, 255]
            );
            assert_eq!(
                pixel(&frame, placement.world(8., 4., 0)),
                [220, 80, 10, 255]
            );
            assert_eq!(
                pixel(&frame, placement.world(-4., 2., 0)),
                [23, 19, 15, 255]
            );
        }
        assert_eq!(room.projection().unwrap().unwrap().width(), 400.0);
    }

    #[test]
    fn interior_cache_rejects_corruption_and_keeps_builds_separate() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        fs::create_dir(&game).unwrap();
        let marker = game.join(".build.info");
        fs::write(&marker, b"first build").unwrap();
        let mut cache =
            live_cache::Cache::open_interiors(&temp.path().join("cache"), &game).unwrap();
        let first = live_cache::Build::read(&game).unwrap().key(b"fixture");
        let mut invalid = model::fixture_bundle();
        invalid.pop();
        assert!(Model::decode(&invalid).is_err());
        cache.store_key(&first, &model::fixture_bundle()).unwrap();
        fs::write(&marker, b"second build").unwrap();
        let second = live_cache::Build::read(&game).unwrap().key(b"fixture");
        assert!(cache.read_key(&second).is_none());
        assert!(Model::decode(&cache.read_key(&first).unwrap()).is_ok());
    }

    #[test]
    fn a_cancelled_discovery_cannot_publish_into_a_new_scope() {
        let shared = Shared::default();
        let item = building();
        let cancelled = Arc::clone(&shared.state.lock().unwrap().cancelled);
        shared.state.lock().unwrap().cancelled = Arc::default();
        cancelled.store(true, Ordering::Relaxed);
        publish(&shared, &cancelled, item);
        assert!(shared.state.lock().unwrap().nearby.is_empty());
    }

    #[test]
    #[ignore = "requires a compiled dsf-interiors in ARMADA_TEST_INTERIORS_HELPER"]
    fn native_worker_serves_both_views_and_restores_terrain_on_exit() {
        let helper = std::env::var_os("ARMADA_TEST_INTERIORS_HELPER").unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        let assets = tmp.path().join("assets");
        fs::create_dir(&game).unwrap();
        fs::create_dir_all(assets.join("harvest")).unwrap();
        fs::write(game.join(".build.info"), b"fixture").unwrap();
        symlink(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/interiors_fixture.py"),
            assets.join("harvest/dsf-casc-read"),
        )
        .unwrap();
        symlink(helper, assets.join("harvest/dsf-interiors")).unwrap();
        let worker =
            TerrainWorker::start_with_cache(&game, &assets, Some(tmp.path().join("cache")))
                .unwrap();
        let angle = 35_f64.to_radians();
        let point = |x: f64, y: f64| WorldPoint {
            continent: 0,
            north: -96. - angle.cos() * x + angle.sin() * y,
            west: 160. - angle.sin() * x - angle.cos() * y,
        };
        let map = place(point(21.0, 7.0), true);
        let request = |view, place: &Value| match view {
            MapView::Dashboard => MapRequest::minimap(place, 230, 200, MinimapZoom::INDOORS),
            MapView::Room => MapRequest::room(place, 320, 200, 1.0, (0., 0.)),
        };
        let views = [MapView::Dashboard, MapView::Room];
        let wait = |map: &Value, indoor: bool| {
            let deadline = Instant::now() + Duration::from_secs(8);
            let mut frames = [None, None];
            while frames.iter().any(Option::is_none) {
                worker.update_interior_position(map);
                for view in views {
                    if let Some(frame) = worker.take_frame(view).and_then(|f| f.unwrap()) {
                        if frame.interior.is_some() == indoor {
                            frames[view as usize] = Some(frame);
                        }
                    }
                    worker.request_frame(view, request(view, map));
                }
                assert!(
                    Instant::now() < deadline,
                    "waiting for map frame, indoor={indoor}"
                );
                thread::sleep(Duration::from_millis(10));
            }
            frames.map(Option::unwrap)
        };
        for frame in wait(&map, true) {
            assert_eq!(pixel(&frame, point(7., 5.)), [40, 110, 150, 255]);
        }
        for (x, y) in [(22., 10.), (23., 13.)]
            .into_iter()
            .chain((7..=23).rev().map(|x| (f64::from(x), 15.)))
        {
            worker.update_interior_position(&place(point(x, y), true));
        }
        let landing = point(7., 15.);
        let upstairs = place(landing, true);
        for view in views {
            let request = request(view, &upstairs).unwrap();
            let scene = worker.interiors.as_ref().unwrap().scene(request).unwrap();
            assert_eq!(scene.floors, Floors::One(1));
            let frame = draw::render(&scene, request).unwrap().unwrap();
            assert_ne!(pixel(&frame, landing), [23, 19, 15, 255]);
            assert_eq!(pixel(&frame, point(21., 7.)), [23, 19, 15, 255]);
        }
        let outdoor = place(point(21.0, 7.0), false);
        for frame in wait(&outdoor, false) {
            assert_eq!(pixel(&frame, point(7., 5.)), [32, 72, 52, 255]);
        }
    }
}

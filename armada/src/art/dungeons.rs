//! Resolve the shipped Questie zone IDs against this install, then bake its floors locally.
mod floors;

use super::{HarvestControl, casc, db2, pixels, private_cache_parent, read_build_info};
use gdk_pixbuf::{Colorspace, Pixbuf};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

pub(crate) use floors::{Dungeon, Floor, Picture};

const TABLE: &[u8] = include_bytes!("../../dungeons/dungeons.json");
const RECIPE: &[u8] = include_bytes!("../../harvest/dungeonmap.json");

#[derive(Default, Serialize, Deserialize)]
struct Names {
    maps: BTreeMap<u32, String>,
    areas: HashMap<u32, u32>,
    rooms: HashMap<u32, String>,
}

fn names(mut read: impl FnMut(u32) -> Result<Vec<u8>, String>) -> Result<Names, String> {
    let mut names = Names::default();
    let mut direct = BTreeMap::new();
    db2::rows(&read(1349477)?, [1, 8, 10], |id, row| {
        let name = row.string(0)?.trim();
        if id > 0 && row.values[1] == 1 && !name.is_empty() {
            names.maps.insert(id, name.to_owned());
            if let Ok(area) = u32::try_from(row.values[2]) {
                direct.insert(id, area);
            }
        }
        Ok(())
    })?;
    if names.maps.is_empty() {
        return Err("Map.db2 has no named dungeon maps".into());
    }
    // A map's own AreaTableID wins over AreaTable. Break ties by lowest map ID.
    for (id, area) in direct {
        names.areas.entry(area).or_insert(id);
    }
    db2::rows(&read(1353545)?, [2], |area, row| {
        if let Ok(id) = u32::try_from(row.values[0])
            && names.maps.contains_key(&id)
        {
            names.areas.entry(area).or_insert(id);
        }
        Ok(())
    })?;
    db2::rows(&read(1355528)?, [0], |id, row| {
        let name = row.string(0)?.trim();
        if !name.is_empty() {
            names.rooms.insert(id, name.to_owned());
        }
        Ok(())
    })?;
    Ok(names)
}

enum Update {
    Index(Vec<Dungeon>),
    Ready(u32, PathBuf),
}

#[derive(Default)]
pub(crate) struct Atlas {
    pub dungeons: Vec<Dungeon>,
    pub building: bool,
    images: HashMap<u32, PathBuf>,
    assets: PathBuf,
    updates: Option<mpsc::Receiver<Update>>,
    priority: Arc<AtomicU32>,
    cancelled: Arc<AtomicBool>,
}

impl Atlas {
    pub(crate) fn start(root: &Path, assets: &Path) -> Self {
        let mut atlas = Self::default();
        atlas.assets = assets.to_owned();
        let Ok(build) = read_build_info(root) else {
            return atlas;
        };
        let Some(cache) = super::cache_root() else {
            return atlas;
        };
        let helper = assets.join("harvest/dsf-casc-read");
        let root = root.to_owned();
        let (send, receive) = mpsc::channel();
        let priority = atlas.priority.clone();
        let cancelled = atlas.cancelled.clone();
        let result = std::thread::Builder::new()
            .name("armada-dungeons".into())
            .spawn(move || {
                if let Err(err) =
                    harvest(&root, &helper, &cache, &build, &priority, &cancelled, &send)
                {
                    eprintln!("DS Forever Dungeon Atlas: {err}");
                }
            });
        if result.is_ok() {
            atlas.updates = Some(receive);
            atlas.building = true;
        }
        atlas
    }

    pub(crate) fn poll(&mut self, preferred_map: Option<u32>) {
        self.priority
            .store(preferred_map.unwrap_or_default(), Ordering::Relaxed);
        let Some(updates) = &self.updates else { return };
        loop {
            match updates.try_recv() {
                Ok(Update::Index(dungeons)) => self.dungeons = dungeons,
                Ok(Update::Ready(ui, path)) => {
                    self.images.insert(ui, path);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.building = false;
                    self.updates = None;
                    break;
                }
            }
        }
    }

    pub(crate) fn path(&self, picture: Picture) -> Option<PathBuf> {
        match picture {
            Picture::Client(ui) => self.images.get(&ui).cloned(),
            Picture::Reyes(file) => Some(self.assets.join("thirdparty/sreyes").join(file)),
            Picture::Diagram => None,
        }
    }
}

impl Drop for Atlas {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

fn cache_key(build: &[u8], table: &[u8], recipe: &[u8]) -> String {
    let mut digest = Sha256::new();
    digest.update(b"dungeons-v1-enUS");
    for input in [build, table, recipe] {
        digest.update(Sha256::digest(input));
    }
    hex::encode(digest.finalize())
}

fn publish(root: &Path, build: &[u8], file: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut temp =
        tempfile::NamedTempFile::new_in(file.parent().unwrap()).map_err(|e| e.to_string())?;
    temp.write_all(bytes).map_err(|e| e.to_string())?;
    if read_build_info(root).map_err(|e| e.to_string())? != build {
        return Err("Game build changed during dungeon harvest".into());
    }
    temp.persist(file).map_err(|e| e.to_string())?;
    Ok(())
}

fn harvest(
    root: &Path,
    helper: &Path,
    cache: &Path,
    build: &[u8],
    priority: &AtomicU32,
    cancelled: &AtomicBool,
    send: &mpsc::Sender<Update>,
) -> Result<(), String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let dir = private_cache_parent(
        &cache.join("dungeons").join(cache_key(build, TABLE, RECIPE)),
        &root,
    )?;
    let file = dir.join("runtime.json");
    let control = HarvestControl {
        deadline: Instant::now() + Duration::from_secs(180),
        cancelled,
    };
    let loose = cache.join("map-objects");
    let mut reader = None;
    let mut read = |id| {
        if reader.is_none() {
            reader = Some(casc::Reader::open(helper, &root, Some(&loose), &control)?);
        }
        reader.as_mut().unwrap().read(id)
    };
    let names = match fs::read(&file)
        .ok()
        .and_then(|b| serde_json::from_slice::<Names>(&b).ok())
    {
        Some(cached) if !cached.maps.is_empty() => cached,
        _ => {
            let result = names(|id| Ok(read(id)??.data))?;
            publish(
                &root,
                build,
                &file,
                &serde_json::to_vec(&result).map_err(|e| e.to_string())?,
            )?;
            result
        }
    };
    let recipe: floors::Recipe = serde_json::from_slice(RECIPE).map_err(|e| e.to_string())?;
    let dungeons = recipe.resolve(&names, TABLE)?;
    let mut pending = Vec::new();
    for dungeon in &dungeons {
        if let Some(plan) = recipe.dungeons.get(&dungeon.map) {
            for floor in &plan.floors {
                let path = dir.join(format!("{}.png", floor.ui));
                if image::image_dimensions(&path).ok() == Some((floor.w as u32, floor.h as u32)) {
                    let _ = send.send(Update::Ready(floor.ui, path));
                } else {
                    pending.push((dungeon.map, floor, path));
                }
            }
        }
    }
    if send.send(Update::Index(dungeons)).is_err() {
        return Ok(());
    }
    while !pending.is_empty() {
        control.check()?;
        let preferred = priority.load(Ordering::Relaxed);
        let next = pending
            .iter()
            .position(|(id, _, _)| *id == preferred)
            .unwrap_or(0);
        let (_, floor, path) = pending.remove(next);
        if let Some(png) = stitch(floor, |id| Ok(read(id)?.ok().map(|b| b.data)))? {
            publish(&root, build, &path, &png)?;
            if send.send(Update::Ready(floor.ui, path)).is_err() {
                break;
            }
        }
    }
    if let Some(reader) = reader {
        reader.finish()?;
    }
    Ok(())
}

// Only publish complete floors. A partially streamed install can supply missing tiles next run.
fn stitch(
    floor: &floors::Sheet,
    mut read: impl FnMut(u32) -> Result<Option<Vec<u8>>, String>,
) -> Result<Option<Vec<u8>>, String> {
    let canvas =
        Pixbuf::new(Colorspace::Rgb, true, 8, floor.w, floor.h).ok_or("Allocate dungeon floor")?;
    canvas.fill(0);
    for &(row, col, fid) in &floor.tiles {
        let Some(tile) = read(fid)?.and_then(|bytes| pixels::blp(&bytes).ok()) else {
            return Ok(None);
        };
        let (x, y) = (col * floor.tile, row * floor.tile);
        let w = (floor.w - x).min(floor.tile);
        let h = (floor.h - y).min(floor.tile);
        if tile.width() < w || tile.height() < h {
            return Ok(None);
        }
        tile.copy_area(0, 0, w, h, &canvas, x, y);
    }
    canvas
        .save_to_bufferv("png", &[])
        .map(Some)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harvest_joins_private_tables_and_only_publishes_whole_floors() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("game");
        let cache = tmp.path().join("cache");
        let helper = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../.agents/skills/verify-armada/fixtures/dungeon-casc.py");
        fs::create_dir(&root).unwrap();
        let build = b"synthetic";
        fs::write(root.join(".build.info"), build).unwrap();
        let (send, receive) = mpsc::channel();
        harvest(
            &root,
            &helper,
            &cache,
            build,
            &AtomicU32::new(389),
            &AtomicBool::new(false),
            &send,
        )
        .unwrap();
        let Update::Index(dungeons) = receive.recv().unwrap() else {
            panic!()
        };
        let keep = dungeons.iter().find(|d| d.map == 33).unwrap();
        assert_eq!(keep.name, "Test Keep");
        assert_eq!(keep.areas[0], 209);
        assert_eq!(keep.floors.len(), 7);
        assert!(keep.floors[1].subzones.iter().any(|s| s == "Upper Gallery"));
        assert!(keep.floors.iter().any(|f| f.pins.iter().any(|p| p.0 == 0)));
        assert!(!dungeons.iter().any(|d| d.map == 36));
        assert!(
            dungeons
                .iter()
                .find(|d| d.map == 34)
                .unwrap()
                .areas
                .is_empty()
        );
        assert_eq!(
            dungeons.iter().find(|d| d.map == 389).unwrap().areas,
            [2437]
        );
        let paintings: Vec<_> = dungeons
            .iter()
            .filter_map(|d| d.floors.first())
            .filter(|f| matches!(f.picture, Picture::Reyes(_)))
            .collect();
        assert_eq!(paintings.len(), 4);
        assert_eq!(paintings.iter().map(|f| f.pins.len()).sum::<usize>(), 21);
        for floor in paintings {
            let Picture::Reyes(file) = floor.picture else {
                unreachable!()
            };
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("thirdparty/sreyes")
                .join(file);
            assert_eq!(image::image_dimensions(path).unwrap(), (3000, 2000));
            assert!(floor.pins.iter().all(|&(_, x, y)| x < 0.6 || y < 0.875));
        }
        let ready: Vec<_> = receive
            .try_iter()
            .filter_map(|event| match event {
                Update::Ready(ui, path) => Some((ui, path)),
                _ => None,
            })
            .collect();
        assert_eq!(ready.len(), 3);
        assert_eq!(ready[1].0, 310);
        assert_eq!(ready[2].0, 311);
        let floor = image::open(&ready[1].1).unwrap().into_rgba8();
        assert_eq!(floor.dimensions(), (1002, 668));
        assert_eq!(
            floor.get_pixel(0, 0).0,
            [44, 54, 448226u32.rem_euclid(125) as u8, 255]
        );
        assert_eq!(
            floor.get_pixel(1001, 667).0,
            [44, 54, 448229u32.rem_euclid(125) as u8, 255]
        );
        // A missing reader on a later run must not discard the previously made maps.
        let missing = tmp.path().join("missing");
        assert!(
            harvest(
                &root,
                &missing,
                &cache,
                build,
                &AtomicU32::default(),
                &AtomicBool::new(false),
                &send
            )
            .is_err()
        );
        assert_eq!(
            receive
                .try_iter()
                .filter(|e| matches!(e, Update::Ready(..)))
                .count(),
            3
        );
        let key = cache_key(build, TABLE, RECIPE);
        assert_ne!(key, cache_key(b"changed", TABLE, RECIPE));
        assert_ne!(key, cache_key(build, b"changed", RECIPE));
        assert_ne!(key, cache_key(build, TABLE, b"changed"));
    }
}

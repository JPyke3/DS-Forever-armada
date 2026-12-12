use super::native::MAX_BUNDLE;
use crate::terrain::WorldPoint;
use flate2::{Decompress, FlushDecompress, Status};
use serde::Deserialize;
use std::collections::HashMap;
use std::io::Cursor;
use std::time::{Duration, Instant};
use tiny_skia::{IntSize, Pixmap};

const GRID_LIMIT: usize = 16 << 20;
const PLAN_LIMIT: u32 = 768;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub(super) struct Bounds(pub f64, pub f64, pub f64, pub f64);

impl Bounds {
    pub fn valid(self) -> bool {
        [self.0, self.1, self.2, self.3]
            .into_iter()
            .all(|v| v.is_finite() && v.abs() < 100_000.0)
            && self.0 < self.1
            && self.2 < self.3
    }

    pub fn distance(self, x: f64, y: f64) -> f64 {
        (self.0 - x)
            .max(x - self.1)
            .max(0.0)
            .hypot((self.2 - y).max(y - self.3).max(0.0))
    }

    pub fn area(self) -> f64 {
        (self.1 - self.0) * (self.3 - self.2)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub(super) struct Placement {
    pub uid: u32,
    pub north: f64,
    pub west: f64,
    pub yaw: f64,
    pub scale: f64,
}

impl Placement {
    pub fn valid(self) -> bool {
        [self.north, self.west, self.yaw]
            .into_iter()
            .all(f64::is_finite)
            && (0.125..=8.0).contains(&self.scale)
    }

    pub fn local(self, point: WorldPoint) -> (f64, f64) {
        let (s, c) = self.yaw.sin_cos();
        let n = (point.north - self.north) / self.scale;
        let w = (point.west - self.west) / self.scale;
        (-c * n - s * w, s * n - c * w)
    }

    pub fn world(self, x: f64, y: f64, continent: u32) -> WorldPoint {
        let (s, c) = self.yaw.sin_cos();
        WorldPoint {
            continent,
            north: self.north + self.scale * (-c * x + s * y),
            west: self.west + self.scale * (-s * x - c * y),
        }
    }
}

#[derive(Deserialize)]
struct Metadata {
    levels: Vec<LevelMeta>,
    grid: GridMeta,
    stairs: Vec<Stair>,
    wmo: u32,
    art_groups: HashMap<u16, [f64; 6]>,
}

#[derive(Deserialize)]
struct LevelMeta {
    lxmin: f64,
    lxmax: f64,
    lymin: f64,
    lymax: f64,
    zlo: f64,
    zhi: f64,
    img: String,
    w: u32,
    h: u32,
}

#[derive(Deserialize)]
struct GridMeta {
    cell: f64,
    nx: usize,
    ny: usize,
    lx0: f64,
    ly0: f64,
    zmin: f64,
    zscale: f64,
    file: String,
    #[serde(default = "default_slots")]
    slots: usize,
}

fn default_slots() -> usize {
    4
}

#[derive(Deserialize)]
struct Stair {
    zbot: f64,
    ztop: f64,
    levels: [usize; 2],
}

pub(super) struct Raster {
    pub bounds: Bounds,
    pub image: Pixmap,
}

pub(super) struct Level {
    pub band: (f64, f64),
    pub plan: Raster,
    pub art: Vec<Raster>,
}

pub(super) struct Model {
    pub levels: Vec<Level>,
    pub grid: Grid,
    stairs: Vec<Stair>,
    pub wmo: u32,
    pub art_groups: HashMap<u16, [f64; 6]>,
}

impl Model {
    pub fn decode(mut bundle: &[u8]) -> Result<Self, String> {
        if bundle.len() > MAX_BUNDLE {
            return Err("Interior bundle exceeds size limit".into());
        }
        let metadata_size = word(&mut bundle)
            .filter(|&size| size <= 1 << 20)
            .ok_or("Invalid interior metadata size")?;
        let metadata = take(&mut bundle, metadata_size).ok_or("Truncated interior metadata")?;
        let meta: Metadata = serde_json::from_slice(metadata)
            .map_err(|err| format!("Read interior metadata: {err}"))?;
        if !(1..=14).contains(&meta.levels.len())
            || meta.stairs.len() > 64
            || meta.art_groups.len() > 4096
        {
            return Err("Invalid interior level count".into());
        }

        let mut assets = HashMap::new();
        while !bundle.is_empty() {
            let name_size = word(&mut bundle)
                .filter(|&len| (1..=128).contains(&len))
                .ok_or("Invalid interior asset name size")?;
            let size = word(&mut bundle)
                .filter(|&len| len != 0)
                .ok_or("Invalid interior asset size")?;
            let name = take(&mut bundle, name_size)
                .and_then(|name| std::str::from_utf8(name).ok())
                .ok_or("Invalid interior asset name")?;
            let payload = take(&mut bundle, size).ok_or("Truncated interior asset")?;
            if assets.len() >= 30 || assets.insert(name, payload).is_some() {
                return Err("Invalid interior asset count".into());
            }
        }
        let asset = |name: &str| assets.get(name).copied().ok_or("Missing interior asset");
        let grid = Grid::decode(asset(&meta.grid.file)?, meta.grid)?;
        let mut levels: Vec<Level> = Vec::new();
        for spec in meta.levels {
            let bounds = Bounds(spec.lxmin, spec.lxmax, spec.lymin, spec.lymax);
            if !bounds.valid()
                || !spec.zlo.is_finite()
                || !spec.zhi.is_finite()
                || spec.zlo > spec.zhi
                || levels.last().is_some_and(|lv| lv.band.0 > spec.zlo)
            {
                return Err("Invalid interior floor bounds".into());
            }
            let mut reader = image::io::Reader::with_format(
                Cursor::new(asset(&spec.img)?),
                image::ImageFormat::Png,
            );
            let mut limits = image::io::Limits::default();
            limits.max_image_width = Some(2048);
            limits.max_image_height = Some(2048);
            limits.max_alloc = Some(24 << 20);
            reader.limits(limits);
            let raster = reader
                .decode()
                .map_err(|err| format!("Read interior plan: {err}"))?;
            if raster.width() != spec.w || raster.height() != spec.h {
                return Err("Interior plan dimensions differ from metadata".into());
            }
            let mut raster = raster
                .thumbnail(PLAN_LIMIT.min(spec.w), PLAN_LIMIT.min(spec.h))
                .into_rgba8();
            // The section renderer can leave walkable landings transparent. The grid
            // includes Recast voxel height (CH in walk.cpp) and quantization error.
            let tolerance = 0.1 + grid.spec.zscale / 2.0;
            let band = (spec.zlo - tolerance)..=(spec.zhi + tolerance);
            let dx = (bounds.1 - bounds.0) / f64::from(raster.width());
            let dy = (bounds.3 - bounds.2) / f64::from(raster.height());
            for (col, row, pixel) in raster.enumerate_pixels_mut() {
                if pixel[3] != 0 {
                    continue;
                }
                let x = bounds.0 + (f64::from(col) + 0.5) * dx;
                let y = bounds.3 - (f64::from(row) + 0.5) * dy;
                if grid.layers(x, y).any(|z| band.contains(&z)) {
                    *pixel = image::Rgba([204, 189, 156, 255]);
                }
            }
            let size =
                IntSize::from_wh(raster.width(), raster.height()).ok_or("Empty interior plan")?;
            let image = premultiplied(raster.into_raw(), size).ok_or("Invalid interior plan")?;
            levels.push(Level {
                band: (spec.zlo, spec.zhi),
                plan: Raster { bounds, image },
                art: Vec::new(),
            });
        }
        let stairs = meta
            .stairs
            .into_iter()
            .filter(|stair| {
                stair.levels[0] < stair.levels[1]
                    && stair.levels[1] < levels.len()
                    && stair.zbot.is_finite()
                    && stair.ztop.is_finite()
                    && stair.zbot < stair.ztop
            })
            .collect();
        Ok(Self {
            levels,
            grid,
            stairs,
            wmo: meta.wmo,
            art_groups: meta.art_groups,
        })
    }

    pub fn bytes(&self) -> usize {
        self.grid.data.len()
            + self
                .levels
                .iter()
                .map(|lv| {
                    lv.plan.image.data().len()
                        + lv.art.iter().map(|r| r.image.data().len()).sum::<usize>()
                })
                .sum::<usize>()
    }

    pub fn floor(&self, z: f64) -> usize {
        self.levels
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let distance = |lv: &Level| (lv.band.0 - z).max(z - lv.band.1).max(0.0);
                distance(a).total_cmp(&distance(b))
            })
            .map_or(0, |(index, _)| index)
    }

    pub fn display(&self, z: Option<f64>) -> Floors {
        let Some(z) = z else {
            return if self.levels.len() == 1 {
                Floors::One(0)
            } else {
                Floors::Uncertain
            };
        };
        for stair in &self.stairs {
            let [a, b] = stair.levels;
            let lower = self.levels[a].band.1;
            let upper = self.levels[b].band.0;
            if (lower..upper).contains(&z) && (stair.zbot..=stair.ztop).contains(&z) {
                let t = (((z - lower) / (upper - lower) - 0.35) / 0.4).clamp(0.0, 1.0);
                let weight = (16.0 * t * t * (3.0 - 2.0 * t)).round() as u8;
                return match weight {
                    0 => Floors::One(a),
                    16 => Floors::One(b),
                    _ => Floors::Stairs(a, b, weight),
                };
            }
        }
        Floors::One(self.floor(z))
    }
}

fn word(data: &mut &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(take(data, 4)?.try_into().ok()?) as usize)
}

fn take<'a>(data: &mut &'a [u8], size: usize) -> Option<&'a [u8]> {
    let (part, rest) = data.split_at_checked(size)?;
    *data = rest;
    Some(part)
}

pub(super) fn premultiplied(mut rgba: Vec<u8>, size: IntSize) -> Option<Pixmap> {
    for pixel in rgba.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        for byte in &mut pixel[..3] {
            *byte = ((u16::from(*byte) * alpha + 127) / 255) as u8;
        }
    }
    Pixmap::from_vec(rgba, size)
}

pub(super) struct Grid {
    spec: GridMeta,
    data: Vec<u8>,
}

impl Grid {
    fn decode(raw: &[u8], spec: GridMeta) -> Result<Self, String> {
        let len = spec
            .nx
            .checked_mul(spec.ny)
            .and_then(|n| n.checked_mul(spec.slots))
            .filter(|&n| (1..=GRID_LIMIT).contains(&n))
            .ok_or("Invalid interior grid size")?;
        if !(4..=16).contains(&spec.slots)
            || !(0.01..=8.0).contains(&spec.cell)
            || !(0.0 < spec.zscale && spec.zscale <= 1.6)
            || ![spec.lx0, spec.ly0, spec.zmin]
                .into_iter()
                .all(f64::is_finite)
        {
            return Err("Invalid interior grid coordinates".into());
        }
        let mut data = vec![0; len + 1];
        let mut decoder = Decompress::new(true);
        let status = decoder
            .decompress(raw, &mut data, FlushDecompress::Finish)
            .map_err(|err| format!("Read interior grid: {err}"))?;
        if status != Status::StreamEnd
            || decoder.total_in() != raw.len() as u64
            || decoder.total_out() != len as u64
        {
            return Err("Interior grid length differs from metadata".into());
        }
        data.truncate(len);
        if data.chunks_exact(spec.slots).any(|cell| {
            cell.windows(2)
                .any(|pair| pair[1] != 0 && (pair[0] == 0 || pair[1] <= pair[0]))
        }) {
            return Err("Invalid interior grid layer order".into());
        }
        Ok(Self { spec, data })
    }

    fn cell(&self, x: f64, y: f64) -> &[u8] {
        let i = ((x - self.spec.lx0) / self.spec.cell).floor();
        let j = ((y - self.spec.ly0) / self.spec.cell).floor();
        if !(0.0..self.spec.nx as f64).contains(&i) || !(0.0..self.spec.ny as f64).contains(&j) {
            return &[];
        }
        let start = (j as usize * self.spec.nx + i as usize) * self.spec.slots;
        &self.data[start..start + self.spec.slots]
    }

    fn layers(&self, x: f64, y: f64) -> impl Iterator<Item = f64> + '_ {
        self.cell(x, y)
            .iter()
            .copied()
            .take_while(|&b| b != 0)
            .map(|b| self.spec.zmin + f64::from(b - 1) * self.spec.zscale)
    }

    pub fn contact(&self, x: f64, y: f64) -> bool {
        let d = self.spec.cell;
        self.layers(x, y).next().is_some()
            || [(-d, 0.0), (d, 0.0), (0.0, -d), (0.0, d)]
                .into_iter()
                .any(|(dx, dy)| self.layers(x + dx, y + dy).next().is_some())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Floors {
    Uncertain,
    One(usize),
    Stairs(usize, usize, u8),
}

#[derive(Default)]
pub(super) struct Tracker {
    previous: Option<((f64, f64), Instant)>,
    height: Option<f64>,
    drop_samples: u8,
}

impl Tracker {
    pub fn height(&self) -> Option<f64> {
        self.height
    }

    pub fn observe(&mut self, grid: &Grid, pos: (f64, f64), now: Instant) {
        if self.previous.is_some_and(|(before, _)| before == pos) {
            return;
        }
        let mut layers = grid.layers(pos.0, pos.1).peekable();
        let Some(first) = layers.next() else { return };
        let previous = self.previous.replace((pos, now));
        let single = layers.peek().is_none();
        let moved = previous.map_or(f64::INFINITY, |((x, y), _)| (x - pos.0).hypot(y - pos.1));
        if moved > 16.0
            || previous.is_some_and(|(_, at)| {
                now.saturating_duration_since(at) > Duration::from_millis(1500)
            })
        {
            self.height = None;
            self.drop_samples = 0;
        }
        let Some(height) = self.height else {
            self.height = single.then_some(first);
            return;
        };
        let up = 0.6 + 1.8 * moved;
        let down = (2.5 + 3.0 * moved).min(12.0);
        let reach = |z: &f64| (-down..=up).contains(&(*z - height));
        let mut reachable = std::iter::once(first).chain(layers).filter(reach);
        let Some(best) = reachable.next() else {
            self.height = single.then_some(first);
            self.drop_samples = 0;
            return;
        };
        let best = reachable.fold(best, |a, b| {
            if (a - height).abs() <= (b - height).abs() {
                a
            } else {
                b
            }
        });
        if height - best > 2.5 && moved < 1.5 {
            self.drop_samples += 1;
            if self.drop_samples < 3 {
                return;
            }
        }
        self.drop_samples = 0;
        self.height = Some(best);
    }
}

#[cfg(test)]
pub(super) fn fixture_bundle() -> Vec<u8> {
    use flate2::{Compression, write::ZlibEncoder};
    use image::{ImageEncoder, codecs::png::PngEncoder};
    use serde_json::json;
    use std::io::Write;

    let meta = json!({
        "levels": [
            {"lxmin": 0, "lxmax": 12, "lymin": 0, "lymax": 6, "zlo": 0, "zhi": 0, "img": "base.png", "w": 4, "h": 2},
            {"lxmin": 0, "lxmax": 12, "lymin": 0, "lymax": 6, "zlo": 6, "zhi": 6, "img": "upper.png", "w": 4, "h": 2}
        ],
        "grid": {"cell": 1.0, "nx": 10, "ny": 1, "lx0": 0, "ly0": 0, "zmin": 0, "zscale": 1, "file": "test.grid"},
        "stairs": [{"zbot": 0, "ztop": 6, "levels": [0, 1]}],
        "wmo": 17, "art_groups": {}
    }).to_string();
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    for z in [0, 0, 1, 2, 3, 4, 5, 6, 6, 6] {
        let cell = match z {
            6 => [1, 7, 0, 0],
            _ => [1 + z, 0, 0, 0],
        };
        encoder.write_all(&cell).unwrap();
    }
    let mut out = (meta.len() as u32).to_le_bytes().to_vec();
    out.extend(meta.as_bytes());
    let png = |rgba: [u8; 4]| {
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(&rgba.repeat(8), 4, 2, image::ColorType::Rgba8)
            .unwrap();
        png
    };
    for (name, bytes) in [
        ("test.grid", encoder.finish().unwrap()),
        ("base.png", png([220, 80, 10, 255])),
        ("upper.png", png([20, 90, 200, 255])),
    ] {
        out.extend((name.len() as u32).to_le_bytes());
        out.extend((bytes.len() as u32).to_le_bytes());
        out.extend(name.as_bytes());
        out.extend(bytes);
    }
    out
}

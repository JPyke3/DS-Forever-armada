use super::render::{ADT_YARDS, chunks};
use super::{MapProjection, WorldPoint};
use crate::art::{db2, pixels};
use std::collections::{BTreeMap, HashSet};
use tiny_skia::{
    ColorU8, FillRule, FilterQuality, LineJoin, Paint, Path, PathBuilder, Pixmap, PixmapPaint,
    Stroke, Transform,
};

const ORIGIN: f64 = 32.0 * ADT_YARDS;
const WMO_MINIMAP_TEXTURE: u32 = 1323241;
const MAX_TRIANGLES: usize = 100_000;
const MAX_ART_TILES: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct FloorId(u32, u32, usize);

#[derive(Clone, Copy)]
pub(super) struct Placement {
    fid: u32,
    uid: u32,
    origin: [f64; 2],
    bounds: [[f32; 3]; 2],
    sin: f64,
    cos: f64,
    scale: f64,
}

impl Placement {
    fn key(self) -> (u32, u32) {
        (self.fid, self.uid)
    }

    fn contains(self, player: WorldPoint) -> bool {
        let [lo, hi] = self.bounds;
        let adt_x = ORIGIN - player.west;
        let adt_z = ORIGIN - player.north;
        (f64::from(lo[0]) - 0.25..=f64::from(hi[0]) + 0.25).contains(&adt_x)
            && (f64::from(lo[2]) - 0.25..=f64::from(hi[2]) + 0.25).contains(&adt_z)
    }

    fn area(self) -> f32 {
        let [lo, hi] = self.bounds;
        (hi[0] - lo[0]) * (hi[2] - lo[2])
    }

    fn local(self, player: WorldPoint) -> [f32; 2] {
        let north = self.origin[0] - player.north;
        let west = self.origin[1] - player.west;
        [
            ((north * self.cos + west * self.sin) / self.scale) as f32,
            ((west * self.cos - north * self.sin) / self.scale) as f32,
        ]
    }

    fn world(self, x: f64, y: f64, continent: u32) -> WorldPoint {
        WorldPoint {
            continent,
            north: self.origin[0] + self.scale * (y * self.sin - x * self.cos),
            west: self.origin[1] - self.scale * (x * self.sin + y * self.cos),
        }
    }
}

pub(super) fn placements(data: &[u8]) -> Vec<Placement> {
    let Some(records) = chunk(data, b"FDOM").filter(|bytes| bytes.len() % 64 == 0) else {
        return Vec::new();
    };
    records
        .chunks_exact(64)
        .take(8192)
        .filter_map(|row| {
            let fid = word(&row[..4]);
            let flags = half(&row[56..58]);
            let [x, _, z] = point(&row[8..20])?;
            let [pitch, yaw, roll] = point(&row[20..32])?;
            let scale = if flags & 4 != 0 {
                f64::from(half(&row[62..64])) / 1024.0
            } else {
                1.0
            };
            let uses_file_id = flags & 8 != 0;
            let tilted = pitch.abs() > 0.001 || roll.abs() > 0.001;
            if fid == 0 || !uses_file_id || flags & 128 != 0 || tilted || scale == 0.0 {
                return None;
            }
            let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
            Some(Placement {
                fid,
                uid: word(&row[4..8]),
                origin: [ORIGIN - f64::from(z), ORIGIN - f64::from(x)],
                bounds: bounds(&row[32..56])?,
                sin,
                cos,
                scale,
            })
        })
        .collect()
}

#[derive(Default)]
pub(super) struct Interiors {
    objects: Option<(u32, Vec<Placement>)>,
    unavailable: HashSet<(u32, u32)>,
    active: Option<Building>,
}

impl Interiors {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn at(
        &mut self,
        player: WorldPoint,
        obj: u32,
        global: &[Placement],
        read: &mut impl FnMut(u32) -> Result<Option<Vec<u8>>, String>,
    ) -> Option<&Building> {
        if self.objects.as_ref().is_none_or(|(fid, _)| *fid != obj) {
            let objects = if obj == 0 { Ok(None) } else { read(obj) };
            if let Ok(objects) = objects {
                self.objects = Some((obj, objects.map_or_else(Vec::new, |data| placements(&data))));
                self.unavailable.clear();
            }
        }
        let mut active = self
            .active
            .take()
            .filter(|building| building.place.contains(player));
        let mut nearby: Vec<_> = self
            .objects
            .as_ref()
            .filter(|(fid, _)| *fid == obj)
            .into_iter()
            .flat_map(|(_, objects)| objects.iter().copied())
            .chain(global.iter().copied())
            .chain(active.iter().map(|building| building.place))
            .filter(|p| p.contains(player) && !self.unavailable.contains(&p.key()))
            .collect();
        nearby.sort_unstable_by(|a, b| a.area().total_cmp(&b.area()).then(a.key().cmp(&b.key())));
        nearby.dedup_by_key(|p| p.key());

        for placement in nearby.into_iter().take(4) {
            if let Some(building) = &mut active
                && building.place.key() == placement.key()
            {
                if building.track(player) {
                    building.load_art(read);
                    self.active = active;
                    return self.active.as_ref();
                }
                continue;
            }
            match Building::load(placement, read) {
                Ok(Some(mut building)) => {
                    if building.track(player) {
                        building.load_art(read);
                        self.active = Some(building);
                        return self.active.as_ref();
                    }
                    if active.is_none() {
                        active = Some(building);
                    }
                }
                Ok(None) => {
                    self.unavailable.insert(placement.key());
                }
                Err(_) => {}
            }
        }
        if let Some(building) = &mut active {
            building.foot = None;
        }
        self.active = active;
        None
    }
}

struct Triangle {
    points: [[f32; 3]; 3],
    area: f32,
    z_min: f32,
    z_max: f32,
}

impl Triangle {
    fn from_walkable_face(points: [[f32; 3]; 3]) -> Option<Self> {
        let [a, b, c] = points;
        let u: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let v: [f32; 3] = std::array::from_fn(|i| c[i] - a[i]);
        let normal_z = u[0] * v[1] - u[1] * v[0];
        let normal_xy = (u[1] * v[2] - u[2] * v[1]).hypot(u[2] * v[0] - u[0] * v[2]);
        (normal_z > 0.0001 && normal_xy <= normal_z).then(|| Self {
            points,
            area: normal_z,
            z_min: a[2].min(b[2]).min(c[2]),
            z_max: a[2].max(b[2]).max(c[2]),
        })
    }

    fn sample(&self, [x, y]: [f32; 2]) -> (f32, bool) {
        let [a, b, c] = self.points;
        let u = ((x - a[0]) * (c[1] - a[1]) - (y - a[1]) * (c[0] - a[0])) / self.area;
        let v = ((b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])) / self.area;
        let height = a[2] + u * (b[2] - a[2]) + v * (c[2] - a[2]);
        (height, u >= -0.005 && v >= -0.005 && u + v <= 1.005)
    }

    fn mid(&self) -> f32 {
        (self.z_min + self.z_max) * 0.5
    }
}

fn group_triangles(data: &[u8], remaining: usize) -> Option<Vec<Triangle>> {
    let group = chunk(data, b"PGOM")?.get(68..)?;
    let vertices = chunk(group, b"TVOM")?.as_chunks::<12>();
    let (indices, remainder) = chunk(group, b"IVOM")?.as_chunks::<6>();
    let (materials, stride) = if let Some(data) = chunk(group, b"YPOM") {
        (data, 2)
    } else {
        (chunk(group, b"2YPM")?, 4)
    };
    if !remainder.is_empty()
        || !vertices.1.is_empty()
        || indices.len() > MAX_TRIANGLES
        || materials.len() != indices.len() * stride
    {
        return None;
    }
    let mut triangles = Vec::new();
    for (face, material) in indices.iter().zip(materials.chunks_exact(stride)) {
        let flags = material[0];
        if flags & 0x08 == 0 && (flags & 0x20 == 0 || flags & 0x04 != 0) {
            continue;
        }
        let vertex = |offset| {
            point(
                vertices
                    .0
                    .get(usize::from(half(&face[offset..offset + 2])))?,
            )
        };
        if let Some(triangle) = Triangle::from_walkable_face([vertex(0)?, vertex(2)?, vertex(4)?]) {
            if triangles.len() == remaining {
                return None;
            }
            triangles.push(triangle);
        }
    }
    Some(triangles)
}

struct Floor {
    height: f32,
    path: Path,
}

fn floors(triangles: &[Triangle]) -> Vec<Floor> {
    let mut bands = BTreeMap::<i32, f32>::new();
    for t in triangles.iter().filter(|t| t.z_max - t.z_min <= 0.35) {
        *bands.entry((t.mid() * 2.0).round() as i32).or_default() += t.area;
    }
    let mut bands: Vec<_> = bands.into_iter().collect();
    bands.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut heights = Vec::new();
    if let Some(&(_, largest)) = bands.first() {
        for &(half_yards, area) in &bands {
            if area < (largest * 0.02).max(4.0).min(largest) || heights.len() == 24 {
                break;
            }
            let height = half_yards as f32 * 0.5;
            if heights.iter().all(|z: &f32| (z - height).abs() >= 2.5) {
                heights.push(height);
            }
        }
    } else if let Some(lowest) = triangles.iter().map(|t| t.z_min).min_by(f32::total_cmp) {
        heights.push(lowest);
    }

    heights.sort_unstable_by(f32::total_cmp);
    let mut paths: Vec<_> = heights.iter().map(|_| PathBuilder::new()).collect();
    for triangle in triangles {
        let lower = nearest(&heights, triangle.z_min);
        let upper = nearest(&heights, triangle.z_max);
        for index in [Some(lower), (upper != lower).then_some(upper)]
            .into_iter()
            .flatten()
        {
            let [a, b, c] = triangle.points;
            let path = &mut paths[index];
            path.move_to(a[0], a[1]);
            path.line_to(b[0], b[1]);
            path.line_to(c[0], c[1]);
            path.close();
        }
    }
    heights
        .into_iter()
        .zip(paths)
        .filter_map(|(height, path)| {
            Some(Floor {
                height,
                path: path.finish()?,
            })
        })
        .collect()
}

fn nearest(heights: &[f32], z: f32) -> usize {
    heights
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - z).abs().total_cmp(&(*b - z).abs()))
        .map_or(0, |(i, _)| i)
}

#[derive(Clone, Copy)]
struct Foot {
    local: [f32; 2],
    height: f32,
    floor: usize,
}

struct ArtTile {
    floor: usize,
    corner: [f32; 2],
    image: Pixmap,
}

pub(super) struct Building {
    place: Placement,
    wmo: u32,
    group_boxes: Vec<Option<[f32; 3]>>,
    triangles: Vec<Triangle>,
    floors: Vec<Floor>,
    foot: Option<Foot>,
    art: Vec<ArtTile>,
}

impl Building {
    fn load(
        place: Placement,
        read: &mut impl FnMut(u32) -> Result<Option<Vec<u8>>, String>,
    ) -> Result<Option<Self>, String> {
        let Some(root) = read(place.fid)? else {
            return Ok(None);
        };
        let Some(header) = chunk(&root, b"DHOM").filter(|h| h.len() >= 36) else {
            return Ok(None);
        };
        let count = word(&header[4..8]) as usize;
        let (Some(info), Some(ids)) = (chunk(&root, b"IGOM"), chunk(&root, b"DIFG")) else {
            return Ok(None);
        };
        if count == 0 || count > 1024 || info.len() != count * 32 || ids.len() < count * 4 {
            return Ok(None);
        }
        let mut triangles = Vec::new();
        let mut group_boxes = vec![None; count];
        for (i, (group, fid)) in info.chunks_exact(32).zip(ids.chunks_exact(4)).enumerate() {
            let fid = word(fid);
            if fid == 0 || word(&group[..4]) & 0x2000 == 0 {
                continue;
            }
            let Some([min, _]) = bounds(&group[4..28]) else {
                continue;
            };
            if let Some(data) = read(fid)?
                && let Some(faces) = group_triangles(&data, MAX_TRIANGLES - triangles.len())
                && !faces.is_empty()
            {
                triangles.extend(faces);
                group_boxes[i] = Some(min);
            }
        }
        let floors = floors(&triangles);
        if floors.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            place,
            wmo: word(&header[32..36]),
            group_boxes,
            triangles,
            floors,
            foot: None,
            art: Vec::new(),
        }))
    }

    fn track(&mut self, player: WorldPoint) -> bool {
        let local = self.place.local(player);
        let previous = self.foot;
        if previous.is_some_and(|foot| foot.local == local) {
            return true;
        }
        let nearby = previous.filter(|foot| {
            f64::from((foot.local[0] - local[0]).hypot(foot.local[1] - local[1])) * self.place.scale
                <= 8.0
        });
        let height = self
            .triangles
            .iter()
            .filter_map(|triangle| {
                let (z, inside) = triangle.sample(local);
                if !inside {
                    return None;
                }
                let Some(foot) = nearby else {
                    return Some((false, z, z));
                };
                let (previous_z, was_inside) = triangle.sample(foot.local);
                let delta = z - foot.height;
                let continuous_ramp = triangle.z_max - triangle.z_min > 0.15
                    && delta.abs() > 0.025
                    && (previous_z - foot.height).abs() <= 0.18;
                let tread = !was_inside && (0.08..=0.55).contains(&delta);
                let follows_stairs = continuous_ramp || tread;
                Some((follows_stairs, delta.abs(), z))
            })
            .min_by(|a, b| b.0.cmp(&a.0).then(a.1.total_cmp(&b.1)))
            .map(|(_, _, z)| z);
        self.foot = height.map(|height| Foot {
            local,
            height,
            floor: self.floor_at(height),
        });
        self.foot.is_some()
    }

    fn floor_at(&self, height: f32) -> usize {
        self.floors
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                (a.height - height)
                    .abs()
                    .total_cmp(&(b.height - height).abs())
            })
            .map_or(0, |(i, _)| i)
    }

    fn load_art(&mut self, read: &mut impl FnMut(u32) -> Result<Option<Vec<u8>>, String>) {
        let group_boxes = std::mem::take(&mut self.group_boxes);
        if group_boxes.is_empty() {
            return;
        }
        let Ok(Some(data)) = read(WMO_MINIMAP_TEXTURE) else {
            return;
        };
        let mut tiles = Vec::new();
        if db2::rows(&data, [0, 1, 2, 3], |_, row| {
            if row.parent == Some(self.wmo) && tiles.len() < MAX_ART_TILES {
                tiles.push(row.values);
            }
            Ok(())
        })
        .is_err()
        {
            return;
        }
        for [group, x, y, fid] in tiles {
            let Ok(group) = usize::try_from(group) else {
                continue;
            };
            let Some(Some([left, bottom, z])) = group_boxes.get(group).copied() else {
                continue;
            };
            let y = if y >= 256 { y - 256 } else { y };
            if !(0..64).contains(&x)
                || !(0..64).contains(&y)
                || !(1..=i64::from(u32::MAX)).contains(&fid)
            {
                continue;
            }
            if let Ok(Some(data)) = read(fid as u32)
                && let Some(image) = texture(&data)
            {
                self.art.push(ArtTile {
                    floor: self.floor_at(z),
                    corner: [left + x as f32 * 128.0, bottom + y as f32 * 128.0],
                    image,
                });
            }
        }
    }

    pub(super) fn draw(
        &self,
        mut projection: MapProjection,
        width: u32,
        height: u32,
        room_zoom: Option<f64>,
    ) -> Option<(Pixmap, FloorId, MapProjection)> {
        let index = self.foot?.floor;
        let path = &self.floors[index].path;
        if let Some(zoom) = room_zoom {
            let bounds = path.bounds();
            let (w, h) = (f64::from(bounds.width()), f64::from(bounds.height()));
            let (sin, cos) = (self.place.sin.abs(), self.place.cos.abs());
            let world_width = (w * sin + h * cos) * self.place.scale;
            let world_height = (w * cos + h * sin) * self.place.scale;
            let aspect = projection.width / projection.height;
            let span = (world_width + 8.0).max((world_height + 8.0) * aspect);
            projection = projection.with_width(span.clamp(24.0, 240.0) / zoom);
            if span <= projection.width {
                let center = self.place.world(
                    f64::from(bounds.left()) + w / 2.0,
                    f64::from(bounds.top()) + h / 2.0,
                    projection.player.continent,
                );
                projection.center.north += center.north - projection.player.north;
                projection.center.west += center.west - projection.player.west;
            }
        }
        let mut image = Pixmap::new(width, height)?;
        let project = |x, y| {
            let (u, v) = projection.project(self.place.world(x, y, projection.player.continent));
            [
                (u * f64::from(width)) as f32,
                (v * f64::from(height)) as f32,
            ]
        };
        let [x, y] = project(0.0, 0.0);
        let [right, down] = project(1.0, 0.0);
        let [along, across] = project(0.0, 1.0);
        let (sx, ky, kx, sy) = (right - x, down - y, along - x, across - y);
        let transform = Transform::from_row(sx, ky, kx, sy, x, y);
        let mut paint = Paint::default();
        paint.set_color_rgba8(133, 115, 83, 255);
        let stroke = Stroke {
            width: 0.35,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        image.stroke_path(path, &paint, &stroke, transform, None);
        paint.set_color_rgba8(204, 189, 156, 255);
        image.fill_path(path, &paint, FillRule::Winding, transform, None);
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..PixmapPaint::default()
        };
        for tile in self.art.iter().filter(|tile| tile.floor == index) {
            let [left, bottom] = tile.corner;
            let [x, y] = project(
                f64::from(left),
                f64::from(bottom) + f64::from(tile.image.height()) / 2.0,
            );
            image.draw_pixmap(
                0,
                0,
                tile.image.as_ref(),
                &paint,
                Transform::from_row(sx * 0.5, ky * 0.5, -kx * 0.5, -sy * 0.5, x, y),
                None,
            );
        }
        Some((
            image,
            FloorId(self.place.fid, self.place.uid, index),
            projection,
        ))
    }
}

fn texture(data: &[u8]) -> Option<Pixmap> {
    let width = word(data.get(12..16)?);
    let height = word(data.get(16..20)?);
    if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
        return None;
    }
    let pixbuf = pixels::blp(data).ok()?;
    let mut texture = Pixmap::new(width, height)?;
    let bytes = pixbuf.read_pixel_bytes();
    let rows = bytes.chunks(pixbuf.rowstride() as usize);
    for (row, output) in rows.zip(texture.pixels_mut().chunks_exact_mut(width as usize)) {
        for (rgba, pixel) in row.chunks_exact(4).zip(output) {
            *pixel = ColorU8::from_rgba(rgba[0], rgba[1], rgba[2], rgba[3]).premultiply();
        }
    }
    Some(texture)
}

fn chunk<'a>(data: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    chunks(data).find_map(|chunk| {
        let (name, body) = chunk.ok()?;
        (name == tag).then_some(body)
    })
}

fn bounds(bytes: &[u8]) -> Option<[[f32; 3]; 2]> {
    let lo = point(&bytes[..12])?;
    let hi = point(&bytes[12..24])?;
    lo.iter()
        .zip(hi)
        .all(|(&lo, hi)| lo <= hi)
        .then_some([lo, hi])
}

fn point(bytes: &[u8]) -> Option<[f32; 3]> {
    let value = std::array::from_fn(|i| f32::from_bits(word(&bytes[i * 4..i * 4 + 4])));
    value
        .iter()
        .all(|n| (-65_536.0..=65_536.0).contains(n))
        .then_some(value)
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes.try_into().unwrap())
}

fn half(bytes: &[u8]) -> u16 {
    u16::from_le_bytes(bytes.try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_floor_keeps_player_in_view_and_tracks_stairs_above_ground() {
        let place = Placement {
            fid: 1,
            uid: 2,
            origin: [0., 0.],
            bounds: [[0.; 3]; 2],
            sin: 0.,
            cos: 1.,
            scale: 1.,
        };
        let triangles: Vec<_> = [
            [[0., 0., 0.], [400., 0., 0.], [0., 40., 0.]],
            [[0., 0., 0.], [12., 0., 6.], [12., 10., 6.]],
            [[12., 0., 6.], [60., 0., 6.], [12., 40., 6.]],
        ]
        .map(|points| Triangle::from_walkable_face(points).unwrap())
        .into();
        let mut building = Building {
            place,
            wmo: 1,
            group_boxes: vec![],
            floors: floors(&triangles),
            triangles,
            foot: None,
            art: vec![],
        };
        let player = place.world(0., 0., 0);
        assert!(building.track(player));
        let map = MapProjection {
            center: player,
            player,
            rect: None,
            width: 400.,
            height: 300.,
        };
        let (_, floor, projected) = building.draw(map, 320, 240, Some(1.)).unwrap();
        assert_eq!(floor.2, 0);
        assert_eq!(projected.player(), (0.5, 0.5));
        for x in 1..=14 {
            assert!(building.track(place.world(f64::from(x), 0., 0)));
        }
        assert_eq!(building.foot.unwrap().floor, 1);
    }
}

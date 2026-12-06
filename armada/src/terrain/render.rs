use super::{FrameResult, MAP_DB2, MapFrame, MapRequest, RgbaImage, WorldPoint};
use crate::art::{db2, pixels};
use gdk_pixbuf::{Colorspace, InterpType, Pixbuf};
use glib::Bytes;
use std::collections::{HashMap, VecDeque};

const MAP_WDT_FIELD: usize = 21;
const ADT_YARDS: f64 = 533.33333;
const GRID: i32 = 64;
const TILE_PX: i32 = 512;

#[derive(Default)]
pub(super) struct Terrain {
    wdts: Option<HashMap<u32, u32>>,
    indices: HashMap<u32, Vec<u32>>,
    tiles: VecDeque<(u32, Pixbuf)>,
}

impl Terrain {
    fn index(
        &mut self,
        continent: u32,
        read: &mut impl FnMut(u32) -> Result<Option<Vec<u8>>, String>,
    ) -> Result<Option<&[u32]>, String> {
        if self.wdts.is_none() {
            let data = read(MAP_DB2)?.ok_or("Map.db2 is unavailable")?;
            let mut wdts = HashMap::new();
            db2::rows(&data, [MAP_WDT_FIELD], |id, row| {
                wdts.insert(id, row.values[0] as u32);
                Ok(())
            })
            .map_err(|err| format!("Read Map.db2: {err}"))?;
            self.wdts = Some(wdts);
        }
        let wdts = self.wdts.as_ref().unwrap();
        let Some(&fid) = wdts.get(&continent).filter(|&&fid| fid != 0) else {
            return Ok(None);
        };
        if let std::collections::hash_map::Entry::Vacant(entry) = self.indices.entry(continent) {
            let Some(data) = read(fid)? else {
                return Ok(None);
            };
            let tiles =
                maid(&data).map_err(|err| format!("Read WDT for continent {continent}: {err}"))?;
            entry.insert(tiles);
        }
        Ok(Some(&self.indices[&continent]))
    }

    fn tile(
        &mut self,
        fid: u32,
        read: &mut impl FnMut(u32) -> Result<Option<Vec<u8>>, String>,
    ) -> Result<Option<Pixbuf>, String> {
        if let Some(i) = self.tiles.iter().position(|(id, _)| *id == fid) {
            let entry = self.tiles.remove(i).unwrap();
            let image = entry.1.clone();
            self.tiles.push_back(entry);
            return Ok(Some(image));
        }
        let Some(data) = read(fid)? else {
            return Ok(None);
        };
        let image =
            pixels::blp(&data).map_err(|err| format!("Decode minimap tile {fid}: {err}"))?;
        let bytes = image.read_pixel_bytes();
        let stride = image.rowstride() as usize;
        let width = image.width() as usize;
        let height = image.height() as usize;
        let mut opaque = Vec::with_capacity(width * height * 4);
        for row in 0..height {
            for pixel in bytes[row * stride..row * stride + width * 4].chunks_exact(4) {
                opaque.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
            }
        }
        let image = Pixbuf::from_bytes(
            &Bytes::from_owned(opaque),
            Colorspace::Rgb,
            true,
            8,
            width as i32,
            height as i32,
            (width * 4) as i32,
        );
        let image = if image.width() == TILE_PX && image.height() == TILE_PX {
            image
        } else {
            image
                .scale_simple(TILE_PX, TILE_PX, InterpType::Bilinear)
                .ok_or("Resize minimap tile")?
        };
        self.tiles.push_back((fid, image.clone()));
        if self.tiles.len() > 24 {
            self.tiles.pop_front();
        }
        Ok(Some(image))
    }

    pub(super) fn render(
        &mut self,
        request: MapRequest,
        read: &mut impl FnMut(u32) -> Result<Option<Vec<u8>>, String>,
    ) -> FrameResult {
        if !request.offset.0.is_finite() || !request.offset.1.is_finite() {
            return Err("Invalid terrain pan".into());
        }
        let Some((player, rect)) = request.projection()? else {
            return Ok(None);
        };
        let width = request.width;
        let height = request.height;
        let span_x = request.yards_across;
        let yards_per_pixel = span_x / f64::from(width);
        let span_y = yards_per_pixel * f64::from(height);
        if !(0.0 < span_x && span_x <= 4.0 * ADT_YARDS && span_y <= 4.0 * ADT_YARDS) {
            return Err("Terrain viewport must cover at most four ADTs along each axis".into());
        }
        let center = WorldPoint {
            west: player.west + request.offset.0 * span_x,
            north: player.north + request.offset.1 * span_y,
            ..player
        };
        let col = f64::from(GRID) / 2.0 - center.west / ADT_YARDS;
        let row = f64::from(GRID) / 2.0 - center.north / ADT_YARDS;
        if !(0.0..f64::from(GRID)).contains(&col) || !(0.0..f64::from(GRID)).contains(&row) {
            return Ok(None);
        }
        let dx = span_x / (2.0 * ADT_YARDS);
        let dy = span_y / (2.0 * ADT_YARDS);
        let (left, top, right, bottom) = (col - dx, row - dy, col + dx, row + dy);
        let (c0, r0, c1, r1) = (
            left.floor() as i32,
            top.floor() as i32,
            right.ceil() as i32,
            bottom.ceil() as i32,
        );
        let Some(index) = self.index(center.continent, read)? else {
            return Ok(None);
        };
        let mut visible = Vec::new();
        for row in r0.max(0)..r1.min(GRID) {
            for col in c0.max(0)..c1.min(GRID) {
                let fid = index[(row * GRID + col) as usize];
                if fid != 0 {
                    visible.push((col, row, fid));
                }
            }
        }

        let mut canvas = None;
        for (col, row, fid) in visible {
            let Some(tile) = self.tile(fid, read)? else {
                continue;
            };
            if canvas.is_none() {
                canvas = Pixbuf::new(
                    Colorspace::Rgb,
                    true,
                    8,
                    (c1 - c0) * TILE_PX,
                    (r1 - r0) * TILE_PX,
                );
                canvas.as_ref().ok_or("Allocate terrain canvas")?.fill(0);
            }
            tile.copy_area(
                0,
                0,
                TILE_PX,
                TILE_PX,
                canvas.as_ref().unwrap(),
                (col - c0) * TILE_PX,
                (row - r0) * TILE_PX,
            );
        }
        let Some(canvas) = canvas else {
            return Ok(None);
        };
        let image =
            Pixbuf::new(Colorspace::Rgb, true, 8, width, height).ok_or("Allocate terrain frame")?;
        image.fill(0);
        let scale = ADT_YARDS / (f64::from(TILE_PX) * yards_per_pixel);
        canvas.scale(
            &image,
            0,
            0,
            width,
            height,
            -(left - f64::from(c0)) * f64::from(TILE_PX) * scale,
            -(top - f64::from(r0)) * f64::from(TILE_PX) * scale,
            scale,
            scale,
            InterpType::Bilinear,
        );
        Ok(Some(MapFrame {
            image: RgbaImage::from_pixbuf(image),
            map_id: request.map_id,
            center,
            player,
            rect,
            yards_per_pixel,
        }))
    }
}

fn maid(mut wdt: &[u8]) -> Result<Vec<u32>, &'static str> {
    const ENTRIES: usize = (GRID * GRID) as usize;
    while !wdt.is_empty() {
        let (header, rest) = wdt
            .split_at_checked(8)
            .ok_or("Truncated WDT chunk header")?;
        let size = u32::from_le_bytes(header[4..].try_into().unwrap()) as usize;
        let (chunk, rest) = rest.split_at_checked(size).ok_or("Truncated WDT chunk")?;
        if &header[..4] == b"DIAM" {
            if size != ENTRIES * 32 {
                return Err("Invalid WDT MAID size");
            }
            return Ok(chunk
                .chunks_exact(32)
                .map(|entry| u32::from_le_bytes(entry[28..].try_into().unwrap()))
                .collect());
        }
        wdt = rest;
    }
    Ok(vec![0; ENTRIES])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn minimap_range_changes_actual_terrain_and_marker_projection() {
        let tile = Pixbuf::new(Colorspace::Rgb, true, 8, TILE_PX, TILE_PX).unwrap();
        tile.fill(0x46723fff);
        let mut terrain = Terrain {
            wdts: Some(HashMap::from([(0, 1)])),
            indices: HashMap::from([(0, vec![2; (GRID * GRID) as usize])]),
            tiles: VecDeque::from([(2, tile)]),
        };
        let place = json!({
            "mapID":27,"x":0.5,"y":0.5,
            "rect":{"c":0,"t":100,"b":-100,"l":100,"r":-100}
        });
        let request = MapRequest::from_map(&place, 300, 200).unwrap();
        for yards in [20, 30, 40, 60, 80, 120, 160, 250, 400, 600, 1000, 1600] {
            let frame = terrain
                .render(request.with_minimap_range(yards), &mut |_| {
                    panic!("test seeded terrain")
                })
                .unwrap()
                .unwrap();
            assert_eq!(frame.image.width(), 300);
            assert_eq!(frame.image.height(), 200);
            assert_eq!(frame.yards_per_pixel, f64::from(yards) / 300.0);
            let (x, y) = frame.marker_pixel(0.51, 0.5).unwrap();
            assert!((x - (150.0 + 600.0 / f64::from(yards))).abs() < 0.001);
            assert_eq!(y, 100.0);
        }
        let room = terrain
            .render(request.with_view(1.0, 0.0, 0.0), &mut |_| {
                panic!("test seeded terrain")
            })
            .unwrap()
            .unwrap();
        assert_eq!(room.yards_per_pixel, 400.0 / 300.0);
    }
}

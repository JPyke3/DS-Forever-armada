use super::{
    FrameResult, Framing, MAP_DB2, MINIMAP_MAX_PX, MapFrame, MapRequest, RgbaImage, minimap_width,
};
use crate::art::{db2, pixels};
use gdk_pixbuf::{Colorspace, InterpType, Pixbuf};
use glib::Bytes;
use std::collections::{HashMap, VecDeque};

const MAP_WDT_FIELD: usize = 21;
const ADT_YARDS: f64 = 533.33333;
const MAX_SPAN: f64 = 4.0 * ADT_YARDS;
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
        let Some(mut projection) = request.projection()? else {
            return Ok(None);
        };
        if !(0.0 < projection.width && projection.width.max(projection.height) <= MAX_SPAN) {
            return Err("Terrain viewport must cover at most four ADTs along each axis".into());
        }
        let (mut width, mut height) = (request.width, request.height);
        if let Framing::Minimap(zoom) = request.framing
            && let Some(wider) = zoom.step(1)
        {
            let max_width = MAX_SPAN / (projection.height / projection.width).max(1.0);
            let coverage =
                minimap_width(wider, projection.rect).min(max_width.max(projection.width));
            let factor = coverage / projection.width;
            projection = projection.with_width(coverage);
            let pixels = factor.min(MINIMAP_MAX_PX / f64::from(width.max(height)));
            width = (f64::from(width) * pixels).round() as i32;
            height = (f64::from(height) * pixels).round() as i32;
        }
        let center = projection.center;
        let col = f64::from(GRID) / 2.0 - center.west / ADT_YARDS;
        let row = f64::from(GRID) / 2.0 - center.north / ADT_YARDS;
        if !(0.0..f64::from(GRID)).contains(&col) || !(0.0..f64::from(GRID)).contains(&row) {
            return Ok(None);
        }
        let dx = projection.width / (2.0 * ADT_YARDS);
        let dy = projection.height / (2.0 * ADT_YARDS);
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
        let scale_x = f64::from(width) * ADT_YARDS / (projection.width * f64::from(TILE_PX));
        let scale_y = f64::from(height) * ADT_YARDS / (projection.height * f64::from(TILE_PX));
        canvas.scale(
            &image,
            0,
            0,
            width,
            height,
            -(left - f64::from(c0)) * f64::from(TILE_PX) * scale_x,
            -(top - f64::from(r0)) * f64::from(TILE_PX) * scale_y,
            scale_x,
            scale_y,
            InterpType::Bilinear,
        );
        Ok(Some(MapFrame {
            image: RgbaImage::from_pixbuf(image),
            map_id: request.map_id,
            projection,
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
    use crate::terrain::MinimapZoom;
    use serde_json::json;

    #[test]
    fn minimap_covers_the_next_range_and_keeps_terrain_and_markers_aligned() {
        let tile = Pixbuf::new(Colorspace::Rgb, true, 8, TILE_PX, TILE_PX).unwrap();
        tile.fill(0x46723fff);
        let east = Pixbuf::new(Colorspace::Rgb, true, 8, TILE_PX, TILE_PX).unwrap();
        east.fill(0x193a70ff);
        let mut index = vec![2; (GRID * GRID) as usize];
        for row in index.chunks_exact_mut(GRID as usize) {
            row[(GRID / 2) as usize..].fill(3);
        }
        let mut terrain = Terrain {
            wdts: Some(HashMap::from([(0, 1)])),
            indices: HashMap::from([(0, index)]),
            tiles: VecDeque::from([(2, tile), (3, east)]),
        };
        let place = json!({
            "mapID":27,"x":0.4985,"y":0.5,
            "rect":{"c":0,"t":1000,"b":-1000,"l":1000,"r":-1000}
        });
        for yards in [20, 30, 40, 60, 80, 120, 160, 250, 400, 600, 1000, 1600] {
            let zoom = MinimapZoom::try_from(yards).unwrap();
            let visible = f64::from(yards);
            let wider = f64::from(zoom.step(1).unwrap_or(zoom).yards());
            let frame = terrain
                .render(
                    MapRequest::minimap(&place, 1080, 720, zoom).unwrap(),
                    &mut |_| panic!("test seeded terrain"),
                )
                .unwrap()
                .unwrap();
            let iced::widget::image::Handle::Rgba {
                width,
                height,
                pixels,
                ..
            } = frame.image.handle()
            else {
                panic!("expected raster terrain");
            };
            assert_eq!(width, (1080.0 * wider / visible).min(1600.0).round() as u32);
            assert_eq!(frame.projection.width(), wider);
            let (x, y) = frame
                .projection
                .with_width(visible)
                .marker(0.5, 0.5)
                .unwrap();
            assert!((x * 900.0 - (450.0 + 2700.0 / visible)).abs() < 0.001);
            assert_eq!(y, 0.5);
            let tile_edge = ((0.5 + 3.0 / wider) * f64::from(width)) as usize;
            let texel_width =
                (ADT_YARDS * f64::from(width) / (wider * f64::from(TILE_PX))).ceil() as usize + 1;
            let pixel = |x| {
                let offset = ((height as usize / 2) * width as usize + x) * 4;
                &pixels[offset..offset + 4]
            };
            assert_eq!(pixel(0), &[0x46, 0x72, 0x3f, 0xff]);
            assert_eq!(pixel(tile_edge - texel_width), &[0x46, 0x72, 0x3f, 0xff]);
            assert_eq!(pixel(tile_edge + texel_width), &[0x19, 0x3a, 0x70, 0xff]);
            assert_eq!(pixel(width as usize - 1), &[0x19, 0x3a, 0x70, 0xff]);
        }
        let tall = terrain
            .render(
                MapRequest::minimap(&place, 300, 900, MinimapZoom::try_from(600).unwrap()).unwrap(),
                &mut |_| panic!("test seeded terrain"),
            )
            .unwrap()
            .unwrap();
        assert!((tall.projection.height - MAX_SPAN).abs() < 0.001);
        assert!(tall.projection.width() > 600.0 && tall.projection.width() < 1000.0);

        let room = terrain
            .render(
                MapRequest::room(&place, 300, 200, 1.0, (0.0, 0.0)).unwrap(),
                &mut |_| panic!("test seeded terrain"),
            )
            .unwrap()
            .unwrap();
        assert_eq!(room.projection.width, 400.0);
    }
}

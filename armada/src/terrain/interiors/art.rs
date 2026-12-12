use super::model::{Bounds, Model, Raster, premultiplied};
use crate::art::{db2, pixels};
use std::collections::HashMap;
use tiny_skia::IntSize;

const WMO_MINIMAP_DB2: u32 = 1323241;
const ART_BYTES: usize = 8 << 20;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Tile {
    group: u16,
    y: u8,
    x: u8,
    fid: u32,
}

pub(super) struct Index(HashMap<u32, Vec<Tile>>);

impl Index {
    pub fn load(read: &mut impl FnMut(u32) -> Result<Option<Vec<u8>>, String>) -> Option<Self> {
        let data = read(WMO_MINIMAP_DB2).ok()??;
        let mut by_wmo = HashMap::<_, Vec<_>>::new();
        db2::related_rows(&data, [0, 1, 2, 3], |_, row| {
            let [group, x, y, fid] = row.values;
            let y = if y >= 256 { y - 256 } else { y };
            let tile = Tile {
                group: u16::try_from(group).map_err(|_| "Invalid WMO group index")?,
                x: u8::try_from(x).map_err(|_| "Invalid WMO block x")?,
                y: u8::try_from(y).map_err(|_| "Invalid WMO block y")?,
                fid: u32::try_from(fid).map_err(|_| "Invalid WMO texture ID")?,
            };
            if let Some(wmo) = row.parent.filter(|_| tile.fid != 0) {
                by_wmo.entry(wmo).or_default().push(tile);
            }
            Ok(())
        })
        .ok()?;
        for tiles in by_wmo.values_mut() {
            tiles.sort_unstable();
            tiles.dedup();
        }
        Some(Self(by_wmo))
    }

    pub fn apply(
        &self,
        model: &mut Model,
        read: &mut impl FnMut(u32) -> Result<Option<Vec<u8>>, String>,
    ) {
        let Some(tiles) = self.0.get(&model.wmo) else {
            return;
        };
        let mut bytes = 0;
        for tile in tiles
            .iter()
            .filter(|tile| model.art_groups.contains_key(&tile.group))
            .take(64)
        {
            let [gx, gy, gz, ..] = model.art_groups[&tile.group];
            let floor = model.floor(gz);
            let level = &mut model.levels[floor];
            let x = gx + f64::from(tile.x) * 128.0;
            let y = gy + f64::from(tile.y) * 128.0;
            let b = level.plan.bounds;
            if ![x, y].into_iter().all(f64::is_finite)
                || x > b.1
                || y > b.3
                || x + 128.0 < b.0
                || y + 128.0 < b.2
            {
                continue;
            }
            let Ok(Some(data)) = read(tile.fid) else {
                continue;
            };
            let Some(width) = data
                .get(12..16)
                .map(|v| u32::from_le_bytes(v.try_into().unwrap()))
            else {
                continue;
            };
            let Some(height) = data
                .get(16..20)
                .map(|v| u32::from_le_bytes(v.try_into().unwrap()))
            else {
                continue;
            };
            if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
                continue;
            }
            let size = IntSize::from_wh(width, height).unwrap();
            let len = width as usize * height as usize * 4;
            if bytes + len > ART_BYTES {
                break;
            }
            let Ok(pix) = pixels::blp(&data) else {
                continue;
            };
            let pixel_bytes = pix.read_pixel_bytes();
            let rgba = pixel_bytes
                .chunks(pix.rowstride() as usize)
                .take(height as usize)
                .flat_map(|row| row[..width as usize * 4].iter().copied())
                .collect();
            if let Some(image) = premultiplied(rgba, size) {
                level.art.push(Raster {
                    bounds: Bounds(
                        x,
                        x + f64::from(width) / 2.0,
                        y,
                        y + f64::from(height) / 2.0,
                    ),
                    image,
                });
                bytes += len;
            }
        }
    }
}

use super::Names;
use serde::Deserialize;
use std::collections::HashMap;

pub(crate) struct Dungeon {
    pub map: u32,
    pub name: String,
    pub areas: Vec<u32>,
    pub levels: Option<[i64; 2]>,
    pub bosses: Vec<String>,
    pub floors: Vec<Floor>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Picture {
    Client(u32),
    Reyes(&'static str),
    Diagram,
}

pub(crate) struct Floor {
    pub label: String,
    pub subzones: Vec<String>,
    pub picture: Picture,
    pub pins: Vec<(usize, f64, f64)>,
    pub bounds: Option<[f64; 4]>,
}

impl Floor {
    pub(crate) fn project(&self, north: f64, west: f64) -> Option<(f64, f64)> {
        let [top, bottom, left, right] = self.bounds?;
        let x = (left - west) / (left - right);
        let y = (top - north) / (top - bottom);
        ((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)).then_some((x, y))
    }
}

#[derive(Deserialize)]
struct Table {
    dungeons: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    id: String,
    qz: Vec<u32>,
    lv: Option<[i64; 2]>,
    floors: Vec<Wing>,
    bosses: Vec<Boss>,
}
#[derive(Deserialize)]
struct Wing {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    w: Vec<u32>,
}
#[derive(Deserialize)]
struct Boss {
    n: String,
    f: String,
    pin: Pin,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Pin {
    Placed { x: f64, y: f64, z: Option<f64> },
    Unplaced(serde::de::IgnoredAny),
}

#[derive(Deserialize)]
pub(super) struct Recipe {
    pub dungeons: HashMap<u32, Plan>,
}
#[derive(Deserialize)]
pub(super) struct Plan {
    pub floors: Vec<Sheet>,
    hand: Option<Hand>,
}
#[derive(Deserialize)]
struct Hand {
    n: usize,
    at: Vec<(usize, u32, f64, f64)>,
}
#[derive(Deserialize)]
pub(super) struct Sheet {
    pub ui: u32,
    pub w: i32,
    pub h: i32,
    pub tile: i32,
    pub tiles: Vec<(i32, i32, u32)>,
    #[serde(rename = "box")]
    bounds: [f64; 4],
    wmo: Vec<u32>,
    #[serde(default)]
    g: Vec<[f64; 6]>,
}

impl Recipe {
    pub(super) fn resolve(&self, names: &Names, data: &[u8]) -> Result<Vec<Dungeon>, String> {
        let table: Table = serde_json::from_slice(data).map_err(|e| e.to_string())?;
        let mut entries = HashMap::new();
        for entry in table.dungeons {
            if let Some(&map) = entry.qz.iter().find_map(|area| names.areas.get(area)) {
                entries.insert(map, entry);
            }
        }
        let mut result = Vec::new();
        for (&map, name) in &names.maps {
            let entry = entries.remove(&map);
            let floors = if let Some(plan) = self.dungeons.get(&map) {
                plan.resolve(names, entry.as_ref())
            } else if let Some(entry) = &entry {
                entry.floors(names)
            } else {
                Vec::new()
            };
            let mut dungeon = Dungeon {
                map,
                name: name.clone(),
                floors,
                areas: Vec::new(),
                levels: None,
                bosses: Vec::new(),
            };
            if let Some(entry) = entry {
                dungeon.areas = entry.qz;
                dungeon.levels = entry.lv;
                dungeon.bosses = entry.bosses.into_iter().map(|b| b.n).collect();
            }
            result.push(dungeon);
        }
        Ok(result)
    }
}

fn subzones(names: &Names, ids: &[u32]) -> Vec<String> {
    ids.iter()
        .filter_map(|id| names.rooms.get(id).cloned())
        .collect()
}

impl Plan {
    fn resolve(&self, names: &Names, entry: Option<&Entry>) -> Vec<Floor> {
        let wings = entry.map_or(&[][..], |e| e.floors.as_slice());
        let mut floors = Vec::new();
        let mut matches = Vec::new();
        for sheet in &self.floors {
            let mut shared: Vec<_> = wings
                .iter()
                .map(|wing| {
                    let count = wing.w.iter().filter(|key| sheet.wmo.contains(key)).count();
                    (count, wing)
                })
                .filter(|(count, _)| *count > 0)
                .collect();
            shared.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
            let label = shared
                .first()
                .map_or_else(String::new, |(_, wing)| wing.name.clone());
            matches.push(shared);
            floors.push(Floor {
                label,
                subzones: subzones(names, &sheet.wmo),
                picture: Picture::Client(sheet.ui),
                pins: Vec::new(),
                bounds: Some(sheet.bounds),
            });
        }
        let Some(entry) = entry else { return floors };
        // Resolve stacked rooms by their smallest containing volume, then by wing and map area.
        for (index, boss) in entry.bosses.iter().enumerate() {
            if let Some(&(_, ui, x, y)) = self
                .hand
                .as_ref()
                .filter(|h| h.n == entry.bosses.len())
                .and_then(|h| h.at.iter().find(|(n, ..)| *n == index + 1))
            {
                if let Some(floor) = floors.iter_mut().find(|f| f.picture == Picture::Client(ui)) {
                    floor.pins.push((index, x, y));
                }
                continue;
            }
            let Pin::Placed { x, y, z } = boss.pin else {
                continue;
            };
            let mut candidates = Vec::new();
            for (i, sheet) in self.floors.iter().enumerate() {
                let Some(point) = floors[i].project(x, y) else {
                    continue;
                };
                let volume = z.and_then(|z| sheet.room_volume(x, y, z));
                let related =
                    matches[i].is_empty() || matches[i].iter().any(|(_, w)| w.id == boss.f);
                let [top, bottom, left, right] = sheet.bounds;
                let rank = if volume.is_some() {
                    0
                } else if related {
                    1
                } else {
                    2
                };
                candidates.push((
                    i,
                    point,
                    rank,
                    volume.unwrap_or((top - bottom) * (left - right)),
                ));
            }
            if let Some(&(_, _, best, score)) = candidates
                .iter()
                .min_by(|a, b| a.2.cmp(&b.2).then_with(|| a.3.total_cmp(&b.3)))
            {
                for (i, (x, y), rank, size) in candidates {
                    if rank == best && size <= score * 1.01 {
                        floors[i].pins.push((index, x, y));
                    }
                }
            }
        }
        for (i, shared) in matches.iter().enumerate() {
            if let Some((_, wing)) = shared.first() {
                floors[i].subzones.extend(subzones(names, &wing.w));
                if matches
                    .iter()
                    .filter(|m| m.first().is_some_and(|(_, w)| w.id == wing.id))
                    .count()
                    > 1
                {
                    floors[i].label.push_str(&format!(" {}", i + 1));
                }
            }
        }
        floors
    }
}

impl Sheet {
    fn room_volume(&self, x: f64, y: f64, z: f64) -> Option<f64> {
        self.g
            .iter()
            .filter(|r| {
                [x, y, z]
                    .into_iter()
                    .zip(r.chunks_exact(2))
                    .all(|(v, b)| (b[0] - 3.0..=b[1] + 3.0).contains(&v))
            })
            .map(|r| (r[1] - r[0]) * (r[3] - r[2]) * (r[5] - r[4]))
            .min_by(f64::total_cmp)
    }
}

impl Entry {
    fn floors(&self, names: &Names) -> Vec<Floor> {
        self.floors
            .iter()
            .map(|wing| {
                let mut floor = Floor {
                    label: wing.name.clone(),
                    subzones: subzones(names, &wing.w),
                    picture: Picture::Diagram,
                    pins: Vec::new(),
                    bounds: None,
                };
                if let Some((file, defaults)) = reyes(&self.id) {
                    floor.picture = Picture::Reyes(file);
                    for (i, boss) in self.bosses.iter().enumerate() {
                        if let Some(&(_, x, y)) =
                            defaults.iter().find(|(name, _, _)| *name == boss.n)
                        {
                            floor.pins.push((i, x, y));
                        }
                    }
                    return floor;
                }
                let points: Vec<_> = self
                    .bosses
                    .iter()
                    .enumerate()
                    .filter_map(|(i, boss)| {
                        if boss.f == wing.id
                            && let Pin::Placed { x, y, .. } = boss.pin
                        {
                            Some((i, x, y))
                        } else {
                            None
                        }
                    })
                    .collect();
                if let Some(&(_, x, y)) = points.first() {
                    let mut b = [x, x, y, y];
                    for &(_, x, y) in &points {
                        b = [b[0].max(x), b[1].min(x), b[2].max(y), b[3].min(y)];
                    }
                    floor.bounds = Some([b[0] + 60., b[1] - 60., b[2] + 60., b[3] - 60.]);
                    floor.pins = points
                        .into_iter()
                        .filter_map(|(i, x, y)| floor.project(x, y).map(|(u, v)| (i, u, v)))
                        .collect();
                }
                floor
            })
            .collect()
    }
}

// SreyesMaps and SreyesPins defaults, v1.0.50. Two Dalaran bosses are below the painted city.
type DefaultPins = &'static [(&'static str, f64, f64)];
fn reyes(id: &str) -> Option<(&'static str, DefaultPins)> {
    match id {
        "lordaeron" => Some((
            "ruins-of-lordaeron.jpg",
            &[
                ("Witherfang", 0.7048, 0.3690),
                ("The Baron", 0.6157, 0.6504),
                ("Viktor the Vile", 0.3768, 0.6652),
                ("The Abandoned", 0.4194, 0.5248),
                ("Bjork", 0.3458, 0.2202),
                ("Rath'mael", 0.4604, 0.6215),
                ("Lordaeron Captain", 0.5006, 0.3006),
            ],
        )),
        "dalaran" => Some((
            "city-of-dalaran.jpg",
            &[
                ("Mana Devourer", 0.4163, 0.7309),
                ("Fel Ancient", 0.5140, 0.5493),
                ("Unstable Sentinel", 0.6148, 0.4131),
                ("Arcanic Enigma", 0.6693, 0.5036),
                ("Arcane Anomaly", 0.5274, 0.8438),
                ("Shade of the Archmage", 0.5201, 0.2404),
            ],
        )),
        "thanes" => Some((
            "hall-of-thanes.jpg",
            &[
                ("Faldrim Anvilmar", 0.5099, 0.6682),
                ("Magmatus", 0.7482, 0.4781),
                ("Plunder", 0.5109, 0.5154),
                ("Durgen Dirgehammer", 0.5093, 0.1703),
            ],
        )),
        "wetdig" => Some((
            "excavation-site-wetlands.jpg",
            &[
                ("Saltspine", 0.5503, 0.3616),
                ("Shadetooth", 0.2989, 0.4942),
                ("Relic Guardian", 0.3245, 0.6875),
                ("Highland Horror", 0.0824, 0.4059),
            ],
        )),
        _ => None,
    }
}

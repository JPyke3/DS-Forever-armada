use super::*;

const PRESETS: &[&str] = &[
    "Performance",
    "Smooth",
    "Balanced",
    "Sharp",
    "Quality",
    "Native",
];
const PRESET_KEYS: [&str; 6] = [
    "performance",
    "smooth",
    "balanced",
    "sharp",
    "quality",
    "native",
];

pub(super) const MODE: Setting = row(
    Group::Graphics,
    "Smart mode",
    OFF_ON,
    Kind::Graphics(Graphics::Mode),
);
pub(super) const OPEN_WORLD: Setting = row(
    Group::Graphics,
    "Open world",
    PRESETS,
    Kind::Graphics(Graphics::OpenWorld),
);
pub(super) const CITY: Setting = row(
    Group::Graphics,
    "City",
    PRESETS,
    Kind::Graphics(Graphics::City),
);

#[derive(Debug, Clone, Copy)]
pub(super) enum Graphics {
    Mode,
    OpenWorld,
    City,
}

impl Graphics {
    pub(super) fn select(self, hub: &FreshHub, report: &Report) -> Option<Selection> {
        let doc = &report.data;
        let version = doc["v"].as_str()?;
        if hub.data["hv"].as_str() != Some(version) || doc["i"].as_u64() != Some(1) {
            return None;
        }
        let live = match version {
            "hub96" if doc["boot"].as_u64() == hub.data["boot"].as_u64() => true,
            "hub95" if report.stamp >= hub.first_published => false,
            _ => return None,
        };
        let (op, value, mut cells, detail, active_matches) = match self {
            Self::Mode => {
                let on = integer(&doc["on"], 0, 1)? as usize;
                let touch = &doc["touch"];
                let offered = live
                    && touch["v"].as_str() == Some("fs1")
                    && touch["row"].as_str() == Some("pause");
                let cells = if offered {
                    vec![
                        advertised(Lane::Pause, touch, ("off", 28)),
                        advertised(Lane::Pause, touch, ("on", 29)),
                    ]
                } else {
                    vec![None, None]
                };
                ("mode", Some(on), cells, metrics(doc), true)
            }
            Self::OpenWorld | Self::City => {
                let capability = &doc["presets"];
                if !live
                    || capability["v"].as_str() != Some("fsp1")
                    || capability["row"].as_str() != Some("pause")
                {
                    return None;
                }
                let (place, first, preset, target, floor, context) = match self {
                    Self::OpenWorld => (
                        "ow",
                        12,
                        "owp",
                        "ot",
                        "of",
                        "Measured on Retroid Pocket Duo with frame generation off. Actual FPS varies by device and location.",
                    ),
                    Self::City => (
                        "city",
                        30,
                        "cityp",
                        "ct",
                        "cf",
                        "Stormwind ran below the 20 FPS minimum target on the Pocket Duo.",
                    ),
                    Self::Mode => unreachable!(),
                };
                let cols = &capability["cols"][place];
                let cells: Vec<_> = PRESET_KEYS
                    .into_iter()
                    .enumerate()
                    .map(|(i, key)| advertised(Lane::Pause, cols, (key, first + i as u32)))
                    .collect();
                if cells.iter().any(Option::is_none) {
                    return None;
                }
                let value = doc[preset]
                    .as_str()
                    .and_then(|name| PRESET_KEYS.iter().position(|&key| key == name));
                let detail = if value.is_some() {
                    let target = integer(&doc[target], 20, 240)?;
                    let floor = integer(&doc[floor], 33, 100)?;
                    format!("Target {target} FPS · Render floor {floor}%\n{context}")
                } else {
                    context.into()
                };
                let active = if doc["pk"].as_str() == Some("city") {
                    "city"
                } else {
                    "ow"
                };
                let active_matches = place != active
                    || (doc["t"].as_u64() == doc[target].as_u64()
                        && doc["f"].as_u64() == doc[floor].as_u64());
                (place, value, cells, detail, active_matches)
            }
        };
        let ack = &doc["a"];
        let count = if doc.get("a").is_some() {
            integer(&ack["n"], 1, MAX_COUNT)
        } else {
            Some(0)
        };
        let cal = integer(&doc["cal"], 0, 2);
        let note = if matches!(cal, Some(1 | 2)) {
            "Smart Graphics is calibrating."
        } else if matches!(self, Self::Mode) && cells.iter().all(Option::is_none) {
            "Change Smart mode in WoW with /fsg."
        } else {
            ""
        };
        if cal != Some(0) || count.is_none() || !note.is_empty() {
            cells.fill(None);
        }
        let ack = Ack::parse(ack, 12, 35).filter(|parsed| {
            let preset_matches = match self {
                Self::Mode => matches!(parsed.column, 28 | 29),
                Self::OpenWorld | Self::City => {
                    let first = if matches!(self, Self::City) { 30 } else { 12 };
                    parsed
                        .column
                        .checked_sub(first)
                        .and_then(|index| PRESET_KEYS.get(index as usize))
                        .is_some_and(|&preset| ack["preset"].as_str() == Some(preset))
                }
            };
            ack["op"].as_str() == Some(op) && preset_matches
        });
        Some(Selection {
            value,
            cells,
            detail,
            note,
            stamp: report.stamp,
            readback: Readback::Graphics {
                count: count.unwrap_or(0),
                ack,
                active_matches,
            },
        })
    }
}

fn metrics(doc: &Value) -> String {
    let mut details = Vec::new();
    if let Some(target) = integer(&doc["t"], 20, 240) {
        details.push(format!("Target {target} FPS"));
    }
    if let Some(floor) = integer(&doc["f"], 33, 100) {
        details.push(format!("Render floor {floor}%"));
    }
    if let Some(fps) = integer(&doc["fps"], 0, 1_000_000_000) {
        details.push(format!("Current {fps} FPS"));
    }
    if let Some(profile) = doc["pn"]
        .as_str()
        .filter(|profile| !profile.is_empty() && !profile.chars().any(char::is_control))
    {
        details.push(format!("Active profile · {profile}"));
    } else if doc["pd"].as_u64() == Some(1) {
        details.push("Active profile · Default".into());
    }
    details.join(" · ")
}

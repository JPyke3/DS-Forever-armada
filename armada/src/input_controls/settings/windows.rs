use super::*;

#[derive(Debug, Clone, Copy)]
pub(super) enum HudPart {
    Controller,
    Buffs,
    Xp,
}

pub(super) const CONTROLLER: Setting = row(
    Windows,
    "Controller UI",
    &["Hide", "Show", "Dynamic", "Nintendo"],
    Kind::HudPart(HudPart::Controller),
);
pub(super) const BUFFS: Setting = row(
    Windows,
    "Buffs",
    &["Hide", "Show", "Dynamic"],
    Kind::HudPart(HudPart::Buffs),
);
pub(super) const XP: Setting = row(
    Windows,
    "XP bar",
    &["Hide", "Show", "Dynamic"],
    Kind::HudPart(HudPart::Xp),
);

impl HudPart {
    pub(super) fn select(self, hub: &Value, stamp: SystemTime) -> Option<Selection> {
        let (key, hidden, choices): (_, _, &[_]) = match self {
            Self::Controller => (
                "c",
                "ch",
                &[
                    ("C_OFF", 19),
                    ("C_ON", 18),
                    ("C_RIDE", 20),
                    ("C_NINTENDO", 17),
                ],
            ),
            Self::Buffs => ("b", "bh", &[("B_OFF", 22), ("B_ON", 21), ("B_RIDE", 23)]),
            Self::Xp => ("x", "xh", &[("X_OFF", 25), ("X_ON", 24), ("X_RIDE", 26)]),
        };
        let parts = &hub["hs"];
        if parts["v"].as_str() != Some("hs2") {
            return None;
        }
        let mode = match parts.get(key) {
            None => 2,
            Some(value) => match value.as_str()? {
                "off" => 0,
                "on" => 1,
                _ => return None,
            },
        };
        let hidden = parts.get(hidden).map_or(Some(false), Value::as_bool)?;
        let have = hub["gw"]["hud"][key].as_bool()?;
        let nintendo = hub["sw"]["nbar"].as_bool();
        let mode = if matches!(self, Self::Controller) && nintendo == Some(true) {
            3
        } else {
            mode
        };
        let mut selection = lane(hub, stamp, mode, choices)?;
        if !have {
            selection.cells.fill(None);
            selection.note = "The game does not offer this yet.";
        } else {
            selection.detail = visibility(!hidden).into();
        }
        if matches!(self, Self::Controller) && nintendo.is_none() {
            selection.cells.truncate(3);
        }
        Some(selection)
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Meter {
    Damage,
    Cooldown,
    Part { name: &'static str, bit: u32 },
}

pub(super) const DAMAGE: Setting = row(
    Windows,
    "Damage meter",
    &["Off", "On", "Dynamic"],
    Kind::Meter(Meter::Damage),
);
pub(super) const COOLDOWN: Setting = row(
    Windows,
    "Cooldown Manager",
    OFF_ON,
    Kind::Meter(Meter::Cooldown),
);
pub(super) const ESSENTIAL: Setting = part("Essential", "ESS", 0);
pub(super) const UTILITY: Setting = part("Utility", "UTIL", 1);
pub(super) const BUFF_ICONS: Setting = part("Buff icons", "BICON", 2);
pub(super) const BUFF_BARS: Setting = part("Buff bars", "BBAR", 3);

const fn part(label: &'static str, name: &'static str, bit: u32) -> Setting {
    row(
        Windows,
        label,
        OFF_ON,
        Kind::Meter(Meter::Part { name, bit }),
    )
}

impl Meter {
    pub(super) fn select(self, hub: &Value, stamp: SystemTime) -> Option<Selection> {
        let meter = &hub["mt"];
        if meter["v"].as_str() != Some("mt1") {
            return None;
        }
        let mut selection = match self {
            Self::Damage => {
                let value = match meter["d"].as_str()? {
                    "off" => 0,
                    "on" => 1,
                    "dyn" => 2,
                    _ => return None,
                };
                let shown = value == 1
                    || (value == 2
                        && (meter["fight"].as_bool() == Some(true)
                            || meter["linger"].as_bool() == Some(true)));
                let mut selection = lane(
                    hub,
                    stamp,
                    value,
                    &[("DMG_OFF", 27), ("DMG_ON", 28), ("DMG_DYN", 29)],
                )?;
                selection.detail = visibility(shown).into();
                selection
            }
            Self::Cooldown => {
                let enabled = meter["c"].as_bool()?;
                let mut selection = lane(
                    hub,
                    stamp,
                    usize::from(enabled),
                    &[("CDM_OFF", 30), ("CDM_ON", 31)],
                )?;
                selection.detail = visibility(enabled).into();
                selection
            }
            Self::Part { name, bit } => {
                if meter["c"].as_bool() != Some(true)
                    || integer(&meter["frames"], 0, 15)? & (1 << bit) == 0
                {
                    return None;
                }
                let value = usize::from(integer(&meter["p"], 0, 15)? & (1 << bit) != 0);
                let (off, on) = (format!("{name}_OFF"), format!("{name}_ON"));
                lane(
                    hub,
                    stamp,
                    value,
                    &[(&off, 32 + 2 * bit), (&on, 33 + 2 * bit)],
                )?
            }
        };
        let (frame, option, offered) = if matches!(self, Self::Damage) {
            ("df", "dok", "dav")
        } else {
            ("cf", "cok", "cav")
        };
        let off = |key| {
            meter
                .get(key)
                .map_or(Some(false), |value| value.as_bool().map(|on| !on))
        };
        selection.note = if meter[frame].as_bool() != Some(true) {
            "The game does not offer this yet."
        } else if off(option)? || off(offered)? {
            "Off in the game’s Options."
        } else if meter["q"].as_bool() == Some(true) {
            "Changes when combat ends."
        } else {
            ""
        };
        if !selection.note.is_empty() {
            selection.cells.fill(None);
            selection.detail.clear();
        }
        Some(selection)
    }
}

fn visibility(shown: bool) -> &'static str {
    if shown {
        "On the top screen now"
    } else {
        "Hidden now"
    }
}

fn lane(
    hub: &Value,
    stamp: SystemTime,
    value: usize,
    choices: &[(&str, u32)],
) -> Option<Selection> {
    let lane = &hub["gw"];
    if lane["v"].as_str() != Some("gw1") || lane["row"].as_str() != Some("bagsort") {
        return None;
    }
    let count = integer(&lane["n"], 0, MAX_COUNT)?;
    let ack = match (count, lane.get("a")) {
        (0, None) => None,
        (count, Some(value)) if count > 0 => {
            Some(Ack::parse(value, 17, 39).filter(|ack| ack.count == count)?)
        }
        _ => return None,
    };
    let cells: Vec<_> = choices
        .iter()
        .map(|&pair| advertised(Lane::Window, &lane["cols"], pair))
        .collect();
    let mut selection = Selection::reported(stamp, value, cells);
    selection.readback = Readback::Window { count, ack };
    Some(selection)
}

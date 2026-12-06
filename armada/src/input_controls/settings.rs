use std::time::{Duration, Instant, SystemTime};

use serde_json::{Map, Value};

use super::{Clock, FRESH_TIME, FreshHub, TapRow, integer};
use crate::platform::touch::TouchAim;

mod graphics;
mod windows;

const OFF_ON: &[&str] = &["Off", "On"];
const HIDE_SHOW: &[&str] = &["Hide", "Show"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    Hud,
    Target,
    Party,
    Navigation,
    Windows,
    Combat,
    Graphics,
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Switch(Switch),
    Width,
    Health,
    Interact(Interact),
    CastBar,
    Shot,
    AttackCast,
    HudPart(windows::HudPart),
    Meter(windows::Meter),
    Graphics(graphics::Graphics),
}

#[derive(Debug)]
pub(crate) struct Setting {
    pub(crate) group: Group,
    pub(crate) label: &'static str,
    pub(crate) choices: &'static [&'static str],
    kind: Kind,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Choice {
    pub(crate) setting: &'static Setting,
    pub(crate) index: usize,
}

const fn row(
    group: Group,
    label: &'static str,
    choices: &'static [&'static str],
    kind: Kind,
) -> Setting {
    Setting {
        group,
        label,
        choices,
        kind,
    }
}

const fn flag(
    group: Group,
    label: &'static str,
    key: &'static str,
    off: (&'static str, u32),
    on: (&'static str, u32),
) -> Setting {
    row(
        group,
        label,
        OFF_ON,
        Kind::Switch(Switch {
            key,
            off,
            on,
            mode: SwitchMode::Flag,
        }),
    )
}

const fn frame(
    group: Group,
    label: &'static str,
    key: &'static str,
    off: (&'static str, u32),
    on: (&'static str, u32),
    mode: SwitchMode,
) -> Setting {
    row(
        group,
        label,
        HIDE_SHOW,
        Kind::Switch(Switch { key, off, on, mode }),
    )
}

use Group::*;

pub(crate) static SETTINGS: &[Setting] = &[
    flag(Hud, "Resource bar", "prd", ("PRD_OFF", 6), ("PRD_ON", 7)),
    flag(Hud, "Pet bar", "pet", ("PET_OFF", 32), ("PET_ON", 33)),
    row(
        Hud,
        "HUD width",
        &["Narrower", "Wider", "Reset to default"],
        Kind::Width,
    ),
    flag(Target, "Target bar", "uft", ("UFT_OFF", 20), ("UFT_ON", 21)),
    row(
        Target,
        "Target health text",
        &["Blank", "Percent", "Total"],
        Kind::Health,
    ),
    flag(
        Target,
        "Target of target",
        "uftot",
        ("UFTOT_OFF", 22),
        ("UFTOT_ON", 23),
    ),
    flag(
        Target,
        "Enemy nameplates",
        "np",
        ("NP_OFF", 4),
        ("NP_ON", 5),
    ),
    row(
        Target,
        "Aggro tint",
        OFF_ON,
        Kind::Interact(Interact::Rings),
    ),
    flag(
        Target,
        "Friendly plates",
        "npf",
        ("NPF_OFF", 38),
        ("NPF_ON", 39),
    ),
    flag(
        Party,
        "DS party frames",
        "ufp",
        ("UFP_OFF", 18),
        ("UFP_ON", 19),
    ),
    frame(
        Party,
        "Party frames",
        "party",
        ("PARTY_HIDE", 11),
        ("PARTY_SHOW", 10),
        SwitchMode::Frame,
    ),
    row(
        Navigation,
        "Compass bar",
        OFF_ON,
        Kind::Interact(Interact::Compass),
    ),
    row(
        Navigation,
        "Compass follows the camera",
        OFF_ON,
        Kind::Interact(Interact::CompassCamera),
    ),
    flag(
        Navigation,
        "World markers",
        "wm",
        ("WM_OFF", 8),
        ("WM_ON", 9),
    ),
    frame(
        Navigation,
        "Polestar",
        "ps",
        ("PS_HIDE", 31),
        ("PS_SHOW", 30),
        SwitchMode::Inverted,
    ),
    frame(
        Windows,
        "Player frame",
        "player",
        ("PLAYER_HIDE", 1),
        ("PLAYER_SHOW", 0),
        SwitchMode::Frame,
    ),
    frame(
        Windows,
        "Target frame",
        "target",
        ("TARGET_HIDE", 3),
        ("TARGET_SHOW", 2),
        SwitchMode::Frame,
    ),
    row(Windows, "Cast bar", HIDE_SHOW, Kind::CastBar),
    row(
        Windows,
        "Game tooltips",
        HIDE_SHOW,
        Kind::Interact(Interact::Tooltips),
    ),
    row(
        Windows,
        "Loot window",
        &["Game default", "Keep on top"],
        Kind::Interact(Interact::Loot),
    ),
    windows::CONTROLLER,
    windows::BUFFS,
    windows::XP,
    windows::DAMAGE,
    windows::COOLDOWN,
    windows::ESSENTIAL,
    windows::UTILITY,
    windows::BUFF_ICONS,
    windows::BUFF_BARS,
    flag(
        Combat,
        "Party mode",
        "pmode",
        ("PMODE_OFF", 16),
        ("PMODE_ON", 17),
    ),
    flag(
        Combat,
        "Smart Res",
        "sres",
        ("SRES_OFF", 36),
        ("SRES_ON", 37),
    ),
    flag(
        Combat,
        "Start attack on hostile target",
        "atk",
        ("ATK_OFF", 12),
        ("ATK_ON", 13),
    ),
    row(Combat, "Attack on cast", OFF_ON, Kind::AttackCast),
    row(
        Combat,
        "Combat Auto Shot",
        &["Off", "On", "Smart"],
        Kind::Shot,
    ),
    graphics::MODE,
    graphics::OPEN_WORLD,
    graphics::CITY,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lane {
    Switch,
    Layout,
    Interact,
    Spells,
    Pause,
    Party,
    Window,
}

impl Lane {
    fn row(self) -> (&'static str, u32) {
        match self {
            Self::Switch => ("uisw", 0),
            Self::Layout => ("ui", 1),
            Self::Interact => ("iact", 8),
            Self::Spells => ("spells", 3),
            Self::Pause => ("pause", 10),
            Self::Party => ("party", 12),
            Self::Window => ("bagsort", 36),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Cell(pub(super) Lane, pub(super) u32);

impl Cell {
    pub(super) fn aim(self, hub: &Value) -> Option<TouchAim> {
        let (row, index) = self.0.row();
        let pad = &hub["pad"];
        let geometry = TapRow::parse(pad, row).ok()?;
        if pad["rows"][row].as_u64() != Some(index.into())
            || matches!(self.0, Lane::Window | Lane::Pause) && geometry.columns != 40
        {
            return None;
        }
        geometry.aim(self.1).ok()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum WidthAxis {
    Height,
    Width,
    Scale,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Readback {
    Value,
    Width {
        pixels: u32,
        axis: WidthAxis,
        destinations: [u32; 3],
    },
    Window {
        count: u32,
        ack: Option<Ack>,
    },
    Graphics {
        count: u32,
        ack: Option<Ack>,
        active_matches: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Ack {
    count: u32,
    column: u32,
    ok: bool,
}

const MAX_COUNT: u32 = (1 << 30) - 2;

impl Ack {
    fn parse(value: &Value, first: u32, last: u32) -> Option<Self> {
        Some(Self {
            count: integer(&value["n"], 1, MAX_COUNT)?,
            column: integer(&value["col"], first, last)?,
            ok: value["ok"].as_bool()?,
        })
    }
}

pub(super) struct Selection {
    pub(super) value: Option<usize>,
    pub(super) cells: Vec<Option<Cell>>,
    pub(super) readback: Readback,
    pub(super) stamp: SystemTime,
    pub(super) detail: String,
    pub(super) note: &'static str,
}

impl Selection {
    fn reported(stamp: SystemTime, value: usize, cells: impl Into<Vec<Option<Cell>>>) -> Self {
        Self {
            value: Some(value),
            cells: cells.into(),
            readback: Readback::Value,
            stamp,
            detail: String::new(),
            note: "",
        }
    }
}

pub(crate) struct SettingView {
    pub(crate) value: Option<usize>,
    pub(crate) enabled: Vec<bool>,
    pub(crate) detail: String,
    pub(crate) note: String,
}

#[derive(Default)]
pub(super) struct Feed {
    interact: Option<Report>,
    spells: Option<Report>,
    polestar: Option<Report>,
    graphics: Option<Report>,
    class: Option<String>,
}

struct Report {
    data: Value,
    stamp: SystemTime,
    expires: Instant,
}

impl Report {
    fn fresh(&self, now: Clock) -> bool {
        now.steady < self.expires
            && now
                .wall
                .duration_since(self.stamp)
                .is_ok_and(|age| age < FRESH_TIME)
    }
}

impl Feed {
    pub(super) fn clear_loading(&mut self) {
        self.interact = None;
        self.spells = None;
        self.polestar = None;
        self.graphics = None;
    }

    pub(super) fn attack_enabled(&self, hub: &Value) -> bool {
        const ATTACK: Switch = Switch {
            key: "atk",
            off: ("ATK_OFF", 12),
            on: ("ATK_ON", 13),
            mode: SwitchMode::Flag,
        };
        ATTACK.read(&hub["sw"]).is_some_and(|(on, _)| on)
    }

    pub(super) fn observe(&mut self, doc: &Map<String, Value>, stamp: SystemTime, now: Clock) {
        let (report, data) = match doc.get("type").and_then(Value::as_str) {
            Some("interact") if doc.get("iv").and_then(Value::as_str) == Some("i180") => (
                &mut self.interact,
                doc.get("proof").cloned().unwrap_or_default(),
            ),
            Some("padmap") => {
                let state = doc
                    .get("m")
                    .and_then(|map| map.get("sa"))
                    .cloned()
                    .unwrap_or_default();
                (&mut self.spells, state)
            }
            Some("pstep") => (
                &mut self.polestar,
                doc.get("why").cloned().unwrap_or_default(),
            ),
            Some("fsg") => (&mut self.graphics, Value::Object(doc.clone())),
            Some("party") => {
                self.class = doc
                    .get("p")
                    .and_then(|p| p["m"].as_array())
                    .and_then(|members| members.iter().find(|m| m["u"].as_str() == Some("player")))
                    .and_then(|m| m["c"].as_str())
                    .map(str::to_owned);
                return;
            }
            _ => return,
        };
        if report.as_ref().is_none_or(|current| stamp >= current.stamp) {
            let age = now.wall.duration_since(stamp).expect("validated report");
            *report = Some(Report {
                data,
                stamp,
                expires: now.steady + FRESH_TIME - age,
            });
        }
    }

    pub(super) fn select(
        &self,
        setting: &Setting,
        live: &FreshHub,
        now: Clock,
    ) -> Option<Selection> {
        let hub = &live.data;
        let stamp = live.published;
        let sw = &hub["sw"];
        match setting.kind {
            Kind::Switch(switch) => {
                match switch.key {
                    "pet" if sw["prd"].as_bool() != Some(true) => return None,
                    "uftot" if sw["uft"].as_bool() != Some(true) => return None,
                    "atk" | "pmode" | "sres"
                        if hub["pad"]["rows"]["party"].as_u64() != Some(12) =>
                    {
                        return None;
                    }
                    "sres"
                        if !matches!(
                            self.class.as_deref(),
                            Some("PRIEST" | "PALADIN" | "SHAMAN" | "DRUID" | "HUNTER")
                        ) =>
                    {
                        return None;
                    }
                    "ps" if self
                        .polestar
                        .as_ref()
                        .filter(|report| report.fresh(now) && report.data.as_str() != Some("err"))
                        .is_none() =>
                    {
                        return None;
                    }
                    _ => {}
                }
                let (shown, cells) = switch.read(sw)?;
                let mut selection = Selection::reported(stamp, usize::from(shown), cells.map(Some));
                selection.note = match switch.key {
                    "target" if sw["uft"].as_bool() == Some(true) => {
                        "The Target bar takes precedence."
                    }
                    "party" if sw["ufp"].as_bool() == Some(true) => {
                        "DS party frames take precedence outside raids."
                    }
                    _ => "",
                };
                Some(selection)
            }
            Kind::Width => width(hub, stamp, now),
            Kind::Health => health(sw, stamp),
            Kind::Interact(kind) => {
                let report = self.interact.as_ref().filter(|report| report.fresh(now))?;
                kind.select(hub, report)
            }
            Kind::CastBar => {
                let hidden = hub["cb"]["hidden"].as_bool()?;
                (hub["row"].as_str() == Some("ui")).then(|| {
                    Selection::reported(
                        stamp,
                        usize::from(!hidden),
                        [Some(Cell(Lane::Layout, 33)), Some(Cell(Lane::Layout, 32))],
                    )
                })
            }
            Kind::Shot => {
                if matches!(
                    self.class.as_deref(),
                    Some("PALADIN" | "SHAMAN" | "DRUID" | "DEATHKNIGHT")
                ) {
                    return None;
                }
                shot(sw, stamp)
            }
            Kind::AttackCast => {
                let report = self.spells.as_ref().filter(|report| report.fresh(now))?;
                let state = &report.data;
                let value = state["on"].as_bool()?;
                if state["cols"]["on"].as_u64() != Some(3)
                    || state["cols"]["off"].as_u64() != Some(4)
                {
                    return None;
                }
                let mut selection = Selection::reported(
                    report.stamp,
                    usize::from(value),
                    [Some(Cell(Lane::Spells, 4)), Some(Cell(Lane::Spells, 3))],
                );
                if state["pending"].as_bool() == Some(true) {
                    selection.cells.fill(None);
                    selection.note = "Changes when combat ends.";
                }
                Some(selection)
            }
            Kind::HudPart(part) => part.select(hub, stamp),
            Kind::Meter(meter) => meter.select(hub, stamp),
            Kind::Graphics(kind) => kind.select(
                live,
                self.graphics.as_ref().filter(|report| report.fresh(now))?,
            ),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Switch {
    key: &'static str,
    off: (&'static str, u32),
    on: (&'static str, u32),
    mode: SwitchMode,
}

#[derive(Debug, Clone, Copy)]
enum SwitchMode {
    Flag,
    Frame,
    Inverted,
}

impl Switch {
    fn read(self, sw: &Value) -> Option<(bool, [Cell; 2])> {
        if sw["row"].as_str() != Some("uisw") {
            return None;
        }
        let value = match self.mode {
            SwitchMode::Flag => sw[self.key].as_bool()?,
            SwitchMode::Inverted => !sw[self.key].as_bool()?,
            SwitchMode::Frame => match sw[self.key].as_str()? {
                "shown" => true,
                "hidden" => false,
                _ => return None,
            },
        };
        Some((
            value,
            [
                advertised(Lane::Switch, &sw["cols"], self.off)?,
                advertised(Lane::Switch, &sw["cols"], self.on)?,
            ],
        ))
    }
}

fn advertised(lane: Lane, cols: &Value, (name, column): (&str, u32)) -> Option<Cell> {
    (cols[name].as_u64() == Some(column.into())).then_some(Cell(lane, column))
}

fn health(sw: &Value, stamp: SystemTime) -> Option<Selection> {
    if sw["uft"].as_bool() != Some(true) {
        return None;
    }
    let (percent, [p_off, p_on]) = Switch {
        key: "ufhpp",
        off: ("UFHPP_OFF", 24),
        on: ("UFHPP_ON", 25),
        mode: SwitchMode::Flag,
    }
    .read(sw)?;
    let (total, [t_off, t_on]) = Switch {
        key: "ufhpt",
        off: ("UFHPT_OFF", 26),
        on: ("UFHPT_ON", 27),
        mode: SwitchMode::Flag,
    }
    .read(sw)?;
    let value = if total { 2 } else { usize::from(percent) };
    Some(Selection::reported(
        stamp,
        value,
        [
            Some(if total { t_off } else { p_off }),
            Some(if total { t_off } else { p_on }),
            Some(if percent { p_off } else { t_on }),
        ],
    ))
}

fn shot(sw: &Value, stamp: SystemTime) -> Option<Selection> {
    let (on, [off, on_cell]) = Switch {
        key: "shot",
        off: ("SHOT_OFF", 14),
        on: ("SHOT_ON", 15),
        mode: SwitchMode::Flag,
    }
    .read(sw)?;
    if sw.get("shotf").is_none() {
        return Some(Selection::reported(
            stamp,
            usize::from(on),
            [Some(off), Some(on_cell)],
        ));
    }
    let (smart, [smart_off, smart_on]) = Switch {
        key: "shotf",
        off: ("SHOTF_OFF", 28),
        on: ("SHOTF_ON", 29),
        mode: SwitchMode::Flag,
    }
    .read(sw)?;
    let mut selection = Selection::reported(
        stamp,
        if smart { 2 } else { usize::from(on) },
        [
            Some(if smart { smart_off } else { off }),
            Some(if smart { smart_off } else { on_cell }),
            Some(smart_on),
        ],
    );
    if smart && sw["shotfk"].as_bool() == Some(false) {
        selection.note = "WoW refused a change in the last fight.";
    }
    Some(selection)
}

fn width(hub: &Value, stamp: SystemTime, now: Clock) -> Option<Selection> {
    if hub["row"].as_str() != Some("ui") || hub["sw"]["prd"].as_bool() != Some(true) {
        return None;
    }
    let prd = &hub["prd"];
    let low = integer(&prd["wmin"], 1, u32::MAX)?;
    let high = integer(&prd["wmax"], low.checked_add(1)?, u32::MAX)?;
    let pixels = integer(&prd["w"], low, high)?;
    let default = integer(&prd["wdef"], low, high)?;
    let step = integer(&prd["wstep"], 1, high - low)?;
    let axis = match prd["sel"].as_str()? {
        "y" => WidthAxis::Height,
        "w" => WidthAxis::Width,
        "s" => WidthAxis::Scale,
        _ => return None,
    };
    let cell = |allowed: bool, col| {
        let column = if axis == WidthAxis::Width {
            // The add-on resets the selector to height four seconds after a press.
            (now.wall.duration_since(stamp).ok()? < Duration::from_secs(2)).then_some(col)?
        } else {
            39
        };
        allowed.then_some(Cell(Lane::Layout, column))
    };
    Some(Selection {
        value: None,
        cells: vec![
            cell(pixels > low, 36),
            cell(pixels < high, 37),
            cell(pixels != default, 38),
        ],
        readback: Readback::Width {
            pixels,
            axis,
            destinations: [
                pixels.saturating_sub(step).max(low),
                pixels.saturating_add(step).min(high),
                default,
            ],
        },
        stamp,
        detail: format!("{pixels} px · default {default} px"),
        note: "",
    })
}

#[derive(Debug, Clone, Copy)]
enum Interact {
    Rings,
    Compass,
    CompassCamera,
    Tooltips,
    Loot,
}

impl Interact {
    fn select(self, hub: &Value, report: &Report) -> Option<Selection> {
        let (field, key, off, on) = match self {
            Self::Rings => ("ringc", "show", "off", "on"),
            Self::Compass => ("compc", "show", "off", "on"),
            Self::CompassCamera => ("compc", "cam", "camOff", "camOn"),
            Self::Tooltips => ("tipc", "hide", "on", "off"),
            Self::Loot => ("lootc", "top", "off", "on"),
        };
        let proof = &report.data;
        integer(&proof["cv"], 1, 1)?;
        integer(&proof["col"], 0, 39)?;
        let state = &proof[field];
        if matches!(self, Self::CompassCamera) && state["show"].as_bool() != Some(true) {
            return None;
        }
        let value = state[key].as_bool()? ^ matches!(self, Self::Tooltips);
        let a = integer(&state[off], 0, 39)?;
        let b = integer(&state[on], 0, 39)?;
        let used = ["lootc", "ringc", "tipc", "compc", "selc"]
            .into_iter()
            .flat_map(|name| {
                ["off", "on", "camOff", "camOn"].map(move |key| proof[name][key].as_u64())
            })
            .chain([proof["col"].as_u64()])
            .collect::<Vec<_>>();
        if [a, b]
            .into_iter()
            .any(|column| used.iter().filter(|&&v| v == Some(column.into())).count() != 1)
        {
            return None;
        }
        let game_default = !matches!(self, Self::Loot) || dialogs_visible(hub);
        Some(Selection::reported(
            report.stamp,
            usize::from(value),
            [
                game_default.then_some(Cell(Lane::Interact, a)),
                Some(Cell(Lane::Interact, b)),
            ],
        ))
    }
}

fn dialogs_visible(hub: &Value) -> bool {
    if hub["row"].as_str() != Some("ui") || hub["pending"].as_bool() != Some(false) {
        return false;
    }
    let Some(elements) = hub["els"].as_array() else {
        return false;
    };
    let mut dialogs = elements.iter().filter(|entry| {
        entry["bit"].as_u64() == Some(4) || entry["id"].as_str() == Some("dialogs")
    });
    let want_visible = match hub.get("want") {
        None => true,
        Some(value) => integer(value, 0, 31).is_some_and(|mask| mask & (1 << 4) == 0),
    };
    want_visible
        && dialogs.next().is_some_and(|entry| {
            entry["bit"].as_u64() == Some(4) && entry["hidden"].as_bool() == Some(false)
        })
        && dialogs.next().is_none()
}

pub(super) struct Attempt {
    pub(super) choice: Choice,
    cell: Cell,
    before: Readback,
    sent_at: SystemTime,
    pub(super) reply_by: Instant,
    remaining: u8,
}

pub(super) enum Progress {
    Waiting,
    Confirmed,
    FollowUp(Cell),
    Refused(&'static str),
}

impl Attempt {
    pub(super) fn new(choice: Choice, cell: Cell, readback: Readback, now: Clock) -> Self {
        Self {
            choice,
            cell,
            before: readback,
            sent_at: now.wall,
            reply_by: now.steady + Duration::from_secs(3),
            remaining: match choice.setting.kind {
                Kind::Width => 2,
                Kind::Health | Kind::Shot => 1,
                _ => 0,
            },
        }
    }

    pub(super) fn advance(&mut self, cell: Cell, readback: Readback, now: Clock) {
        self.cell = cell;
        self.before = readback;
        self.sent_at = now.wall;
        self.reply_by = now.steady + Duration::from_secs(3);
        self.remaining -= 1;
    }

    pub(super) fn progress(&self, selection: &Selection, now: Clock) -> Progress {
        const REFUSED: Progress = Progress::Refused("WoW did not confirm the choice.");
        if selection.stamp <= self.sent_at {
            return Progress::Waiting;
        }
        let target = selection.value == Some(self.choice.index);
        match (self.before, selection.readback) {
            (Readback::Window { count, .. }, Readback::Window { ack, .. }) => {
                return self.named_reply(count, ack, target);
            }
            (
                Readback::Graphics { count, .. },
                Readback::Graphics {
                    ack,
                    active_matches,
                    ..
                },
            ) => return self.named_reply(count, ack, target && active_matches),
            (
                Readback::Width {
                    pixels,
                    destinations,
                    ..
                },
                Readback::Width { pixels: after, .. },
            ) => {
                if self.cell.1 != 39 {
                    if after == destinations[self.choice.index] {
                        return Progress::Confirmed;
                    }
                    return if after == pixels {
                        Progress::Waiting
                    } else {
                        REFUSED
                    };
                }
                if pixels != after {
                    return REFUSED;
                }
            }
            (Readback::Value, Readback::Value) if target => return Progress::Confirmed,
            _ => {}
        }
        if let Some(cell) = selection.cells.get(self.choice.index).copied().flatten()
            && (cell != self.cell
                || matches!((self.before, selection.readback),
                (Readback::Width { axis: before, .. }, Readback::Width { axis: after, .. }) if before != after))
            && now.steady < self.reply_by
        {
            return if self.remaining > 0 {
                Progress::FollowUp(cell)
            } else {
                REFUSED
            };
        }
        Progress::Waiting
    }

    fn named_reply(&self, count: u32, ack: Option<Ack>, target: bool) -> Progress {
        match ack.filter(|ack| ack.count == count + 1 && ack.column == self.cell.1) {
            Some(ack) if !ack.ok => Progress::Refused("WoW refused the change."),
            Some(_) if target => Progress::Confirmed,
            Some(_) => Progress::Refused("WoW did not confirm the choice."),
            None => Progress::Waiting,
        }
    }
}

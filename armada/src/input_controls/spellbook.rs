use super::*;
use std::sync::atomic::AtomicU32;

const GESTURE: Duration = Duration::from_millis(1750);
const SAVE_TIME: Duration = Duration::from_secs(6);
const SAVE_REV_MAX: u32 = 0x0fff_ffff;
const SAVE_NONCE_MASK: u32 = 0x00ff_ffff;
static NEXT_SAVE: AtomicU32 = AtomicU32::new(1);
const DIALOG_CHANGED: &str = "The Spellbook changed. Select the spell again.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Spell {
    pub id: u32,
    number: u32,
    pet: bool,
}

impl Spell {
    pub(crate) fn from_entry(item: &Value, pet: bool) -> Option<Self> {
        if item["pas"].as_bool() == Some(true) || item["cmd"].as_bool() == Some(true) {
            return None;
        }
        if pet {
            if item["bind"].as_bool() != Some(true) {
                return None;
            }
        } else if item["t"].as_u64() != Some(1) {
            return None;
        }
        Some(Self {
            id: integer(item.get("id").unwrap_or(&item["a"]), 1, u32::MAX)?,
            number: integer(&item["pv"], 0, 168)?,
            pet,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Destination {
    Controller { combat: bool },
    Bar { combat: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BarSlot(u8);

impl BarSlot {
    pub(crate) const ALL: [Self; 8] = [
        Self(1),
        Self(2),
        Self(3),
        Self(4),
        Self(5),
        Self(6),
        Self(7),
        Self(8),
    ];

    pub(crate) fn new(number: u8) -> Option<Self> {
        (1..=8).contains(&number).then_some(Self(number))
    }

    pub(crate) fn index(self) -> usize {
        usize::from(self.0 - 1)
    }

    pub(crate) fn number(self) -> u8 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BarTarget {
    pub slot: BarSlot,
    pub revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BarLayer {
    Base,
    Combat,
    Party,
}

impl BarLayer {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Base => "e",
            Self::Combat => "f",
            Self::Party => "p",
        }
    }

    pub(crate) fn available(self, bar: &Value) -> bool {
        bar_available(bar, self == Self::Combat)
            && (self != Self::Party || (bar["pl"] == 1 && bar["ps"] == 1 && valid_slots(&bar["p"])))
    }

    pub(crate) fn entry(self, bar: &Value, slot: BarSlot) -> Option<&Value> {
        bar[self.key()]
            .as_array()?
            .iter()
            .find(|e| e["s"] == slot.0)
    }
}

const BAR_CHANGED: &str = "The cast bar changed. Select the slot again.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpellAction {
    Save {
        spell: Spell,
        revision: u64,
        target: SaveTarget,
    },
    Binding {
        spell: Spell,
        revision: u64,
        op: BindingOp,
    },
    Tab(Spell, Destination),
    Slot(Spell, bool, BarSlot),
    EditButton {
        capture: u64,
        revision: u64,
        edit: Edit,
    },
    Arrange {
        from: BarTarget,
        to: Option<BarSlot>,
    },
    Close(u64),
}

impl SpellAction {
    fn spell(self) -> Option<Spell> {
        match self {
            Self::Save { spell: s, .. }
            | Self::Binding { spell: s, .. }
            | Self::Tab(s, _)
            | Self::Slot(s, ..) => Some(s),
            Self::Close(_) | Self::EditButton { .. } | Self::Arrange { .. } => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SaveTarget {
    Controller {
        combat: bool,
        form: u8,
        set: u8,
        pos: u8,
        side: Side,
    },
    Bar {
        combat: bool,
        slot: BarSlot,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BindingOp {
    Pick { set: u8, pos: u8, side: Side },
    Form(u8),
    Back,
    Replace,
}

impl BindingOp {
    fn groups(self, ctl: &Value) -> Result<[u8; 2], &'static str> {
        let wings = &ctl["wings"];
        let review = &wings["review"];
        let (op, arg) = match self {
            Self::Back => (8, 1),
            Self::Replace if review.is_object() => (8, 2),
            _ if !review.is_null() || !ctl["bcb"].is_null() => return Err(DIALOG_CHANGED),
            Self::Form(n @ 0..=10)
                if n == 0 || wings["forms"][usize::from(n - 1)]["id"].is_u64() =>
            {
                (9, n + 1)
            }
            Self::Pick {
                set: set @ 1..=4,
                pos: pos @ 1..=10,
                side,
            } => {
                let slot = &wings["sets"][usize::from(set - 1)][usize::from(pos - 1)];
                if !slot.is_object()
                    || match side {
                        Side::Press => slot["locked"] == true,
                        Side::Alternate => slot["canHold"] != true,
                    }
                {
                    return Err(DIALOG_CHANGED);
                }
                (set - 1 + 4 * side as u8, pos)
            }
            _ => return Err(DIALOG_CHANGED),
        };
        Ok([op, (op + arg) % 13])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Press,
    Alternate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Situation {
    Normal,
    Combat,
    Party,
    Radial,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edit {
    Tab(Situation),
    Layer(u8),
    Select(u8),
    Bar(BarTarget),
    Add(BarTarget),
    Bind(Side),
    Move,
    Back,
    Confirm,
    Settings(Side),
    Timing(u8),
    Alert(u8),
    Choose(u8),
    List(u8),
    Previous,
    Next,
}

impl Edit {
    fn groups(self) -> Result<[u8; 2], &'static str> {
        let (op, value) = match self {
            Self::Tab(tab) => (0, tab as u8 + 1),
            Self::Layer(set @ 1..=4) => (1, set),
            Self::Select(pos @ 1..=8) => (2, pos),
            Self::Bind(side) => (3, side as u8 + 1),
            Self::Move => (3, 3),
            Self::Back => (3, 4),
            Self::Confirm => (3, 5),
            Self::Settings(side) => (4, side as u8 + 1),
            Self::Timing(n @ 1..=12) => (5, n),
            Self::Timing(n @ 13..=19) => (6, n - 12),
            Self::Alert(n @ 0..=11) => (7, n + 1),
            Self::Alert(n @ 12..=19) => (8, n - 11),
            Self::Choose(n @ 1..=12) => (9, n),
            Self::List(n @ 1..=4) => (10, n),
            Self::Previous => (10, 5),
            Self::Next => (10, 6),
            Self::Bar(target) => (11, target.slot.0),
            Self::Add(target) => (12, target.slot.0),
            _ => return Err(BAD_CELL),
        };
        // Two distinct group cells survive TapPad's repeat filter. A lone group never commits.
        Ok([op, (op + value) % 13])
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Visit {
    #[default]
    Idle,
    Queued(SystemTime),
    Opening(SystemTime),
    Held(u64),
    Released,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Release {
    Book,
    Opening(SystemTime),
    Controller(u64),
}

fn controller_capture(ctl: &Value) -> Option<u64> {
    (ctl["on"] == true
        && ctl["ctrl"] == true
        && ctl["croom"] == true
        && ctl["via"] == "touch"
        && ctl["pg"] == "book"
        && ctl["mode"] == "book")
        .then(|| ctl["armadaCapture"].as_u64())
        .flatten()
}

pub(crate) fn book_room(ctl: &Value) -> bool {
    ctl["pg"] == "book"
        && ctl["ctrl"] != true
        && ctl["croom"] != true
        && ctl["bitem"].is_null()
        && (ctl["on"] == false
            || matches!(ctl["via"].as_str(), Some("touch" | "button" | "trainer")))
}

pub(crate) fn destination(ctl: &Value) -> Option<Destination> {
    if !book_room(ctl)
        || ctl["on"] != true
        || ctl["mode"] != "bind"
        || !ctl["bpm"].is_null()
        || !ctl["bcp"].is_null()
    {
        return None;
    }
    Some(if integer(&ctl["bcb"], 1, 8).is_some() {
        Destination::Bar {
            combat: ctl["bcf"] == 1,
        }
    } else if ctl["bcb"].is_null() {
        Destination::Controller {
            combat: ctl["bf"] == true,
        }
    } else {
        return None;
    })
}

fn valid_slots(entries: &Value) -> bool {
    let mut seen = [false; 8];
    entries.as_array().is_some_and(|entries| {
        entries.iter().all(|entry| {
            let Some(slot) = integer(&entry["s"], 1, 8) else {
                return false;
            };
            !std::mem::replace(&mut seen[slot as usize - 1], true)
        })
    })
}

pub(crate) fn bar_available(bar: &Value, combat: bool) -> bool {
    bar["n"] == 8
        && bar["pp"]
            .as_array()
            .is_some_and(|p| p.as_slice() == [39, 19])
        && valid_slots(&bar["e"])
        && (!combat || (bar["fl"] == 1 && bar["show"] == 1 && valid_slots(&bar["f"])))
}

#[derive(Clone, Copy)]
enum HomeAdd {
    Waiting(BarTarget),
    Opening(BarSlot, SystemTime),
    Choosing(BarSlot, SystemTime),
    Placed,
}

#[derive(Default)]
pub(super) struct SpellFeed {
    book: Option<(SystemTime, Value)>,
    bar: Option<(SystemTime, Value)>,
    ctl: Option<(SystemTime, Value)>,
    visit: Visit,
    add: Option<HomeAdd>,
    request: Option<Request>,
    save: Option<SaveRequest>,
    save_result: Option<Result<(), String>>,
    release: Option<(Release, SystemTime)>,
    pub(super) status: String,
}

struct Request {
    cancelled: Arc<AtomicBool>,
    action: SpellAction,
    sent: SystemTime,
    expires: SystemTime,
    ticket: Option<u64>,
    accepted: Option<bool>,
}

enum SaveRequest {
    Queued {
        spell: Spell,
        revision: u64,
        target: SaveTarget,
        until: SystemTime,
    },
    Sent {
        revision: u64,
        nonce: u32,
        sent: SystemTime,
        until: SystemTime,
    },
}

impl SpellFeed {
    pub(super) fn observe(&mut self, doc: &Map<String, Value>, stamp: SystemTime) {
        let (target, value) = match doc.get("type").and_then(Value::as_str) {
            Some("padtabctl") if self.add.is_some() => {
                if let Some(HomeAdd::Opening(slot, sent) | HomeAdd::Choosing(slot, sent)) = self.add
                    && stamp >= sent
                    && let Some(c) = doc.get("c")
                {
                    if c["on"] == true
                        && c["view"] == "castbar"
                        && c["pos"] == slot.0
                        && c["chooser"].is_object()
                    {
                        self.add = Some(HomeAdd::Choosing(slot, stamp));
                    } else if matches!(self.add, Some(HomeAdd::Choosing(..))) {
                        self.add = None;
                    }
                }
                return;
            }
            Some("castbarack") => {
                if let Some(HomeAdd::Choosing(slot, sent)) = self.add
                    && stamp >= sent
                    && matches!(self.visit, Visit::Held(_))
                    && doc.get("op").is_some_and(|v| v == "put")
                    && doc.get("ok").is_some_and(|v| v == true)
                    && doc.get("s").is_some_and(|v| v == slot.0)
                    && !["q", "f", "p"].iter().any(|key| doc.contains_key(*key))
                {
                    self.add = Some(HomeAdd::Placed);
                }
                return;
            }
            Some("spellsaveack") => {
                if let Some(SaveRequest::Sent {
                    revision,
                    nonce,
                    sent,
                    until,
                }) = self.save
                    && (sent..until).contains(&stamp)
                    && doc.get("rev").and_then(Value::as_u64) == Some(revision)
                    && doc.get("nonce").and_then(Value::as_u64) == Some(u64::from(nonce))
                    && let Some(ok) = doc.get("ok").and_then(Value::as_bool)
                {
                    let result = if ok {
                        Ok(())
                    } else {
                        Err(match doc.get("why").and_then(Value::as_str) {
                            Some("stale" | "slot" | "spell") => DIALOG_CHANGED,
                            Some("bar") => BAR_CHANGED,
                            Some("combat") => "WoW is in combat.",
                            Some("busy") => "WoW is busy. Try saving again.",
                            _ => "WoW could not save this binding.",
                        })
                    };
                    self.finish_save(result.map_err(str::to_owned));
                }
                return;
            }
            Some("spells") => (&mut self.book, doc.get("s").cloned().unwrap_or_default()),
            Some("castbar") => (&mut self.bar, Value::Object(doc.clone())),
            Some("spellsctl") => (&mut self.ctl, doc.get("ctl").cloned().unwrap_or_default()),
            _ => return,
        };
        if target.as_ref().is_none_or(|(last, _)| stamp >= *last) {
            if doc["type"] == "spellsctl"
                && let Some(request) = &mut self.request
                && stamp >= request.sent
                && let Some(ticket) = request.ticket
                && value["armadaAck"] == ticket
            {
                request.accepted = Some(value["note"] != "armada-refused");
            }
            if doc["type"] == "spellsctl" {
                if self.request.is_none()
                    && self.save.is_none()
                    && matches!(value["note"].as_str(), Some("bound" | "bind-cancel"))
                {
                    self.status.clear();
                }
                // A close can race the first two reports ("taken", then "croom"). Only
                // the latter identifies this visit. Never adopt another room's capture.
                let opened = controller_capture(&value).filter(|_| value["note"] == "croom");
                match self.release {
                    Some((Release::Opening(sent), until)) if stamp >= sent => {
                        if let Some(id) = opened {
                            self.release = Some((Release::Controller(id), until));
                        } else if value["note"] == "croom-nopad" {
                            self.release = None;
                        }
                    }
                    Some((Release::Controller(id), _))
                        if controller_capture(&value) != Some(id) =>
                    {
                        self.release = None;
                        if self
                            .request
                            .as_ref()
                            .is_some_and(|r| r.action == SpellAction::Close(id))
                        {
                            self.request = None;
                            self.status.clear();
                        }
                    }
                    _ => {}
                }
                match self.visit {
                    Visit::Opening(sent) if stamp >= sent => {
                        if let Some(id) = opened {
                            self.visit = Visit::Held(id);
                            self.status.clear();
                        } else if value["note"] == "croom-nopad" {
                            self.visit = Visit::Idle;
                            self.add = None;
                            self.status = "WoW could not give the Controller room focus.".into();
                        }
                    }
                    Visit::Held(id) if controller_capture(&value) != Some(id) => {
                        self.visit = Visit::Released;
                        self.add = None;
                        self.request = None;
                    }
                    _ => {}
                }
            }
            *target = Some((stamp, value));
        }
    }

    pub(super) fn invalidate(&mut self) {
        self.interrupt_save();
        *self = Self {
            save_result: self.save_result.take(),
            ..Self::default()
        };
    }

    fn interrupt_save(&mut self) {
        if self.save.take().is_some() {
            self.save_result = Some(Err(
                "Save interrupted. Check the slot in WoW to confirm the binding.".into(),
            ));
        }
    }

    fn finish_save(&mut self, result: Result<(), String>) {
        self.save = None;
        self.status = result.as_ref().err().cloned().unwrap_or_default();
        self.save_result = Some(result);
    }

    fn save_cell_code(
        &self,
        spell: Spell,
        revision: u64,
        target: SaveTarget,
        now: Clock,
    ) -> Result<u32, &'static str> {
        let book = self.book(Some(spell), now)?;
        let binding = &book["binding"];
        if book["win"]["save"] != "s1"
            || integer(&binding["rev"], 1, SAVE_REV_MAX).map(u64::from) != Some(revision)
        {
            return Err(DIALOG_CHANGED);
        }
        if book["combat"] == true {
            return Err("WoW is in combat.");
        }
        match target {
            SaveTarget::Controller {
                combat,
                form: form @ 0..=10,
                set: set @ 1..=4,
                pos: pos @ 1..=10,
                side,
            } => {
                let layer = if combat { "combat" } else { "normal" };
                let wings = &binding[layer][usize::from(form)];
                let slot = &wings["sets"][usize::from(set - 1)][usize::from(pos - 1)];
                if !slot.is_object()
                    || match side {
                        Side::Press => slot["locked"] != false,
                        Side::Alternate => slot["canHold"] != true,
                    }
                {
                    return Err(DIALOG_CHANGED);
                }
                Ok(u32::from(form) * 160
                    + u32::from(combat) * 80
                    + u32::from(set - 1) * 20
                    + u32::from(pos - 1) * 2
                    + side as u32)
            }
            SaveTarget::Bar { combat, slot } => {
                let bar = Self::current(&self.bar, now).ok_or(BAR_CHANGED)?;
                if binding["cboff"] != false
                    || !binding["barRev"].as_u64().is_some_and(|rev| rev != 0)
                    || bar["armadaRev"] != binding["barRev"]
                    || bar["fight"] == true
                    || bar["any"] != 1
                    || !bar_available(bar, combat)
                {
                    return Err(BAR_CHANGED);
                }
                Ok(1760 + u32::from(combat) * 8 + u32::from(slot.number() - 1))
            }
            _ => Err(DIALOG_CHANGED),
        }
    }

    fn current<'a>(report: &'a Option<(SystemTime, Value)>, now: Clock) -> Option<&'a Value> {
        let (stamp, value) = report.as_ref()?;
        now.wall
            .duration_since(*stamp)
            .is_ok_and(|age| age < FRESH_TIME)
            .then_some(value)
    }

    fn book(&self, spell: Option<Spell>, now: Clock) -> Result<&Value, &'static str> {
        let book =
            Self::current(&self.book, now).ok_or("Waiting for a fresh Spellbook from WoW.")?;
        let Some(spell) = spell else { return Ok(book) };
        let known = [(&book["items"], false), (&book["pet"]["items"], true)]
            .into_iter()
            .any(|(items, pet)| {
                items.as_array().is_some_and(|items| {
                    items
                        .iter()
                        .any(|item| Spell::from_entry(item, pet) == Some(spell))
                })
            });
        known.then_some(book).ok_or(DIALOG_CHANGED)
    }

    fn cells(
        &self,
        action: SpellAction,
        now: Clock,
        ctl: &Value,
    ) -> Result<Vec<u32>, &'static str> {
        let book = self.book(action.spell(), now)?;
        let win = &book["win"];
        if !ctl["mapRev"].is_u64() || ctl["mapRev"] != win["mapRev"] {
            return Err(DIALOG_CHANGED);
        }
        let column = |name: &str| win_column(win, name);
        let groups = |pair: [u8; 2]| {
            pair.into_iter()
                .map(|g| column(&format!("vb{g}")))
                .collect()
        };
        let bar_for = |target: BarTarget| {
            Self::current(&self.bar, now)
                .filter(|bar| {
                    bar["armadaRev"] == target.revision
                        && ctl["armadaBar"] == target.revision
                        && ctl["cboff"] != true
                        && bar["fight"] != true
                        && bar["any"] == 1
                        && bar_available(bar, false)
                })
                .ok_or(BAR_CHANGED)
        };
        if let SpellAction::Arrange { from, to } = action {
            let bar = bar_for(from)?;
            if !book_room(ctl)
                || ctl["on"] != false
                || ctl["mode"] != "book"
                || win["armada"] != "c1"
                || to == Some(from.slot)
                || !BarLayer::Base
                    .entry(bar, from.slot)
                    .is_some_and(|e| e["q"] != 1)
                || to
                    .and_then(|s| BarLayer::Base.entry(bar, s))
                    .is_some_and(|e| e["q"] == 1)
            {
                return Err(BAR_CHANGED);
            }
            let op = from.slot.0 - 1;
            return groups([op, (op + to.map_or(9, BarSlot::number)) % 13]);
        }
        if let SpellAction::EditButton {
            capture,
            revision,
            edit,
        } = action
        {
            if self.visit != Visit::Held(capture)
                || controller_capture(ctl) != Some(capture)
                || ctl["armadaRev"] != revision
                || win["armada"] != "c1"
            {
                return Err("The controller selection changed. Select the button again.");
            }
            if let Edit::Bar(target) | Edit::Add(target) = edit {
                let bar = bar_for(target)?;
                if matches!(edit, Edit::Add(_)) && BarLayer::Base.entry(bar, target.slot).is_some()
                {
                    return Err(BAR_CHANGED);
                }
            }
            return groups(edit.groups()?);
        }
        if !book_room(ctl)
            && !matches!(action, SpellAction::Close(id) if controller_capture(ctl) == Some(id))
        {
            return Err(DIALOG_CHANGED);
        }
        if let SpellAction::Close(capture) = action {
            if ctl["on"] != true || ctl["via"] != "touch" || ctl["armadaCapture"] != capture {
                return Err(DIALOG_CHANGED);
            }
            return Ok(vec![column("vo0")?]);
        }
        let spell = action.spell().expect("assignment requires a spell");
        if ctl["on"] != true || ctl["sel"] != spell.id {
            return Err(DIALOG_CHANGED);
        }
        if ctl["bind"] != spell.id || destination(ctl).is_none() {
            return Err(DIALOG_CHANGED);
        }
        if let SpellAction::Binding { revision, op, .. } = action {
            if ctl["wings"]["rev"] != revision {
                return Err(DIALOG_CHANGED);
            }
            return groups(op.groups(ctl)?);
        }
        if !ctl["wings"]["review"].is_null() {
            return Err(DIALOG_CHANGED);
        }
        let (combat, code) = match action {
            SpellAction::Tab(_, Destination::Controller { combat }) => {
                return Ok(vec![column(if combat { "bfon" } else { "bfoff" })?]);
            }
            SpellAction::Tab(_, Destination::Bar { combat }) => {
                (combat, if combat { 10 } else { 9 })
            }
            SpellAction::Slot(_, combat, slot)
                if destination(ctl) == Some(Destination::Bar { combat }) =>
            {
                (combat, slot.number())
            }
            _ => return Err(DIALOG_CHANGED),
        };
        if ctl["cboff"] == true {
            return Err("Tap to cast is turned off in WoW.");
        }
        if !Self::current(&self.bar, now).is_some_and(|bar| bar_available(bar, combat)) {
            return Err("Waiting for the enabled tap-to-cast bar from WoW.");
        }
        Ok(vec![column(&format!("vo{code}"))?])
    }
}

fn win_column(win: &Value, name: &str) -> Result<u32, &'static str> {
    let column = integer(&win[name], 0, 39).ok_or(BAD_CELL)?;
    let unique = win.as_object().is_some_and(|fields| {
        fields
            .iter()
            .filter(|(key, value)| {
                key.as_str() != "mapRev" && value.as_u64() == Some(column.into())
            })
            .count()
            == 1
    });
    unique.then_some(column).ok_or(BAD_CELL)
}

fn spell_tap(
    hub: &FreshHub,
    col: u32,
    expires: SystemTime,
    now: Clock,
) -> Result<Tap, &'static str> {
    let pad = &hub.data["pad"];
    if pad["rows"]["spells"] != 3 || !matches!(pad["sizes"]["spells"].as_u64(), Some(40 | 60)) {
        return Err(BAD_CELL);
    }
    let mut tap = hub.tap(TapRow::parse(pad, "spells")?.aim(col)?, now);
    tap.expires = tap.expires.min(expires);
    Ok(tap)
}

fn save_frame(revision: u64, nonce: u32, number: u32, target: u32) -> impl Iterator<Item = u32> {
    const FIRST_DIGIT: u32 = 40;
    const START_FRAME: u32 = 57;
    const COMMIT_FRAME: u32 = 58;
    const DIGIT_COLUMNS: u32 = START_FRAME - FIRST_DIGIT;

    let mut payload = format!("{revision:07x}{nonce:06x}{number:02x}{target:03x}");
    let checksum = payload
        .bytes()
        .fold(0, |sum, byte| (sum * 257 + u32::from(byte)) % 65521);
    use std::fmt::Write;
    write!(payload, "{checksum:04x}").expect("writing to String");

    let data = payload.into_bytes().into_iter().scan(0, |previous, byte| {
        let relative_digit = (byte as char).to_digit(16).expect("hex digit");
        *previous = (*previous + relative_digit + 1) % DIGIT_COLUMNS;
        Some(FIRST_DIGIT + *previous)
    });
    std::iter::once(START_FRAME)
        .chain(data)
        .chain(std::iter::once(COMMIT_FRAME))
}

impl InputControls {
    pub(crate) fn enter_controller(&mut self) {
        self.enter_controller_at(Clock::now());
    }

    pub(super) fn enter_controller_at(&mut self, now: Clock) {
        self.state.armada_pad.handoff();
        self.state.spells.visit = Visit::Queued(now.wall + POST_TIME);
        self.state.spells.status = "Waiting for WoW…".into();
        self.collect_reply();
        self.advance_spell(now);
    }

    pub(crate) fn cast_bar(&mut self, target: BarTarget, layer: BarLayer) -> io::Result<()> {
        self.cast_bar_at(target, layer, Clock::now())
    }

    pub(super) fn cast_bar_at(
        &mut self,
        target: BarTarget,
        layer: BarLayer,
        now: Clock,
    ) -> io::Result<()> {
        self.collect_reply();
        if self.pending.is_some() || self.state.setting.is_some() || self.spell_request_pending() {
            return Err(io::Error::other("Waiting for the previous game request."));
        }
        let hub = self.state.fresh_hub(now).map_err(io::Error::other)?;
        let pad = &hub.data["pad"];
        let report = SpellFeed::current(&self.state.spells.bar, now)
            .filter(|bar| bar["armadaRev"] == target.revision && layer.available(bar))
            .ok_or_else(|| io::Error::other(BAR_CHANGED))?;
        let cell = match layer {
            BarLayer::Base => target.slot.0 - 1,
            BarLayer::Combat => target.slot.0 + 8,
            BarLayer::Party => target.slot.0 + 16,
        };
        if hub.data["typing"] != false
            || pad["rows"]["castbar"] != 31
            || pad["sizes"]["castbar"] != 25
            || !layer
                .entry(report, target.slot)
                .is_some_and(|e| e["c"] == cell && e["q"] != 1 && e["miss"] != 1)
        {
            return Err(io::Error::other(BAD_CELL));
        }
        let aim = TapRow::parse(pad, "castbar")
            .and_then(|row| row.aim(cell.into()))
            .map_err(io::Error::other)?;
        self.post_cast(CastCell::Bar(target, layer), hub.tap(aim, now), now)
    }

    pub(crate) fn add_to_bar(&mut self, target: BarTarget) {
        self.state.spells.add = Some(HomeAdd::Waiting(target));
    }

    pub(crate) fn bar_added(&self) -> bool {
        matches!(self.state.spells.add, Some(HomeAdd::Placed))
    }

    pub(crate) fn controller_released(&self) -> bool {
        self.state.spells.visit == Visit::Released
    }

    pub(crate) fn controller_capture(&self) -> Option<u64> {
        match self.state.spells.visit {
            Visit::Held(id) => Some(id),
            _ => None,
        }
    }

    fn open_controller(&mut self, now: Clock, deadline: SystemTime) -> Result<(), &'static str> {
        let hub = self.state.fresh_hub(now)?;
        self.state.settings_ready(hub, now)?;
        let win = &self.state.spells.book(None, now)?["win"];
        if win["armada"] != "c1" || hub.pad_layout.is_none() {
            return Err("Update the packaged Controller add-on to edit buttons.");
        }
        let tap = spell_tap(hub, win_column(win, "croom")?, deadline, now)?;
        self.post(tap, PostOrigin::Spell, now.steady)
            .map_err(|_| "WoW touch transport is unavailable.")?;
        self.state.spells.visit = Visit::Opening(now.wall);
        Ok(())
    }

    pub(crate) fn spell_action(&mut self, action: SpellAction) -> io::Result<()> {
        let result = self.spell_action_at(action, Clock::now());
        if let Err(error) = &result {
            self.state.spells.status = error.to_string();
        }
        result
    }

    pub(super) fn spell_action_at(&mut self, action: SpellAction, now: Clock) -> io::Result<()> {
        self.collect_reply();
        if let SpellAction::Save {
            spell,
            revision,
            target,
        } = action
        {
            let feed = &mut self.state.spells;
            if feed.save.is_some() || feed.request.is_some() || feed.release.is_some() {
                return Err(io::Error::other(
                    "Waiting for the previous Spellbook request.",
                ));
            }
            feed.save_result = None;
            feed.save = Some(SaveRequest::Queued {
                spell,
                revision,
                target,
                until: now.wall + POST_TIME,
            });
            feed.status = "Saving in WoW…".into();
            self.advance_spell_save(now);
            return Ok(());
        }
        if self.pending.is_some()
            || self.state.setting.is_some()
            || self.spell_request_pending()
            || (action.spell().is_none() && self.state.next.is_some_and(|at| now.steady < at))
        {
            return Err(io::Error::other("Waiting for the previous game request."));
        }
        let hub = self.state.fresh_hub(now).map_err(io::Error::other)?;
        self.state
            .settings_ready(hub, now)
            .map_err(io::Error::other)?;
        let book = self
            .state
            .spells
            .book(action.spell(), now)
            .map_err(io::Error::other)?;
        let guard = win_column(&book["win"], "guard").map_err(|_| {
            io::Error::other("Update the packaged Spellbook add-on to bind by touch.")
        })?;
        let expires = now.wall + GESTURE;
        let tap = spell_tap(hub, guard, expires, now).map_err(io::Error::other)?;
        let cancelled = Arc::new(AtomicBool::new(false));
        self.send(
            Dispatch::Spaced {
                taps: vec![(("spells", guard), tap)],
                cancelled: Some(cancelled.clone()),
            },
            PostOrigin::Spell,
            now.steady,
        )?;
        self.state.spells.status = "Waiting for WoW…".into();
        self.state.spells.request = Some(Request {
            cancelled,
            action,
            sent: now.wall,
            expires,
            ticket: None,
            accepted: None,
        });
        Ok(())
    }

    pub(crate) fn spell_status(&self) -> &str {
        &self.state.spells.status
    }

    pub(crate) fn arranging_bar(&self) -> bool {
        self.state
            .spells
            .request
            .as_ref()
            .is_some_and(|r| matches!(r.action, SpellAction::Arrange { .. }))
    }

    pub(crate) fn spell_request_pending(&self) -> bool {
        self.state.spells.request.is_some() || self.state.spells.save.is_some()
    }

    pub(crate) fn take_spell_save_result(&mut self) -> Option<Result<(), String>> {
        self.state.spells.save_result.take()
    }

    pub(super) fn spell_save_transport_failed(&mut self, error: io::Error) {
        if matches!(self.state.spells.save, Some(SaveRequest::Sent { .. })) {
            self.state.spells.finish_save(Err(error.to_string()));
        }
    }

    pub(crate) fn cancel_spell_request(&mut self) {
        self.state.spells.add = None;
        if let Some(request) = self.state.spells.request.take() {
            request.cancelled.store(true, Ordering::Release);
        }
        self.state.spells.interrupt_save();
        self.state.spells.status.clear();
    }

    pub(crate) fn leave_spellbook(&mut self) {
        self.leave_spellbook_at(SystemTime::now());
    }

    pub(super) fn leave_spellbook_at(&mut self, now: SystemTime) {
        let feed = &mut self.state.spells;
        feed.add = None;
        let target = match std::mem::take(&mut feed.visit) {
            Visit::Opening(sent) => Release::Opening(sent),
            Visit::Held(id) => Release::Controller(id),
            Visit::Queued(_) | Visit::Released => return,
            Visit::Idle => {
                if feed.release.is_some()
                    || (feed.request.is_none()
                        && !feed.ctl.as_ref().is_some_and(|(_, ctl)| {
                            book_room(ctl) && ctl["via"] == "touch" && ctl["armadaCapture"].is_u64()
                        }))
                {
                    return;
                }
                Release::Book
            }
        };
        self.cancel_spell_request();
        self.state.spells.release = Some((target, now + POST_TIME));
    }

    pub(crate) fn finish_spellbook(&mut self) -> bool {
        self.collect_reply();
        self.advance_spell(Clock::now());
        self.state.spells.release.is_none() && !self.spell_request_pending()
    }

    pub(crate) fn enter_spellbook(&mut self) {
        if matches!(self.state.spells.release, Some((Release::Book, _))) {
            self.state.spells.release = None;
        }
        self.state.spells.status.clear();
    }

    pub(super) fn advance_spell(&mut self, now: Clock) {
        self.advance_spell_save(now);
        if self.state.spells.save.is_some() {
            return;
        }
        if let Some((target, until)) = self.state.spells.release {
            let capture = match target {
                Release::Opening(_) => None,
                Release::Controller(id) => Some(id),
                Release::Book => self.state.spells.ctl.as_ref().and_then(|(_, ctl)| {
                    (book_room(ctl) && ctl["on"] == true && ctl["via"] == "touch")
                        .then(|| ctl["armadaCapture"].as_u64())
                        .flatten()
                }),
            };
            if now.wall >= until {
                self.state.spells.release = None;
            } else if let Some(capture) = capture
                && self.pending.is_none()
                && self.state.spells.request.is_none()
                && self.state.next.is_none_or(|at| at <= now.steady)
            {
                let sent = self.spell_action_at(SpellAction::Close(capture), now);
                // Retain the Controller id until the game confirms release. A refused
                // guard can be retried, but can never adopt a newer capture.
                if sent.is_ok() && target == Release::Book {
                    self.state.spells.release = None;
                }
            }
        }

        if self.state.spells.release.is_none() && self.state.spells.request.is_none() {
            match self.state.spells.visit {
                Visit::Queued(deadline) if now.wall < deadline => {
                    if self.pending.is_none()
                        && !self.state.book.releasing_macros()
                        && self.state.setting.is_none()
                        && let Err(error) = self.open_controller(now, deadline)
                    {
                        self.state.spells.status = error.into();
                    }
                }
                Visit::Held(capture)
                    if self.pending.is_none()
                        && self.state.next.is_none_or(|at| at <= now.steady) =>
                {
                    if let Some(HomeAdd::Waiting(target)) = self.state.spells.add {
                        let revision = self
                            .state
                            .spells
                            .ctl
                            .as_ref()
                            .filter(|(_, ctl)| ctl["note"] == "croom")
                            .and_then(|(_, ctl)| ctl["armadaRev"].as_u64());
                        self.state.spells.add = None;
                        if let Some(revision) = revision {
                            let action = SpellAction::EditButton {
                                capture,
                                revision,
                                edit: Edit::Add(target),
                            };
                            if let Err(error) = self.spell_action_at(action, now) {
                                self.state.spells.status = error.to_string();
                            }
                        }
                    }
                }
                Visit::Opening(sent) if now.wall < sent + POST_TIME => {}
                Visit::Queued(_) | Visit::Opening(_) => {
                    self.state.spells.visit = Visit::Idle;
                    self.state.spells.add = None;
                    self.state.spells.status = "WoW did not confirm Controller focus.".into();
                    self.state.armada_pad.request_release(now.steady);
                }
                _ => {}
            }
        }
        let Some(mut r) = self.state.spells.request.take() else {
            return;
        };
        let result = self.advance_spell_request(&mut r, now);
        match result {
            Ok(true) => self.state.spells.request = Some(r),
            Ok(false) => self.state.spells.status.clear(),
            Err(reason) => {
                if matches!(
                    r.action,
                    SpellAction::EditButton {
                        edit: Edit::Add(_),
                        ..
                    }
                ) {
                    self.state.spells.add = None;
                }
                self.state.spells.status = reason.into()
            }
        }
    }

    fn advance_spell_save(&mut self, now: Clock) {
        let result = match self.state.spells.save {
            Some(SaveRequest::Queued { until, .. }) if now.wall >= until => {
                Err("WoW was busy when you tried to save.".into())
            }
            Some(SaveRequest::Sent { until, .. }) if now.wall >= until => {
                Err("WoW did not confirm the Spellbook save.".into())
            }
            Some(SaveRequest::Queued {
                spell,
                revision,
                target,
                ..
            }) if self.pending.is_none()
                && self.state.setting.is_none()
                && self.state.next.is_none_or(|at| at <= now.steady) =>
            {
                self.send_spell_save(spell, revision, target, now)
            }
            _ => return,
        };
        if let Err(error) = result {
            self.state.spells.finish_save(Err(error));
        }
    }

    fn send_spell_save(
        &mut self,
        spell: Spell,
        revision: u64,
        target: SaveTarget,
        now: Clock,
    ) -> Result<(), String> {
        let hub = self.state.fresh_hub(now)?;
        self.state.settings_ready(hub, now)?;
        let code = self
            .state
            .spells
            .save_cell_code(spell, revision, target, now)?;
        let pad = &hub.data["pad"];
        if pad["rows"]["spells"] != 3 || pad["sizes"]["spells"] != 60 {
            return Err("Update the packaged Spellbook add-on to save bindings.".into());
        }
        let row = TapRow::parse(pad, "spells")?;
        let expires =
            (now.wall + SAVE_TIME.min(hub.expires - now.steady)).min(hub.published + FRESH_TIME);
        let nonce = NEXT_SAVE.fetch_add(1, Ordering::Relaxed) & SAVE_NONCE_MASK;
        let taps = save_frame(revision, nonce, spell.number, code)
            .map(|column| {
                Ok(Tap {
                    aim: row.aim(column)?,
                    published: hub.published,
                    expires,
                })
            })
            .collect::<Result<Vec<_>, &'static str>>()?;
        self.send(
            Dispatch::One(super::Request::TapSequence(taps)),
            PostOrigin::SpellSave,
            now.steady,
        )
        .map_err(|error| error.to_string())?;
        self.state.spells.save = Some(SaveRequest::Sent {
            revision,
            nonce,
            sent: now.wall,
            until: expires + POST_TIME,
        });
        Ok(())
    }

    fn advance_spell_request(&mut self, r: &mut Request, now: Clock) -> Result<bool, &'static str> {
        match r.accepted {
            Some(true) => return Ok(false),
            Some(false) if matches!(r.action, SpellAction::EditButton { .. }) => {
                return Err("WoW declined the controller change.");
            }
            Some(false) if matches!(r.action, SpellAction::Binding { .. }) => {
                return Err("Binding not saved. Check the slot and try again.");
            }
            Some(false) if matches!(r.action, SpellAction::Arrange { .. }) => {
                return Err(BAR_CHANGED);
            }
            Some(false) => return Err(DIALOG_CHANGED),
            None => {}
        }
        if now.wall
            >= r.expires
                + if r.ticket.is_some() {
                    POST_TIME
                } else {
                    Duration::ZERO
                }
        {
            return Err("WoW did not confirm the Spellbook request.");
        }
        let Some((stamp, ctl)) = &self.state.spells.ctl else {
            return Ok(true);
        };
        if *stamp < r.sent {
            return Ok(true);
        }
        if r.ticket.is_some() {
            return Ok(true);
        }
        let Some(ticket) = ctl["guard"]
            .as_u64()
            .filter(|_| ctl["note"] == "armada-ready" && self.pending.is_none())
        else {
            return Ok(true);
        };
        let hub = self.state.fresh_hub(now)?;
        self.state.settings_ready(hub, now)?;
        let cells = self.state.spells.cells(r.action, now, ctl)?;
        let taps = cells
            .into_iter()
            .map(|col| spell_tap(hub, col, r.expires, now).map(|tap| (("spells", col), tap)))
            .collect::<Result<Vec<_>, _>>()?;
        self.send(
            Dispatch::Spaced {
                taps,
                cancelled: Some(r.cancelled.clone()),
            },
            PostOrigin::Spell,
            now.steady,
        )
        .map_err(|_| "WoW touch transport is unavailable.")?;
        if let SpellAction::EditButton {
            edit: Edit::Add(target),
            ..
        } = r.action
        {
            self.state.spells.add = Some(HomeAdd::Opening(target.slot, now.wall));
        }
        r.ticket = Some(ticket);
        Ok(true)
    }
}

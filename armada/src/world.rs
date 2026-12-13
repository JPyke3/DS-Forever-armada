use std::collections::{BTreeMap, VecDeque};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};

use regex::bytes::Regex;
pub(crate) mod chat;
pub(crate) mod holds;
pub(crate) mod interact;
mod log_padding;
pub(crate) mod npc;
pub(crate) mod social;
use serde_json::{Map, Value};

pub(crate) use log_padding::open_session_log;
use log_padding::{PaddingReclaim, punch_hole};

const READ_BYTES: usize = 256 * 1024;
const BACKLOG_BYTES: u64 = 8 * 1024 * 1024;
const ANCHOR_BYTES: usize = 64;

const MAX_LINE_BYTES: usize = 32 * 1024;
const MAX_DOCUMENT_BYTES: usize = 2 * 1024 * 1024;
const MAX_PARTS: u32 = 4096;
const MAX_PENDING: usize = 8;
const MAGIC: &[u8] = b"WCB1|";
static HEADER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([0-9]{1,10})\|([0-9]{1,4})/([0-9]{1,4})\|").unwrap());
pub(crate) static LOG_TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^([0-9]{1,2})/([0-9]{1,2}) +([0-9]{2}):([0-9]{2}):([0-9]{2})\.([0-9]{3}) +\[N\]\[Lua\] +WCB1\|",
    )
    .unwrap()
});

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum HudLayer {
    #[default]
    Base,
    LeftTrigger,
    RightTrigger,
    BothTriggers,
    Friendly,
    Hostile,
    Shortcuts,
}

impl HudLayer {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Base => "n",
            Self::LeftTrigger => "lt",
            Self::RightTrigger => "rt",
            Self::BothTriggers => "lr",
            Self::Friendly => "fr",
            Self::Hostile => "ho",
            Self::Shortcuts => "sc",
        }
    }

    pub(crate) fn from_report(value: &Value) -> Option<Self> {
        let key = value.as_str()?;
        [
            Self::Base,
            Self::LeftTrigger,
            Self::RightTrigger,
            Self::BothTriggers,
            Self::Friendly,
            Self::Hostile,
            Self::Shortcuts,
        ]
        .into_iter()
        .find(|layer| layer.key() == key)
    }
}

#[derive(Default)]
struct LogRead {
    status: Option<String>,
    chunk: Vec<u8>,
    restarted: bool,
    skip_line: bool,
}

struct Revision {
    identity: (u64, u64),
    size: u64,
}

impl From<&Metadata> for Revision {
    fn from(info: &Metadata) -> Self {
        Self {
            identity: (info.dev(), info.ino()),
            size: info.len(),
        }
    }
}

struct LogTail {
    path: PathBuf,
    identity: Option<(u64, u64)>,
    offset: u64,
    anchor: Vec<u8>,
    padding: Option<PaddingReclaim>,
}

impl LogTail {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            identity: None,
            offset: 0,
            anchor: Vec::new(),
            padding: None,
        }
    }

    fn read(&mut self) -> LogRead {
        // Open every poll. A matching mtime is not proof the bytes are unchanged:
        // whole-second filesystems leave it put, and a coarse clock can repeat one
        // non-zero mtime across writes a few milliseconds apart. The cursor anchor
        // shows a same-size rewrite. A 64-byte head does not: the replacement can
        // share that prefix and differ at the cursor.
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&self.path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                self.padding = None;
                let restarted = self.identity.take().is_some();
                self.offset = 0;
                self.anchor.clear();
                return LogRead {
                    status: Some("Waiting for WoW to create General.log".into()),
                    restarted,
                    ..LogRead::default()
                };
            }
            Err(error) => {
                self.padding = None;
                return LogRead {
                    status: Some(format!("Cannot open General.log: {error}")),
                    ..LogRead::default()
                };
            }
        };

        self.read_file(&file).unwrap_or_else(|error| {
            self.padding = None;
            LogRead {
                status: Some(format!("Cannot read General.log: {error}")),
                ..LogRead::default()
            }
        })
    }

    fn read_file(&mut self, file: &File) -> io::Result<LogRead> {
        let info = file.metadata()?;
        if !info.is_file() {
            self.padding = None;
            return Ok(LogRead {
                status: Some("General.log is not a regular file".into()),
                ..LogRead::default()
            });
        }

        let revision = Revision::from(&info);
        // WoW can truncate and write past the old offset between polls.
        let restarted = self.identity != Some(revision.identity)
            || revision.size < self.offset
            || !self.anchor_matches(file)?;
        let offset = if restarted {
            revision.size.saturating_sub(BACKLOG_BYTES)
        } else {
            self.offset
        };
        let mut previous = [0];
        let skip_line = restarted
            && offset > 0
            && (file.read_at(&mut previous, offset - 1)? != 1 || previous != *b"\n");

        let mut chunk = vec![0; (revision.size - offset).min(READ_BYTES as u64) as usize];
        let size = file.read_at(&mut chunk, offset)?;
        chunk.truncate(size);

        if restarted && self.identity.is_some() {
            self.padding = None;
        } else if restarted && let Some(padding) = &mut self.padding {
            padding.begin_at(offset);
        }
        self.reclaim_padding(&info, punch_hole);

        if restarted {
            self.anchor.clear();
        }
        self.anchor
            .extend_from_slice(&chunk[chunk.len().saturating_sub(ANCHOR_BYTES)..]);
        self.anchor
            .drain(..self.anchor.len().saturating_sub(ANCHOR_BYTES));
        self.identity = Some(revision.identity);
        self.offset = offset + size as u64;
        Ok(LogRead {
            chunk,
            restarted,
            skip_line,
            ..LogRead::default()
        })
    }

    fn anchor_matches(&self, file: &File) -> io::Result<bool> {
        let mut bytes = [0; ANCHOR_BYTES];
        let count = file.read_at(
            &mut bytes[..self.anchor.len()],
            self.offset - self.anchor.len() as u64,
        )?;
        Ok(bytes[..count] == self.anchor)
    }

    fn reclaim_padding(
        &mut self,
        info: &Metadata,
        punch: impl FnMut(&File, u64, u64) -> io::Result<()>,
    ) {
        // The old cursor contains only bytes delivered by previous polls.
        let limit = self.offset.saturating_sub(BACKLOG_BYTES + 1);
        if let Some(padding) = &mut self.padding
            && padding.scan(&self.path, info, limit, punch).is_err()
        {
            self.padding = None;
        }
    }
}

struct Fragments {
    first_sequence: u32,
    total: u32,
    parts: BTreeMap<u32, Vec<u8>>,
    size: usize,
}

#[derive(Default)]
struct WcbAssembler {
    line: Vec<u8>,
    skip_line: bool,
    pending: VecDeque<Fragments>,
    last_sequence: Option<u32>,
    gaps: u64,
}

pub enum LogObservation<'a> {
    Restart,
    Invalidated,
    Document(&'a Map<String, Value>, &'a [u8]),
}

impl WcbAssembler {
    fn feed(
        &mut self,
        chunk: &[u8],
        mut accept: impl FnMut(Map<String, Value>, &[u8]),
        mut invalidate: impl FnMut(),
    ) {
        let mut line = std::mem::take(&mut self.line);
        for bytes in chunk.split_inclusive(|&byte| byte == b'\n') {
            let complete = bytes.ends_with(b"\n");
            let piece = bytes.strip_suffix(b"\n").unwrap_or(bytes);
            if !self.skip_line {
                let zeros = piece.iter().filter(|&&byte| byte == 0).count();
                if line.len() + piece.len() - zeros <= MAX_LINE_BYTES {
                    if zeros == 0 {
                        line.extend_from_slice(piece);
                    } else {
                        line.extend(piece.iter().copied().filter(|&byte| byte != 0));
                    }
                    if complete {
                        let gaps = self.gaps;
                        let document = self.parse_line(&line);
                        if self.gaps != gaps || matches!(document, Some(Err(_))) {
                            invalidate();
                        }
                        if let Some(Ok(doc)) = document {
                            accept(doc, &line);
                        }
                    }
                } else {
                    self.skip_line = true;
                    line.clear();
                }
            }
            if complete {
                self.skip_line = false;
                line.clear();
            }
        }
        self.line = line;
    }

    fn parse_line(&mut self, line: &[u8]) -> Option<serde_json::Result<Map<String, Value>>> {
        let start = line.windows(MAGIC.len()).position(|bytes| bytes == MAGIC)?;
        let payload = &line[start + MAGIC.len()..];
        let header = HEADER.captures(payload)?;
        let parse = |index: usize| {
            std::str::from_utf8(header.get(index)?.as_bytes())
                .ok()?
                .parse::<u32>()
                .ok()
        };
        let (seq, part, total) = (parse(1)?, parse(2)?, parse(3)?);
        if seq > i32::MAX as u32 || part == 0 || part > total || total > MAX_PARTS {
            return None;
        }
        let first_sequence = seq.checked_sub(part - 1)?;

        if self.last_sequence.is_some_and(|last| seq != last + 1) {
            self.gaps += 1;
        }
        self.last_sequence = Some(seq);

        let mut payload = &payload[header.get(0)?.end()..];
        while let Some(trimmed) = payload.strip_suffix(b"\r") {
            payload = trimmed;
        }
        let joined;
        if total > 1 {
            joined = self.add_fragment(first_sequence, part, total, payload)?;
            payload = &joined;
        }
        let doc = serde_json::from_str::<Map<String, Value>>(&String::from_utf8_lossy(payload));
        if doc
            .as_ref()
            .ok()
            .and_then(|doc| doc.get("type"))
            .and_then(Value::as_str)
            == Some("hello")
        {
            self.pending.clear();
        }
        Some(doc)
    }

    fn add_fragment(
        &mut self,
        first_sequence: u32,
        part: u32,
        total: u32,
        payload: &[u8],
    ) -> Option<Vec<u8>> {
        let position = self
            .pending
            .iter()
            .position(|group| group.first_sequence == first_sequence);
        let index = if let Some(index) = position
            && self.pending[index].total == total
        {
            index
        } else {
            if let Some(index) = position {
                self.pending.remove(index);
            }
            if self.pending.len() == MAX_PENDING {
                self.pending.pop_front();
            }
            self.pending.push_back(Fragments {
                first_sequence,
                total,
                parts: BTreeMap::new(),
                size: 0,
            });
            self.pending.len() - 1
        };
        let group = &mut self.pending[index];
        group.size = group.size + payload.len() - group.parts.get(&part).map_or(0, Vec::len);
        if group.size > MAX_DOCUMENT_BYTES {
            self.pending.remove(index);
            return None;
        }
        group.parts.insert(part, payload.to_vec());
        if group.parts.len() != total as usize {
            return None;
        }

        let group = self.pending.remove(index).unwrap();
        let mut document = Vec::with_capacity(group.size);
        for fragment in group.parts.into_values() {
            document.extend(fragment);
        }
        Some(document)
    }
}

#[derive(Clone, Copy, Default)]
enum Session {
    #[default]
    Waiting,
    Connected,
    LoggedOut,
}

impl Session {
    fn status(self) -> &'static str {
        match self {
            Self::Waiting => "Waiting for WoW Companion add-ons. Enter the world in WoW.",
            Self::Connected => "Receiving WoW Companion data",
            Self::LoggedOut => "Logged out. Waiting for a character.",
        }
    }
}

/// Session state in the add-ons' payload schema. Missing fields index as JSON null.
pub struct World {
    pub fields: Value,
    pub in_world: bool,
    /// Set 529 documents, kept as typed models beside the room state.
    pub docs: Docs,
    aura_at: Option<std::time::SystemTime>,
    before_lock: Option<Auras>,
    session: Session,
    pending_recipes: Option<Value>,
    pub(crate) profession_at: Option<std::time::Instant>,
    pub(crate) profession_opened: bool,
    pub(crate) last_books: BTreeMap<u32, Value>,
    pub(crate) live_bags: bool,
}

impl Default for World {
    fn default() -> Self {
        Self {
            fields: Value::Object(Map::new()),
            in_world: false,
            docs: Docs::default(),
            aura_at: None,
            before_lock: None,
            session: Session::Waiting,
            pending_recipes: None,
            profession_at: None,
            profession_opened: false,
            last_books: BTreeMap::new(),
            live_bags: false,
        }
    }
}

fn retain_bag_metadata(items: &mut [Value], previous: &[Value]) {
    const DISPLAY_FIELDS: [&str; 7] = ["name", "icon", "cls", "sub", "itype", "isub", "desc"];
    let identity = |row: &Value| {
        row["id"]
            .as_u64()
            .filter(|id| (1..=u32::MAX as u64).contains(id))
    };
    let missing = |value: &Value| value.is_null() || value == "";
    let mut known = BTreeMap::new();
    for row in previous {
        let Some(id) = identity(row) else { continue };
        let values = known
            .entry(id)
            .or_insert([&Value::Null; DISPLAY_FIELDS.len()]);
        for (field, value) in DISPLAY_FIELDS.into_iter().zip(values) {
            if !missing(&row[field]) {
                *value = &row[field];
            }
        }
    }
    for item in items {
        let Some(prior) = identity(item).and_then(|id| known.get(&id)) else {
            continue;
        };
        for (field, &value) in DISPLAY_FIELDS.into_iter().zip(prior) {
            if missing(&item[field]) && !value.is_null() {
                item[field] = value.clone();
            }
        }
    }
}

impl World {
    pub(crate) fn visible_auras(&self) -> Option<(&Auras, Option<f64>)> {
        let current = self.docs.auras.as_ref()?;
        let age = self.aura_at?.elapsed().ok()?.as_secs_f64();
        if current.combat || self.fields["actionbar"]["hudS"]["c"] == true || age >= 40. {
            return None;
        }
        let shown = self.before_lock.as_ref().unwrap_or(current);
        Some((shown, current.now.map(|now| now + age)))
    }

    fn reset(&mut self, session: Session) -> bool {
        let changed = self.in_world
            || self.docs != Docs::default()
            || self
                .fields
                .as_object()
                .is_some_and(|fields| !fields.is_empty());
        *self = Self {
            session,
            ..Self::default()
        };
        changed
    }

    fn set(&mut self, key: &str, value: Option<Value>) -> bool {
        replace(self.fields.as_object_mut().unwrap(), key, value)
    }

    fn merge(&mut self, key: &str, updates: Map<String, Value>) -> bool {
        if updates.is_empty() {
            return false;
        }
        let fields = self.fields.as_object_mut().unwrap();
        match fields.get_mut(key).and_then(Value::as_object_mut) {
            Some(object) => merge(object, updates),
            None => replace(fields, key, Some(Value::Object(updates))),
        }
    }

    fn clear_live_controls(&mut self) -> bool {
        self.profession_at = None;
        self.profession_opened = false;
        self.pending_recipes = None;
        let holds = std::mem::take(&mut self.docs.holds);
        let mut changed = std::mem::take(&mut self.live_bags) || holds != holds::Holds::default();
        changed |= self.docs.dialogs.take().is_some();
        changed |= self.docs.interact.take().is_some();
        changed |= self.docs.cast_layout.take().is_some();
        changed |= self.docs.wings.take().is_some();
        // A missing feed or sequence gap can lose the ownership handoff.
        // Quiet polls leave the last acknowledged state alone.
        if let Some(map) = self.fields.get_mut("padmap").and_then(Value::as_object_mut) {
            changed |= map.remove("dpad").is_some();
            changed |= map.remove("fight").is_some();
        }
        self.set("bagsctl", None) || changed
    }

    fn set_bag_controls(&mut self, ctl: Value) -> bool {
        if !ctl["on"].is_boolean() {
            return false;
        }
        let prior = &self.fields["bagsctl"];
        if ctl["sid"] == prior["sid"]
            && let (Some(new), Some(previous)) = (ctl["seq"].as_u64(), prior["seq"].as_u64())
            && new < previous
        {
            return false;
        }
        self.set("bagsctl", Some(ctl))
    }

    fn accept(&mut self, mut doc: Map<String, Value>, live: Option<std::time::Instant>) -> bool {
        match doc.get("type").and_then(Value::as_str) {
            Some("hello") => return self.reset(Session::Connected),
            Some("bye") => return self.reset(Session::LoggedOut),
            None => return false,
            _ if matches!(self.session, Session::LoggedOut) => return false,
            _ => self.session = Session::Connected,
        }

        let was_in_world = self.in_world;
        let mut changed = live.is_some_and(|at| self.docs.holds.observe(&doc, at));
        if doc.get("type").is_some_and(|kind| kind == "load") {
            changed |= self.clear_live_controls();
            changed |= self.docs.pad_tabs.take().is_some();
            changed |= self.docs.alerts.take().is_some();
            changed |= self.docs.interact.take().is_some();
            changed |= self.docs.dialogs.take().is_some();
            changed |= self.docs.shop.take().is_some();
        }
        if matches!(
            doc.get("type").and_then(Value::as_str),
            Some("full" | "pos")
        ) && let Some(bags) = doc.get_mut("bags").and_then(Value::as_object_mut)
        {
            let ctl = bags.remove("ctl");
            if live.is_some() {
                if bags.get("items").is_some_and(Value::is_array) {
                    changed |= !std::mem::replace(&mut self.live_bags, true);
                }
                if let Some(ctl) = ctl.filter(Value::is_object) {
                    changed |= self.set_bag_controls(ctl);
                }
            }
        }
        changed |= match doc.get("type").and_then(Value::as_str).unwrap_or_default() {
            "full" => self.update_full(doc, true),
            "auras" => {
                let next = Auras::parse(&doc);
                // An encounter lock shows the last readable list. A fight clears it.
                if next.combat || !next.locked {
                    self.before_lock = None;
                } else if self
                    .docs
                    .auras
                    .as_ref()
                    .is_some_and(|a| !a.locked && !a.combat)
                {
                    self.before_lock = self.docs.auras.take();
                    if let Some(last) = &mut self.before_lock {
                        last.locked = true;
                    }
                }
                keep(&mut self.docs.auras, Some(next))
            }
            "pos" => self.update_full(doc, false),
            "bagsctl" if live.is_some() => doc
                .remove("ctl")
                .filter(Value::is_object)
                .is_some_and(|ctl| self.set_bag_controls(ctl)),
            "chat" => take_object(&mut doc, "chat").is_some_and(|chat| self.update_chat(chat)),
            "character" => take_object(&mut doc, "c").is_some_and(|character| {
                self.in_world |= has_name(character.get("who").and_then(|who| who.get("name")));
                self.merge("character", character)
            }),
            "facewatch" if doc.get("k").is_some_and(Value::is_object) => {
                let fighting = doc.get("fight") == Some(&Value::Bool(true));
                self.merge(
                    "padmap",
                    Map::from_iter([("fight".into(), Value::Bool(fighting))]),
                )
            }
            "padmap" => take_object(&mut doc, "m").is_some_and(|mut padmap| {
                // The router omits false flags. A release in combat must
                // replace the preceding true even when other fields merge.
                if padmap.contains_key("dpad") && !padmap.contains_key("fight") {
                    let fight = if padmap.get("combat") == Some(&Value::Bool(true)) {
                        Value::Bool(false)
                    } else {
                        Value::Null
                    };
                    padmap.insert("fight".into(), fight);
                }
                padmap.retain(|key, value| match key.as_str() {
                    "sets" => value.is_array(),
                    "dpad" => value.as_object().is_some_and(|dpad| !dpad.is_empty()),
                    _ => true,
                });
                self.merge("padmap", padmap)
            }),
            "lbmap" => self.set("lbmap", Some(Value::Object(doc))),
            "partybox" => {
                if self.fields["party"]["on"].as_bool() == Some(true) {
                    doc.remove("b")
                        .filter(|value| integer(value).is_some())
                        .is_some_and(|box_id| {
                            self.merge("party", Map::from_iter([("box".into(), box_id)]))
                        })
                } else {
                    false
                }
            }
            "castbar" if doc.get("e").is_some_and(Value::is_array) => {
                self.set("castbar", Some(Value::Object(doc)))
            }
            "itemcd" => self.set("itemcd", Some(Value::Object(doc))),
            "partycfg" => self.set(
                "partycfg",
                Some(Value::Object(
                    take_object(&mut doc, "c").unwrap_or_default(),
                )),
            ),
            "talents" => take_object(&mut doc, "t").is_some_and(|tree| self.update_talents(tree)),
            "talentsel" => self.update_talent_selection(doc),
            "prof" => snapshot(&mut doc, "p", |overview| overview["list"].is_array()).is_some_and(
                |overview| {
                    let previous = &self.fields["professions"];
                    if previous["who"] != overview["who"] {
                        self.last_books.clear();
                        self.profession_opened = false;
                    } else if previous["open"] != overview["open"] {
                        self.profession_opened = self.profession_at.is_some()
                            && live.is_some()
                            && overview["open"].is_number();
                    }
                    self.profession_at = live;
                    self.update_professions(overview)
                },
            ),
            "profrec" => snapshot(&mut doc, "p", |book| {
                book["r"].is_array() && positive_id(&book["id"]).is_some()
            })
            .is_some_and(|book| self.update_recipes(book)),
            "social" => self.update_social(doc),
            "calendar" => snapshot(&mut doc, "c", |calendar| {
                calendar["months"].is_array() || has_bool(calendar, &["api", "off", "secret"])
            })
            .is_some_and(|calendar| self.update_calendar(calendar)),
            "party" => self.snapshot(&mut doc, "party", "p", |party| party["m"].is_array()),
            "quests" => self.snapshot(&mut doc, "quests", "q", |quests| quests["list"].is_array()),
            "radial" => self.snapshot(&mut doc, "radial", "r", |radial| {
                radial["items"].is_array() || radial["pins"].is_object()
            }),
            "sradial" => {
                self.snapshot(&mut doc, "sradial", "r", |radial| radial["list"].is_array())
            }
            "pvp" => self.snapshot(&mut doc, "pvp", "pvp", nonempty_object),
            "spellsctl" => {
                let ctl = doc.remove("ctl").filter(Value::is_object);
                if ctl
                    .as_ref()
                    .is_some_and(|c| c["note"] == "bind-wait" || c["on"] != true)
                {
                    self.set("spellsack", None);
                }
                self.set("spellsctl", ctl)
            }
            "spellsack"
                if matches!(
                    doc.get("op").and_then(Value::as_str),
                    Some("bind" | "unbind")
                ) =>
            {
                self.set("spellsack", Some(Value::Object(doc)))
            }
            "spells" => self.snapshot(&mut doc, "spellbook", "s", |book| book["lines"].is_array()),
            "gfcat" => self.snapshot(&mut doc, "groupcatalogue", "c", |catalogue| {
                catalogue["cats"].is_array()
            }),
            "gf" => self.snapshot(&mut doc, "groupfinder", "g", |finder| {
                ["search", "me", "who"]
                    .iter()
                    .any(|key| finder[*key].is_object())
                    || has_bool(finder, &["on", "prem", "can"])
            }),
            "macros" => self.snapshot(&mut doc, "macros", "m", |macros| {
                matches!(macros["tab"].as_str(), Some("g" | "c"))
                    || has_bool(macros, &["ready", "off"])
            }),
            "pgpins" => self
                .docs
                .polestar
                .pins(&doc, self.fields["map"]["mapID"].as_i64()),
            _ => self.docs.accept(doc),
        };
        changed || self.in_world != was_in_world
    }

    fn snapshot(
        &mut self,
        doc: &mut Map<String, Value>,
        key: &str,
        payload: &str,
        valid: impl FnOnce(&Value) -> bool,
    ) -> bool {
        snapshot(doc, payload, valid).is_some_and(|value| self.set(key, Some(value)))
    }

    fn update_full(&mut self, mut doc: Map<String, Value>, full: bool) -> bool {
        let player = take_object(&mut doc, "player");
        let mut changed = false;
        if let Some(map) = take_object(&mut doc, "map") {
            changed |= self.update_map(map);
        } else if let Some(player) = &player {
            let place: Map<_, _> = [
                "ok", "mapID", "zone", "subzone", "pvp", "x", "y", "facing", "cont", "wx", "wy",
                "rect", "indoors", "pois", "quests",
            ]
            .into_iter()
            .filter_map(|key| player.get(key).map(|value| (key.into(), value.clone())))
            .collect();
            if !place.is_empty() {
                changed |= self.update_map(place);
            }
        }
        if full && let Some(player) = player {
            self.in_world |= has_name(player.get("name"));
            changed |= self.set("player", Some(Value::Object(player)));
        }
        if let Some(mut bar) = take_object(&mut doc, "actionbar") {
            bar.retain(|key, value| match key.as_str() {
                "hud" | "hudS" => nonempty_object(value),
                "activeLayer" => HudLayer::from_report(value).is_some(),
                _ => true,
            });
            changed |= self.merge("actionbar", bar);
            self.in_world |= self.fields["actionbar"]["hud"]["ok"].as_bool() == Some(true);
        }
        if let Some(bags) = take_object(&mut doc, "bags") {
            changed |= self.update_bags(bags);
        }
        for key in ["equipped", "ui"] {
            if let Some(value) = doc.remove(key).filter(Value::is_object) {
                changed |= self.set(key, Some(value));
            }
        }
        changed
    }

    fn update_map(&mut self, mut updates: Map<String, Value>) -> bool {
        if updates.get("ok").and_then(Value::as_bool) == Some(false) {
            let cleared = self.docs.polestar.pins.take().is_some();
            return self.set("map", Some(Value::Object(updates))) || cleared;
        }
        let old_map = &self.fields["map"];
        let new_id = number(updates.get("mapID"));
        let reset = old_map["ok"].as_bool() == Some(false)
            || (new_id.is_some() && new_id != number(old_map.get("mapID")));
        let mut changed = false;
        if reset {
            changed |= self.docs.polestar.pins.take().is_some();
            changed |= self.set("map", None);
        }
        let current = &self.fields["map"];
        let explicit_world = updates.get("cont").and_then(integer).is_some()
            && number(updates.get("wx")).is_some()
            && number(updates.get("wy")).is_some();
        if !explicit_world {
            for key in ["cont", "wx", "wy", "wz"] {
                updates.remove(key);
            }
        }
        let new_position = position(updates.get("x"), updates.get("y"));
        if new_position.is_none() {
            updates.remove("x");
            updates.remove("y");
        }
        let new_rect = updates.get("rect").and_then(map_rect);
        if new_rect.is_none() {
            updates.remove("rect");
        }
        if number(updates.get("facing")).is_none() {
            updates.remove("facing");
        }
        if new_id.is_none() {
            updates.remove("mapID");
        }
        if !explicit_world
            && let Some((cont, top, bottom, left, right)) =
                new_rect.or_else(|| map_rect(&current["rect"]))
            && let Some((x, y)) =
                new_position.or_else(|| position(current.get("x"), current.get("y")))
        {
            updates.insert("cont".into(), cont);
            updates.insert("wx".into(), Value::from(top - y * (top - bottom)));
            updates.insert("wy".into(), Value::from(left - x * (left - right)));
        }

        self.in_world |= ["zone", "subzone"]
            .iter()
            .any(|key| has_name(updates.get(*key)));
        if updates.is_empty() && self.fields["map"].is_null() {
            return changed;
        }
        let map = self
            .fields
            .as_object_mut()
            .unwrap()
            .entry("map")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .unwrap();
        if updates.contains_key("pois") || updates.contains_key("quests") {
            for key in ["pois", "quests"] {
                if !updates.contains_key(key) {
                    changed |= map.remove(key).is_some();
                }
            }
        }
        for key in ["cont", "wx", "wy", "wz"] {
            if !updates.contains_key(key) {
                changed |= map.remove(key).is_some();
            }
        }
        changed | merge(map, updates)
    }

    fn update_bags(&mut self, mut bags: Map<String, Value>) -> bool {
        let mut changed = false;
        if let Some(equipment) = bags.get("equipped") {
            changed |= self.set(
                "equipped",
                Some(Value::Object(
                    equipment.as_object().cloned().unwrap_or_default(),
                )),
            );
        }
        if count(bags.get("money")).is_none() {
            bags.remove("money");
        }
        match (count(bags.get("free")), count(bags.get("total"))) {
            (Some(free), Some(total)) if free <= total => {}
            _ => {
                bags.remove("free");
                bags.remove("total");
            }
        }
        if let Some(items) = bags.get_mut("items").and_then(Value::as_array_mut) {
            if let Some(current) = self.fields["bags"].as_object_mut() {
                if let Some(previous) = current.get("items").and_then(Value::as_array) {
                    retain_bag_metadata(items, previous);
                }
                const OMITTED_WHEN_INACTIVE: [&str; 7] =
                    ["bags", "htip", "ptips", "mv", "ctx", "de", "gameDoors"];
                for key in OMITTED_WHEN_INACTIVE {
                    if !bags.contains_key(key) {
                        changed |= current.remove(key).is_some();
                    }
                }
            }
        } else {
            bags.remove("items");
            bags.remove("bags");
        }
        changed | self.merge("bags", bags)
    }

    fn update_chat(&mut self, mut chat: Map<String, Value>) -> bool {
        let current = &self.fields["chat"];
        let session = chat.get("s");
        let valid_session = session.is_some_and(|s| s.is_string() || integer(s).is_some());
        let reset = valid_session && session != current.get("s");
        if !valid_session {
            chat.remove("s");
        }
        let lines = chat.remove("lines");
        let old_lines = (!reset).then(|| current["lines"].as_array()).flatten();
        let mut by_index = BTreeMap::new();
        for line in old_lines.into_iter().flatten() {
            if let Some(index) = integer(&line["i"]) {
                by_index.insert(index, line.clone());
            }
        }
        if let Some(Value::Array(lines)) = lines {
            for line in lines.into_iter().take(200) {
                if let Some(index) = integer(&line["i"])
                    && has_text(line.get("text"), 800)
                {
                    by_index.insert(index, line);
                }
            }
        }
        let skip = by_index.len().saturating_sub(160);
        chat.insert(
            "lines".into(),
            Value::Array(by_index.into_values().skip(skip).collect()),
        );
        if reset {
            self.set("chat", Some(Value::Object(chat)))
        } else {
            self.merge("chat", chat)
        }
    }

    fn update_talents(&mut self, tree: Map<String, Value>) -> bool {
        let tree = Value::Object(tree);
        if tree["kind"] != "class"
            && !tree["nodes"].is_array()
            && tree["use"].as_bool() != Some(false)
        {
            return false;
        }
        let previous = &self.fields["talents"];
        let reset = tree["use"].as_bool() == Some(false)
            || ["cfg", "tree", "g"]
                .iter()
                .any(|key| positive_id(&tree[*key]) != positive_id(&previous[*key]))
            || !talent_in_tree(&tree, &self.fields["talentsel"]);
        (reset && self.set("talentsel", None)) | self.set("talents", Some(tree))
    }

    fn update_talent_selection(&mut self, doc: Map<String, Value>) -> bool {
        let detail = Value::Object(doc);
        if detail["sel"]["none"].as_bool() == Some(true) {
            self.set("talentsel", None)
        } else if positive_id(&detail["sel"]["id"]).is_some() {
            let visible = talent_in_tree(&self.fields["talents"], &detail);
            self.set("talentsel", visible.then_some(detail))
        } else {
            false
        }
    }

    fn update_professions(&mut self, overview: Value) -> bool {
        if !recipe_matches(&overview, &self.fields["recipes"]) {
            self.retire_book(&overview);
        }
        self.last_books.retain(|id, _| {
            overview["list"].as_array().is_some_and(|list| {
                list.iter()
                    .take(7)
                    .any(|line| line["id"] == *id && line["craft"] == true)
            })
        });
        let pending = self
            .pending_recipes
            .take()
            .filter(|book| recipe_matches(&overview, book));
        let mut changed = pending.is_some_and(|book| self.set("recipes", Some(book)));
        changed |= self.set("professions", Some(overview));
        changed
    }

    fn retire_book(&mut self, overview: &Value) -> bool {
        let Some(book) = self.fields.as_object_mut().unwrap().remove("recipes") else {
            return false;
        };
        if book["who"] == overview["who"]
            && book["foreign"] != true
            && let Some(id) = book["id"].as_u64().and_then(|v| u32::try_from(v).ok())
        {
            self.last_books.insert(id, book);
        }
        true
    }

    fn update_recipes(&mut self, book: Value) -> bool {
        if recipe_matches(&self.fields["professions"], &book) {
            self.pending_recipes = None;
            self.set("recipes", Some(book))
        } else {
            let changed = self.retire_book(&book);
            self.pending_recipes = Some(book);
            changed
        }
    }

    fn update_social(&mut self, mut doc: Map<String, Value>) -> bool {
        let Some(part) = doc.remove("k") else {
            return false;
        };
        let Some(part) = part.as_str() else {
            return false;
        };
        snapshot(&mut doc, "s", |data| social::valid_part(part, data))
            .is_some_and(|data| self.merge("social", Map::from_iter([(part.into(), data)])))
    }

    fn update_calendar(&mut self, calendar: Value) -> bool {
        if calendar["secret"].as_bool() == Some(true)
            && calendar["off"].as_bool() != Some(true)
            && calendar["api"].as_bool() != Some(false)
        {
            let previous = &self.fields["calendar"];
            if previous["off"].as_bool() == Some(true) || previous["api"].as_bool() == Some(false) {
                return self.set("calendar", Some(calendar));
            }
            let mut updates = Map::from_iter([("secret".into(), Value::Bool(true))]);
            if let Some(now) = calendar.get("now").filter(|now| now.is_object()) {
                updates.insert("now".into(), now.clone());
            }
            self.merge("calendar", updates)
        } else {
            self.set("calendar", Some(calendar))
        }
    }
}

// ===========================================================================
// SET 529 DOCUMENTS
//
// The add-on set 529 publishes documents no room draws yet. Each one is read
// into a typed model here, at the boundary, and kept for the session; a
// document that does not read leaves the previous state alone, and a session
// boundary (hello / bye) drops all of them with the rest of the world.
// ===========================================================================

const MAX_AURAS: usize = 32;
const MAX_DEBUFFS: usize = 16;
const MAX_ENCHANTS: usize = 3;
const MAX_METER_ROWS: usize = 10;
const MAX_DIALOGS: usize = 8;
const MAX_DIALOG_BUTTONS: usize = 6;
const MAX_ROLLS: usize = 8;
const MAX_MENU_ENTRIES: usize = 64;
const MAX_MENU_DEPTH: usize = 3;
const MAX_GUIDE_TABS: usize = 32;
const MAX_GUIDE_LIST: usize = 400;
const MAX_STEPS: usize = 2000;
const MAX_STEP_STAMPS: usize = 4;
const MAX_GOALS: usize = 40;
const MAX_ROUTE_OPTIONS: usize = 8;
const MAX_AVAILABLE: usize = 400;
const MAX_AREAS: usize = 400;
const MAX_AREA_POINTS: usize = 240;
const MAX_AREA_QUESTS: usize = 40;
const MAX_QUEST_PAGES: usize = 400;
const MAX_ZONES: usize = 400;
const MAX_DUNGEON_TABS: usize = 64;
const MAX_JOURNAL_ENTRIES: usize = 200;
const MAX_JOURNAL_BOSSES: usize = 40;
const MAX_JOURNAL_QUESTS: usize = 40;
const MAX_KILLS: usize = 64;
const MAX_GUIDE_MATS: usize = 32;
const MAX_COLLECTION_ITEMS: usize = 2000;
const MAX_LOOKS: usize = 120;
const MAX_LEGACY_NODES: usize = 400;
const MAX_LEGACY_LIST: usize = 200;
const MAX_ALERTS: usize = 512;
const MAX_PARTY_ROWS: usize = 4;
const MAX_TIP_LINES: usize = 40;
const MAX_TIPS: usize = 2048;

#[derive(Debug, Default, PartialEq)]
pub struct Docs {
    pub auras: Option<Auras>,
    pub damage: Option<DamageMeter>,
    pub dialogs: Option<Dialogs>,
    pub interact: Option<Interact>,
    pub(crate) shop: Option<Shop>,
    pub(crate) modal_revision: u64,
    pub polestar: Polestar,
    pub questie: Questie,
    pub journal: Journal,
    pub dungeon: Option<Dungeon>,
    pub death: Option<DeathAdvice>,
    pub levelsmith: Option<LevelSmith>,
    pub collections: Collections,
    pub legacy: Legacy,
    pub pad_tabs: Option<PadTabs>,
    pub alerts: Option<SkillAlerts>,
    pub(crate) holds: holds::Holds,
    pub placement: Option<Placement>,
    pub party_geo: Option<PartyGeo>,
    pub wings: Option<Wings>,
    pub cast_layout: Option<CastLayout>,
}

impl Docs {
    pub(crate) fn corpse_run(&self) -> bool {
        self.death.is_some() || self.polestar.path.as_ref().is_some_and(|path| path.death)
    }

    fn accept(&mut self, doc: Map<String, Value>) -> bool {
        match doc.get("type").and_then(Value::as_str).unwrap_or_default() {
            "dmeter" => keep(&mut self.damage, DamageMeter::parse(&doc)),
            "dialogs" => keep(&mut self.dialogs, Dialogs::parse(&doc)),
            "gwin" => keep(&mut self.shop, Some(Shop::parse(&doc))),
            "interact" => {
                let next = Interact::parse(&doc);
                if self.interact.as_ref().and_then(|i| i.space.as_ref())
                    != next.as_ref().and_then(|i| i.space.as_ref())
                    || self.interact.as_ref().and_then(|i| i.commerce.as_ref())
                        != next.as_ref().and_then(|i| i.commerce.as_ref())
                {
                    self.modal_revision = self.modal_revision.wrapping_add(1);
                }
                keep(&mut self.interact, next)
            }
            "pguide" => self.polestar.guide(&doc),
            "pgsteps" => self.polestar.step_titles(&doc),
            "pglist" => keep(&mut self.polestar.list, GuideList::parse(&doc)),
            "pgstep" => self.polestar.detail(&doc),
            "pgroute" => self.polestar.route(&doc),
            "pgactive" => {
                let next = ActiveRoute::parse(&doc).map_or(RouteFeed::Cleared, RouteFeed::Active);
                if self.polestar.active == next {
                    return false;
                }
                self.polestar.active = next;
                true
            }
            "pgop" => {
                let Some(answer) = PolestarAnswer::parse(&doc) else {
                    return false;
                };
                self.polestar.reply_serial = self.polestar.reply_serial.wrapping_add(1);
                self.polestar.answer = Some(answer);
                true
            }
            "pmenu" => {
                self.polestar.menu = PlayerMenu::parse(&doc);
                true
            }
            "pstep" => self.polestar.step(&doc),
            "pnavroute" => read_optional(
                &mut self.polestar.path,
                NavPath::read(&doc, self.death.is_some()),
            ),
            "pnav" => keep(&mut self.polestar.nav, NavAnswer::parse(&doc)),
            "pskip" => keep(&mut self.polestar.skip, SkipAnswer::parse(&doc)),
            "qdbavail" => keep(&mut self.questie.available, AvailQuests::parse(&doc)),
            "qdbareas" => keep(&mut self.questie.areas, QuestAreas::parse(&doc)),
            "qrtip" => self.questie.tip(&doc),
            "qdbdq" => keep(&mut self.questie.dungeons, DungeonQuests::parse(&doc)),
            "qie" => self.questie.header(&doc),
            "qiedone" => self.questie.done_page(&doc),
            "qiechain" => self.questie.chain_page(&doc),
            "djt" => self.journal.header(&doc),
            "djtd" => self.journal.store_page(&doc),
            "dungeon" => keep(&mut self.dungeon, Dungeon::parse(&doc)),
            "pdeath" => {
                let Some(advice) = DeathAdvice::parse(&doc) else {
                    return false;
                };
                let stale = self
                    .polestar
                    .path
                    .as_ref()
                    .is_some_and(|p| p.death != advice.is_some());
                if stale {
                    self.polestar.path = None;
                }
                read_optional(&mut self.death, Some(advice)) || stale
            }
            "lsguide" => keep(&mut self.levelsmith, LevelSmith::parse(&doc)),
            "coll" => self.collections.collect(&doc),
            "collack" => keep(&mut self.collections.ack, CollectionAck::parse(&doc)),
            "collpad" => keep(&mut self.collections.press, CollectionPress::parse(&doc)),
            "legacy" => {
                let changed = keep(&mut self.legacy.room, LegacyRoom::parse(&doc));
                if changed {
                    self.legacy.revision += 1;
                }
                changed
            }
            "legacyack" => {
                let answer = LegacyAck::parse(&doc);
                let completed = answer.as_ref().is_some_and(|ack| ack.op == "applied")
                    && self
                        .legacy
                        .ctl
                        .as_mut()
                        .is_some_and(|ctl| std::mem::take(&mut ctl.busy));
                keep(&mut self.legacy.ack, answer) || completed
            }
            "legacysel" => keep(&mut self.legacy.detail, LegacyDetail::parse(&doc)),
            "legacyctl" => keep(&mut self.legacy.ctl, LegacyCtl::parse(&doc)),
            "padtabctl" => keep(&mut self.pad_tabs, PadTabs::parse(&doc)),
            "salert" => keep(&mut self.alerts, SkillAlerts::parse(&doc)),
            "padaim" => keep(&mut self.placement, Placement::parse(&doc)),
            "pfgeo" => keep(&mut self.party_geo, PartyGeo::parse(&doc)),
            "lay" if doc.get("v").is_some_and(|v| v == "lay1") => {
                let piece = doc
                    .get("p")
                    .and_then(Value::as_array)
                    .and_then(|pieces| pieces.iter().find(|p| p["id"] == "cbar" && p["c"] == 8));
                if piece.is_none() && doc.get("part").is_some_and(|p| p == true) {
                    return false;
                }
                let next = piece.and_then(|piece| CastLayout::parse(&doc, piece));
                if next == self.cast_layout {
                    return false;
                }
                self.cast_layout = next;
                true
            }
            "wingsplan" => keep(&mut self.wings, Wings::parse(&doc)),
            _ => false,
        }
    }
}

/// Store a parsed document, leaving the previous one in place when it did not
/// read and reporting whether a view would draw something else now.
fn keep<T: PartialEq>(slot: &mut Option<T>, next: Option<T>) -> bool {
    match next {
        Some(next) if slot.as_ref() != Some(&next) => {
            *slot = Some(next);
            true
        }
        _ => false,
    }
}

/// `None` = the document did not read; `Some(None)` = it withdrew the state.
fn read_optional<T: PartialEq>(slot: &mut Option<T>, next: Option<Option<T>>) -> bool {
    match next {
        Some(None) => slot.take().is_some(),
        Some(next) => keep(slot, next),
        None => false,
    }
}

fn doc_field<'a>(doc: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    doc.get(key).filter(|value| !value.is_null())
}

fn doc_text(doc: &Map<String, Value>, key: &str, limit: usize) -> Option<String> {
    let text = doc_field(doc, key)?.as_str()?;
    let text: String = text.chars().take(limit).collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// One value of a list of names, where an empty entry means "not known yet".
fn clean_text(value: &Value) -> Option<String> {
    let text: String = value.as_str()?.trim().chars().take(200).collect();
    (!text.is_empty()).then_some(text)
}

/// A wire id that may arrive as text or as a number (the pad's and the
/// collections' rows write both).
pub(crate) fn doc_id(doc: &Map<String, Value>, key: &str) -> Option<String> {
    doc_text(doc, key, 60).or_else(|| doc_whole(doc, key).map(|value| value.to_string()))
}

fn doc_whole(doc: &Map<String, Value>, key: &str) -> Option<i64> {
    doc_field(doc, key)
        .and_then(integer)
        .and_then(|value| i64::try_from(value).ok())
}

fn doc_bounded(doc: &Map<String, Value>, key: &str, low: i64, high: i64) -> Option<i64> {
    doc_whole(doc, key).map(|value| value.clamp(low, high))
}

fn doc_number(doc: &Map<String, Value>, key: &str) -> Option<f64> {
    number(doc.get(key))
}

fn doc_flag(doc: &Map<String, Value>, key: &str) -> bool {
    doc.get(key).and_then(Value::as_bool) == Some(true)
}

fn doc_object<'a>(doc: &'a Map<String, Value>, key: &str) -> Option<&'a Map<String, Value>> {
    doc_field(doc, key)?.as_object()
}

fn doc_rows<'a>(doc: &'a Map<String, Value>, key: &str, max: usize) -> Vec<&'a Map<String, Value>> {
    doc_field(doc, key)
        .and_then(Value::as_array)
        .map(|rows| rows.iter().filter_map(Value::as_object).take(max).collect())
        .unwrap_or_default()
}

fn doc_texts(doc: &Map<String, Value>, key: &str, max: usize, limit: usize) -> Vec<String> {
    doc_field(doc, key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|text| text.trim().chars().take(limit).collect::<String>())
                .filter(|text| !text.is_empty())
                .take(max)
                .collect()
        })
        .unwrap_or_default()
}

fn doc_wholes(doc: &Map<String, Value>, key: &str, max: usize) -> Vec<i64> {
    doc_field(doc, key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(integer)
                .filter_map(|value| i64::try_from(value).ok())
                .take(max)
                .collect()
        })
        .unwrap_or_default()
}

// ------------------------------------------------------- Character: the buffs

#[derive(Debug, PartialEq)]
pub struct Aura {
    pub id: i64,
    pub index: Option<i64>,
    pub name: Option<String>,
    pub icon: Option<i64>,
    pub stacks: Option<i64>,
    pub spell: Option<i64>,
    pub duration: Option<f64>,
    pub expires: Option<f64>,
    pub dispel: Option<String>,
    pub mine: Option<bool>,
    pub kind: Option<String>,
    pub slot: Option<u32>,
    pub tip: Vec<String>,
}

impl Aura {
    fn parse(row: &Map<String, Value>) -> Option<Self> {
        Some(Self {
            id: doc_whole(row, "id").filter(|&id| id > 0)?,
            index: doc_whole(row, "x"),
            name: doc_text(row, "n", 120).filter(|name| name != "\u{1}"),
            icon: doc_whole(row, "i"),
            stacks: doc_whole(row, "s").filter(|&stacks| stacks > 1),
            spell: doc_whole(row, "sp").filter(|&spell| spell > 0),
            duration: doc_number(row, "dur"),
            expires: doc_number(row, "exp"),
            dispel: doc_text(row, "t", 16),
            mine: row.get("me").and_then(Value::as_bool),
            kind: doc_text(row, "k", 8),
            slot: doc_whole(row, "slot")
                .and_then(|slot| u32::try_from(slot).ok())
                .filter(|slot| (2..40).contains(slot)),
            tip: doc_texts(row, "tip", MAX_TIP_LINES, 2048)
                .into_iter()
                .filter(|line| line != "\u{1}")
                .collect(),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct Enchant {
    pub slot: Option<i64>,
    pub icon: Option<i64>,
    pub charges: Option<i64>,
    pub expires: Option<f64>,
}

#[derive(Debug, PartialEq)]
pub struct Auras {
    pub version: Option<String>,
    pub full: bool,
    pub combat: bool,
    pub locked: bool,
    pub secret: bool,
    pub now: Option<f64>,
    pub buffs: Vec<Aura>,
    pub debuffs: Vec<Aura>,
    pub enchants: Vec<Enchant>,
}

impl Auras {
    pub(crate) fn parse(doc: &Map<String, Value>) -> Self {
        let list = |key: &str, max: usize| -> Vec<Aura> {
            doc_rows(doc, key, max)
                .into_iter()
                .filter_map(Aura::parse)
                .collect()
        };
        let enchants = doc_rows(doc, "e", MAX_ENCHANTS)
            .into_iter()
            .filter_map(|row| {
                let slot = doc_whole(row, "slot");
                let icon = doc_whole(row, "i");
                (slot.is_some() || icon.is_some()).then(|| Enchant {
                    slot,
                    icon,
                    charges: doc_whole(row, "s").filter(|&charges| charges > 0),
                    expires: doc_number(row, "exp"),
                })
            })
            .collect();
        Self {
            version: doc_text(doc, "v", 8),
            full: doc_flag(doc, "full"),
            combat: doc_flag(doc, "combat") || doc_flag(doc, "hide"),
            locked: doc_flag(doc, "lock"),
            secret: doc_object(doc, "sec")
                .and_then(|sec| sec.get("secret"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            now: doc_number(doc, "now"),
            buffs: list("b", MAX_AURAS),
            debuffs: list("d", MAX_DEBUFFS),
            enchants,
        }
    }
}

// -------------------------------------------------- Character: the damage meter

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MeterState {
    Fight,
    Done,
    None,
    Off,
}

#[derive(Debug, PartialEq)]
pub struct MeterRow {
    pub place: i64,
    pub name: String,
    pub class: Option<String>,
    pub per_second: i64,
    pub total: i64,
    pub mine: bool,
    pub share: Option<i64>,
}

#[derive(Debug, PartialEq)]
pub struct MeterMe {
    pub dps: Option<i64>,
    pub total: Option<i64>,
    pub hps: Option<i64>,
    pub healing_total: Option<i64>,
    pub place: Option<i64>,
    pub sources: Option<i64>,
}

#[derive(Debug, PartialEq)]
pub struct DamageMeter {
    pub version: Option<String>,
    pub state: MeterState,
    pub me: Option<MeterMe>,
    pub damage: Vec<MeterRow>,
    pub healing: Vec<MeterRow>,
    pub hidden: i64,
    pub seconds: Option<i64>,
    pub why: Option<String>,
}

impl DamageMeter {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let state = match doc_field(doc, "st")?.as_str()? {
            "fight" => MeterState::Fight,
            "done" => MeterState::Done,
            "none" => MeterState::None,
            "off" => MeterState::Off,
            _ => return None,
        };
        let rows = |key: &str| -> Vec<MeterRow> {
            doc_rows(doc, key, MAX_METER_ROWS)
                .into_iter()
                .enumerate()
                .map(|(index, row)| MeterRow {
                    place: doc_whole(row, "r").unwrap_or(index as i64 + 1),
                    name: doc_text(row, "n", 40).unwrap_or_else(|| "?".into()),
                    class: doc_text(row, "c", 16),
                    per_second: doc_whole(row, "d").unwrap_or(0),
                    total: doc_whole(row, "t").unwrap_or(0),
                    mine: doc_flag(row, "me"),
                    share: doc_whole(row, "s"),
                })
                .collect()
        };
        Some(Self {
            version: doc_text(doc, "v", 8),
            state,
            me: doc_object(doc, "me").map(|me| MeterMe {
                dps: doc_whole(me, "d"),
                total: doc_whole(me, "t"),
                hps: doc_whole(me, "hd"),
                healing_total: doc_whole(me, "ht"),
                place: doc_whole(me, "r"),
                sources: doc_whole(me, "n"),
            }),
            damage: rows("g"),
            healing: rows("h"),
            hidden: doc_bounded(doc, "hid", 0, 1000).unwrap_or(0),
            seconds: doc_bounded(doc, "dur", 0, 100_000),
            why: doc_text(doc, "why", 40),
        })
    }
}

// ------------------------------------------------------------- Interact: dialogs

const CONFIRM_BUY_BANK_TAB: &str = "CONFIRM_BUY_BANK_TAB";

#[derive(Clone, Debug, PartialEq)]
pub struct DialogButton {
    pub slot: i64,
    pub label: Option<String>,
    pub enabled: bool,
    pub key: Option<String>,
    pub cell: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dialog {
    pub focused: bool,
    pub pad_ab: bool,
    pub focus_key: Option<String>,
    pub id: i64,
    pub which: Option<String>,
    pub text: Option<String>,
    pub sub: Option<String>,
    pub buttons: Vec<DialogButton>,
    pub guarded: bool,
    pub safe: Option<i64>,
    pub never: Option<i64>,
    pub extra: Option<String>,
    pub close: bool,
    pub seconds_left: Option<i64>,
    pub delay: Option<i64>,
    pub on_top: Option<String>,
    pub alert: Option<String>,
    pub roll: Option<i64>,
}

impl Dialog {
    pub(crate) fn is_bank_purchase(&self) -> bool {
        self.which.as_deref() == Some(CONFIRM_BUY_BANK_TAB)
    }

    fn parse(row: &Map<String, Value>) -> Option<Self> {
        let which = doc_text(row, "which", 60);
        let bank_purchase = which.as_deref() == Some(CONFIRM_BUY_BANK_TAB);
        Some(Self {
            id: doc_whole(row, "i").filter(|&id| id > 0)?,
            which,
            focused: doc_flag(row, "focus"),
            pad_ab: doc_flag(row, "padAB"),
            focus_key: doc_text(row, "fkey", 32),
            text: doc_text(row, "text", 800),
            sub: doc_text(row, "sub", 400),
            buttons: doc_rows(row, "buttons", MAX_DIALOG_BUTTONS)
                .into_iter()
                .filter_map(|button| {
                    let slot = doc_whole(button, "k").filter(|&slot| (1..=6).contains(&slot))?;
                    Some(DialogButton {
                        slot,
                        cell: doc_object(row, "cells")
                            .and_then(|cells| cells.get(&format!("b{slot}")))
                            .and_then(Value::as_u64)
                            .filter(|&c| c < 40 && (!bank_purchase || doc_flag(button, "on")))
                            .map(|c| c as u32),
                        label: doc_text(button, "label", 120),
                        enabled: button.get("on").and_then(Value::as_bool) != Some(false),
                        key: doc_text(button, "key", 24),
                    })
                })
                .collect(),
            guarded: doc_flag(row, "guard"),
            safe: doc_whole(row, "safe"),
            never: doc_whole(row, "never"),
            extra: doc_text(row, "extra", 120),
            close: doc_flag(row, "x"),
            seconds_left: doc_bounded(row, "left", 0, 100_000),
            delay: doc_bounded(row, "delay", 0, 100_000),
            on_top: doc_text(row, "top", 8),
            alert: doc_text(row, "alert", 8),
            roll: doc_whole(row, "roll"),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct LootRoll {
    pub id: i64,
    pub name: String,
    pub icon: Option<i64>,
    pub count: Option<i64>,
    pub quality: Option<i64>,
    pub bound: bool,
    pub need: bool,
    pub greed: bool,
    pub disenchant: bool,
    pub transmog: bool,
    pub selected: bool,
    pub seconds_left: Option<i64>,
    pub duration: Option<i64>,
}

#[derive(Debug, PartialEq)]
pub struct Dialogs {
    pub version: Option<String>,
    pub mode: Option<String>,
    pub touch: bool,
    pub list: Vec<Dialog>,
    pub rolls: Vec<LootRoll>,
    pub rolls_more: Option<i64>,
}

impl Dialogs {
    pub(crate) fn parse(doc: &Map<String, Value>) -> Option<Self> {
        Some(Self {
            version: doc_text(doc, "dv", 8),
            mode: if doc_flag(doc, "mode") {
                Some("pad".into())
            } else {
                doc_text(doc, "mode", 24)
            },
            touch: doc_flag(doc, "touch"),
            list: doc_rows(doc, "list", MAX_DIALOGS)
                .into_iter()
                .filter_map(Dialog::parse)
                .collect(),
            rolls: doc_rows(doc, "rolls", MAX_ROLLS)
                .into_iter()
                .filter_map(|roll| {
                    Some(LootRoll {
                        id: doc_whole(roll, "id").filter(|&id| id > 0)?,
                        name: doc_text(roll, "name", 120).unwrap_or_else(|| "?".into()),
                        icon: doc_whole(roll, "icon"),
                        count: doc_whole(roll, "count").filter(|&count| count > 1),
                        quality: doc_whole(roll, "q"),
                        bound: doc_flag(roll, "bop"),
                        need: doc_flag(roll, "need"),
                        greed: doc_flag(roll, "greed"),
                        disenchant: doc_flag(roll, "de"),
                        transmog: doc_flag(roll, "transmog"),
                        selected: doc_flag(roll, "sel"),
                        seconds_left: doc_bounded(roll, "left", 0, 100_000),
                        duration: doc_bounded(roll, "dur", 0, 100_000),
                    })
                })
                .collect(),
            rolls_more: doc_bounded(doc, "rollsMore", 0, 1000),
        })
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Shop {
    Available,
    Shown,
    Off(String),
}

impl Shop {
    pub(crate) fn parse(doc: &Map<String, Value>) -> Self {
        let store = |key: &str| doc.get(key).and_then(|v| v.get("store"));
        if doc.get("v").is_none_or(|v| v != "w2") {
            return Self::Off("Update the game add-on for Shop.".into());
        }
        if doc.get("fight").is_some_and(|v| v != false) {
            return Self::Off("After the fight".into());
        }
        let radial = doc.get("row").is_some_and(|v| v == "radial");
        if radial
            && store("shown").is_some_and(|v| v == true)
            && store("x").is_some_and(|v| v == 29)
        {
            return Self::Shown;
        }
        if radial
            && store("has").is_some_and(|v| v == true)
            && store("off").is_none()
            && store("shown").is_none_or(|v| v == false)
            && store("cols").is_some_and(|v| v == 28)
        {
            return Self::Available;
        }
        let reason = store("offt")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| {
                !t.is_empty() && t.chars().count() <= 48 && !t.chars().any(char::is_control)
            })
            .unwrap_or(match store("off").and_then(Value::as_str) {
                Some("kiosk") => "No Shop in kiosk mode",
                Some("hidden") => "Shop is hidden by WoW.",
                _ => "The Shop is unavailable",
            });
        Self::Off(reason.into())
    }
}

// ------------------------------------------------------------ Interact: windows

#[derive(Debug, PartialEq)]
pub struct CraftSpace {
    pub craft: Value,
    pub cursor: Option<String>,
    pub pad: Value,
    pub captured: bool,
}

#[derive(Debug, PartialEq)]
pub struct Interact {
    pub craft: Option<CraftSpace>,
    pub(crate) space: Option<interact::Space>,
    pub(crate) commerce: Option<interact::commerce::Commerce>,
    pub(crate) tip: Option<interact::Tip>,
    pub(crate) window: Option<std::sync::Arc<npc::Window>>,
    pub version: Option<String>,
    pub open: bool,
    pub count: i64,
    pub last: Option<String>,
    pub via: Option<String>,
    pub hidden: i64,
    pub current: Option<String>,
    pub tab: Option<String>,
    pub selection: Option<String>,
    pub quantity: Option<i64>,
    pub most: Option<i64>,
    pub fighting: bool,
    pub offered: bool,
    pub windows: Vec<String>,
}

/// The game windows Interact speaks for, in the order it reports them.
const INTERACT_WINDOWS: [&str; 18] = [
    "gossip", "quest", "craft", "qfull", "merchant", "trainer", "stable", "petition", "book",
    "qtsetup", "mail", "trade", "auction", "taxi", "bank", "loot", "kbd", "spoken",
];

impl Interact {
    pub(crate) fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let windows = INTERACT_WINDOWS
            .iter()
            .filter(|key| doc.get(**key).is_some_and(nonempty_object))
            .map(|key| (*key).to_owned())
            .collect();
        let nav = doc_object(doc, "nav").unwrap_or(doc);
        Some(Self {
            craft: doc
                .get("craft")
                .filter(|c| c["space"]["bags"].is_array())
                .map(|craft| CraftSpace {
                    craft: craft.clone(),
                    cursor: doc_object(doc, "nav").and_then(|nav| doc_text(nav, "cur", 80)),
                    pad: doc.get("pad").cloned().unwrap_or_default(),
                    captured: doc.get("under").is_some_and(|v| v == "professions")
                        && doc.get("holder").is_some_and(|v| v == "npc")
                        && !doc_flag(doc, "combat"),
                }),
            window: npc::Window::parse(doc),
            version: doc_text(doc, "iv", 8),
            space: interact::Space::parse(doc),
            commerce: interact::commerce::Commerce::parse(doc, nav),
            tip: interact::Tip::parse(doc, nav),
            open: doc_flag(nav, "on")
                || doc_flag(doc, "on")
                || doc.contains_key("auction")
                || doc.contains_key("bank"),
            count: doc_whole(nav, "n").unwrap_or(0),
            last: doc_text(nav, "last", 40),
            via: doc_text(nav, "via", 16),
            hidden: doc_bounded(nav, "hid", 0, 1000).unwrap_or(0),
            current: doc_text(nav, "cur", 80),
            tab: doc_text(nav, "tab", 24),
            selection: doc_text(nav, "sel", 80),
            quantity: doc_bounded(nav, "qty", 0, 100_000),
            most: doc_bounded(nav, "most", 0, 100_000),
            fighting: doc_field(nav, "fight").is_some_and(nonempty_object),
            offered: doc_flag(nav, "offer"),
            windows,
        })
    }
}

// ------------------------------------------------------------------ Polestar

#[derive(Debug, Default, PartialEq)]
enum RouteFeed {
    #[default]
    LegacyPins,
    Cleared,
    Active(Arc<ActiveRoute>),
}

#[derive(Debug, Default, PartialEq)]
pub struct Polestar {
    pub pins: Option<Arc<GuidePins>>,
    active: RouteFeed,
    pub guide: Option<Guide>,
    pub list: Option<GuideList>,
    pub route: Option<Route>,
    pub answer: Option<PolestarAnswer>,
    pub reply_serial: u64,
    pub menu: Option<PlayerMenu>,
    pub nav: Option<NavAnswer>,
    pub path: Option<NavPath>,
    pub skip: Option<SkipAnswer>,
    pub step: Option<PolestarStep>,
    pub step_why: Option<String>,
    /// The guide's step titles, by guide stamp (`pgsteps` arrives in slices).
    pub titles: BTreeMap<i64, Vec<Option<String>>>,
    /// A step's goals, by guide stamp and step index.
    pub details: BTreeMap<(i64, i64), StepDetail>,
}

impl Polestar {
    pub(crate) fn active_route(&self) -> Option<&Arc<ActiveRoute>> {
        match &self.active {
            RouteFeed::Active(route) if route.matches(self.guide.as_ref()?) => Some(route),
            _ => None,
        }
    }

    pub(crate) fn has_active_route_feed(&self) -> bool {
        !matches!(self.active, RouteFeed::LegacyPins)
    }

    fn guide(&mut self, doc: &Map<String, Value>) -> bool {
        let Some(next) = Guide::parse(doc) else {
            return false;
        };
        if self.pins.as_ref().is_some_and(|p| !p.matches(&next)) {
            self.pins = None;
        }
        if self
            .active_route()
            .is_some_and(|route| !route.matches(&next))
        {
            self.active = RouteFeed::Cleared;
        }
        if !next.have
            || next.none
            || self
                .guide
                .as_ref()
                .is_some_and(|old| old.stamp != next.stamp || old.id != next.id)
        {
            // A new pass can publish its titles before its summary.
            self.titles.retain(|stamp, _| *stamp == next.stamp);
            self.details.retain(|(stamp, _), _| *stamp == next.stamp);
            self.step = None;
            // Repeated "no guide" snapshots can coexist with a manual quest route.
            if self.path.as_ref().is_some_and(|path| !path.death)
                && self.guide.as_ref().is_none_or(|old| {
                    old.have != next.have || old.none != next.none || old.stamp != next.stamp
                })
            {
                self.path = None;
            }
        }
        if !next.have || next.companion == Some(false) {
            if self.has_active_route_feed() {
                self.active = RouteFeed::Cleared;
            }
            if next.companion == Some(false) {
                self.path = None;
            }
            self.nav = None;
            self.list = None;
        }
        if !next.route
            || self
                .route
                .as_ref()
                .is_some_and(|r| r.stamp != next.route_stamp)
        {
            self.route = None;
        }
        keep(&mut self.guide, Some(next))
    }

    fn pins(&mut self, doc: &Map<String, Value>, map: Option<i64>) -> bool {
        if doc_flag(doc, "none") {
            return self.pins.take().is_some();
        }
        let Some(next) = GuidePins::parse(doc) else {
            return false;
        };
        if Some(next.map) != map || !self.guide.as_ref().is_some_and(|g| next.matches(g)) {
            return false;
        }
        keep(&mut self.pins, Some(Arc::new(next)))
    }

    fn step_titles(&mut self, doc: &Map<String, Value>) -> bool {
        let (Some(stamp), Some(count)) = (doc_whole(doc, "gs"), doc_whole(doc, "n")) else {
            return false;
        };
        if !(1..=MAX_STEPS as i64).contains(&count) {
            return false;
        }
        let count = count as usize;
        if !self.titles.contains_key(&stamp) && self.titles.len() >= MAX_STEP_STAMPS {
            self.titles.clear();
        }
        let offset = doc_whole(doc, "o").unwrap_or(1).clamp(1, count as i64) as usize - 1;
        let titles = self
            .titles
            .entry(stamp)
            .or_insert_with(|| vec![None; count]);
        if titles.len() != count {
            titles.clear();
            titles.resize(count, None);
        }
        let mut changed = false;
        let delivered: Vec<Option<String>> = doc_field(doc, "t")
            .and_then(Value::as_array)
            .map(|titles| titles.iter().map(clean_text).collect())
            .unwrap_or_default();
        for (position, title) in delivered.into_iter().enumerate() {
            let Some(slot) = titles.get_mut(offset + position) else {
                break;
            };
            if *slot != title {
                *slot = title;
                changed = true;
            }
        }
        changed
    }

    fn detail(&mut self, doc: &Map<String, Value>) -> bool {
        let Some(detail) = StepDetail::parse(doc) else {
            return false;
        };
        let key = (detail.stamp, detail.index);
        if self.details.get(&key) == Some(&detail) {
            return false;
        }
        if self.details.len() >= MAX_STEPS && !self.details.contains_key(&key) {
            return false;
        }
        self.details.insert(key, detail);
        true
    }

    fn route(&mut self, doc: &Map<String, Value>) -> bool {
        if doc_flag(doc, "none") {
            return self.route.take().is_some();
        }
        keep(
            &mut self.route,
            Route::parse(doc).filter(|route| {
                self.guide
                    .as_ref()
                    .is_some_and(|guide| guide.route && guide.route_stamp == route.stamp)
            }),
        )
    }

    fn step(&mut self, doc: &Map<String, Value>) -> bool {
        let Some((step, why)) = PolestarStep::read(doc) else {
            return false;
        };
        if self.step == step && self.step_why == why {
            return false;
        }
        self.step = step;
        self.step_why = why;
        true
    }
}

#[derive(Debug, PartialEq)]
pub struct GuideTab {
    pub title: String,
    pub stamp: i64,
    pub index: Option<i64>,
    pub count: i64,
    pub done: Option<i64>,
    pub total: Option<i64>,
    pub complete: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolKind {
    Pause,
    Lookup,
    Report,
    Options,
    Arcade,
    Cleanup,
    Handins,
    Free,
    Size,
    Reopen,
    Next,
    Pin,
    EndTrip,
    Service,
    Arrow,
    Lines,
    Accept,
    Turnin,
    Shown,
    Locked,
    Opacity,
    Vendor,
    Repair,
    Compact,
    Transparent,
}

#[derive(Debug, PartialEq)]
pub struct GuideTool {
    pub kind: ToolKind,
    pub slot: i64,
    pub stamp: i64,
    pub value: Option<i64>,
    pub title: Option<String>,
    pub service: Option<ServiceKey>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ServiceKey {
    Vendor,
    Flight,
    Repair,
    Innkeeper,
    Other { key: String, line: Option<i64> },
}

impl GuideTool {
    fn parse(slot: usize, row: &Value) -> Option<Self> {
        let row = row.as_object()?;
        Some(Self {
            kind: serde::Deserialize::deserialize(row.get("k")?).ok()?,
            slot: slot as i64 + 1,
            stamp: doc_whole(row, "s").filter(|s| (432..1296).contains(s))?,
            value: doc_whole(row, "v"),
            title: doc_text(row, "t", 100),
            service: doc_text(row, "key", 48).map(|key| {
                let line = doc_bounded(row, "line", 1, 100000);
                match (key.as_str(), line) {
                    ("vendor", None) => ServiceKey::Vendor,
                    ("flight", None) => ServiceKey::Flight,
                    ("repair", None) => ServiceKey::Repair,
                    ("innkeeper", None) => ServiceKey::Innkeeper,
                    _ => ServiceKey::Other { key, line },
                }
            }),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct Guide {
    pub have: bool,
    pub companion: Option<bool>,
    pub attached: bool,
    pub none: bool,
    pub id: Option<String>,
    pub stamp: i64,
    pub title: Option<String>,
    pub zone: Option<String>,
    pub zone_map: i64,
    pub low: Option<i64>,
    pub high: Option<i64>,
    pub shown: Option<i64>,
    pub live: Option<i64>,
    pub steps: i64,
    pub done: Option<i64>,
    pub total: Option<i64>,
    pub complete: bool,
    pub waiting: bool,
    pub route: bool,
    pub route_stamp: i64,
    pub outlevelled: bool,
    pub out_title: Option<String>,
    pub out_index: Option<i64>,
    pub out_choice: bool,
    pub next_title: Option<String>,
    pub next_index: Option<i64>,
    pub gate: Option<i64>,
    pub skip: bool,
    pub undo: i64,
    pub open: bool,
    pub status: Option<String>,
    pub tabs: Vec<GuideTab>,
    pub tools: Vec<GuideTool>,
    pub nearby: bool,
    pub hidden: bool,
    pub new_tab: bool,
    pub active_tab: Option<i64>,
    pub started_title: Option<String>,
    pub started_stamp: Option<i64>,
}

impl Guide {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        Some(Self {
            companion: doc_field(doc, "comp").and_then(Value::as_bool),
            attached: doc_flag(doc, "attached"),
            have: doc_flag(doc, "have"),
            none: doc_flag(doc, "none"),
            id: doc_text(doc, "gid", 120),
            stamp: doc_whole(doc, "gs").unwrap_or(-1),
            title: doc_text(doc, "t", 120),
            zone: doc_text(doc, "z", 80),
            zone_map: doc_whole(doc, "zm").unwrap_or(0),
            low: doc_whole(doc, "lo"),
            high: doc_whole(doc, "hi"),
            shown: doc_whole(doc, "s"),
            live: doc_whole(doc, "l"),
            steps: doc_bounded(doc, "n", 0, MAX_STEPS as i64).unwrap_or(0),
            done: doc_whole(doc, "dn"),
            total: doc_whole(doc, "tt"),
            complete: doc_flag(doc, "cp"),
            waiting: doc_flag(doc, "rw"),
            route: doc_flag(doc, "rc"),
            route_stamp: doc_whole(doc, "fs").unwrap_or(-1),
            outlevelled: doc_flag(doc, "ol"),
            out_title: doc_text(doc, "ot", 120),
            out_index: doc_whole(doc, "oi"),
            out_choice: doc_flag(doc, "oc"),
            next_title: doc_text(doc, "nx", 120),
            next_index: doc_whole(doc, "ni"),
            gate: doc_whole(doc, "gl"),
            skip: doc_flag(doc, "sk"),
            undo: doc_bounded(doc, "u", 0, 1000).unwrap_or(0),
            open: doc_flag(doc, "tb"),
            status: doc_text(doc, "st", 4000),
            nearby: doc_flag(doc, "nearby"),
            hidden: doc_flag(doc, "hidden"),
            new_tab: doc_flag(doc, "newTab"),
            tools: doc_field(doc, "tools")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .take(128)
                .enumerate()
                .filter_map(|(slot, row)| GuideTool::parse(slot, row))
                .collect(),
            tabs: doc_rows(doc, "tabs", MAX_GUIDE_TABS)
                .into_iter()
                .map(|tab| GuideTab {
                    title: doc_text(tab, "t", 120).unwrap_or_default(),
                    stamp: doc_whole(tab, "s").unwrap_or(-1),
                    index: doc_whole(tab, "i"),
                    count: doc_whole(tab, "n").unwrap_or(0),
                    done: doc_whole(tab, "dn"),
                    total: doc_whole(tab, "tt"),
                    complete: doc_flag(tab, "c"),
                })
                .collect(),
            active_tab: doc_whole(doc, "ta"),
            started_title: doc_text(doc, "as", 120),
            started_stamp: doc_whole(doc, "an"),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct ListGuide {
    pub index: i64,
    pub title: String,
    pub low: Option<i64>,
    pub high: Option<i64>,
    pub folder: i64,
    pub state: Option<char>,
    pub done: Option<i64>,
    pub total: Option<i64>,
    pub group: bool,
    pub gate: Option<i64>,
    pub steps: Option<i64>,
    pub zone_map: i64,
    pub here: bool,
    pub suggested: Option<i64>,
    pub tab: Option<i64>,
}

#[derive(Debug, PartialEq)]
pub struct GuideList {
    pub stamp: i64,
    pub folders: Vec<String>,
    pub guides: Vec<ListGuide>,
}

impl GuideList {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        Some(Self {
            stamp: doc_whole(doc, "ls").unwrap_or(-1),
            folders: doc_texts(doc, "f", MAX_GUIDE_LIST, 120),
            guides: doc_rows(doc, "g", MAX_GUIDE_LIST)
                .into_iter()
                .enumerate()
                .map(|(index, guide)| ListGuide {
                    index: index as i64 + 1,
                    title: doc_text(guide, "t", 120).unwrap_or_default(),
                    low: doc_whole(guide, "lo"),
                    high: doc_whole(guide, "hi"),
                    folder: doc_whole(guide, "f").unwrap_or(0),
                    state: doc_text(guide, "st", 8).and_then(|state| state.chars().next()),
                    done: doc_whole(guide, "dn"),
                    total: doc_whole(guide, "tt"),
                    group: doc_flag(guide, "gr"),
                    gate: doc_whole(guide, "gl"),
                    steps: doc_whole(guide, "n"),
                    zone_map: doc_whole(guide, "zm").unwrap_or(0),
                    here: doc_flag(guide, "h"),
                    suggested: doc_whole(guide, "sg"),
                    tab: doc_whole(guide, "tb"),
                })
                .collect(),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct Goal {
    pub goal: i64,
    pub kind: Option<String>,
    pub npc: Option<String>,
    pub status: Option<String>,
    pub text: Option<String>,
    pub current: Option<i64>,
    pub max: Option<i64>,
    pub tickable: bool,
    pub ticked: bool,
    pub item: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct StepDetail {
    pub current: Option<i64>,
    pub stamp: i64,
    pub index: i64,
    pub title: Option<String>,
    pub note: Option<String>,
    pub status: Option<String>,
    pub skipped: bool,
    pub goals: Vec<Goal>,
}

impl StepDetail {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let index = doc_whole(doc, "i").filter(|index| (1..=MAX_STEPS as i64).contains(index))?;
        Some(Self {
            current: doc_whole(doc, "cur"),
            stamp: doc_whole(doc, "gs").unwrap_or(-1),
            index,
            title: doc_text(doc, "t", 120),
            note: doc_text(doc, "nt", 200),
            status: doc_text(doc, "st", 16),
            skipped: doc_flag(doc, "sk"),
            goals: doc_rows(doc, "g", MAX_GOALS)
                .into_iter()
                .map(|goal| {
                    let (current, max) = (doc_whole(goal, "c"), doc_whole(goal, "m"));
                    Goal {
                        goal: doc_whole(goal, "g").unwrap_or(0),
                        kind: doc_text(goal, "k", 24),
                        npc: doc_text(goal, "who", 80),
                        status: doc_text(goal, "s", 16),
                        text: doc_text(goal, "x", 160),
                        current: current.filter(|_| max.is_some()),
                        max: max.filter(|_| current.is_some()),
                        tickable: doc_flag(goal, "tk"),
                        ticked: doc_flag(goal, "ti"),
                        item: doc_text(goal, "it", 60),
                    }
                })
                .collect(),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct RouteOption {
    pub index: i64,
    pub title: String,
    pub zone: Option<String>,
    pub zone_map: i64,
    pub low: Option<i64>,
    pub high: Option<i64>,
    pub seconds: Option<i64>,
    pub quests: Option<i64>,
    pub steps: Option<i64>,
    pub recommended: bool,
    pub chosen: bool,
    pub outlevelled: bool,
    pub pitch: Option<String>,
    pub pros: Vec<String>,
    pub cons: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub struct Route {
    pub stamp: i64,
    pub from_title: Option<String>,
    pub joins: Option<String>,
    pub options: Vec<RouteOption>,
}

impl Route {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        Some(Self {
            stamp: doc_whole(doc, "fs").unwrap_or(-1),
            from_title: doc_text(doc, "ft", 80),
            joins: doc_text(doc, "j", 80),
            options: doc_rows(doc, "o", MAX_ROUTE_OPTIONS)
                .into_iter()
                .enumerate()
                .map(|(index, option)| RouteOption {
                    index: index as i64 + 1,
                    title: doc_text(option, "t", 80).unwrap_or_default(),
                    zone: doc_text(option, "z", 60),
                    zone_map: doc_whole(option, "zm").unwrap_or(0),
                    low: doc_whole(option, "lo"),
                    high: doc_whole(option, "hi"),
                    seconds: doc_whole(option, "sec"),
                    quests: doc_whole(option, "q"),
                    steps: doc_whole(option, "n"),
                    recommended: doc_flag(option, "rec"),
                    chosen: doc_flag(option, "ch"),
                    outlevelled: doc_flag(option, "ol"),
                    pitch: doc_text(option, "pt", 300),
                    pros: doc_texts(option, "pr", 3, 120),
                    cons: doc_texts(option, "cn", 2, 120),
                })
                .collect(),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct PolestarAnswer {
    pub op: i64,
    pub ok: bool,
    pub why: Option<String>,
    pub index: Option<i64>,
}

impl PolestarAnswer {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        Some(Self {
            op: doc_whole(doc, "op")?,
            ok: doc_flag(doc, "ok"),
            why: doc_text(doc, "why", 120),
            index: doc_whole(doc, "i"),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct PolestarStep {
    pub title: Option<String>,
    pub words: Option<String>,
    pub kind: Option<String>,
    pub quest: i64,
    pub map: i64,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub world_x: Option<f64>,
    pub world_y: Option<f64>,
    pub continent: Option<i64>,
    pub item: i64,
    pub item_held: bool,
    pub item_icon: i64,
    pub item_name: Option<String>,
    pub skippable: bool,
    pub undo: i64,
    pub action: Option<String>,
    pub quest_title: Option<String>,
    pub look_back: i64,
    pub boot: Option<i64>,
    pub frame: Option<String>,
}

impl PolestarStep {
    /// `None` = not a step document; `Some((None, why))` = Polestar has no step.
    fn read(doc: &Map<String, Value>) -> Option<(Option<Self>, Option<String>)> {
        let why = doc_text(doc, "why", 40);
        if doc_flag(doc, "none") {
            return Some((None, why));
        }
        let located = !doc_flag(doc, "nl") && doc.get("m").is_some();
        let step = Self {
            title: doc_text(doc, "t", 120),
            words: doc_text(doc, "g", 200),
            kind: doc_text(doc, "k", 24),
            quest: doc_whole(doc, "q").filter(|&quest| quest > 0).unwrap_or(0),
            map: if located {
                doc_whole(doc, "m").unwrap_or(0)
            } else {
                0
            },
            x: located.then(|| doc_number(doc, "x")).flatten(),
            y: located.then(|| doc_number(doc, "y")).flatten(),
            world_x: located.then(|| doc_number(doc, "wx")).flatten(),
            world_y: located.then(|| doc_number(doc, "wy")).flatten(),
            continent: located.then(|| doc_whole(doc, "c")).flatten(),
            item: doc_whole(doc, "it").filter(|&item| item > 0).unwrap_or(0),
            item_held: doc_flag(doc, "ih"),
            item_icon: doc_whole(doc, "ic").filter(|&icon| icon > 0).unwrap_or(0),
            item_name: doc_text(doc, "itn", 120),
            skippable: doc_flag(doc, "sk"),
            undo: doc_bounded(doc, "u", 0, 1000).unwrap_or(0),
            action: doc_text(doc, "a", 200),
            quest_title: doc_text(doc, "qt", 120),
            look_back: doc_bounded(doc, "lb", 0, 1000).unwrap_or(0),
            boot: doc_whole(doc, "b"),
            frame: doc_text(doc, "fr", 40),
        };
        let empty = step.title.is_none()
            && step.words.is_none()
            && step.action.is_none()
            && step.quest_title.is_none()
            && step.x.is_none();
        (!empty).then(|| (Some(step), why))
    }
}

/// All dynamic guide geometry belongs to one map and one displayed guide step.
#[derive(Debug, PartialEq)]
pub struct GuidePins {
    pub map: i64,
    stamp: i64,
    id: Option<String>,
    step: i64,
    pub target: Option<GuideTarget>,
    pub markers: Vec<GuidePin>,
    pub path: Option<NavPath>,
}

#[derive(Debug, PartialEq)]
pub struct GuideTarget {
    pub map: i64,
    pub x: f64,
    pub y: f64,
    pub title: Option<String>,
    pub trip: bool,
}

#[derive(Debug, PartialEq)]
pub struct ActiveRoute {
    pub source: RouteSource,
    pub destination: RoutePoint,
    pub next: Option<RoutePoint>,
    pub path: Option<NavPath>,
}

#[derive(Debug, PartialEq)]
pub enum RouteSource {
    Guide {
        id: String,
        stamp: i64,
        step: i64,
    },
    Trip {
        id: i64,
        label: Option<String>,
        back: bool,
    },
}

#[derive(Debug, PartialEq)]
pub struct RoutePoint {
    pub map: i64,
    pub x: f64,
    pub y: f64,
    pub title: Option<String>,
    pub world: Option<(i64, f64, f64)>,
}

impl RoutePoint {
    fn parse(value: &Value) -> Option<Self> {
        let row = value.as_object()?;
        let (x, y) = position(row.get("x"), row.get("y"))?;
        Some(Self {
            map: doc_bounded(row, "m", 1, 100000)?,
            x,
            y,
            title: doc_text(row, "t", 90),
            world: doc_whole(row, "c")
                .zip(number(row.get("wx")))
                .zip(number(row.get("wy")))
                .map(|((c, x), y)| (c, x, y)),
        })
    }
}

impl ActiveRoute {
    fn parse(doc: &Map<String, Value>) -> Option<Arc<Self>> {
        if doc_flag(doc, "none") {
            return None;
        }
        let source = if let Some(id) = doc_bounded(doc, "trip", 1, i64::MAX) {
            RouteSource::Trip {
                id,
                label: doc_text(doc, "label", 90),
                back: doc_flag(doc, "back"),
            }
        } else {
            RouteSource::Guide {
                id: doc_text(doc, "gid", 120)?,
                stamp: doc_bounded(doc, "gs", 432, 1295)?,
                step: doc_bounded(doc, "i", 1, MAX_STEPS as i64)?,
            }
        };
        Some(Arc::new(Self {
            source,
            destination: RoutePoint::parse(doc.get("dest")?)?,
            next: doc.get("next").and_then(RoutePoint::parse),
            path: NavPath::read(doc, false).flatten().filter(|p| {
                !p.death
                    && p.legs.len() <= 32
                    && p.legs.iter().map(|l| l.points.len()).sum::<usize>() <= 320
            }),
        }))
    }

    fn matches(&self, guide: &Guide) -> bool {
        guide.have
            && guide.companion != Some(false)
            && match &self.source {
                RouteSource::Trip { .. } => true,
                RouteSource::Guide { id, stamp, step } => {
                    !guide.none
                        && !guide.complete
                        && !guide.waiting
                        && guide.id.as_deref() == Some(id)
                        && guide.stamp == *stamp
                        && guide.shown == Some(*step)
                }
            }
    }

    pub(crate) fn immediate(&self) -> &RoutePoint {
        self.next.as_ref().unwrap_or(&self.destination)
    }

    pub(crate) fn trip(&self) -> bool {
        matches!(self.source, RouteSource::Trip { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinKind {
    Target,
    Area,
    Spawn,
    Goal,
    HandIn,
    Available,
    Travel,
    Service,
    Upcoming,
}

#[derive(Debug, PartialEq)]
pub struct GuidePin {
    pub kind: PinKind,
    pub continent: i64,
    pub north: f64,
    pub west: f64,
    pub radius: Option<f64>,
    pub hull: Vec<(f64, f64)>,
    pub number: Option<i64>,
}

impl GuidePins {
    fn matches(&self, g: &Guide) -> bool {
        g.have
            && !g.none
            && !g.complete
            && g.companion != Some(false)
            && g.stamp == self.stamp
            && g.id == self.id
            && g.shown == Some(self.step)
    }

    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let pins = doc
            .get("pins")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        if pins.len() > 128 {
            return None;
        }
        let path = if doc.get("legs").is_some_and(Value::is_array) {
            let path = NavPath::read(doc, false)?;
            if let Some(p) = &path
                && (p.death
                    || p.legs.len() > 32
                    || p.legs.iter().map(|l| l.points.len()).sum::<usize>() > 320)
            {
                return None;
            }
            path
        } else {
            None
        };
        let markers = pins
            .iter()
            .filter_map(|p| GuidePin::parse(p.as_object()?))
            .collect();
        Some(Self {
            map: doc_bounded(doc, "m", 1, 100000)?,
            stamp: doc_bounded(doc, "gs", 432, 1295)?,
            id: doc_text(doc, "gid", 120),
            step: doc_bounded(doc, "i", 1, MAX_STEPS as i64)?,
            target: doc.get("target").and_then(Value::as_object).and_then(|t| {
                let (x, y) = position(t.get("x"), t.get("y"))?;
                Some(GuideTarget {
                    map: doc_bounded(t, "m", 1, 100000)?,
                    x,
                    y,
                    title: doc_text(t, "t", 90),
                    trip: doc_flag(t, "trip"),
                })
            }),
            markers,
            path,
        })
    }
}

impl GuidePin {
    fn parse(p: &Map<String, Value>) -> Option<Self> {
        let kind = match p.get("k")?.as_str()? {
            "target" => PinKind::Target,
            "area" => PinKind::Area,
            "spawn" => PinKind::Spawn,
            "goal" => PinKind::Goal,
            "handin" => PinKind::HandIn,
            "available" => PinKind::Available,
            "travel" => PinKind::Travel,
            "service" => PinKind::Service,
            "next" => PinKind::Upcoming,
            _ => return None,
        };
        let yard = |value: f64| (value.abs() <= 100000.).then_some(value);
        let mut hull = Vec::new();
        if let Some(coords) = p.get("h").and_then(Value::as_array) {
            if !(6..=40).contains(&coords.len()) || coords.len() % 2 != 0 {
                return None;
            }
            for pt in coords.chunks_exact(2) {
                hull.push((yard(pt[0].as_f64()?)?, yard(pt[1].as_f64()?)?));
            }
        }
        Some(Self {
            kind,
            continent: doc_bounded(p, "c", 0, 100000)?,
            north: yard(doc_number(p, "x")?)?,
            west: yard(doc_number(p, "y")?)?,
            radius: doc_number(p, "r").filter(|r| (0.1..=5000.).contains(r)),
            hull,
            number: doc_bounded(p, "n", 1, MAX_STEPS as i64),
        })
    }
}

/// Polestar's walking geometry (pnavroute), distinct from a guide's path choices (pgroute).
#[derive(Debug, PartialEq)]
pub struct NavPath {
    pub death: bool,
    pub legs: Vec<NavLeg>,
}

#[derive(Debug, PartialEq)]
pub struct NavLeg {
    pub continent: i64,
    pub points: Vec<(f64, f64)>,
}

impl NavPath {
    fn read(doc: &Map<String, Value>, dead: bool) -> Option<Option<Self>> {
        if doc_flag(doc, "none") {
            return Some(None);
        }
        let legs = doc.get("legs")?.as_array()?;
        let mut budget = 2000usize;
        let mut path = Self {
            death: doc.get("death").and_then(Value::as_bool).unwrap_or(dead),
            legs: Vec::new(),
        };
        for leg in legs {
            let leg = leg.as_object()?;
            let continent = doc_whole(leg, "c")?;
            let coords = leg.get("p")?.as_array()?;
            if coords.len() < 4 || coords.len() % 2 != 0 {
                return None;
            }
            budget = budget.checked_sub(coords.len() / 2)?;
            let points = coords
                .chunks_exact(2)
                .map(|p| Some((number(p.first())?, number(p.get(1))?)))
                .collect::<Option<Vec<_>>>()?;
            path.legs.push(NavLeg { continent, points });
        }
        Some((!path.legs.is_empty()).then_some(path))
    }
}

#[derive(Debug, PartialEq)]
pub struct NavAnswer {
    pub version: Option<String>,
    pub op: Option<String>,
    pub ok: bool,
    pub why: Option<String>,
    pub have: bool,
}

impl NavAnswer {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        Some(Self {
            version: doc_text(doc, "v", 8),
            op: doc_text(doc, "op", 24),
            ok: doc_flag(doc, "ok"),
            why: doc_text(doc, "why", 120),
            have: doc_flag(doc, "have"),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct SkipAnswer {
    pub version: Option<String>,
    pub op: Option<String>,
    pub ok: bool,
    pub why: Option<String>,
    pub index: Option<i64>,
    pub undo: Option<i64>,
}

impl SkipAnswer {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        Some(Self {
            version: doc_text(doc, "v", 8),
            op: doc_text(doc, "op", 24),
            ok: doc_flag(doc, "ok"),
            why: doc_text(doc, "why", 120),
            index: doc_whole(doc, "i"),
            undo: doc_bounded(doc, "u", 0, 1000),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct MenuEntry {
    pub text: String,
    pub id: Option<i64>,
    pub enabled: bool,
    pub checked: Option<bool>,
    pub title: bool,
    pub sub: Vec<MenuEntry>,
    pub confirm: Option<String>,
    pub secure: Option<i64>,
    pub secure_row: Option<String>,
    pub app: Option<String>,
    pub key: Option<String>,
    pub icon: Option<i64>,
    pub auto: Option<bool>,
    pub auto_slot: Option<i64>,
    pub auto_cell: Option<i64>,
    pub why: Option<String>,
}

impl MenuEntry {
    fn rows(doc: &Map<String, Value>, key: &str, depth: usize) -> Vec<Self> {
        if depth > MAX_MENU_DEPTH {
            return Vec::new();
        }
        doc_rows(doc, key, MAX_MENU_ENTRIES)
            .into_iter()
            .filter_map(|entry| {
                Some(Self {
                    text: doc_text(entry, "t", 120)?,
                    id: doc_whole(entry, "i"),
                    enabled: entry.get("en").is_none_or(|flag| flag == 1)
                        && ["i", "sc"]
                            .iter()
                            .all(|key| entry.get(*key).is_none_or(Value::is_u64))
                        && ["scr", "cf", "ap"].iter().all(|key| {
                            entry
                                .get(*key)
                                .is_none_or(|v| v.as_str().is_some_and(|s| !s.trim().is_empty()))
                        }),
                    checked: doc_whole(entry, "ck").map(|checked| checked == 1),
                    title: doc_whole(entry, "ttl") == Some(1),
                    sub: Self::rows(entry, "sub", depth + 1),
                    confirm: doc_text(entry, "cf", 200),
                    secure: doc_whole(entry, "sc"),
                    secure_row: doc_text(entry, "scr", 24),
                    app: doc_text(entry, "ap", 24),
                    key: doc_text(entry, "k", 40),
                    icon: doc_whole(entry, "ic").filter(|&icon| icon > 0),
                    auto: doc_whole(entry, "au").map(|auto| auto != 0),
                    auto_slot: doc_whole(entry, "as").filter(|&slot| (1..=10).contains(&slot)),
                    auto_cell: doc_whole(entry, "ac"),
                    why: doc_text(entry, "wy", 120),
                })
            })
            .collect()
    }
}

#[derive(Debug, PartialEq)]
pub struct PlayerMenu {
    pub version: Option<String>,
    pub shape: Option<String>,
    pub source: Option<String>,
    pub unit: Option<String>,
    pub which: Option<String>,
    pub name: Option<String>,
    pub full_name: Option<String>,
    pub focus: bool,
    pub again: bool,
    pub capture: Option<u32>,
    pub entries: Vec<MenuEntry>,
}

impl PlayerMenu {
    pub(crate) fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let entries = MenuEntry::rows(doc, "items", 0);
        let shaped = doc.get("items").is_some_and(Value::is_array);
        (shaped || !entries.is_empty()).then(|| PlayerMenu {
            version: doc_text(doc, "v", 8),
            shape: doc_text(doc, "shape", 24),
            source: doc_text(doc, "src", 24),
            unit: doc_text(doc, "unit", 40),
            which: doc_text(doc, "which", 40),
            name: doc_text(doc, "nm", 120),
            full_name: doc_text(doc, "fnm", 120),
            focus: doc_flag(doc, "focus") || doc_whole(doc, "focus") == Some(1),
            again: doc_whole(doc, "again") == Some(1),
            capture: doc
                .get("armada")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok()),
            entries,
        })
    }
}

// ------------------------------------------------------------- Questie on the map

#[derive(Debug, PartialEq)]
pub struct AvailQuest {
    pub id: i64,
    pub name: Option<String>,
    pub level: Option<i64>,
    pub flags: i64,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub giver: Option<i64>,
    pub object: bool,
    pub giver_name: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct AvailQuests {
    pub version: Option<String>,
    pub map: Option<i64>,
    pub set: i64,
    pub quests: Vec<AvailQuest>,
}

impl AvailQuests {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let map = doc_whole(doc, "m").filter(|&map| map > 0)?;
        Some(Self {
            version: doc_text(doc, "v", 8),
            map: Some(map),
            set: doc_whole(doc, "set").unwrap_or(0),
            quests: doc_rows(doc, "q", MAX_AVAILABLE)
                .into_iter()
                .filter_map(|quest| {
                    Some(AvailQuest {
                        id: doc_whole(quest, "i").filter(|&id| id > 0)?,
                        name: doc_text(quest, "n", 200),
                        level: doc_whole(quest, "lv"),
                        flags: doc_whole(quest, "f").unwrap_or(0),
                        x: doc_number(quest, "x"),
                        y: doc_number(quest, "y"),
                        giver: doc_whole(quest, "g"),
                        object: doc_whole(quest, "o") == Some(1),
                        giver_name: doc_text(quest, "gn", 120),
                    })
                })
                .collect(),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct QuestArea {
    pub quest: i64,
    pub objective: i64,
    pub points: Vec<(f64, f64)>,
}

#[derive(Debug, PartialEq)]
pub struct QuestAreas {
    pub version: Option<String>,
    pub map: Option<i64>,
    pub set: i64,
    pub areas: Vec<QuestArea>,
}

impl QuestAreas {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let map = doc_whole(doc, "m").filter(|&map| map > 0)?;
        Some(Self {
            version: doc_text(doc, "v", 8),
            map: Some(map),
            set: doc_whole(doc, "set").unwrap_or(0),
            areas: doc_rows(doc, "q", MAX_AREAS)
                .into_iter()
                .filter_map(|area| {
                    let points: Vec<(f64, f64)> = doc_field(area, "p")
                        .and_then(Value::as_array)
                        .map(|points| {
                            points
                                .iter()
                                .filter_map(Value::as_array)
                                .filter_map(|point| {
                                    Some((number(point.first())?, number(point.get(1))?))
                                })
                                .take(MAX_AREA_POINTS)
                                .collect()
                        })
                        .unwrap_or_default();
                    (!points.is_empty()).then(|| QuestArea {
                        quest: doc_whole(area, "i").unwrap_or(0),
                        objective: doc_whole(area, "o").unwrap_or(0),
                        points,
                    })
                })
                .filter(|area| area.quest > 0)
                .collect(),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct QuestTip {
    pub key: Option<String>,
    pub lines: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub struct DungeonQuest {
    pub id: i64,
    pub name: String,
    pub level: i64,
    pub required: i64,
}

#[derive(Debug, PartialEq)]
pub struct DungeonQuests {
    pub version: Option<String>,
    pub areas: BTreeMap<i64, Vec<DungeonQuest>>,
}

impl DungeonQuests {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let areas = doc_object(doc, "a")?;
        Some(Self {
            version: doc_text(doc, "v", 8),
            areas: areas
                .iter()
                .filter_map(|(area, quests)| {
                    let area = area.parse::<i64>().ok().filter(|&area| area > 0)?;
                    let quests: Vec<DungeonQuest> = quests
                        .as_array()
                        .map(|quests| {
                            quests
                                .iter()
                                .filter_map(Value::as_array)
                                .take(MAX_AREA_QUESTS)
                                .filter_map(|quest| {
                                    Some(DungeonQuest {
                                        id: i64::try_from(integer(quest.first()?)?).ok()?,
                                        name: quest.get(1)?.as_str()?.chars().take(200).collect(),
                                        level: quest
                                            .get(2)
                                            .and_then(integer)
                                            .and_then(|level| i64::try_from(level).ok())
                                            .unwrap_or(0),
                                        required: quest
                                            .get(3)
                                            .and_then(integer)
                                            .and_then(|level| i64::try_from(level).ok())
                                            .unwrap_or(0),
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    (!quests.is_empty()).then_some((area, quests))
                })
                .collect(),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct DoneQuest {
    pub id: i64,
    pub name: String,
    pub level: i64,
    pub zone: i64,
    pub chain: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainStatus {
    Upcoming,
    InLog,
    Completed,
}

#[derive(Debug, PartialEq)]
pub struct ChainStep {
    pub id: i64,
    pub name: String,
    pub level: i64,
    pub status: ChainStatus,
}

#[derive(Debug, PartialEq)]
pub struct QuestieZone {
    pub id: i64,
    pub done: i64,
    pub total: i64,
    pub level: i64,
    pub map: i64,
}

#[derive(Debug, PartialEq)]
pub struct QuestieHeader {
    pub version: Option<String>,
    pub ok: bool,
    pub indexing: bool,
    pub failed: bool,
    pub set: i64,
    pub pages: i64,
    pub chain_pages: i64,
    pub total: i64,
    pub here_map: i64,
    pub here_name: Option<String>,
    pub zones: Vec<QuestieZone>,
    pub zone_names: BTreeMap<i64, String>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Questie {
    pub available: Option<AvailQuests>,
    pub areas: Option<QuestAreas>,
    pub dungeons: Option<DungeonQuests>,
    pub header: Option<QuestieHeader>,
    pub tips: BTreeMap<i64, QuestTip>,
    pub done: BTreeMap<i64, Vec<DoneQuest>>,
    pub chains: BTreeMap<i64, Vec<Vec<ChainStep>>>,
}

impl Questie {
    fn tip(&mut self, doc: &Map<String, Value>) -> bool {
        let Some(id) = doc_whole(doc, "id").filter(|&id| id > 0) else {
            return false;
        };
        let Some(tip) = doc_object(doc, "tip") else {
            return false;
        };
        let next = QuestTip {
            key: doc_text(tip, "key", 80),
            lines: doc_texts(tip, "lines", MAX_TIP_LINES, 400),
        };
        if self.tips.get(&id) == Some(&next) {
            return false;
        }
        if self.tips.len() >= MAX_TIPS && !self.tips.contains_key(&id) {
            self.tips.pop_first();
        }
        self.tips.insert(id, next);
        true
    }

    fn header(&mut self, doc: &Map<String, Value>) -> bool {
        let next = QuestieHeader {
            version: doc_text(doc, "v", 8),
            ok: doc_flag(doc, "ok"),
            indexing: doc_text(doc, "st", 16).as_deref() == Some("indexing"),
            failed: doc_field(doc, "err").is_some(),
            set: doc_whole(doc, "set").unwrap_or(-1),
            pages: doc_bounded(doc, "n", 0, MAX_QUEST_PAGES as i64).unwrap_or(0),
            chain_pages: doc_bounded(doc, "c", 0, MAX_QUEST_PAGES as i64).unwrap_or(0),
            total: doc_bounded(doc, "t", 0, 1_000_000).unwrap_or(0),
            here_map: doc_whole(doc, "hm").unwrap_or(0),
            here_name: doc_text(doc, "hn", 120),
            zones: doc_field(doc, "z")
                .and_then(Value::as_array)
                .map(|zones| {
                    zones
                        .iter()
                        .filter_map(Value::as_array)
                        .take(MAX_ZONES)
                        .map(|zone| QuestieZone {
                            id: zone.first().and_then(integer).unwrap_or(0) as i64,
                            done: zone.get(1).and_then(integer).unwrap_or(0) as i64,
                            total: zone.get(2).and_then(integer).unwrap_or(0) as i64,
                            level: zone.get(3).and_then(integer).unwrap_or(0) as i64,
                            map: zone.get(4).and_then(integer).unwrap_or(0) as i64,
                        })
                        .collect()
                })
                .unwrap_or_default(),
            zone_names: doc_object(doc, "zn")
                .map(|names| {
                    names
                        .iter()
                        .filter_map(|(key, name)| {
                            Some((
                                key.parse::<i64>().ok()?,
                                name.as_str()?.chars().take(120).collect(),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        };
        if !next.ok
            || next.indexing
            || next.failed
            || self.header.as_ref().is_none_or(|old| old.set != next.set)
        {
            self.done.clear();
            self.chains.clear();
        }
        let changed = self.header.as_ref() != Some(&next);
        self.header = Some(next);
        changed
    }

    fn page(&self, doc: &Map<String, Value>, chains: bool) -> Option<i64> {
        let header = self.header.as_ref()?;
        if !header.ok || header.failed || header.indexing || doc_whole(doc, "set")? != header.set {
            return None;
        }
        let count = if chains {
            header.chain_pages
        } else {
            header.pages
        };
        doc_whole(doc, "p").filter(|page| (1..=count).contains(page))
    }

    fn done_page(&mut self, doc: &Map<String, Value>) -> bool {
        let Some(page) = self.page(doc, false) else {
            return false;
        };
        let quests: Vec<DoneQuest> = doc_field(doc, "q")
            .and_then(Value::as_array)
            .map(|quests| {
                quests
                    .iter()
                    .filter_map(Value::as_array)
                    .take(120)
                    .filter_map(|quest| {
                        Some(DoneQuest {
                            id: i64::try_from(integer(quest.first()?)?).ok()?,
                            name: quest.get(1)?.as_str()?.chars().take(200).collect(),
                            zone: quest.get(2).and_then(integer).unwrap_or(0) as i64,
                            level: quest.get(3).and_then(integer).unwrap_or(0) as i64,
                            chain: quest.get(4).and_then(integer).unwrap_or(0) as i64,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        if self.done.get(&page) == Some(&quests) {
            return false;
        }
        self.done.insert(page, quests);
        true
    }

    fn chain_page(&mut self, doc: &Map<String, Value>) -> bool {
        let Some(page) = self.page(doc, true) else {
            return false;
        };
        let chains: Vec<Vec<ChainStep>> = doc_field(doc, "c")
            .and_then(Value::as_array)
            .map(|chains| {
                chains
                    .iter()
                    .filter_map(Value::as_array)
                    .take(20)
                    .map(|chain| {
                        chain
                            .iter()
                            .filter_map(Value::as_array)
                            .take(25)
                            .filter_map(|step| {
                                Some(ChainStep {
                                    id: i64::try_from(integer(step.first()?)?).ok()?,
                                    name: step.get(1)?.as_str()?.chars().take(200).collect(),
                                    level: step.get(2).and_then(integer).unwrap_or(0) as i64,
                                    status: match step.get(3).and_then(integer)? {
                                        0 => ChainStatus::Upcoming,
                                        1 => ChainStatus::InLog,
                                        2 => ChainStatus::Completed,
                                        _ => return None,
                                    },
                                })
                            })
                            .collect()
                    })
                    .collect()
            })
            .unwrap_or_default();
        if self.chains.get(&page) == Some(&chains) {
            return false;
        }
        self.chains.insert(page, chains);
        true
    }
}

// --------------------------------------------------------------- Dungeon journal

#[derive(Debug, PartialEq)]
pub struct JournalEntry {
    pub key: i64,
    pub name: String,
    pub low: i64,
    pub high: i64,
    pub location: Option<String>,
    pub bosses: i64,
    pub quests: i64,
    pub icon: Option<u32>,
}

#[derive(Debug, PartialEq)]
pub struct JournalHeader {
    pub version: Option<String>,
    pub ok: bool,
    pub set: i64,
    pub count: i64,
    pub current: i64,
    pub why: Option<String>,
    pub player_level: i64,
    pub tabs: Vec<(String, String)>,
    pub dungeons: Vec<JournalEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct JournalItem {
    pub id: u32,
    pub name: Option<String>,
    pub slot: Option<String>,
    pub quality: Option<u8>,
    pub icon: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct JournalBoss {
    pub name: String,
    pub level: i64,
    pub items: Vec<JournalItem>,
    pub npc: Option<u32>,
    pub portrait: Option<String>,
    pub picture: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JournalQuestStatus {
    Available,
    InLog,
    Completed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct JournalQuestSpot {
    pub world: Option<(u32, f64, f64)>,
    pub map: u32,
    pub coordinates: (f64, f64),
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct JournalQuest {
    pub id: i64,
    pub name: String,
    pub level: i64,
    pub objective: Option<String>,
    pub status: Option<JournalQuestStatus>,
    pub faction: Option<String>,
    pub rewards: Vec<JournalItem>,
    pub reward_text: Option<String>,
    pub start: Option<JournalQuestSpot>,
}

#[derive(Debug, PartialEq)]
pub struct JournalPage {
    pub set: i64,
    pub dungeon: i64,
    pub bosses: Vec<JournalBoss>,
    pub quests: Vec<JournalQuest>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Journal {
    pub header: Option<JournalHeader>,
    pages: BTreeMap<i64, JournalPage>,
}

impl Journal {
    pub(crate) fn named_page(&self, name: &str) -> Option<&JournalPage> {
        let entry = self
            .header
            .as_ref()?
            .dungeons
            .iter()
            .find(|d| d.name == name)?;
        self.page(entry.key)
    }

    pub fn page(&self, key: i64) -> Option<&JournalPage> {
        let header = self.header.as_ref().filter(|header| header.ok)?;
        self.pages.get(&key).filter(|page| page.set == header.set)
    }

    fn header(&mut self, doc: &Map<String, Value>) -> bool {
        let ok = doc_flag(doc, "ok");
        let set = doc_whole(doc, "set").unwrap_or(-1);
        if ok
            && self
                .header
                .as_ref()
                .is_some_and(|header| header.ok && set < header.set)
        {
            return false;
        }
        let rows = |key| {
            doc_field(doc, key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        };
        let next = JournalHeader {
            version: doc_text(doc, "v", 8),
            ok,
            set,
            count: doc_bounded(doc, "n", 0, MAX_JOURNAL_ENTRIES as i64).unwrap_or(0),
            current: doc_whole(doc, "cur").unwrap_or(0),
            why: doc_text(doc, "why", 40),
            player_level: doc_whole(doc, "plv").unwrap_or(0),
            tabs: rows("tabs")
                .take(MAX_DUNGEON_TABS)
                .filter_map(|tab| {
                    let Some(row) = tab.as_array() else {
                        return Some((String::new(), journal_text(Some(tab), 60)?));
                    };
                    Some((
                        journal_text(row.first(), 20)?,
                        journal_text(row.get(1), 60)?,
                    ))
                })
                .collect(),
            dungeons: rows("d")
                .take(MAX_JOURNAL_ENTRIES)
                .enumerate()
                .filter_map(|(index, dungeon)| {
                    let dungeon = dungeon.as_array()?;
                    Some(JournalEntry {
                        key: index as i64 + 1,
                        name: journal_text(dungeon.first(), 120)?,
                        low: journal_int(dungeon.get(1)).unwrap_or(0),
                        high: journal_int(dungeon.get(2)).unwrap_or(0),
                        location: journal_text(dungeon.get(3), 120),
                        bosses: journal_int(dungeon.get(4)).unwrap_or(0),
                        quests: journal_int(dungeon.get(5)).unwrap_or(0),
                        icon: dungeon.get(6).and_then(positive_id),
                    })
                })
                .collect(),
        };
        self.pages.retain(|_, page| ok && page.set == set);
        let changed = self.header.as_ref() != Some(&next);
        self.header = Some(next);
        changed
    }

    fn store_page(&mut self, doc: &Map<String, Value>) -> bool {
        let Some(dungeon) = doc_whole(doc, "k")
            .filter(|&dungeon| (1..=MAX_JOURNAL_ENTRIES as i64).contains(&dungeon))
        else {
            return false;
        };
        let set = doc_whole(doc, "set").unwrap_or(-1);
        if self
            .header
            .as_ref()
            .is_some_and(|header| !header.ok || header.set != set)
        {
            return false;
        }
        let rows = |key| {
            doc_field(doc, key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        };
        let page = JournalPage {
            set,
            dungeon,
            bosses: rows("b")
                .take(MAX_JOURNAL_BOSSES)
                .filter_map(|boss| {
                    let boss = boss.as_array()?;
                    Some(JournalBoss {
                        name: journal_text(boss.first(), 120)?,
                        level: journal_int(boss.get(1)).unwrap_or(0),
                        items: journal_items(boss.get(2), true),
                        npc: boss.get(3).and_then(positive_id),
                        portrait: journal_text(boss.get(4), 200),
                        picture: boss.get(5).and_then(positive_id),
                    })
                })
                .collect(),
            quests: rows("q")
                .take(MAX_JOURNAL_QUESTS)
                .filter_map(|quest| {
                    let quest = quest.as_array()?;
                    let status =
                        quest
                            .get(4)
                            .and_then(|status| match (status.as_u64(), status.as_str()) {
                                (Some(0), _) | (_, Some("available")) => {
                                    Some(JournalQuestStatus::Available)
                                }
                                (Some(1), _) | (_, Some("active")) => {
                                    Some(JournalQuestStatus::InLog)
                                }
                                (Some(2), _) | (_, Some("done")) => {
                                    Some(JournalQuestStatus::Completed)
                                }
                                _ => None,
                            });
                    let start = quest.get(8).and_then(Value::as_object).and_then(|spot| {
                        let world = spot.get("c").and_then(integer).and_then(|continent| {
                            Some((
                                u32::try_from(continent).ok()?,
                                number(spot.get("wx"))?,
                                number(spot.get("wy"))?,
                            ))
                        });
                        Some(JournalQuestSpot {
                            world,
                            map: positive_id(spot.get("m")?)?,
                            coordinates: position(spot.get("x"), spot.get("y"))?,
                            label: doc_text(spot, "t", 240),
                        })
                    });
                    Some(JournalQuest {
                        id: journal_int(quest.first()).unwrap_or(0),
                        name: journal_text(quest.get(1), 120)?,
                        level: journal_int(quest.get(2)).unwrap_or(0),
                        objective: journal_text(quest.get(3), 400),
                        status,
                        faction: journal_text(quest.get(5), 60),
                        rewards: journal_items(quest.get(6), false),
                        reward_text: journal_text(quest.get(7), 400),
                        start,
                    })
                })
                .collect(),
        };
        if self.pages.get(&dungeon) == Some(&page) {
            return false;
        }
        self.pages.insert(dungeon, page);
        true
    }
}

fn journal_text(value: Option<&Value>, max: usize) -> Option<String> {
    let value = value?.as_str()?.trim();
    let text: String = value
        .chars()
        .take(max)
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .collect();
    (!text.is_empty()).then_some(text)
}

fn journal_int(value: Option<&Value>) -> Option<i64> {
    i64::try_from(integer(value?)?).ok()
}

fn journal_items(value: Option<&Value>, has_slot: bool) -> Vec<JournalItem> {
    let quality_index = if has_slot { 3 } else { 2 };
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_JOURNAL_QUESTS)
        .filter_map(|item| {
            let mut record = JournalItem {
                id: positive_id(
                    item.as_array()
                        .and_then(|row| row.first())
                        .or_else(|| item.get("id"))
                        .unwrap_or(item),
                )?,
                name: None,
                slot: None,
                quality: None,
                icon: None,
            };
            if let Some(row) = item.as_array() {
                record.name = journal_text(row.get(1), 240);
                if has_slot {
                    record.slot = journal_text(row.get(2), 60);
                }
                record.quality = row
                    .get(quality_index)
                    .and_then(Value::as_u64)
                    .and_then(|n| u8::try_from(n).ok());
                record.icon = row.get(quality_index + 1).and_then(positive_id);
            }
            Some(record)
        })
        .collect()
}

// ------------------------------------------------------------------- Dungeon

#[derive(Debug, PartialEq)]
pub struct DungeonKill {
    pub encounter: Option<i64>,
    pub name: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct Dungeon {
    pub version: Option<String>,
    pub instance: bool,
    pub kind: Option<String>,
    pub id: Option<i64>,
    pub name: Option<String>,
    pub zone: Option<String>,
    pub subzone: Option<String>,
    pub kills: Vec<DungeonKill>,
    pub kill_count: i64,
    pub event: Option<String>,
}

impl Dungeon {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        Some(Self {
            version: doc_text(doc, "v", 8),
            instance: doc_whole(doc, "inst") == Some(1),
            kind: doc_text(doc, "it", 24),
            id: doc_whole(doc, "id"),
            name: doc_text(doc, "dn", 120),
            zone: doc_text(doc, "zone", 120),
            subzone: doc_text(doc, "sub", 120),
            kills: doc_rows(doc, "k", MAX_KILLS)
                .into_iter()
                .map(|kill| DungeonKill {
                    encounter: doc_whole(kill, "e"),
                    name: doc_text(kill, "n", 120),
                })
                .collect(),
            kill_count: doc_bounded(doc, "kn", 0, 1000).unwrap_or(0),
            event: doc_text(doc, "ev", 16),
        })
    }
}

// ------------------------------------------------------- Polestar's death advice

#[derive(Debug, PartialEq)]
pub struct DeathAdvice {
    pub version: Option<String>,
    pub choice: String,
    pub sickness: Option<i64>,
    pub via: bool,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub continent: Option<i64>,
    pub healer_yards: Option<i64>,
    pub corpse_yards: Option<i64>,
}

impl DeathAdvice {
    /// `None` = not an advice document; `Some(None)` = the advice is gone.
    fn parse(doc: &Map<String, Value>) -> Option<Option<Self>> {
        if doc_flag(doc, "none") {
            return Some(None);
        }
        let choice = doc_text(doc, "c", 16)?;
        if !matches!(choice.as_str(), "corpse" | "healer" | "inside") {
            return None;
        }
        Some(Some(Self {
            version: doc_text(doc, "v", 8),
            choice,
            sickness: doc_bounded(doc, "s", 0, 100_000),
            via: doc_flag(doc, "via") || doc_whole(doc, "via") == Some(1),
            x: doc_number(doc, "x"),
            y: doc_number(doc, "y"),
            continent: doc_whole(doc, "cn"),
            healer_yards: doc_whole(doc, "hy"),
            corpse_yards: doc_whole(doc, "cy"),
        }))
    }
}

// ------------------------------------------------------------ LevelSmith's guide

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GuideMat {
    pub item: i64,
    pub name: Option<String>,
    pub need: i64,
    pub have: i64,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GuideTrain {
    pub rank: String,
    pub status: String,
    pub at: i64,
    pub level: i64,
    pub trainer: Option<String>,
    pub zone: Option<String>,
    pub how: Option<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LevelSmith {
    pub who: Option<String>,
    pub profession: String,
    pub skill: i64,
    pub total: i64,
    pub done: bool,
    pub step: i64,
    pub steps: i64,
    pub recipe: Option<String>,
    pub recipe_id: Option<i64>,
    pub crafts: i64,
    pub to: i64,
    pub learned: bool,
    pub get: Option<String>,
    pub mats: Vec<GuideMat>,
    pub train: Option<GuideTrain>,
    pub grey: bool,
    pub alt: Option<String>,
    pub from: i64,
    pub difficulty: Option<String>,
}

impl LevelSmith {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let part = doc_object(doc, "p")?;
        let profession = doc_text(part, "prof", 80)?;
        let step = doc_object(part, "step");
        Some(Self {
            who: doc_text(doc, "who", 80),
            profession,
            skill: doc_whole(part, "skill").unwrap_or(0),
            total: doc_whole(part, "total").unwrap_or(300),
            done: doc_flag(part, "done"),
            step: doc_whole(part, "n").unwrap_or(0),
            steps: doc_whole(part, "of").unwrap_or(0),
            recipe: step.and_then(|step| doc_text(step, "name", 120)),
            recipe_id: step
                .and_then(|step| doc_whole(step, "rid"))
                .filter(|&id| id > 0),
            crafts: step.and_then(|step| doc_whole(step, "n")).unwrap_or(0),
            to: step.and_then(|step| doc_whole(step, "to")).unwrap_or(0),
            learned: step
                .is_none_or(|step| step.get("learned").and_then(Value::as_bool) != Some(false)),
            get: step.and_then(|step| doc_text(step, "get", 200)),
            mats: doc_rows(part, "mats", MAX_GUIDE_MATS)
                .into_iter()
                .filter_map(|mat| {
                    Some(GuideMat {
                        item: doc_whole(mat, "id").unwrap_or(0),
                        name: doc_text(mat, "name", 120),
                        need: doc_whole(mat, "need")?,
                        have: doc_whole(mat, "have").unwrap_or(0),
                    })
                })
                .collect(),
            train: doc_object(part, "train").and_then(|train| {
                Some(GuideTrain {
                    rank: doc_text(train, "rank", 60)?,
                    status: doc_text(train, "st", 16).unwrap_or_default(),
                    at: doc_whole(train, "at").unwrap_or(0),
                    level: doc_whole(train, "lvl").unwrap_or(0),
                    trainer: doc_text(train, "who", 120),
                    zone: doc_text(train, "zone", 120),
                    how: doc_text(train, "how", 120),
                })
            }),
            grey: step.is_some_and(|step| doc_flag(step, "grey")),
            alt: step.and_then(|step| doc_text(step, "alt", 200)),
            from: step.and_then(|step| doc_whole(step, "from")).unwrap_or(0),
            difficulty: step.and_then(|step| doc_text(step, "diff", 16)),
        })
    }
}

// ------------------------------------------------------------------- Collections

#[derive(Debug, PartialEq)]
pub struct Mount {
    pub raw: usize,
    pub id: i64,
    pub name: String,
    pub icon: Option<i64>,
    pub spell: Option<i64>,
    pub favourite: bool,
    pub source: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct Pet {
    pub raw: usize,
    pub guid: String,
    pub name: String,
    pub species: Option<String>,
    pub icon: Option<i64>,
    pub favourite: bool,
    pub level: i64,
    pub source: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct Toy {
    pub raw: usize,
    pub id: i64,
    pub name: String,
    pub icon: Option<i64>,
    pub favourite: bool,
    pub have: bool,
    pub tips: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub struct Heirloom {
    pub id: i64,
    pub name: String,
    pub icon: Option<i64>,
    pub have: bool,
    pub source: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct LookCategory {
    pub category: i64,
    pub name: String,
    pub collected: i64,
    pub looks: Vec<(i64, i64)>,
    pub worn: Vec<i64>,
}

#[derive(Debug, PartialEq)]
pub struct MountState {
    pub active: i64,
    pub mounted: bool,
    pub refused: BTreeMap<i64, String>,
}

#[derive(Debug, PartialEq)]
pub struct PetState {
    pub summoned: Option<String>,
    pub unlocked: bool,
    pub refused: BTreeMap<String, String>,
}

#[derive(Debug, PartialEq)]
pub struct Toys {
    pub total: Option<i64>,
    pub shown: i64,
    pub list: Vec<Toy>,
}

#[derive(Debug, PartialEq)]
pub struct Heirlooms {
    pub available: bool,
    pub filter_on: bool,
    pub list: Vec<Heirloom>,
}

#[derive(Debug, PartialEq)]
pub struct CollectionCtl {
    pub held: bool,
    pub want: bool,
    pub why: Option<String>,
    pub count: i64,
}

#[derive(Debug, PartialEq)]
pub struct CollectionSel {
    pub kind: Option<String>,
    pub id: Option<String>,
    pub armed: Option<i64>,
}

#[derive(Debug, PartialEq)]
pub struct CollectionKeys {
    pub on: bool,
    pub columns: BTreeMap<String, i64>,
}

#[derive(Debug, PartialEq)]
pub struct CollectionAck {
    pub op: String,
    pub id: Option<String>,
    pub ok: bool,
    pub why: Option<String>,
    pub did: Option<String>,
}

impl CollectionAck {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        Some(Self {
            op: doc_text(doc, "op", 40)?,
            id: doc_id(doc, "id"),
            ok: doc_flag(doc, "ok"),
            why: doc_text(doc, "why", 120),
            did: doc_text(doc, "did", 40),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct CollectionPress {
    pub version: Option<String>,
    pub key: Option<String>,
    pub count: i64,
    pub lost: Option<String>,
}

impl CollectionPress {
    pub(crate) fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let key = doc_id(doc, "k");
        let lost = doc_text(doc, "lost", 120);
        (key.is_some() || lost.is_some()).then(|| Self {
            version: doc_text(doc, "v", 8),
            key,
            count: doc_whole(doc, "n").unwrap_or(0),
            lost,
        })
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Collections {
    pub version: Option<String>,
    pub combat: bool,
    pub full: bool,
    pub revision: u64,
    pub mounts: Option<Vec<Mount>>,
    pub mount_state: Option<MountState>,
    pub pets: Option<Vec<Pet>>,
    pub pet_state: Option<PetState>,
    pub toys: Option<Toys>,
    pub heirlooms: Option<Heirlooms>,
    pub looks: Option<Vec<LookCategory>>,
    pub ctl: Option<CollectionCtl>,
    pub selection: Option<CollectionSel>,
    pub keys: Option<CollectionKeys>,
    pub words: Option<BTreeMap<String, String>>,
    pub doors: Option<(Option<i64>, Option<i64>)>,
    pub ack: Option<CollectionAck>,
    pub press: Option<CollectionPress>,
}

fn collection_rows<'a>(
    parts: &'a Map<String, Value>,
    key: &str,
) -> impl Iterator<Item = (usize, &'a Map<String, Value>)> {
    parts
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_COLLECTION_ITEMS)
        .enumerate()
        .filter_map(|(raw, value)| Some((raw, value.as_object()?)))
}

impl Collections {
    fn collect(&mut self, doc: &Map<String, Value>) -> bool {
        let Some(parts) = doc_object(doc, "c") else {
            return false;
        };
        let mut changed = false;
        if let Some(version) = doc_text(doc, "v", 8)
            && self.version.as_ref() != Some(&version)
        {
            self.version = Some(version);
            changed = true;
        }
        let combat = doc_flag(doc, "combat");
        changed |= combat != self.combat;
        self.combat = combat;
        let full = doc_flag(doc, "full");
        changed |= full != self.full;
        self.full = full;

        macro_rules! clear_absent {
            ($($key:literal => $field:ident),+) => {
                $(if parts.get($key) == Some(&Value::Bool(false)) || (full && !parts.contains_key($key)) {
                    changed |= self.$field.take().is_some();
                })+
            };
        }
        clear_absent!("ms" => mount_state, "ps" => pet_state, "h" => heirlooms, "t" => toys,
                      "ctl" => ctl, "sel" => selection, "keys" => keys, "door" => doors,
                      "m" => mounts, "p" => pets, "a" => looks, "str" => words);
        if parts.get("m").is_some_and(Value::is_array) {
            changed |= keep(
                &mut self.mounts,
                Some(
                    collection_rows(parts, "m")
                        .filter_map(|(raw, mount)| {
                            Some(Mount {
                                raw,
                                id: doc_whole(mount, "id").filter(|&id| id > 0)?,
                                name: doc_text(mount, "n", 120)?,
                                icon: doc_whole(mount, "i"),
                                spell: doc_whole(mount, "sp"),
                                favourite: doc_flag(mount, "f"),
                                source: doc_text(mount, "s", 200),
                                description: doc_text(mount, "d", 400),
                            })
                        })
                        .collect(),
                ),
            );
        }
        if let Some(state) = doc_object(parts, "ms") {
            changed |= keep(
                &mut self.mount_state,
                Some(MountState {
                    active: doc_whole(state, "a").unwrap_or(0),
                    mounted: doc_flag(state, "mtd"),
                    refused: pairs(state, "x", MAX_COLLECTION_ITEMS)
                        .into_iter()
                        .filter_map(|(key, why)| Some((key.parse().ok()?, why)))
                        .collect(),
                }),
            );
        }
        if parts.get("p").is_some_and(Value::is_array) {
            changed |= keep(
                &mut self.pets,
                Some(
                    collection_rows(parts, "p")
                        .filter_map(|(raw, pet)| {
                            Some(Pet {
                                raw,
                                guid: doc_text(pet, "g", 80)?,
                                name: doc_text(pet, "n", 120)?,
                                species: doc_text(pet, "sn", 120),
                                icon: doc_whole(pet, "i"),
                                favourite: doc_flag(pet, "f"),
                                level: doc_whole(pet, "lv").unwrap_or(0),
                                source: doc_text(pet, "s", 200),
                                description: doc_text(pet, "d", 400),
                            })
                        })
                        .collect(),
                ),
            );
        }
        if let Some(state) = doc_object(parts, "ps") {
            changed |= keep(
                &mut self.pet_state,
                Some(PetState {
                    summoned: doc_text(state, "a", 80),
                    unlocked: doc_flag(state, "ul"),
                    refused: pairs(state, "x", MAX_COLLECTION_ITEMS)
                        .into_iter()
                        .collect(),
                }),
            );
        }
        if let Some(toys) = doc_object(parts, "t") {
            changed |= keep(
                &mut self.toys,
                Some(Toys {
                    total: doc_whole(toys, "n"),
                    shown: doc_whole(toys, "fl").unwrap_or(0),
                    list: collection_rows(toys, "l")
                        .filter_map(|(raw, toy)| {
                            Some(Toy {
                                raw,
                                id: doc_whole(toy, "id").filter(|&id| id > 0)?,
                                name: doc_text(toy, "n", 120)?,
                                icon: doc_whole(toy, "i"),
                                favourite: doc_flag(toy, "f"),
                                have: doc_flag(toy, "h"),
                                tips: doc_texts(toy, "tl", MAX_TIP_LINES, 300),
                            })
                        })
                        .collect(),
                }),
            );
        }
        if let Some(heirlooms) = doc_object(parts, "h") {
            changed |= keep(
                &mut self.heirlooms,
                Some(Heirlooms {
                    available: doc_flag(heirlooms, "on"),
                    filter_on: doc_flag(heirlooms, "fl"),
                    list: doc_rows(heirlooms, "l", MAX_COLLECTION_ITEMS)
                        .into_iter()
                        .filter_map(|heirloom| {
                            Some(Heirloom {
                                id: doc_whole(heirloom, "id").filter(|&id| id > 0)?,
                                name: doc_text(heirloom, "n", 120)?,
                                icon: doc_whole(heirloom, "i"),
                                have: doc_flag(heirloom, "h"),
                                source: doc_text(heirloom, "s", 200),
                            })
                        })
                        .collect(),
                }),
            );
        }
        if parts.get("a").is_some_and(Value::is_array) {
            changed |= keep(
                &mut self.looks,
                Some(
                    doc_rows(parts, "a", MAX_LOOKS)
                        .into_iter()
                        .filter_map(|category| {
                            Some(LookCategory {
                                category: doc_whole(category, "c").unwrap_or(0),
                                name: doc_text(category, "n", 120)?,
                                collected: doc_whole(category, "k").unwrap_or(0),
                                looks: doc_field(category, "l")
                                    .and_then(Value::as_array)
                                    .map(|looks| {
                                        looks
                                            .iter()
                                            .filter_map(Value::as_array)
                                            .take(MAX_LOOKS)
                                            .filter_map(|look| {
                                                Some((
                                                    i64::try_from(integer(look.first()?)?).ok()?,
                                                    i64::try_from(integer(look.get(1)?)?).ok()?,
                                                ))
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default(),
                                worn: doc_wholes(category, "w", MAX_LOOKS),
                            })
                        })
                        .collect(),
                ),
            );
        }
        if let Some(ctl) = doc_object(parts, "ctl") {
            changed |= keep(
                &mut self.ctl,
                Some(CollectionCtl {
                    held: doc_flag(ctl, "held"),
                    want: doc_flag(ctl, "want"),
                    why: doc_text(ctl, "why", 120),
                    count: doc_whole(ctl, "n").unwrap_or(0),
                }),
            );
        }
        if let Some(sel) = doc_object(parts, "sel") {
            changed |= keep(
                &mut self.selection,
                Some(CollectionSel {
                    kind: doc_text(sel, "k", 24),
                    id: doc_id(sel, "id"),
                    armed: doc_whole(sel, "armed"),
                }),
            );
        }
        if let Some(keys) = doc_object(parts, "keys") {
            changed |= keep(
                &mut self.keys,
                Some(CollectionKeys {
                    on: keys.get("row").and_then(Value::as_str) == Some("coll")
                        && doc_flag(keys, "on"),
                    columns: doc_object(keys, "cols")
                        .map(|cols| {
                            cols.iter()
                                .filter_map(|(name, column)| {
                                    Some((
                                        name.chars().take(40).collect(),
                                        i64::try_from(integer(column)?).ok()?,
                                    ))
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                }),
            );
        }
        if let Some(words) = doc_object(parts, "str") {
            changed |= keep(
                &mut self.words,
                Some(
                    words
                        .iter()
                        .filter_map(|(key, word)| {
                            Some((
                                key.chars().take(60).collect(),
                                word.as_str()?.chars().take(200).collect(),
                            ))
                        })
                        .collect(),
                ),
            );
        }
        if let Some(door) = doc_object(parts, "door") {
            changed |= keep(
                &mut self.doors,
                Some((doc_whole(door, "open"), doc_whole(door, "close"))),
            );
        }
        if changed {
            self.revision += 1;
        }
        changed
    }
}

fn pairs(doc: &Map<String, Value>, key: &str, max: usize) -> Vec<(String, String)> {
    doc_field(doc, key)
        .and_then(Value::as_array)
        .map(|pairs| {
            pairs
                .iter()
                .filter_map(Value::as_array)
                .take(max)
                .filter_map(|pair| {
                    Some((
                        match pair.first()? {
                            Value::String(id) => id.chars().take(80).collect(),
                            value => integer(value)?.to_string(),
                        },
                        pair.get(1)?.as_str()?.chars().take(200).collect(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------- Legacy

#[derive(Debug, PartialEq)]
pub struct LegacyPool {
    pub have: i64,
    pub max: i64,
    pub spent: i64,
}

#[derive(Debug, PartialEq)]
pub struct LegacyTree {
    pub id: i64,
    pub name: String,
    pub icon: Option<i64>,
    pub spent: i64,
    pub no_refund: bool,
}

#[derive(Debug, PartialEq)]
pub struct LegacyNode {
    pub tree: i64,
    pub id: i64,
    pub column: Option<i64>,
    pub row: Option<i64>,
    pub rank: i64,
    pub active: Option<i64>,
    pub bought: Option<i64>,
    pub max: i64,
    pub state: String,
    pub can_add: bool,
    pub can_remove: bool,
    pub name: Option<String>,
    pub icon: Option<i64>,
    pub pending: Option<char>,
    pub choice: bool,
}

#[derive(Debug, PartialEq)]
pub struct LegacyCategory {
    pub id: i64,
    pub name: String,
    pub depth: i64,
    pub count: i64,
    pub done: i64,
    pub kids: Option<i64>,
    pub open: bool,
}

#[derive(Debug, PartialEq)]
pub struct LegacyChallenge {
    pub id: i64,
    pub name: String,
    pub text: Option<String>,
    pub icon: Option<i64>,
    pub done: bool,
    pub have: Option<i64>,
    pub need: Option<i64>,
}

#[derive(Debug, PartialEq)]
pub struct LegacyReward {
    pub level: i64,
    pub name: Option<String>,
    pub icon: Option<i64>,
    pub text: Option<String>,
    pub toast: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LegacySection {
    #[default]
    Trees = 1,
    Challenges,
    Rewards,
}

impl LegacySection {
    fn parse(doc: &Map<String, Value>) -> Self {
        match doc_whole(doc, "sec") {
            Some(2) => Self::Challenges,
            Some(3) => Self::Rewards,
            _ => Self::Trees,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct LegacyRoom {
    pub version: Option<String>,
    pub unlocked: bool,
    pub lock_text: Option<String>,
    pub combat: bool,
    pub section: LegacySection,
    pub tree: i64,
    pub config: Option<i64>,
    pub editable: Option<bool>,
    pub why_not: Option<String>,
    pub staged: bool,
    pub pool: Option<LegacyPool>,
    pub renown: i64,
    pub cap: Option<i64>,
    pub trees: Vec<LegacyTree>,
    pub nodes: Vec<LegacyNode>,
    pub categories: Vec<LegacyCategory>,
    pub category: Option<i64>,
    pub challenges: Vec<LegacyChallenge>,
    pub rewards: Vec<LegacyReward>,
    pub selected: Option<i64>,
}

impl LegacyRoom {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let room = doc_object(doc, "l")?;
        Some(Self {
            version: doc_text(doc, "v", 8),
            unlocked: doc_flag(room, "u"),
            lock_text: doc_text(room, "lockw", 200),
            combat: doc_flag(room, "combat"),
            section: LegacySection::parse(room),
            tree: doc_bounded(room, "tree", 1, 3).unwrap_or(1),
            config: doc_whole(room, "cfg"),
            editable: room.get("edit").and_then(Value::as_bool),
            why_not: doc_text(room, "why", 200),
            staged: doc_flag(room, "staged"),
            pool: doc_object(room, "pool").map(|pool| LegacyPool {
                have: doc_whole(pool, "have").unwrap_or(0),
                max: doc_whole(pool, "max").unwrap_or(0),
                spent: doc_whole(pool, "spent").unwrap_or(0),
            }),
            renown: doc_whole(room, "renown").unwrap_or(0),
            cap: doc_whole(room, "cap"),
            trees: doc_rows(room, "trees", MAX_LEGACY_LIST)
                .into_iter()
                .map(|tree| LegacyTree {
                    id: doc_whole(tree, "id").unwrap_or(0),
                    name: doc_text(tree, "n", 120).unwrap_or_default(),
                    icon: doc_whole(tree, "i"),
                    spent: doc_whole(tree, "spent").unwrap_or(0),
                    no_refund: doc_flag(tree, "nr"),
                })
                .collect(),
            nodes: doc_rows(room, "nodes", MAX_LEGACY_NODES)
                .into_iter()
                .filter_map(|node| {
                    Some(LegacyNode {
                        tree: doc_whole(node, "t").unwrap_or(0),
                        id: doc_whole(node, "id").filter(|&id| id > 0)?,
                        column: doc_whole(node, "c"),
                        row: doc_whole(node, "r"),
                        rank: doc_whole(node, "rk").unwrap_or(0),
                        active: doc_whole(node, "a"),
                        bought: doc_whole(node, "p"),
                        max: doc_whole(node, "max").unwrap_or(1).max(1),
                        state: doc_text(node, "st", 16).unwrap_or_default(),
                        can_add: doc_flag(node, "cp"),
                        can_remove: doc_flag(node, "cr"),
                        name: doc_text(node, "n", 120),
                        icon: doc_whole(node, "i"),
                        pending: doc_text(node, "pend", 2).and_then(|pending| {
                            match pending.as_str() {
                                "+" => Some('+'),
                                "-" => Some('-'),
                                _ => None,
                            }
                        }),
                        choice: doc_flag(node, "sl"),
                    })
                })
                .collect(),
            categories: doc_rows(room, "cats", MAX_LEGACY_LIST)
                .into_iter()
                .filter_map(|category| {
                    Some(LegacyCategory {
                        id: doc_whole(category, "id").filter(|&id| id != 0)?,
                        name: doc_text(category, "n", 120).unwrap_or_default(),
                        depth: doc_whole(category, "d").unwrap_or(0),
                        count: doc_whole(category, "na").unwrap_or(0),
                        done: doc_whole(category, "nc").unwrap_or(0),
                        kids: doc_whole(category, "kids"),
                        open: doc_flag(category, "open"),
                    })
                })
                .collect(),
            category: doc_whole(room, "cat"),
            challenges: doc_rows(room, "ach", MAX_LEGACY_LIST)
                .into_iter()
                .filter_map(|challenge| {
                    let progress = doc_object(challenge, "pr");
                    Some(LegacyChallenge {
                        id: doc_whole(challenge, "id").filter(|&id| id > 0)?,
                        name: doc_text(challenge, "n", 120).unwrap_or_default(),
                        text: doc_text(challenge, "d", 400),
                        icon: doc_whole(challenge, "i"),
                        done: doc_flag(challenge, "done"),
                        have: progress.and_then(|progress| doc_whole(progress, "q")),
                        need: progress.and_then(|progress| doc_whole(progress, "r")),
                    })
                })
                .collect(),
            rewards: doc_rows(room, "rw", MAX_LEGACY_LIST)
                .into_iter()
                .map(|reward| LegacyReward {
                    level: doc_whole(reward, "lv").unwrap_or(0),
                    name: doc_text(reward, "n", 120),
                    icon: doc_whole(reward, "i"),
                    text: doc_text(reward, "d", 400),
                    toast: doc_text(reward, "td", 200),
                })
                .collect(),
            selected: doc_whole(room, "sel"),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct LegacyNeed {
    pub text: String,
    pub met: bool,
}

#[derive(Debug, PartialEq)]
pub struct LegacyDetail {
    pub id: Option<i64>,
    pub tree: Option<i64>,
    pub name: Option<String>,
    pub icon: Option<i64>,
    pub rank: i64,
    pub max: i64,
    pub text: Option<String>,
    pub next: Option<String>,
    pub needs: Vec<LegacyNeed>,
}

impl LegacyDetail {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let detail = doc_object(doc, "sel")?;
        Some(Self {
            id: doc_whole(detail, "id").filter(|&id| id > 0),
            tree: doc_whole(detail, "t"),
            name: doc_text(detail, "n", 120),
            icon: doc_whole(detail, "i"),
            rank: doc_whole(detail, "rk").unwrap_or(0),
            max: doc_whole(detail, "max").unwrap_or(1).max(1),
            text: doc_text(detail, "d", 400),
            next: doc_text(detail, "dn", 400),
            needs: doc_rows(detail, "req", MAX_GOALS)
                .into_iter()
                .filter_map(|need| {
                    Some(LegacyNeed {
                        text: doc_text(need, "t", 200)?,
                        met: doc_flag(need, "met"),
                    })
                })
                .collect(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyFocus {
    Sections,
    Trees,
    Grid,
    Footer(i64),
    Category(i64),
    Challenge(i64),
    Reward(i64),
}

#[derive(Debug, PartialEq)]
pub struct LegacyCtl {
    pub focus: LegacyFocus,
    pub section: LegacySection,
    pub tree: i64,
    pub boxed: Option<String>,
    pub busy: bool,
    pub locked: bool,
    pub note: Option<String>,
}

impl LegacyCtl {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let ctl = doc_object(doc, "c")?;
        Some(Self {
            focus: match ctl.get("focus").and_then(Value::as_str) {
                Some("trees") => LegacyFocus::Trees,
                Some("grid") => LegacyFocus::Grid,
                Some("foot") => LegacyFocus::Footer(doc_bounded(ctl, "foot", 1, 3).unwrap_or(1)),
                Some("cats") => LegacyFocus::Category(doc_whole(ctl, "row").unwrap_or(1)),
                Some("list") => LegacyFocus::Challenge(doc_whole(ctl, "item").unwrap_or(1)),
                Some("cards") => LegacyFocus::Reward(doc_whole(ctl, "card").unwrap_or(1)),
                _ => LegacyFocus::Sections,
            },
            section: LegacySection::parse(ctl),
            tree: doc_bounded(ctl, "tree", 1, 3).unwrap_or(1),
            boxed: doc_text(ctl, "box", 16)
                .filter(|boxed| matches!(boxed.as_str(), "apply" | "undo")),
            busy: doc_flag(ctl, "busy"),
            locked: doc_flag(ctl, "lock"),
            note: doc_text(ctl, "note", 200),
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct LegacyAck {
    pub op: String,
    pub ok: bool,
    pub why: Option<String>,
    pub id: Option<i64>,
}

impl LegacyAck {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        Some(Self {
            op: doc_text(doc, "op", 40)?,
            ok: doc_flag(doc, "ok"),
            why: doc_text(doc, "why", 200),
            id: doc_whole(doc, "id"),
        })
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Legacy {
    pub revision: u64,
    pub room: Option<LegacyRoom>,
    pub detail: Option<LegacyDetail>,
    pub ctl: Option<LegacyCtl>,
    pub ack: Option<LegacyAck>,
}

// ------------------------------------------------------- Spells: the pad tab's controller

#[derive(Debug, PartialEq)]
pub struct PadChooser {
    pub list: Option<String>,
    pub row: i64,
    pub id: Option<String>,
    pub tabs: bool,
    pub hold: bool,
    pub first: i64,
    pub total: i64,
    pub entries: Vec<PadChoice>,
}

#[derive(Debug, PartialEq)]
pub struct PadChoice {
    pub folded: bool,
    pub kind: String,
    pub name: Option<String>,
    pub key: Option<String>,
    pub id: Option<i64>,
}

#[derive(Debug, PartialEq)]
pub struct PadBox {
    pub kind: Option<String>,
    pub what: Option<String>,
    pub thing: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct PadTabs {
    pub revision: Option<u64>,
    pub version: Option<String>,
    pub on: bool,
    pub focus: Option<String>,
    pub set: Option<i64>,
    pub shown: Option<i64>,
    pub position: Option<i64>,
    pub page: Option<i64>,
    pub view: Option<String>,
    pub note: Option<String>,
    pub side: Option<i64>,
    pub row: Option<i64>,
    pub form: Option<i64>,
    pub carry: Option<(i64, i64)>,
    pub can_hold: bool,
    pub party_enabled: bool,
    pub chooser: Option<PadChooser>,
    pub boxed: Option<PadBox>,
}

impl PadTabs {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let ctl = doc_object(doc, "c")?;
        let party = ctl.get("view").is_some_and(|v| v == "party");
        let focus = doc_text(ctl, "focus", 24);
        let (side, row) = match focus.as_deref() {
            Some("skills") => (doc_whole(ctl, "krow"), None),
            Some("modes") => (doc_whole(ctl, "mrow"), None),
            Some("sheet") => (doc_whole(ctl, "sheet"), doc_whole(ctl, "srow")),
            Some("switches") => (None, doc_whole(ctl, "sw")),
            Some("sets" | "psets") => (None, doc_whole(ctl, "scur")),
            _ => (None, None),
        };
        Some(Self {
            version: doc_text(doc, "v", 8),
            on: doc_flag(ctl, "on"),
            focus,
            side,
            row,
            form: doc_whole(ctl, "form"),
            carry: doc_object(ctl, "carry")
                .and_then(|c| Some((doc_whole(c, "set")?, doc_whole(c, "pos")?))),
            can_hold: doc_flag(ctl, "canHold"),
            party_enabled: doc_flag(ctl, "partyOk"),
            revision: ctl
                .get("armadaRev")
                .and_then(Value::as_u64)
                .filter(|&n| n > 0),
            set: doc_whole(ctl, "set"),
            shown: doc_whole(ctl, if party { "pset" } else { "shown" }),
            position: doc_whole(ctl, if party { "ppos" } else { "pos" }),
            page: doc_whole(ctl, "page"),
            view: doc_text(ctl, "view", 16),
            note: if doc_flag(ctl, "placementRefused") {
                Some("put-refused".into())
            } else {
                doc_text(ctl, "note", 200)
            },
            chooser: doc_object(ctl, "chooser").map(|chooser| PadChooser {
                list: doc_text(chooser, "list", 40),
                row: doc_whole(chooser, "row").unwrap_or(0),
                id: doc_id(chooser, "id"),
                tabs: doc_flag(chooser, "tabs") || doc_whole(chooser, "tabs") == Some(1),
                hold: doc_flag(chooser, "hold"),
                first: doc_whole(chooser, "first").unwrap_or(1),
                total: doc_whole(chooser, "total").unwrap_or(0),
                entries: doc_rows(chooser, "entries", 12)
                    .into_iter()
                    .map(|entry| PadChoice {
                        folded: doc_flag(entry, "folded"),
                        kind: doc_text(entry, "kind", 32).unwrap_or_default(),
                        key: doc_text(entry, "key", 120),
                        id: doc_whole(entry, "id"),
                        name: doc_text(entry, "n", 120),
                    })
                    .collect(),
            }),
            boxed: doc_object(ctl, "box").map(|boxed| PadBox {
                kind: doc_text(boxed, "kind", 24),
                what: doc_id(boxed, "what"),
                thing: doc_text(boxed, "thing", 24),
            }),
        })
    }
}

// -------------------------------------------------------- Spells: the skill alerts

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkillLook {
    pub style: i64,
    pub colour: i64,
    pub intensity: i64,
    pub speed: i64,
    pub buff: bool,
}

#[derive(Debug, PartialEq)]
pub struct SkillPlace {
    pub set: i64,
    pub position: i64,
    pub id: i64,
    pub hold_id: i64,
    pub press: Option<SkillLook>,
    pub hold: Option<SkillLook>,
}

#[derive(Debug, PartialEq)]
pub struct SkillAlerts {
    pub looks: BTreeMap<i64, SkillLook>,
    pub missing: Vec<i64>,
    pub fight: bool,
    pub places: Vec<SkillPlace>,
}

impl SkillLook {
    pub(crate) fn parse(doc: &Map<String, Value>) -> Self {
        Self {
            style: doc_bounded(doc, "st", 1, 4).unwrap_or(2),
            colour: doc_bounded(doc, "c", 1, 6).unwrap_or(1),
            intensity: doc_bounded(doc, "i", 1, 3).unwrap_or(2),
            speed: doc_bounded(doc, "sp", 1, 3).unwrap_or(2),
            buff: doc_whole(doc, "b") == Some(1),
        }
    }
}

impl SkillAlerts {
    pub(crate) fn place(&self, set: u8, pos: u8) -> Option<&SkillPlace> {
        self.places
            .iter()
            .find(|p| p.set == i64::from(set) && p.position == i64::from(pos))
    }

    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        Some(Self {
            looks: doc_rows(doc, "a", MAX_ALERTS)
                .into_iter()
                .filter_map(|alert| {
                    let spell = doc_whole(alert, "id").filter(|&id| id > 0)?;
                    Some((spell, SkillLook::parse(alert)))
                })
                .collect(),
            missing: doc_wholes(doc, "ms", MAX_ALERTS)
                .into_iter()
                .filter(|&spell| spell > 0)
                .collect(),
            fight: doc_flag(doc, "f") || doc_whole(doc, "f") == Some(1),
            places: doc_rows(doc, "pl", MAX_ALERTS)
                .into_iter()
                .filter_map(|place| {
                    let set = doc_whole(place, "s")?;
                    let position = doc_whole(place, "p")?;
                    ((1..=4).contains(&set) && (1..=8).contains(&position)).then(|| SkillPlace {
                        set,
                        position,
                        id: doc_whole(place, "id").unwrap_or(0),
                        hold_id: doc_whole(place, "ida").unwrap_or(0),
                        press: doc_object(place, "m").map(SkillLook::parse),
                        hold: doc_object(place, "a").map(SkillLook::parse),
                    })
                })
                .collect(),
        })
    }
}

// ------------------------------------------------------- TapPad: the placement aim

#[derive(Debug, PartialEq)]
pub struct Placement {
    pub on: bool,
    pub count: i64,
    pub x: Option<f64>,
    pub y: Option<f64>,
}

impl Placement {
    pub(crate) fn parse(doc: &Map<String, Value>) -> Option<Self> {
        Some(Self {
            on: doc_whole(doc, "on") == Some(1),
            count: doc_whole(doc, "n").filter(|count| *count > 0)?,
            x: doc_number(doc, "x"),
            y: doc_number(doc, "y"),
        })
    }
}

// ----------------------------------------------------- Hub: the party rows' layout

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box4 {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Box4 {
    /// A rect as Hub's `pfgeo` writes it: top-left corner and size, in 1080-line px.
    fn parse(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let rect = Self {
            x: number(object.get("x"))?,
            y: number(object.get("y"))?,
            w: number(object.get("w"))?,
            h: number(object.get("h"))?,
        };
        (rect.w > 0. && rect.h > 0.).then_some(rect)
    }

    /// A rect as ActionBar's `wingsplan` writes it: centre and size, in the plan's px.
    fn centred(value: &Value) -> Option<Self> {
        let values = value.as_array()?;
        let rect = Self {
            x: number(values.first())?,
            y: number(values.get(1))?,
            w: number(values.get(2))?,
            h: number(values.get(3))?,
        };
        (rect.w > 0. && rect.h > 0.).then_some(rect)
    }
}

#[derive(Debug, PartialEq)]
pub struct PartyRow {
    pub unit: String,
    pub frame: Box4,
    pub health: Option<Box4>,
    pub power: Option<Box4>,
}

#[derive(Debug, PartialEq)]
pub struct PartyGeo {
    pub version: Option<String>,
    pub on: bool,
    pub width: f64,
    pub height: f64,
    pub target: Option<String>,
    pub rows: Vec<PartyRow>,
}

impl PartyGeo {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let on = doc_whole(doc, "on") == Some(1);
        // Off is one bare document: the overlay is gone, and its rows with it.
        let (width, height) = if on {
            (doc_number(doc, "W")?, doc_number(doc, "H")?)
        } else {
            (
                doc_number(doc, "W").unwrap_or(0.),
                doc_number(doc, "H").unwrap_or(0.),
            )
        };
        Some(Self {
            version: doc_text(doc, "v", 8),
            on,
            width,
            height,
            target: doc_text(doc, "tg", 40),
            rows: doc_rows(doc, "r", MAX_PARTY_ROWS)
                .into_iter()
                .filter_map(|row| {
                    Some(PartyRow {
                        unit: doc_text(row, "u", 40)?,
                        frame: Box4::parse(row.get("f")?)?,
                        health: row.get("hp").and_then(Box4::parse),
                        power: row.get("mp").and_then(Box4::parse),
                    })
                })
                .collect(),
        })
    }
}

#[derive(Debug, Copy, Clone, PartialEq)]
pub struct CastLayout {
    pub screen: [f64; 2],
    pub rect: Box4,
    pub anchor: [f64; 2],
    pub visible: bool,
    pub saves: u64,
    pub editing: bool,
}

impl CastLayout {
    fn parse(doc: &Map<String, Value>, piece: &Value) -> Option<Self> {
        if piece["on"] != true || piece["m"] != true || piece["g"] != false {
            return None;
        }
        let width = doc_number(doc, "w")?;
        let height = doc_number(doc, "h")?;
        let rect = Box4::parse(piece)?;
        let x = piece["ax"].as_f64()?;
        let y = piece["ay"].as_f64()?;
        if !(100. ..=16384.).contains(&width)
            || !(100. ..=16384.).contains(&height)
            || rect.w > width
            || rect.h > height
            || !(rect.x..=rect.x + rect.w).contains(&x)
            || !(rect.y..=rect.y + rect.h).contains(&y)
            || !(0. ..=width).contains(&x)
            || !(0. ..=height).contains(&y)
        {
            return None;
        }
        Some(Self {
            screen: [width, height],
            rect,
            anchor: [x, y],
            visible: piece["vis"] == true,
            saves: doc.get("saves")?.as_u64()?,
            editing: doc.get("open")?.as_bool()?,
        })
    }
}

// -------------------------------------------------------- ActionBar: the wings' plan

#[derive(Debug, PartialEq)]
pub struct Wings {
    pub version: Option<String>,
    pub width: f64,
    pub height: f64,
    pub slide: bool,
    pub shrink: f64,
    pub scale: f64,
    pub hud: Option<Box4>,
    pub pieces: BTreeMap<String, Box4>,
}

impl Wings {
    fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let width = doc_number(doc, "W").filter(|&width| width >= 100.)?;
        let height = doc_number(doc, "H").filter(|&height| height >= 100.)?;
        let plan = doc_object(doc, "p")?;
        let mut pieces = BTreeMap::new();
        for piece in ["dp", "fa", "pl", "pr", "zl", "zr"] {
            if let Some(rect) = piece_box(plan, piece) {
                pieces.insert(piece.to_owned(), rect);
            }
        }
        if !pieces.contains_key("dp") || !pieces.contains_key("fa") {
            return None;
        }
        Some(Self {
            version: doc_text(doc, "v", 8),
            width,
            height,
            slide: doc_whole(doc, "sl").unwrap_or(1) == 1,
            shrink: doc_number(doc, "k")
                .filter(|shrink| *shrink > 0.)
                .map(|shrink| shrink.clamp(0.5, 1.))
                .unwrap_or(1.),
            scale: doc_number(doc, "s")
                .filter(|scale| *scale > 0.)
                .unwrap_or(1.75),
            hud: doc_field(doc, "hud").and_then(Box4::centred),
            pieces,
        })
    }
}

fn piece_box(plan: &Map<String, Value>, piece: &str) -> Option<Box4> {
    Box4::centred(plan.get(piece)?)
}

fn replace(fields: &mut Map<String, Value>, key: &str, value: Option<Value>) -> bool {
    if fields.get(key) == value.as_ref() {
        return false;
    }
    if let Some(value) = value {
        fields.insert(key.into(), value);
    } else {
        fields.remove(key);
    }
    true
}

fn merge(fields: &mut Map<String, Value>, updates: Map<String, Value>) -> bool {
    let mut changed = false;
    for (key, value) in updates {
        if fields.get(&key) != Some(&value) {
            fields.insert(key, value);
            changed = true;
        }
    }
    changed
}

fn take_object(doc: &mut Map<String, Value>, key: &str) -> Option<Map<String, Value>> {
    match doc.remove(key)? {
        Value::Object(object) if !object.is_empty() => Some(object),
        _ => None,
    }
}

fn snapshot(
    doc: &mut Map<String, Value>,
    key: &str,
    valid: impl FnOnce(&Value) -> bool,
) -> Option<Value> {
    doc.remove(key).filter(Value::is_object).filter(valid)
}

fn has_bool(value: &Value, keys: &[&str]) -> bool {
    keys.iter().any(|key| value[*key].is_boolean())
}

fn nonempty_object(value: &Value) -> bool {
    value.as_object().is_some_and(|object| !object.is_empty())
}

fn has_name(value: Option<&Value>) -> bool {
    has_text(value, 240)
}

fn has_text(value: Option<&Value>, limit: usize) -> bool {
    value.and_then(Value::as_str).is_some_and(|name| {
        name.chars()
            .take(limit)
            .any(|c| c >= ' ' && c != '\u{7f}' && !c.is_whitespace())
    })
}

fn integer(value: &Value) -> Option<i128> {
    value
        .as_i64()
        .map(i128::from)
        .or_else(|| value.as_u64().map(i128::from))
}

fn count(value: Option<&Value>) -> Option<u64> {
    value?.as_u64().filter(|&n| n < 10_u64.pow(16))
}

fn positive_id(value: &Value) -> Option<u32> {
    u32::try_from(value.as_u64()?).ok().filter(|&id| id > 0)
}

fn number(value: Option<&Value>) -> Option<f64> {
    value?.as_f64().filter(|n| n.abs() < 1e16)
}

fn position(x: Option<&Value>, y: Option<&Value>) -> Option<(f64, f64)> {
    let (x, y) = (number(x)?, number(y)?);
    ((0. ..=1.).contains(&x) && (0. ..=1.).contains(&y)).then_some((x, y))
}

fn map_rect(rect: &Value) -> Option<(Value, f64, f64, f64, f64)> {
    let cont = rect.get("c")?;
    integer(cont)?;
    let (top, bottom, left, right) = (
        number(rect.get("t"))?,
        number(rect.get("b"))?,
        number(rect.get("l"))?,
        number(rect.get("r"))?,
    );
    (top > bottom && left > right).then(|| (cont.clone(), top, bottom, left, right))
}

fn recipe_matches(overview: &Value, book: &Value) -> bool {
    let owner = |value: &Value| value["who"].as_str().unwrap_or("").trim().to_owned();
    positive_id(&book["id"]).is_some_and(|id| {
        positive_id(&overview["open"]) == Some(id)
            && owner(overview) == owner(book)
            && (overview["foreign"].as_bool() == Some(true))
                == (book["foreign"].as_bool() == Some(true))
    })
}

fn talent_in_tree(tree: &Value, detail: &Value) -> bool {
    let Some(id) = positive_id(&detail["sel"]["id"]) else {
        return false;
    };
    if tree["use"].as_bool() == Some(false) {
        return false;
    }
    let school = positive_id(&detail["sch"]).filter(|&school| school <= 8);
    tree["nodes"].as_array().is_some_and(|nodes| {
        nodes.iter().take(512).any(|node| {
            positive_id(&node["id"]) == Some(id)
                && school.is_none_or(|school| {
                    positive_id(&node["g"]) == Some(school)
                        && tree["groups"]
                            .get(school as usize - 1)
                            .is_some_and(Value::is_object)
                })
        })
    })
}

pub struct WorldLog {
    tail: LogTail,
    assembler: WcbAssembler,
    started: std::time::SystemTime,
    pub world: World,
    pub status: String,
}

impl WorldLog {
    pub fn new(path: PathBuf) -> Self {
        Self {
            tail: LogTail::new(path),
            assembler: WcbAssembler::default(),
            started: std::time::SystemTime::now(),
            world: World::default(),
            status: String::new(),
        }
    }

    pub(crate) fn reclaim_session_padding(&mut self, file: File) {
        self.tail.padding = PaddingReclaim::new(file).ok();
    }

    /// Returns whether the world or its status needs a view refresh.
    pub fn poll(&mut self) -> bool {
        self.poll_with(|_| {})
    }

    pub fn poll_with(&mut self, observer: impl FnMut(LogObservation<'_>)) -> bool {
        let observer = std::cell::RefCell::new(observer);
        let read = self.tail.read();
        let mut changed = false;
        if read.restarted {
            observer.borrow_mut()(LogObservation::Restart);
            self.assembler = WcbAssembler {
                skip_line: read.skip_line,
                ..WcbAssembler::default()
            };
            changed |= self.world.reset(Session::Waiting);
        }
        if read.status.is_some() {
            observer.borrow_mut()(LogObservation::Invalidated);
            changed |= self.world.clear_live_controls();
        }
        let gap = std::cell::Cell::new(false);
        let now = std::time::SystemTime::now();
        self.assembler.feed(
            &read.chunk,
            |doc, line| {
                if read.status.is_none() {
                    observer.borrow_mut()(LogObservation::Document(&doc, line));
                }
                if gap.replace(false) {
                    changed |= self.world.clear_live_controls();
                }
                let live = if read.status.is_none()
                    && matches!(
                        doc.get("type").and_then(Value::as_str),
                        Some(
                            "full"
                                | "pos"
                                | "bagsctl"
                                | "prof"
                                | "facecast"
                                | "facecd"
                                | "holdcd"
                                | "trigcd"
                                | "castcd"
                                | "itemcd"
                        )
                    ) {
                    crate::input_controls::bags::live_publication(line, self.started, now).and_then(
                        |stamp| {
                            std::time::Instant::now().checked_sub(now.duration_since(stamp).ok()?)
                        },
                    )
                } else {
                    None
                };
                if doc.get("type").is_some_and(|kind| kind == "auras") {
                    self.world.aura_at =
                        Some(crate::input_controls::publication_time(line, now).unwrap_or(now));
                }
                changed |= self.world.accept(doc, live);
            },
            || {
                gap.set(true);
                observer.borrow_mut()(LogObservation::Invalidated);
            },
        );
        if gap.get() {
            changed |= self.world.clear_live_controls();
        }
        let status = read.status.unwrap_or_else(|| {
            let status = self.world.session.status();
            if self.assembler.gaps == 0 {
                status.into()
            } else {
                format!("{status} · Sequence gaps: {}", self.assembler.gaps)
            }
        });
        if self.status != status {
            self.status = status;
            changed = true;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{Seek, SeekFrom, Write};
    use std::sync::atomic::{AtomicU64, Ordering};

    use serde_json::json;

    use super::*;

    const PREFIX: &[u8] = b"10/21 20:00:55.592  [N][Lua] ";

    struct TestLog {
        directory: PathBuf,
        path: PathBuf,
    }

    impl TestLog {
        fn new() -> Self {
            static NEXT_ID: AtomicU64 = AtomicU64::new(0);
            loop {
                let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                let directory =
                    std::env::temp_dir().join(format!("armada-world-{}-{id}", std::process::id()));
                match fs::create_dir(&directory) {
                    Ok(()) => {
                        return Self {
                            path: directory.join("General.log"),
                            directory,
                        };
                    }
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("creating test log directory: {error}"),
                }
            }
        }

        fn reader(&self) -> WorldLog {
            WorldLog::new(self.path.clone())
        }

        fn append(&self, bytes: &[u8]) {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)
                .unwrap()
                .write_all(bytes)
                .unwrap();
        }

        fn send(&self, seq: u32, doc: Value) {
            self.append(&document(seq, doc));
        }
    }

    impl Drop for TestLog {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.directory).unwrap();
        }
    }

    fn frame(seq: u32, part: u32, total: u32, payload: &[u8]) -> Vec<u8> {
        let mut frame = PREFIX.to_vec();
        write!(frame, "WCB1|{seq}|{part}/{total}|").unwrap();
        frame.extend_from_slice(payload);
        frame.extend_from_slice(b"\r\n");
        frame
    }

    fn document(seq: u32, doc: Value) -> Vec<u8> {
        frame(seq, 1, 1, &serde_json::to_vec(&doc).unwrap())
    }

    fn decoded(assembler: &mut WcbAssembler, data: &[u8]) -> Vec<Value> {
        let mut docs = Vec::new();
        assembler.feed(data, |doc, _| docs.push(Value::Object(doc)), || {});
        docs
    }

    #[test]
    fn wings_follow_router_giveback_rearm_and_loading_without_erasing_bindings() {
        let log = TestLog::new();
        let mut reader = log.reader();
        let mut report = json!({"type":"padmap","m":{"dpad":{"ct":1,"aw":1},"fight":true,"combat":true,"sets":[]}});
        log.send(1, report.clone());
        assert!(reader.poll());
        assert_eq!(reader.world.fields["padmap"]["fight"], true);
        report["m"].as_object_mut().unwrap().remove("fight");
        log.send(2, report);
        assert!(reader.poll());
        assert_eq!(reader.world.fields["padmap"]["fight"], false);
        log.send(3, json!({"type":"facewatch","fight":true,"k":{"1":"ACT"}}));
        assert!(reader.poll());
        assert_eq!(reader.world.fields["padmap"]["fight"], true);
        log.send(4, json!({"type":"load","on":true}));
        assert!(reader.poll());
        assert!(reader.world.fields["padmap"]["fight"].is_null());
        assert!(reader.world.fields["padmap"]["dpad"].is_null());
        assert!(reader.world.fields["padmap"]["sets"].is_array());

        log.send(5, json!({"type":"padmap","m":{"dpad":{"ct":1,"aw":1}}}));
        assert!(reader.poll());
        assert!(!reader.poll());
        assert_eq!(reader.world.fields["padmap"]["dpad"]["aw"], 1);
        fs::remove_file(&log.path).unwrap();
        assert!(reader.poll());
        assert!(reader.world.fields["padmap"]["dpad"].is_null());
    }

    #[test]
    fn top_cast_keeps_partial_updates_but_clears_on_removal_or_bad_geometry() {
        let mut docs = Docs::default();
        let mut lay = json!({"type":"lay","v":"lay1","open":false,"saves":1,"w":1920,"h":1080,
            "p":[{"id":"cbar","c":8,"on":true,"m":true,"g":false,"vis":false,
                   "x":860,"y":720,"w":200,"h":50,"ax":960,"ay":745}]});
        assert!(docs.accept(lay.as_object().unwrap().clone()));
        assert!(!docs.cast_layout.unwrap().visible);
        let mut empty = json!({"type":"lay","v":"lay1","part":true,"p":[]});
        assert!(!docs.accept(empty.as_object().unwrap().clone()));
        assert_eq!(docs.cast_layout.unwrap().anchor, [960., 745.]);
        empty["part"] = json!(false);
        assert!(docs.accept(empty.as_object().unwrap().clone()));
        assert!(docs.cast_layout.is_none());
        assert!(docs.accept(lay.as_object().unwrap().clone()));
        lay["p"][0]["w"] = json!(2048);
        assert!(docs.accept(lay.as_object().unwrap().clone()));
        assert!(docs.cast_layout.is_none());
    }

    #[test]
    fn fixture_populates_home_and_rooms() {
        let log = TestLog::new();
        let mut reader = log.reader();
        assert!(reader.poll());
        assert_eq!(reader.status, "Waiting for WoW to create General.log");
        assert!(!reader.poll());

        log.append(include_bytes!(
            "../../.agents/skills/verify-armada/fixtures/world.log"
        ));
        assert!(reader.poll());
        assert!(reader.world.in_world);
        assert_eq!(reader.status, "Receiving WoW Companion data");
        let fields = &reader.world.fields;
        assert_eq!(fields["player"]["name"], "Proofrunner");
        assert_eq!(fields["map"]["subzone"], "Raven Hill");
        assert_eq!(fields["bags"]["items"][0]["name"], "Linen Cloth");
        assert_eq!(fields["party"]["m"][0]["n"], "Trailkeeper");
        assert_eq!(fields["quests"]["list"][0]["title"], "Deliver the Letter");
        assert_eq!(fields["chat"]["lines"][0]["text"], "Meet at the inn");
        assert_eq!(
            fields["calendar"]["months"][0]["ev"][0]["t"],
            "Patrol briefing"
        );
        assert!(!reader.poll());
    }

    #[test]
    fn professions_only_follow_a_live_transition_and_keep_own_closed_books() {
        let mut world = World::default();
        let now = Some(std::time::Instant::now());
        let overview = |who: &str, open: Option<u32>| {
            json!({"type":"prof","p":{"who":who,"open":open,"list":[{"id":165,"craft":true}]}})
                .as_object()
                .unwrap()
                .clone()
        };
        world.accept(overview("Test-Realm", Some(165)), None);
        assert!(!world.profession_opened);
        world.accept(overview("Test-Realm", None), now);
        world.accept(
            json!({"type":"profrec","p":{"who":"Test-Realm","id":165,"r":[{"id":10}]}})
                .as_object()
                .unwrap()
                .clone(),
            now,
        );
        world.accept(overview("Test-Realm", Some(165)), now);
        assert!(std::mem::take(&mut world.profession_opened));
        assert_eq!(world.fields["recipes"]["r"][0]["id"], 10);
        world.accept(overview("Test-Realm", Some(165)), now);
        assert!(!world.profession_opened);
        world.accept(overview("Test-Realm", None), now);
        assert!(world.fields["recipes"].is_null());
        assert_eq!(world.last_books[&165]["r"][0]["id"], 10);
        world.accept(overview("Other-Realm", Some(165)), now);
        assert!(!world.profession_opened);
        assert!(world.last_books.is_empty());
    }

    #[test]
    fn only_fresh_router_reports_charge_the_current_session() {
        use std::time::{Duration, SystemTime};
        let log = TestLog::new();
        let mut reader = log.reader();
        let now = SystemTime::now() - Duration::from_secs(1);
        reader.started = now - Duration::from_secs(1);
        let send = |seq, at, doc: Value| {
            let local = crate::input_controls::test_timestamp(at);
            log.append(format!("{local}WCB1|{seq}|1/1|{doc}\r\n").as_bytes());
        };
        let keep = json!({"type":"facecast","hk":"keep","pos":6,"lay":"bare","need":4});
        send(1, now - Duration::from_secs(2), keep.clone());
        reader.poll();
        assert!(reader.world.docs.holds.charge(0, 5).is_none());
        send(2, now, keep);
        send(3, now, json!({"type":"holdcd","k":{"bare:6":{"l":5}}}));
        send(
            4,
            now,
            json!({"type":"facecd","k":{"6":{"l":1,"g":true},"5":{"l":8}}}),
        );
        reader.poll();
        let holds = &reader.world.docs.holds;
        assert!(holds.charge(0, 5).is_some());
        assert!(holds.hold_cd(0, 5).is_some());
        assert!(holds.hold_cd(1, 5).is_none());
        assert!(holds.action_cd(0, 5, &Value::Null, true).is_none());
        assert!(holds.action_cd(0, 4, &Value::Null, true).is_some());
        send(5, now, json!({"type":"load"}));
        reader.poll();
        assert_eq!(reader.world.docs.holds, holds::Holds::default());
    }

    #[test]
    fn bag_refresh_keeps_display_data_only_for_current_items_and_clears_sale_context() {
        let mut world = World::default();
        let mut send = |doc: Value| {
            world.accept(
                doc.as_object().unwrap().clone(),
                Some(std::time::Instant::now()),
            );
            world.fields["bags"].clone()
        };
        send(
            json!({"type":"full","bags":{"ctx":"merchant","de":{},"items":[
                {"bag":0,"slot":1,"id":10,"name":"Potion","count":5,"icon":91,"cls":0,
                 "use":true,"locked":true,"quality":1,"qstart":true,"equip":"INVTYPE_BAG"},
                {"bag":0,"slot":2,"id":11,"name":"Cloth","icon":90},
                {"bag":0,"slot":3,"id":10,"count":1,"pending":true,"sub":1}
            ]}}),
        );
        let partial = send(json!({"type":"pos","bags":{"money":2}}));
        assert_eq!(partial["ctx"], "merchant");
        let updated = send(json!({"type":"full","bags":{"items":[
            {"bag":0,"slot":1,"id":12},{"bag":0,"slot":2,"id":10,"pending":true,"count":2}
        ]}}));
        assert_eq!(
            updated["items"],
            json!([
                {"bag":0,"slot":1,"id":12},
                {"bag":0,"slot":2,"id":10,"pending":true,"count":2,"name":"Potion","icon":91,"cls":0,"sub":1}
            ])
        );
        assert!(updated["ctx"].is_null() && updated["de"].is_null());
        send(json!({"type":"full","bags":{"items":[]}}));
        let returned = send(json!({"type":"full","bags":{"items":[{"id":10}]}}));
        assert!(returned["items"][0]["name"].is_null());
        send(json!({"type":"full","bags":{"items":[{"id":10,"name":"Changed"}]}}));
        send(json!({"type":"hello"}));
        let fresh = send(json!({"type":"full","bags":{"items":[{"id":10}]}}));
        assert!(fresh["items"][0]["name"].is_null());
    }

    #[test]
    fn home_bag_tip_expires_with_the_inventory_but_survives_a_money_update() {
        let log = TestLog::new();
        let mut reader = log.reader();
        log.send(
            1,
            json!({"type":"full","bags":{"items":[],"htip":{"id":101},"mv":{"b":10}}}),
        );
        log.send(2, json!({"type":"pos","bags":{"money":2}}));
        assert!(reader.poll());
        assert_eq!(reader.world.fields["bags"]["htip"]["id"], 101);
        log.send(3, json!({"type":"pos","bags":{"items":[]}}));
        assert!(reader.poll());
        assert!(reader.world.fields["bags"]["htip"].is_null());
        assert!(reader.world.fields["bags"]["mv"].is_null());
    }

    #[test]
    fn bag_controller_modes_follow_the_current_log_without_replacing_inventory() {
        use std::time::{Duration, SystemTime};

        let log = TestLog::new();
        let mut reader = log.reader();
        let now = SystemTime::now() - Duration::from_secs(1);
        reader.started = now - Duration::from_secs(2);
        let local = crate::input_controls::test_timestamp(now);
        let send = |seq, doc: Value| {
            log.append(format!("{local}WCB1|{seq}|1/1|{doc}\r\n").as_bytes());
        };
        log.send(
            1,
            json!({"type":"full","player":{"name":"Player"},"bags":{
            "items":[{"bag":0,"slot":1,"id":10,"name":"Cloth"}],
            "ctl":{"on":true,"mode":"destroy","seq":1,"sid":2}}}),
        );
        reader.poll();
        assert!(reader.world.fields["bagsctl"].is_null());
        assert!(!reader.world.live_bags);
        assert_eq!(reader.world.fields["bags"]["items"][0]["id"], 10);

        send(
            2,
            json!({"type":"full","bags":{"items":[{"bag":0,"slot":1,"id":20}],
            "ctl":{"on":true,"mode":"grid","seq":2,"sid":2}}}),
        );
        send(
            3,
            json!({"type":"bagsctl","ctl":{"on":true,"mode":"destroy","seq":3,"sid":2,
            "dest":{"bag":0,"slot":1},"itemId":20}}),
        );
        send(
            4,
            json!({"type":"full","bags":{"money":5,"ctl":{"on":true,"mode":"grid","sid":2,"seq":2}}}),
        );
        reader.poll();
        assert!(reader.world.live_bags);
        assert_eq!(reader.world.fields["bagsctl"]["mode"], "destroy");
        assert_eq!(reader.world.fields["bagsctl"]["itemId"], 20);
        assert_eq!(reader.world.fields["bags"]["items"][0]["id"], 20);

        send(5, json!({"type":"load","on":true}));
        reader.poll();
        assert!(reader.world.fields["bagsctl"].is_null());
        assert!(!reader.world.live_bags);
        assert_eq!(reader.world.fields["bags"]["items"][0]["id"], 20);
    }

    #[test]
    fn prefixed_fragments_decode_out_of_order_and_across_utf8_boundaries() {
        let mut assembler = WcbAssembler::default();
        let first = frame(80, 1, 2, b"{\"name\":\"Gr\xc3\xbc");
        let cut = first.iter().position(|&byte| byte == 0xc3).unwrap() + 1;
        assert!(decoded(&mut assembler, &first[..cut]).is_empty());
        assert!(decoded(&mut assembler, &first[cut..]).is_empty());
        assert!(decoded(&mut assembler, b"WCB1|pad|xxx\nWCB1|probe900|xxx|END\n").is_empty());
        assert!(decoded(&mut assembler, &frame(83, 2, 2, b"\"second\"}")).is_empty());
        assert_eq!(
            decoded(&mut assembler, &frame(82, 1, 2, b"{\"name\":")),
            [json!({"name": "second"})]
        );
        let mut second = vec![0];
        second.extend(frame(81, 2, 2, b"ne|wald\"}"));
        assert_eq!(
            decoded(&mut assembler, &second),
            [json!({"name": "Grüne|wald"})]
        );
        assert_eq!(
            decoded(&mut assembler, &frame(84, 1, 1, b"{\"name\":\"\xff\"}")),
            [json!({"name": "\u{fffd}"})]
        );
    }

    #[test]
    fn framing_limits_and_invalid_records_leave_later_documents_readable() {
        let mut assembler = WcbAssembler::default();
        assert!(decoded(&mut assembler, &vec![b'x'; MAX_LINE_BYTES + 1]).is_empty());
        assert!(decoded(&mut assembler, &document(1, json!({"discard": true}))).is_empty());
        for (seq, part, total) in [(2, 0, 1), (3, 1, 9999), (0, 2, 2), (2_147_483_648, 1, 1)] {
            assert!(decoded(&mut assembler, &frame(seq, part, total, b"{}")).is_empty());
        }
        assert!(decoded(&mut assembler, &frame(2, 1, 1, b"[]")).is_empty());
        assert!(decoded(&mut assembler, &frame(3, 1, 1, b"broken json")).is_empty());

        for seq in (5..=5 + 2 * MAX_PENDING as u32).step_by(2) {
            assert!(decoded(&mut assembler, &frame(seq, 1, 2, b"{\"name\":")).is_empty());
        }
        assert!(decoded(&mut assembler, &frame(6, 2, 2, b"\"evicted\"}")).is_empty());
        assert_eq!(
            decoded(
                &mut assembler,
                &frame(6 + 2 * MAX_PENDING as u32, 2, 2, b"\"kept\"}")
            ),
            [json!({"name": "kept"})]
        );

        let payload = vec![b' '; MAX_LINE_BYTES / 2];
        let total = (MAX_DOCUMENT_BYTES / payload.len() + 2) as u32;
        for part in 1..=total {
            let bytes = if part == total { b"{}" } else { &payload[..] };
            assert!(decoded(&mut assembler, &frame(100 + part, part, total, bytes)).is_empty());
        }
        assert_eq!(
            decoded(&mut assembler, &document(2000, json!({"type": "hello"}))),
            [json!({"type": "hello"})]
        );
        assert!(decoded(&mut assembler, &frame(8, 2, 2, b"\"cleared\"}")).is_empty());
    }

    #[test]
    fn session_records_reset_state_and_bye_latches_until_hello() {
        let log = TestLog::new();
        let mut reader = log.reader();
        log.send(
            1,
            json!({"type": "full", "player": {"name": "Old", "zone": "Duskwood"}}),
        );
        log.send(
            2,
            json!({"type": "spells", "s": {"lines": [], "items": [{"n": "Attack"}]}}),
        );
        log.append(&frame(3, 1, 2, b"{\"type\":\"party\",\"p\":"));
        assert!(reader.poll());
        assert!(reader.world.in_world);
        assert_eq!(reader.world.fields["map"]["zone"], "Duskwood");
        assert_eq!(reader.world.fields["spellbook"]["items"][0]["n"], "Attack");

        log.send(5, json!({"type": "bye"}));
        log.send(6, json!({"type": "full", "player": {"name": "Stale"}}));
        log.send(7, json!({"type": "macros", "m": {"ready": true}}));
        assert!(reader.poll());
        assert_eq!(
            reader.status,
            "Logged out. Waiting for a character. · Sequence gaps: 1"
        );
        assert!(!reader.world.in_world);
        assert_eq!(reader.world.fields, json!({}));

        log.send(1, json!({"type": "hello"}));
        log.send(
            2,
            json!({"type": "character", "c": {"who": {"name": "New"}}}),
        );
        log.append(&frame(4, 2, 2, b"{\"m\":[{\"n\":\"Old party\"}]}}"));
        assert!(reader.poll());
        assert!(reader.world.in_world);
        assert_eq!(reader.world.fields["character"]["who"]["name"], "New");
        assert!(reader.world.fields["party"].is_null());
        assert!(reader.world.fields["spellbook"].is_null());
    }

    #[test]
    fn truncation_replacement_and_disappearance_clear_the_previous_log() {
        let log = TestLog::new();
        let mut reader = log.reader();
        log.send(1, json!({"type": "party", "p": {"m": [{"n": "Alyssa"}]}}));
        log.append(&frame(2, 1, 2, b"{\"old\":"));
        assert!(reader.poll());
        assert_eq!(reader.world.fields["party"]["m"][0]["n"], "Alyssa");

        let mut regrown = b"new game\n".repeat(100);
        regrown.extend(document(
            1,
            json!({"type": "full", "player": {"name": "Élodie"}}),
        ));
        fs::write(&log.path, regrown).unwrap();
        assert!(reader.poll());
        assert!(reader.world.in_world);
        assert_eq!(reader.world.fields["player"]["name"], "Élodie");
        assert!(reader.world.fields["party"].is_null());

        let replacement = log.path.with_extension("next");
        let quests = json!({"type": "quests", "q": {"list": [{"title": "The Night Watch"}]}});
        fs::write(&replacement, document(1, quests)).unwrap();
        fs::rename(replacement, &log.path).unwrap();
        assert!(reader.poll());
        assert!(!reader.world.in_world);
        assert_eq!(
            reader.world.fields["quests"]["list"][0]["title"],
            "The Night Watch"
        );
        assert!(reader.world.fields["player"].is_null());

        fs::remove_file(&log.path).unwrap();
        assert!(reader.poll());
        assert_eq!(reader.status, "Waiting for WoW to create General.log");
        assert_eq!(reader.world.fields, json!({}));
    }

    #[test]
    fn idle_poll_reads_a_same_size_rewrite_and_later_append() {
        let log = TestLog::new();
        let mut reader = log.reader();
        let original = document(1, json!({"type": "full", "player": {"name": "Élodie"}}));
        let replacement = document(1, json!({"type": "full", "player": {"name": "Andréa"}}));
        assert_eq!(original.len(), replacement.len());
        log.append(&original);
        assert!(reader.poll());
        assert_eq!(reader.world.fields["player"]["name"], "Élodie");
        assert!(!reader.poll());

        fs::write(&log.path, replacement).unwrap();
        assert!(reader.poll());
        assert_eq!(reader.world.fields["player"]["name"], "Andréa");
        log.send(2, json!({"type": "quests", "q": {"list": []}}));
        assert!(reader.poll());
        assert_eq!(reader.world.fields["quests"]["list"], json!([]));
        assert!(!reader.poll());
    }

    #[test]
    fn backlog_skips_its_first_partial_line_and_bounds_each_read() {
        let log = TestLog::new();
        let mut stream = File::create(&log.path).unwrap();
        stream.seek(SeekFrom::Start(512)).unwrap();
        stream.write_all(b"engine prefix").unwrap();
        stream
            .write_all(&document(1, json!({"type": "party", "p": {"m": []}})))
            .unwrap();
        stream
            .write_all(&document(
                2,
                json!({"type": "full", "player": {"name": "Current"}}),
            ))
            .unwrap();
        stream
            .seek(SeekFrom::Start(530 + READ_BYTES as u64))
            .unwrap();
        stream.write_all(b"\n").unwrap();
        stream
            .write_all(&document(3, json!({"type": "quests", "q": {"list": []}})))
            .unwrap();
        stream.set_len(530 + BACKLOG_BYTES).unwrap();

        let mut reader = log.reader();
        assert!(reader.poll());
        assert_eq!(reader.world.fields["player"]["name"], "Current");
        assert!(reader.world.fields["party"].is_null());
        assert!(reader.world.fields["quests"].is_null());
        assert!(reader.poll());
        assert_eq!(reader.world.fields["quests"]["list"], json!([]));
    }

    fn padding_batch(bytes: usize) -> Vec<u8> {
        let mut line = PREFIX.to_vec();
        line.extend_from_slice(b"WCB1|pad|");
        line.extend_from_slice(&[b'x'; 500]);
        line.extend_from_slice(b"\r\n");
        line.repeat(bytes.div_ceil(line.len()))
    }

    fn poll_through(reader: &mut WorldLog, bytes: usize) {
        for _ in 0..bytes.div_ceil(READ_BYTES) + 2 {
            reader.poll();
        }
    }

    #[test]
    fn session_reclaims_only_consumed_padding_and_keeps_fragmented_records() {
        let log = TestLog::new();
        let previous = padding_batch(64 * 1024);
        log.append(&previous);
        let mut reader = log.reader();
        reader.reclaim_session_padding(open_session_log(&log.path).unwrap());
        reader.poll();

        let mut records = frame(1, 1, 2, b"{\"type\":\"full\",\"player\":");
        let mut fake_pad = PREFIX.to_vec();
        fake_pad.extend_from_slice(b"engine WCB1|pad|");
        fake_pad.extend_from_slice(&[b'x'; 500]);
        fake_pad.extend_from_slice(b"\r\n");
        records.extend_from_slice(&fake_pad.repeat(32));
        log.append(&records);
        let pad = padding_batch(768 * 1024);
        log.append(&pad);
        let engine = b"engine record after a pad burst\r\n";
        log.append(engine);
        let suffix = padding_batch(BACKLOG_BYTES as usize + READ_BYTES);
        log.append(&suffix);
        let finish = frame(2, 2, 2, b"{\"name\":\"After punch\"}}");
        log.append(&finish[..finish.len() / 2]);
        let original = fs::read(&log.path).unwrap();
        let file = File::open(&log.path).unwrap();
        file.sync_all().unwrap();
        let before = file.metadata().unwrap().blocks();

        let mut standalone = log.reader();
        poll_through(&mut standalone, original.len());
        assert_eq!(fs::read(&log.path).unwrap(), original);
        poll_through(&mut reader, original.len());

        let after = fs::read(&log.path).unwrap();
        let pad_start = previous.len() + records.len();
        let pad_end = pad_start + pad.len();
        assert_eq!(after.len(), original.len());
        assert_eq!(&after[..pad_start], &original[..pad_start]);
        assert_eq!(&after[pad_end..pad_end + engine.len()], engine);
        assert_eq!(
            &after[after.len() - BACKLOG_BYTES as usize - 1..],
            &original[original.len() - BACKLOG_BYTES as usize - 1..]
        );
        assert!(after[pad_start..pad_end].contains(&0));
        assert_eq!(after[pad_end - 1], b'\n');
        file.sync_all().unwrap();
        let remaining = file.metadata().unwrap().blocks();
        eprintln!("Allocated 512-byte blocks: {before} before, {remaining} after");
        assert!(before > remaining);

        log.append(&finish[finish.len() / 2..]);
        assert!(reader.poll());
        assert_eq!(reader.world.fields["player"]["name"], "After punch");
        assert!(!reader.status.contains("Sequence gaps"));
    }

    #[test]
    fn padding_reclaim_retires_on_rotation_or_same_inode_rewrite() {
        let payload = padding_batch(BACKLOG_BYTES as usize + READ_BYTES * 2);
        for rotate in [false, true] {
            let log = TestLog::new();
            log.append(b"session start\n");
            let mut reader = log.reader();
            reader.reclaim_session_padding(open_session_log(&log.path).unwrap());
            reader.poll();
            log.append(&payload[..READ_BYTES]);
            reader.poll();

            let old = log.path.with_extension("old");
            let before = fs::read(&log.path).unwrap();
            if rotate {
                fs::rename(&log.path, &old).unwrap();
            }
            let mut replacement = vec![b'!'; READ_BYTES * 2];
            replacement.push(b'\n');
            replacement.extend_from_slice(&payload);
            fs::write(&log.path, &replacement).unwrap();
            poll_through(&mut reader, replacement.len());
            assert_eq!(fs::read(&log.path).unwrap(), replacement);
            if rotate {
                assert_eq!(fs::read(old).unwrap(), before);
            }
        }
    }

    #[test]
    fn refused_hole_punch_leaves_the_log_intact_and_disables_reclaim() {
        let log = TestLog::new();
        log.append(b"session start\n");
        let mut reader = log.reader();
        reader.reclaim_session_padding(open_session_log(&log.path).unwrap());
        reader.poll();
        log.append(&padding_batch(BACKLOG_BYTES as usize + READ_BYTES * 4));
        let original = fs::read(&log.path).unwrap();
        while reader.tail.offset < BACKLOG_BYTES + 1 + (READ_BYTES as u64 * 2) {
            reader.poll();
        }
        let mut calls = 0;
        reader
            .tail
            .reclaim_padding(&fs::metadata(&log.path).unwrap(), |_, _, _| {
                calls += 1;
                Err(io::Error::from_raw_os_error(libc::EOPNOTSUPP))
            });
        assert_eq!(calls, 1);
        poll_through(&mut reader, original.len());
        assert_eq!(fs::read(&log.path).unwrap(), original);
    }

    #[test]
    fn full_and_incremental_payloads_keep_independent_state() {
        let log = TestLog::new();
        let mut reader = log.reader();
        log.send(1, json!({"type": "full", "player": {"name": "Élodie"},
            "map": {"mapID":47,"zone":"Duskwood","x":0.2,"y":0.6,"facing":0.5,
                    "cont":0,"wx":-103,"wy":205,"rect":{"c":0,"t":300,"b":100,"l":400,"r":200},
                    "pois":[{"x":0.21,"y":0.63}]},
            "bags": {"money":13421,"free":10,"total":26,"items":[{"name":"Linen Cloth","count":7}]},
            "equipped": {"slots":[{"id":42}]},
            "actionbar":{"hud":{"ok":true,"L":{"lt":[{"p":2,"n":"Heal"}]}}}
        }));
        log.send(
            2,
            json!({"type": "full", "bags": {"money": 0}, "actionbar": {
                "hudS": {"c": true, "g": 100}, "activeLayer": "lt"
            }}),
        );
        log.send(
            3,
            json!({"type": "pos", "map": {"mapID": 47, "x": 0.25, "y": 0.75}}),
        );
        log.send(
            4,
            json!({"type": "character", "c": {"who": {"name": "Élodie"}, "st": []}}),
        );
        log.send(
            5,
            json!({"type": "character", "c": {"xp": {"show": true, "cur": 10,"max": 40}}}),
        );
        log.send(
            6,
            json!({"type": "padmap", "m": {"sets": [], "dpad":{"on":true,"d":{"1":"map"}}}}),
        );
        log.send(
            7,
            json!({"type": "castbar", "e":[{"s":1,"n":"Fireball"}], "f":[], "show":1}),
        );
        log.send(8, json!({"type": "sradial", "r": {"list":[]}}));
        log.send(9, json!({"type": "partycfg", "c": {"sets": []}}));
        log.send(10, json!({"type": "pvp", "pvp": {"honor": 3}}));
        assert!(reader.poll());
        let fields = &reader.world.fields;
        assert_eq!(fields["player"]["name"], "Élodie");
        assert_eq!(fields["map"]["x"], 0.25);
        assert_eq!(fields["map"]["wx"], 150.0);
        assert_eq!(fields["map"]["wy"], 350.0);
        assert_eq!(fields["map"]["pois"][0]["x"], 0.21);
        assert_eq!(fields["bags"]["money"], 0);
        assert_eq!(fields["bags"]["free"], 10);
        assert_eq!(fields["bags"]["items"][0]["count"], 7);
        assert_eq!(fields["equipped"]["slots"][0]["id"], 42);
        assert_eq!(fields["actionbar"]["hud"]["L"]["lt"][0]["n"], "Heal");
        assert_eq!(fields["actionbar"]["hudS"]["g"], 100);
        assert_eq!(fields["actionbar"]["activeLayer"], "lt");
        assert_eq!(fields["character"]["who"]["name"], "Élodie");
        assert_eq!(fields["character"]["xp"]["cur"], 10);
        assert_eq!(fields["padmap"]["dpad"]["d"]["1"], "map");
        assert_eq!(fields["castbar"]["e"][0]["n"], "Fireball");
        assert_eq!(fields["sradial"]["list"], json!([]));
        assert_eq!(fields["partycfg"]["sets"], json!([]));
        assert_eq!(fields["pvp"]["honor"], 3);

        log.send(
            11,
            json!({"type": "pos", "map": {"mapID": 49, "zone": "Redridge Mountains"}}),
        );
        log.send(
            12,
            json!({"type": "full", "actionbar": {"activeLayer": [], "hud": {}}}),
        );
        assert!(reader.poll());
        let fields = &reader.world.fields;
        assert_eq!(fields["map"]["zone"], "Redridge Mountains");
        for field in ["x", "rect", "wx", "pois", "facing"] {
            assert!(fields["map"][field].is_null());
        }
        assert_eq!(fields["actionbar"]["activeLayer"], "lt");
        assert_eq!(fields["actionbar"]["hud"]["ok"], true);
    }

    #[test]
    fn shoulder_layer_packets_keep_the_existing_hud_layout() {
        let log = TestLog::new();
        let mut reader = log.reader();
        let hud = json!({"ok": true, "hidden": true, "L": {"sc": [{"p": 7, "k": "fixed"}]}});
        log.send(
            1,
            json!({"type": "full", "actionbar": {"hud": hud, "hudS": {"bu": 1}}}),
        );
        for (sequence, layer) in [(2, "fr"), (3, "ho"), (4, "sc"), (5, "n")] {
            log.send(
                sequence,
                json!({"type": "full", "actionbar": {"activeLayer": layer}}),
            );
            assert!(reader.poll());
            let bar = &reader.world.fields["actionbar"];
            assert_eq!(bar["activeLayer"], layer);
            assert_eq!(bar["hud"], hud);
            assert_eq!(bar["hudS"]["bu"], 1);
        }
    }

    #[test]
    fn chat_merges_and_trims_sorted_deltas_and_tracks_new_sessions() {
        let log = TestLog::new();
        let mut reader = log.reader();
        let lines: Vec<_> = (1..=165)
            .rev()
            .map(|i| json!({"i": i, "text": "message"}))
            .collect();
        log.send(
            1,
            json!({"type": "chat", "chat": {"s":"first", "lines":lines}}),
        );
        log.send(
            2,
            json!({"type": "chat", "chat": {"s":"first", "lines":[
                {"i":7,"text":"Edited"},{"i":166,"text":"Newest"},{"i":164,"text":"     "},
                {"i":"7","text":"Invalid"}
            ]}}),
        );
        assert!(reader.poll());
        let lines = reader.world.fields["chat"]["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 160);
        assert_eq!(lines.first().unwrap()["i"], 7);
        assert_eq!(lines.first().unwrap()["text"], "Edited");
        assert_eq!(lines.last().unwrap()["text"], "Newest");
        assert_eq!(lines[157]["text"], "message");
        log.send(3, json!({"type": "chat", "chat":{"s":2,"lines":[]}}));
        assert!(reader.poll());
        assert_eq!(reader.world.fields["chat"]["lines"], json!([]));
    }

    #[test]
    fn social_subviews_replace_stale_rows_even_while_loading() {
        let log = TestLog::new();
        let mut reader = log.reader();
        log.send(1, json!({"type":"social","v":"so17","k":"allies","s":{"on":true,"ready":true,"list":[{"n":"Scout"}]}}));
        log.send(2, json!({"type":"social","v":"so17","k":"requests","s":{"n":1,"list":[{"rk":8,"days":1}]}}));
        assert!(reader.poll());
        assert_eq!(
            reader.world.fields["social"]["allies"]["list"][0]["n"],
            "Scout"
        );
        log.send(
            3,
            json!({"type":"social","v":"so17","k":"allies","s":{"on":true,"ready":false}}),
        );
        assert!(reader.poll());
        assert!(reader.world.fields["social"]["allies"]["list"].is_null());
        assert_eq!(
            reader.world.fields["social"]["requests"]["list"][0]["rk"],
            8
        );
        log.send(
            4,
            json!({"type":"social","v":"so17","k":"requests","s":{"n":0,"list":[]}}),
        );
        assert!(reader.poll());
        assert_eq!(reader.world.fields["social"]["requests"]["list"], json!([]));
    }

    #[test]
    fn room_records_join_and_replace_by_their_independent_keys() {
        let log = TestLog::new();
        let mut reader = log.reader();
        let overview = json!({"who":"Jules-Realm","open":164,"sel":9,"list":[{"id":164}]});
        log.send(
            1,
            json!({"type":"profrec","p":{"who":"Jules-Realm","id":164,"r":[{"id":9}]}}),
        );
        assert!(reader.poll());
        assert!(reader.world.fields["recipes"].is_null());
        log.send(2, json!({"type":"prof","p":overview}));
        let tree = json!({"kind":"class","cfg":70,"tree":1,"g":1,
            "groups":[{"n":"Holy"},{"n":"Protection"}],"nodes":[{"id":100,"g":2}]});
        log.send(3, json!({"type":"talents","t":tree}));
        log.send(
            4,
            json!({"type":"talentsel","sch":2,"sel":{"id":100,"d":"Current rank"}}),
        );
        log.send(
            5,
            json!({"type":"gf","g":{"search":{"res":[{"acts":[22]}]},"on":true}}),
        );
        log.send(
            6,
            json!({"type":"gfcat","c":{"cats":[{"acts":[{"id":22,"n":"Ragefire Chasm"}]}]}}),
        );
        log.send(
            7,
            json!({"type":"social","k":"friends","s":{"list":[{"n":"Tess"}]}}),
        );
        log.send(
            8,
            json!({"type":"social","k":"guild","s":{"inGuild":true,"list":[{"n":"Val"}]}}),
        );
        log.send(
            9,
            json!({"type":"macros","m":{"tab":"c","cells":[{"n":"Hello"}]}}),
        );
        log.send(
            10,
            json!({"type":"calendar","c":{"months":[{"y":2026,"m":12,"n":31}]}}),
        );
        log.send(
            11,
            json!({"type":"party","p":{"on":true,"m":[{"n":"Val"}]}}),
        );
        log.send(12, json!({"type":"partybox","b":2}));
        assert!(reader.poll());

        let fields = &reader.world.fields;
        assert_eq!(fields["recipes"]["r"][0]["id"], 9);
        assert_eq!(fields["talentsel"]["sel"]["d"], "Current rank");
        assert_eq!(fields["groupfinder"]["search"]["res"][0]["acts"][0], 22);
        assert_eq!(
            fields["groupcatalogue"]["cats"][0]["acts"][0]["n"],
            "Ragefire Chasm"
        );
        assert_eq!(fields["social"]["friends"]["list"][0]["n"], "Tess");
        assert_eq!(fields["social"]["guild"]["list"][0]["n"], "Val");
        assert_eq!(fields["macros"]["cells"][0]["n"], "Hello");
        assert_eq!(fields["party"]["box"], 2);

        log.send(
            13,
            json!({"type":"prof","p":{"who":"Someone else","open":164,"list":[]}}),
        );
        log.send(
            14,
            json!({"type":"talents","t":{"kind":"class","use":false,"unlock":9}}),
        );
        log.send(
            15,
            json!({"type":"social","k":"guild","s":{"inGuild":true,"hidden":true}}),
        );
        log.send(
            16,
            json!({"type":"calendar","c":{"secret":true,"now":{"y":2026,"m":12,"d":7}}}),
        );
        log.send(17, json!({"type":"party","p":{"on":false,"m":[]}}));
        log.send(18, json!({"type":"partybox","b":5}));
        assert!(reader.poll());
        let fields = &reader.world.fields;
        assert!(fields["recipes"].is_null());
        assert!(fields["talentsel"].is_null());
        assert_eq!(fields["talents"]["unlock"], 9);
        assert_eq!(fields["social"]["friends"]["list"][0]["n"], "Tess");
        assert_eq!(fields["social"]["guild"]["hidden"], true);
        assert!(fields["social"]["guild"]["list"].is_null());
        assert_eq!(fields["calendar"]["months"][0]["n"], 31);
        assert_eq!(fields["calendar"]["secret"], true);
        assert_eq!(fields["calendar"]["now"]["d"], 7);
        assert!(fields["party"]["box"].is_null());
    }

    #[test]
    fn set_529_character_documents_read_and_replace_auras_and_the_meter() {
        let log = TestLog::new();
        let mut reader = log.reader();
        let auras_doc = json!({"type": "auras", "v": "a10", "full": true, "lock": true, "now": 10.5,
            "sec": {"secret": true, "threw": false},
            "b": [{"id": 11, "x": 1, "n": "Blessing of Kings", "i": 5, "s": 3, "sp": 99,
                   "dur": 1800, "exp": 1810.5, "me": true, "k": "flask", "slot": 8,
                   "tip": ["First line", "\u{1}", "Second line"]}],
            "d": [{"id": 12, "n": "Rend", "t": "Bleed", "me": false}],
            "e": [{"slot": 16, "i": 7, "s": 2, "exp": 30.0}]});
        log.send(1, auras_doc.clone());
        log.send(
            2,
            json!({"type": "dmeter", "v": "d5", "st": "done", "dur": 42, "hid": 1,
                "me": {"d": 900, "t": 5400, "hd": 120, "ht": 700, "r": 2, "n": 5},
                "g": [{"r": 1, "n": "Tank", "c": "WARRIOR", "d": 1200, "t": 7200, "s": 30},
                      {"r": 2, "n": "Me", "c": "MAGE", "d": 900, "t": 5400, "me": true, "s": 22}],
                "h": [{"r": 1, "n": "Healer", "c": "PRIEST", "d": 300, "t": 1800}]}),
        );
        assert!(reader.poll());
        let auras = reader.world.docs.auras.as_ref().unwrap();
        assert_eq!(auras.version.as_deref(), Some("a10"));
        assert!(auras.full && auras.locked && auras.secret);
        assert_eq!(auras.now, Some(10.5));
        assert_eq!(auras.buffs.len(), 1);
        assert_eq!(auras.buffs[0].stacks, Some(3));
        assert_eq!(auras.buffs[0].mine, Some(true));
        assert_eq!(auras.buffs[0].slot, Some(8));
        assert_eq!(auras.buffs[0].tip, ["First line", "Second line"]);
        assert_eq!(auras.buffs[0].kind.as_deref(), Some("flask"));
        assert_eq!(auras.debuffs[0].dispel.as_deref(), Some("Bleed"));
        assert_eq!(auras.enchants[0].slot, Some(16));
        assert_eq!(auras.enchants[0].charges, Some(2));

        let meter = reader.world.docs.damage.as_ref().unwrap();
        assert_eq!(meter.state, MeterState::Done);
        assert_eq!(meter.damage.len(), 2);
        assert!(meter.damage[1].mine);
        assert_eq!(meter.damage[0].share, Some(30));
        assert_eq!(meter.healing[0].per_second, 300);
        assert_eq!(meter.me.as_ref().unwrap().place, Some(2));
        assert_eq!(meter.seconds, Some(42));
        assert_eq!(meter.hidden, 1);

        // A re-send of the same document changes nothing; a document that does
        // not read leaves the model alone.
        log.send(3, auras_doc);
        log.send(4, json!({"type": "dmeter", "st": "bogus"}));
        assert!(!reader.poll());
        assert_eq!(
            reader.world.docs.damage.as_ref().unwrap().state,
            MeterState::Done
        );

        log.send(
            5,
            json!({"type": "dmeter", "st": "fight", "me": {"r": 1, "n": 1}}),
        );
        log.send(
            6,
            json!({"type": "auras", "v": "a10", "d": [{"id": 12, "n": "Rend"}]}),
        );
        assert!(reader.poll());
        assert_eq!(
            reader.world.docs.damage.as_ref().unwrap().state,
            MeterState::Fight
        );
        let auras = reader.world.docs.auras.as_ref().unwrap();
        assert!(auras.buffs.is_empty() && auras.enchants.is_empty());
    }

    #[test]
    fn set_529_interact_documents_read_dialogs_rolls_and_open_windows() {
        let log = TestLog::new();
        let mut reader = log.reader();
        log.send(
            1,
            json!({"type": "dialogs", "dv": "d37", "mode": "pad", "touch": true, "rollsMore": 2,
                "list": [{"i": 1, "which": "PARTY_INVITE", "text": "Invite you?", "sub": "A group",
                          "buttons": [{"k": 1, "label": "Accept", "on": true, "key": "PAD1"},
                                      {"k": 2, "label": "Decline", "on": false}],
                          "guard": true, "safe": 2, "never": 1, "extra": "Extra", "x": true,
                          "left": 12, "delay": 3, "top": "text", "alert": "gear"}],
                "rolls": [{"id": 77, "name": "Linen Cloth", "icon": 5, "count": 4, "q": 2, "bop": true,
                           "need": true, "greed": false, "de": false, "transmog": true, "sel": true,
                           "left": 20, "dur": 60}]}),
        );
        log.send(
            2,
            json!({"type": "interact", "iv": "i192", "on": true, "n": 3, "last": "open",
                "via": "pad", "hid": 1, "cur": "buy 5", "tab": "buy", "sel": "buy 5", "qty": 2,
                "most": 5, "fight": {"a": "PAD1", "w": 2}, "offer": true,
                "merchant": {"items": []}, "loot": {"slots": []}, "spoken": {"close": 1}}),
        );
        assert!(reader.poll());
        let dialogs = reader.world.docs.dialogs.as_ref().unwrap();
        assert_eq!(dialogs.version.as_deref(), Some("d37"));
        assert_eq!(dialogs.list.len(), 1);
        let dialog = &dialogs.list[0];
        assert_eq!(dialog.which.as_deref(), Some("PARTY_INVITE"));
        assert!(dialog.guarded && dialog.close);
        assert_eq!(dialog.safe, Some(2));
        assert_eq!(dialog.never, Some(1));
        assert_eq!(dialog.buttons.len(), 2);
        assert!(!dialog.buttons[1].enabled);
        assert_eq!(dialog.buttons[0].key.as_deref(), Some("PAD1"));
        assert_eq!(dialog.seconds_left, Some(12));
        assert_eq!(dialog.on_top.as_deref(), Some("text"));
        assert_eq!(dialogs.rolls[0].count, Some(4));
        assert!(dialogs.rolls[0].selected && dialogs.rolls[0].transmog);
        assert_eq!(dialogs.rolls_more, Some(2));

        let interact = reader.world.docs.interact.as_ref().unwrap();
        assert!(interact.open && interact.fighting && interact.offered);
        assert_eq!(interact.current.as_deref(), Some("buy 5"));
        assert_eq!(interact.quantity, Some(2));
        assert_eq!(interact.most, Some(5));
        assert_eq!(interact.windows, ["merchant", "loot", "spoken"]);

        log.send(3, json!({"type": "interact", "iv": "i192", "on": false}));
        assert!(reader.poll());
        let interact = reader.world.docs.interact.as_ref().unwrap();
        assert!(!interact.open);
        assert!(interact.windows.is_empty());
        assert!(interact.current.is_none());
    }

    #[test]
    fn polestar_keeps_wire_slots_and_identical_consecutive_replies() {
        let mut docs = Docs::default();
        let mut send = |v: Value| docs.accept(v.as_object().unwrap().clone());
        assert!(send(
            json!({"type":"pguide","gs":487,"have":true,"newTab":true,
            "tools":[null, {"k":"other","s":499},{"k":"opacity","v":14,"s":490}]})
        ));
        assert!(send(json!({"type":"pgstep","gs":487,"i":2,"cur":7,
            "g":[{"g":7,"k":"talk","who":"Keeper Dawn"}]})));
        for _ in 0..2 {
            assert!(send(json!({"type":"pgop","op":26,"ok":true})));
        }
        let ps = docs.polestar;
        let guide = ps.guide.unwrap();
        assert!(guide.new_tab);
        assert_eq!(guide.tools.len(), 1);
        assert_eq!(guide.tools[0].slot, 3);
        assert_eq!(guide.tools[0].kind, ToolKind::Opacity);
        assert_eq!(guide.tools[0].value, Some(14));
        let step = &ps.details[&(487, 2)];
        assert_eq!(step.current, Some(7));
        assert_eq!(step.goals[0].npc.as_deref(), Some("Keeper Dawn"));
        assert_eq!(ps.reply_serial, 2);
    }

    #[test]
    fn guide_pins_are_bounded_and_follow_zone_step_and_withdrawal() {
        let log = TestLog::new();
        let mut reader = log.reader();
        let mut guide = json!({"type":"pguide","have":true,"gid":"woods","gs":600,"s":2,"n":4});
        let mut pins = json!({"type":"pgpins","m":47,"gid":"woods","gs":600,"i":2,
            "target":{"m":47,"x":0.25,"y":0.60,"t":"Innkeeper","trip":true},
            "pins":[{"k":"target","c":0,"x":30.5,"y":28},{"k":"area","c":0,"x":10,"y":22,"h":[0,1,2,3,4,5]},
                    {"k":"unknown"},{"k":"spawn","c":0,"x":1234567,"y":9}],
            "legs":[{"c":0,"p":[10,20,21,30]}]});
        log.send(1, json!({"type":"full","map":{"mapID":47,"x":0.2,"y":0.5}}));
        log.send(2, guide.clone());
        log.send(3, pins.clone());
        assert!(reader.poll());
        let snapshot = reader.world.docs.polestar.pins.as_ref().unwrap();
        assert_eq!(snapshot.markers.len(), 2);
        let target = snapshot.target.as_ref().unwrap();
        assert!(target.trip && target.title.as_deref() == Some("Innkeeper"));
        assert_eq!((target.map, target.x, target.y), (47, 0.25, 0.60));
        assert_eq!(snapshot.markers[1].hull.len(), 3);
        assert_eq!(snapshot.path.as_ref().unwrap().legs[0].points.len(), 2);
        guide["s"] = json!(3);
        log.send(4, guide.clone());
        log.send(5, pins.clone());
        assert!(reader.poll() && reader.world.docs.polestar.pins.is_none());
        pins["i"] = json!(3);
        log.send(6, pins.clone());
        assert!(reader.poll() && reader.world.docs.polestar.pins.is_some());
        log.send(7, json!({"type":"pos","map":{"mapID":46}}));
        log.send(8, pins.clone());
        assert!(reader.poll() && reader.world.docs.polestar.pins.is_none());
        pins["m"] = json!(46);
        log.send(9, pins.clone());
        assert!(reader.poll() && reader.world.docs.polestar.pins.is_some());
        log.send(10, json!({"type":"pgpins","none":true}));
        pins["pins"] = json!(vec![json!({}); 129]);
        log.send(11, pins);
        assert!(reader.poll() && reader.world.docs.polestar.pins.is_none());
    }

    #[test]
    fn set_529_polestar_documents_merge_by_guide_stamp() {
        let log = TestLog::new();
        let mut reader = log.reader();
        let guide = json!({"type": "pguide", "v": "pg4", "have": true, "gid": "dwarf", "gs": 900,
            "t": "Dun Morogh", "z": "Dun Morogh", "zm": 1426, "lo": 1, "hi": 12, "s": 4, "l": 4,
            "n": 29, "dn": 3, "tt": 40, "cp": false, "rw": false, "rc": true, "fs": 901, "sk": true,
            "u": 2, "tb": true, "st": "ddudnssullk", "ta": 1, "as": "Started", "an": 33,
            "tabs": [{"t": "Dun Morogh", "s": 900, "i": 1, "n": 29, "dn": 3, "tt": 40}]});
        log.send(1, guide);
        log.send(2, json!({"type": "pgsteps", "v": "pg4", "gs": 900, "n": 3, "o": 2, "t": ["Second", "Third"]}));
        log.send(3, json!({"type": "pgstep", "v": "pg4", "gs": 900, "i": 2, "t": "A step", "nt": "Note",
            "st": "upcoming", "sk": true,
            "g": [{"g": 1, "s": "done", "x": "Kill 3", "c": 3, "m": 10, "tk": true, "ti": false, "it": "item:5"}]}));
        log.send(4, json!({"type": "pgroute", "v": "pg4", "fs": 901, "ft": "Dwarf", "j": "Dun Morogh",
            "o": [{"t": "Loch Modan", "z": "Loch Modan", "zm": 1432, "lo": 10, "hi": 20, "sec": 900,
                   "q": 12, "n": 40, "rec": true, "ch": false, "pt": "Quiet", "pr": ["Safe", "Short"],
                   "cn": ["Long"]}]}));
        log.send(
            5,
            json!({"type": "pgop", "v": "pg4", "op": 17, "ok": false, "why": "combat", "i": 4}),
        );
        log.send(
            6,
            json!({"type": "pstep", "v": "ps9", "t": "Speak", "g": "Talk to X", "k": "talk",
            "q": 45, "m": 1426, "x": 0.21, "y": 0.62, "wx": -400.5, "wy": 1200.0, "c": 0,
            "it": 55, "ih": true, "ic": 66, "itn": "Bag", "sk": true, "u": 1, "a": "Talk to X",
            "qt": "A quest", "lb": 1, "b": 1701, "fr": "era"}),
        );
        log.send(
            7,
            json!({"type": "pmenu", "v": "q83", "shape": "player", "src": "portrait",
            "unit": "player", "nm": "Jules", "focus": true, "again": 1,
            "items": [{"t": "Jules", "ttl": 1}, {"t": "Invite", "i": 0, "en": 1, "ck": 1, "ic": 9,
                      "cf": "Invite them?", "sub": [{"t": "Nearby", "i": 1}]}]}),
        );
        log.send(
            8,
            json!({"type": "pnav", "v": "pn9", "op": "go", "ok": true, "why": "", "have": true}),
        );
        log.send(
            9,
            json!({"type": "pskip", "v": "pk3", "op": "skip", "ok": true, "i": 4, "u": 1}),
        );
        assert!(reader.poll());

        let polestar = &reader.world.docs.polestar;
        let guide = polestar.guide.as_ref().unwrap();
        assert!(guide.have && guide.skip && guide.open);
        assert_eq!(guide.stamp, 900);
        assert_eq!(guide.zone_map, 1426);
        assert_eq!(guide.tabs[0].count, 29);
        assert_eq!(guide.status.as_deref(), Some("ddudnssullk"));
        assert_eq!(
            polestar.titles[&900],
            [None, Some("Second".into()), Some("Third".into())]
        );
        let detail = &polestar.details[&(900, 2)];
        assert_eq!(detail.title.as_deref(), Some("A step"));
        assert_eq!(detail.goals[0].current, Some(3));
        assert!(detail.goals[0].tickable);
        let route = polestar.route.as_ref().unwrap();
        assert_eq!(route.options[0].index, 1);
        assert!(route.options[0].recommended);
        assert_eq!(route.options[0].pros, ["Safe", "Short"]);
        assert_eq!(
            polestar.answer.as_ref().unwrap().why.as_deref(),
            Some("combat")
        );
        let step = polestar.step.as_ref().unwrap();
        assert_eq!(step.quest, 45);
        assert_eq!(step.map, 1426);
        assert_eq!(step.continent, Some(0));
        assert!(step.item_held && step.skippable);
        assert_eq!(step.look_back, 1);
        let menu = polestar.menu.as_ref().unwrap();
        assert!(menu.focus && menu.again);
        assert!(menu.entries[0].title);
        assert_eq!(menu.entries[1].sub[0].text, "Nearby");
        assert!(polestar.nav.as_ref().unwrap().have);
        assert_eq!(polestar.skip.as_ref().unwrap().undo, Some(1));

        // The step withdrew, and a new guide drops the old stamp's steps.
        log.send(
            10,
            json!({"type": "pstep", "v": "ps9", "none": true, "why": "nostep"}),
        );
        log.send(11, json!({"type": "pgroute", "v": "pg4", "none": true}));
        log.send(
            12,
            json!({"type": "pguide", "v": "pg4", "have": true, "gid": "human", "gs": 950}),
        );
        assert!(reader.poll());
        let polestar = &reader.world.docs.polestar;
        assert!(polestar.step.is_none());
        assert_eq!(polestar.step_why.as_deref(), Some("nostep"));
        assert!(polestar.route.is_none());
        assert!(polestar.titles.is_empty() && polestar.details.is_empty());
        assert_eq!(polestar.guide.as_ref().unwrap().stamp, 950);
    }

    #[test]
    fn navigation_withdraws_at_guide_and_corpse_boundaries() {
        let log = TestLog::new();
        let mut reader = log.reader();
        let path = json!({"type":"pnavroute","v":"pn9","legs":[{"k":"walk","c":0,"p":[-800.5,17.5,-802,17]}]});
        log.send(
            1,
            json!({"type":"pguide","have":true,"gs":500,"rc":true,"fs":501}),
        );
        log.send(2, json!({"type":"pgroute","fs":501,"o":[{"t":"Road"}]}));
        log.send(3, path.clone());
        assert!(reader.poll());
        assert_eq!(
            reader.world.docs.polestar.path.as_ref().unwrap().legs[0].points[1],
            (-802., 17.)
        );
        log.send(4, json!({"type":"pguide","have":true,"none":true}));
        assert!(reader.poll());
        assert!(reader.world.docs.polestar.path.is_none());
        assert!(reader.world.docs.polestar.route.is_none());
        log.send(
            5,
            json!({"type":"pdeath","c":"corpse","x":-802,"y":17,"cn":0}),
        );
        log.send(6, path.clone());
        log.send(7, json!({"type":"pguide","have":false}));
        assert!(reader.poll());
        assert!(reader.world.docs.polestar.path.as_ref().unwrap().death);
        log.send(8, json!({"type":"pdeath","none":true}));
        assert!(reader.poll());
        assert!(reader.world.docs.polestar.path.is_none());
        assert!(reader.world.docs.death.is_none());
        log.send(9, path);
        log.send(10, json!({"type":"pnavroute","legs":[]}));
        assert!(reader.poll());
        assert!(reader.world.docs.polestar.path.is_none());
    }

    #[test]
    fn set_529_questie_journal_and_atlas_documents_keep_their_pages() {
        let log = TestLog::new();
        let mut reader = log.reader();
        log.send(
            1,
            json!({"type": "qdbavail", "v": "q83", "m": 1426, "set": 71000,
            "q": [{"i": 45, "n": "A quest", "lv": 3, "f": 1, "x": 0.4, "y": 0.5, "g": 7,
                   "gn": "Giver"}, {"i": 46, "n": "An object", "o": 1}]}),
        );
        log.send(
            2,
            json!({"type": "qdbareas", "v": "q83", "m": 1426, "set": 72000,
            "q": [{"i": 45, "o": 1, "p": [[0.1, 0.2], [0.3, 0.4]]}]}),
        );
        log.send(
            3,
            json!({"type": "qrtip", "v": "q83", "id": 55,
            "tip": {"key": "item:55", "lines": ["Linen", "2 charges"]}}),
        );
        log.send(
            4,
            json!({"type": "qdbdq", "v": "q83", "a": {"2437": [[45, "A quest", 30, 28]]}}),
        );
        log.send(5, json!({"type": "qie", "v": "q83", "ok": true, "set": 80000, "n": 2, "c": 1, "t": 41,
            "hm": 1426, "hn": "Dun Morogh", "z": [[1426, 1, 3, 10, 0]], "zn": {"1426": "Dun Morogh"}}));
        log.send(
            6,
            json!({"type": "qiedone", "v": "q83", "set": 80000, "p": 1,
            "q": [[45, "A quest", 1426, 30, 1]]}),
        );
        log.send(
            7,
            json!({"type": "qiechain", "v": "q83", "set": 80000, "p": 1,
            "c": [[[45, "A quest", 30, 2], [46, "Next", 31, 1]]]}),
        );
        log.send(
            8,
            json!({"type": "djt", "v": "q83", "ok": true, "set": 90000, "n": 1, "cur": 1,
            "why": "here", "plv": 30, "tabs": ["Classic"],
            "d": [["Ragefire Chasm", 13, 18, "Orgrimmar", 4, 6, 5]]}),
        );
        log.send(
            9,
            json!({"type": "djtd", "v": "q83", "set": 90000, "k": 1,
            "b": [["Taragaman", 16, [{"id": 5}], 11520, "portrait", 7]],
            "q": [[45, "A quest", 16, "Kill him", "available", "Horde", [{"id": 9}], "Rewards"]]}),
        );
        log.send(
            10,
            json!({"type": "dungeon", "v": "dg2", "inst": 1, "it": "party", "id": 389,
            "dn": "Ragefire Chasm", "zone": "Orgrimmar", "sub": "Ragefire Chasm",
            "k": [{"e": 1, "n": "Taragaman"}], "kn": 1, "ev": "kill"}),
        );
        assert!(reader.poll());

        let questie = &reader.world.docs.questie;
        let available = questie.available.as_ref().unwrap();
        assert_eq!(available.map, Some(1426));
        assert_eq!(available.quests[0].giver_name.as_deref(), Some("Giver"));
        assert!(available.quests[1].object);
        assert_eq!(
            questie.areas.as_ref().unwrap().areas[0].points,
            [(0.1, 0.2), (0.3, 0.4)]
        );
        assert_eq!(questie.tips[&55].lines, ["Linen", "2 charges"]);
        assert_eq!(
            questie.dungeons.as_ref().unwrap().areas[&2437][0].required,
            28
        );
        assert_eq!(
            questie.header.as_ref().unwrap().here_name.as_deref(),
            Some("Dun Morogh")
        );
        assert_eq!(
            questie.header.as_ref().unwrap().zone_names[&1426],
            "Dun Morogh"
        );
        let zone = &questie.header.as_ref().unwrap().zones[0];
        assert_eq!((zone.done, zone.total, zone.level), (1, 3, 10));
        assert_eq!(questie.done[&1][0].zone, 1426);
        assert_eq!(questie.done[&1][0].level, 30);
        assert_eq!(questie.chains[&1][0][1].status, ChainStatus::InLog);
        assert_eq!(questie.chains[&1][0].len(), 2);

        let journal = &reader.world.docs.journal;
        assert_eq!(
            journal.header.as_ref().unwrap().dungeons[0].name,
            "Ragefire Chasm"
        );
        assert_eq!(journal.page(1).unwrap().bosses[0].items[0].id, 5);
        assert_eq!(journal.page(1).unwrap().quests[0].rewards[0].id, 9);
        assert_eq!(
            journal.pages[&1].quests[0].faction.as_deref(),
            Some("Horde")
        );

        let dungeon = reader.world.docs.dungeon.as_ref().unwrap();
        assert!(dungeon.instance);
        assert_eq!(dungeon.name.as_deref(), Some("Ragefire Chasm"));
        assert_eq!(dungeon.kills[0].name.as_deref(), Some("Taragaman"));
        assert_eq!(dungeon.kill_count, 1);

        // A stale set's page never rewrites the newer set's.
        log.send(
            11,
            json!({"type": "qiedone", "v": "q83", "set": 1, "p": 1, "q": []}),
        );
        log.send(
            12,
            json!({"type": "djtd", "v": "q83", "set": 1, "k": 1, "b": [], "q": []}),
        );
        log.send(13, json!({"type":"qiechain", "set":1, "p":1, "c":[]}));
        log.send(14, json!({"type":"qiedone", "set":80001, "p":1, "q":[]}));
        assert!(!reader.poll());
        assert_eq!(reader.world.docs.questie.done[&1].len(), 1);
        assert_eq!(reader.world.docs.journal.pages[&1].bosses.len(), 1);
    }

    #[test]
    fn journal_reads_q85_rows_and_withdraws_stale_details() {
        let log = TestLog::new();
        let mut reader = log.reader();
        log.send(1, json!({
            "type": "djt", "v": "q85", "ok": true, "set": 7, "n": 2, "cur": 2,
            "why": "here", "plv": 22, "tabs": [["map", "Map"], ["bosses", "Bosses"], ["quests", "Quests"]],
            "d": [null, ["Moonstone Vault", 19, 25, "The Lantern Coast", 1, 2, 8100]]
        }));
        let detail = serde_json::to_vec(&json!({
            "type": "djtd", "v": "q85", "set": 7, "k": 2,
            "b": [["Vault Keeper", 24, [[7001, "Moonstone Band", "Finger", 3, 8101]], 441,
                   "ForeverDungeonJournal/Media/128/61", 8103]],
            "q": [[101, "Light the Vault", 22, "Recover the lantern.", 1, "Neutral",
                   [[7002, "Keeper's Torch", 2, 8102]], "500 XP",
                   {"m": 47, "x": 0.28, "y": 0.53, "t": "Lantern Quay"}],
                  [102, "Uncharted", 0, "", 2, "", [], "", {"m": 47, "x": -1, "y": 0.7}]]
        }))
        .unwrap();
        let cut = detail.len() / 2;
        log.append(&frame(2, 1, 2, &detail[..cut]));
        assert!(reader.poll());
        assert!(reader.world.docs.journal.page(2).is_none());
        log.append(&frame(3, 2, 2, &detail[cut..]));
        assert!(reader.poll());
        let journal = &reader.world.docs.journal;
        let header = journal.header.as_ref().unwrap();
        assert_eq!(header.dungeons[0].key, header.current);
        assert_eq!(header.dungeons[0].icon, Some(8100));
        assert_eq!(header.tabs[1], ("bosses".into(), "Bosses".into()));
        let page = journal.page(header.current).unwrap();
        let boss = &page.bosses[0];
        assert_eq!(
            boss.portrait.as_deref(),
            Some("ForeverDungeonJournal/Media/128/61")
        );
        assert_eq!(boss.npc, Some(441));
        assert_eq!(boss.picture, Some(8103));
        let drop = &boss.items[0];
        assert_eq!(drop.name.as_deref(), Some("Moonstone Band"));
        assert_eq!(drop.slot.as_deref(), Some("Finger"));
        assert_eq!((drop.quality, drop.icon), (Some(3), Some(8101)));
        let quest = &page.quests[0];
        assert_eq!(quest.status, Some(JournalQuestStatus::InLog));
        assert_eq!(quest.rewards[0].name.as_deref(), Some("Keeper's Torch"));
        assert_eq!(quest.rewards[0].icon, Some(8102));
        assert_eq!(quest.start.as_ref().unwrap().coordinates, (0.28, 0.53));
        assert_eq!(page.quests[1].status, Some(JournalQuestStatus::Completed));
        assert!(page.quests[1].start.is_none());

        log.send(
            4,
            json!({"type": "djt", "ok": true, "set": 8,
                          "d": [["Other Dungeon"]]}),
        );
        log.send(5, json!({"type": "djtd", "set": 7, "k": 2, "b": []}));
        log.send(
            6,
            json!({"type": "djt", "ok": true, "set": 7,
                          "d": [["Obsolete Dungeon"]]}),
        );
        assert!(reader.poll());
        assert_eq!(
            reader.world.docs.journal.header.as_ref().unwrap().dungeons[0].name,
            "Other Dungeon"
        );
        assert!(reader.world.docs.journal.page(2).is_none());

        log.send(
            7,
            json!({"type": "djtd", "set": 8, "k": 1, "b": [["New Boss"]]}),
        );
        assert!(reader.poll());
        assert_eq!(
            reader.world.docs.journal.page(1).unwrap().bosses[0].name,
            "New Boss"
        );
        log.send(8, json!({"type": "djt", "ok": false}));
        assert!(reader.poll());
        assert!(!reader.world.docs.journal.header.as_ref().unwrap().ok);
        assert!(reader.world.docs.journal.page(1).is_none());
    }

    #[test]
    fn set_529_collections_legacy_and_pad_documents_merge_their_parts() {
        let log = TestLog::new();
        let mut reader = log.reader();
        log.send(1, json!({"type": "coll", "v": "co3", "c": {
            "m": [{"id": 1, "n": "Horse", "i": 5, "sp": 6, "f": true, "s": "vendor", "d": "A horse"}],
            "ms": {"a": 1, "mtd": true, "x": [[2, "indoors"]]},
            "ctl": {"held": true, "want": true, "why": "", "n": 4},
            "keys": {"on": true, "cols": {"a": 3}},
            "sel": {"k": "m", "id": "1", "armed": 0},
            "str": {"MOUNTS": "Mounts"},
            "door": {"open": 7, "close": 8}}}));
        log.send(
            2,
            json!({"type": "coll", "v": "co3", "c": {
            "p": [{"g": "Pet-1", "n": "Rex", "sn": "Wolf", "i": 8, "f": false, "lv": 5}],
            "ps": {"a": "Pet-1", "ul": true},
            "t": {"n": 10, "fl": 8, "l": [{"id": 3, "n": "Ball", "i": 7, "h": true,
                                          "tl": ["Use: throw"]}]}}}),
        );
        log.send(
            3,
            json!({"type": "collack", "v": "co3", "k": "m", "op": "summon", "id": "1",
            "ok": false, "why": "indoors", "did": "shrug"}),
        );
        log.send(4, json!({"type": "collpad", "v": "co3", "k": 12, "n": 2}));
        log.send(
            5,
            json!({"type": "legacy", "v": "l2", "l": {
            "u": true, "lockw": "", "combat": false, "sec": 2, "tree": 1, "cfg": 70,
            "why": "", "staged": true, "pool": {"have": 10, "max": 40, "spent": 3}, "renown": 12,
            "cap": 60, "cat": 3, "sel": 9,
            "trees": [{"id": 1, "n": "Legacy", "i": 5, "spent": 3, "nr": false}],
            "nodes": [{"t": 1, "id": 9, "c": 1, "r": 2, "rk": 2, "a": 1, "p": 1, "max": 3,
                       "st": "full", "cp": true, "cr": false, "n": "Node", "i": 6, "pend": "+",
                       "to": [10], "lit": ["true"], "sl": true}],
            "cats": [{"id": 3, "n": "Ach", "d": 1, "na": 4, "nc": 2, "kids": 0, "open": true}],
            "ach": [{"id": 4, "n": "Win", "d": "Text", "i": 7, "done": true,
                     "pr": {"q": 1, "r": 2}}],
            "rw": [{"lv": 5, "n": "Reward", "i": 8, "d": "Text", "td": "Toast"}]}}),
        );
        log.send(
            6,
            json!({"type": "legacysel", "v": "l2", "sel": {"id": 9, "t": 1, "n": "Node",
            "i": 6, "rk": 2, "max": 3, "d": "Text", "dn": "Next",
            "req": [{"t": "Level 20", "met": true}]}}),
        );
        log.send(
            7,
            json!({"type": "legacyctl", "v": "l2", "c": {"focus": "grid", "sec": 2, "tree": 1,
            "foot": 3, "box": "apply", "row": 2, "item": 1, "card": 1, "busy": false, "lock": false,
            "note": "Note"}}),
        );
        log.send(
            8,
            json!({"type": "legacyack", "v": "l2", "op": "apply", "ok": true, "id": 9}),
        );
        log.send(
            9,
            json!({"type": "padtabctl", "v": "p74", "c": {"on": true, "focus": "skills",
            "set": 2, "shown": 1, "pos": 3, "page": 1, "view": "combat", "note": "Note",
            "armadaRev": 24, "krow": 2, "canHold": true, "partyOk": true,
            "chooser": {"list": "spells", "row": 14, "id": 133, "tabs": 1, "hold": true,
                        "first": 13, "total": 14, "entries": [{"kind": "spell", "id": 145},
                        {"kind": "spell", "id": 133, "n": "Fireball"}]},
            "box": {"kind": "rname", "what": "m:42", "thing": "mount"}}}),
        );
        log.send(
            10,
            json!({"type": "lsguide", "v": "lsds1", "who": "Jules", "p": {
            "prof": "Alchemy", "skill": 150, "total": 300, "done": false, "n": 12, "of": 40,
            "step": {"name": "Healing Potion", "rid": 929, "n": 5, "to": 165, "learned": true,
                     "get": "train", "grey": false, "alt": "", "from": 140, "diff": "yellow"},
            "mats": [{"id": 2447, "name": "Peacebloom", "need": 2, "have": 1}],
            "train": {"rank": "Expert", "st": "next", "at": 150, "lvl": 20, "who": "Trainer",
                      "zone": "Stormwind", "how": "visit"}}}),
        );
        assert!(reader.poll());

        let collections = &reader.world.docs.collections;
        assert_eq!(collections.version.as_deref(), Some("co3"));
        assert_eq!(collections.mounts.as_ref().unwrap()[0].name, "Horse");
        assert!(collections.mount_state.as_ref().unwrap().mounted);
        assert_eq!(
            collections.pets.as_ref().unwrap()[0].species.as_deref(),
            Some("Wolf")
        );
        assert!(collections.pet_state.as_ref().unwrap().unlocked);
        assert_eq!(
            collections.toys.as_ref().unwrap().list[0].tips,
            ["Use: throw"]
        );
        assert_eq!(
            collections.keys.as_ref().unwrap().columns[&"a".to_owned()],
            3
        );
        assert_eq!(collections.doors, Some((Some(7), Some(8))));
        assert_eq!(
            collections.ack.as_ref().unwrap().why.as_deref(),
            Some("indoors")
        );
        assert_eq!(
            collections.press.as_ref().unwrap().key.as_deref(),
            Some("12")
        );

        let legacy = &reader.world.docs.legacy;
        let room = legacy.room.as_ref().unwrap();
        assert!(room.unlocked && room.staged);
        assert_eq!(room.pool.as_ref().unwrap().have, 10);
        assert_eq!(room.nodes[0].pending, Some('+'));
        assert!(room.nodes[0].choice);
        assert_eq!(room.challenges[0].need, Some(2));
        assert_eq!(legacy.detail.as_ref().unwrap().needs[0].met, true);
        assert_eq!(legacy.ctl.as_ref().unwrap().boxed.as_deref(), Some("apply"));
        assert!(legacy.ack.as_ref().unwrap().ok);

        let tabs = reader.world.docs.pad_tabs.as_ref().unwrap();
        assert!(tabs.on);
        assert_eq!(tabs.view.as_deref(), Some("combat"));
        assert_eq!((tabs.revision, tabs.side), (Some(24), Some(2)));
        assert!(tabs.can_hold && tabs.party_enabled);
        let chooser = tabs.chooser.as_ref().unwrap();
        assert_eq!(chooser.id.as_deref(), Some("133"));
        assert!(chooser.hold && chooser.tabs);
        assert_eq!((chooser.first, chooser.total), (13, 14));
        assert_eq!(chooser.entries[1].name.as_deref(), Some("Fireball"));
        assert_eq!(tabs.boxed.as_ref().unwrap().thing.as_deref(), Some("mount"));

        let levelsmith = reader.world.docs.levelsmith.as_ref().unwrap();
        assert_eq!(levelsmith.step, 12);
        assert_eq!(levelsmith.crafts, 5);
        assert_eq!(levelsmith.recipe_id, Some(929));
        assert_eq!(levelsmith.mats[0].need, 2);
        assert_eq!(levelsmith.train.as_ref().unwrap().rank, "Expert");

        // A later part replaces only its own; the rest of the collections stay.
        log.send(11, json!({"type": "coll", "v": "co3", "c": {"m": []}}));
        assert!(reader.poll());
        let collections = &reader.world.docs.collections;
        assert!(collections.mounts.as_ref().unwrap().is_empty());
        assert_eq!(collections.pets.as_ref().unwrap().len(), 1);
    }

    #[test]
    fn set_529_spell_hub_and_tap_documents_read() {
        let log = TestLog::new();
        let mut reader = log.reader();
        log.send(
            1,
            json!({"type": "salert", "v": "s1", "f": true, "ms": [133, 145],
            "a": [{"id": 133, "st": 3, "c": 2, "i": 1, "sp": 3, "b": 0}],
            "pl": [{"s": 1, "p": 3, "id": 133, "ida": 116,
                    "m": {"st": 1, "c": 4}, "a": {"st": 2, "c": 5, "b": 1}}]}),
        );
        log.send(
            2,
            json!({"type": "padaim", "on": 1, "n": 7, "x": 640.5, "y": 360.0}),
        );
        log.send(
            3,
            json!({"type": "pfgeo", "v": "hub96", "on": 1, "W": 1920, "H": 1080, "tg": "party2",
            "r": [{"u": "party1", "f": {"x": 1, "y": 2, "w": 300, "h": 60},
                   "hp": {"x": 1, "y": 20, "w": 200, "h": 10},
                   "mp": {"x": 1, "y": 40, "w": 200, "h": 10}}]}),
        );
        log.send(
            4,
            json!({"type": "wingsplan", "v": "nbar45", "W": 1920, "H": 1080, "sl": 1,
            "k": 0.8, "s": 1.75, "hud": [960, 1000, 640, 60],
            "p": {"dp": [100, 900, 140, 130], "fa": [1820, 900, 140, 130],
                  "pl": [40, 880, 46, 36], "zr": [1900, 940, 20, 20]}}),
        );
        assert!(reader.poll());

        let alerts = reader.world.docs.alerts.as_ref().unwrap();
        assert!(alerts.fight);
        assert_eq!(alerts.missing, [133, 145]);
        assert_eq!(alerts.looks[&133].style, 3);
        assert_eq!(alerts.places[0].set, 1);
        assert!(alerts.places[0].hold.as_ref().unwrap().buff);

        let placement = reader.world.docs.placement.as_ref().unwrap();
        assert!(placement.on);
        assert_eq!(placement.count, 7);
        assert_eq!(placement.x, Some(640.5));

        let party = reader.world.docs.party_geo.as_ref().unwrap();
        assert!(party.on);
        assert_eq!(party.target.as_deref(), Some("party2"));
        assert_eq!(party.rows[0].frame.w, 300.);
        assert_eq!(party.rows[0].health.as_ref().unwrap().y, 20.);

        let wings = reader.world.docs.wings.as_ref().unwrap();
        assert!(wings.slide);
        assert_eq!(wings.shrink, 0.8);
        assert_eq!(wings.pieces.len(), 4);
        assert_eq!(wings.pieces["dp"].w, 140.);
        assert_eq!(wings.hud.as_ref().unwrap().x, 960.);

        // A plan without both halves does not read, and the bare party
        // document is the overlay switching off.
        log.send(
            5,
            json!({"type": "wingsplan", "v": "nbar45", "W": 1920, "H": 1080,
            "p": {"dp": [100, 900, 140, 130]}}),
        );
        log.send(6, json!({"type": "pfgeo", "v": "hub96"}));
        assert!(reader.poll());
        assert_eq!(reader.world.docs.wings.as_ref().unwrap().pieces.len(), 4);
        let party = reader.world.docs.party_geo.as_ref().unwrap();
        assert!(!party.on);
        assert!(party.rows.is_empty());
    }

    #[test]
    fn set_529_documents_reset_at_session_boundaries() {
        let log = TestLog::new();
        let mut reader = log.reader();
        log.send(
            1,
            json!({"type": "auras", "v": "a10", "b": [{"id": 1, "n": "Buff"}]}),
        );
        log.send(2, json!({"type": "pstep", "v": "ps9", "t": "Step"}));
        log.send(
            3,
            json!({"type": "dungeon", "v": "dg2", "inst": 1, "id": 1}),
        );
        log.send(
            4,
            json!({"type": "coll", "v": "co3", "c": {"m": [{"id": 1, "n": "Horse"}]}}),
        );
        log.send(5, json!({"type": "legacy", "v": "l2", "l": {"u": true}}));
        assert!(reader.poll());
        assert!(reader.world.docs.auras.is_some());
        assert!(reader.world.docs.polestar.step.is_some());
        assert!(reader.world.docs.collections.mounts.is_some());
        assert!(reader.world.docs.legacy.room.is_some());

        log.send(6, json!({"type": "bye"}));
        assert!(reader.poll());
        assert_eq!(reader.world.docs, Docs::default());

        log.send(1, json!({"type": "hello"}));
        log.send(2, json!({"type": "salert", "f": true}));
        log.send(
            3,
            json!({"type": "wingsplan", "W": 1920, "H": 1080,
            "p": {"dp": [1, 2, 3, 4], "fa": [5, 6, 7, 8]}}),
        );
        assert!(reader.poll());
        assert!(reader.world.docs.alerts.is_some());
        assert!(reader.world.docs.wings.is_some());
        assert!(reader.world.docs.auras.is_none());

        log.send(4, json!({"type": "hello"}));
        assert!(reader.poll());
        assert_eq!(reader.world.docs, Docs::default());
    }
}

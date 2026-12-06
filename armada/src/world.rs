use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use regex::bytes::Regex;
use serde_json::{Map, Value};

const READ_BYTES: usize = 256 * 1024;
const BACKLOG_BYTES: u64 = 8 * 1024 * 1024;
const ANCHOR_BYTES: usize = 64;
const EOF_RECHECK: Duration = Duration::from_secs(2);

const MAX_LINE_BYTES: usize = 32 * 1024;
const MAX_DOCUMENT_BYTES: usize = 2 * 1024 * 1024;
const MAX_PARTS: u32 = 4096;
const MAX_PENDING: usize = 8;
const MAGIC: &[u8] = b"WCB1|";
static HEADER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([0-9]{1,10})\|([0-9]{1,4})/([0-9]{1,4})\|").unwrap());

#[derive(Default)]
struct LogRead {
    status: Option<String>,
    chunk: Vec<u8>,
    restarted: bool,
    skip_line: bool,
}

#[derive(PartialEq, Eq)]
struct Revision {
    identity: (u64, u64),
    size: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

impl From<&Metadata> for Revision {
    fn from(info: &Metadata) -> Self {
        Self {
            identity: (info.dev(), info.ino()),
            size: info.len(),
            mtime: (info.mtime(), info.mtime_nsec()),
            ctime: (info.ctime(), info.ctime_nsec()),
        }
    }
}

struct LogTail {
    path: PathBuf,
    identity: Option<(u64, u64)>,
    offset: u64,
    anchor: Vec<u8>,
    eof: Option<(Revision, Instant)>,
}

impl LogTail {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            identity: None,
            offset: 0,
            anchor: Vec::new(),
            eof: None,
        }
    }

    fn read(&mut self) -> LogRead {
        if let Some((revision, deadline)) = self.eof.take()
            && Instant::now() < deadline
            && fs::metadata(&self.path).is_ok_and(|info| Revision::from(&info) == revision)
        {
            self.eof = Some((revision, deadline));
            return LogRead::default();
        }

        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&self.path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => {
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
                return LogRead {
                    status: Some(format!("Cannot open General.log: {error}")),
                    ..LogRead::default()
                };
            }
        };

        self.read_file(&file).unwrap_or_else(|error| LogRead {
            status: Some(format!("Cannot read General.log: {error}")),
            ..LogRead::default()
        })
    }

    fn read_file(&mut self, file: &File) -> io::Result<LogRead> {
        let info = file.metadata()?;
        if !info.is_file() {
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

        if restarted {
            self.anchor.clear();
        }
        self.anchor
            .extend_from_slice(&chunk[chunk.len().saturating_sub(ANCHOR_BYTES)..]);
        self.anchor
            .drain(..self.anchor.len().saturating_sub(ANCHOR_BYTES));
        self.identity = Some(revision.identity);
        self.offset = offset + size as u64;
        if self.offset == revision.size {
            self.eof = Some((revision, Instant::now() + EOF_RECHECK));
        }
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
    session: Session,
    pending_recipes: Option<Value>,
    pub(crate) live_bags: bool,
}

impl Default for World {
    fn default() -> Self {
        Self {
            fields: Value::Object(Map::new()),
            in_world: false,
            session: Session::Waiting,
            pending_recipes: None,
            live_bags: false,
        }
    }
}

impl World {
    fn reset(&mut self, session: Session) -> bool {
        let changed = self.in_world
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

    fn clear_bag_controls(&mut self) -> bool {
        let changed = std::mem::take(&mut self.live_bags);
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

    fn accept(&mut self, mut doc: Map<String, Value>, live: bool) -> bool {
        match doc.get("type").and_then(Value::as_str) {
            Some("hello") => return self.reset(Session::Connected),
            Some("bye") => return self.reset(Session::LoggedOut),
            None => return false,
            _ if matches!(self.session, Session::LoggedOut) => return false,
            _ => self.session = Session::Connected,
        }

        let was_in_world = self.in_world;
        let mut changed = false;
        if doc.get("type").is_some_and(|kind| kind == "load") {
            changed |= self.clear_bag_controls();
        }
        if matches!(
            doc.get("type").and_then(Value::as_str),
            Some("full" | "pos")
        ) && let Some(bags) = doc.get_mut("bags").and_then(Value::as_object_mut)
        {
            let ctl = bags.remove("ctl");
            if live {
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
            "pos" => self.update_full(doc, false),
            "bagsctl" if live => doc
                .remove("ctl")
                .filter(Value::is_object)
                .is_some_and(|ctl| self.set_bag_controls(ctl)),
            "chat" => take_object(&mut doc, "chat").is_some_and(|chat| self.update_chat(chat)),
            "character" => take_object(&mut doc, "c").is_some_and(|character| {
                self.in_world |= has_name(character.get("who").and_then(|who| who.get("name")));
                self.merge("character", character)
            }),
            "padmap" => take_object(&mut doc, "m").is_some_and(|mut padmap| {
                padmap.retain(|key, value| match key.as_str() {
                    "sets" => value.is_array(),
                    "dpad" => value.as_object().is_some_and(|dpad| !dpad.is_empty()),
                    _ => true,
                });
                self.merge("padmap", padmap)
            }),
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
            "prof" => snapshot(&mut doc, "p", |overview| overview["list"].is_array())
                .is_some_and(|overview| self.update_professions(overview)),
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
            _ => false,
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
                "activeLayer" => matches!(value.as_str(), Some("n" | "lt" | "rt" | "lr")),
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
            return self.set("map", Some(Value::Object(updates)));
        }
        let old_map = &self.fields["map"];
        let new_id = number(updates.get("mapID"));
        let reset = old_map["ok"].as_bool() == Some(false)
            || (new_id.is_some() && new_id != number(old_map.get("mapID")));
        let mut changed = false;
        if reset {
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
        if bags.get("items").is_some_and(Value::is_array) {
            if !bags.contains_key("bags")
                && let Some(current) = self.fields["bags"].as_object_mut()
            {
                changed |= current.remove("bags").is_some();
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
        self.merge("chat", chat)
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
        let pending = self
            .pending_recipes
            .take()
            .filter(|book| recipe_matches(&overview, book));
        let mut changed = if let Some(book) = pending {
            self.set("recipes", Some(book))
        } else if !recipe_matches(&overview, &self.fields["recipes"]) {
            self.set("recipes", None)
        } else {
            false
        };
        changed |= self.set("professions", Some(overview));
        changed
    }

    fn update_recipes(&mut self, book: Value) -> bool {
        if recipe_matches(&self.fields["professions"], &book) {
            self.pending_recipes = None;
            self.set("recipes", Some(book))
        } else {
            self.pending_recipes = Some(book);
            self.set("recipes", None)
        }
    }

    fn update_social(&mut self, mut doc: Map<String, Value>) -> bool {
        let Some(part) = doc.remove("k") else {
            return false;
        };
        let Some(part @ ("me" | "friends" | "guild" | "group" | "ignore")) = part.as_str() else {
            return false;
        };
        snapshot(&mut doc, "s", |data| {
            nonempty_object(data)
                && (part == "me"
                    || data["failed"].as_bool() == Some(true)
                    || data["inGuild"].is_boolean()
                    || matches!(data["kind"].as_str(), Some("none" | "party" | "raid"))
                    || data["list"].is_array()
                    || data["bn"].is_array())
        })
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
            changed |= self.world.clear_bag_controls();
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
                    changed |= self.world.clear_bag_controls();
                }
                let live = read.status.is_none()
                    && matches!(
                        doc.get("type").and_then(Value::as_str),
                        Some("full" | "pos" | "bagsctl")
                    )
                    && crate::input_controls::bags::live_publication(line, self.started, now)
                        .is_some();
                changed |= self.world.accept(doc, live);
            },
            || {
                gap.set(true);
                observer.borrow_mut()(LogObservation::Invalidated);
            },
        );
        if gap.get() {
            changed |= self.world.clear_bag_controls();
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
    fn bag_controller_modes_follow_the_current_log_without_replacing_inventory() {
        use std::time::SystemTime;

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
}

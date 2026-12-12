use super::*;

const CHANGED: &str = "Macros changed. Check the current line in WoW.";
const UNSAVED: &str = "Not saved. WoW did not confirm the text.";
const REFUSED: &str = "Not saved. WoW refused the request.";
const KEYS: [&str; 14] = [
    "h", "f", "fb", "a", "x", "b", "tg", "tc", "pp", "pn", "kx", "wx", "y", "ok",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Capture {
    visit: SystemTime,
    revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    General,
    Character,
    Previous,
    Next,
    Pick(u32),
    Remove(u32),
    Move(u32),
    Reset,
    Done,
    Confirm,
    Back,
    CloseWindow,
}

pub(crate) fn confirmation(m: &Value) -> Option<&'static str> {
    if m["del"] == true {
        Some("Delete")
    } else if m["rem"].is_u64() || m["b"]["rem"] == true {
        Some("Remove")
    } else if m["ps"]["arm"] == true {
        Some("Replace")
    } else {
        None
    }
}

pub(crate) fn tooltip(m: &Value, i: usize) -> bool {
    m["ls"][i]["k"] == "tip"
        || m["mac"]["lines"][i]
            .as_str()
            .is_some_and(|l| l.trim_start().starts_with("#show"))
}

fn can_write(m: &Value, hub: &FreshHub) -> bool {
    m["ready"] == true
        && m["off"] != true
        && m["win"] != true
        && m["cb"] != true
        && m["mac"]["lk"] != true
        && hub.data["combat"] == false
}

// A missing focus cell leaves WoW's old selection in place. Never follow one
// with A, which would act on that previous selection.
fn pickable(m: &Value, slot: usize, write: bool) -> bool {
    let pop = if m["b"]["pop"].is_object() {
        &m["b"]["pop"]
    } else {
        &m["pop"]
    };
    if pop.is_object() {
        let base = if pop["k"] == "arg" { 6 } else { 0 };
        if pop["base"] != base as u64 {
            return false;
        }
        if slot < base {
            return slot == 5 || pop["tabs"][slot].is_string();
        }
        let r = &pop["rows"][slot - base];
        return r.is_object()
            && r["off"] != true
            && (write || (pop["k"] != "icon" && r["o"] != "del"));
    }
    let line = || {
        (2..=20).contains(&slot)
            && m["mac"]["lines"][slot - 2]
                .as_str()
                .is_some_and(|s| !s.contains('|'))
    };
    match m["mode"].as_str() {
        Some("grid") => m["cells"][slot].is_object() && m["cells"][slot]["lk"] != true,
        Some("edit") => {
            m["mac"]["lk"] != true
                && match slot {
                    0 | 1 => write,
                    2..=20 => line() || m["tiles"][slot - 2].is_object(),
                    21 | 22 => true,
                    _ => false,
                }
        }
        Some("move") => write && line() && !(slot == 2 && tooltip(m, 0)),
        Some("pre") => m["tiles"][slot].is_object(),
        Some("ps") => slot < 3 && m["ps"]["picks"][slot].is_object(),
        Some("build") => {
            slot <= 17
                && m["b"]["ch"]
                    .as_object()
                    .is_some_and(|chips| chips.values().any(|s| s == slot as u64))
        }
        _ => false,
    }
}

impl Action {
    fn command(self, m: &Value, hub: &FreshHub) -> Option<Command> {
        use Action::*;
        let mode = m["mode"].as_str()?;
        let ask = confirmation(m);
        let pop = m["pop"].is_object() || m["b"]["pop"].is_object();
        let write = can_write(m, hub);
        let mut columns = Vec::new();
        let mut op = "refresh";
        let key = match self {
            Back if mode == "kbd" => "kx",
            Back if mode != "grid" => {
                if mode == "build" && !pop && ask.is_none() && m["b"]["dr"] == true {
                    if !write
                        && m["cb"] != true
                        && m["win"] != true
                        && m["off"] != true
                        && m["ready"] == true
                    {
                        return None;
                    }
                    op = if write { "back" } else { "keep" };
                }
                "b"
            }
            CloseWindow if m["win"] == true && m["wxa"] == true && hub.data["combat"] == false => {
                "wx"
            }
            Confirm if ask.is_some() && write => "a",
            _ if ask.is_some() || mode == "kbd" || m["ready"] != true || m["off"] == true => {
                return None;
            }
            General if mode == "grid" => "tg",
            Character if mode == "grid" => "tc",
            Previous if mode == "grid" || pop => "pp",
            Next if mode == "grid" || pop => "pn",
            Done if write && !pop && matches!(mode, "build" | "ps") => {
                if mode == "build" {
                    op = "done";
                }
                "ok"
            }
            Reset if mode == "build" => "y",
            Pick(slot @ 0..=23) if pickable(m, slot as usize, write) => {
                columns.push(14 + slot);
                "a"
            }
            Remove(slot @ 2..=20) | Move(slot @ 2..=20) if mode == "edit" && !pop && write => {
                let i = (slot - 2) as usize;
                if m["mac"]["lines"][i].as_str()?.contains('|')
                    || (matches!(self, Move(_)) && tooltip(m, i))
                {
                    return None;
                }
                columns.push(14 + slot);
                if matches!(self, Remove(_)) { "x" } else { "y" }
            }
            _ => return None,
        };
        columns.push(m["keys"][key].as_u64()? as u32);
        Some(Command {
            row: "mac",
            columns,
            ack: Some((op, None)),
        })
    }
}

#[derive(Default)]
pub(super) struct Feed {
    pub(super) row: Option<SharedRow>,
    doc: Value,
    hold: Option<SystemTime>,
    ack: Option<(u64, Value)>,
    expected: u64,
    borrowed: Option<String>,
    pub(super) typing: Option<Field>,
}

fn valid_keys(m: &Value) -> bool {
    let k = &m["keys"];
    k["s0"] == 14 && k["n"] == 24 && KEYS.iter().enumerate().all(|(i, key)| k[*key] == i as u64)
}

impl Feed {
    pub(super) fn requested(&self) -> bool {
        self.hold.is_some()
    }
}

impl Visit {
    pub(super) fn cancel_macro_text(&mut self, status: &mut String) {
        if self.macros.typing.take().is_some() {
            self.pending = None;
            *status = UNSAVED.into();
        }
    }

    pub(super) fn macro_report(
        &mut self,
        doc: &Map<String, Value>,
        stamp: SystemTime,
        status: &mut String,
    ) -> bool {
        if self.data.is_some_and(|at| at > stamp) {
            return false;
        }
        let feed = &mut self.macros;
        if doc["type"] == "chatt" {
            if self.pending.as_ref().is_some_and(|p| stamp < p.sent) {
                return false;
            }
            let opened = doc.get("op").is_some_and(|op| op == "field");
            if opened
                || !doc.get("ty").is_some_and(|ty| ty == "FIELD")
                || doc.get("field").and_then(Value::as_str) != feed.borrowed.as_deref()
            {
                feed.borrowed = if opened
                    && doc.get("v").is_some_and(|v| v == "chat43")
                    && doc.get("ty").is_some_and(|ty| ty == "FIELD")
                    && doc.get("ok").is_some_and(|ok| ok == true)
                {
                    doc.get("field").and_then(Value::as_str).map(String::from)
                } else {
                    None
                };
                self.cancel_macro_text(status);
            } else if let Some(field) = &mut feed.typing {
                match field.receive(doc) {
                    Ok(false) => {}
                    Ok(true) => {
                        self.pending = None;
                        field.verified = true;
                    }
                    Err(()) => self.cancel_macro_text(status),
                }
            }
            return false;
        }
        if doc.get("v").and_then(Value::as_str) != Some("s22") {
            return false;
        }
        if doc["type"] == "macpad" {
            if doc.contains_key("lost") {
                self.controller = false;
                self.cancel_macro_text(status);
            }
            return self.confirmed
                && (doc.get("k").is_some_and(|k| k == "BACK")
                    || doc.get("lost").is_some_and(|k| k == "B"));
        }
        if doc["type"] == "macack" {
            if let Some(n) = doc.get("n").and_then(Value::as_u64)
                && n > feed.doc["ack"].as_u64().unwrap_or(0)
                && feed.ack.as_ref().is_none_or(|(last, _)| n > *last)
                && self.pending.as_ref().is_none_or(|p| {
                    stamp >= p.sent
                        && (p.op == "refresh"
                            || doc
                                .get("op")
                                .is_some_and(|op| op == p.op || (p.op == "back" && op == "keep")))
                })
            {
                feed.ack = Some((n, Value::Object(doc.clone())));
                if doc.get("ok").is_some_and(|ok| ok == false) {
                    *status = REFUSED.into();
                }
            }
            return false;
        }
        let Some(m) = doc.get("m") else { return false };
        let Some(n) = m["n"].as_u64() else {
            return false;
        };
        if n <= feed.doc["n"].as_u64().unwrap_or(0) {
            return false;
        }
        self.data = Some(stamp);
        feed.row =
            (m["v"] == "s22" && m["armada"] == "mac1" && valid_keys(m) && m["norow"] != true)
                .then(|| SharedRow::parse(&m["pad"], "mac", 38, stamp))
                .flatten();
        if feed
            .typing
            .as_ref()
            .is_some_and(|f| m["kid"] != f.id || m["ctl"]["held"] != true || feed.row.is_none())
        {
            feed.typing = None;
            self.pending = None;
            *status = CHANGED.into();
        }
        feed.doc = m.clone();
        if self.confirmed && m["ctl"]["want"] == false {
            return true;
        }
        self.confirmed = m["ctl"]["want"] == true && feed.hold.is_some_and(|at| stamp >= at);
        self.controller = self.confirmed && m["ctl"]["held"] == true;
        if let Some(p) = &self.pending
            && stamp >= p.sent
            && p.op != "field"
            && n >= feed.expected
            && (p.op == "refresh" || feed.ack.as_ref().is_some_and(|(i, _)| m["ack"] == *i))
        {
            self.pending = None;
            status.clear();
        }
        if let Some((i, ack)) = &feed.ack
            && m["ack"] == *i
        {
            if ack["ok"] == false && !m["note"].is_string() {
                *status = REFUSED.into();
            } else if status == REFUSED {
                status.clear();
            }
        }
        false
    }
}

impl InputControls {
    pub(crate) fn macro_back(&mut self, m: &Value) -> bool {
        if m["mode"].as_str().is_none_or(|mode| mode == "grid") {
            return false;
        }
        if let Some(capture) = self.macro_capture(m) {
            self.macro_action(m, capture, Action::Back);
            return true;
        }
        // Consume extra presses during a request. A stale page can still exit.
        self.state.book.visit.as_ref().is_some_and(|v| {
            v.page == Page::Macros && (v.pending.is_some() || v.macros.typing.is_some())
        })
    }

    pub(crate) fn macro_capture(&self, m: &Value) -> Option<Capture> {
        self.macro_capture_at(m, Clock::now())
    }

    pub(in crate::input_controls) fn macro_capture_at(
        &self,
        m: &Value,
        now: Clock,
    ) -> Option<Capture> {
        let v = self.capture_at(Page::Macros, now)?;
        let hub = self.state.fresh_hub(now).ok()?;
        if hub.data["typing"] != false || v.macros.doc != *m || v.macros.typing.is_some() {
            return None;
        }
        v.macros.row.as_ref()?.current(hub, now)?;
        Some(Capture {
            visit: v.opened,
            revision: m["n"].as_u64()?,
        })
    }

    pub(crate) fn macro_copies(&self, m: &Value) -> Option<(u64, u64, u64)> {
        let (n, ack) = self.state.book.visit.as_ref()?.macros.ack.as_ref()?;
        let w = &ack["w"];
        if m["ack"] != *n
            || m["sv"] != true
            || ack["ok"] != true
            || w["tab"] != m["tab"]
            || w["len"] != m["mac"]["len"]
        {
            return None;
        }
        Some((w["r"].as_u64()?, w["f"].as_u64()?, w["s"].as_u64()?))
    }

    pub(crate) fn macro_action(&mut self, m: &Value, capture: Capture, action: Action) {
        self.macro_at(m, capture, action, Clock::now());
    }

    pub(in crate::input_controls) fn macro_at(
        &mut self,
        m: &Value,
        capture: Capture,
        action: Action,
        now: Clock,
    ) -> bool {
        self.collect_reply();
        if self.macro_capture_at(m, now) != Some(capture) {
            return false;
        }
        let Some(command) = self
            .state
            .fresh_hub(now)
            .ok()
            .and_then(|hub| action.command(m, hub))
        else {
            return false;
        };
        // A slot press reports its focus before A, X or Y reports the action.
        let expected = capture
            .revision
            .saturating_add(command.columns.len() as u64);
        if let Err(why) = self.book_command(Page::Macros, capture.visit, command, now) {
            self.state.book.status = why.into();
            return false;
        }
        let feed = &mut self.state.book.visit.as_mut().unwrap().macros;
        feed.expected = expected;
        feed.ack = None;
        true
    }

    // The door only leases the row. Hold and release are keys on that lease.
    pub(super) fn advance_macros(&mut self, now: Clock) -> bool {
        let Some(v) = &self.state.book.visit else {
            return true;
        };
        let Ok(hub) = self.state.fresh_hub(now) else {
            return true;
        };
        let owner = v.owner.filter(|(at, _)| fresh(*at, now)).map(|(_, o)| o);
        if v.leaving.is_none() && v.confirmed {
            if v.macros.typing.is_some()
                && v.pending.is_none()
                && let Err(why) = self.type_chunk(now)
            {
                self.state.book.failed(why.into());
            }
            return false;
        }
        let Some(row) = v.macros.row.as_ref().and_then(|r| r.current(hub, now)) else {
            return true;
        };
        let leaving = v.leaving.is_some();
        if v.macros.requested() != leaving || hub.data["typing"] != false {
            return true;
        }
        let Ok(aim) = row.aim(u32::from(leaving)) else {
            return true;
        };
        let mut cells = vec![hub.tap(aim, now)];
        if leaving && owner == Some(Owner::HeldInCombat) {
            let Ok(release) = taps(hub, now, "idlg", &[24]) else {
                return true;
            };
            cells.extend(release);
        }
        if self
            .post_batch(cells, PostOrigin::Book, now.steady)
            .is_err()
        {
            self.state
                .book
                .failed("WoW touch transport is unavailable.".into());
        } else if leaving {
            self.state.book.visit = None;
        } else if let Some(v) = &mut self.state.book.visit {
            v.macros.hold = Some(now.wall);
        }
        true
    }
}

// Only the borrowed field is eligible. Recheck each prefix against the game's
// byte count and hash before sending more letters or the single Done press.
pub(super) struct Field {
    id: u64,
    name: &'static str,
    text: String,
    offset: usize,
    verified: bool,
}

fn letter(code: u8) -> (&'static str, u32) {
    let c = u32::from(code);
    match code {
        32..=47 => ("chq", c - 8),
        48..=87 => ("chr", c - 48),
        _ => ("chs", c - 88),
    }
}

impl Field {
    fn receive(&self, doc: &Map<String, Value>) -> Result<bool, ()> {
        if self.verified
            || !doc.get("v").is_some_and(|v| v == "chat43")
            || !doc.get("ty").is_some_and(|v| v == "FIELD")
            || !doc.get("field").is_some_and(|v| v == self.name)
            || !doc.get("ok").is_some_and(|v| v == true)
        {
            return Err(());
        }
        if !doc.get("op").is_some_and(|v| v == "body") {
            return Ok(false);
        }
        let hash = self.text.as_bytes()[..self.offset]
            .iter()
            .fold(0u32, |h, b| (h * 31 + u32::from(*b)) % 16_777_213);
        (doc.get("into").is_some_and(|v| v == "body")
            && doc.get("len").is_some_and(|v| v == self.offset as u64)
            && doc.get("h").is_some_and(|v| v == hash))
        .then_some(true)
        .ok_or(())
    }

    fn chunk(&self) -> (Vec<(&'static str, u32)>, usize) {
        let mut keys = Vec::new();
        if self.offset == 0 {
            keys.push(("chq", 13));
        }
        let mut end = self.offset;
        for &byte in &self.text.as_bytes()[self.offset..] {
            let prefix = (byte >= 128).then_some(("chcmd", u32::from(byte >> 6)));
            let key = letter(if byte < 128 { byte } else { 32 + (byte & 63) });
            // Three 100 ms gaps keep repeats beyond TapPad's 250 ms filter.
            if keys.len() >= 12
                || keys
                    .iter()
                    .rev()
                    .take(2)
                    .any(|&k| k == key || Some(k) == prefix)
            {
                break;
            }
            keys.extend(prefix);
            keys.push(key);
            end += 1;
        }
        keys.push(("chq", 15));
        (keys, end)
    }
}

impl InputControls {
    pub(crate) fn macro_text(&mut self, m: &Value, capture: Capture, text: String) {
        self.start_field(m, capture, text, Clock::now());
    }

    pub(in crate::input_controls) fn start_field(
        &mut self,
        m: &Value,
        capture: Capture,
        text: String,
        now: Clock,
    ) -> bool {
        let k = &m["kbd"];
        let Some(id) = m["kid"].as_u64() else {
            return false;
        };
        let Some(name) = ["macline", "macname", "macnew", "macsearch", "macunit"]
            .into_iter()
            .find(|&s| k["name"] == s)
        else {
            return false;
        };
        let Some(max) = integer(&k["max"], 1, 255) else {
            return false;
        };
        if self.macro_capture_at(m, now) != Some(capture)
            || m["mode"] != "kbd"
            || text.len() > max as usize
            || text.chars().any(|c| c == '|' || c.is_control())
            || (name != "macsearch" && text.trim().is_empty())
        {
            return false;
        }
        let book = &mut self.state.book;
        let feed = &mut book.visit.as_mut().unwrap().macros;
        if feed.borrowed.as_deref() != Some(name) {
            book.status = "Not saved. Reopen the text field in WoW.".into();
            return false;
        }
        feed.ack = None;
        feed.expected = capture.revision.saturating_add(1);
        feed.typing = Some(Field {
            id,
            name,
            text,
            offset: 0,
            verified: false,
        });
        book.status = "Checking text with WoW…".into();
        self.advance_book(now);
        true
    }

    fn type_chunk(&mut self, now: Clock) -> Result<(), &'static str> {
        let v = self.capture_at(Page::Macros, now).ok_or(CHANGED)?;
        let hub = self.state.fresh_hub(now)?;
        let field = v.macros.typing.as_ref().unwrap();
        let m = &v.macros.doc;
        if m["kid"] != field.id
            || m["kbd"]["name"] != field.name
            || hub.data["typing"] != false
            || v.macros
                .row
                .as_ref()
                .and_then(|r| r.current(hub, now))
                .is_none()
            || (!matches!(field.name, "macsearch" | "macunit") && !can_write(m, hub))
        {
            return Err(UNSAVED);
        }
        let done = field.offset == field.text.len() && field.verified;
        let (keys, offset) = if done {
            (vec![("chq", 23)], 0)
        } else {
            field.chunk()
        };
        let op = if done {
            if matches!(field.name, "macsearch" | "macunit") {
                "refresh"
            } else {
                field.name
            }
        } else {
            "field"
        };
        let mut cells = Vec::new();
        for (row, key) in keys {
            cells.extend(taps(hub, now, row, &[key])?);
        }
        self.send(
            Dispatch::TapBatch(cells, Duration::from_millis(100)),
            PostOrigin::Book,
            now.steady,
        )
        .map_err(|_| UNSAVED)?;
        let v = self.state.book.visit.as_mut().unwrap();
        v.pending = Some(Pending {
            sent: now.wall,
            op,
            id: None,
        });
        if done {
            v.macros.typing = None;
        } else {
            let field = v.macros.typing.as_mut().unwrap();
            field.offset = offset;
            field.verified = false;
        }
        Ok(())
    }
}

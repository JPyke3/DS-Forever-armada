use super::*;
use std::collections::VecDeque;
pub(crate) mod chat;
pub(crate) mod collections;
pub(crate) mod macros;
use crate::world::{Legacy, LegacySection};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Legacy,
    Collections,
    Macros,
    Chat,
}

impl Page {
    fn guest(self) -> &'static str {
        match self {
            Self::Legacy => "spells",
            Self::Collections => "collections",
            Self::Macros => "macros",
            Self::Chat => "pad:chat",
        }
    }

    fn door(self, open: bool) -> (&'static str, Vec<u32>) {
        match self {
            Self::Legacy => ("padtab", vec![39, 38, 0, 6, u32::from(!open)]),
            Self::Collections => ("padtab", vec![39, 38, 0, if open { 7 } else { 8 }]),
            Self::Chat => ("qact", vec![if open { 14 } else { 15 }]),
            Self::Macros => ("padtab", vec![39, 34]),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LegacyAction {
    Section(LegacySection),
    Tree(i64),
    Node(i64),
    Category(i64),
    Add(i64),
    Remove(i64),
    Undo,
    Reset,
    Apply,
    Cancel,
}

struct Command {
    row: &'static str,
    columns: Vec<u32>,
    ack: Option<(&'static str, Option<String>)>,
}

impl LegacyAction {
    fn command(self, data: &Legacy, combat: bool) -> Option<Command> {
        use LegacyAction::*;
        let room = data.room.as_ref()?;
        let ctl = data.ctl.as_ref()?;
        if !room.unlocked || ctl.locked || ctl.busy || room.version.as_deref() != Some("l2") {
            return None;
        }
        let edit = room.section == LegacySection::Trees
            && room.config.is_some()
            && room.editable != Some(false);
        let selected = |id| {
            let node = room
                .nodes
                .iter()
                .find(|n| n.tree == room.tree && n.id == id)?;
            let detail = data.detail.as_ref()?;
            (edit
                && room.selected == Some(id)
                && detail.id == Some(id)
                && detail.tree == Some(room.tree)
                && detail.rank == node.rank)
                .then_some(node)
        };
        let mut row = "talents";
        let mut ack = None;
        let column = match self {
            Section(section) if section != room.section => 10 + section as u32,
            Tree(tree @ 1..=3)
                if room.section == LegacySection::Trees
                    && tree != room.tree
                    && room.trees.get(tree as usize - 1).is_some() =>
            {
                5 + tree as u32
            }
            Node(id) if room.section == LegacySection::Trees && room.selected != Some(id) => {
                let n = room
                    .nodes
                    .iter()
                    .find(|n| n.tree == room.tree && n.id == id)?;
                let (Some(c @ 0..=3), Some(r @ 0..=3)) = (n.column, n.row) else {
                    return None;
                };
                row = "talentn";
                (c + 4 * r) as u32
            }
            Category(id) if room.section == LegacySection::Challenges => {
                row = "talentn";
                16 + room
                    .categories
                    .iter()
                    .take(20)
                    .position(|cat| cat.id == id)? as u32
            }
            Add(id) if selected(id)?.can_add => {
                ack = Some(("add", Some(id.to_string())));
                2
            }
            Remove(id) => {
                let n = selected(id)?;
                if !n.can_remove || n.bought? <= 0 || (combat && n.rank <= n.active?) {
                    return None;
                }
                ack = Some(("remove", Some(id.to_string())));
                3
            }
            Undo if edit && room.staged => {
                ack = Some(("undo", None));
                4
            }
            Apply if edit && !combat && room.staged => {
                ack = Some(("apply", None));
                5
            }
            Reset if edit => {
                let tree = room.trees.get(room.tree as usize - 1)?;
                if tree.no_refund || tree.spent <= 0 {
                    return None;
                }
                ack = Some(("reset", None));
                9
            }
            Cancel if ctl.boxed.is_some() => 10,
            _ => return None,
        };
        Some(Command {
            row,
            columns: vec![column],
            ack,
        })
    }
}

#[derive(Default)]
pub(super) struct Book {
    tip_lease: Option<Clock>,
    stick: Option<(Instant, f32)>,
    wanted: Option<Page>,
    chat: chat::Feed,
    window: Option<SystemTime>,
    visit: Option<Visit>,
    back: bool,
    status: String,
}

struct Visit {
    page: Page,
    opened: SystemTime,
    leaving: Option<Instant>,
    confirmed: bool,
    controller: bool,
    data: Option<SystemTime>,
    owner: Option<(SystemTime, Owner)>,
    seen: i64,
    presses: VecDeque<PadPress>,
    collections: collections::Feed,
    macros: macros::Feed,
    pending: Option<Pending>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Owner {
    Enter,
    Held,
    HeldInCombat,
    Away,
}

struct Pending {
    sent: SystemTime,
    op: &'static str,
    id: Option<String>,
}

impl Visit {
    fn press(&mut self, count: i64, key: Option<&str>) {
        if let Some(key) = key.and_then(PadPress::parse)
            && self.confirmed
            && self.leaving.is_none()
            && count > self.seen
            && self
                .owner
                .is_some_and(|(_, owner)| matches!(owner, Owner::Held | Owner::HeldInCombat))
        {
            self.controller = true;
            self.seen = count;
            if self.presses.len() < 16 {
                self.presses.push_back(key);
            }
        }
    }

    fn held(&self, now: Clock) -> bool {
        self.confirmed
            && self.controller
            && self.leaving.is_none()
            && self.owner.is_some_and(|(at, owner)| {
                matches!(owner, Owner::Held | Owner::HeldInCombat) && fresh(at, now)
            })
            && self.data.is_some_and(|at| fresh(at, now))
    }
}

fn fresh(at: SystemTime, now: Clock) -> bool {
    now.wall
        .duration_since(at)
        .is_ok_and(|age| age < FRESH_TIME)
}

// Calendar's guests advertise the new tenant before the next hub catches up.
struct SharedRow {
    name: &'static str,
    stamp: SystemTime,
    padtab: TapRow,
    row: TapRow,
}

impl SharedRow {
    fn parse(pad: &Value, name: &'static str, columns: u32, stamp: SystemTime) -> Option<Self> {
        let row = TapRow::parse(pad, name).ok()?;
        if pad["rows"][name] != 46 || row.columns != columns || pad["rows"]["padtab"] != 2 {
            return None;
        }
        Some(Self {
            name,
            stamp,
            padtab: TapRow::parse(pad, "padtab").ok()?,
            row,
        })
    }

    fn current(&self, hub: &FreshHub, now: Clock) -> Option<&TapRow> {
        let pad = &hub.data["pad"];
        if !fresh(self.stamp, now) || self.padtab != TapRow::parse(pad, "padtab").ok()? {
            return None;
        }
        if hub.published > self.stamp
            && TapRow::parse(pad, self.name).ok().as_ref() != Some(&self.row)
        {
            return None;
        }
        Some(&self.row)
    }
}

impl Book {
    pub(super) fn releasing_macros(&self) -> bool {
        self.visit
            .as_ref()
            .is_some_and(|v| v.page == Page::Macros && v.leaving.is_some())
    }

    pub(super) fn observe(&mut self, doc: &Map<String, Value>, stamp: SystemTime) {
        self.chat.observe(doc, stamp);
        if doc.get("type").and_then(Value::as_str) == Some("gwin") {
            self.collection_window(doc, stamp);
            return;
        }
        let Some(v) = &mut self.visit else { return };
        if stamp < v.opened {
            return;
        }
        match doc.get("type").and_then(Value::as_str) {
            Some("interact") => {
                if v.owner.is_some_and(|(at, _)| at > stamp) {
                    return;
                }
                let guest = v.page.guest();
                let owner = if doc.get("holder").and_then(Value::as_str) == Some(guest) {
                    if doc
                        .get("fightLeave")
                        .is_some_and(|c| c["row"] == "idlg" && c["col"] == 24)
                    {
                        Owner::HeldInCombat
                    } else {
                        Owner::Held
                    }
                } else if doc
                    .get("enter")
                    .is_some_and(|c| c["for"] == guest && c["row"] == "idlg" && c["col"] == 25)
                {
                    Owner::Enter
                } else {
                    Owner::Away
                };
                if !matches!(owner, Owner::Held | Owner::HeldInCombat) {
                    v.presses.clear();
                    v.cancel_macro_text(&mut self.status);
                    if v.page == Page::Chat {
                        self.chat.cancel();
                    }
                }
                if v.page == Page::Chat {
                    v.controller = matches!(owner, Owner::Held | Owner::HeldInCombat);
                    v.data = Some(stamp);
                }
                v.owner = Some((stamp, owner));
            }
            Some("guestack")
                if v.page == Page::Chat
                    && doc.get("id").is_some_and(|id| id == "chat")
                    && doc.get("op").is_some_and(|op| op == "hold") =>
            {
                v.confirmed = doc.get("ok").is_some_and(|ok| ok == true);
            }
            Some("guestpad")
                if v.page == Page::Chat && doc.get("id").is_some_and(|id| id == "chat") =>
            {
                if doc.contains_key("lost") {
                    v.controller = false;
                    v.presses.clear();
                    self.chat.cancel();
                } else if let Some(count) = doc.get("n").and_then(Value::as_i64) {
                    v.press(count, doc.get("k").and_then(Value::as_str));
                }
            }
            Some("spellsctl") if v.page == Page::Legacy => {
                let Some(ctl) = doc.get("ctl") else { return };
                let active = ctl["on"] == true && ctl["pg"] == "legacy" && ctl["via"] == "touch";
                if v.confirmed && !active {
                    self.back = self.wanted == Some(v.page) && v.leaving.is_none();
                    if self.back {
                        self.wanted = None;
                    }
                    if ctl["on"] == true || !matches!(v.owner, Some((_, Owner::HeldInCombat))) {
                        self.visit = None;
                        return;
                    }
                }
                v.confirmed = active;
            }
            Some("legacyctl") if v.page == Page::Legacy => {
                v.controller = doc
                    .get("c")
                    .is_some_and(|c| c.is_object() && c["note"] != "leave");
            }
            Some("legacy") if v.page == Page::Legacy => {
                v.data = doc.get("l").filter(|l| l.is_object()).map(|_| stamp);
            }
            Some("coll" | "collpad") if v.page == Page::Collections => {
                if v.collection_report(doc, stamp) && v.leaving.is_none() {
                    self.back = true;
                }
            }
            Some("macros" | "macpad" | "macack" | "chatt") if v.page == Page::Macros => {
                if v.macro_report(doc, stamp, &mut self.status) && v.leaving.is_none() {
                    self.back = true;
                    self.wanted = None;
                    self.visit = None;
                }
            }
            Some(kind @ ("legacyack" | "collack"))
                if matches!(
                    (kind, v.page),
                    ("legacyack", Page::Legacy) | ("collack", Page::Collections)
                ) =>
            {
                let Some(p) = &mut v.pending else { return };
                let ok = doc.get("ok").and_then(Value::as_bool) == Some(true);
                let id = crate::world::doc_id(doc, "id");
                if stamp < p.sent
                    || (kind == "collack" && doc.get("v").and_then(Value::as_str) != Some("co3"))
                    || doc.get("op").and_then(Value::as_str) != Some(p.op)
                    || (id != p.id && !(p.op == "pick" && !ok && id.is_none()))
                {
                    return;
                }
                if p.op == "pick" {
                    v.collections.acknowledged(ok);
                }
                if !ok {
                    self.status = doc
                        .get("why")
                        .and_then(Value::as_str)
                        .unwrap_or("WoW refused the request.")
                        .into();
                } else if p.op == "apply" {
                    p.op = "applied";
                    self.status = "Applying changes…".into();
                    return;
                } else {
                    self.status = if p.op == "applied" {
                        "Changes applied.".into()
                    } else {
                        String::new()
                    };
                }
                v.pending = None;
            }
            _ => {}
        }
    }

    pub(super) fn tip_axis(&mut self, at: SystemTime, y: i64, now: Clock) {
        if self.tip_lease.is_some_and(|lease| at >= lease.wall) {
            self.stick = Some((now.steady, y as f32 / 100.));
        }
    }

    pub(super) fn invalidate(&mut self) {
        *self = Self {
            back: self.back || self.wanted.is_some(),
            chat: self.chat.interrupted(),
            ..Self::default()
        };
    }

    pub(super) fn failed(&mut self, error: String) {
        self.chat.cancel();
        self.status = error;
        if let Some(v) = &mut self.visit {
            v.pending = None;
            v.macros.typing = None;
        }
    }
}

pub(super) fn taps(
    hub: &FreshHub,
    now: Clock,
    name: &str,
    columns: &[u32],
) -> Result<Vec<Tap>, &'static str> {
    let pad = &hub.data["pad"];
    let row = TapRow::parse(pad, name)?;
    let (index, size) = match name {
        "padtab" => (2, 40),
        "qact" => (6, 40),
        "chq" => (23, 40),
        "chr" => (24, 40),
        "chs" => (25, 40),
        "chcmd" => chat::command_row(row.columns, columns)?,
        "idlg" => (9, 40),
        "pause" => (10, 60),
        "party" => (12, 40),
        "radial" => (32, 30),
        "talents" => (40, 40),
        "talentn" => (41, 40),
        _ => return Err(BAD_CELL),
    };
    if pad["rows"][name] != index || row.columns != size {
        return Err(BAD_CELL);
    }
    columns
        .iter()
        .map(|&col| Ok(hub.tap(row.aim(col)?, now)))
        .collect()
}

impl InputControls {
    pub(crate) fn book_presses(&mut self) -> VecDeque<PadPress> {
        self.book_presses_at(Clock::now())
    }

    pub(in crate::input_controls) fn book_presses_at(&mut self, now: Clock) -> VecDeque<PadPress> {
        let Some(v) = &mut self.state.book.visit else {
            return VecDeque::new();
        };
        let presses = std::mem::take(&mut v.presses);
        if v.held(now) {
            presses
        } else {
            VecDeque::new()
        }
    }

    pub(crate) fn book_page(&mut self, page: Option<Page>) {
        self.book_page_at(page, Instant::now());
    }

    pub(super) fn book_page_at(&mut self, page: Option<Page>, now: Instant) {
        let book = &mut self.state.book;
        book.chat.cancel();
        book.wanted = page;
        book.back = false;
        book.status.clear();
        if let Some(v) = &mut book.visit {
            if v.page == Page::Macros && !v.macros.requested() {
                book.visit = None;
                return;
            }
            v.leaving = Some(now + POST_TIME);
            v.pending = None;
            v.macros.typing = None;
        }
    }

    pub(crate) fn book_back(&mut self) -> bool {
        std::mem::take(&mut self.state.book.back)
    }

    pub(crate) fn book_status(&self) -> &str {
        &self.state.book.status
    }

    pub(crate) fn book_capture(&self, page: Page) -> Option<SystemTime> {
        self.capture_at(page, Clock::now()).map(|v| v.opened)
    }

    fn capture_at(&self, page: Page, now: Clock) -> Option<&Visit> {
        let book = &self.state.book;
        let visit = book.visit.as_ref()?;
        (book.wanted == Some(page)
            && page == visit.page
            && visit.held(now)
            && visit.pending.is_none())
        .then_some(visit)
    }

    pub(crate) fn tip_axis(&self, now: Instant) -> f32 {
        self.state
            .book
            .stick
            .filter(|(at, _)| now.duration_since(*at) < Duration::from_millis(250))
            .map_or(0., |(_, y)| y)
    }

    pub(crate) fn tip_stick(&mut self, clipped: bool) -> bool {
        self.tip_stick_at(clipped, Clock::now());
        self.state.book.tip_lease.is_some() || matches!(self.pending, Some(PostOrigin::TipStick))
    }

    pub(super) fn tip_stick_at(&mut self, clipped: bool, now: Clock) {
        self.collect_reply();
        let last = self.state.book.tip_lease;
        if !clipped {
            self.state.book.stick = None;
        }
        if last.is_some() == clipped
            && last.is_none_or(|at| now.steady.duration_since(at.steady) < Duration::from_secs(4))
        {
            return;
        }
        let Ok(hub) = self.state.fresh_hub(now) else {
            return;
        };
        if !self.book_idle(now) || (clipped && hub.data["typing"] != false) {
            return;
        }
        // Book b107, fourth page, code 39. Columns 39 and 0 both repeat
        // within this batch. TapPad ignores repeats inside 250 ms.
        let columns = [39, 38, 0, 39, u32::from(clipped)];
        let gap = Duration::from_millis(150);
        let Ok(batch) = taps(hub, now, "padtab", &columns) else {
            return;
        };
        if hub.expires <= now.steady + gap * 4 {
            return;
        }
        if self
            .send(
                Dispatch::TapBatch(batch, gap),
                PostOrigin::TipStick,
                now.steady,
            )
            .is_ok()
        {
            self.state.book.tip_lease = clipped.then_some(now);
            self.state.next = Some(now.steady + gap * 4 + COOLDOWN);
        }
    }

    pub(super) fn book_idle(&self, now: Clock) -> bool {
        self.pending.is_none()
            && self.state.setting.is_none()
            && !self.spell_request_pending()
            && self.state.next.is_none_or(|at| at <= now.steady)
            && self.state.settled_at.is_none_or(|at| at <= now.steady)
    }

    pub(crate) fn finish_book(&mut self) -> bool {
        self.advance_book(Clock::now());
        self.state.book.visit.is_none() && !matches!(self.pending, Some(PostOrigin::Book))
    }

    pub(super) fn advance_book(&mut self, now: Clock) {
        let book = &mut self.state.book;
        if let Some(v) = &mut book.visit {
            if v.leaving.is_some_and(|until| now.steady >= until) {
                book.visit = None;
            } else if v
                .pending
                .as_ref()
                .is_some_and(|p| now.wall >= p.sent + FRESH_TIME)
            {
                book.failed("WoW did not confirm the request.".into());
            }
        }
        if !self.book_idle(now) {
            return;
        }
        if self
            .state
            .book
            .visit
            .as_ref()
            .is_some_and(|v| v.page == Page::Macros)
            && self.advance_macros(now)
        {
            return;
        }
        let Ok(hub) = self.state.fresh_hub(now) else {
            return;
        };
        let book = &self.state.book;
        let (row, columns, page) = match &book.visit {
            None => {
                let Some(page) = book.wanted else { return };
                // The lazy macro row cannot be created or leased in combat.
                if page == Page::Macros && hub.data["combat"] != false {
                    self.state.book.status =
                        "Waiting for combat to end before opening macros.".into();
                    return;
                }
                if hub.data["typing"] != false || self.state.armada_pad.releasing(now.steady) {
                    return;
                }
                let (row, cells) = page.door(true);
                (row, cells, page)
            }
            Some(v) => {
                let owner = v.owner.filter(|(at, _)| fresh(*at, now)).map(|(_, o)| o);
                if v.leaving.is_some() {
                    if v.page != Page::Chat && !v.confirmed && owner != Some(Owner::HeldInCombat) {
                        return;
                    }
                    let (row, columns) = v.page.door(false);
                    let mut cells = taps(hub, now, row, &columns);
                    if owner == Some(Owner::HeldInCombat) {
                        cells = cells.and_then(|mut cells| {
                            cells.extend(taps(hub, now, "idlg", &[24])?);
                            Ok(cells)
                        });
                    }
                    if let Ok(cells) = cells
                        && self.post_batch(cells, PostOrigin::Book, now.steady).is_ok()
                    {
                        self.state.book.visit = None;
                    }
                    return;
                }
                if v.pending.as_ref().is_some_and(|p| p.op == "open-window") {
                    self.open_collection_window(now);
                    return;
                }
                if owner != Some(Owner::Enter) || !v.confirmed || hub.data["combat"] != true {
                    return;
                }
                ("idlg", vec![25], v.page)
            }
        };
        let result = taps(hub, now, row, &columns).and_then(|batch| {
            // TapPad drops repeats within 250 ms. Legacy's door visits column 0 twice.
            let gap = if row == "padtab" && page == Page::Legacy {
                Duration::from_millis(150)
            } else {
                Duration::ZERO
            };
            self.send(Dispatch::TapBatch(batch, gap), PostOrigin::Book, now.steady)
                .map_err(|_| "WoW touch transport is unavailable.")
        });
        let book = &mut self.state.book;
        if let Err(why) = result {
            book.failed(why.into());
        } else if let Some(v) = &mut book.visit {
            v.owner = None;
        } else {
            book.visit = Some(Visit {
                page,
                opened: now.wall,
                confirmed: false,
                controller: false,
                leaving: None,
                data: None,
                owner: None,
                seen: 0,
                presses: VecDeque::new(),
                collections: Default::default(),
                macros: Default::default(),
                pending: None,
            });
            book.status.clear();
        }
    }

    pub(crate) fn legacy_enabled(&self, data: &Legacy, action: LegacyAction) -> bool {
        let now = Clock::now();
        self.capture_at(Page::Legacy, now).is_some()
            && self.state.fresh_hub(now).is_ok_and(|hub| {
                hub.data["typing"] == false
                    && action
                        .command(
                            data,
                            hub.data["combat"] != false
                                || data.room.as_ref().is_none_or(|r| r.combat),
                        )
                        .is_some()
            })
    }

    pub(crate) fn legacy_action(
        &mut self,
        data: &Legacy,
        capture: SystemTime,
        action: LegacyAction,
    ) {
        self.legacy_at(data, capture, action, Clock::now());
    }

    pub(super) fn legacy_at(
        &mut self,
        data: &Legacy,
        capture: SystemTime,
        action: LegacyAction,
        now: Clock,
    ) {
        let result = self
            .state
            .fresh_hub(now)
            .and_then(|hub| {
                let combat =
                    hub.data["combat"] != false || data.room.as_ref().is_none_or(|r| r.combat);
                action
                    .command(data, combat)
                    .ok_or("The Legacy selection changed.")
            })
            .and_then(|command| self.book_command(Page::Legacy, capture, command, now));
        if result.is_ok()
            && matches!(
                action,
                LegacyAction::Section(_)
                    | LegacyAction::Tree(_)
                    | LegacyAction::Category(_)
                    | LegacyAction::Node(_)
            )
            && let Some(v) = &mut self.state.book.visit
        {
            v.data = None;
        }
        if let Err(why) = result {
            self.state.book.status = why.into();
        }
    }

    fn book_command(
        &mut self,
        page: Page,
        capture: SystemTime,
        command: Command,
        now: Clock,
    ) -> Result<(), &'static str> {
        if !self
            .capture_at(page, now)
            .is_some_and(|v| v.opened == capture)
        {
            return Err("Waiting for WoW to confirm this room.");
        }
        let hub = self.state.fresh_hub(now)?;
        if !self.book_idle(now) || hub.data["typing"] != false {
            return Err("WoW is busy. Try again.");
        }
        let batch = if matches!(command.row, "coll" | "mac") {
            let row = self
                .state
                .book
                .visit
                .as_ref()
                .and_then(|v| match page {
                    Page::Collections => v.collections.row(hub, now),
                    Page::Macros => v.macros.row.as_ref()?.current(hub, now),
                    _ => None,
                })
                .ok_or(BAD_CELL)?;
            command
                .columns
                .into_iter()
                .map(|col| Ok(hub.tap(row.aim(col)?, now)))
                .collect::<Result<Vec<_>, &'static str>>()?
        } else {
            taps(hub, now, command.row, &command.columns)?
        };
        let gap = if command.row == "coll" {
            Duration::from_millis(120)
        } else {
            Duration::ZERO
        };
        self.send(Dispatch::TapBatch(batch, gap), PostOrigin::Book, now.steady)
            .map_err(|_| "WoW touch transport is unavailable.")?;
        let book = &mut self.state.book;
        book.status.clear();
        if let Some((op, id)) = command.ack {
            book.visit.as_mut().unwrap().pending = Some(Pending {
                sent: now.wall,
                op,
                id,
            });
            book.status = "Waiting for WoW…".into();
        }
        Ok(())
    }
}

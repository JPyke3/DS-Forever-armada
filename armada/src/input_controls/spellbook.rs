use super::*;

const GESTURE: Duration = Duration::from_millis(1750);
const DIALOG_CHANGED: &str = "The Spellbook changed. Select the spell again.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Spell {
    pub id: u32,
    number: u32,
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
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Destination {
    Controller { combat: bool },
    Bar { combat: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpellAction {
    Start(Spell),
    Tab(Spell, Destination),
    Slot(Spell, bool, u8),
    EditButton {
        capture: u64,
        revision: u64,
        edit: Edit,
    },
    Close(u64),
}

impl SpellAction {
    fn spell(self) -> Option<Spell> {
        match self {
            Self::Start(s) | Self::Tab(s, _) | Self::Slot(s, ..) => Some(s),
            Self::Close(_) | Self::EditButton { .. } => None,
        }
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

pub(crate) fn bar_available(bar: &Value, combat: bool) -> bool {
    bar["n"] == 8
        && bar["pp"]
            .as_array()
            .is_some_and(|p| p.as_slice() == [39, 19])
        && bar["e"].is_array()
        && (!combat || (bar["fl"] == 1 && bar["show"] == 1 && bar["f"].is_array()))
}

#[derive(Default)]
pub(super) struct SpellFeed {
    book: Option<(SystemTime, Value)>,
    bar: Option<(SystemTime, Value)>,
    ctl: Option<(SystemTime, Value)>,
    visit: Visit,
    request: Option<Request>,
    release: Option<(Release, SystemTime)>,
    pub(super) status: String,
}

struct Request {
    action: SpellAction,
    sent: SystemTime,
    expires: SystemTime,
    ticket: Option<u64>,
    accepted: Option<bool>,
}

impl SpellFeed {
    pub(super) fn observe(&mut self, doc: &Map<String, Value>, stamp: SystemTime) {
        let (target, value) = match doc.get("type").and_then(Value::as_str) {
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
                            self.status = "WoW could not give the Controller room focus.".into();
                        }
                    }
                    Visit::Held(id) if controller_capture(&value) != Some(id) => {
                        self.visit = Visit::Released;
                        self.request = None;
                    }
                    _ => {}
                }
            }
            *target = Some((stamp, value));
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
            return edit
                .groups()?
                .into_iter()
                .map(|g| column(&format!("vb{g}")))
                .collect();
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
        if let SpellAction::Start(spell) = action {
            if ctl["mode"] != "book" || !ctl["bind"].is_null() {
                return Err(DIALOG_CHANGED);
            }
            return Ok(vec![
                column(&format!("vb{}", spell.number / 13))?,
                column(&format!("vo{}", spell.number % 13))?,
            ]);
        }
        let spell = action.spell().expect("assignment requires a spell");
        if ctl["on"] != true || ctl["sel"] != spell.id {
            return Err(DIALOG_CHANGED);
        }
        if ctl["bind"] != spell.id || destination(ctl).is_none() {
            return Err(DIALOG_CHANGED);
        }
        let (combat, code) = match action {
            SpellAction::Tab(_, Destination::Controller { combat }) => {
                return Ok(vec![column(if combat { "bfon" } else { "bfoff" })?]);
            }
            SpellAction::Tab(_, Destination::Bar { combat }) => {
                (combat, if combat { 10 } else { 9 })
            }
            SpellAction::Slot(_, combat, slot @ 1..=8)
                if destination(ctl) == Some(Destination::Bar { combat }) =>
            {
                (combat, slot)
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
    if pad["rows"]["spells"] != 3 || pad["sizes"]["spells"] != 40 {
        return Err(BAD_CELL);
    }
    let mut tap = hub.tap(TapRow::parse(pad, "spells")?.aim(col)?, now);
    tap.expires = tap.expires.min(expires);
    Ok(tap)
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
        if self.pending.is_some()
            || self.state.setting.is_some()
            || self.state.spells.request.is_some()
            || self.state.next.is_some_and(|at| now.steady < at)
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
        self.post(tap, PostOrigin::Spell, now.steady)?;
        self.state.spells.status = "Waiting for WoW…".into();
        self.state.spells.request = Some(Request {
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

    pub(crate) fn spell_request_pending(&self) -> bool {
        self.state.spells.request.is_some()
    }

    pub(crate) fn cancel_spell_request(&mut self) {
        self.state.spells.request = None;
        self.state.spells.status.clear();
    }

    pub(crate) fn leave_spellbook(&mut self) {
        self.leave_spellbook_at(SystemTime::now());
    }

    pub(super) fn leave_spellbook_at(&mut self, now: SystemTime) {
        let feed = &mut self.state.spells;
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
        self.state.spells.release.is_none() && self.state.spells.request.is_none()
    }

    pub(crate) fn enter_spellbook(&mut self) {
        if matches!(self.state.spells.release, Some((Release::Book, _))) {
            self.state.spells.release = None;
        }
        self.state.spells.status.clear();
    }

    pub(super) fn advance_spell(&mut self, now: Clock) {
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
                        && self.state.setting.is_none()
                        && let Err(error) = self.open_controller(now, deadline)
                    {
                        self.state.spells.status = error.into();
                    }
                }
                Visit::Opening(sent) if now.wall < sent + POST_TIME => {}
                Visit::Queued(_) | Visit::Opening(_) => {
                    self.state.spells.visit = Visit::Idle;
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
            Err(reason) => self.state.spells.status = reason.into(),
        }
    }

    fn advance_spell_request(&mut self, r: &mut Request, now: Clock) -> Result<bool, &'static str> {
        match r.accepted {
            Some(true) => return Ok(false),
            Some(false) if matches!(r.action, SpellAction::EditButton { .. }) => {
                return Err("WoW declined the controller change.");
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
            .map(|col| spell_tap(hub, col, r.expires, now))
            .collect::<Result<Vec<_>, _>>()?;
        self.post_batch(taps, PostOrigin::Spell, now.steady)
            .map_err(|_| "WoW touch transport is unavailable.")?;
        r.ticket = Some(ticket);
        Ok(true)
    }
}

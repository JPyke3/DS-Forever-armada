use super::*;
use crate::world::World;
use std::collections::VecDeque;

const WAIT: &str = "Waiting for fresh profession controls from WoW.";
const CHANGED: &str = "The profession or recipe changed. Select it again.";
const BUSY: &str = "Waiting for WoW to confirm the previous action.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Page,
    Book,
    ResetSkills,
    Free,
    Close,
    Open,
    Select,
    SelectFavorite(bool),
    Favorite(bool),
    Create(u32),
    All,
    Space,
    Back(u32),
    Disenchant(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Intent {
    who: String,
    profession: u32,
    recipe: u32,
    action: Action,
    column: u32,
}

fn unique<'a>(rows: &'a Value, key: &str, id: u32) -> Option<&'a Value> {
    let mut found = rows.as_array()?.iter().filter(|r| r[key] == id);
    let row = found.next()?;
    found.next().is_none().then_some(row)
}

impl Intent {
    pub(crate) fn recheck_space(&self, world: &World) -> Option<Intent> {
        let next = Self::new(world, self.profession, self.recipe, Action::Space)?;
        (next.who == self.who).then_some(next)
    }

    pub(crate) fn matches(&self, page: Option<u32>, recipe: Option<u32>, count: u32) -> bool {
        page == Some(self.profession)
            && (self.recipe == 0 || Some(self.recipe) == recipe)
            && !matches!(self.action,Action::Create(n) if n!=count)
    }

    pub(crate) fn new(world: &World, profession: u32, recipe: u32, action: Action) -> Option<Self> {
        let overview = &world.fields["professions"];
        let who = overview["who"].as_str()?.trim();
        if who.is_empty() || overview["v"] != "p30" || overview["foreign"] == true {
            return None;
        }
        let line = || unique(&overview["list"], "id", profession).filter(|p| p["craft"] == true);
        let ctl = |key: &str| {
            let map = overview["ctl"].as_object()?;
            let col = integer(map.get(key)?, 0, 39)?;
            (map.values().filter(|n| **n == col).count() == 1).then_some(col)
        };
        let column = match action {
            Action::Back(k) | Action::Disenchant(k) => {
                let dialog = world.docs.interact.as_ref()?.craft.as_ref()?;
                let craft = &dialog.craft;
                let cells = &craft["space"]["act"];
                if !dialog.captured
                    || craft["k"] != k
                    || overview["sel"] != recipe
                    || overview["open"] != profession
                    || line()?["name"] != craft["prof"]
                {
                    return None;
                }
                let key = if matches!(action, Action::Disenchant(_)) {
                    if craft["de"] != true
                        || !craft["space"]["rare"].is_null()
                        || !world.live_bags
                        || !world.fields["bags"]["de"].is_object()
                    {
                        return None;
                    }
                    "de"
                } else {
                    "back"
                };
                let col = integer(&cells[key], 0, 39)?;
                if cells.as_object()?.values().filter(|v| **v == col).count() != 1 {
                    return None;
                }
                col
            }
            Action::ResetSkills => 22, // Radial.lua, the current character only
            Action::Page => ctl("page")?,
            Action::Book => ctl("book")?,
            Action::Free => ctl("free")?,
            Action::Close => integer(&overview["cslot"], 0, 0)?,
            Action::Open => {
                let slot = integer(&line()?["oslot"], 2, 39)?;
                unique(&overview["list"], "oslot", slot)?;
                if overview["open"] == profession || !overview["busy"].is_null() {
                    return None;
                }
                slot
            }
            _ => {
                let book = &world.fields["recipes"];
                if line().is_none()
                    || overview["open"] != profession
                    || overview["openListed"] == false
                    || book["id"] != profession
                    || book["who"] != overview["who"]
                    || book["foreign"] == true
                    || book["v"] != "p30"
                    || recipe == 0
                    || !overview["busy"].is_null()
                {
                    return None;
                }
                let r = unique(&book["r"], "id", recipe)?;
                let marked = book["fav"]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|v| *v == recipe));
                if matches!(action,Action::Favorite(want)|Action::SelectFavorite(want) if want==marked)
                {
                    return None;
                }
                if matches!(action, Action::Favorite(_)) && overview["sel"] == recipe {
                    ctl("fav")?
                } else if action == Action::Space && overview["sel"] == recipe {
                    ctl("space")?
                } else if matches!(action, Action::Select | Action::SelectFavorite(_)) {
                    let slot = integer(&r["slot"], 0, 39)?;
                    unique(&book["r"], "slot", slot)?;
                    if overview["sel"] == recipe {
                        return None;
                    }
                    slot
                } else {
                    if overview["sel"] != recipe
                        || r["dis"] == true
                        || r["ench"] == true
                        || (!r["cd"].is_null() && r["cd"] != 0)
                        || r["req"]
                            .as_array()
                            .is_some_and(|req| req.iter().any(|s| s["met"] != true))
                    {
                        return None;
                    }
                    let can = integer(&r["n"], 1, u32::MAX)?;
                    match action {
                        Action::Create(n) if (1..=26).contains(&n) && n <= can => {
                            ctl(&format!("make:{n}"))?
                        }
                        Action::All => ctl("all")?,
                        _ => return None,
                    }
                }
            }
        };
        Some(Self {
            who: who.into(),
            profession,
            recipe,
            action,
            column,
        })
    }
}

#[derive(Default)]
pub(super) struct Feed {
    overview: Option<SystemTime>,
    book: Option<SystemTime>,
    space: Option<SystemTime>,
    favorite: Option<(Intent, Instant)>,
    waiting: Option<Intent>,
    disenchant: Option<Intent>,
    visit: Option<(Action, Instant)>,
    pending: Option<(Intent, Clock)>,
    status: String,
    reset_reply: Option<Result<String, String>>,
    last: u64,
    presses: VecDeque<PadPress>,
}

impl Feed {
    pub(super) fn fail(&mut self, reason: &str) {
        if self
            .pending
            .as_ref()
            .is_some_and(|(i, _)| i.action == Action::ResetSkills)
        {
            self.reset_reply = Some(Err(reason.into()));
        }
        self.pending = None;
        self.status = reason.into();
    }

    pub(super) fn observe(
        &mut self,
        kind: &str,
        doc: &Map<String, Value>,
        at: Option<SystemTime>,
        now: Clock,
    ) {
        let stamp = at.filter(|at| {
            now.wall
                .duration_since(*at)
                .is_ok_and(|age| age < FRESH_TIME)
        });
        match kind {
            "interact" => {
                self.space = stamp.filter(|_| doc.contains_key("craft"));
            }
            "prof" => {
                self.overview = stamp.filter(|at| {
                    self.overview.is_none_or(|old| old <= *at)
                        && doc.get("p").is_some_and(|p| p["list"].is_array())
                });
            }
            "profrec" => {
                self.book = stamp.filter(|at| {
                    self.book.is_none_or(|old| old <= *at)
                        && doc
                            .get("p")
                            .is_some_and(|p| p["r"].is_array() && p["id"].is_u64())
                });
            }
            "profpad" if doc.get("v").is_some_and(|v| v == "p30") => {
                let Some(n) = doc.get("n").and_then(Value::as_u64) else {
                    return;
                };
                if n <= self.last
                    || !stamp.is_some_and(|at| {
                        self.overview.is_some_and(|v| at >= v)
                            && now
                                .wall
                                .duration_since(at)
                                .is_ok_and(|age| age < Duration::from_secs(2))
                    })
                {
                    return;
                }
                self.last = n;
                let press = match doc.get("k").and_then(Value::as_str) {
                    Some("BACK") => Some(PadPress::Navigate(crate::platform::PadButton::Back)),
                    Some(k) => PadPress::parse(k),
                    None => None,
                };
                if self.presses.len() < 16
                    && let Some(press) = press
                {
                    self.presses.push_back(press);
                }
            }
            "dsfreset" if doc.get("col").is_some_and(|v| v == 22) => {
                if let Some((intent, sent)) = &self.pending
                    && intent.action == Action::ResetSkills
                    && stamp.is_some_and(|t| t >= sent.wall)
                {
                    self.reset_reply = Some(if doc.get("ok").is_some_and(|v| v == true) {
                        Ok(intent.who.clone())
                    } else {
                        Err(doc
                            .get("why")
                            .and_then(Value::as_str)
                            .unwrap_or("Reset refused.")
                            .into())
                    });
                    self.pending = None;
                }
            }
            "profack" if doc.get("v").is_some_and(|v| v == "p30") => {
                if doc.get("op").is_some_and(|op| op == "space")
                    && stamp.is_some()
                    && let Some(intent) = self.waiting.as_ref()
                    && doc.get("id").is_some_and(|v| *v == intent.recipe)
                {
                    match doc.get("res").and_then(Value::as_str) {
                        Some("de") => self.disenchant = self.waiting.take(),
                        Some("room" | "back" | "fight") => {
                            self.waiting = None;
                            self.fail(if doc.get("ok").is_some_and(|v| v == true) {
                                "Space available. Press Create to continue."
                            } else {
                                ""
                            });
                        }
                        _ => {}
                    }
                    return;
                }
                let Some((intent, sent)) = &self.pending else {
                    return;
                };
                if stamp.is_none_or(|at| at < sent.wall) {
                    return;
                }
                let op = doc.get("op").and_then(Value::as_str);
                let expected = match intent.action {
                    Action::Select | Action::SelectFavorite(_) => "select",
                    Action::Favorite(_) => "fav",
                    Action::Create(_) => "make",
                    Action::All => "all",
                    Action::Space => "space",
                    Action::Open => "open",
                    _ => return,
                };
                let id = if intent.action == Action::Open {
                    intent.profession
                } else {
                    intent.recipe
                };
                if (op == Some(expected) && doc.get("id").is_some_and(|v| *v == id))
                    || matches!(op, Some("error" | "blocked"))
                {
                    if doc.get("space").is_some_and(|v| v == true)
                        && matches!(
                            intent.action,
                            Action::Create(_) | Action::All | Action::Space
                        )
                    {
                        self.waiting = Some(intent.clone());
                    }
                    if doc.get("ok").is_some_and(|v| v == true) {
                        if let Action::SelectFavorite(want) = intent.action {
                            let mut next = intent.clone();
                            next.action = Action::Favorite(want);
                            self.favorite = Some((next, sent.steady + POST_TIME));
                        }
                        self.fail(
                            if intent.action == Action::Space
                                && doc.get("res").is_some_and(|v| v == "room")
                            {
                                "Space available. Press Create to continue."
                            } else {
                                ""
                            },
                        );
                    } else {
                        self.fail(
                            doc.get("why")
                                .and_then(Value::as_str)
                                .unwrap_or("WoW refused the request."),
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

impl InputControls {
    pub(crate) fn take_profession_disenchant(&mut self) -> Option<Intent> {
        self.state.professions.disenchant.take()
    }

    pub(crate) fn skill_reset_reply(&mut self) -> Option<Result<String, String>> {
        self.state.professions.reset_reply.take()
    }

    pub(crate) fn reset_skills(
        &mut self,
        world: &World,
        request: &Intent,
    ) -> Result<(), &'static str> {
        if request.action != Action::ResetSkills {
            return Err(CHANGED);
        }
        self.profession_action_at(world, request, Clock::now())
    }

    pub(crate) fn profession_presses(&mut self) -> VecDeque<PadPress> {
        std::mem::take(&mut self.state.professions.presses)
    }

    pub(crate) fn profession_status(&self) -> &str {
        &self.state.professions.status
    }

    pub(crate) fn profession_visit(&mut self, action: Action) {
        let feed = &mut self.state.professions;
        feed.visit = Some((action, Instant::now() + POST_TIME * 2));
        feed.presses.clear();
        feed.waiting = None;
        feed.favorite = None;
        feed.disenchant = None;
        feed.fail("");
    }

    pub(crate) fn finish_professions(&mut self, world: &World) -> bool {
        if matches!(
            self.state.professions.visit,
            Some((Action::Close | Action::Free, _))
        ) {
            self.advance_professions(world);
        }
        self.state.professions.visit.is_none()
            && !matches!(self.pending, Some(PostOrigin::Profession))
    }

    pub(crate) fn advance_professions(&mut self, world: &World) {
        let now = Clock::now();
        let feed = &mut self.state.professions;
        if feed
            .pending
            .as_ref()
            .is_some_and(|(_, sent)| now.steady >= sent.steady + POST_TIME)
        {
            feed.fail("WoW did not confirm the request.");
        }
        if let Some((request, until)) = feed.favorite.take() {
            if now.steady < until {
                if let Some(intent) =
                    Intent::new(world, request.profession, request.recipe, request.action)
                    && intent.who == request.who
                    && self.can_profession(world, &intent)
                {
                    self.profession_action(world, &intent);
                } else {
                    self.state.professions.favorite = Some((request, until));
                }
            }
            return;
        }
        let Some((mut action, until)) = feed.visit else {
            return;
        };
        if now.steady >= until {
            feed.visit = None;
            return;
        }
        let p = &world.fields["professions"];
        if matches!(action, Action::Page | Action::Book)
            && (world.fields["bagsctl"]["on"] == true || world.fields["bagsctl"]["resume"] == true)
        {
            return;
        }
        if action == Action::Close && (p["win"] != true || p["cslot"] != 0) {
            action = Action::Free;
        }
        if p["held"] == true
            && ((action == Action::Page && p["mode"] == "page")
                || (action == Action::Book && p["mode"] == "book"))
        {
            feed.visit = None;
            return;
        }
        if let Some(intent) = Intent::new(world, 0, 0, action)
            && self.profession_action_at(world, &intent, now).is_ok()
        {
            self.state.professions.visit = None;
        }
    }

    pub(crate) fn can_profession(&self, world: &World, intent: &Intent) -> bool {
        self.profession_tap(world, intent, Clock::now()).is_ok()
    }

    pub(crate) fn profession_action(&mut self, world: &World, intent: &Intent) {
        if let Err(reason) = self.profession_action_at(world, intent, Clock::now()) {
            self.state.professions.status = reason.into();
        }
    }

    pub(super) fn profession_action_at(
        &mut self,
        world: &World,
        intent: &Intent,
        now: Clock,
    ) -> Result<(), &'static str> {
        self.collect_reply();
        let tap = self.profession_tap(world, intent, now)?;
        self.post(tap, PostOrigin::Profession, now.steady)
            .map_err(|_| WAIT)?;
        let feed = &mut self.state.professions;
        feed.status.clear();
        if matches!(
            intent.action,
            Action::Open
                | Action::ResetSkills
                | Action::Select
                | Action::SelectFavorite(_)
                | Action::Favorite(_)
                | Action::Create(_)
                | Action::All
                | Action::Space
        ) {
            feed.pending = Some((intent.clone(), now));
        }
        Ok(())
    }

    fn profession_tap(
        &self,
        world: &World,
        intent: &Intent,
        now: Clock,
    ) -> Result<Tap, &'static str> {
        if !world.in_world
            || Intent::new(world, intent.profession, intent.recipe, intent.action).as_ref()
                != Some(intent)
        {
            return Err(CHANGED);
        }
        let feed = &self.state.professions;
        if self.pending.is_some()
            || feed.pending.is_some()
            || self.state.next.is_some_and(|at| now.steady < at)
            || self.state.setting.is_some()
            || self.spell_request_pending()
            || !matches!(self.state.quit, Quit::Idle)
        {
            return Err(BUSY);
        }
        let hub = self.state.fresh_hub(now)?;
        self.state.settings_ready(hub, now)?;
        let p = &world.fields["professions"];
        let dialog = world.docs.interact.as_ref().and_then(|d| d.craft.as_ref());
        let space = matches!(intent.action, Action::Disenchant(_) | Action::Back(_));
        if space != dialog.is_some()
            || p["cb"] != false
            || (!space && intent.profession != 0 && p["held"] != true)
        {
            return Err(WAIT);
        }
        let mut stamp = feed.overview.ok_or(WAIT)?;
        if space {
            stamp = stamp.min(feed.space.ok_or(WAIT)?);
        }
        if intent.recipe != 0 {
            stamp = stamp.min(feed.book.ok_or(WAIT)?);
        }
        if stamp < hub.first_published
            || !now
                .wall
                .duration_since(stamp)
                .is_ok_and(|age| age < FRESH_TIME)
        {
            return Err(WAIT);
        }
        let (key, index) = match intent.action {
            Action::Open | Action::Close => ("profopen", 49),
            Action::Select | Action::SelectFavorite(_) => ("profsel", 48),
            Action::ResetSkills if hub.pad_layout.is_some() => ("pause", 10),
            Action::ResetSkills => return Err(WAIT),
            Action::Back(_) | Action::Disenchant(_) => ("iact", 8),
            _ => ("prof", 47),
        };
        let row = TapRow::parse(&hub.data["pad"], key)?;
        let pad = dialog.map_or(&p["pad"], |d| &d.pad);
        if pad["rows"][key] != index
            || hub.data["pad"]["rows"][key] != index
            || row != TapRow::parse(pad, key)?
            || (key != "profopen" && row.columns != if key == "pause" { 60 } else { 40 })
        {
            return Err(WAIT);
        }
        let mut tap = hub.tap(row.aim(intent.column)?, now);
        tap.expires = tap.expires.min(stamp + FRESH_TIME);
        Ok(tap)
    }
}

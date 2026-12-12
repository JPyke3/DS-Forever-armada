use super::*;
use crate::world::social::{Action, Selection, Step, Tab, code, valid_part};

const CHANGED: &str = "Select the player or request again.";
const WAIT: &str = "Waiting for WoW to confirm…";
const REPLY_TIME: Duration = Duration::from_secs(8);
// Social.lua allows 60 seconds for confirmed actions and 120 otherwise. Leave time for delivery.
const PICK_TIME: Duration = Duration::from_secs(115);
const CONFIRM_TIME: Duration = Duration::from_secs(55);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pick {
    pub(crate) selection: Selection,
    slot: u32,
    at: SystemTime,
}

impl Pick {
    pub(crate) fn fresh(&self, action: Action, now: SystemTime) -> bool {
        let limit = if action.confirm() {
            CONFIRM_TIME
        } else {
            PICK_TIME
        };
        now.duration_since(self.at).is_ok_and(|age| age < limit)
    }
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Seek,
    View(Tab),
    Slide(Tab, u64, bool),
    Window(u64),
    Picking(Selection, u32),
    Ready(Pick),
    Sent(Action),
}

#[derive(Default)]
pub(super) struct Feed {
    me: Option<SystemTime>,
    player: Option<(String, String)>,
    lists: [Option<SystemTime>; 6],
    phase: Phase,
    sent: Option<Clock>,
    status: String,
}

impl Feed {
    pub(super) fn finish(&mut self, reason: &str) {
        self.phase = Phase::Idle;
        self.sent = None;
        self.status = reason.into();
    }

    pub(super) fn cancel(&mut self) {
        self.finish("");
    }

    fn start(&mut self, phase: Phase, now: Clock) {
        self.phase = phase;
        self.sent = Some(now);
        self.status = WAIT.into();
    }

    pub(super) fn observe(
        &mut self,
        doc: &Map<String, Value>,
        stamp: Option<SystemTime>,
        now: Clock,
    ) {
        let at = stamp.filter(|at| {
            doc.get("v").is_some_and(|v| v == "so17")
                && now
                    .wall
                    .duration_since(*at)
                    .is_ok_and(|age| age < FRESH_TIME)
        });
        let part = doc.get("k").and_then(Value::as_str).unwrap_or_default();
        if doc["type"] == "social" {
            let data = doc.get("s").unwrap_or(&Value::Null);
            let slot = if part == "me" {
                let player = data["n"].as_str().map(|n| {
                    (
                        n.to_owned(),
                        data["realm"].as_str().unwrap_or_default().to_owned(),
                    )
                });
                if self.player.is_some() && self.player != player {
                    self.cancel();
                    self.lists.fill(None);
                }
                self.player = player;
                &mut self.me
            } else if let Some(tab) = Tab::parse(part) {
                &mut self.lists[tab as usize]
            } else {
                return;
            };
            *slot = at.filter(|t| {
                slot.is_none_or(|prev| prev <= *t)
                    && valid_part(part, data)
                    && data["failed"] != true
            });
            let pending = match &self.phase {
                Phase::Picking(sel, col) => Some((sel, *col)),
                Phase::Ready(pick) => Some((&pick.selection, pick.slot)),
                _ => None,
            };
            if let Some((sel, col)) = pending
                && ((part == "me"
                    && (slot.is_none()
                        || data["view"] != sel.tab.part()
                        || data["rows"] != true
                        || data["cb"] == true
                        || data["lock"] == true
                        || !sel.tab.available(data)))
                    || (part == sel.tab.part()
                        && (slot.is_none() || sel.step(data) != Some(Step::Pick(col)))))
            {
                self.finish(CHANGED);
            }
            return;
        }
        let op = doc.get("op").and_then(Value::as_str).unwrap_or_default();
        let ok = doc.get("ok").is_some_and(|v| v == true);
        let fresh = at.filter(|at| {
            self.sent.is_some_and(|sent| {
                sent.wall <= *at && now.steady.duration_since(sent.steady) < REPLY_TIME
            })
        });
        match (&self.phase, op, fresh) {
            (Phase::Picking(sel, col), "pick", Some(at))
                if ok
                    && part == sel.tab.part()
                    && doc.get("col").is_some_and(|v| v == col)
                    && sel.id.matches_pick(doc) =>
            {
                self.phase = Phase::Ready(Pick {
                    selection: sel.clone(),
                    slot: *col,
                    at,
                });
                self.status.clear();
            }
            (Phase::Slide(tab, base, down), "slots", Some(_))
                if ok && part == tab.part() && doc.get("was").is_some_and(|v| v == base) =>
            {
                if let Some(next) = doc.get("sb").and_then(Value::as_u64)
                    && (if *down {
                        base.checked_add(20)
                    } else {
                        base.checked_sub(20)
                    }) == Some(next)
                {
                    self.phase = Phase::Window(next);
                } else {
                    self.finish(CHANGED);
                }
            }
            (Phase::View(tab), "view", Some(_)) if ok && part == tab.part() => {}
            (Phase::Sent(action), code, Some(_)) if action.code() == code => {
                self.finish(if ok {
                    "Sent"
                } else {
                    doc.get("why").and_then(Value::as_str).unwrap_or(CHANGED)
                });
            }
            (Phase::Idle, _, _) => {}
            (_, "view" | "pick" | "slots", _) => self.finish(CHANGED),
            _ => {}
        }
    }
}

impl InputControls {
    pub(crate) fn social_status(&self) -> &str {
        &self.state.social.status
    }

    pub(crate) fn clear_social(&mut self) {
        self.state.social.cancel();
    }

    pub(crate) fn select_social(&mut self) {
        self.state.social.start(Phase::Seek, Clock::now());
    }

    pub(crate) fn advance_social(&mut self, doc: &Value, tab: Tab, selected: Option<&Selection>) {
        self.advance_social_at(doc, tab, selected, Clock::now());
    }

    pub(super) fn advance_social_at(
        &mut self,
        doc: &Value,
        tab: Tab,
        selected: Option<&Selection>,
        now: Clock,
    ) {
        let feed = &self.state.social;
        if let Phase::Ready(pick) = &feed.phase {
            if selected != Some(&pick.selection)
                || !now
                    .wall
                    .duration_since(pick.at)
                    .is_ok_and(|age| age < PICK_TIME)
            {
                self.state.social.finish(CHANGED);
            }
            return;
        }
        if matches!(feed.phase, Phase::Idle) {
            return;
        }
        if feed
            .sent
            .is_none_or(|sent| now.steady.duration_since(sent.steady) >= REPLY_TIME)
        {
            self.state.social.finish(CHANGED);
            return;
        }
        let me = &doc["me"];
        let part = &doc[tab.part()];
        let shown = me["view"] == tab.part();
        match feed.phase {
            Phase::Seek => {}
            Phase::View(t) if t == tab && shown => {}
            Phase::Window(base) if shown && part["sb"] == base => {}
            _ => return,
        }
        let (row, col, next) = if !shown {
            ("sact", code(me, tab.view()), Phase::View(tab))
        } else {
            let Some(sel) = selected.filter(|s| s.tab == tab) else {
                self.clear_social();
                return;
            };
            match sel.step(part) {
                Some(Step::Pick(col)) => ("spick", Some(col), Phase::Picking(sel.clone(), col)),
                Some(Step::Slide { base, down })
                    if code(me, "swdn").is_some() && code(me, "swup").is_some() =>
                {
                    (
                        "sact",
                        code(me, if down { "swdn" } else { "swup" }),
                        Phase::Slide(tab, base, down),
                    )
                }
                _ => return,
            }
        };
        if let Some(tap) = col.and_then(|col| self.social_tap(doc, tab, row, col, now)) {
            if self.post(tap, PostOrigin::Social, now.steady).is_ok() {
                self.state.social.start(next, now);
            } else {
                self.state.social.finish(CHANGED);
            }
        }
    }

    fn social_tap(&self, doc: &Value, tab: Tab, row: &str, col: u32, now: Clock) -> Option<Tap> {
        let me = &doc["me"];
        let hub = self.state.fresh_hub(now).ok()?;
        self.state.settings_ready(hub, now).ok()?;
        if me["rows"] != true
            || me["cb"] == true
            || me["lock"] == true
            || !tab.available(me)
            || self.pending.is_some()
            || self.state.next.is_some_and(|t| now.steady < t)
            || self.state.setting.is_some()
            || self.spell_request_pending()
            || !matches!(self.state.quit, Quit::Idle)
        {
            return None;
        }
        let feed = &self.state.social;
        let stamp = feed.me?;
        if stamp < hub.first_published {
            return None;
        }
        let mut expires = stamp + FRESH_TIME;
        if me["view"] == tab.part() {
            let list = feed.lists[tab as usize]?;
            if list < hub.first_published {
                return None;
            }
            // The guild rides every fourth 15-second heartbeat.
            expires = expires.min(
                list + if tab == Tab::Guild {
                    Duration::from_secs(75)
                } else {
                    FRESH_TIME
                },
            );
        }
        let index = if row == "spick" { 44 } else { 45 };
        let pad = &hub.data["pad"];
        let layout = TapRow::parse(pad, row).ok()?;
        if now.wall >= expires
            || pad["rows"][row] != index
            || me["pad"]["rows"][row] != index
            || layout.columns != 40
            || layout != TapRow::parse(&me["pad"], row).ok()?
        {
            return None;
        }
        let mut tap = hub.tap(layout.aim(col).ok()?, now);
        tap.expires = tap.expires.min(expires);
        Some(tap)
    }

    pub(crate) fn social_pick(&self) -> Option<&Pick> {
        match &self.state.social.phase {
            Phase::Ready(pick) => Some(pick),
            _ => None,
        }
    }

    fn social_action_tap(
        &self,
        doc: &Value,
        pick: &Pick,
        action: Action,
        now: Clock,
    ) -> Option<Tap> {
        let sel = &pick.selection;
        let me = &doc["me"];
        if self.social_pick() != Some(pick)
            || me["view"] != sel.tab.part()
            || !pick.fresh(action, now.wall)
            || sel.step(&doc[sel.tab.part()]) != Some(Step::Pick(pick.slot))
            || action == Action::Whisper
            || !sel.actions(doc).contains(&action)
        {
            return None;
        }
        self.social_tap(doc, sel.tab, "sact", code(me, action.code())?, now)
    }

    pub(crate) fn can_social(&self, doc: &Value, pick: &Pick, action: Action) -> bool {
        self.social_action_tap(doc, pick, action, Clock::now())
            .is_some()
    }

    pub(crate) fn social_action(&mut self, doc: &Value, pick: &Pick, action: Action) {
        self.social_action_at(doc, pick, action, Clock::now());
    }

    pub(super) fn social_action_at(
        &mut self,
        doc: &Value,
        pick: &Pick,
        action: Action,
        now: Clock,
    ) {
        let Some(tap) = self.social_action_tap(doc, pick, action, now) else {
            return;
        };
        if self.post(tap, PostOrigin::Social, now.steady).is_ok() {
            self.state.social.start(Phase::Sent(action), now);
        } else {
            self.state.social.finish(CHANGED);
        }
    }
}

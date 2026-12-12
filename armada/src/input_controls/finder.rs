use super::*;
use npc::{Cell, Report};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Target {
    Dungeons,
    Activity(u32),
    Group(u32),
}

#[derive(Clone, Debug)]
pub(crate) struct Intent {
    draft: Arc<Value>,
    target: Target,
}

#[derive(Default)]
pub(super) struct Feed {
    catalogue: Option<(Value, SystemTime)>,
    report: Option<Report<Arc<Value>>>,
    pending: Option<(String, SystemTime)>,
    status: String,
}

pub(crate) fn dungeons(catalogue: &Value) -> Option<&Value> {
    catalogue["cats"].as_array()?.iter().find(|c| {
        c["id"] == 2 && c["auto"] != true && c["acts"].as_array().is_some_and(|a| !a.is_empty())
    })
}

pub(crate) fn lock(g: &Value) -> Option<&'static str> {
    if g["v"] != "g11" || !g["draft"].is_object() {
        Some("Waiting for Group Finder controls.")
    } else if g["on"] != true || g["prem"] != true || g["can"] != true || g["lock"] == true {
        Some("Group Finder is unavailable.")
    } else if g["cb"] == true {
        Some("After the fight")
    } else if g["grp"] == true && g["lead"] != true {
        Some("Only the leader can change the listing.")
    } else if g["draft"]["posting"] == true {
        Some("Waiting for WoW to update the listing.")
    } else {
        None
    }
}

impl Feed {
    pub(super) fn observe(&mut self, doc: &Map<String, Value>, stamp: Option<SystemTime>) {
        let Some(at) = stamp else {
            *self = Self::default();
            return;
        };
        match doc["type"].as_str() {
            Some("gfcat") => {
                let cat = doc.get("c").filter(|c| c["v"] == "g11").and_then(dungeons);
                if self
                    .catalogue
                    .as_ref()
                    .is_some_and(|(old, _)| Some(old) != cat)
                {
                    self.report = None;
                }
                self.catalogue = cat.map(|c| (c.clone(), at));
            }
            Some("gf") => {
                let Some(g) = doc.get("g").filter(|g| lock(g).is_none()) else {
                    self.report = None;
                    return;
                };
                let draft = &g["draft"];
                if let Some((_, sent)) = &self.pending {
                    if at < *sent {
                        return;
                    }
                    if self.report.as_ref().is_some_and(|old| {
                        old.data["cat"] != draft["cat"] || old.data["acts"] != draft["acts"]
                    }) || at >= *sent + POST_TIME
                    {
                        self.pending = None;
                    }
                }
                self.report = Some(Report {
                    data: Arc::new(draft.clone()),
                    pad: g["pad"].clone(),
                    stamp: at,
                });
            }
            Some("gfack")
                if doc.get("v").is_some_and(|v| v == "g11")
                    && doc.get("ok").is_some_and(|v| v == false) =>
            {
                if let Some((key, sent)) = &self.pending
                    && at >= *sent
                    && doc.get("key").and_then(Value::as_str) == Some(key)
                {
                    self.failed(
                        doc.get("why")
                            .and_then(Value::as_str)
                            .unwrap_or("WoW refused the change.")
                            .chars()
                            .take(160)
                            .collect(),
                    );
                }
            }
            _ => {}
        }
    }

    pub(super) fn failed(&mut self, line: String) {
        self.pending = None;
        self.status = line;
    }
}

// g11 reserves columns 0..24 before assigning direct ticks. Never accept a
// draft tick that points into the fixed actions (including Post at 9).
fn cells(draft: &Value, target: Target) -> Option<(String, Vec<Cell>)> {
    let fixed = |key: &str, col: u32| (draft["keys"][key] == col).then_some(Cell("gfl", col));
    if draft["cat"] != 2 {
        return (target == Target::Dungeons)
            .then(|| fixed("c2", 0))
            .flatten()
            .map(|c| ("c2".into(), vec![c]));
    }
    let (ticks, field, prefix, id) = match target {
        Target::Activity(id) => ("ticks", "id", "t", id),
        Target::Group(id) => ("gticks", "g", "g", id),
        Target::Dungeons => return None,
    };
    let mut matches = draft[ticks].as_array()?.iter().filter(|t| t[field] == id);
    let tick = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    if let Some(slot) = tick.get("slot") {
        let col = slot.as_u64().filter(|c| (25..40).contains(c))?;
        return Some((format!("{prefix}{id}"), vec![Cell("gfl", col as u32)]));
    }
    let ix = tick["ix"].as_u64().filter(|ix| *ix < 50)? as u32;
    let place = format!("x{}", ix % 10);
    let page_cell = fixed(&format!("q{}", ix / 10), 10 + ix / 10)?;
    let place_cell = fixed(&place, 15 + ix % 10)?;
    Some((place, vec![page_cell, place_cell]))
}

impl InputControls {
    pub(crate) fn finder_status(&self) -> &str {
        let feed = &self.state.finder;
        if feed.pending.is_some() {
            "Waiting for the updated draft."
        } else {
            &feed.status
        }
    }

    pub(crate) fn finder_intent(
        &self,
        category: &Value,
        draft: &Value,
        target: Target,
    ) -> Option<Intent> {
        self.finder_intent_at(category, draft, target, Clock::now())
    }

    pub(super) fn finder_intent_at(
        &self,
        category: &Value,
        draft: &Value,
        target: Target,
        now: Clock,
    ) -> Option<Intent> {
        let feed = &self.state.finder;
        let shown = &feed.report.as_ref()?.data;
        if shown.as_ref() != draft || &feed.catalogue.as_ref()?.0 != category {
            return None;
        }
        let intent = Intent {
            draft: shown.clone(),
            target,
        };
        self.finder_taps(&intent, now)?;
        Some(intent)
    }

    fn finder_taps(&self, intent: &Intent, now: Clock) -> Option<(String, Vec<Tap>)> {
        let hub = self.window_ready(now).ok()?;
        let feed = &self.state.finder;
        let (category, at) = feed.catalogue.as_ref()?;
        let report = feed.report.as_ref()?;
        if feed.pending.is_some()
            || !Arc::ptr_eq(&intent.draft, &report.data)
            || *at < hub.first_published
            || *at > now.wall
            || *at > report.stamp
            || now.wall >= *at + FRESH_TIME
        {
            return None;
        }
        let offered = match intent.target {
            Target::Dungeons => true,
            Target::Activity(id) => category["acts"].as_array()?.iter().any(|a| a["id"] == id),
            Target::Group(id) => category["acts"].as_array()?.iter().any(|a| a["g"] == id),
        };
        if !offered {
            return None;
        }
        let (key, cells) = cells(&report.data, intent.target)?;
        let mut taps = report.taps(hub, now, &cells).ok()?;
        for tap in &mut taps {
            tap.expires = tap.expires.min(*at + FRESH_TIME);
        }
        Some((key, taps))
    }

    pub(crate) fn finder_action(&mut self, intent: Intent) {
        self.finder_at(intent, Clock::now());
    }

    pub(super) fn finder_at(&mut self, intent: Intent, now: Clock) {
        self.collect_reply();
        let Some((key, taps)) = self.finder_taps(&intent, now) else {
            return;
        };
        match self.post_batch(taps, PostOrigin::Finder, now.steady) {
            Ok(()) => {
                self.state.finder.status.clear();
                self.state.finder.pending = Some((key, now.wall));
            }
            Err(e) => self.state.finder.failed(e.to_string()),
        }
    }
}

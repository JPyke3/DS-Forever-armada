use super::{Clock, InputControls, Map, PostOrigin, TapRow, Value, integer, io};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct QuestFeed {
    slots: Vec<(i64, u32, bool)>,
    pending: Option<(i64, bool, Instant)>,
    pub(super) status: String,
}

impl QuestFeed {
    pub(super) fn failed(&mut self, error: io::Error) {
        self.pending = None;
        self.status = error.to_string();
    }

    pub(super) fn observe(&mut self, doc: &Map<String, Value>) {
        if doc["type"] == "quests" {
            self.slots.clear();
            if let Some(list) = doc.get("q").and_then(|q| q["list"].as_array()) {
                for q in list.iter().take(100) {
                    if let (Some(id), Some(col)) = (q["id"].as_i64(), integer(&q["slot"], 0, 39))
                        && id > 0
                    {
                        self.slots.push((id, col, q["watch"].as_u64().is_some()));
                    }
                }
            }
        } else if let Some((id, on, _)) = self.pending
            && doc.get("op").and_then(Value::as_str) == Some(if on { "watch" } else { "unwatch" })
        {
            self.pending = None;
            self.status = if doc.get("id").and_then(Value::as_i64) != Some(id) {
                "WoW did not confirm the selected quest.".into()
            } else if doc.get("ok").and_then(Value::as_bool) != Some(true) {
                doc.get("why")
                    .and_then(Value::as_str)
                    .unwrap_or("WoW refused the quest change.")
                    .chars()
                    .take(180)
                    .collect()
            } else {
                String::new()
            };
        }
    }
}

impl InputControls {
    pub(crate) fn quest_status(&self) -> &str {
        let feed = &self.state.quests;
        match feed.pending {
            Some((_, _, until)) if Instant::now() >= until => {
                "WoW did not confirm the quest change."
            }
            Some(_) => "Waiting for WoW…",
            None => &feed.status,
        }
    }

    pub(crate) fn watch_quest(&mut self, id: i64, on: bool) -> io::Result<()> {
        self.watch_quest_at(id, on, Clock::now())
    }

    pub(super) fn watch_quest_at(&mut self, id: i64, on: bool, now: Clock) -> io::Result<()> {
        self.collect_reply();
        if self.pending.is_some()
            || self.state.setting.is_some()
            || self.spell_request_pending()
            || self.state.next.is_some_and(|n| n > now.steady)
            || self
                .state
                .quests
                .pending
                .is_some_and(|(_, _, t)| t > now.steady)
        {
            return Err(io::Error::other("Waiting for the previous game request."));
        }
        let hub = self.state.fresh_hub(now).map_err(io::Error::other)?;
        self.state
            .settings_ready(hub, now)
            .map_err(io::Error::other)?;
        let slots = &self.state.quests.slots;
        let &(_, col, _) = slots
            .iter()
            .find(|&&(q, _, watched)| q == id && watched != on)
            .filter(|&&(_, c, _)| slots.iter().filter(|&&(q, k, _)| q == id || k == c).count() == 1)
            .ok_or_else(|| io::Error::other("Waiting for the current quest log."))?;
        let pad = &hub.data["pad"];
        let mut taps = Vec::new();
        for (name, index, column) in [("qpick", 5, col), ("qact", 6, u32::from(!on))] {
            let row = TapRow::parse(pad, name).map_err(io::Error::other)?;
            if pad["rows"][name] != index || row.columns != 40 {
                return Err(io::Error::other("Waiting for the quest controls."));
            }
            taps.push(hub.tap(row.aim(column).map_err(io::Error::other)?, now));
        }
        self.post_batch(taps, PostOrigin::Quest, now.steady)?;
        self.state.quests.pending = Some((id, on, now.steady + Duration::from_secs(5)));
        Ok(())
    }
}

use super::{Dialog, DialogButton, Docs, doc_flag, doc_object, doc_rows, doc_text, doc_whole};
use serde_json::{Map, Value};

pub(crate) mod commerce;

pub(crate) fn supported(version: Option<&str>) -> bool {
    matches!(version, Some("i193" | "i194" | "i195"))
}

impl Docs {
    pub(crate) fn dialog(&self) -> Option<&Dialog> {
        let dialogs = self.dialogs.as_ref()?;
        if dialogs.mode.as_deref() != Some("pad") {
            return None;
        }
        dialogs
            .list
            .iter()
            .filter(|d| d.on_top.is_none() && d.roll.is_none())
            .min_by_key(|d| (!d.pad_ab, !d.focused))
    }
}

impl Dialog {
    pub(crate) fn allowed(&self, button: &DialogButton) -> bool {
        button.enabled
            && self.never != Some(button.slot)
            && !(button.slot == 1 && self.delay.unwrap_or(0) > 0)
    }

    pub(crate) fn answer(&self, key: &str) -> Option<i64> {
        if !(self.focused || self.pad_ab) {
            return None;
        }
        let slot = self.safe.or_else(|| {
            self.buttons
                .iter()
                .find(|b| b.key.as_deref() == Some(key))
                .map(|b| b.slot)
        })?;
        if slot == 1 && (self.guarded || self.which.as_deref() == Some("QUIT")) {
            return None;
        }
        self.buttons
            .iter()
            .find(|b| b.slot == slot && self.allowed(b))
            .map(|b| b.slot)
    }

    pub(crate) fn cell(&self, slot: i64) -> Option<u32> {
        let mut buttons = self.buttons.iter().filter(|b| b.slot == slot);
        let b = buttons.next()?;
        if buttons.next().is_some() || !self.allowed(b) {
            return None;
        }
        // d37 shares the secure row with game-window and trade controls.
        let cell = match (self.id, slot, self.which.as_deref()?) {
            (i @ 1..=4, k @ 1..=4, _) => (i - 1) * 6 + k - 1,
            (5, 1..=2, "GUILD_INVITE") => 25 + slot,
            (6, 1..=2, "QUEST_START") => 27 + slot,
            (7, 1, "RECOVER_CORPSE") => 31,
            _ => return None,
        };
        b.cell.filter(|c| i64::from(*c) == cell)
    }
}

type Object = Map<String, Value>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    Quest(i64),
    Item { bag: u32, slot: u32, id: i64 },
}

impl Target {
    fn key(self) -> String {
        match self {
            Self::Quest(id) => format!("qfdel {id}"),
            Self::Item { bag, slot, id } => format!("bag {bag} {slot} {id}"),
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Entry {
    pub target: Target,
    pub item: Value,
    pub name: String,
    pub detail: String,
    pub cell: Option<u32>,
    pub look: Option<u32>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Space {
    pub quest_log: bool,
    pub visit: Option<i64>,
    pub context: String,
    pub entries: Vec<Entry>,
    pub current: Option<Target>,
    pub holding: Option<Target>,
    pub rare: bool,
    pub status: Option<String>,
    pub back: Option<u32>,
    pub disenchant: Option<u32>,
    pub token: Option<i64>,
    pub blocked: bool,
}

fn cell(doc: &Object, key: &str) -> Option<u32> {
    doc.get(key)?.as_u64().filter(|n| *n < 40).map(|n| n as u32)
}

impl Space {
    pub(crate) fn parse(doc: &Object) -> Option<Self> {
        let (source, window, space) =
            ["qfull", "craft", "quest", "loot"]
                .into_iter()
                .find_map(|source| {
                    let window = doc_object(doc, source)?;
                    let space = if source == "qfull" {
                        window
                    } else {
                        doc_object(window, "space")?
                    };
                    Some((source, window, space))
                })?;
        let quest_log = source == "qfull";
        let nav = doc_object(doc, "nav").unwrap_or(doc);
        let cur = doc_text(nav, "cur", 80);
        let held = doc_object(space, "hold").and_then(|h| doc_text(h, "id", 80));
        let rare = doc_object(space, "rare");
        let confirm = doc_object(space, "confirm");
        let actions = doc_object(if source == "loot" { window } else { space }, "act");
        let waiting = doc_object(space, "wait");
        let said = doc_object(space, "said").and_then(|v| doc_text(v, "k", 24));
        let combat = doc_flag(doc, "combat")
            || doc_flag(space, "combat")
            || doc_object(doc, "fight").is_some();
        let blocked = combat
            || waiting.is_some()
            || said.as_deref().is_some_and(|s| s != "still")
            || (!quest_log && !doc_flag(space, "delete"));
        let status = if combat {
            Some("Unavailable in combat")
        } else if waiting.is_some() {
            Some("Abandoning quest…")
        } else {
            match said.as_deref() {
                Some("still") => Some("The quest is still in your log."),
                Some("gone") => Some("Quest abandoned. Talk to the quest giver again."),
                Some("done") => Some("Quest abandoned."),
                _ => None,
            }
        };
        let mut entries = Vec::new();
        let context = if quest_log {
            for q in doc_rows(space, "list", 40) {
                let Some(id) = doc_whole(q, "id").filter(|id| *id > 0) else {
                    continue;
                };
                let detail = [
                    doc_whole(q, "lv").map(|l| format!("Level {l}")),
                    doc_text(q, "zone", 90),
                    if doc_flag(q, "ready") {
                        Some("Ready to turn in".into())
                    } else if doc_flag(q, "failed") {
                        Some("Failed".into())
                    } else {
                        doc_text(q, "step", 130)
                    },
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
                entries.push(Entry {
                    target: Target::Quest(id),
                    item: Value::Null,
                    name: doc_text(q, "title", 160).unwrap_or_else(|| format!("Quest {id}")),
                    detail,
                    cell: cell(q, "slot"),
                    look: None,
                });
            }
            doc_object(space, "quest")
                .and_then(|q| doc_text(q, "title", 160))
                .map(|t| format!("Abandon a quest to accept {t}."))
                .unwrap_or_else(|| "Choose a quest to abandon.".into())
        } else {
            for group in doc_rows(space, "bags", 5) {
                let Some(bag @ 0..=4) = doc_whole(group, "bag").and_then(|v| u32::try_from(v).ok())
                else {
                    continue;
                };
                let look = doc_object(space, "cells")
                    .and_then(|c| doc_object(c, &bag.to_string()))
                    .and_then(|c| cell(c, "look"));
                for item in doc_rows(group, "items", 40) {
                    let (Some(slot @ 1..=40), Some(id), Some(count), Some(quality)) = (
                        doc_whole(item, "slot").and_then(|n| u32::try_from(n).ok()),
                        doc_whole(item, "id").filter(|id| *id > 0),
                        doc_whole(item, "count").filter(|n| *n > 0),
                        doc_whole(item, "quality"),
                    ) else {
                        continue;
                    };
                    if doc_whole(item, "bag") != Some(bag.into()) {
                        continue;
                    }
                    let target = Target::Item { bag, slot, id };
                    let valid = (0..5).contains(&quality)
                        && rare.is_none_or(|r| {
                            quality >= 3
                                && doc_whole(r, "bag") == Some(bag.into())
                                && doc_whole(r, "slot") == Some(slot.into())
                                && doc_whole(r, "id") == Some(id)
                        });
                    let cell = confirm
                        .filter(|c| {
                            valid
                                && doc_whole(c, "token").is_some_and(|n| n > 0)
                                && c.get("key").is_some_and(|v| v == &target.key())
                        })
                        .and_then(|c| cell(c, "cell"));
                    entries.push(Entry {
                        target,
                        item: Value::Object(item.clone()),
                        name: doc_text(item, "name", 160).unwrap_or_else(|| format!("Item {id}")),
                        detail: format!("Bag {bag} · Slot {slot} · Stack of {count}"),
                        cell,
                        look,
                    });
                }
            }
            let want = doc_object(space, "want").unwrap_or(window);
            doc_text(want, "name", 160)
                .or_else(|| doc_text(want, "title", 160))
                .map(|n| format!("Free a bag slot for {n}."))
                .unwrap_or_else(|| "Choose an item to delete.".into())
        };
        let current = entries
            .iter()
            .find(|e| cur.as_deref() == Some(&e.target.key()))
            .map(|e| e.target);
        Some(Self {
            quest_log,
            visit: doc_whole(window, "k"),
            context,
            entries,
            current,
            holding: current.filter(|t| held.as_deref() == Some(&t.key()) && !blocked),
            rare: rare.is_some(),
            status: status.map(str::to_owned),
            blocked,
            back: actions.and_then(|a| cell(a, if rare.is_some() { "no" } else { "back" })),
            disenchant: actions
                .filter(|_| source == "craft" && doc_flag(window, "de") && rare.is_none())
                .and_then(|a| cell(a, "de")),
            token: confirm.and_then(|c| doc_whole(c, "token")),
        })
    }

    pub(crate) fn look(&self, index: usize) -> Option<Target> {
        let target = self.entries.get(index)?.target;
        if self.rare || self.current == Some(target) {
            return None;
        }
        self.entry(target)?.look.map(|_| target)
    }

    pub(crate) fn entry(&self, target: Target) -> Option<&Entry> {
        let mut matches = self.entries.iter().filter(|e| match (e.target, target) {
            (
                Target::Item { bag, slot, .. },
                Target::Item {
                    bag: b, slot: s, ..
                },
            ) => (bag, slot) == (b, s),
            _ => e.target == target,
        });
        let e = matches.next()?;
        (e.target == target && matches.next().is_none()).then_some(e)
    }
}

impl Docs {
    pub(crate) fn space(&self) -> Option<&Space> {
        if self.dialog().is_some() {
            return None;
        }
        self.interact
            .as_ref()
            .filter(|i| supported(i.version.as_deref()))?
            .space
            .as_ref()
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Tip {
    pub data: Value,
    pub trade: bool,
    // NPC windows already hold the stick. Their counters are cumulative.
    pub steps: Option<i64>,
}

impl Tip {
    pub(super) fn parse(doc: &Object, nav: &Object) -> Option<Self> {
        let tip = doc_object(doc, "tip")?;
        let key = doc_text(tip, "key", 100)?;
        let held = doc_flag(nav, "on");
        if held && doc_text(nav, "cur", 100).as_ref() != Some(&key) {
            return None;
        }
        let trade = doc_object(doc, "trade").is_some();
        if trade {
            if !["tslot p ", "tslot t ", "tradein ", "tradeench "]
                .iter()
                .any(|prefix| key.starts_with(prefix))
            {
                return None;
            }
        } else if !["craft", "quest", "loot", "merchant", "trainer", "auction"]
            .iter()
            .any(|name| doc_object(doc, name).is_some())
        {
            return None;
        }
        if doc_rows(tip, "lines", 1).is_empty() {
            return None;
        }
        Some(Self {
            data: doc["tip"].clone(),
            trade,
            steps: (held && nav.get("stick").and_then(Value::as_bool).unwrap_or(true))
                .then(|| doc_whole(nav, if trade { "bs" } else { "ts" }).unwrap_or_default()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn button_capture_alone_does_not_claim_tooltip_stick_ownership() {
        let mut doc = json!({"craft":{"k":2},"tip":{"key":"bag 0 1 102","lines":[{"t":"Linen"}]}});
        let mut nav = json!({"on":true,"cur":"bag 0 1 102","ts":4,"stick":false});
        let read =
            |d: &Value, n: &Value| Tip::parse(d.as_object().unwrap(), n.as_object().unwrap());
        assert_eq!(read(&doc, &nav).unwrap().steps, None);
        nav["stick"] = json!(true);
        assert_eq!(read(&doc, &nav).unwrap().steps, Some(4));
        doc["trade"] = json!({"who":"Other"});
        assert!(read(&doc, &nav).is_none());
        doc["tip"]["key"] = json!("tslot t 2");
        assert!(read(&doc, &nav).is_none());
        nav["cur"] = json!("tslot t 2");
        nav["bs"] = json!(-3);
        assert_eq!(read(&doc, &nav).unwrap().steps, Some(-3));
    }
}

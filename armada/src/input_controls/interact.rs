use super::*;
use crate::world::{
    Docs,
    interact::{Target, commerce::Item},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Answer(i64),
    Submit(Item, u32),
    Look(Target),
    Finish(Target),
    Back,
    Disenchant,
}

struct Report {
    at: SystemTime,
    pad: Value,
}

#[derive(Default)]
pub(super) struct Feed {
    dialogs: Option<Report>,
    window: Option<Report>,
    pub(super) error: Option<String>,
}

impl Feed {
    pub(super) fn observe(&mut self, doc: &Map<String, Value>, at: Option<SystemTime>) {
        let report = match doc.get("type").and_then(Value::as_str) {
            Some("dialogs") => &mut self.dialogs,
            Some("interact") => &mut self.window,
            _ => {
                if doc.get("ok") == Some(&Value::Bool(false))
                    && doc.get("cmd").and_then(Value::as_str).is_some_and(|cmd| {
                        cmd.starts_with("msdel ")
                            || cmd.starts_with("lootdel ")
                            || cmd.starts_with("qfdel ")
                    })
                    && self
                        .window
                        .as_ref()
                        .is_some_and(|w| at.is_some_and(|stamp| stamp >= w.at))
                {
                    self.error = Some(
                        doc.get("why")
                            .and_then(Value::as_str)
                            .unwrap_or("WoW refused the request.")
                            .chars()
                            .take(180)
                            .collect(),
                    );
                }
                return;
            }
        };
        *report = at
            .zip(doc.get("pad"))
            .filter(|(at, _)| report.as_ref().is_none_or(|old| old.at <= *at))
            .map(|(at, pad)| Report {
                at,
                pad: pad.clone(),
            });
        if report.is_none() {
            self.error = None;
        }
    }
}

impl InputControls {
    pub(crate) fn interact_error(&self) -> Option<&str> {
        self.state.interact.error.as_deref()
    }

    pub(crate) fn interact(&mut self, docs: &Docs, action: Action) {
        if let Err(error) = self.interact_at(docs, action, Clock::now()) {
            self.state.interact.error = Some(error.to_string());
        }
    }

    pub(super) fn interact_at(
        &mut self,
        docs: &Docs,
        action: Action,
        now: Clock,
    ) -> io::Result<()> {
        if let Action::Answer(slot) = action
            && let Some(dialog) = docs.dialog().filter(|d| d.is_bank_purchase())
        {
            let window = docs
                .interact
                .as_ref()
                .and_then(|i| i.window.as_ref())
                .ok_or_else(|| io::Error::other("Waiting for current bank controls."))?;
            self.npc_at(
                window,
                super::npc::Action::Answer(Box::new(dialog.clone()), slot),
                now,
            )?;
            self.state.interact.error = None;
            return Ok(());
        }
        self.collect_reply();
        if self.pending.is_some() || self.state.setting.is_some() || self.spell_request_pending() {
            return Err(io::Error::other("Waiting for the previous game request."));
        }
        let hub = self.state.fresh_hub(now).map_err(io::Error::other)?;
        self.state
            .settings_ready(hub, now)
            .map_err(io::Error::other)?;
        let feed = &self.state.interact;
        let invalid = || io::Error::other("Waiting for fresh controls from WoW.");
        let mut quantity = None;
        let (report, name, index, column) = match action {
            Action::Answer(slot) => {
                let column = docs
                    .dialogs
                    .as_ref()
                    .filter(|d| d.touch && d.version.as_deref() == Some("d37"))
                    .and_then(|_| docs.dialog()?.cell(slot));
                (&feed.dialogs, "idlg", 9, column)
            }
            Action::Submit(item, count) => {
                let column = docs
                    .commerce()
                    .and_then(|c| c.cell(item, count))
                    .ok_or_else(invalid)?;
                if matches!(item, Item::Buy { .. }) {
                    quantity = Some(count - 1);
                }
                (&feed.window, "ibuy", 27, Some(column))
            }
            other => {
                let sp = docs
                    .space()
                    .filter(|_| {
                        docs.interact.as_ref().is_some_and(|i| {
                            crate::world::interact::supported(i.version.as_deref()) && !i.fighting
                        })
                    })
                    .ok_or_else(invalid)?;
                let (name, index, col) = match other {
                    Action::Back => ("iact", 8, sp.back),
                    Action::Disenchant => ("iact", 8, sp.disenchant),
                    Action::Look(t @ Target::Item { slot, .. }) if !sp.rare => {
                        quantity = Some(slot - 1);
                        ("ipick", 7, sp.entry(t).and_then(|e| e.look))
                    }
                    Action::Finish(t) if !sp.blocked && sp.holding.is_none() => {
                        let e = sp.entry(t).ok_or_else(invalid)?;
                        if sp
                            .entries
                            .iter()
                            .filter(|other| other.cell == e.cell)
                            .count()
                            != 1
                        {
                            return Err(invalid());
                        }
                        match t {
                            Target::Quest(_) => ("ipick", 7, e.cell),
                            Target::Item { .. } if sp.current == Some(t) => ("isell", 28, e.cell),
                            _ => return Err(invalid()),
                        }
                    }
                    _ => return Err(invalid()),
                };
                (&feed.window, name, index, col)
            }
        };
        let report = report
            .as_ref()
            .filter(|r| {
                r.at >= hub.first_published
                    && now
                        .wall
                        .duration_since(r.at)
                        .is_ok_and(|age| age < FRESH_TIME)
            })
            .ok_or_else(invalid)?;
        let pad = &hub.data["pad"];
        let tap = |name: &str, index: u32, column: u32| -> io::Result<Tap> {
            let row = TapRow::parse(pad, name).map_err(io::Error::other)?;
            if pad["rows"][name] != index
                || row.columns != 40
                || TapRow::parse(&report.pad, name).as_ref() != Ok(&row)
            {
                return Err(invalid());
            }
            let mut tap = hub.tap(row.aim(column).map_err(io::Error::other)?, now);
            tap.expires = tap.expires.min(report.at + FRESH_TIME);
            Ok(tap)
        };
        let command = tap(name, index, column.ok_or_else(invalid)?)?;
        if let Some(qty) = quantity {
            self.post_batch(
                vec![tap("iqty", 29, qty)?, command],
                PostOrigin::Interact,
                now.steady,
            )?;
        } else {
            self.post(command, PostOrigin::Interact, now.steady)?;
        }
        self.state.interact.error = None;
        Ok(())
    }
}

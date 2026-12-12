use super::*;
use crate::world::Docs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Answer(i64),
}

struct Report {
    at: SystemTime,
    pad: Value,
}

#[derive(Default)]
pub(super) struct Feed {
    dialogs: Option<Report>,
    pub(super) error: Option<String>,
}

impl Feed {
    pub(super) fn observe(&mut self, doc: &Map<String, Value>, at: Option<SystemTime>) {
        self.dialogs = at
            .zip(doc.get("pad"))
            .filter(|(at, _)| self.dialogs.as_ref().is_none_or(|old| old.at <= *at))
            .map(|(at, pad)| Report {
                at,
                pad: pad.clone(),
            });
        self.error = None;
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
        self.collect_reply();
        if self.pending.is_some() || self.state.setting.is_some() || self.spell_request_pending() {
            return Err(io::Error::other("Waiting for the previous game request."));
        }
        let hub = self.state.fresh_hub(now).map_err(io::Error::other)?;
        self.state
            .settings_ready(hub, now)
            .map_err(io::Error::other)?;
        let feed = &self.state.interact;
        let (report, name, index, column) = match action {
            Action::Answer(slot) => {
                let column = docs
                    .dialogs
                    .as_ref()
                    .filter(|d| d.touch && d.version.as_deref() == Some("d37"))
                    .and_then(|_| docs.dialog()?.cell(slot));
                (&feed.dialogs, "idlg", 9, column)
            }
        };
        let invalid = || io::Error::other("Waiting for fresh controls from WoW.");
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
        let row = TapRow::parse(pad, name).map_err(io::Error::other)?;
        if pad["rows"][name] != index
            || row.columns != 40
            || TapRow::parse(&report.pad, name).as_ref() != Ok(&row)
        {
            return Err(invalid());
        }
        let aim = row
            .aim(column.ok_or_else(invalid)?)
            .map_err(io::Error::other)?;
        let mut tap = hub.tap(aim, now);
        tap.expires = tap.expires.min(report.at + FRESH_TIME);
        self.post(tap, PostOrigin::Interact, now.steady)?;
        self.state.interact.error = None;
        Ok(())
    }
}

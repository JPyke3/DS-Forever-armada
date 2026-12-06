use std::io;
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Map, Value};

use super::{Clock, ControlState, GameMenuAction, InputControls, POST_TIME, Tap, TapRow};

const ROW: &str = "gamemenu";
const ROW_INDEX: u64 = 11;
const COLUMN: u32 = 1;
const VERSION: &str = "gm3";
const ACK_TIMEOUT: Duration = Duration::from_secs(6);
const EXIT_TIMEOUT: Duration = Duration::from_secs(35);

#[derive(Default)]
pub(super) enum Quit {
    #[default]
    Idle,
    Queued(Instant),
    Sent {
        since: SystemTime,
        deadline: Instant,
        acknowledged: bool,
    },
    Failed(String),
}

impl InputControls {
    pub(crate) fn request_quit(&mut self) -> io::Result<()> {
        self.request_quit_at(Clock::now())
    }

    pub(super) fn request_quit_at(&mut self, now: Clock) -> io::Result<()> {
        self.collect_reply();
        if matches!(self.state.quit, Quit::Queued(_) | Quit::Sent { .. }) {
            return Err(io::Error::other("WoW is already closing."));
        }
        self.state.quit_tap(now)?;
        self.cancel_settings();
        self.state.quit = Quit::Queued(now.steady + POST_TIME);
        self.service_quit(true, now);
        Ok(())
    }

    pub(crate) fn quit_error(&self) -> Option<&str> {
        match &self.state.quit {
            Quit::Failed(error) => Some(error),
            _ => None,
        }
    }

    pub(crate) fn quit_acknowledged(&mut self) -> bool {
        self.collect_reply();
        matches!(self.state.quit, Quit::Sent { acknowledged: true, deadline, .. } if Instant::now() < deadline)
    }

    pub(super) fn service_quit(&mut self, in_world: bool, now: Clock) {
        let error = match self.state.quit {
            Quit::Queued(_) if !in_world => "WoW left the world before the exit request.",
            Quit::Queued(deadline) if now.steady >= deadline => "WoW input is busy.",
            Quit::Queued(_)
                if self.pending.is_none()
                    && self.state.next.is_none_or(|next| now.steady >= next) =>
            {
                match self.game_menu_at(GameMenuAction::Quit, now) {
                    Ok(()) => {
                        self.state.quit = Quit::Sent {
                            since: now.wall,
                            deadline: now.steady + ACK_TIMEOUT,
                            acknowledged: false,
                        };
                    }
                    Err(error) => self.state.quit = Quit::Failed(error.to_string()),
                }
                return;
            }
            Quit::Sent {
                deadline,
                acknowledged,
                ..
            } if now.steady >= deadline => {
                if acknowledged {
                    "WoW is still running."
                } else {
                    "WoW did not confirm the exit request."
                }
            }
            _ => return,
        };
        self.state.quit = Quit::Failed(error.into());
    }
}

impl ControlState {
    pub(super) fn interrupt_quit(&mut self) {
        if matches!(self.quit, Quit::Queued(_) | Quit::Sent { .. }) {
            self.quit = Quit::Failed("Lost WoW’s exit confirmation.".into());
        }
    }

    pub(super) fn quit_tap(&self, now: Clock) -> io::Result<Tap> {
        let hub = self.fresh_hub(now).map_err(io::Error::other)?;
        self.settings_ready(hub, now).map_err(io::Error::other)?;
        let pad = &hub.data["pad"];
        if hub.data["gm"]["quit"].as_u64() != Some(u64::from(COLUMN))
            || pad["rows"][ROW].as_u64() != Some(ROW_INDEX)
        {
            return Err(io::Error::other("WoW isn’t offering Exit Game right now."));
        }
        let row = TapRow::parse(pad, ROW).map_err(io::Error::other)?;
        let aim = row.aim(COLUMN).map_err(io::Error::other)?;
        Ok(hub.tap(aim, now))
    }

    pub(super) fn observe_game_menu(
        &mut self,
        doc: &Map<String, Value>,
        stamp: SystemTime,
        now: Clock,
    ) {
        if doc.get("v").and_then(Value::as_str) != Some(VERSION) {
            return;
        }
        let kind = doc.get("type").and_then(Value::as_str);
        let Quit::Sent {
            since,
            deadline,
            acknowledged,
        } = &mut self.quit
        else {
            return;
        };
        // The game's log timestamp has millisecond precision.
        if stamp + Duration::from_millis(1) <= *since || now.steady >= *deadline {
            return;
        }
        match kind {
            Some("gmack")
                if doc.get("cmd").and_then(Value::as_str) == Some("gm_quit")
                    && doc.get("col").and_then(Value::as_u64) == Some(u64::from(COLUMN)) =>
            {
                if doc.get("ok").and_then(Value::as_bool) == Some(true) {
                    *acknowledged = true;
                    *deadline = now.steady + EXIT_TIMEOUT;
                } else {
                    self.quit = Quit::Failed("WoW refused the exit request.".into());
                }
            }
            Some("gamemenu") if doc.get("why").and_then(Value::as_str) == Some("refused") => {
                let reason = doc
                    .get("err")
                    .and_then(Value::as_str)
                    .unwrap_or("WoW refused the exit request.");
                self.quit = Quit::Failed(reason.into());
            }
            Some("gamemenu")
                if doc.get("ended").and_then(Value::as_str) == Some("cancelled")
                    && doc.get("was").and_then(Value::as_str) == Some("quit") =>
            {
                self.quit = Quit::Failed("WoW’s exit countdown was cancelled.".into());
            }
            _ => {}
        }
    }
}

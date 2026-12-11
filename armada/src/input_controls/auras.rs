use super::*;
use crate::world::Auras;

const ARM_TIME: Duration = Duration::from_secs(5);
const UNAVAILABLE: &str = "Waiting for fresh buff controls from WoW.";
const CHANGED: &str = "That buff has changed.";

// Auras.lua reserves pick columns 0 and 1 for Character. Only cancel column 0
// removes a buff. The rest of that secure row also belongs to Character.
#[derive(PartialEq)]
struct Rows {
    pick: TapRow,
    cancel: TapRow,
}

impl Rows {
    fn parse(pad: &Value) -> Option<Self> {
        let pick = TapRow::parse(pad, "aurapick").ok()?;
        let cancel = TapRow::parse(pad, "auracancel").ok()?;
        (pad["rows"]["aurapick"] == 42
            && pad["rows"]["auracancel"] == 43
            && pick.columns == 40
            && cancel.columns == 40
            && pick.top + pick.cell_height <= cancel.top)
            .then_some(Self { pick, cancel })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Picking,
    Armed,
    Cancelling,
}

struct Removal {
    id: i64,
    slot: u32,
    name: String,
    sent: Clock,
    stage: Stage,
}

#[derive(Default)]
pub(super) struct AuraFeed {
    report: Option<(SystemTime, Rows)>,
    pending: Option<Removal>,
    status: String,
}

impl AuraFeed {
    pub(super) fn observe(&mut self, doc: &Map<String, Value>, stamp: Option<SystemTime>) {
        self.report = stamp
            .zip(doc.get("pad").and_then(Rows::parse))
            .filter(|(at, _)| {
                self.report.as_ref().is_none_or(|(last, _)| at >= last)
                    && ["combat", "hide", "lock", "err"]
                        .iter()
                        .all(|key| doc.get(*key).is_none_or(|value| value == false))
            });
        if self.report.is_none() {
            self.pending = None;
            self.status.clear();
        }
    }

    pub(super) fn acknowledge(&mut self, doc: &Map<String, Value>, stamp: SystemTime) {
        let Some(request) = &mut self.pending else {
            return;
        };
        if stamp < request.sent.wall {
            return;
        }
        let picking = request.stage == Stage::Picking;
        let op = if picking { "pick" } else { "cancel" };
        if request.stage == Stage::Armed || doc.get("op").and_then(Value::as_str) != Some(op) {
            return;
        }
        if doc.get("ok").and_then(Value::as_bool) != Some(true) {
            self.finish(
                doc.get("why")
                    .and_then(Value::as_str)
                    .unwrap_or("WoW refused the request."),
            );
        } else if doc.get("id").and_then(Value::as_i64) != Some(request.id)
            || doc.get("n").and_then(Value::as_str) != Some(&request.name)
        {
            self.finish(CHANGED);
        } else if picking {
            if doc.get("secs").and_then(Value::as_u64) == Some(ARM_TIME.as_secs()) {
                request.stage = Stage::Armed;
            } else {
                self.finish(UNAVAILABLE);
            }
        } else {
            self.finish("Buff removed.");
        }
    }

    pub(super) fn finish(&mut self, status: &str) {
        self.pending = None;
        self.status = status.to_owned();
    }
}

impl InputControls {
    pub(crate) fn aura_status(&self) -> &str {
        &self.state.auras.status
    }

    pub(crate) fn leave_auras(&mut self) {
        self.state.auras.finish("");
    }

    fn aura_taps(
        &self,
        auras: &Auras,
        id: i64,
        now: Clock,
    ) -> Result<(Removal, Tap, Tap), &'static str> {
        let hub = self.state.fresh_hub(now)?;
        self.state.settings_ready(hub, now)?;
        let (stamp, rows) = self.state.auras.report.as_ref().ok_or(UNAVAILABLE)?;
        let age = now.wall.duration_since(*stamp).map_err(|_| UNAVAILABLE)?;
        if *stamp < hub.first_published
            || age >= FRESH_TIME
            || auras.locked
            || auras.combat
            || Rows::parse(&hub.data["pad"]).as_ref() != Some(rows)
        {
            return Err(UNAVAILABLE);
        }
        let buff = auras
            .buffs
            .iter()
            .find(|a| a.id == id && a.mine == Some(true))
            .ok_or(CHANGED)?;
        let name = buff.name.as_ref().ok_or(CHANGED)?;
        let slot = buff.slot.ok_or(UNAVAILABLE)?;
        if auras
            .buffs
            .iter()
            .filter(|a| a.id == id || a.slot == Some(slot) || a.name.as_ref() == Some(name))
            .count()
            != 1
            || auras.debuffs.iter().any(|a| a.id == id)
        {
            return Err(CHANGED);
        }
        let mut until = *stamp + FRESH_TIME;
        if let Some(exp) = buff.expires {
            let left = exp - auras.now.ok_or(UNAVAILABLE)? - age.as_secs_f64();
            if left <= 0. {
                return Err(CHANGED);
            }
            until =
                until.min(now.wall + Duration::from_secs_f64(left.min(FRESH_TIME.as_secs_f64())));
        }
        let tap = |aim| {
            let mut tap = hub.tap(aim, now);
            tap.expires = tap.expires.min(until);
            tap
        };
        let request = Removal {
            id,
            slot,
            name: name.clone(),
            sent: now,
            stage: Stage::Picking,
        };
        Ok((request, tap(rows.pick.aim(slot)?), tap(rows.cancel.aim(0)?)))
    }

    pub(crate) fn can_remove_buff(&self, auras: &Auras, id: i64) -> bool {
        self.state.auras.pending.is_none() && self.aura_taps(auras, id, Clock::now()).is_ok()
    }

    pub(crate) fn remove_buff(&mut self, auras: &Auras, id: i64) {
        self.remove_buff_at(auras, id, Clock::now());
    }

    pub(super) fn remove_buff_at(&mut self, auras: &Auras, id: i64, now: Clock) {
        self.collect_reply();
        if self.state.auras.pending.is_some() {
            return;
        }
        if self.pending.is_some() || self.state.setting.is_some() || self.spell_request_pending() {
            self.state
                .auras
                .finish("Waiting for the previous game request.");
            return;
        }
        match self.aura_taps(auras, id, now) {
            Ok((request, pick, _)) => match self.post(pick, PostOrigin::Aura, now.steady) {
                Ok(()) => {
                    self.state.auras.pending = Some(request);
                    self.state.auras.status = "Removing…".into();
                }
                Err(error) => self.state.auras.finish(&error.to_string()),
            },
            Err(reason) => self.state.auras.finish(reason),
        }
    }

    pub(crate) fn advance_aura(&mut self, auras: Option<&Auras>) {
        self.advance_aura_at(auras, Clock::now());
    }

    pub(super) fn advance_aura_at(&mut self, auras: Option<&Auras>, now: Clock) {
        let Some(request) = &self.state.auras.pending else {
            return;
        };
        let deadline = request.sent.wall + ARM_TIME;
        if now.wall >= deadline || now.steady >= request.sent.steady + ARM_TIME {
            self.state.auras.finish("No answer from WoW.");
            return;
        }
        if request.stage == Stage::Cancelling {
            return;
        }
        let Some((current, _, mut cancel)) = auras
            .and_then(|auras| self.aura_taps(auras, request.id, now).ok())
            .filter(|(current, _, _)| current.slot == request.slot && current.name == request.name)
        else {
            self.state.auras.finish(CHANGED);
            return;
        };
        if request.stage != Stage::Armed
            || self.pending.is_some()
            || self.state.setting.is_some()
            || self.state.next.is_some_and(|next| now.steady < next)
        {
            return;
        }
        cancel.expires = cancel.expires.min(deadline);
        match self.post(cancel, PostOrigin::Aura, now.steady) {
            Ok(()) => {
                self.state.auras.pending = Some(Removal {
                    stage: Stage::Cancelling,
                    ..current
                })
            }
            Err(error) => self.state.auras.finish(&error.to_string()),
        }
    }
}

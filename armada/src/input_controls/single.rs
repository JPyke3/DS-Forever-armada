use super::*;

#[derive(Default)]
pub(super) struct SingleScreen {
    reported: Option<bool>,
    last: Option<(bool, Instant)>,
    attempts: u8,
}

impl SingleScreen {
    pub(super) fn observe(&mut self, dpad: &Value) {
        let reported = integer(&dpad["ss"], 0, 1).map(|v| v == 1);
        if reported != self.reported {
            self.attempts = 0;
            self.reported = reported;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PartyAction {
    Pick,
    Focus,
}

impl InputControls {
    pub(crate) fn sync_single(&mut self, on: bool) -> bool {
        self.sync_single_at(on, Clock::now())
    }

    pub(super) fn sync_single_at(&mut self, on: bool, now: Clock) -> bool {
        self.collect_reply();
        let state = &self.state.single;
        let Some(reported) = state.reported else {
            return true;
        };
        let last = state.last.filter(|(want, _)| *want == on);
        let matched = reported == on && !state.last.is_some_and(|(want, _)| want != on);
        if matched
            && (!on || last.is_some_and(|(_, at)| now.steady < at + Duration::from_secs(600)))
        {
            return true;
        }
        if !self.book_idle(now)
            || matches!(self.state.quit, Quit::Queued(_) | Quit::Sent { .. })
            || last.is_some_and(|(_, at)| {
                state.attempts >= 6 || now.steady < at + Duration::from_secs(5)
            })
        {
            return false;
        }
        let Ok(hub) = self.state.fresh_hub(now) else {
            return false;
        };
        if hub.data["combat"] != false || hub.data["typing"] != false {
            return false;
        }
        let Ok(batch) = book::taps(hub, now, "padtab", &[39, 38, 0, u32::from(on)]) else {
            return false;
        };
        // Book b86 uses two consecutive zeroes for off. TapPad drops repeats within 250 ms.
        let attempts = if matched || last.is_none() {
            1
        } else {
            state.attempts + 1
        };
        if self
            .send(
                Dispatch::TapBatch(batch, Duration::from_millis(400)),
                PostOrigin::Hud,
                now.steady,
            )
            .is_ok()
        {
            self.state.single.last = Some((on, now.steady));
            self.state.single.attempts = attempts;
        }
        false
    }

    pub(crate) fn party_action(
        &mut self,
        fields: &Value,
        unit: u8,
        action: PartyAction,
    ) -> io::Result<()> {
        self.party_action_at(fields, unit, action, Clock::now())
    }

    pub(super) fn party_action_at(
        &mut self,
        fields: &Value,
        unit: u8,
        action: PartyAction,
        now: Clock,
    ) -> io::Result<()> {
        self.collect_reply();
        let hub = self.state.fresh_hub(now).map_err(io::Error::other)?;
        let cfg = &fields["partycfg"]["pad"];
        let (key, base) = match action {
            PartyAction::Pick => ("pick", 0),
            PartyAction::Focus => ("focus", 12),
        };
        if !(1..=4).contains(&unit)
            || fields["party"]["on"] != true
            || !fields["party"]["m"]
                .as_array()
                .is_some_and(|members| members.iter().any(|m| m["u"] == format!("party{unit}")))
            || cfg["row"] != "party"
            || cfg[key] != base
            || self.state.single.reported != Some(true)
            || hub.data["typing"] != false
            || !self.book_idle(now)
        {
            return Err(io::Error::other("Party controls are unavailable."));
        }
        let taps =
            book::taps(hub, now, "party", &[base + u32::from(unit)]).map_err(io::Error::other)?;
        self.post_batch(taps, PostOrigin::Hud, now.steady)
    }
}

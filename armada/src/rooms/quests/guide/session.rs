use super::*;

#[derive(Default)]
pub(in crate::rooms::quests) struct Session {
    renew: Option<Instant>,
    pub(in crate::rooms::quests) heartbeat: Option<(Instant, bool)>,
    request: Option<(Command, Instant)>,
    pending: Option<(Command, u64, Instant)>,
    retry: Option<Instant>,
}

fn refusal(reason: Option<&str>) -> String {
    tr(match reason {
        Some("combat") => "This action is unavailable in combat.",
        Some("ghost") => "Return to your body before changing routes.",
        Some("nearby missing") => "Install the Polestar Codex addon to find nearby services.",
        Some("nearby disabled") => "Enable the Polestar Codex addon in WoW.",
        Some("nearby empty") => "Reinstall the Polestar Codex addon.",
        Some("nearby none" | "nearby rank") => {
            "Polestar found no matching service for your faction."
        }
        Some("disabled") => "Enable Polestar companion in Settings to use this control.",
        Some("changed") => "The guide changed. Check the selection and try again.",
        Some("nothing") => "Polestar has no change to make here.",
        Some("garbled") => "The game received an incomplete command. Try again.",
        Some("options") => "Enable the Polestar Options addon to open settings.",
        Some("no Polestar" | "unavailable") => "This Polestar control is unavailable.",
        _ => "Polestar refused this action.",
    })
    .into()
}

impl Session {
    pub(in crate::rooms::quests) fn send(
        &mut self,
        input: &mut InputControls,
        command: Command,
        ps: &Polestar,
        now: Instant,
    ) -> Result<(), String> {
        if self.pending.is_some() {
            return Err(tr("Waiting for the previous game request.").into());
        }
        input.polestar(command).map_err(|error| error.to_string())?;
        if command.op().is_some() {
            self.pending = Some((command, ps.reply_serial, now + Duration::from_secs(5)));
        }
        Ok(())
    }

    fn poll(
        &mut self,
        ps: &Polestar,
        input: &mut InputControls,
        now: Instant,
    ) -> Option<Result<Command, String>> {
        if let Some(error) = input.take_polestar_error() {
            self.pending = None;
            return Some(Err(error));
        }
        let (command, serial, deadline) = self.pending?;
        let reply = ps.answer.as_ref().filter(|reply| {
            ps.reply_serial != serial
                && Some(reply.op) == command.op()
                && match command {
                    Command::Tool { slot, .. } => reply.index.is_none_or(|index| index == slot),
                    _ => true,
                }
        });
        let result = match reply {
            Some(answer) if answer.ok => Ok(command),
            Some(answer) => Err(refusal(answer.why.as_deref())),
            None if now >= deadline => Err(tr("WoW did not confirm the Polestar action.").into()),
            None => return None,
        };
        self.pending = None;
        Some(result)
    }

    pub(in crate::rooms::quests) fn companion(
        &self,
        enabled: bool,
        guide_focus: bool,
        ps: &Polestar,
        now: Instant,
    ) -> Option<Command> {
        let guide = ps.guide.as_ref()?;
        let connected = guide.companion?;
        if !enabled {
            return connected.then_some(Command::Detach);
        }
        let refresh = guide.have
            && (!guide.attached
                || self
                    .heartbeat
                    .is_none_or(|(at, focus)| at <= now || focus != guide_focus));
        (!connected || refresh).then_some(Command::Attach { guide_focus })
    }

    fn due(
        &mut self,
        visible: bool,
        cursor: Option<&Cursor>,
        ps: &Polestar,
        now: Instant,
    ) -> Option<Command> {
        if !visible {
            self.request = None;
            return self.renew.map(|_| Command::Close);
        }
        let Some(at) = self.renew else {
            return Some(Command::Open);
        };
        if now >= at {
            return Some(Command::Renew);
        }
        let Some(want) = cursor.and_then(|cursor| cursor.missing(ps)) else {
            self.request = None;
            return None;
        };
        if let Some((last, at)) = self.request
            && last == want
        {
            return (now >= at).then_some(want);
        }
        self.request = Some((want, now + Duration::from_millis(160)));
        None
    }
}

impl State {
    pub(crate) fn open_polestar(&mut self, ps: &Polestar) {
        if !self.options.enabled {
            return;
        }
        self.tab = Tab::Polestar;
        self.log_detail = false;
        self.guide = Cursor::default();
        self.guide.sync(ps);
    }

    pub(crate) fn advance_guide(
        &mut self,
        visible: bool,
        guide_card: bool,
        map_visible: bool,
        ps: &Polestar,
        input: &mut InputControls,
        now: Instant,
    ) {
        let visible =
            visible && self.tab == Tab::Polestar && ps.guide.as_ref().is_some_and(|g| g.have);
        let nearby = map_visible
            && (self.nearby.open() || ps.active_route().is_some_and(|route| route.trip()));
        let session = &mut self.session;
        if let Some(reply) = session.poll(ps, input, now) {
            if self.nearby.pending.is_some() {
                self.nearby.complete(reply.clone().map(|_| ()));
            } else if self.nearby.open()
                && let Err(error) = &reply
            {
                self.nearby.complete(Err(error.clone()));
            }
            match reply {
                Ok(Command::Attach { guide_focus }) => {
                    session.heartbeat = Some((now + Duration::from_secs(20), guide_focus));
                }
                Ok(Command::Detach) => *session = Session::default(),
                Ok(Command::Open | Command::Renew) => {
                    session.renew = Some(now + Duration::from_secs(20))
                }
                Ok(Command::Close) => session.renew = None,
                Ok(command)
                    if visible
                        && (self.guide.mode == Mode::Confirm(command)
                            || matches!(
                                command,
                                Command::Step { .. }
                                    | Command::Continue { .. }
                                    | Command::Undo { .. }
                                    | Command::Back { .. }
                            )) =>
                {
                    self.guide = self.guide.at(Mode::Current);
                }
                Err(error) => {
                    if visible {
                        self.error = Some(error);
                    }
                    session.retry = Some(now + Duration::from_secs(2));
                }
                _ => {}
            }
        }
        if session.pending.is_some() || session.retry.is_some_and(|at| at > now) {
            return;
        }
        let enabled = self.options.enabled;
        let guide_focus = guide_card && ps.active_route().is_some_and(|route| !route.trip());
        let command = session
            .companion(enabled, guide_focus, ps, now)
            .or_else(|| {
                if ps.guide.as_ref().is_none_or(|g| !g.have) {
                    *session = Session::default();
                    None
                } else if enabled {
                    session.due(visible || nearby, visible.then_some(&self.guide), ps, now)
                } else {
                    None
                }
            });
        let Some(command) = command else { return };
        if let Err(error) = session.send(input, command, ps, now) {
            if nearby && self.nearby.open() {
                self.nearby.complete(Err(error));
            }
            session.retry = Some(now + Duration::from_millis(600));
            return;
        }
        match command {
            Command::Attach { .. } | Command::Detach => {}
            Command::Open | Command::Renew => session.renew = Some(now + Duration::from_secs(5)),
            Command::Close => session.renew = None,
            _ => session.request = Some((command, now + Duration::from_secs(5))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_lease_and_preview_requests_follow_the_visible_selection() {
        let now = Instant::now();
        let ps = Polestar::default();
        let mut session = Session::default();
        let cursor = Cursor::default();
        assert_eq!(session.due(false, Some(&cursor), &ps, now), None);
        assert_eq!(
            session.due(true, Some(&cursor), &ps, now),
            Some(Command::Open)
        );
        session.renew = Some(now + Duration::from_secs(20));
        assert_eq!(session.due(true, Some(&cursor), &ps, now), None);
        assert_eq!(
            session.due(true, Some(&cursor), &ps, now + Duration::from_secs(20)),
            Some(Command::Renew)
        );
        assert_eq!(
            session.due(false, Some(&cursor), &ps, now),
            Some(Command::Close)
        );
    }
}

use super::{Clock, Dispatch, InputControls, PostOrigin, Request, TapRow, io};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Command {
    Attach { guide_focus: bool },
    Detach,
    Open,
    Renew,
    Close,
    Continue { stamp: i64, tab: i64 },
    Load { stamp: i64, guide: i64 },
    NewTab { stamp: i64, guide: i64 },
    Step { stamp: i64, step: i64 },
    Detail { stamp: i64, step: i64 },
    Tick { stamp: i64, step: i64, goal: i64 },
    Skip { stamp: i64, step: i64 },
    Undo { stamp: i64 },
    Back { stamp: i64 },
    Previous { stamp: i64 },
    Next { stamp: i64 },
    Reset { stamp: i64 },
    Paths { stamp: i64 },
    Choose { stamp: i64, option: i64 },
    Tool { stamp: i64, slot: i64, value: i64 },
    Navigate { map: u32, x: f64, y: f64 },
    Keep,
    Cancel,
}

impl Command {
    pub(crate) fn op(self) -> Option<i64> {
        Some(match self {
            Self::Open | Self::Renew => 13,
            Self::Close => 14,
            Self::Step { .. } => 15,
            Self::Back { .. } => 16,
            Self::Load { .. } => 17,
            Self::Continue { .. } => 18,
            Self::Paths { .. } => 19,
            Self::Choose { .. } => 20,
            Self::Reset { .. } => 21,
            Self::Detail { .. } => 22,
            Self::Tick { .. } => 23,
            Self::Next { .. } => 24,
            Self::Previous { .. } => 25,
            Self::Tool { .. } => 26,
            Self::NewTab { .. } => 27,
            Self::Skip { .. } => 28,
            Self::Undo { .. } => 29,
            Self::Attach { .. } | Self::Detach => 30,
            Self::Navigate { .. } | Self::Keep | Self::Cancel => return None,
        })
    }

    /// Map.lua's pnav row. Only columns 0..35 are digits. 36..39 start or end a command.
    fn columns(self) -> Option<Vec<u32>> {
        let (stamp, index) = match self {
            Self::Open | Self::Close | Self::Attach { .. } | Self::Detach => (468, None),
            Self::Renew => (469, None),
            Self::Undo { stamp }
            | Self::Back { stamp }
            | Self::Next { stamp }
            | Self::Previous { stamp }
            | Self::Reset { stamp }
            | Self::Paths { stamp } => (stamp, None),
            Self::Continue { stamp, tab } => (stamp, Some(tab)),
            Self::Load { stamp, guide } | Self::NewTab { stamp, guide } => (stamp, Some(guide)),
            Self::Step { stamp, step }
            | Self::Detail { stamp, step }
            | Self::Tick { stamp, step, .. }
            | Self::Skip { stamp, step } => (stamp, Some(step)),
            Self::Choose { stamp, option } => (stamp, Some(option)),
            Self::Tool { stamp, slot, .. } => (stamp, Some(slot)),
            Self::Keep => return Some(vec![37]),
            Self::Cancel => return Some(vec![39]),
            Self::Navigate { map, x, y } => {
                if !(1..36u32.pow(3)).contains(&map)
                    || ![x, y].iter().all(|v| (0.0..=1.0).contains(v))
                {
                    return None;
                }
                let [x, y] = [x, y].map(|v| (v * 1295.).round() as u32);
                return Some(vec![
                    36,
                    map / 1296,
                    map / 36 % 36,
                    map % 36,
                    x / 36,
                    x % 36,
                    y / 36,
                    y % 36,
                ]);
            }
        };
        if !(432..1296).contains(&stamp) {
            return None;
        }
        let stamp = stamp as u32;
        let mut cells = vec![38, 12, self.op()? as u32, stamp / 36, stamp % 36];
        if let Some(index) = index {
            let single = matches!(self, Self::Continue { .. } | Self::Choose { .. });
            if !(1..if single { 36 } else { 1296 }).contains(&index) {
                return None;
            }
            if !single {
                cells.push(index as u32 / 36);
            }
            cells.push(index as u32 % 36);
        }
        match self {
            Self::Attach { .. } => cells.push(1),
            Self::Detach => cells.push(0),
            Self::Tick { goal, .. } if (1..36).contains(&goal) => cells.push(goal as u32),
            Self::Tool { value, .. } if value == 0 || (6..=20).contains(&value) => {
                cells.push(value as u32)
            }
            Self::Tick { .. } | Self::Tool { .. } => return None,
            _ => {}
        }
        cells.push(cells[2..].iter().sum::<u32>() % 36);
        if let Self::Attach { guide_focus } = self {
            cells.extend([38, if guide_focus { 8 } else { 9 }]);
        }
        Some(cells)
    }
}

impl InputControls {
    pub(crate) fn take_polestar_error(&mut self) -> Option<String> {
        self.polestar_error.take()
    }

    pub(crate) fn polestar(&mut self, command: Command) -> io::Result<()> {
        self.polestar_at(command, Clock::now())
    }

    pub(super) fn polestar_at(&mut self, command: Command, now: Clock) -> io::Result<()> {
        self.collect_reply();
        if self.pending.is_some() || self.state.setting.is_some() || self.spell_request_pending() {
            return Err(io::Error::other("Waiting for the previous game request."));
        }
        let hub = self.state.fresh_hub(now).map_err(io::Error::other)?;
        let plain = matches!(command.op(), Some(13..=16 | 19 | 22..=25 | 28..=30));
        if plain && hub.data["combat"] == true {
            if hub.data["typing"] != false
                || self.state.settled_at.is_some_and(|at| now.steady < at)
            {
                return Err(io::Error::other("WoW is typing or loading."));
            }
        } else {
            self.state
                .settings_ready(hub, now)
                .map_err(io::Error::other)?;
        }
        let pad = &hub.data["pad"];
        let row = TapRow::parse(pad, "pnav").map_err(io::Error::other)?;
        if pad["rows"]["pnav"] != 21 || row.columns != 40 {
            return Err(io::Error::other("Waiting for the Polestar controls."));
        }
        let taps = command
            .columns()
            .ok_or_else(|| io::Error::other("Invalid Polestar destination."))?
            .into_iter()
            .map(|column| Ok(hub.tap(row.aim(column).map_err(io::Error::other)?, now)))
            .collect::<io::Result<_>>()?;
        self.send(
            Dispatch::One(Request::TapSequence(taps)),
            PostOrigin::Polestar,
            now.steady,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Command::*;

    #[test]
    fn guide_commands_keep_the_stamp_and_all_arguments_inside_the_frame() {
        let stamp = 487;
        let step = 61;
        assert_eq!(Detach.columns().unwrap(), [38, 12, 30, 13, 0, 0, 7]);
        assert_eq!(
            Attach { guide_focus: true }.columns().unwrap(),
            [38, 12, 30, 13, 0, 1, 8, 38, 8]
        );
        assert_eq!(
            Attach { guide_focus: false }.columns().unwrap(),
            [38, 12, 30, 13, 0, 1, 8, 38, 9]
        );
        assert_eq!(Open.columns().unwrap(), [38, 12, 13, 13, 0, 26]);
        assert_eq!(Renew.columns().unwrap(), [38, 12, 13, 13, 1, 27]);
        assert_eq!(Close.columns().unwrap(), [38, 12, 14, 13, 0, 27]);
        assert_eq!(Next { stamp }.columns().unwrap(), [38, 12, 24, 13, 19, 20]);
        assert_eq!(
            Detail { stamp, step }.columns().unwrap(),
            [38, 12, 22, 13, 19, 1, 25, 8]
        );
        assert_eq!(
            Tick {
                stamp,
                step,
                goal: 5
            }
            .columns()
            .unwrap(),
            [38, 12, 23, 13, 19, 1, 25, 5, 14]
        );
        assert_eq!(
            Tool {
                stamp,
                slot: 37,
                value: 20
            }
            .columns()
            .unwrap(),
            [38, 12, 26, 13, 19, 1, 1, 20, 8]
        );
        assert_eq!(
            Skip { stamp, step }.columns().unwrap(),
            [38, 12, 28, 13, 19, 1, 25, 14]
        );
        for command in [
            Tick {
                stamp,
                step,
                goal: 0,
            },
            Tick {
                stamp,
                step,
                goal: 36,
            },
            Tool {
                stamp,
                slot: 1,
                value: 5,
            },
            Detail { stamp, step: 1296 },
            NewTab { stamp, guide: 0 },
        ] {
            assert_eq!(command.columns(), None);
        }
    }
}

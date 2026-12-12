use super::{Clock, Dispatch, InputControls, PostOrigin, TapRow, io};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Command {
    Continue { stamp: i64, tab: i64 },
    Load { stamp: i64, guide: i64 },
    Step { stamp: i64, step: i64 },
    Choose { stamp: i64, option: i64 },
    Navigate { map: u32, x: f64, y: f64 },
    Keep,
    Cancel,
}

impl Command {
    /// Map.lua's pnav row. Only columns 0..35 are digits. 36..39 start or end a command.
    fn columns(self) -> Option<Vec<u32>> {
        let (op, stamp, index, digits) = match self {
            Self::Continue { stamp, tab } => (18, stamp, tab, 1),
            Self::Load { stamp, guide } => (17, stamp, guide, 2),
            Self::Step { stamp, step } => (15, stamp, step, 2),
            Self::Choose { stamp, option } => (20, stamp, option, 1),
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
        if !(432..1296).contains(&stamp) || !(1..36i64.pow(digits)).contains(&index) {
            return None;
        }
        let (stamp, index) = (stamp as u32, index as u32);
        let mut cells = vec![38, 12, op, stamp / 36, stamp % 36];
        if digits == 2 {
            cells.push(index / 36);
        }
        cells.push(index % 36);
        cells.push(cells[2..].iter().sum::<u32>() % 36);
        Some(cells)
    }
}

impl InputControls {
    pub(crate) fn polestar(&mut self, command: Command) -> io::Result<()> {
        self.polestar_at(command, Clock::now())
    }

    pub(super) fn polestar_at(&mut self, command: Command, now: Clock) -> io::Result<()> {
        self.collect_reply();
        if self.pending.is_some() || self.state.setting.is_some() || self.spell_request_pending() {
            return Err(io::Error::other("Waiting for the previous game request."));
        }
        let hub = self.state.fresh_hub(now).map_err(io::Error::other)?;
        self.state
            .settings_ready(hub, now)
            .map_err(io::Error::other)?;
        let pad = &hub.data["pad"];
        let row = TapRow::parse(pad, "pnav").map_err(io::Error::other)?;
        if pad["rows"]["pnav"] != 21 || row.columns != 40 {
            return Err(io::Error::other("Waiting for the Polestar controls."));
        }
        let taps = command
            .columns()
            .ok_or_else(|| io::Error::other("Invalid Polestar destination."))?
            .into_iter()
            .map(|column| {
                Ok((
                    ("pnav", column),
                    hub.tap(row.aim(column).map_err(io::Error::other)?, now),
                ))
            })
            .collect::<io::Result<_>>()?;
        self.send(
            Dispatch::Spaced {
                taps,
                cancelled: None,
            },
            PostOrigin::Polestar,
            now.steady,
        )
    }
}

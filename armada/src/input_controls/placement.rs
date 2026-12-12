use std::time::{Instant, SystemTime};

use super::spellbook::{BarLayer, BarTarget};
use super::{Clock, POST_TIME, TouchAim, TouchCast};
use crate::world::Placement;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CastCell {
    Touch(TouchCast),
    Bar(BarTarget, BarLayer),
}

#[derive(Default)]
pub(super) struct CastPlacement {
    last_count: i64,
    cast: Option<Cast>,
}

struct Cast {
    cell: CastCell,
    viewport: (u32, u32),
    started: SystemTime,
    aim: Option<Aim>,
}

struct Aim {
    point: Option<TouchAim>,
    deadline: SystemTime,
    expires: Instant,
}

impl CastPlacement {
    pub(super) fn started(&mut self, cell: CastCell, viewport: (u32, u32), at: SystemTime) {
        self.cast = Some(Cast {
            cell,
            viewport,
            started: at,
            aim: None,
        });
    }

    pub(super) fn observe(&mut self, report: Placement, published: SystemTime, now: Clock) {
        if report.count < self.last_count || (report.on && report.count == self.last_count) {
            return;
        }
        self.last_count = report.count;
        let Some(cast) = &mut self.cast else { return };
        let Ok(delay) = published.duration_since(cast.started) else {
            return;
        };
        if cast.aim.is_some() || delay >= POST_TIME {
            self.cancel();
            return;
        }
        if !report.on {
            return;
        }
        let deadline = published + POST_TIME;
        cast.aim = Some(Aim {
            point: park_point(report, cast.viewport),
            deadline,
            expires: now.steady + deadline.duration_since(now.wall).unwrap_or_default(),
        });
    }

    pub(super) fn target(
        &self,
        cell: CastCell,
        viewport: (u32, u32),
        now: Clock,
    ) -> Result<Option<(TouchAim, SystemTime)>, &'static str> {
        let Some(cast) = self.cast.as_ref().filter(|cast| cast.cell == cell) else {
            return Ok(None);
        };
        let Some(aim) = &cast.aim else {
            return Ok(None);
        };
        if viewport != cast.viewport || now.wall >= aim.deadline || now.steady >= aim.expires {
            return Err("WoW ground targeting is stale.");
        }
        let point = aim.point.ok_or("No safe WoW ground placement point.")?;
        Ok(Some((point, aim.deadline)))
    }

    pub(super) fn placed(&mut self) {
        if let Some(aim) = self.cast.as_mut().and_then(|cast| cast.aim.as_mut()) {
            aim.point = None;
        }
    }

    pub(super) fn cancel(&mut self) {
        self.cast = None;
    }
}

fn park_point(report: Placement, (width, height): (u32, u32)) -> Option<TouchAim> {
    let (x, y) = (report.x?, report.y?);
    let (w, h) = (f64::from(width), f64::from(height));
    // TapPad pad28 rounds the sink center to a tenth of a game pixel. Verify the
    // point is still over that sink so a late click is caught when the aim ends.
    if !((x - w * 0.5).abs() <= 0.051 && (y - h * (214.5 / 540.0)).abs() <= 0.051) {
        return None;
    }
    // Leave enough room for the helper to map a game pixel to a client pixel.
    let (left, top, right, bottom) = (x - 2.0, y - 2.0, x + 2.0, y + 2.0);
    if !(left >= 0.0 && top >= 0.0 && right <= w && bottom <= h) {
        return None;
    }
    Some(TouchAim {
        width,
        height,
        left,
        top,
        right,
        bottom,
    })
}

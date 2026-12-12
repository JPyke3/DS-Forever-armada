use super::*;
use crate::world::Shop;

#[derive(Default)]
pub(super) struct Feed {
    report: Option<(Shop, SystemTime)>,
    requested: Option<Instant>,
    visit: Visit,
    error: Option<String>,
}

#[derive(Default)]
enum Visit {
    #[default]
    Idle,
    Opening(SystemTime),
    Owned,
    Closing(SystemTime),
}

impl Feed {
    pub(super) fn observe(&mut self, doc: &Map<String, Value>, stamp: Option<SystemTime>) {
        let Some(at) =
            stamp.filter(|stamp| self.report.as_ref().is_none_or(|(_, prev)| stamp >= prev))
        else {
            *self = Self::default();
            return;
        };
        let state = Shop::parse(doc);
        self.visit = match (&self.visit, &state) {
            (Visit::Opening(sent), Shop::Shown) if at >= *sent && at <= *sent + POST_TIME => {
                Visit::Owned
            }
            (Visit::Opening(sent), Shop::Available) if at < *sent + POST_TIME => {
                Visit::Opening(*sent)
            }
            (Visit::Owned, Shop::Shown) => Visit::Owned,
            (Visit::Closing(sent), Shop::Shown) if at < *sent + POST_TIME => Visit::Closing(*sent),
            (Visit::Closing(_), Shop::Shown) => Visit::Owned,
            _ => Visit::Idle,
        };
        self.report = Some((state, at));
        self.requested = None;
        self.error = None;
    }

    pub(super) fn failed(&mut self, error: io::Error) {
        self.error = Some(error.to_string());
        self.visit = Visit::Idle;
    }

    fn current(&self, hub: &FreshHub, now: Clock) -> Option<(&Shop, SystemTime)> {
        let (state, at) = self.report.as_ref()?;
        (*at >= hub.first_published
            && now
                .wall
                .duration_since(*at)
                .is_ok_and(|age| age < FRESH_TIME))
        .then_some((state, *at))
    }
}

impl InputControls {
    pub(crate) fn shop_lock(&self) -> Option<String> {
        let now = Clock::now();
        let feed = &self.state.shop;
        let Ok(hub) = self.state.fresh_hub(now) else {
            return Some("Waiting for WoW.".into());
        };
        if hub.data["combat"] != false {
            return Some("After the fight".into());
        }
        if matches!(feed.visit, Visit::Opening(_) | Visit::Closing(_)) {
            return Some("Waiting for Shop.".into());
        }
        if let Some(err) = &feed.error {
            return Some(err.chars().take(48).collect());
        }
        match feed.current(hub, now) {
            Some((Shop::Off(line), _)) => Some(line.clone()),
            Some((Shop::Available | Shop::Shown, _))
                if self.state.settings_ready(hub, now).is_ok()
                    && book::taps(hub, now, "radial", &[28]).is_ok() =>
            {
                None
            }
            _ => Some("Waiting for Shop controls.".into()),
        }
    }

    pub(crate) fn refresh_shop(&mut self, visible: bool) {
        self.refresh_shop_at(visible, Clock::now());
    }

    pub(super) fn refresh_shop_at(&mut self, visible: bool, now: Clock) {
        let feed = &self.state.shop;
        if !visible && matches!(feed.visit, Visit::Idle) {
            return;
        }
        if feed.requested.is_some_and(|t| now.steady < t + POST_TIME) {
            return;
        }
        let Ok(hub) = self.window_ready(now) else {
            return;
        };
        let needs_refresh = match feed.visit {
            Visit::Opening(sent) | Visit::Closing(sent) => now.wall >= sent + POST_TIME,
            _ => feed
                .current(hub, now)
                .is_none_or(|(_, at)| now.wall >= at + FRESH_TIME - POST_TIME),
        };
        if hub.pad_layout.is_none() || !needs_refresh {
            return;
        }
        if let Ok(taps) = book::taps(hub, now, "pause", &[11])
            && self.post_batch(taps, PostOrigin::Shop, now.steady).is_ok()
        {
            self.state.shop.requested = Some(now.steady);
        }
    }

    pub(crate) fn shop_owned(&self) -> bool {
        matches!(self.state.shop.visit, Visit::Owned)
    }

    pub(crate) fn shop(&mut self, open: bool) -> bool {
        self.shop_at(open, Clock::now())
    }

    pub(super) fn shop_at(&mut self, open: bool, now: Clock) -> bool {
        self.collect_reply();
        let Ok(hub) = self.window_ready(now) else {
            return false;
        };
        let feed = &self.state.shop;
        let Some((state, at)) = feed.current(hub, now) else {
            return false;
        };
        let (column, visit) = match (open, state, &feed.visit) {
            (true, Shop::Shown, Visit::Idle | Visit::Owned) => return true,
            (true, Shop::Available, Visit::Idle) => (28, Visit::Opening(now.wall)),
            (false, Shop::Shown, Visit::Owned) => (29, Visit::Closing(now.wall)),
            _ => return false,
        };
        let Ok(mut taps) = book::taps(hub, now, "radial", &[column]) else {
            return false;
        };
        taps[0].expires = taps[0].expires.min(at + FRESH_TIME);
        if self.post_batch(taps, PostOrigin::Shop, now.steady).is_err() {
            return false;
        }
        self.state.shop.visit = visit;
        true
    }
}

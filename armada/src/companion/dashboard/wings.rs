//! The controller is one band. Both displays use this same frame of the slide.
use super::*;
use crate::world::Wings;
use iced::{Point, Rectangle, Size, Vector};

#[derive(Default)]
pub(in crate::companion) struct Slide {
    target: bool,
    progress: f32,
    last: Option<Instant>,
}

impl Slide {
    pub(in crate::companion) fn set(&mut self, target: bool, now: Instant) {
        if self.target != target {
            self.tick(now);
            self.target = target;
            self.last = Some(now);
        }
    }

    pub(in crate::companion) fn moving(&self) -> bool {
        self.last.is_some()
    }

    pub(in crate::companion) fn tick(&mut self, now: Instant) {
        let Some(last) = self.last else { return };
        let step = now.saturating_duration_since(last).as_secs_f32() / 0.240;
        self.progress = (self.progress + if self.target { step } else { -step }).clamp(0., 1.);
        self.last = (self.progress != if self.target { 1. } else { 0. }).then_some(now);
    }

    pub(in crate::companion) fn eased(&self) -> f32 {
        let t = self.progress;
        t * t * (3. - 2. * t)
    }
}

#[derive(Default)]
pub(in crate::companion) struct TopBar {
    pub live: bool,
    pub app_capable: bool,
    app_owns: bool,
    pub away: bool,
    pub cast: bool,
    slide: Slide,
}

impl TopBar {
    pub(super) fn observe(&mut self, fields: &Value, now: Instant) {
        let map = &fields["padmap"];
        let pad = &map["dpad"];
        let hud = &fields["actionbar"]["hudS"];
        let combat = hud["c"] == true;
        // Party uses combat alone. Otherwise B can give the buttons back
        // during combat, and an armed attack can take them before the pull.
        let active = if fields["party"]["on"] == true {
            combat
        } else {
            map["fight"]
                .as_bool()
                .unwrap_or(combat || hud["aa"] == true || hud["ar"] == true)
        };
        self.live = pad["ct"] == 1 && pad["ss"] != 1;
        self.app_capable = self.live && matches!(pad["aw"].as_u64(), Some(0 | 1));
        self.app_owns = self.app_capable && pad["aw"] == 1 && pad["mu"] != 1;
        self.away = self.live && active;
        self.cast = self.away && pad["cc"] == 1;
        if self.live {
            self.slide.set(self.away, now);
        } else {
            self.slide = Slide::default();
        }
    }

    pub fn moving(&self) -> bool {
        self.slide.moving()
    }

    pub(super) fn tick(&mut self, now: Instant) {
        self.slide.tick(now);
    }

    pub(super) fn slide(&self) -> f32 {
        self.slide.eased()
    }

    pub fn pieces(&self, plan: Option<&Wings>, screen: Size) -> Option<Pieces> {
        if !self.app_owns || self.slide.progress == 0. || plan.is_some_and(|p| !p.slide) {
            return None;
        }
        let mut boxes = [None; 12];
        let width = screen.width;
        let height = screen.height;
        let (w, h, s) = plan.map_or((1920., 1080., 1.75), |p| {
            (p.width as f32, p.height as f32, (p.scale * p.shrink) as f32)
        });
        // Keep both halves in bounds on a narrow output before the
        // add-on supplies its own positions (outer edge is 126 units).
        let unit = (s * height / h).min(width * (440. / 1920.) / 126.);

        for side in 0..2 {
            let dir = if side == 0 { -1. } else { 1. };
            let piece = |key: &str| {
                plan?
                    .pieces
                    .get(key)
                    .map(|p| Point::new(p.x as f32 * width / w, p.y as f32 * height / h))
            };
            let center = piece(["dp", "fa"][side]).unwrap_or_else(|| {
                Point::new(width * (960. + dir * 520.) / 1920., height * 938. / 1080.)
            });
            for (i, (x, y)) in [(-47.5, 0.), (0., -25.), (47.5, 0.), (0., 25.)]
                .into_iter()
                .enumerate()
            {
                boxes[4 * side + i] = Some(crate::companion::paint::at(
                    center + Vector::new(x * unit, y * unit),
                    46. * unit,
                ));
            }
            // NB.outerGeo: the plate and trigger are optional in a solved plan.
            let plate_h = 46.5 * 31. / 39.;
            for (index, key, dy, spans) in [
                (
                    8 + side,
                    ["pl", "pr"][side],
                    -48. + plate_h / 2.,
                    (46.5, plate_h),
                ),
                (
                    10 + side,
                    ["zl", "zr"][side],
                    -48. + plate_h + 3.645 + 9.675,
                    (19.35, 19.35),
                ),
            ] {
                let pos = if plan.is_none() {
                    Some(center + Vector::new(dir * 102.75 * unit, dy * unit))
                } else {
                    piece(key)
                };
                if let Some(pos) = pos {
                    let size = Size::new(spans.0 * unit, spans.1 * unit);
                    boxes[index] = Some(Rectangle::new(
                        pos - Vector::new(size.width / 2., size.height / 2.),
                        size,
                    ));
                }
            }
        }
        let top = boxes.iter().flatten().map(|r| r.y).fold(height, f32::min);
        let drop = (1. - self.slide()) * (height - top + 2.);
        for rect in boxes.iter_mut().flatten() {
            rect.y += drop;
        }
        Some(Pieces { screen, boxes })
    }
}

#[derive(Clone, Copy)]
pub(in crate::companion) struct Pieces {
    pub screen: Size,
    pub boxes: [Option<Rectangle>; 12],
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn wings_use_the_solved_centres_and_yield_fades_to_the_game() {
        let mut top = TopBar::default();
        let start = Instant::now();
        let mut fields =
            json!({"padmap":{"dpad":{"ct":1,"aw":1}},"actionbar":{"hudS":{"ar":true}}});
        top.observe(&fields, start);
        top.tick(start + Duration::from_secs(1));
        assert!(top.away && !top.cast);
        let mut plan = Wings {
            version: None,
            width: 1920.,
            height: 1080.,
            slide: true,
            shrink: 0.8,
            scale: 1.75,
            hud: None,
            pieces: [
                (
                    "dp".into(),
                    crate::world::Box4 {
                        x: 500.,
                        y: 800.,
                        w: 200.,
                        h: 140.,
                    },
                ),
                (
                    "fa".into(),
                    crate::world::Box4 {
                        x: 1400.,
                        y: 800.,
                        w: 200.,
                        h: 140.,
                    },
                ),
            ]
            .into(),
        };
        let screen = Size::new(960., 540.);
        let pieces = top.pieces(Some(&plan), screen).unwrap();
        assert_eq!(pieces.boxes[1].unwrap().center(), Point::new(250., 382.5));
        assert_eq!(pieces.boxes[5].unwrap().center(), Point::new(700., 382.5));
        assert!(pieces.boxes[8..].iter().all(Option::is_none));
        plan.slide = false;
        assert!(top.pieces(Some(&plan), screen).is_none());
        fields["party"] = json!({"on":true});
        top.observe(&fields, start + Duration::from_secs(2));
        assert!(!top.away);
    }

    #[test]
    fn wings_first_fight_quiet_clock_return_and_reversal() {
        let mut top = TopBar::default();
        let start = Instant::now();
        let mut fields =
            json!({"padmap":{"dpad":{"ct":1,"cc":1,"aw":1}},"actionbar":{"hudS":{"c":true}}});
        top.observe(&fields, start);
        assert!(top.away && top.cast && top.moving());
        let screen = Size::new(1920., 1080.);
        let at = |ms| start + Duration::from_millis(ms);
        top.tick(at(120));
        assert_eq!(top.slide(), 0.5);
        top.tick(at(25_000));
        let pieces = top.pieces(None, screen).unwrap();
        assert_eq!(pieces.boxes[0].unwrap().center(), Point::new(356.875, 938.));
        assert!(!top.moving());
        fields["padmap"]["fight"] = json!(false);
        top.observe(&fields, at(25_000));
        top.tick(at(25_120));
        assert!(!top.cast && !top.away);
        assert_eq!(top.slide(), 0.5);
        fields["padmap"]["fight"] = json!(true);
        top.observe(&fields, at(25_120));
        top.tick(at(25_300));
        assert_eq!(top.slide(), 1.);
        for (key, value) in [("aw", 0), ("ss", 1), ("ct", 0)] {
            let mut copy = fields.clone();
            copy["padmap"]["dpad"][key] = json!(value);
            top.observe(&copy, at(25_300));
            assert!(top.pieces(None, screen).is_none());
        }
    }
}

use super::*;
use crate::world::{Docs, GuidePin, GuidePins, PinKind};
use std::sync::{Arc, LazyLock};

const GOLD: Color = Color::from_rgb(249. / 255., 202. / 255., 112. / 255.);
const AQUA: Color = Color::from_rgb(122. / 255., 233. / 255., 244. / 255.);
const INK: Color = Color::from_rgb(10. / 255., 19. / 255., 20. / 255.);
const LEAF: Color = Color::from_rgb(164. / 255., 218. / 255., 103. / 255.);

// Explicit positions keep existing preferences stable if the rows move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GuideLayer {
    Route = 1,
    Areas = 2,
    Spawns = 4,
    Goals = 8,
    HandIns = 16,
    Services = 32,
    Available = 64,
    Travel = 128,
    Upcoming = 256,
}

impl GuideLayer {
    pub(crate) const ALL: [(Self, &'static str); 9] = [
        (Self::Route, "Route"),
        (Self::Areas, "Search areas"),
        (Self::Spawns, "Spawn markers"),
        (Self::Goals, "Other goals"),
        (Self::HandIns, "Hand-ins"),
        (Self::Services, "Nearby services"),
        (Self::Available, "Available quests"),
        (Self::Travel, "Travel stops"),
        (Self::Upcoming, "Upcoming steps"),
    ];
}

impl GuideOptions {
    pub(crate) fn shows(self, layer: GuideLayer) -> bool {
        self.enabled && self.hidden & layer as u16 == 0
    }

    pub(crate) fn set(&mut self, layer: GuideLayer, on: bool) {
        if on {
            self.hidden &= !(layer as u16);
        } else {
            self.hidden |= layer as u16;
        }
    }
}

#[derive(Default)]
pub(super) struct GuideOverlay {
    pins: Option<Arc<GuidePins>>,
    label: Option<String>,
    title: Option<String>,
    objective: Option<String>,
    coords: Option<(i64, f64, f64)>,
}

impl TerrainView {
    pub(crate) fn sync_guide(&mut self, options: GuideOptions, docs: &Docs) {
        self.guide_options = options;
        self.guide = GuideOverlay::default();
        let ps = &docs.polestar;
        let Some(g) = ps
            .guide
            .as_ref()
            .filter(|g| g.have && !g.none && !g.complete)
        else {
            return;
        };
        if !options.enabled || docs.corpse_run() || g.companion == Some(false) {
            return;
        }
        self.guide.pins.clone_from(&ps.pins);
        let step = ps.step.as_ref();
        let detail = g.shown.and_then(|i| ps.details.get(&(g.stamp, i)));
        self.guide.label = step
            .and_then(|s| s.words.as_ref().or(s.action.as_ref()))
            .or_else(|| {
                let d = detail?;
                d.goals
                    .iter()
                    .find(|goal| Some(goal.goal) == d.current)?
                    .text
                    .as_ref()
            })
            .or_else(|| detail?.title.as_ref())
            .or(g.title.as_ref())
            .cloned();
        self.guide.title = step
            .and_then(|s| s.quest_title.clone())
            .or_else(|| detail?.title.clone());
        self.guide.objective = step.and_then(|s| s.action.clone());
        self.guide.coords = step.and_then(|s| Some((s.map, s.x?, s.y?)));
        if let Some(target) = ps.pins.as_ref().and_then(|pins| pins.target.as_ref()) {
            self.guide.coords = Some((target.map, target.x, target.y));
            if let Some(label) = &target.title {
                self.guide.label = Some(label.clone());
                self.guide.title = Some(label.clone());
            }
            if target.trip {
                self.guide.objective = None;
            }
        }
    }

    fn guide_pins(&self) -> Option<&GuidePins> {
        self.guide
            .pins
            .as_deref()
            .filter(|p| self.place["mapID"].as_i64() == Some(p.map))
    }

    pub(crate) fn guide_animating(&self) -> bool {
        self.guide_pins().is_some_and(|p| {
            (p.path.is_some() && self.guide_options.shows(GuideLayer::Route))
                || p.markers.iter().any(|p| p.kind == PinKind::Target)
        })
    }

    pub(crate) fn guide_label(&self) -> Option<&str> {
        self.guide.label.as_deref()
    }

    pub(crate) fn guide_objective(&self) -> Option<&str> {
        self.guide
            .objective
            .as_deref()
            .or_else(|| self.guide_label())
    }

    pub(crate) fn guide_coords(&self) -> String {
        self.guide
            .coords
            .map(|(_, x, y)| format!("{:.1}, {:.1}", x * 100., y * 100.))
            .unwrap_or_default()
    }

    fn target(&self, projection: MapProjection) -> Option<(f64, f64)> {
        if let Some(pin) = self
            .guide_pins()
            .and_then(|s| s.markers.iter().find(|p| p.kind == PinKind::Target))
        {
            return projection.world_marker(pin.continent, pin.north, pin.west);
        }
        let (id, x, y) = self.guide.coords?;
        (self.place["mapID"].as_i64() == Some(id)).then(|| projection.marker(x, y))?
    }

    pub(crate) fn guide_distance(&self) -> Option<String> {
        let projection = self.projection(self.canvas_size.get(), self.current.as_ref())?;
        let (x, y) = self.target(projection)?;
        let (px, py) = projection.player();
        let (sx, sy) = projection.scale(1.);
        let yards = ((x - px) / sx).hypot((y - py) / sy);
        yards.is_finite().then(|| format!("{yards:.0} yd"))
    }

    pub(super) fn draw_guide(
        &self,
        layer: &mut canvas::Frame,
        size: Size,
        projection: MapProjection,
        expanded: bool,
        header: f32,
    ) {
        use GuideLayer::*;
        let opts = self.guide_options;
        let pixel = |(x, y): (f64, f64)| Point::new(size.width * x as f32, size.height * y as f32);
        let world = |c, x, y| {
            projection
                .world_marker(c, x, y)
                .map(pixel)
                .filter(|p| p.x.is_finite() && p.y.is_finite())
        };
        let inside = |p: Point| p.x >= 0. && p.y >= 0. && p.x <= size.width && p.y <= size.height;
        static START: LazyLock<Instant> = LazyLock::new(Instant::now);
        let t = START.elapsed().as_secs_f32();
        if let Some(pins) = self.guide_pins() {
            for pin in &pins.markers {
                let Some(pt) = world(pin.continent, pin.north, pin.west) else {
                    continue;
                };
                if !opts.shows(Areas) || (pin.kind == PinKind::Goal && !opts.shows(Goals)) {
                    continue;
                }
                let area = if pin.hull.len() >= 3 {
                    canvas::Path::new(|path| {
                        for (i, &(x, y)) in pin.hull.iter().enumerate() {
                            if let Some(p) = world(pin.continent, x, y) {
                                if i == 0 {
                                    path.move_to(p)
                                } else {
                                    path.line_to(p)
                                }
                            }
                        }
                        path.close();
                    })
                } else if let Some(r) = pin.radius {
                    canvas::Path::circle(pt, (projection.scale(r).0 as f32 * size.width).min(5000.))
                } else {
                    continue;
                };
                let ink = if pin.kind == PinKind::Goal {
                    LEAF
                } else {
                    AQUA
                };
                layer.fill(&area, ink.scale_alpha(0.16));
                layer.stroke(
                    &area,
                    canvas::Stroke::default()
                        .with_color(ink.scale_alpha(0.8))
                        .with_width(1.2),
                );
            }
            if opts.shows(Route)
                && let Some(path) = &pins.path
            {
                let mut budget = 360;
                for leg in &path.legs {
                    let mut offset = (t * 22.) % 17.;
                    for pair in leg.points.windows(2) {
                        let [a, b] = [pair[0], pair[1]].map(|(x, y)| world(leg.continent, x, y));
                        let (Some(a), Some(b)) = (a, b) else { continue };
                        let len = a.distance(b);
                        if !len.is_finite() || len < 0.1 {
                            continue;
                        }
                        if let Some((first, last)) = clip(a, b, size) {
                            let delta = b - a;
                            let line = canvas::Path::line(a + delta * first, a + delta * last);
                            for (ink, width) in [
                                (INK.scale_alpha(0.72), 6.),
                                (Color::from_rgb8(95, 58, 24), 3.),
                            ] {
                                layer.stroke(
                                    &line,
                                    canvas::Stroke::default().with_color(ink).with_width(width),
                                );
                            }
                            let mut d = first * len + (offset - first * len).rem_euclid(17.);
                            while d <= last * len && budget > 0 {
                                let pos = a + delta * (d / len);
                                layer.fill(&canvas::Path::circle(pos, 5.), GOLD.scale_alpha(0.3));
                                layer.fill(&canvas::Path::circle(pos, 2.2), GOLD);
                                budget -= 1;
                                d += 17.;
                            }
                        }
                        offset = (offset - len).rem_euclid(17.);
                    }
                }
            }
            for pin in pins.markers.iter().rev() {
                if let Some(pt) = world(pin.continent, pin.north, pin.west).filter(|&p| inside(p)) {
                    marker(layer, pt, pin, opts, expanded);
                }
            }
        }
        let r = if expanded {
            15.
        } else {
            (size.height * 0.061).clamp(11., 21.)
        };
        if let Some(pt) = self
            .target(projection)
            .map(pixel)
            .and_then(|pt| edge(pt, size, r + 4., header))
        {
            let pulse = (t * 3.).sin() * 0.5 + 0.5;
            let orbit = r * (1.86 + pulse * 0.21);
            for n in 0..20 {
                let angle = n as f32 * TAU / 20. + t * 0.19;
                let tip = |a: f32| pt + Vector::new(a.cos(), a.sin()) * orbit;
                let dash = canvas::Path::line(tip(angle), tip(angle + 0.20));
                layer.stroke(
                    &dash,
                    canvas::Stroke::default()
                        .with_width(2.8)
                        .with_color(INK.scale_alpha(0.45)),
                );
                layer.stroke(
                    &dash,
                    canvas::Stroke::default().with_width(1.6).with_color(GOLD),
                );
            }
            layer.fill(&canvas::Path::circle(pt, r + 3.), INK.scale_alpha(0.56));
            layer.fill(&canvas::Path::circle(pt, r), Color::from_rgb8(78, 19, 10));
            ring(layer, pt, r, GOLD, 1.7);
            let label = |content, position, size: f32| canvas::Text {
                content,
                position,
                size: size.into(),
                font: skin::BOOK,
                color: Color::from_rgb8(255, 227, 154),
                horizontal_alignment: iced::alignment::Horizontal::Center,
                vertical_alignment: iced::alignment::Vertical::Center,
                ..Default::default()
            };
            layer.fill_text(label("?".into(), pt, 1.55 * r));
            if let Some(name) = self.guide.title.as_deref().or_else(|| self.guide_label())
                && size.width > 160.
                && size.height > 124.
            {
                let font = (r * 0.99).max(14.);
                let limit = ((size.width - 24.) / (0.6 * font)).min(26.) as usize;
                let mut caption: String = name.chars().take(limit).collect();
                if name.chars().count() > limit {
                    caption.push('…');
                }
                let w = (caption.chars().count() as f32 * font * 0.54 + 22.).min(size.width - 12.);
                let h = font * 1.78;
                let above = pt.y - orbit - h - 4.;
                let below = pt.y + orbit + 4.;
                let player = pixel(projection.player());
                let overlaps = (pt.x - player.x).abs() < w * 0.5 + 12.
                    && (above + h * 0.5 - player.y).abs() < h * 0.5 + 12.;
                let y = if above < header + 2. || (overlaps && below + h < size.height) {
                    below
                } else if overlaps {
                    (player.y - 20. - h).max(3.)
                } else {
                    above
                };
                let start = Point::new(
                    (pt.x - w * 0.5).clamp(6., size.width - w - 6.),
                    y.min(size.height - h - 4.),
                );
                let plaque = canvas::Path::rounded_rectangle(start, Size::new(w, h), 5.0.into());
                layer.fill(&plaque, Color::from_rgba8(22, 13, 9, 0.91));
                layer.stroke(
                    &plaque,
                    canvas::Stroke::default()
                        .with_color(GOLD.scale_alpha(0.75))
                        .with_width(1.),
                );
                layer.fill_text(label(caption, start + Vector::new(w * 0.5, h * 0.5), font));
            }
        }
    }
}

fn ring(frame: &mut canvas::Frame, pt: Point, r: f32, ink: Color, width: f32) {
    frame.stroke(
        &canvas::Path::circle(pt, r),
        canvas::Stroke::default().with_color(ink).with_width(width),
    );
}

fn marker(
    frame: &mut canvas::Frame,
    pt: Point,
    pin: &GuidePin,
    opts: GuideOptions,
    expanded: bool,
) {
    use GuideLayer::*;
    let (layer, ink, symbol) = match pin.kind {
        PinKind::Goal if pin.hull.is_empty() => (Goals, LEAF, "+"),
        PinKind::Spawn if pin.hull.is_empty() => (Spawns, Color::from_rgb8(255, 149, 109), ""),
        PinKind::HandIn => (HandIns, GOLD, "?"),
        PinKind::Available => (Available, GOLD, "!"),
        PinKind::Service => (Services, GOLD, "◆"),
        PinKind::Travel => (Travel, AQUA, "➤"),
        PinKind::Upcoming => (Upcoming, Color::WHITE, "•"),
        _ => return,
    };
    if !opts.shows(layer) {
        return;
    }
    let r = if expanded { 9. } else { 7. };
    frame.fill(&canvas::Path::circle(pt, r + 1.), INK);
    ring(frame, pt, r, ink, 1.2);
    if pin.kind == PinKind::Service {
        let diamond = canvas::Path::new(|path| {
            for (i, (x, y)) in [(0., -0.65), (0.55, 0.), (0., 0.65), (-0.55, 0.)]
                .into_iter()
                .enumerate()
            {
                let p = pt + Vector::new(x * r, y * r);
                if i == 0 {
                    path.move_to(p)
                } else {
                    path.line_to(p)
                }
            }
            path.close();
        });
        frame.fill(&diamond, ink);
    } else if symbol.is_empty() {
        ring(frame, pt, r * 0.56, ink, 1.);
        frame.fill(&canvas::Path::circle(pt, 1.5), ink);
    } else {
        let content = pin.number.map_or_else(|| symbol.into(), |n| n.to_string());
        frame.fill_text(canvas::Text {
            content,
            position: pt,
            size: (r + 3.).into(),
            color: ink,
            horizontal_alignment: iced::alignment::Horizontal::Center,
            vertical_alignment: iced::alignment::Vertical::Center,
            ..Default::default()
        });
    }
}

// Preserve bearing while clamping an off-map target to the inset rectangle.
fn edge(p: Point, size: Size, inset: f32, header: f32) -> Option<Point> {
    if !p.x.is_finite() || !p.y.is_finite() || size.width <= 2. * inset || size.height <= 2. * inset
    {
        return None;
    }
    let center = Point::new(size.width / 2., size.height / 2.);
    let v = p - center;
    let vertical = if v.y < 0. {
        (center.y - inset - header).max((center.y - inset) * 0.5)
    } else {
        center.y - inset
    };
    let scale = (v.x.abs() / (center.x - inset))
        .max(v.y.abs() / vertical)
        .max(1.);
    Some(center + v * (1. / scale))
}

// Parametric clipping bounds both the stroke and breadcrumb work for long travel legs.
fn clip(a: Point, b: Point, size: Size) -> Option<(f32, f32)> {
    let (mut enter, mut exit) = (0f32, 1f32);
    for (v, d, limit) in [(a.x, b.x - a.x, size.width), (a.y, b.y - a.y, size.height)] {
        if d == 0. {
            if !(0.0..=limit).contains(&v) {
                return None;
            }
            continue;
        }
        let (u, w) = (-v / d, (limit - v) / d);
        enter = enter.max(u.min(w));
        exit = exit.min(u.max(w));
    }
    (enter <= exit).then_some((enter, exit))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn northbound_guide_keeps_its_bearing_below_the_home_header() {
        let size = Size::new(760., 396.);
        let pin = edge(Point::new(180., -202.), size, 25., 67.).unwrap();
        assert!(pin.distance(Point::new(327., 92.)) < 0.001);
        let local = Point::new(390., 145.);
        assert_eq!(edge(local, size, 25., 67.), Some(local));
    }

    #[test]
    fn edge_preserves_bearing_and_legs_are_clipped_to_visible_bounds() {
        let size = Size::new(240., 120.);
        let p = Point::new;
        assert_eq!(edge(p(320., 160.), size, 10., 0.), Some(p(220., 110.)));
        assert_eq!(edge(p(62., 88.), size, 10., 0.), Some(p(62., 88.)));
        assert_eq!(clip(p(-120., 60.), p(360., 60.), size), Some((0.25, 0.75)));
        assert_eq!(clip(p(270., 20.), p(270., 75.), size), None);
        assert_eq!(clip(p(200., 160.), p(200., -40.), size), Some((0.2, 0.8)));
    }
}

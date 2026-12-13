use super::*;
use crate::world::{ActiveRoute, Docs, GuidePin, GuidePins, NavPath, PinKind};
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
        (Self::Services, "Service markers"),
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
    active: Option<Arc<ActiveRoute>>,
    confirmed: bool,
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
        if !options.enabled || docs.corpse_run() {
            return;
        }
        self.guide.confirmed = ps.has_active_route_feed();
        self.guide.active = ps.active_route().cloned();
        self.guide.pins.clone_from(&ps.pins);
        if let Some(route) = &self.guide.active {
            let point = route.immediate();
            self.guide.coords = Some((point.map, point.x, point.y));
            self.guide.title.clone_from(&point.title);
            if route.trip() || route.next.is_some() {
                let fallback = if route.next.is_some() {
                    "Next travel stop"
                } else {
                    "Destination"
                };
                self.guide.label = Some(
                    point
                        .title
                        .clone()
                        .unwrap_or_else(|| crate::localization::tr(fallback).into()),
                );
                return;
            }
        }
        let Some(g) = ps
            .guide
            .as_ref()
            .filter(|g| g.have && !g.none && !g.complete && g.companion != Some(false))
        else {
            return;
        };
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
        self.guide.title = self.guide.title.take().or_else(|| {
            step.and_then(|s| s.quest_title.clone())
                .or_else(|| detail?.title.clone())
        });
        self.guide.objective = step.and_then(|s| s.action.clone());
        if self.guide.confirmed || g.waiting {
            return;
        }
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

    fn guide_path(&self) -> Option<&NavPath> {
        if self.guide.confirmed {
            self.guide.active.as_ref()?.path.as_ref()
        } else {
            self.guide_pins()?.path.as_ref()
        }
    }

    pub(crate) fn guide_animating(&self) -> bool {
        self.guide_options.shows(GuideLayer::Route) && self.guide_path().is_some()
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
        if let Some(route) = &self.guide.active
            && let Some((c, x, y)) = route.immediate().world
        {
            return projection.world_marker(c, x, y);
        }
        if !self.guide.confirmed
            && let Some(pin) = self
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
        bounds: GuideBounds,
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
        let trip = self.guide.active.as_ref().is_some_and(|route| route.trip());
        if let Some(pins) = self.guide_pins().filter(|_| !trip) {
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
        }
        if opts.shows(Route)
            && let Some(path) = self.guide_path()
        {
            static START: LazyLock<Instant> = LazyLock::new(Instant::now);
            let t = START.elapsed().as_secs_f32();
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
                    if let Some((first, last)) = clip(a, b, Rectangle::with_size(size)) {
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
        if let Some(pins) = self.guide_pins() {
            for pin in pins.markers.iter().rev() {
                if trip && pin.kind != PinKind::Service {
                    continue;
                }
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
        if let Some(target) = self
            .target(projection)
            .map(pixel)
            .and_then(|pt| edge(pt, size, r + 4., bounds))
        {
            let pt = match target {
                Target::Visible(pt) => pt,
                Target::Clipped { point, direction } => {
                    arrow(layer, point, direction, r);
                    return;
                }
            };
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
            let glyph = match self.guide.active.as_ref() {
                Some(route) if route.next.is_some() => "›",
                Some(route) if route.trip() => "◆",
                _ => "?",
            };
            layer.fill_text(label(glyph.into(), pt, 1.55 * r));
            if let Some(name) = self.guide.title.as_deref().or_else(|| self.guide_label())
                && size.width > 160.
                && size.height - bounds.header - bounds.footer > 124.
            {
                let font = (r * 0.99).max(14.);
                let limit = ((size.width - 24.) / (0.6 * font)).min(26.) as usize;
                let mut caption: String = name.chars().take(limit).collect();
                if name.chars().count() > limit {
                    caption.push('…');
                }
                let w = (caption.chars().count() as f32 * font * 0.54 + 22.).min(size.width - 12.);
                let h = font * 1.78;
                let Some(start) =
                    bounds.caption_origin(size, pt, r, pixel(projection.player()), Size::new(w, h))
                else {
                    return;
                };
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

impl GuideBounds {
    fn caption_origin(
        self,
        map: Size,
        pin: Point,
        radius: f32,
        player: Point,
        caption: Size,
    ) -> Option<Point> {
        let Size { width, height } = caption;
        let gap = radius + 8.;
        let x = (pin.x - width / 2.).clamp(6., map.width - width - 6.);
        let y = pin.y - height / 2.;
        let player = Rectangle::new(player, Size::ZERO).expand(17.);
        [
            Point::new(x, pin.y - gap - height),
            Point::new(x, pin.y + gap),
            Point::new(pin.x + gap, y),
            Point::new(pin.x - gap - width, y),
        ]
        .into_iter()
        .find(|p| {
            let plaque = Rectangle::new(*p, caption);
            p.x >= 6.
                && p.x + width <= map.width - 6.
                && p.y >= self.header + 2.
                && p.y + height <= map.height - self.footer - 4.
                && !plaque.intersects(&player)
                && !plaque.intersects(&self.controls)
        })
    }
}

fn arrow(frame: &mut canvas::Frame, point: Point, direction: Vector, r: f32) {
    let forward = direction * r;
    let side = Vector::new(-forward.y, forward.x);
    let tip = point + forward;
    let shoulder = point - forward * 0.17;
    let tail = point - forward * 0.88;
    let arrow = canvas::Path::new(|path| {
        path.move_to(tip);
        path.line_to(shoulder + side * 0.94);
        path.line_to(shoulder + side * 0.36);
        path.line_to(tail + side * 0.36);
        path.line_to(tail - side * 0.36);
        path.line_to(shoulder - side * 0.36);
        path.line_to(shoulder - side * 0.94);
        path.close();
    });
    frame.stroke(
        &arrow,
        canvas::Stroke::default()
            .with_color(INK)
            .with_line_join(canvas::LineJoin::Round)
            .with_width(6.),
    );
    frame.fill(&arrow, Color::from_rgb8(255, 185, 45));
    let highlight = canvas::Path::new(|path| {
        path.move_to(tip);
        path.line_to(tail);
        path.line_to(tail - side * 0.36);
        path.line_to(shoulder - side * 0.36);
        path.line_to(shoulder - side * 0.94);
        path.close();
    });
    frame.fill(&highlight, Color::from_rgb8(255, 228, 126));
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

#[derive(Debug, PartialEq)]
enum Target {
    Visible(Point),
    Clipped { point: Point, direction: Vector },
}

fn edge(p: Point, size: Size, inset: f32, bounds: GuideBounds) -> Option<Target> {
    let viewport = Rectangle::with_size(size);
    let visible = viewport
        .shrink(iced::padding::top(bounds.header).bottom(bounds.footer))
        .shrink(inset);
    if !p.x.is_finite() || !p.y.is_finite() || visible.width <= 0. || visible.height <= 0. {
        return None;
    }
    let center = viewport.center();
    let v = p - center;
    let (enter, mut fraction) = clip(center, p, visible)?;
    let controls = bounds.controls.expand(inset);
    if controls.contains(center + v * fraction) {
        fraction = clip(center, p, controls)?.0;
        if fraction <= enter {
            return None;
        }
    }
    if fraction == 1. {
        return Some(Target::Visible(p));
    }
    Some(Target::Clipped {
        point: center + v * fraction,
        direction: v * v.x.hypot(v.y).recip(),
    })
}

fn clip(a: Point, b: Point, bounds: Rectangle) -> Option<(f32, f32)> {
    let (mut enter, mut exit) = (0f32, 1f32);
    for (v, d, limit) in [
        (a.x - bounds.x, b.x - a.x, bounds.width),
        (a.y - bounds.y, b.y - a.y, bounds.height),
    ] {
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
    fn only_a_shown_route_needs_frames() {
        use serde_json::json;
        use std::io::Write;

        let mut log = tempfile::NamedTempFile::new().unwrap();
        let mut replay = crate::world::WorldLog::new(log.path().into());
        let mut view = TerrainView::new(1.);
        view.place = json!({"mapID":47});
        let mut pins = json!({"type":"pgpins","m":47,"gs":600,"i":2,
            "pins":[{"k":"target","c":0,"x":10,"y":20}]});
        for (i, doc) in [
            json!({"type":"full","map":view.place}),
            json!({"type":"pguide","have":true,"gs":600,"s":2,"n":4}),
            pins.clone(),
        ]
        .into_iter()
        .enumerate()
        {
            writeln!(log, "[N][Lua] WCB1|{}|1/1|{}", i + 1, doc).unwrap();
        }
        assert!(replay.poll());
        let mut options = GuideOptions::default();
        view.sync_guide(options, &replay.world.docs);
        assert!(!view.guide_animating());

        pins["legs"] = json!([{"c":0,"p":[0,0,10,20]}]);
        writeln!(log, "[N][Lua] WCB1|4|1/1|{pins}").unwrap();
        assert!(replay.poll());
        view.sync_guide(options, &replay.world.docs);
        assert!(view.guide_animating());
        options.set(GuideLayer::Route, false);
        view.sync_guide(options, &replay.world.docs);
        assert!(!view.guide_animating());
    }

    #[test]
    fn a_confirmed_trip_shows_its_next_stop_even_without_a_guide() {
        use serde_json::json;
        use std::io::Write;

        let mut log = tempfile::NamedTempFile::new().unwrap();
        let mut replay = crate::world::WorldLog::new(log.path().into());
        let mut view = TerrainView::new(1.);
        view.place = json!({"mapID":47});
        for (i, doc) in [
            json!({"type":"full","map":view.place}),
            json!({"type":"pguide","have":true,"none":true}),
            json!({"type":"pgactive","trip":1,
                "dest":{"m":47,"x":0.63,"y":0.36,"t":"Vendor Rissa"},
                "next":{"m":47,"x":0.52,"y":0.49,"t":"Flight master"},
                "legs":[{"c":0,"p":[0,0,10,20]}]}),
        ]
        .into_iter()
        .enumerate()
        {
            writeln!(log, "[N][Lua] WCB1|{}|1/1|{}", i + 1, doc).unwrap();
        }
        assert!(replay.poll());
        let mut options = GuideOptions::default();
        view.sync_guide(options, &replay.world.docs);
        assert_eq!(view.guide_label(), Some("Flight master"));
        assert_eq!(view.guide_coords(), "52.0, 49.0");
        assert!(view.guide_animating());
        assert_eq!(
            replay
                .world
                .docs
                .polestar
                .active_route()
                .unwrap()
                .destination
                .title
                .as_deref(),
            Some("Vendor Rissa")
        );
        options.enabled = false;
        view.sync_guide(options, &replay.world.docs);
        assert!(view.guide_label().is_none() && !view.guide_animating());
        assert!(view.guide_coords().is_empty());

        writeln!(
            log,
            r#"[N][Lua] WCB1|4|1/1|{{"type":"pgactive","none":true}}"#
        )
        .unwrap();
        assert!(replay.poll());
        options.enabled = true;
        view.sync_guide(options, &replay.world.docs);
        assert!(view.guide_label().is_none() && !view.guide_animating());
        assert!(view.guide_coords().is_empty());
    }

    #[test]
    fn northbound_guide_keeps_its_bearing_below_the_home_header() {
        let size = Size::new(760., 396.);
        let bounds = GuideBounds {
            header: 67.,
            ..Default::default()
        };
        let Some(Target::Clipped { point, direction }) =
            edge(Point::new(180., -202.), size, 25., bounds)
        else {
            panic!("expected an arrow below the header");
        };
        assert!(point.distance(Point::new(327., 92.)) < 0.001);
        assert!((point + direction * 5f32.sqrt()).distance(Point::new(326., 90.)) < 0.001);
        for p in [
            Point::new(380., 198.),
            Point::new(390., 145.),
            Point::new(327., 92.),
        ] {
            assert_eq!(edge(p, size, 25., bounds), Some(Target::Visible(p)));
        }
    }

    #[test]
    fn corner_arrow_points_along_the_target_bearing_and_stops_before_controls() {
        let size = Size::new(760., 396.);
        let bounds = GuideBounds {
            controls: Rectangle::new(Point::new(720., 290.), Size::new(40., 106.)),
            ..Default::default()
        };
        let Some(Target::Clipped { point, direction }) =
            edge(Point::new(1180., 598.), size, 25., bounds)
        else {
            panic!("expected an arrow beside the zoom controls");
        };
        assert!(point.distance(Point::new(695., 355.5)) < 0.001);
        assert!((point + direction * 5f32.sqrt()).distance(Point::new(697., 356.5)) < 0.001);
        let local = Point::new(735., 198.);
        assert_eq!(edge(local, size, 25., bounds), Some(Target::Visible(local)));
    }

    #[test]
    fn nearby_caption_fits_beside_the_pin_when_the_header_and_player_block_it() {
        let bounds = GuideBounds {
            header: 67.,
            ..Default::default()
        };
        let player = Point::new(356., 150.);
        let pin = Point::new(433., 102.);
        let caption = Size::new(157., 32.);
        let start = bounds
            .caption_origin(Size::new(712., 300.), pin, 19., player, caption)
            .unwrap();
        assert_eq!(start, Point::new(460., 86.));
    }

    #[test]
    fn compact_map_never_places_an_arrow_in_the_header() {
        let bounds = GuideBounds {
            header: 67.,
            ..Default::default()
        };
        let north = Point::new(380., -10.);
        assert_eq!(
            edge(north, Size::new(760., 260.), 20., bounds),
            Some(Target::Clipped {
                point: Point::new(380., 87.),
                direction: Vector::new(0., -1.)
            })
        );
        assert_eq!(edge(north, Size::new(760., 105.), 20., bounds), None);
    }

    #[test]
    fn southbound_arrow_clears_expanded_guide_summary() {
        let bounds = GuideBounds {
            footer: 82.,
            ..Default::default()
        };
        assert_eq!(
            edge(Point::new(380., 1200.), Size::new(760., 600.), 19., bounds),
            Some(Target::Clipped {
                point: Point::new(380., 499.),
                direction: Vector::new(0., 1.),
            })
        );
    }

    #[test]
    fn legs_are_clipped_to_visible_bounds() {
        let bounds = Rectangle::with_size(Size::new(240., 120.));
        let p = Point::new;
        assert_eq!(
            clip(p(-120., 60.), p(360., 60.), bounds),
            Some((0.25, 0.75))
        );
        assert_eq!(clip(p(270., 20.), p(270., 75.), bounds), None);
        assert_eq!(clip(p(200., 160.), p(200., -40.), bounds), Some((0.2, 0.8)));
    }
}

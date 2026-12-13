use std::cell::Cell;
use std::time::{Duration, Instant};

use iced::widget::{Space, Stack, button, canvas, column, container, image, text};
use iced::{
    Color, ContentFit, Element, Font, Length::Fill, Point, Rectangle, Renderer, Size, Theme, Vector,
};
use iced::{mouse, touch};
use serde_json::Value;

use crate::localization::tr;
use crate::skin;
use crate::terrain::{
    MapFrame, MapProjection, MapRequest, MapView, MinimapLayout, MinimapZoom, TerrainWorker,
    map_dimensions,
};

mod guide;
pub(crate) use guide::GuideLayer;

const GRID_YARDS: f64 = 50.0;
const MINIMAP_BUTTON: f32 = 52.;
const MINIMAP_PADDING: f32 = 8.;
const EXPAND_BOTTOM: f32 = 126.;
const MINIMAP_ZOOM_DURATION: Duration = Duration::from_millis(180);

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub(crate) struct GuideOptions {
    pub enabled: bool,
    pub inline: bool,
    hidden: u16,
}

impl Default for GuideOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            inline: true,
            hidden: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Message {
    ExpandGuide,
    ZoomIn,
    ZoomOut,
    Center,
    Pan(f64, f64),
    QuestMarker(u64),
}

struct Viewport {
    zoom: f64,
    offset: (f64, f64),
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            offset: (0.0, 0.0),
        }
    }
}

impl Viewport {
    fn project(&self, x: f64, y: f64) -> (f64, f64) {
        let (offset_x, offset_y) = self.offset;
        (
            (x - 0.5) * self.zoom + 0.5 + offset_x,
            (y - 0.5) * self.zoom + 0.5 + offset_y,
        )
    }

    fn pan(&mut self, x: f64, y: f64) {
        let margin = (self.zoom - 1.0) / 2.0;
        self.offset = (x.clamp(-margin, margin), y.clamp(-margin, margin));
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Navigation<'a> {
    Journal,
    Room {
        docs: &'a crate::world::Docs,
        quest_id: Option<u64>,
        expanded: bool,
        target: Option<(f64, f64)>,
    },
}

pub(crate) struct MinimapOverlay {
    pub header: f32,
    pub shade: iced::Background,
    pub bottom: f32,
}

struct MapCanvas<'a> {
    view: &'a TerrainView,
    navigation: Option<Navigation<'a>>,
    frame: Option<&'a MapFrame>,
    minimap: MinimapLayout,
    scale: f32,
    record_size: bool,
}

struct MinimapRaster<'a> {
    frame: &'a MapFrame,
    minimap: MinimapLayout,
}

#[derive(Clone, Copy)]
struct MinimapScale {
    zoom: MinimapZoom,
    target: f64,
    transition: Option<ZoomTransition>,
}

#[derive(Clone, Copy)]
struct ZoomTransition {
    from: f64,
    start: Instant,
}

impl MinimapScale {
    fn range(self, now: Instant) -> f64 {
        let Some(transition) = self.transition else {
            return self.target;
        };
        let progress = now
            .saturating_duration_since(transition.start)
            .as_secs_f64()
            / MINIMAP_ZOOM_DURATION.as_secs_f64();
        if progress >= 1.0 {
            return self.target;
        }
        let eased = progress * progress * (3.0 - 2.0 * progress);
        transition.from + (self.target - transition.from) * eased
    }
}

pub(crate) struct TerrainView {
    guide_options: GuideOptions,
    guide: guide::GuideOverlay,
    mode: Option<MapView>,
    place: Value,
    current: Option<MapFrame>,
    wider_minimap_frame: Option<MapFrame>,
    viewport: Viewport,
    canvas_size: Cell<Size>,
    minimap: Option<MinimapScale>,
    pixel_scale: f32,
}

impl TerrainView {
    pub(crate) fn new(pixel_scale: f32) -> Self {
        Self {
            guide_options: GuideOptions::default(),
            guide: guide::GuideOverlay::default(),
            mode: None,
            place: Value::Null,
            current: None,
            wider_minimap_frame: None,
            viewport: Viewport::default(),
            canvas_size: Cell::default(),
            minimap: None,
            pixel_scale,
        }
    }

    pub(crate) fn refresh(&mut self, worker: Option<&TerrainWorker>, view: MapView, place: &Value) {
        self.refresh_view(worker, view, place, None, Instant::now());
    }

    pub(crate) fn refresh_minimap(
        &mut self,
        worker: Option<&TerrainWorker>,
        place: &Value,
        zoom: MinimapZoom,
    ) {
        self.refresh_view(
            worker,
            MapView::Dashboard,
            place,
            Some(zoom),
            Instant::now(),
        );
    }

    pub(crate) fn minimap_animating(&self) -> bool {
        self.minimap
            .and_then(|scale| scale.transition)
            .is_some_and(|transition| transition.start.elapsed() < MINIMAP_ZOOM_DURATION)
    }

    pub(crate) fn set_pixel_scale(&mut self, scale: f32) {
        self.pixel_scale = scale;
    }

    fn record_canvas_size(&self, size: Size, record_size: bool) {
        if record_size {
            self.canvas_size.set(size);
        }
    }

    fn refresh_view(
        &mut self,
        worker: Option<&TerrainWorker>,
        view: MapView,
        place: &Value,
        minimap_zoom: Option<MinimapZoom>,
        now: Instant,
    ) {
        let map_changed = self.mode != Some(view)
            || ["mapID", "cont", "indoors", "rect"]
                .iter()
                .any(|&key| self.place[key] != place[key]);
        if self.mode != Some(view)
            && let (Some(worker), Some(previous)) = (worker, self.mode)
        {
            worker.request_frame(previous, None);
        }
        if view == MapView::Room
            && (self.place["mapID"] != place["mapID"] || self.place["indoors"] != place["indoors"])
        {
            self.viewport = Viewport::default();
        }
        self.mode = Some(view);
        if self.place != *place {
            self.place.clone_from(place);
        }
        let previous_minimap = self.minimap;
        self.minimap = minimap_zoom.and_then(|zoom| {
            let projection = MapRequest::minimap(place, 2, 2, zoom)
                .and_then(|request| request.projection().ok().flatten());
            let target = projection.map_or(f64::from(zoom.yards()), MapProjection::width);
            if projection.is_none() && self.position().is_none() {
                return None;
            }
            let previous = previous_minimap.filter(|_| !map_changed);
            if let Some(scale) = previous
                && scale.zoom == zoom
                && scale.target == target
            {
                return Some(scale);
            }
            let from = previous.map_or(target, |scale| scale.range(now));
            Some(MinimapScale {
                zoom,
                target,
                transition: (from != target).then_some(ZoomTransition { from, start: now }),
            })
        });

        let request = self.request(self.canvas_size.get());
        if map_changed || request.is_none() || worker.is_none() {
            self.current = None;
            self.wider_minimap_frame = None;
            if let Some(worker) = worker {
                worker.request_frame(view, None);
            }
        }
        let Some(worker) = worker else { return };
        let mut previous = None;
        if let Some(result) = worker.take_frame(view) {
            let frame = result
                .ok()
                .flatten()
                .filter(|frame| request.is_some_and(|request| request.map_id() == frame.map_id));
            let zoom_changed = previous_minimap.map(|scale| scale.zoom) != minimap_zoom;
            if frame.is_some() || !zoom_changed {
                previous = std::mem::replace(&mut self.current, frame);
            }
        }
        self.retain_wider_minimap_frame(previous, now);
        worker.request_frame(view, request);
    }

    fn retain_wider_minimap_frame(&mut self, previous: Option<MapFrame>, now: Instant) {
        let wider = self.wider_minimap_frame.take();
        if let (Some(scale), Some(frame)) = (self.minimap, &self.current) {
            let width = frame.projection.width();
            if scale.range(now).max(scale.target) > width {
                self.wider_minimap_frame = previous
                    .into_iter()
                    .chain(wider)
                    .filter(|other| {
                        other.interior == frame.interior && other.projection.width() > width
                    })
                    .max_by(|a, b| a.projection.width().total_cmp(&b.projection.width()));
            }
        }
    }

    fn frame(&self, range: f64) -> Option<&MapFrame> {
        let frame = self.current.as_ref()?;
        if frame.projection.width() < range {
            self.wider_minimap_frame.as_ref().or(Some(frame))
        } else {
            Some(frame)
        }
    }

    fn request(&self, size: Size) -> Option<MapRequest> {
        let size = size * self.pixel_scale;
        if self.mode == Some(MapView::Dashboard) {
            MapRequest::minimap(
                &self.place,
                size.width.round() as i32,
                size.height.round() as i32,
                self.minimap?.zoom,
            )
        } else {
            MapRequest::room(
                &self.place,
                size.width as i32,
                size.height as i32,
                self.viewport.zoom,
                self.viewport.offset,
            )
        }
    }

    fn position(&self) -> Option<(f64, f64)> {
        if self.place["ok"].as_bool() == Some(false) {
            return None;
        }
        point(&self.place)
    }

    fn has_position(&self) -> bool {
        self.position().is_some()
            || self
                .request(Size::new(2.0, 2.0))
                .and_then(|request| request.projection().ok().flatten())
                .is_some()
    }

    pub(crate) fn view(&self, scale: f32, overlay: Option<MinimapOverlay>) -> Element<'_, Message> {
        self.render(scale, None, overlay, true)
    }

    pub(crate) fn dashboard_view(
        &self,
        scale: f32,
        overlay: Option<MinimapOverlay>,
        record_size: bool,
    ) -> Element<'_, Message> {
        self.render(scale, None, overlay, record_size)
    }

    pub(crate) fn room_view<'a>(&'a self, navigation: Navigation<'a>) -> Element<'a, Message> {
        self.render(1.0, Some(navigation), None, true)
    }

    fn render<'a>(
        &'a self,
        scale: f32,
        navigation: Option<Navigation<'a>>,
        overlay: Option<MinimapOverlay>,
        record_size: bool,
    ) -> Element<'a, Message> {
        let room = self.mode == Some(MapView::Room);
        let guide_map = matches!(navigation, Some(Navigation::Room { expanded: true, .. }));
        let has_position = self.has_position();
        if room && !has_position {
            return container(text(tr("Waiting for map data")))
                .center_x(Fill)
                .center_y(Fill)
                .into();
        }

        let range = self
            .minimap
            .map_or(f64::from(MinimapZoom::OUTDOORS.yards()), |scale| {
                scale.range(Instant::now())
            });
        let minimap = MinimapLayout {
            header: overlay.as_ref().map_or(0., |o| o.header),
            range,
            bottom: overlay.as_ref().map_or(0., |o| o.bottom),
        };
        let frame = self.frame(range);
        let image: Element<'_, Message> = match frame.filter(|_| room) {
            Some(frame) => image(frame.image.handle())
                .width(Fill)
                .height(Fill)
                .content_fit(ContentFit::Fill)
                .into(),
            None => Space::new(Fill, Fill).into(),
        };
        let background = container(image).style(move |_| {
            if room {
                container::Style::default().background(Color::from_rgb(0.087, 0.080, 0.061))
            } else {
                container::Style::default()
            }
        });
        let mut map = Stack::new().push(background);
        // Iced draws a canvas's images over its paths, so the raster has its own layer.
        if !room && let Some(frame) = frame {
            map = map.push(
                canvas(MinimapRaster { frame, minimap })
                    .width(Fill)
                    .height(Fill),
            );
        }
        let terrain = map.push_maybe(overlay.map(|overlay| {
            container(Space::new(Fill, Fill)).style(move |_| container::background(overlay.shade))
        }));
        let mut map = Stack::new()
            .push(Space::new(Fill, Fill))
            .push(
                canvas(MapCanvas {
                    view: self,
                    navigation,
                    frame,
                    minimap,
                    scale,
                    record_size,
                })
                .width(Fill)
                .height(Fill),
            )
            .width(Fill)
            .height(Fill);
        if has_position {
            let (can_zoom_in, can_zoom_out) = self.minimap.map_or(
                (self.viewport.zoom < 4.0, self.viewport.zoom > 1.0),
                |scale| (scale.zoom.step(-1).is_some(), scale.zoom.step(1).is_some()),
            );
            let zoom_in = can_zoom_in.then_some(Message::ZoomIn);
            let zoom_out = can_zoom_out.then_some(Message::ZoomOut);
            map = if guide_map {
                let control = |label, event| {
                    button(
                        text(label)
                            .size(19)
                            .shaping(text::Shaping::Advanced)
                            .center()
                            .width(Fill),
                    )
                    .width(42)
                    .height(38)
                    .on_press_maybe(event)
                    .style(|_, status| button::Style {
                        background: Some(Color::from_rgba(0.04, 0.06, 0.06, 0.92).into()),
                        border: iced::Border::default()
                            .rounded(5)
                            .width(1)
                            .color(Color::from_rgb8(149, 121, 79)),
                        text_color: if status == button::Status::Disabled {
                            Color::from_rgb8(130, 117, 87)
                        } else {
                            Color::from_rgb8(249, 220, 152)
                        },
                        ..Default::default()
                    })
                };
                map.push(
                    container(
                        column![
                            control("+", zoom_in),
                            control("−", zoom_out),
                            control(
                                "◎",
                                (self.viewport.offset != (0., 0.)).then_some(Message::Center)
                            )
                        ]
                        .spacing(7),
                    )
                    .align_bottom(Fill)
                    .padding(iced::Padding::default().left(12).bottom(87)),
                )
            } else if room {
                let center = button(tr("Center")).on_press_maybe(
                    (self.viewport.offset != (0.0, 0.0)).then_some(Message::Center),
                );
                map.push(
                    container(
                        column![
                            button("+").on_press_maybe(zoom_in),
                            button("−").on_press_maybe(zoom_out),
                            center,
                        ]
                        .spacing(8),
                    )
                    .align_right(Fill)
                    .center_y(Fill)
                    .padding(12),
                )
            } else {
                let controls = column![
                    minimap_zoom_button("+", zoom_in, scale),
                    minimap_zoom_button("−", zoom_out, scale),
                ]
                .spacing(6.0 * scale);
                map.push(
                    container(controls)
                        .align_right(Fill)
                        .align_bottom(Fill)
                        .padding(MINIMAP_PADDING * scale),
                )
            };
        }
        if !room
            && let Some(label) = self.guide_label()
            && has_position
        {
            let expand = crate::companion::focus::button(
                button(
                    text("⤢")
                        .size(21. * scale)
                        .shaping(text::Shaping::Advanced)
                        .color(Color::WHITE),
                )
                .style(|_, _| button::Style {
                    background: Some(Color::from_rgba(0.03, 0.06, 0.07, 0.9).into()),
                    border: iced::Border::default()
                        .rounded(5)
                        .width(1)
                        .color(Color::from_rgb8(189, 160, 107)),
                    ..Default::default()
                }),
                Message::ExpandGuide,
            );
            let info = format!(
                "{label}  ·  {}  {}",
                self.guide_coords(),
                self.guide_distance().unwrap_or_default()
            );
            let control = iced::widget::tooltip(
                expand,
                text(info).size(14),
                iced::widget::tooltip::Position::Left,
            )
            .style(|_| {
                container::Style::default()
                    .color(Color::WHITE)
                    .background(Color::from_rgba8(13, 12, 13, 0.91))
            });
            map = map.push(
                container(control)
                    .align_right(Fill)
                    .align_bottom(Fill)
                    .padding(
                        iced::Padding::default()
                            .bottom(EXPAND_BOTTOM * scale)
                            .right(10. * scale),
                    ),
            );
        }
        let foreground = column![map]
            .push_maybe(
                frame
                    .is_none()
                    .then(|| text(tr("Terrain unavailable")).size(12)),
            )
            .spacing(4);
        terrain
            .push(container(foreground).padding(iced::padding::bottom(minimap.bottom)))
            .into()
    }

    pub(crate) fn update(&mut self, message: Message) {
        if self.mode != Some(MapView::Room) || !self.has_position() {
            return;
        }
        match message {
            Message::ZoomIn | Message::ZoomOut => {
                let scale = if matches!(message, Message::ZoomIn) {
                    2.0
                } else {
                    0.5
                };
                let next = (self.viewport.zoom * scale).clamp(1.0, 4.0);
                let ratio = next / self.viewport.zoom;
                let (x, y) = self.viewport.offset;
                self.viewport.zoom = next;
                self.viewport.pan(x * ratio, y * ratio);
            }
            Message::Center => self.viewport.offset = (0.0, 0.0),
            Message::Pan(x, y) => self.viewport.pan(x, y),
            Message::QuestMarker(_) | Message::ExpandGuide => {}
        }
    }
}

fn minimap_zoom_button(
    label: &'static str,
    press: Option<Message>,
    scale: f32,
) -> button::Button<'static, Message> {
    let size = MINIMAP_BUTTON * scale;
    button(
        text(label)
            .font(Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            })
            .size(30.0 * scale)
            .width(Fill)
            .height(Fill)
            .center(),
    )
    .width(size)
    .height(size)
    .padding(0)
    .on_press_maybe(press)
    .style(move |theme, status| {
        let mut style = skin::button_style(theme, skin::Button::Bronze, status);
        style.border.radius = (size / 2.0).into();
        style.border.width = 2.0 * scale;
        if status == button::Status::Disabled {
            style.border.color = skin::colors(theme).edge_dim;
        }
        style
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Contact {
    Mouse,
    Touch(touch::Finger),
}

pub(crate) struct Drag {
    contact: Contact,
    start: Point,
    marker: Option<u64>,
    offset: (f64, f64),
}

#[derive(Clone, Copy, Default)]
struct GuideBounds {
    header: f32,
    footer: f32,
    controls: Rectangle,
}

impl MapCanvas<'_> {
    fn guide_bounds(&self, size: Size) -> GuideBounds {
        match self.navigation {
            Some(Navigation::Room { expanded: true, .. }) => GuideBounds {
                header: 53.,
                footer: 82.,
                controls: Rectangle::new(Point::new(0., size.height - 215.), Size::new(54., 128.)),
            },
            Some(_) => GuideBounds {
                controls: Rectangle::new(
                    Point::new(size.width - 88., size.height / 2. - 56.),
                    Size::new(88., 112.),
                ),
                ..Default::default()
            },
            None => {
                let controls = Size::new(
                    MINIMAP_BUTTON + 2. * MINIMAP_PADDING,
                    EXPAND_BOTTOM + MINIMAP_BUTTON,
                ) * self.scale;
                GuideBounds {
                    header: self.minimap.header,
                    controls: Rectangle::new(
                        Point::new(size.width - controls.width, size.height - controls.height),
                        controls,
                    ),
                    ..Default::default()
                }
            }
        }
    }
}

impl canvas::Program<Message> for MapCanvas<'_> {
    type State = Option<Drag>;

    fn update(
        &self,
        drag: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<Message>) {
        use canvas::Event::{Mouse, Touch};
        use canvas::event::Status::{Captured, Ignored};
        use mouse::{Button::Left, Event::*};
        use touch::Event::*;

        if !self.view.has_position() {
            *drag = None;
            return (Ignored, None);
        }
        if drag.is_none()
            && cursor.is_over(bounds)
            && let Mouse(WheelScrolled { delta }) = event
        {
            let y = match delta {
                mouse::ScrollDelta::Lines { y, .. } | mouse::ScrollDelta::Pixels { y, .. } => y,
            };
            if y > 0.0 {
                return (Captured, Some(Message::ZoomIn));
            }
            if y < 0.0 {
                return (Captured, Some(Message::ZoomOut));
            }
        }
        if self.navigation.is_none() {
            *drag = None;
            return (Ignored, None);
        }

        let press = match event {
            Mouse(ButtonPressed(Left)) => cursor.position_over(bounds).map(|p| (Contact::Mouse, p)),
            Touch(FingerPressed { id, position }) if bounds.contains(position) => {
                Some((Contact::Touch(id), position))
            }
            _ => None,
        };
        if drag.is_none()
            && let Some((contact, start)) = press
        {
            let marker = if matches!(
                self.navigation,
                Some(Navigation::Room { expanded: true, .. })
            ) {
                None
            } else {
                self.view
                    .quest_at(start - Vector::new(bounds.x, bounds.y), bounds.size())
            };
            if marker.is_none() && self.view.viewport.zoom <= 1.0 {
                return (Ignored, None);
            }
            *drag = Some(Drag {
                contact,
                start,
                marker,
                offset: self.view.viewport.offset,
            });
            return (Captured, None);
        }

        let Some(active) = drag else {
            return (Ignored, None);
        };
        let release = match event {
            Mouse(ButtonReleased(Left) | CursorLeft) => Some(Contact::Mouse),
            Touch(FingerLifted { id, .. } | FingerLost { id, .. }) => Some(Contact::Touch(id)),
            _ => None,
        };
        if release == Some(active.contact) {
            let end = match event {
                Mouse(ButtonReleased(Left)) => cursor.position_over(bounds),
                Touch(FingerLifted { position, .. }) if bounds.contains(position) => Some(position),
                _ => None,
            };
            let message = active
                .marker
                .filter(|_| end.is_some_and(|pt| pt.distance(active.start) < 8.))
                .map(Message::QuestMarker);
            *drag = None;
            return (Captured, message);
        }

        let motion = match event {
            Mouse(CursorMoved { position }) => Some((Contact::Mouse, position)),
            Touch(FingerMoved { id, position }) => Some((Contact::Touch(id), position)),
            _ => None,
        };
        if let Some((contact, position)) = motion
            && contact == active.contact
        {
            if position.distance(active.start) >= 8. {
                active.marker = None;
            }
            if active.marker.is_some() || self.view.viewport.zoom <= 1.0 {
                return (Captured, None);
            }
            let delta = position - active.start;
            let (x, y) = active.offset;
            return (
                Captured,
                Some(Message::Pan(
                    x + f64::from(delta.x / bounds.width.max(1.0)),
                    y + f64::from(delta.y / bounds.height.max(1.0)),
                )),
            );
        }
        (Ignored, None)
    }

    fn draw(
        &self,
        _drag: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        // Canvas events omit window resizes. The next refresh uses the last drawn size.
        self.view
            .record_canvas_size(self.minimap.coverage(bounds.size()), self.record_size);
        // Tiny Skia reads the frame clip in window coordinates even after Canvas
        // translates its paths. Let the surrounding Stack clip to the map.
        let mut layer = canvas::Frame::new(
            renderer,
            Size::new(
                bounds.x.max(0.0) + bounds.width,
                bounds.y.max(0.0) + bounds.height,
            ),
        );
        self.view.draw_overlays(
            &mut layer,
            bounds.size(),
            self.navigation,
            self.frame,
            self.minimap,
            self.guide_bounds(bounds.size()),
        );
        vec![layer.into_geometry()]
    }
}

impl canvas::Program<Message> for MinimapRaster<'_> {
    type State = ();

    fn draw(
        &self,
        _: &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut layer = crate::companion::paint::frame(renderer, bounds);
        let viewport = Size::new(bounds.width, (bounds.height - self.minimap.bottom).max(1.));
        let (_, size) = self.frame.projection.fit_minimap(viewport, self.minimap);
        let position = Point::new(
            (viewport.width - size.width) / 2.0,
            (viewport.height - size.height) / 2.0,
        );
        layer.draw_image(Rectangle::new(position, size), &self.frame.image.handle());
        vec![layer.into_geometry()]
    }
}

impl TerrainView {
    fn projection(&self, size: Size, frame: Option<&MapFrame>) -> Option<MapProjection> {
        frame
            .map(|f| f.projection)
            .or_else(|| self.request(size)?.projection().ok().flatten())
    }

    fn quest_at(&self, tap: Point, size: Size) -> Option<u64> {
        let projection = self.projection(size, self.current.as_ref());
        self.place["quests"]
            .as_array()?
            .iter()
            .take(120)
            .filter_map(|m| {
                let (x, y) = quest_position(m)?;
                let (x, y) = if let Some(projection) = projection {
                    projection.marker(x, y)?
                } else {
                    self.viewport.project(x, y)
                };
                let point = Point::new(size.width * x as f32, size.height * y as f32);
                let distance = point.distance(tap);
                (distance <= 16.).then_some((distance, m["questID"].as_u64()?))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| id)
    }

    fn draw_overlays(
        &self,
        layer: &mut canvas::Frame,
        size: Size,
        navigation: Option<Navigation<'_>>,
        frame: Option<&MapFrame>,
        minimap: MinimapLayout,
        guide_bounds: GuideBounds,
    ) {
        let range = minimap.range;
        let room = self.mode == Some(MapView::Room);
        let center = Point::new(size.width / 2.0, size.height / 2.0);
        let radius = size.width.min(size.height) * 0.35;
        let position = self.position();
        let projection = self.projection(size, frame).map(|projection| {
            if room {
                projection
            } else {
                projection.fit_minimap(size, minimap).0
            }
        });
        let pixel = |(x, y): (f64, f64)| Point::new(size.width * x as f32, size.height * y as f32);
        let player = projection
            .map(|projection| pixel(projection.player()))
            .or_else(|| {
                position.map(|(x, y)| {
                    if room {
                        pixel(self.viewport.project(x, y))
                    } else {
                        center
                    }
                })
            });
        let marker_scale = map_dimensions(&self.place).map_or_else(
            || {
                let scale = f64::from(radius) * 8.0 * 80.0 / range;
                (scale, scale)
            },
            |(width, height)| {
                let pixels_per_yard = f64::from(size.width) / range;
                (width * pixels_per_yard, height * pixels_per_yard)
            },
        );
        let marker_point = |(x, y)| {
            if let Some(projection) = projection {
                return projection.marker(x, y).map(pixel);
            }
            let (px, py) = position?;
            if room {
                return Some(pixel(self.viewport.project(x, y)));
            }
            let dx = ((x - px) * marker_scale.0) as f32;
            let dy = ((y - py) * marker_scale.1) as f32;
            (dx.hypot(dy) <= radius).then_some(center + Vector::new(dx, dy))
        };
        if let Some(projection) = projection {
            let grid_color = if frame.is_some() {
                Color::from_rgba(0.74, 0.81, 0.88, 0.28)
            } else {
                Color::from_rgb(0.22, 0.31, 0.46)
            };
            if frame.is_none_or(|frame| room && frame.interior.is_none()) {
                draw_grid(
                    layer,
                    size,
                    projection.grid_origin(GRID_YARDS),
                    projection.scale(GRID_YARDS),
                    grid_color,
                );
            }
        } else if room {
            let step = self.viewport.zoom / 4.0;
            draw_grid(
                layer,
                size,
                self.viewport.project(0.0, 0.0),
                (step, step),
                Color::from_rgb(0.25, 0.22, 0.15),
            );
        } else {
            let step = 0.25 * f64::from(MinimapZoom::OUTDOORS.yards()) / range;
            draw_grid(
                layer,
                size,
                (0.5, 0.5),
                (step, step),
                Color::from_rgb(0.19, 0.27, 0.51),
            );
        }
        if let Some(nav) = navigation {
            let zone = self.place["mapID"].as_i64();
            let gold = Color::from_rgb(1., 0.8, 0.2);
            let ice = Color::from_rgb(0.35, 0.87, 1.);
            let ring = |layer: &mut canvas::Frame, point, color| {
                layer.stroke(
                    &canvas::Path::circle(point, 10.),
                    canvas::Stroke::default().with_width(2.5).with_color(color),
                );
            };
            let Navigation::Room {
                docs,
                quest_id,
                target,
                ..
            } = nav
            else {
                if let Some(pt) = player {
                    ring(layer, pt, gold);
                    layer.fill(&canvas::Path::circle(pt, 4.), gold);
                }
                return;
            };
            let dead = docs.corpse_run();
            if !dead {
                let book = &docs.questie;
                if let Some(areas) = book.areas.as_ref().filter(|a| a.map == zone) {
                    for area in &areas.areas {
                        if Some(area.quest as u64) == quest_id {
                            for pt in area.points.iter().copied().filter_map(marker_point) {
                                layer.fill(&canvas::Path::circle(pt, 3.), gold.scale_alpha(0.55));
                            }
                        }
                    }
                }
                if let Some(available) = book.available.as_ref().filter(|a| a.map == zone) {
                    for quest in &available.quests {
                        if let Some(pt) = quest.x.zip(quest.y).and_then(marker_point) {
                            layer.fill_text(canvas::Text {
                                content: "!".into(),
                                position: pt + Vector::new(-2., -9.),
                                color: gold,
                                size: 17.0.into(),
                                ..Default::default()
                            });
                        }
                    }
                }
                if let Some(point) = target.and_then(marker_point) {
                    ring(layer, point, gold);
                }
            }
            if let Some(projection) = projection {
                let world = |c, x, y| projection.world_marker(c, x, y).map(pixel);
                if let Some(path) = docs
                    .polestar
                    .path
                    .as_ref()
                    .filter(|p| p.death == dead && (dead || self.guide_options.enabled))
                {
                    for leg in &path.legs {
                        let mut points = leg
                            .points
                            .iter()
                            .filter_map(|&(x, y)| world(leg.continent, x, y));
                        let Some(first) = points.next() else {
                            continue;
                        };
                        let line = canvas::Path::new(|p| {
                            p.move_to(first);
                            for pt in points {
                                p.line_to(pt);
                            }
                        });
                        layer.stroke(
                            &line,
                            canvas::Stroke::default()
                                .with_width(5.)
                                .with_color(Color::BLACK.scale_alpha(0.75)),
                        );
                        layer.stroke(
                            &line,
                            canvas::Stroke::default()
                                .with_width(2.5)
                                .with_color(if dead { Color::WHITE } else { ice }),
                        );
                    }
                }
                if let Some(death) = &docs.death
                    && let (Some(c), Some(x), Some(y)) = (death.continent, death.x, death.y)
                    && let Some(point) = world(c, x, y)
                {
                    ring(layer, point, Color::WHITE);
                }
            }
        }
        for (quest, key) in [(false, "pois"), (true, "quests")] {
            for marker in self.place[key].as_array().into_iter().flatten().take(120) {
                let ready = quest && marker["done"].as_bool() == Some(true);
                let position = if quest {
                    quest_position(marker)
                } else {
                    point(marker)
                };
                let Some(pixel) = position.and_then(marker_point) else {
                    continue;
                };
                if ready || !room && quest {
                    layer.fill_text(canvas::Text {
                        content: if ready { "?" } else { "!" }.into(),
                        position: pixel + Vector::new(-2.0, -7.0),
                        color: Color::from_rgb(1.0, 0.82, 0.0),
                        size: 12.0.into(),
                        ..Default::default()
                    });
                } else {
                    let (radius, color) = match (room, quest) {
                        (true, true) => (5.0, Color::from_rgb(0.98, 0.81, 0.30)),
                        (true, false) => (5.0, Color::from_rgb(0.51, 0.72, 0.98)),
                        (false, _) => (2.5, Color::from_rgb(0.55, 0.70, 0.82)),
                    };
                    layer.fill(&canvas::Path::circle(pixel, radius), color);
                }
            }
        }

        if self.guide_options.enabled
            && let Some(projection) = projection
        {
            self.draw_guide(layer, size, projection, room, guide_bounds);
        }
        if let Some(player) = player {
            let facing = self.place["facing"].as_f64().unwrap_or_default() as f32;
            let (top, bottom, fill, outline, stroke_width) = if room {
                (
                    -10.0,
                    7.0,
                    Color::from_rgb(1.0, 0.85, 0.35),
                    Color::from_rgb(0.22, 0.15, 0.06),
                    2.0,
                )
            } else {
                (
                    -12.0,
                    8.0,
                    Color::from_rgb8(119, 224, 249),
                    Color::from_rgb(0.05, 0.06, 0.08),
                    2.5,
                )
            };
            layer.translate(Vector::new(player.x, player.y));
            layer.rotate(-facing);
            let arrow = canvas::Path::new(|path| {
                path.move_to(Point::new(0.0, top));
                path.line_to(Point::new(7.0, bottom));
                path.line_to(Point::new(0.0, 4.0));
                path.line_to(Point::new(-7.0, bottom));
                path.close();
            });
            let stroke = canvas::Stroke::default()
                .with_color(outline)
                .with_width(stroke_width);
            if room {
                layer.fill(&arrow, fill);
                layer.stroke(&arrow, stroke);
            } else {
                layer.stroke(&arrow, stroke);
                layer.fill(&arrow, fill);
            }
        }
    }
}

pub(crate) fn quest_position(marker: &Value) -> Option<(f64, f64)> {
    if marker["done"] == true
        && let Some(turn_in) = coordinates(&marker["tx"], &marker["ty"])
    {
        return Some(turn_in);
    }
    point(marker)
}

fn point(value: &Value) -> Option<(f64, f64)> {
    coordinates(&value["x"], &value["y"])
}

fn coordinates(x: &Value, y: &Value) -> Option<(f64, f64)> {
    let x = x.as_f64()?;
    let y = y.as_f64()?;
    ((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)).then_some((x, y))
}

fn draw_grid(
    layer: &mut canvas::Frame,
    size: Size,
    origin: (f64, f64),
    step: (f64, f64),
    color: Color,
) {
    let grid = canvas::Path::new(|path| {
        let mut x = origin.0.rem_euclid(step.0);
        while x < 1.0 {
            let pixel = x as f32 * size.width;
            path.move_to(Point::new(pixel, 0.0));
            path.line_to(Point::new(pixel, size.height));
            x += step.0;
        }
        let mut y = origin.1.rem_euclid(step.1);
        while y < 1.0 {
            let pixel = y as f32 * size.height;
            path.move_to(Point::new(0.0, pixel));
            path.line_to(Point::new(size.width, pixel));
            y += step.1;
        }
    });
    layer.stroke(&grid, canvas::Stroke::default().with_color(color));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn home_reveal_requests_new_map_data_at_the_last_settled_size() {
        let mut view = TerrainView::new(1.);
        let zoom = MinimapZoom::OUTDOORS;
        let mut place = json!({"mapID":47,"x":0.25,"y":0.6});
        view.refresh_minimap(None, &place, zoom);
        view.record_canvas_size(Size::new(900., 920.), true);
        let initial = view.request(view.canvas_size.get());

        for width in [620., 720., 810.] {
            view.record_canvas_size(Size::new(width, 920.), false);
            assert_eq!(view.request(view.canvas_size.get()), initial);
        }

        place["x"] = json!(0.5);
        let zoom = zoom.step(1).unwrap();
        view.refresh_minimap(None, &place, zoom);
        assert_eq!(
            view.request(view.canvas_size.get()),
            MapRequest::minimap(&place, 900, 920, zoom)
        );

        view.record_canvas_size(Size::new(920., 940.), true);
        assert_eq!(
            view.request(view.canvas_size.get()),
            MapRequest::minimap(&place, 920, 940, zoom)
        );
    }

    #[test]
    fn minimap_without_terrain_eases_into_each_range_from_the_visible_range() {
        let mut view = TerrainView::new(1.);
        let place = json!({"x":0.5,"y":0.5});
        let initial = MinimapZoom::OUTDOORS;
        let wider = initial.step(1).unwrap();
        let start = Instant::now();

        view.refresh_view(None, MapView::Dashboard, &place, Some(initial), start);
        view.refresh_view(None, MapView::Dashboard, &place, Some(wider), start);

        let interrupted = start + Duration::from_millis(45);
        let visible = view.minimap.unwrap().range(interrupted);
        assert_eq!(visible, 126.25);
        view.refresh_view(None, MapView::Dashboard, &place, Some(initial), interrupted);
        assert_eq!(view.minimap.unwrap().range(interrupted), visible);

        let midway = interrupted + Duration::from_millis(90);
        view.refresh_view(None, MapView::Dashboard, &place, Some(initial), midway);
        assert_eq!(view.minimap.unwrap().range(midway), 123.125);
        assert_eq!(
            view.minimap
                .unwrap()
                .range(interrupted + MINIMAP_ZOOM_DURATION),
            120.0
        );

        view.refresh_view(
            None,
            MapView::Dashboard,
            &json!({"ok":false,"x":0.5,"y":0.5}),
            Some(wider),
            midway,
        );
        assert!(view.minimap.is_none());
        view.refresh_view(None, MapView::Dashboard, &place, Some(wider), midway);
        assert_eq!(view.minimap.unwrap().range(midway), 160.0);

        let other_map = json!({"mapID":27,"x":0.5,"y":0.5,
            "rect":{"c":0,"t":32_000,"b":0,"l":32_000,"r":0}});
        view.refresh_view(None, MapView::Dashboard, &other_map, Some(initial), midway);
        assert_eq!(view.minimap.unwrap().range(midway), 200.0);
    }

    #[test]
    fn turn_in_taps_and_world_route_endpoints_share_the_terrain_projection() {
        let mut view = TerrainView::new(1.);
        let place = json!({"mapID":47,"x":0.25,"y":0.6,
            "rect":{"c":0,"t":1000,"b":0,"l":1000,"r":0},
            "quests":[{"questID":101,"done":true,"x":0.15,"y":0.6,"tx":0.35,"ty":0.55}]});
        view.refresh(None, MapView::Room, &place);
        let size = Size::new(400., 400.);
        let projection = view.projection(size, None).unwrap();
        assert_eq!(projection.world_marker(0, 450., 650.), Some((0.75, 0.375)));
        assert_eq!(projection.world_marker(1, 450., 650.), None);
        assert_eq!(view.quest_at(Point::new(300., 150.), size), Some(101));
        assert_eq!(view.quest_at(Point::new(100., 200.), size), None);
    }
}

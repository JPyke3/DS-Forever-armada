use std::cell::Cell;
use std::f32::consts::TAU;

use iced::widget::{Space, Stack, button, canvas, column, container, image, text};
use iced::{
    Color, ContentFit, Element, Font, Length::Fill, Point, Radians, Rectangle, Renderer, Size,
    Theme, Vector,
};
use iced::{mouse, touch};
use serde_json::Value;

use crate::localization::tr;
use crate::skin;
use crate::terrain::{MapFrame, MapRequest, MapView, MinimapZoom, TerrainWorker, map_dimensions};

const GRID_YARDS: f64 = 50.0;

#[derive(Clone, Debug)]
pub(crate) enum Message {
    ZoomIn,
    ZoomOut,
    Center,
    Pan(f64, f64),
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

pub(crate) struct TerrainView {
    mode: Option<MapView>,
    place: Value,
    current: Option<MapFrame>,
    viewport: Viewport,
    canvas_size: Cell<Size>,
    minimap_zoom: Option<MinimapZoom>,
    pixel_scale: f32,
}

impl TerrainView {
    pub(crate) fn new(pixel_scale: f32) -> Self {
        Self {
            mode: None,
            place: Value::Null,
            current: None,
            viewport: Viewport::default(),
            canvas_size: Cell::default(),
            minimap_zoom: None,
            pixel_scale,
        }
    }

    pub(crate) fn refresh(&mut self, worker: Option<&TerrainWorker>, view: MapView, place: &Value) {
        self.refresh_view(worker, view, place, None);
    }

    pub(crate) fn refresh_minimap(
        &mut self,
        worker: Option<&TerrainWorker>,
        place: &Value,
        zoom: MinimapZoom,
    ) {
        self.refresh_view(worker, MapView::Dashboard, place, Some(zoom));
    }

    pub(crate) fn set_pixel_scale(&mut self, scale: f32) {
        self.pixel_scale = scale;
    }

    fn refresh_view(
        &mut self,
        worker: Option<&TerrainWorker>,
        view: MapView,
        place: &Value,
        minimap_zoom: Option<MinimapZoom>,
    ) {
        let map_changed = self.mode != Some(view)
            || self.minimap_zoom != minimap_zoom
            || ["mapID", "cont", "indoors", "rect"]
                .iter()
                .any(|&key| self.place[key] != place[key]);
        if self.mode != Some(view)
            && let (Some(worker), Some(previous)) = (worker, self.mode)
        {
            worker.request_frame(previous, None);
        }
        if view == MapView::Room && self.place["mapID"] != place["mapID"] {
            self.viewport = Viewport::default();
        }
        self.mode = Some(view);
        self.minimap_zoom = minimap_zoom;
        if self.place != *place {
            self.place.clone_from(place);
        }

        let Some(worker) = worker else {
            self.current = None;
            return;
        };
        let request = self.request(self.canvas_size.get());
        if map_changed || request.is_none() {
            self.current = None;
            worker.request_frame(view, None);
        }
        if let Some(result) = worker.take_frame(view) {
            self.current = result
                .ok()
                .flatten()
                .filter(|frame| request.is_some_and(|request| request.map_id() == frame.map_id));
        }
        worker.request_frame(view, request);
    }

    fn request(&self, size: Size) -> Option<MapRequest> {
        let size = size * self.pixel_scale;
        if let Some(zoom) = self.minimap_zoom {
            MapRequest::minimap(
                &self.place,
                size.width.round() as i32,
                size.height.round() as i32,
                zoom,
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

    pub(crate) fn view(&self, scale: f32) -> Element<'_, Message> {
        let room = self.mode == Some(MapView::Room);
        let has_position = self.has_position();
        if room && !has_position {
            return container(text(tr("Waiting for map data")))
                .center_x(Fill)
                .center_y(Fill)
                .into();
        }

        let image: Element<'_, Message> = match &self.current {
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
        let mut map = Stack::new()
            .push(background)
            .push(canvas(self).width(Fill).height(Fill))
            .width(Fill)
            .height(Fill);
        if has_position {
            let (can_zoom_in, can_zoom_out) = self.minimap_zoom.map_or(
                (self.viewport.zoom < 4.0, self.viewport.zoom > 1.0),
                |zoom| (zoom.step(-1).is_some(), zoom.step(1).is_some()),
            );
            let zoom_in = can_zoom_in.then_some(Message::ZoomIn);
            let zoom_out = can_zoom_out.then_some(Message::ZoomOut);
            map = if room {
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
                        .padding(8.0 * scale),
                )
            };
        }
        column![map]
            .push_maybe(
                self.current
                    .is_none()
                    .then(|| text(tr("Terrain unavailable")).size(12)),
            )
            .spacing(4)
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
        }
    }
}

fn minimap_zoom_button(
    label: &'static str,
    press: Option<Message>,
    scale: f32,
) -> button::Button<'static, Message> {
    let size = 52.0 * scale;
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
    offset: (f64, f64),
}

impl canvas::Program<Message> for TerrainView {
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

        if !self.has_position() {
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
        if self.mode != Some(MapView::Room) || self.viewport.zoom <= 1.0 {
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
            *drag = Some(Drag {
                contact,
                start,
                offset: self.viewport.offset,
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
            *drag = None;
            return (Captured, None);
        }

        let motion = match event {
            Mouse(CursorMoved { position }) => Some((Contact::Mouse, position)),
            Touch(FingerMoved { id, position }) => Some((Contact::Touch(id), position)),
            _ => None,
        };
        if let Some((contact, position)) = motion
            && contact == active.contact
        {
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
        self.canvas_size.set(bounds.size());
        // Tiny Skia reads the frame clip in window coordinates even after Canvas
        // translates its paths. Let the surrounding Stack clip to the map.
        let mut layer = canvas::Frame::new(
            renderer,
            Size::new(
                bounds.x.max(0.0) + bounds.width,
                bounds.y.max(0.0) + bounds.height,
            ),
        );
        self.draw_overlays(&mut layer, bounds.size());
        vec![layer.into_geometry()]
    }
}

impl TerrainView {
    fn draw_overlays(&self, layer: &mut canvas::Frame, size: Size) {
        let room = self.mode == Some(MapView::Room);
        let center = Point::new(size.width / 2.0, size.height / 2.0);
        let radius = size.width.min(size.height) * 0.35;
        let position = self.position();
        let projection = if let Some(frame) = &self.current {
            Some(frame.projection)
        } else {
            self.request(size)
                .and_then(|request| request.projection().ok().flatten())
        };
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
        let range = f64::from(self.minimap_zoom.unwrap_or(MinimapZoom::OUTDOORS).yards());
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
            let grid_color = if self.current.is_some() {
                Color::from_rgba(0.74, 0.81, 0.88, 0.28)
            } else {
                Color::from_rgb(0.22, 0.31, 0.46)
            };
            if room || self.current.is_none() {
                draw_grid(
                    layer,
                    size,
                    projection.grid_origin(GRID_YARDS),
                    projection.scale(GRID_YARDS),
                    grid_color,
                );
            }
            if let Some(yards) = self.place["viewRadius"]
                .as_f64()
                .filter(|&yards| yards > 0.0)
            {
                let (x, y) = projection.scale(yards);
                draw_range(layer, pixel(projection.player()), pixel((x, y)), size);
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
            draw_grid(
                layer,
                size,
                (0.0, 0.0),
                (0.25, 0.25),
                Color::from_rgb(0.19, 0.27, 0.51),
            );
        }
        for (quest, key) in [(false, "pois"), (true, "quests")] {
            for marker in self.place[key].as_array().into_iter().flatten().take(120) {
                let ready = quest && marker["done"].as_bool() == Some(true);
                let position = if ready {
                    coordinates(&marker["tx"], &marker["ty"]).or_else(|| point(marker))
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
                    Color::from_rgb(0.84, 0.87, 0.89),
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

fn draw_range(layer: &mut canvas::Frame, center: Point, radii: Point, size: Size) {
    for (fraction, opacity) in [(0.5, 0.45), (1.0, 0.78)] {
        let radii = Vector::new(radii.x * fraction, radii.y * fraction);
        if !radii.x.is_finite() || !radii.y.is_finite() {
            continue;
        }
        // Skip an ellipse whose interior encloses the entire viewport.
        let x = center.x.abs().max((size.width - center.x).abs());
        let y = center.y.abs().max((size.height - center.y).abs());
        if (x / radii.x).hypot(y / radii.y) < 1.0 {
            continue;
        }
        let ring = canvas::Path::new(|path| {
            path.ellipse(canvas::path::arc::Elliptical {
                center,
                radii,
                rotation: Radians(0.0),
                start_angle: Radians(0.0),
                end_angle: Radians(TAU),
            });
        });
        layer.stroke(
            &ring,
            canvas::Stroke::default()
                .with_width(1.5)
                .with_color(Color::from_rgba(0.94, 0.83, 0.47, opacity)),
        );
    }
}

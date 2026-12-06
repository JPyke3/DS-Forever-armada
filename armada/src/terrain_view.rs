use std::cell::Cell;

use iced::widget::{Space, Stack, button, canvas, column, container, image, text};
use iced::{
    Color, ContentFit, Element, Length::Fill, Point, Rectangle, Renderer, Size, Theme, Vector,
};
use iced::{mouse, touch};
use serde_json::Value;

use crate::localization::tr;
use crate::terrain::{MapFrame, MapRequest, MapView, TerrainWorker, map_dimensions};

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
    fn pan(&mut self, x: f64, y: f64) {
        let margin = (self.zoom - 1.0) / 2.0;
        self.offset = (x.clamp(-margin, margin), y.clamp(-margin, margin));
    }
}

#[derive(Default)]
pub(crate) struct TerrainView {
    mode: Option<MapView>,
    place: Value,
    current: Option<MapFrame>,
    viewport: Viewport,
    canvas_size: Cell<Size>,
    range: Option<u16>,
}

impl TerrainView {
    pub(crate) fn refresh(&mut self, worker: Option<&TerrainWorker>, view: MapView, place: &Value) {
        self.refresh_view(worker, view, place, None);
    }

    pub(crate) fn refresh_minimap(
        &mut self,
        worker: Option<&TerrainWorker>,
        place: &Value,
        yards: u16,
    ) {
        self.refresh_view(worker, MapView::Dashboard, place, Some(yards));
    }

    fn refresh_view(
        &mut self,
        worker: Option<&TerrainWorker>,
        view: MapView,
        place: &Value,
        range: Option<u16>,
    ) {
        let map_changed = self.mode != Some(view)
            || self.range != range
            || ["mapID", "cont", "indoors", "rect"]
                .iter()
                .any(|&key| self.place[key] != place[key]);
        if self.mode != Some(view)
            && let (Some(worker), Some(previous)) = (worker, self.mode)
        {
            worker.request_frame(previous, None);
        }
        self.mode = Some(view);
        self.range = range;
        if self.place != *place {
            self.place.clone_from(place);
        }

        let Some(worker) = worker else {
            self.current = None;
            return;
        };
        let size = self.canvas_size.get();
        let (x, y) = self.viewport.offset;
        let request =
            MapRequest::from_map(place, size.width as i32, size.height as i32).map(|request| {
                match range {
                    Some(yards) => request.with_minimap_range(yards),
                    None => request.with_view(self.viewport.zoom, x, y),
                }
            });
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

    pub(crate) fn view(&self) -> Element<'_, Message> {
        let room = self.mode == Some(MapView::Room);
        if room && (self.place.is_null() || self.place["ok"].as_bool() == Some(false)) {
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
        if room {
            let tools = column![
                button("+").on_press_maybe((self.viewport.zoom < 4.0).then_some(Message::ZoomIn)),
                button("−").on_press_maybe((self.viewport.zoom > 1.0).then_some(Message::ZoomOut)),
                button(tr("Center")).on_press_maybe(
                    (self.viewport.offset != (0.0, 0.0)).then_some(Message::Center)
                ),
            ]
            .spacing(8);
            map = map.push(
                container(tools)
                    .align_right(Fill)
                    .center_y(Fill)
                    .padding(12),
            );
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

        if self.mode != Some(MapView::Room) {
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
        let mut layer = canvas::Frame::new(renderer, bounds.size());
        let room = self.mode == Some(MapView::Room);
        let center = layer.center();
        let radius = bounds.width.min(bounds.height) * 0.35;
        let position = (self.place["ok"].as_bool() != Some(false))
            .then(|| point(&self.place))
            .flatten();

        if !room && self.current.is_none() {
            let grid = canvas::Path::new(|path| {
                for section in [0.25, 0.50, 0.75] {
                    let x = bounds.width * section;
                    let y = bounds.height * section;
                    path.move_to(Point::new(x, 0.0));
                    path.line_to(Point::new(x, bounds.height));
                    path.move_to(Point::new(0.0, y));
                    path.line_to(Point::new(bounds.width, y));
                }
            });
            layer.stroke(
                &grid,
                canvas::Stroke::default().with_color(Color::from_rgb(0.19, 0.27, 0.51)),
            );
        }

        let (offset_x, offset_y) = self.viewport.offset;
        let map_point = |(x, y): (f64, f64)| {
            Point::new(
                bounds.width * ((x - 0.5) * self.viewport.zoom + 0.5 + offset_x) as f32,
                bounds.height * ((y - 0.5) * self.viewport.zoom + 0.5 + offset_y) as f32,
            )
        };
        let image_point = |frame: &MapFrame, (x, y): (f64, f64)| {
            Point::new(
                bounds.width * (x / f64::from(frame.image.width())) as f32,
                bounds.height * (y / f64::from(frame.image.height())) as f32,
            )
        };
        let range = f64::from(self.range.unwrap_or(80));
        let marker_scale = map_dimensions(&self.place).map_or_else(
            || {
                let scale = f64::from(radius) * 8.0 * 80.0 / range;
                (scale, scale)
            },
            |(width, height)| {
                let pixels_per_yard = f64::from(bounds.width) / range;
                (width * pixels_per_yard, height * pixels_per_yard)
            },
        );
        let marker_point = |(x, y)| {
            if !room && position.is_none() {
                return None;
            }
            if let Some(frame) = &self.current {
                return frame
                    .marker_pixel(x, y)
                    .map(|pixel| image_point(frame, pixel));
            }
            if room {
                return Some(map_point((x, y)));
            }
            let (px, py) = position?;
            let dx = ((x - px) * marker_scale.0) as f32;
            let dy = ((y - py) * marker_scale.1) as f32;
            (dx.hypot(dy) <= radius).then_some(center + Vector::new(dx, dy))
        };
        for (quest, key) in [(false, "pois"), (true, "quests")] {
            for pixel in self.place[key]
                .as_array()
                .into_iter()
                .flatten()
                .take(120)
                .filter_map(point)
                .filter_map(marker_point)
            {
                if !room && quest {
                    layer.fill_text(canvas::Text {
                        content: "!".into(),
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

        let player = if !room && position.is_none() {
            None
        } else if let Some(frame) = &self.current {
            Some(image_point(frame, frame.player_pixel()))
        } else if room {
            position.map(map_point)
        } else {
            Some(center)
        };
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
        vec![layer.into_geometry()]
    }
}

fn point(value: &Value) -> Option<(f64, f64)> {
    let x = value["x"].as_f64()?;
    let y = value["y"].as_f64()?;
    ((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)).then_some((x, y))
}

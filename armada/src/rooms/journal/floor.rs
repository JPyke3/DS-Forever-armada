use super::*;
use crate::art::dungeons::{Dungeon as Site, Floor, Picture};
use iced::widget::{canvas, column, image, stack};
use iced::{
    Color, ContentFit, Point, Rectangle, Renderer, Size, Theme, Vector, alignment, mouse, touch,
};

struct Pins<'a> {
    floor: &'a Floor,
    names: &'a [String],
    run: Option<&'a Dungeon>,
    selected: Option<&'a str>,
    player: Option<(f64, f64)>,
}

pub(super) fn view<'a>(
    atlas: &Atlas,
    site: &'a Site,
    floor: &'a Floor,
    run: Option<&'a Dungeon>,
    world: &World,
    selected: Option<&'a str>,
) -> Pane<'a> {
    let map = &world.fields["map"];
    let player = if run.is_some() && map["cont"].as_u64() == Some(site.map as u64) {
        map["wx"]
            .as_f64()
            .zip(map["wy"].as_f64())
            .and_then(|(x, y)| floor.project(x, y))
    } else {
        None
    };
    let path = atlas.path(floor.picture).filter(|p| p.is_file());
    let missing = path.is_none();
    let mut plan = stack![].width(Fill).height(Fill);
    if let Some(path) = path {
        plan = plan.push(
            image(Handle::from_path(path))
                .content_fit(ContentFit::Contain)
                .width(Fill)
                .height(Fill),
        );
    }
    let caption = match floor.picture {
        Picture::Reyes(_) if !missing => Some("Map by Santiago Reyes — Atlas de Azeroth: Forever"),
        Picture::Client(_) if missing && atlas.building => {
            Some(tr("Preparing the local floor map…"))
        }
        _ if missing && floor.pins.is_empty() => Some(tr("No floor map available.")),
        _ if missing => Some(tr("Boss positions · Floor art unavailable")),
        _ => None,
    };
    if missing && floor.pins.is_empty() {
        return container(note(caption.unwrap_or_default()))
            .center_x(Fill)
            .center_y(Fill)
            .style(crate::skin::panel)
            .into();
    }
    let pins = Pins {
        floor,
        names: &site.bosses,
        run,
        selected,
        player,
    };
    plan = plan.push(canvas(pins).width(Fill).height(Fill));
    column![plan]
        .push_maybe(caption.map(|s| note(s).size(13).center().width(Fill)))
        .spacing(4)
        .height(Fill)
        .into()
}

// Both the client sheets and the full, uncropped Reyes paintings are 3:2.
fn point(size: Size, x: f64, y: f64) -> Point {
    let width = size.width.min(size.height * 1.5);
    let height = width / 1.5;
    Point::new(
        (size.width - width) / 2. + width * x as f32,
        (size.height - height) / 2. + height * y as f32,
    )
}

impl canvas::Program<RoomMessage> for Pins<'_> {
    type State = ();
    fn update(
        &self,
        _: &mut (),
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<RoomMessage>) {
        use canvas::event::Status::{Captured, Ignored};
        let hit = match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                cursor.position_in(bounds)
            }
            canvas::Event::Touch(touch::Event::FingerPressed { position, .. })
                if bounds.contains(position) =>
            {
                Some(position - Vector::new(bounds.x, bounds.y))
            }
            _ => None,
        };
        let Some(hit) = hit else {
            return (Ignored, None);
        };
        let nearest = self
            .floor
            .pins
            .iter()
            .map(|&(i, x, y)| (i, point(bounds.size(), x, y).distance(hit)))
            .filter(|(_, d)| *d <= 15.)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        match nearest {
            Some((i, _)) => (
                Captured,
                Some(RoomMessage::Journal(Message::Section(Section::Loot(
                    self.names[i].clone(),
                )))),
            ),
            None => (Ignored, None),
        }
    }

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut layer = canvas::Frame::new(renderer, bounds.size());
        for active in [false, true] {
            for &(i, x, y) in &self.floor.pins {
                let name = &self.names[i];
                if self.selected.is_some_and(|s| same_name(s, name)) != active {
                    continue;
                }
                let center = point(bounds.size(), x, y);
                let dead = killed(self.run, name);
                let color = if dead {
                    Color::from_rgb8(155, 182, 159)
                } else {
                    crate::skin::GOLD
                };
                let circle = canvas::Path::circle(center, if active { 12. } else { 9. });
                layer.fill(
                    &circle,
                    if active {
                        color
                    } else {
                        Color::from_rgb8(36, 22, 15)
                    },
                );
                layer.stroke(
                    &circle,
                    canvas::Stroke::default()
                        .with_width(if active { 2.5 } else { 1.5 })
                        .with_color(if active { Color::WHITE } else { color }),
                );
                layer.fill_text(canvas::Text {
                    content: if dead {
                        "✓".into()
                    } else {
                        (i + 1).to_string()
                    },
                    position: center,
                    color: if active { Color::BLACK } else { color },
                    size: 13.0.into(),
                    horizontal_alignment: alignment::Horizontal::Center,
                    vertical_alignment: alignment::Vertical::Center,
                    shaping: iced::widget::text::Shaping::Advanced,
                    ..Default::default()
                });
            }
        }
        if let Some((x, y)) = self.player {
            let pos = point(bounds.size(), x, y);
            layer.fill(&canvas::Path::circle(pos, 5.), Color::WHITE);
            layer.fill(
                &canvas::Path::circle(pos, 4.),
                Color::from_rgb8(30, 157, 242),
            );
        }
        vec![layer.into_geometry()]
    }
}

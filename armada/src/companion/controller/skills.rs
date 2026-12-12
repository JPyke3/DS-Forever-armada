use iced::{Color, Point, widget::canvas};
use serde_json::Value;
use std::sync::LazyLock;
use std::time::Instant;

use super::super::paint::{self, outline};
use crate::rooms::rows;
use crate::world::SkillLook;

pub(crate) fn assignment(map: &Value, set: u8, pos: u8) -> &Value {
    rows(&map["sets"], 4)
        .find(|s| s["set"] == set)
        .and_then(|s| rows(&s["slots"], 8).find(|slot| slot["pos"] == pos))
        .unwrap_or(&Value::Null)
}

pub(crate) fn alert(
    frame: &mut canvas::Frame,
    center: Point,
    radius: f32,
    look: SkillLook,
    small: bool,
) {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    let period = [1400, 900, 500][look.speed as usize - 1];
    let phase = (START.elapsed().as_millis() % period) as f32 / period as f32;
    let pulse = match look.style {
        4 => 1.,
        2 if !look.buff => 0.675 + 0.325 * (std::f32::consts::TAU * phase).cos(),
        _ if look.buff || look.style == 3 => {
            if phase < 0.5 {
                1.
            } else {
                0.08
            }
        }
        _ => 1.,
    };
    let (r, g, b) = [
        (255, 209, 64),
        (255, 64, 51),
        (77, 230, 89),
        (77, 166, 255),
        (191, 102, 255),
        (255, 255, 255),
    ][look.colour as usize - 1];
    let alpha =
        pulse * [0.45, 0.7, 1.][look.intensity as usize - 1] * if small { 0.55 } else { 1. };
    let ring = canvas::Path::circle(center, radius);
    if look.style != 4 {
        for (width, opacity) in [(0.65, 0.12), (0.43, 0.25), (0.28, 0.45)] {
            outline(
                frame,
                &ring,
                Color::from_rgba8(r, g, b, alpha * opacity),
                radius * width,
            );
        }
    }
    outline(
        frame,
        &ring,
        Color::from_rgba8(r, g, b, alpha),
        radius * 0.15,
    );
}

pub(crate) struct Preview {
    pub look: Option<SkillLook>,
    pub icon: Option<iced::widget::image::Handle>,
    pub label: &'static str,
}

impl canvas::Program<crate::rooms::Message> for Preview {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        _: &iced::Theme,
        bounds: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = paint::frame(renderer, bounds);
        let center = Point::new(bounds.width / 2., bounds.height / 2.);
        frame.fill(
            &canvas::Path::circle(center, 50.),
            Color::from_rgb8(30, 23, 17),
        );
        if let Some(icon) = &self.icon {
            frame.draw_image(paint::at(center, 64.), icon);
        } else {
            paint::label(
                &mut frame,
                self.label,
                center,
                19.,
                crate::skin::GOLD,
                iced::Font::DEFAULT,
            );
        }
        if let Some(look) = self.look {
            alert(&mut frame, center, 50., look, false);
        }
        vec![frame.into_geometry()]
    }
}

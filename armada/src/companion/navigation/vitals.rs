use iced::widget::{canvas, column, container, progress_bar, row, text};
use iced::{Alignment, Border, Color, Element, Fill, Point, Rectangle, Renderer, Theme, mouse};
use serde_json::Value;

use super::{BOOK, Message, book_title, paint, skin, tr};

struct Gauge {
    label: String,
    fill: Option<f32>,
}

impl Gauge {
    fn read(value: &Value, max: &Value, source: &Value, unit: &str) -> Self {
        let max = max.as_f64().filter(|&n| n > 0.);
        let current = value.as_f64().filter(|&n| n >= 0.);
        let Some((current, max)) = current.zip(max) else {
            let label = match max {
                Some(m) => format!("? / {m:.0} {unit}"),
                None => format!("? {unit}"),
            };
            return Self { label, fill: None };
        };
        let ratio = (current / max).min(1.);
        let label = match source.as_str() {
            Some("pct" | "frame") => format!("{:.0}% {unit}", ratio * 100.),
            Some("model") => format!("~{:.0}% {unit}", ratio * 100.),
            _ => format!("{current:.0} {unit}"),
        };
        Self {
            label,
            fill: Some(ratio as f32),
        }
    }

    fn view(&self, color: Color, scale: f32) -> Element<'static, Message> {
        let height = 15. * scale;
        let rim = |theme: &Theme| Border {
            color: skin::colors(theme).edge,
            width: 0.7,
            radius: 2.0.into(),
        };
        let Some(fill) = self.fill else {
            return container(canvas(Unavailable(color)).width(Fill).height(height))
                .style(move |theme| {
                    container::Style::default()
                        .background(skin::colors(theme).ink)
                        .border(rim(theme))
                })
                .into();
        };
        let light = |v: f32| v + (1. - v) * 0.44;
        let sheen = Color::from_rgb(light(color.r), light(color.g), light(color.b));
        let gradient = iced::gradient::Linear::new(iced::Degrees(180.))
            .add_stop(0., sheen)
            .add_stop(0.28, color)
            .add_stop(1., color.scale_alpha(0.67));
        progress_bar(0.0..=1.0, fill)
            .height(height)
            .style(move |theme| progress_bar::Style {
                background: skin::colors(theme).ink.into(),
                bar: gradient.into(),
                border: rim(theme),
            })
            .into()
    }
}

struct Unavailable(Color);

impl canvas::Program<Message> for Unavailable {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = paint::frame(renderer, bounds);
        let h = bounds.height;
        let stripes = canvas::Path::new(|p| {
            for i in 0..(bounds.width / h.max(1.)) as usize {
                let x = i as f32 * h;
                p.move_to(Point::new(x + h * 0.15, h * 0.85));
                p.line_to(Point::new(x + h * 0.85, h * 0.15));
            }
        });
        frame.stroke(
            &stripes,
            canvas::Stroke::default()
                .with_width(h * 0.26)
                .with_color(self.0.scale_alpha(0.42)),
        );
        vec![frame.into_geometry()]
    }
}

pub(super) fn player(identity: &Value, hud: &Value, scale: f32) -> Element<'static, Message> {
    unit(
        identity,
        hud.get("player").unwrap_or(identity),
        Color::from_rgb8(78, 158, 83),
        scale,
    )
}

pub(super) fn target(target: &Value, scale: f32) -> Element<'static, Message> {
    unit(target, target, Color::from_rgb8(194, 76, 53), scale)
}

fn unit(identity: &Value, values: &Value, color: Color, scale: f32) -> Element<'static, Message> {
    let name = identity["name"].as_str().unwrap_or(tr("Character"));
    let level = identity["level"]
        .as_u64()
        .map(|n| format!("  ·  {n}"))
        .unwrap_or_default();
    let hp = Gauge::read(&values["hp"], &values["hpMax"], &values["hpSrc"], tr("HP"));
    let capacity = values.get("mpMax").unwrap_or(&values["powerMax"]);
    let power = capacity.as_f64().filter(|&n| n > 0.).map(|_| {
        let (label, tint) = match values["powerType"].as_u64() {
            Some(1) => ("Rage", Color::from_rgb8(199, 65, 47)),
            Some(2) => ("Focus", Color::from_rgb8(214, 129, 54)),
            Some(3) => ("Energy", Color::from_rgb8(228, 186, 58)),
            Some(6) => ("Runic power", Color::from_rgb8(54, 185, 218)),
            Some(0) | None => ("MP", Color::from_rgb8(59, 119, 210)),
            _ => ("Power", Color::from_rgb8(111, 99, 193)),
        };
        (
            Gauge::read(&values["mp"], capacity, &values["mpSrc"], tr(label)),
            tint,
        )
    });
    let health_bar = hp.view(color, scale);
    let mut stats = hp.label;
    if let Some((power, _)) = &power {
        stats.push_str("  ·  ");
        stats.push_str(&power.label);
    }
    column![
        row![
            container(
                text(format!("{name}{level}"))
                    .font(BOOK)
                    .style(book_title)
                    .size(35. * scale)
                    .wrapping(text::Wrapping::None)
            )
            .clip(true)
            .width(Fill),
            text(stats).size(20. * scale).wrapping(text::Wrapping::None)
        ]
        .align_y(Alignment::Center)
        .spacing(8. * scale),
        health_bar
    ]
    .push_maybe(power.map(|(gauge, tint)| gauge.view(tint, scale)))
    .spacing(4. * scale)
    .width(Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn health_distinguishes_zero_from_an_unavailable_value() {
        let dead = Gauge::read(&json!(0), &json!(180), &json!("unit"), "HP");
        assert_eq!(dead.fill, Some(0.));
        assert_eq!(dead.label, "0 HP");

        let hidden = Gauge::read(&Value::Null, &json!(180), &Value::Null, "HP");
        assert_eq!(hidden.fill, None);
        assert_eq!(hidden.label, "? / 180 HP");

        let absent = Gauge::read(&Value::Null, &Value::Null, &Value::Null, "HP");
        assert_eq!(absent.fill, None);
        assert_eq!(absent.label, "? HP");
    }

    #[test]
    fn health_preserves_the_source_and_scale_of_the_reading() {
        for (value, max, source, label) in [
            (90., 180., "unit", "90 HP"),
            (50., 100., "pct", "50% HP"),
            (0.5, 1., "frame", "50% HP"),
            (90.5, 181., "model", "~50% HP"),
        ] {
            let gauge = Gauge::read(&json!(value), &json!(max), &json!(source), "HP");
            assert_eq!(gauge.label, label);
            assert_eq!(gauge.fill, Some(0.5));
        }
    }
}

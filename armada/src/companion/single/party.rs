use super::*;
use iced::{Point, Renderer, Theme, mouse};

pub(super) struct Row {
    pub party: layout::Party,
    pub bounds: Rectangle,
    pub alpha: f32,
}

impl canvas::Program<Message> for Row {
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
        let p = self.party;
        let bars = p.bars();
        let k = self.alpha * if p.live { 1. } else { 0.5 };
        let x = bars.x - self.bounds.x;
        let y = bars.y - self.bounds.y;
        if p.selected {
            frame.stroke_rectangle(
                Point::new(x - 5., y - 5.),
                Size::new(bars.width + 10., bars.height + 10.),
                canvas::Stroke::default()
                    .with_color(Color::from_rgb8(255, 209, 0).scale_alpha(k))
                    .with_width(2.5),
            );
        }
        if x >= 32.
            && let Some(glyph) = p.glyph
        {
            frame.fill_text(canvas::Text {
                content: glyph.into(),
                position: Point::new(16., y + bars.height / 2.),
                color: Color::WHITE.scale_alpha(k),
                size: 26.into(),
                horizontal_alignment: iced::alignment::Horizontal::Center,
                vertical_alignment: iced::alignment::Vertical::Center,
                shaping: iced::widget::text::Shaping::Advanced,
                ..Default::default()
            });
        }
        if p.target {
            let x = bars.x + bars.width - self.bounds.x + 10.;
            let y = p.health.center_y() - self.bounds.y;
            frame.fill(
                &paint::polygon([
                    Point::new(x, y),
                    Point::new(x + 12., y - 7.),
                    Point::new(x + 12., y + 7.),
                ]),
                Color::WHITE.scale_alpha(self.alpha),
            );
        }
        vec![frame.into_geometry()]
    }
}

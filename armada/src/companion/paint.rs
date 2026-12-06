use iced::widget::canvas;
use iced::{Color, Font, Point, Rectangle, Renderer, Size, Vector, alignment};

pub(in crate::companion) fn frame(renderer: &Renderer, bounds: Rectangle) -> canvas::Frame {
    // Tiny-Skia intersects the geometry clip against window-space damage.
    // Keep drawing in local coordinates and extend the clip to the widget's far edge.
    canvas::Frame::new(
        renderer,
        Size::new(bounds.x + bounds.width, bounds.y + bounds.height),
    )
}

pub(in crate::companion) fn at(center: Point, side: f32) -> Rectangle {
    Rectangle::new(
        center - Vector::new(side / 2.0, side / 2.0),
        Size::new(side, side),
    )
}

pub(in crate::companion) fn polygon(points: impl IntoIterator<Item = Point>) -> canvas::Path {
    canvas::Path::new(|path| {
        let mut points = points.into_iter();
        if let Some(first) = points.next() {
            path.move_to(first);
            for point in points {
                path.line_to(point);
            }
            path.close();
        }
    })
}

pub(in crate::companion) fn bevel(rect: Rectangle, cut: f32) -> canvas::Path {
    let (x, y, r, b) = (rect.x, rect.y, rect.x + rect.width, rect.y + rect.height);
    let cut = cut.min(rect.width / 3.0).min(rect.height / 3.0);
    polygon(
        [
            (x + cut, y),
            (r - cut, y),
            (r, y + cut),
            (r, b - cut),
            (r - cut, b),
            (x + cut, b),
            (x, b - cut),
            (x, y + cut),
        ]
        .map(|(x, y)| Point::new(x, y)),
    )
}

pub(in crate::companion) fn outline(
    frame: &mut canvas::Frame,
    path: &canvas::Path,
    color: Color,
    width: f32,
) {
    frame.stroke(
        path,
        canvas::Stroke::default()
            .with_color(color)
            .with_width(width),
    );
}

pub(in crate::companion) fn label(
    frame: &mut canvas::Frame,
    value: &str,
    position: Point,
    size: f32,
    color: Color,
    font: Font,
) {
    if value.is_empty() {
        return;
    }
    frame.fill_text(canvas::Text {
        content: value.to_owned(),
        position,
        color,
        font,
        size: size.into(),
        horizontal_alignment: alignment::Horizontal::Center,
        vertical_alignment: alignment::Vertical::Center,
        ..canvas::Text::default()
    });
}

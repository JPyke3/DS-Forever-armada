use super::{
    Column, Fill, INK, Message, Pane, clean, column, container, heading, pane_scroll, row, rows,
    text, tr,
};
use iced::Color;
use iced::widget::{Row, scrollable};
use serde_json::Value;
use std::hash::{DefaultHasher, Hash, Hasher};

pub(crate) const ROOM: &str = "room-item-tip";
pub(crate) const WINDOW: &str = "window-item-tip";

// Key the scroll offset to the item. The same trade slot can be filled again
// without ever closing the window.
pub(crate) fn identity(tip: &Value) -> u64 {
    let mut hash = DefaultHasher::new();
    tip.hash(&mut hash);
    hash.finish()
}

pub(crate) fn capped<'a>(
    content: Column<'a, Message>,
    tip: &Value,
    id: &'static str,
    height: f32,
) -> Pane<'a> {
    let pane = pane_scroll(content)
        .id(scrollable::Id::new(id))
        .height(iced::Shrink);
    container(pane)
        .width(Fill)
        .max_height(height.min(600.))
        .id(container::Id::new(format!("item-{}", identity(tip))))
        .into()
}

pub(crate) fn card<'a>(
    tip: &Value,
    id: &'static str,
    height: f32,
    compare: bool,
) -> Option<Pane<'a>> {
    if !tip["lines"]
        .as_array()
        .is_some_and(|lines| !lines.is_empty())
    {
        return None;
    }
    let mut body = tooltip(column![].spacing(4), &tip["lines"]);
    for comparison in rows(&tip["cmp"], 4) {
        body = body.push(heading(tr("Equipped")).size(15));
        let lines = if !compare && comparison["diff"].is_array() {
            &comparison["diff"]
        } else {
            &comparison["lines"]
        };
        body = tooltip(body, lines);
    }
    Some(capped(body, tip, id, height))
}

pub(super) fn tooltip<'a>(mut card: Column<'a, Message>, lines: &Value) -> Column<'a, Message> {
    for line in rows(lines, 40) {
        card = card.push_maybe(tooltip_line(line, 14.));
    }
    card
}

pub(crate) fn tooltip_line<'a, M: 'a>(line: &Value, size: f32) -> Option<Row<'a, M>> {
    let left = clean(&line["t"], 350, false);
    let right = clean(&line["r"], 120, false);
    (!left.is_empty() || !right.is_empty()).then(|| {
        row![
            text(left).size(size).width(Fill).color(tint(&line["c"])),
            text(right).size(size).color(tint(&line["rc"])),
        ]
        .spacing(6)
    })
}

fn tint(value: &Value) -> Color {
    value
        .as_str()
        .filter(|rgb| rgb.len() == 6)
        .and_then(|rgb| u32::from_str_radix(rgb, 16).ok())
        .map(|rgb| Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
        .unwrap_or(INK)
}

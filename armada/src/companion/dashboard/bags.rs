use iced::widget::{
    Row, button, column, container, image, mouse_area, opaque, row, scrollable, stack, text,
};
use iced::{Alignment, Color, Element, Fill, Task, mouse};
use serde_json::Value;

use super::{
    Dashboard, Face, controller, file_id, flat_button, framed, hud::REST_FACE_SIZE, room_glyph,
};
use crate::companion::{Companion, Message, Page, focus};
use crate::input_controls::{
    PadPhase, PadPress,
    bags::{Action, Intent, Item},
};
use crate::localization::tr;
use crate::platform::PadButton;
use crate::rooms::{self, inventory, number, word};
use crate::skin;

mod compare;

pub(super) const HEIGHT: f32 = REST_FACE_SIZE + 54.;
const STRIP: &str = "home-bag-strip";
const TIP: &str = "home-bag-tooltip";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(in crate::companion) enum Cursor {
    #[default]
    Idle,
    Bag(u64),
    Open(u64),
    Selected(Item),
    Tip {
        item: Item,
        asked: bool,
    },
}

#[derive(Clone, Copy, Debug)]
pub(in crate::companion) enum Event {
    Bag(u64),
    Select(Item),
    Press(PadPress),
    Scroll(f32),
}

impl From<Event> for Message {
    fn from(event: Event) -> Self {
        Message::HomeBags(event)
    }
}

impl Cursor {
    pub(in crate::companion) fn active(self) -> bool {
        self != Self::Idle
    }

    fn selected(self) -> Option<Item> {
        match self {
            Self::Selected(item) | Self::Tip { item, .. } => Some(item),
            _ => None,
        }
    }

    pub(in crate::companion) fn tooltip(self) -> Option<Item> {
        match self {
            Self::Tip { item, .. } => Some(item),
            _ => None,
        }
    }

    fn open(self) -> Option<u64> {
        match self {
            Self::Open(bag) => Some(bag),
            _ => self.selected().map(|item| u64::from(item.slot.bag)),
        }
    }

    fn sync(self, doc: &Value) -> Self {
        let bag = match self {
            Self::Idle => return self,
            Self::Bag(bag) | Self::Open(bag) => bag,
            Self::Selected(item) | Self::Tip { item, .. } => u64::from(item.slot.bag),
        };
        let bags = inventory(doc);
        let Some(current) = bags.get(&bag) else {
            return Self::Idle;
        };
        let Some(selected) = self.selected() else {
            return self;
        };
        let Some((item, _)) = current
            .contents()
            .find(|(item, _)| item.slot == selected.slot && item.id == selected.id)
        else {
            return Self::Open(bag);
        };
        match self {
            Self::Tip { asked, .. } => Self::Tip { item, asked },
            _ => Self::Selected(item),
        }
    }

    fn step(self, event: Event, doc: &Value) -> Self {
        use Cursor::*;
        use PadButton::*;
        use PadPress::{FaceTop, Navigate, PageLeft, PageRight};

        match event {
            Event::Bag(bag) if inventory(doc).contains_key(&bag) => {
                if self.open() == Some(bag) {
                    Bag(bag)
                } else {
                    Open(bag)
                }
            }
            Event::Select(item) if self.open() == Some(u64::from(item.slot.bag)) => {
                Selected(item).sync(doc)
            }
            Event::Press(press) => match (self, press) {
                (Tip { item, .. }, FaceTop | Navigate(Back | Accept)) => Selected(item),
                (Selected(item), FaceTop | Navigate(Accept)) => Tip { item, asked: false },
                (Bag(bag), Navigate(Accept)) => Open(bag),
                (Open(bag), Navigate(Accept)) => Bag(bag),
                (_, Navigate(Back)) => self.open().map_or(Idle, Bag),
                (Bag(bag), Navigate(Left | Right)) => {
                    adjacent(doc, bag, press == Navigate(Right)).map_or(self, Bag)
                }
                (_, PageLeft | PageRight) => {
                    let Some(bag) = self
                        .open()
                        .and_then(|id| adjacent(doc, id, press == PageRight))
                    else {
                        return self;
                    };
                    items(doc, bag).first().copied().map_or(Open(bag), Selected)
                }
                (_, Navigate(Left | Right)) => {
                    let Some(bag) = self.open() else { return self };
                    let cells = items(doc, bag);
                    let index = self
                        .selected()
                        .and_then(|item| cells.iter().position(|&i| i == item));
                    if press == Navigate(Right) {
                        cells
                            .get(index.map_or(0, |i| i + 1))
                            .copied()
                            .map_or(self, Selected)
                    } else {
                        index
                            .and_then(|i| i.checked_sub(1))
                            .map_or(Open(bag), |i| Selected(cells[i]))
                    }
                }
                _ => self,
            },
            _ => self,
        }
    }
}

fn adjacent(doc: &Value, bag: u64, forward: bool) -> Option<u64> {
    let bags = inventory(doc);
    if forward {
        bags.range((bag + 1)..).next().map(|(&id, _)| id)
    } else {
        bags.range(..bag).next_back().map(|(&id, _)| id)
    }
}

fn items(doc: &Value, bag: u64) -> Vec<Item> {
    inventory(doc)
        .get(&bag)
        .into_iter()
        .flat_map(|b| b.contents().map(|(item, _)| item))
        .collect()
}

impl Companion {
    fn has_home_bags(&self) -> bool {
        self.page == Page::Home
            && self.log.world.in_world
            && self.wheel.is_none()
            && self.context.is_none()
            && self.pause_tool().is_none()
            && self
                .settings
                .bottom
                .layout()
                .docks(self.dashboard.scene())
                .bag_dock
                .is_some()
    }

    pub(in crate::companion) fn leave_home_bags(&mut self) {
        if self.dashboard.bags.active() {
            self.dashboard.bags = Cursor::Idle;
            if self.relayed_pad {
                self.release_relayed_pad();
            } else if let Some(controls) = &mut self.controls {
                controls.close_armada_pad();
            }
        }
    }

    fn set_bag_cursor(&mut self, next: Cursor) {
        let previous = self.dashboard.bags;
        if (!previous.active() || previous.tooltip().is_some() != next.tooltip().is_some())
            && let Some(controls) = &mut self.controls
        {
            controls.set_armada_pad_phase(if next.tooltip().is_some() {
                PadPhase::HomeTip
            } else {
                PadPhase::HomeBags
            });
        }
        self.dashboard.bags = next;
    }

    pub(in crate::companion) fn sync_home_bags(&mut self) {
        if !self.dashboard.bags.active() {
            return;
        }
        let cursor = self.dashboard.bags.sync(&self.log.world.fields["bags"]);
        if !cursor.active() || !self.has_home_bags() {
            self.leave_home_bags();
            return;
        }
        self.set_bag_cursor(cursor);
        let fields = &self.log.world.fields;
        let doc = &fields["bags"];
        if let Cursor::Tip { item, asked: false } = cursor
            && self.log.world.live_bags
            && let Some(controls) = &mut self.controls
        {
            let intent = Intent::new(&fields["bagsctl"], Action::HomeTip(item));
            if controls.can_bag_action(intent, doc) {
                controls.bag_action(intent, doc);
                self.dashboard.bags = Cursor::Tip { item, asked: true };
            }
        }
    }

    pub(in crate::companion) fn home_bags(&mut self, event: Event) -> Task<Message> {
        if !self.has_home_bags() {
            return Task::none();
        }
        let before = self.dashboard.bags;
        if before.tooltip().is_some() {
            let scroll = match event {
                Event::Scroll(y) => Some(y),
                Event::Press(PadPress::Navigate(PadButton::Up)) => Some(-68.),
                Event::Press(PadPress::Navigate(PadButton::Down)) => Some(68.),
                _ => None,
            };
            if let Some(y) = scroll {
                return scrollable::scroll_by(
                    scrollable::Id::new(TIP),
                    scrollable::AbsoluteOffset { x: 0., y },
                );
            }
        }
        let doc = &self.log.world.fields["bags"];
        let after = before.step(event, doc);
        if !after.active() {
            self.leave_home_bags();
            return self.focus_page();
        }
        if !before.active() {
            self.dashboard.editor.dismiss();
            if let Some(controls) = &mut self.controls {
                controls.clear_touch_placement();
            }
        }
        let mut task = focus::set("home-bags");
        if after.open() != before.open() || after.selected() != before.selected() {
            let x = after.selected().map_or(0., |item| {
                let cells = items(doc, u64::from(item.slot.bag));
                let index = cells.iter().position(|&i| i == item).unwrap_or_default();
                index as f32 / cells.len().saturating_sub(1).max(1) as f32
            });
            task = task.chain(scrollable::snap_to(
                scrollable::Id::new(STRIP),
                scrollable::RelativeOffset { x, y: 0. },
            ));
        }
        self.set_bag_cursor(after);
        self.sync_home_bags();
        task
    }
}

impl Dashboard {
    pub(super) fn bag_strip(
        &self,
        doc: &Value,
        scale: f32,
        display: controller::Display,
        preview: bool,
    ) -> Element<'_, Message> {
        let cursor = if preview { Cursor::Idle } else { self.bags };
        let side = scale * REST_FACE_SIZE;
        let bags = inventory(doc);
        let mut strip = Row::new().spacing(8. * scale).align_y(Alignment::Center);
        let cell = |picture: Element<'static, Message>,
                    count: Option<u64>,
                    edge: Color,
                    selected: bool| {
            let count = count.map(|n| {
                container(
                    container(text(n.to_string()).size(21. * scale).color(Color::WHITE))
                        .padding([0., 4. * scale])
                        .style(|_| {
                            container::Style::default()
                                .background(Color::from_rgba(0., 0., 0., 0.8))
                        }),
                )
                .align_right(Fill)
                .align_bottom(Fill)
            });
            button(stack![container(picture).center_x(Fill).center_y(Fill)].push_maybe(count))
                .width(side)
                .height(side)
                .padding(5. * scale)
                .style(move |theme, status| {
                    let colors = skin::colors(theme);
                    let lit = selected || status == button::Status::Hovered;
                    button::Style {
                        text_color: colors.text,
                        background: Some(if lit { colors.selected } else { colors.ink }.into()),
                        border: iced::border::rounded(7. * scale)
                            .width(if lit { 4. * scale } else { 2. * scale })
                            .color(if lit { colors.accent } else { edge }),
                        ..Default::default()
                    }
                })
        };
        for (&id, bag) in &bags {
            if cursor.open().is_some_and(|open| open != id) {
                continue;
            }
            let info = bag.info.unwrap_or(&Value::Null);
            let face = file_id(&info["icon"])
                .and_then(|id| self.icons.get(id))
                .or_else(|| self.art.get("bags").cloned())
                .map_or_else(
                    || room_glyph("bags", side * 0.74, true).into(),
                    |art| image(art).width(Fill).height(Fill).into(),
                );
            let selected = cursor.open() == Some(id) || cursor == Cursor::Bag(id);
            let tile = cell(
                face,
                number(&info["free"], 0, 240),
                super::FRAME_EDGE,
                selected,
            );
            let name =
                (cursor == Cursor::Bag(id) || cursor == Cursor::Open(id)).then_some("home-bags");
            strip = strip.push(focus::button_with_id(tile, Event::Bag(id).into(), name));
        }
        let mut caption = tr("Bags").to_owned();
        if bags.is_empty() {
            strip = strip.push(room_glyph("bags", side * 0.76, true));
            caption = tr("Waiting for your bags").to_owned();
        }
        if let Some(bag) = cursor.open().and_then(|id| bags.get(&id)) {
            let mut cells = Row::new().spacing(6. * scale);
            let mut entries = bag.contents().peekable();
            let empty = entries.peek().is_none();
            for (item, row) in entries {
                let name = item_name(row);
                let face = file_id(&row["icon"])
                    .and_then(|id| self.icons.get(id))
                    .map_or_else(
                        || text(name.clone()).size(19. * scale).center().into(),
                        |art| image(art).width(Fill).height(Fill).into(),
                    );
                let edge = number(&row["quality"], 0, 8).map_or(super::FRAME_EDGE, |q| {
                    rooms::color(rooms::ITEM_QUALITY[q as usize])
                });
                let selected = cursor.selected() == Some(item);
                let tile = cell(
                    face,
                    row["count"].as_u64().filter(|&n| n > 1),
                    edge,
                    selected,
                );
                cells = cells.push(tile.on_press(Event::Select(item).into()));
                if selected {
                    caption = name;
                }
            }
            if empty {
                strip = strip.push(text(tr("Empty")).size(22. * scale));
            } else {
                strip = strip.push(
                    scrollable::Scrollable::with_direction(
                        cells,
                        scrollable::Direction::Horizontal(
                            scrollable::Scrollbar::new()
                                .width(4. * scale)
                                .scroller_width(4. * scale),
                        ),
                    )
                    .id(scrollable::Id::new(STRIP))
                    .width(Fill)
                    .height(side + 5. * scale),
                );
            }
        }
        let hint = |face, label: &'static str, press| {
            let badge = display.command_badge(face);
            flat_button(
                row![
                    text(badge.symbol).color(badge.ink).size(22. * scale),
                    text(tr(label)).size(20. * scale)
                ]
                .spacing(6. * scale)
                .align_y(Alignment::Center),
            )
            .padding([1. * scale, 8. * scale])
            .on_press(Event::Press(press).into())
        };
        let mut hints = row![
            text(caption)
                .size(21. * scale)
                .width(Fill)
                .wrapping(text::Wrapping::None)
        ]
        .align_y(Alignment::Center)
        .spacing(6. * scale);
        if cursor.selected().is_some() {
            hints = hints.push(hint(
                Face::Y,
                if cursor.tooltip().is_some() {
                    "Close"
                } else {
                    "Tooltip"
                },
                PadPress::FaceTop,
            ));
        } else if cursor.active() {
            hints = hints.push(hint(
                Face::A,
                if cursor.open().is_some() {
                    "Close"
                } else {
                    "Open"
                },
                PadPress::Navigate(PadButton::Accept),
            ));
        }
        if cursor.active() {
            hints = hints.push(hint(Face::B, "Back", PadPress::Navigate(PadButton::Back)));
        }
        container(column![strip.height(side + 5. * scale), hints].spacing(4. * scale))
            .width(Fill)
            .height(HEIGHT * scale)
            .padding([6. * scale, 12. * scale])
            .style(|theme| framed(theme, skin::PANEL))
            .into()
    }
}

fn item_name(row: &Value) -> String {
    rooms::or(word(&row["name"]), || tr("Unknown item").to_owned())
}

pub(super) fn tooltip(
    fields: &Value,
    item: Item,
    scale: f32,
    height: f32,
    bottom: f32,
) -> Element<'static, Message> {
    let doc = &fields["bags"];
    let row = item.slot.item(doc).unwrap_or(&Value::Null);
    let kept = &fields["bagsctl"]["tip"];
    let tip = item
        .home_tip(doc)
        .into_iter()
        .chain(item.matches_tip(kept).then_some(kept))
        .find(|tip| {
            tip["loading"] != true
                && tip["lines"]
                    .as_array()
                    .is_some_and(|lines| !lines.is_empty())
        })
        .unwrap_or(&Value::Null);
    let size = 23. * scale;
    let mut body = column![]
        .spacing(4. * scale)
        .padding(iced::Padding::default().right(16.));
    if !tip.is_null() {
        for line in rooms::rows(&tip["lines"], 96) {
            body = body.push_maybe(rooms::tooltip_line(line, size));
        }
    } else {
        body = body.push(text(item_name(row)).size(size).color(skin::GOLD));
        for key in ["itype", "isub"] {
            let value = word(&row[key]);
            if !value.is_empty() {
                body = body.push(text(value).size(size));
            }
        }
        if let Some(count) = row["count"].as_u64().filter(|&n| n > 1) {
            body = body.push(
                text(crate::localization::tr_format(
                    "Stack of {count}",
                    &[("count", &count)],
                ))
                .size(size),
            );
        }
    }
    for line in compare::changes(tip, row, &fields["equipped"]) {
        body = body.push_maybe(rooms::tooltip_line(&line, size));
    }
    let panel = container(scrollable(body).id(scrollable::Id::new(TIP)))
        .width(630. * scale)
        .max_height((height * 0.56).min(height - bottom - 12.) * scale)
        .style(|theme| framed(theme, Color::from_rgb8(19, 17, 26)))
        .padding(18. * scale);
    let layer = container(opaque(panel))
        .center_x(Fill)
        .align_bottom(Fill)
        .padding(iced::Padding::default().bottom(bottom * scale));
    mouse_area(layer)
        .on_scroll(|delta| {
            Event::Scroll(match delta {
                mouse::ScrollDelta::Lines { y, .. } => -y * 60.,
                mouse::ScrollDelta::Pixels { y, .. } => -y,
            })
            .into()
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Cursor::*;
    use PadButton::{Back, Left, Right};
    use PadPress::{FaceTop, Navigate, PageLeft, PageRight};
    use serde_json::json;

    fn bags() -> Value {
        json!({"bags":[{"bag":0,"slots":8},{"bag":1,"slots":4},{"bag":3,"slots":4}],
               "items":[{"bag":0,"slot":6,"id":101},{"bag":0,"slot":2,"id":101,"count":2},
                        {"bag":3,"slot":1,"id":102}]})
    }

    #[test]
    fn touch_and_controller_share_one_bag_and_back_releases_each_layer() {
        let doc = bags();
        let press = |cursor: Cursor, key| cursor.step(Event::Press(key), &doc);
        let first = Item::parse(&doc["items"][1]).unwrap();
        let second = Item::parse(&doc["items"][0]).unwrap();
        let third = Item::parse(&doc["items"][2]).unwrap();
        let open = Idle.step(Event::Bag(0), &doc);
        assert_eq!(open, Open(0));
        assert_eq!(open.step(Event::Select(third), &doc), open);
        let selected = open.step(Event::Select(first), &doc);
        assert_eq!(press(open, Navigate(Right)), selected);
        let tip = press(selected, FaceTop);
        assert_eq!(tip.tooltip(), Some(first));
        assert_eq!(press(tip, FaceTop), selected);
        assert_eq!(press(tip, Navigate(Right)), Selected(second));
        assert_eq!(press(tip, Navigate(Left)), open);
        assert_eq!(press(tip, PageRight), Open(1));
        assert_eq!(press(Open(1), PageRight), Selected(third));
        assert_eq!(press(Selected(third), PageLeft), Open(1));
        assert_eq!(press(tip, Navigate(Back)), selected);
        assert_eq!(press(selected, Navigate(Back)), Bag(0));
        assert_eq!(press(Bag(0), Navigate(Back)), Idle);
    }

    #[test]
    fn refresh_tracks_stack_count_but_never_a_replaced_or_ambiguous_slot() {
        let mut doc = bags();
        let item = Item::parse(&doc["items"][1]).unwrap();
        let tip = Tip { item, asked: true };
        doc["items"][1]["count"] = json!(3);
        assert_eq!(tip.sync(&doc).tooltip(), Item::parse(&doc["items"][1]));
        doc["htip"] = json!({"bag":0,"slot":2,"id":101,"tip":{"key":"bag 0 6 101"}});
        assert!(item.home_tip(&doc).is_none());
        doc["items"][1]["id"] = json!(103);
        assert_eq!(tip.sync(&doc), Open(0));
        doc["items"][0]["slot"] = json!(2);
        assert_eq!(tip.sync(&doc), Open(0));
        assert!(items(&doc, 0).is_empty());
        assert_eq!(tip.sync(&Value::Null), Idle);
    }
}

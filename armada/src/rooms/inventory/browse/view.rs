use super::*;
use crate::rooms::{collection_style as style, search};
use iced::widget::{button, column};
use iced::{Degrees, Shadow, color, gradient::Linear};

const CLOSE: Message = Message::BagBrowse(Event::Show(Sheet::Items));

pub(in crate::rooms) fn page<'a>(
    fields: &'a Value,
    art: &Art,
    state: &'a BagState,
    controls: Option<&'a InputControls>,
    display: controller::Display,
    animate: bool,
) -> Pane<'a> {
    let actions = BagActions::new(fields, controls);
    if game_owns_view(&actions) {
        return bags(fields, art, state, controls, display).page();
    }
    let browser = &state.browse;
    if browser.sheet == Sheet::Options {
        return bags(fields, art, state, controls, display).page();
    }
    let spread = Spread::new(state, &actions);
    match browser.sheet {
        Sheet::Filter(group) => return filters(&spread, group, state),
        Sheet::Inspect(key) => {
            let Some(entry) = spread.entries.iter().find(|e| e.key == key) else {
                return panel(
                    column![
                        note(tr("The item is no longer in that slot.")),
                        press(action(text(tr("Close")), false), CLOSE)
                    ]
                    .spacing(8),
                )
                .into();
            };
            let card = item_card(&actions, entry.item, CLOSE, display)
                .push(note(entry.place()))
                .push_maybe(actions.status().map(note));
            return surface(
                row![entry.icon(art, Icon::Inspect), pane_scroll(card)].spacing(18),
                Surface::Detail,
            )
            .into();
        }
        _ => {}
    }
    let doc = actions.doc;
    let bar = row![
        state.search.field(tr("Search"), false),
        press(
            action(text(tr("Clear")).size(14), false),
            Message::Search(search::Event::Clear),
        )
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if state.search.is_open() {
        let mut results = column![].spacing(5);
        if spread.entries.is_empty() {
            results = results.push(note(tr("No items match your search.")));
        }
        for entry in &spread.entries {
            results = results.push(container(entry.tile(art, true, false)).height(60));
        }
        return column![bar, pane_scroll(results)]
            .spacing(6)
            .height(Fill)
            .into();
    }
    let pager = spread.pager(
        browser.filter,
        display.glyphs,
        !browser.details && spread.selected().is_some(),
    );
    let content: Pane<'_> = if let Some(entry) = spread.selected() {
        let grid = spread.grid(art, browser.details, animate);
        if browser.details {
            column![grid, pager].height(Fill).into()
        } else {
            let side = column![entry.preview(art), container(pager).padding([0, 12])]
                .width(Length::FillPortion(49))
                .height(Fill);
            row![grid, side].height(Fill).into()
        }
    } else {
        let label = if !doc["items"].is_array() {
            "Waiting for your bags"
        } else if !state.search.query().trim().is_empty() {
            "No items match your search."
        } else if browser.filter != Group::All {
            "No items match this filter."
        } else if !state.closed.is_empty()
            && inventory(doc).keys().all(|id| state.closed.contains(id))
        {
            "All bags closed"
        } else {
            "No bag items"
        };
        column![container(note(tr(label))).center(Fill), pager]
            .height(Fill)
            .into()
    };
    column![]
        .push_maybe((!state.search.query().trim().is_empty()).then_some(bar))
        .push(content)
        .push_maybe(
            (controls.is_some() || fields["bagsctl"].is_object())
                .then(|| actions.status())
                .flatten()
                .map(|line| container(note(line)).center_x(Fill)),
        )
        .spacing(7)
        .height(Fill)
        .into()
}

fn filters<'a>(spread: &Spread<'_>, group: Group, state: &'a BagState) -> Pane<'a> {
    let focus = spread
        .groups
        .iter()
        .find(|&&(g, _)| g == group)
        .map_or(Group::All, |&(g, _)| g);
    let mut choices = column![heading(tr("Item types"))].height(Fill);
    for pair in spread.groups.chunks(2) {
        let mut line = row![].height(Fill);
        for &(g, n) in pair {
            let selected = g == focus;
            let label = row![
                container(style::title(g.label(), 22.5, color!(0xffedc2))).width(Fill),
                style::label(n.to_string(), 16.).color(color!(0xd4c2a0)),
            ]
            .align_y(Alignment::Center);
            line = line.push(press(style::tile(label, selected), Event::Apply(g).into()));
        }
        if pair.len() == 1 {
            line = line.push(Space::with_width(Fill));
        }
        choices = choices.push(line);
    }
    choices = choices.push(state.search.field(tr("Search"), false));
    container(choices).center(Fill).padding(8).into()
}

impl Spread<'_> {
    fn pager<'a>(&self, group: Group, glyphs: Glyphs, stacked: bool) -> Pane<'a> {
        let turn = |next| {
            self.turn(next)
                .map(|key| (String::new(), Event::Select(key).into()))
        };
        style::Pager {
            keys: glyphs.shoulders().1,
            turns: [turn(false), turn(true)],
            filter: group.label(),
            open: Some(Event::Show(Sheet::Filter(group)).into()),
            page: self.page(),
            total: self.entries.len(),
        }
        .view(stacked)
    }

    fn grid<'a>(&self, art: &Art, details: bool, animate: bool) -> Pane<'a> {
        let page = self.page();
        let gap = if details { 0. } else { 3.5 };
        let mut grid = column![].spacing(gap).height(Fill);
        for row_index in 0..ROWS {
            let mut line = row![].spacing(gap).height(Fill);
            for col in 0..self.cols {
                let index = page.start + row_index * self.cols + col;
                if let Some(entry) = self.entries.get(index) {
                    line = line.push(entry.tile(art, details, self.index == index));
                } else {
                    line = line.push(Space::new(Fill, Fill));
                }
            }
            grid = grid.push(line);
        }
        let grid =
            crate::companion::collection_grid(grid, self.index, page.start, self.cols, animate);
        if details {
            style::sheet(grid)
        } else {
            let field = container(grid)
                .width(Fill)
                .height(Fill)
                .max_width(390)
                .max_height(390);
            container(field)
                .center_y(Fill)
                .width(Length::FillPortion(51))
                .align_x(Alignment::Center)
                .padding(iced::Padding::new(8.).right(13.).bottom(9.))
                .style(|_| {
                    container::background(
                        Linear::new(Degrees(110.))
                            .add_stop(0., color!(0x211915, 0.89))
                            .add_stop(1., color!(0x140e0d, 0.71)),
                    )
                })
                .into()
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Icon {
    Slot { selected: bool },
    Row,
    Preview,
    Inspect,
}

impl Entry<'_> {
    fn name(&self) -> String {
        or(word(&self.item["name"]), || tr("Unknown item").into())
    }

    fn bag_name(&self) -> String {
        bag_name(self.key.0, self.bag.unwrap_or(&Value::Null))
    }

    fn place(&self) -> String {
        joined([
            self.bag_name(),
            tr_format("Slot {slot}", &[("slot", &self.key.1)]),
        ])
    }

    fn quality(&self) -> Option<usize> {
        number(&self.item["quality"], 0, 8).map(|q| q as usize)
    }

    fn tint(&self) -> Color {
        match self.quality() {
            Some(1) => color!(0xfff3d6),
            Some(2) => color("#7eed78"),
            Some(3) => color("#6dbaff"),
            Some(4) => color("#cf8fff"),
            Some(q) => color(ITEM_QUALITY[q]),
            None if is_quest(self.item) => color!(0xffdb60),
            None => INK,
        }
    }

    fn icon<'a>(&self, art: &Art, kind: Icon) -> Pane<'a> {
        let size = match kind {
            Icon::Row => 44,
            Icon::Slot { .. } => 76,
            Icon::Preview => 73,
            Icon::Inspect => 86,
        };
        let tint = self.tint();
        let rim = match kind {
            Icon::Slot { selected: true } => color!(0xfffacb),
            Icon::Slot { selected: false } | Icon::Row => Color::from_rgb(
                tint.r * 0.5 + 0.14,
                tint.g * 0.5 + 0.10,
                tint.b * 0.5 + 0.07,
            ),
            _ => tint,
        };
        let icon: Pane<'a> = if let Some(icon) = art.icon(icon_id(&self.item["icon"])) {
            container(image(skin::icon::tinted(icon, rim)))
                .max_width(size)
                .max_height(size)
                .into()
        } else {
            container(
                text(self.name())
                    .size(13)
                    .wrapping(text::Wrapping::WordOrGlyph),
            )
            .center(size)
            .clip(true)
            .into()
        };
        let mut layers = stack![icon];
        if kind != Icon::Preview
            && let Some(n) = count(&self.item["count"]).filter(|&n| n > 1)
        {
            layers = layers.push(
                container(stack_count(n))
                    .align_right(Fill)
                    .align_bottom(Fill),
            );
        }
        if is_quest(self.item) {
            layers = layers.push(container(heading("!").size(18)).padding([0, 3]));
            if quest_marked(self.item) {
                layers = layers.push(quest_dot());
            }
        }
        let face = container(layers);
        match kind {
            Icon::Slot { selected: true } => face.padding(1.5).style(|_| {
                container::Style::default()
                    .background(color!(0xffcc53))
                    .border(iced::border::rounded(8).width(1).color(color!(0xfffacb)))
                    .shadow(Shadow {
                        color: color!(0xffaf3d),
                        blur_radius: 13.,
                        ..Default::default()
                    })
            }),
            Icon::Preview => face.padding(3).style(|_| {
                container::Style::default()
                    .background(color!(0x25170b))
                    .border(iced::border::rounded(13).width(1).color(color!(0xae8855)))
                    .shadow(Shadow {
                        color: color!(0xe9984b, 0.4),
                        blur_radius: 21.,
                        ..Default::default()
                    })
            }),
            _ => face.style(style::token),
        }
        .into()
    }

    fn tile<'a>(&self, art: &Art, details: bool, selected: bool) -> Pane<'a> {
        let event = if selected {
            Event::Show(Sheet::Inspect(self.key))
        } else {
            Event::Select(self.key)
        };
        let tile = if details {
            let subtitle = joined([self.group.label().to_owned(), self.bag_name()]);
            let words = column![
                style::title(&self.name(), 20.3, self.tint()),
                style::shadowed(|| style::label(&subtitle, 13.4), color!(0xeadcc6)),
            ]
            .spacing(1.5)
            .width(Fill);
            let face = row![self.icon(art, Icon::Row), words]
                .align_y(Alignment::Center)
                .spacing(10);
            style::tile(face, selected)
        } else {
            let icon = self.icon(art, Icon::Slot { selected });
            button(container(icon).center(Fill))
                .width(Fill)
                .height(Fill)
                .padding(if selected { 0. } else { 2.5 })
                .style(|_, status| button::Style {
                    background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                        .then(|| color!(0xffd58a, 0.28).into()),
                    border: iced::border::rounded(8),
                    text_color: INK,
                    ..Default::default()
                })
        };
        press(tile, event.into())
    }

    fn preview<'a>(&self, art: &Art) -> Pane<'a> {
        let quality = self.quality().map_or("", |q| {
            tr([
                "Poor",
                "Common",
                "Uncommon",
                "Rare",
                "Epic",
                "Legendary",
                "Artifact",
                "Heirloom",
                "WoW Token",
            ][q])
        });
        let caption = joined([quality.to_owned(), self.group.label().into()]);
        let description = or(word(&self.item["desc"]), || {
            joined([word(&self.item["itype"]), word(&self.item["isub"])])
        });
        let info = joined([item_level(self.item), stack_size(self.item)]);
        let name = self.name();
        let place = self.place();
        let body = column![
            container(self.icon(art, Icon::Preview)).padding(iced::padding::bottom(4)),
            style::shadowed(
                || text(name.clone())
                    .font(skin::BOOK)
                    .size(26.3)
                    .line_height(1.05)
                    .width(Fill)
                    .center(),
                self.tint()
            ),
            style::shadowed(
                || style::label(&caption, 13.9).font(style::SEMIBOLD),
                color!(0xe5c999)
            ),
        ]
        .push_maybe((!description.is_empty()).then(|| {
            container(style::shadowed(
                || {
                    text(description.clone())
                        .font(style::MEDIUM)
                        .size(16.65)
                        .width(Fill)
                        .center()
                },
                color!(0xfff1da),
            ))
            .max_width(271)
            .max_height(65)
            .clip(true)
        }))
        .push_maybe(
            (!info.is_empty())
                .then(|| style::shadowed(|| style::label(&info, 16.65), color!(0xfff1da))),
        )
        .push(style::shadowed(
            || style::label(&place, 13.4),
            color!(0xd7c4ac),
        ))
        .align_x(Alignment::Center)
        .spacing(7);
        press(
            button(container(body).center(Fill))
                .padding(iced::Padding::new(12.).bottom(0.))
                .width(Fill)
                .height(Fill)
                .clip(true)
                .style(|theme, status| button::Style {
                    text_color: skin::colors(theme).text,
                    background: (status == button::Status::Hovered)
                        .then(|| skin::colors(theme).raised.into()),
                    ..Default::default()
                }),
            Event::Show(Sheet::Inspect(self.key)).into(),
        )
    }
}

fn stack_count<'a>(count: u64) -> Pane<'a> {
    let number = || {
        style::label(count.to_string(), 16.)
            .font(iced::Font {
                weight: iced::font::Weight::ExtraBold,
                ..iced::Font::DEFAULT
            })
            .line_height(1.)
    };
    let outline = |left, top| {
        container(number().color(Color::BLACK)).padding(iced::Padding {
            left,
            top,
            right: 2. - left,
            bottom: 2. - top,
        })
    };
    stack![
        outline(1., 2.),
        outline(1., 0.),
        outline(0., 1.),
        outline(2., 1.),
        container(number().color(Color::WHITE)).padding(1),
    ]
    .into()
}

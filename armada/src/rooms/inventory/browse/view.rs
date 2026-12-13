use super::*;
use crate::companion::focus;
use crate::rooms::{collection_style as style, search};
use iced::widget::{button, column};
use iced::{Degrees, Shadow, color, gradient::Linear};

const CLOSE: Message = Message::BagBrowse(Event::Show(Sheet::Items));

impl RoomState {
    pub(crate) fn space_bags<'a>(
        &self,
        space: &SpaceWindow,
        fields: &Value,
        assets: &std::path::Path,
        glyphs: Glyphs,
        animate: bool,
    ) -> Pane<'a> {
        let spread = Spread::space(space, fields);
        let Some(entry) = spread.selected() else {
            return container(note(tr("No items to delete.")))
                .center(Fill)
                .into();
        };
        let art = self.art(assets);
        let select = |index| space.look(index).map(Message::SpaceLook);
        let grid = spread.grid(&art, false, animate, space.current.is_some(), select);
        let pager = spread.pager(None, glyphs, true, select);
        let preview = if space.current.is_some() {
            entry.preview(&art, None)
        } else {
            container(note(tr("Select an item"))).center(Fill).into()
        };
        overview(grid, preview, pager)
    }
}

fn overview<'a>(grid: Pane<'a>, preview: Pane<'a>, pager: Pane<'a>) -> Pane<'a> {
    let side = column![preview, container(pager).padding([0, 12])]
        .width(Length::FillPortion(49))
        .height(Fill);
    row![grid, side].height(Fill).into()
}

pub(in crate::rooms) fn page<'a>(
    fields: &'a Value,
    art: &Art,
    state: &'a BagState,
    controls: Option<&'a InputControls>,
    display: controller::Display,
    animate: bool,
) -> Pane<'a> {
    let actions = BagActions::new(fields, controls);
    if let Some(bulk) = actions.disenchant(art, display) {
        return bulk;
    }
    if let Some(dialog) = actions.dialog() {
        let card = column![]
            .push_maybe(
                state
                    .search
                    .is_open()
                    .then(|| state.search.field(tr("Search"), false)),
            )
            .push(dialog)
            .push_maybe(actions.status().map(note))
            .spacing(10);
        return surface(pane_scroll(card), Surface::Detail).into();
    }
    if actions.trash_active() || actions.carrying() {
        let spread = Spread::slots(&actions);
        let current = spread
            .selected()
            .filter(|e| Some(e.key) == live_key(&actions));
        let select = |index: usize| {
            let key = spread.entries[index].key;
            if Some(key) == live_key(&actions) {
                actions.slot_action()
            } else {
                actions.select(key.0, key.1)
            }
        };
        let grid = spread.grid(art, false, animate, current.is_some(), select);
        let pager = spread.pager(None, display.glyphs, true, select);
        let preview = match current {
            Some(entry) => entry.preview(art, None),
            None => container(note(tr("Select an item"))).center(Fill).into(),
        };
        let bar = if actions.carrying() {
            row![
                heading(tr("Move item")).width(Fill),
                actions.button("Cancel", Action::Drop)
            ]
        } else {
            row![
                heading(tr("Destroy mode")).width(Fill),
                actions.button("Suggested", Action::Suggested),
                actions.trash_button(display)
            ]
        };
        return column![
            bar.spacing(8).align_y(Alignment::Center),
            overview(grid, preview, pager)
        ]
        .push_maybe(actions.status().map(note))
        .spacing(6)
        .height(Fill)
        .into();
    }
    let browser = &state.browse;
    let spread = Spread::new(state, &actions);
    match browser.sheet {
        Sheet::Filter(group) => return filters(&spread, group, state),
        Sheet::Options { item, focus, .. } => {
            let entry = item.and_then(|s| spread.matching(s));
            let options = options(browser, &actions, entry);
            let mut menu = column![
                row![
                    heading(tr("Options")).width(Fill),
                    press(action(text(tr("Back")), false), CLOSE)
                ]
                .align_y(Alignment::Center),
            ]
            .height(Fill)
            .spacing(6);
            for (row_index, pair) in options.chunks(2).enumerate() {
                let mut line = row![].spacing(5).height(Fill);
                for (offset, choice) in pair.iter().enumerate() {
                    let enabled = choice.message.is_some();
                    let label =
                        style::title(tr(choice.label), 20., if enabled { INK } else { MUTED });
                    let face = style::tile(label, row_index * 2 + offset == focus);
                    let control: Pane<'a> = match choice.message.clone() {
                        Some(message) => focus::confirm_button(face, message),
                        None => face.into(),
                    };
                    line = line.push(control);
                }
                if pair.len() == 1 {
                    line = line.push(Space::with_width(Fill));
                }
                menu = menu.push(line);
            }
            let preview = match entry {
                Some(entry) => entry.preview(art, Some(entry.inspect())),
                None if item.is_some() => {
                    container(note(tr("The item is no longer in that slot.")))
                        .center(Fill)
                        .into()
                }
                None => container(note(tr("No bag items"))).center(Fill).into(),
            };
            return column![
                row![
                    container(preview).width(Length::FillPortion(44)),
                    menu.width(Length::FillPortion(56))
                ]
                .spacing(12)
                .height(Fill),
            ]
            .push_maybe(actions.status().map(note))
            .spacing(6)
            .height(Fill)
            .into();
        }
        Sheet::Inspect(selected) => {
            let Some(entry) = spread.matching(selected) else {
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
            results = results
                .push(container(entry.tile(art, true, false, Some(entry.select()))).height(60));
        }
        return column![bar, pane_scroll(results)]
            .spacing(6)
            .height(Fill)
            .into();
    }
    let pager = spread.pager(
        Some(browser.filter),
        display.glyphs,
        !browser.details && spread.selected().is_some(),
        |i| Some(spread.entries[i].select()),
    );
    let content: Pane<'_> = if let Some(entry) = spread.selected() {
        let grid = spread.grid(art, browser.details, animate, true, |i| {
            Some(if i == spread.index {
                spread.entries[i].inspect()
            } else {
                spread.entries[i].select()
            })
        });
        if browser.details {
            column![grid, pager].height(Fill).into()
        } else {
            overview(grid, entry.preview(art, Some(entry.inspect())), pager)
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
    fn pager<'a>(
        &self,
        group: Option<Group>,
        glyphs: Glyphs,
        stacked: bool,
        select: impl Fn(usize) -> Option<Message>,
    ) -> Pane<'a> {
        let turn = |next| {
            self.turn(next)
                .and_then(&select)
                .map(|message| (String::new(), message))
        };
        style::Pager {
            glyphs,
            turns: [turn(false), turn(true)],
            filter: group.unwrap_or_default().label(),
            open: group.map(|group| Event::Show(Sheet::Filter(group)).into()),
            page: self.page(),
            total: self.entries.len(),
        }
        .view(stacked)
    }

    fn grid<'a>(
        &self,
        art: &Art,
        details: bool,
        animate: bool,
        focused: bool,
        select: impl Fn(usize) -> Option<Message>,
    ) -> Pane<'a> {
        let page = self.page();
        let gap = if details { 0. } else { 3.5 };
        let mut grid = column![].spacing(gap).height(Fill);
        for row_index in 0..ROWS {
            let mut line = row![].spacing(gap).height(Fill);
            for col in 0..self.cols {
                let index = page.start + row_index * self.cols + col;
                if let Some(entry) = self.entries.get(index) {
                    line = line.push(entry.tile(
                        art,
                        details,
                        focused && self.index == index,
                        select(index),
                    ));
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
    Slot,
    Row,
    Preview,
    Inspect,
}

impl Entry<'_> {
    fn name(&self) -> String {
        if self.item.is_null() {
            return tr("Empty slot").into();
        }
        or(word(&self.item["name"]), || {
            or(word(&self.metadata["name"]), || tr("Unknown item").into())
        })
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
            None if is_quest(self.metadata) => color!(0xffdb60),
            None => INK,
        }
    }

    fn icon<'a>(&self, art: &Art, kind: Icon) -> Pane<'a> {
        let size = match kind {
            Icon::Row => 44,
            Icon::Slot => 76,
            Icon::Preview => 73,
            Icon::Inspect => 86,
        };
        let tint = self.tint();
        let rim = match kind {
            Icon::Slot | Icon::Row => Color::from_rgb(
                tint.r * 0.5 + 0.14,
                tint.g * 0.5 + 0.10,
                tint.b * 0.5 + 0.07,
            ),
            _ => tint,
        };
        let id = icon_id(&self.item["icon"]).or_else(|| icon_id(&self.metadata["icon"]));
        let icon: Pane<'a> = if self.item.is_null() {
            Space::new(size, size).into()
        } else if let Some(icon) = art.bag_icon(id, rim) {
            container(image(icon))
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
        if is_quest(self.metadata) {
            layers = layers.push(container(heading("!").size(18)).padding([0, 3]));
            if quest_marked(self.metadata) {
                layers = layers.push(quest_dot());
            }
        }
        let face = container(layers);
        match kind {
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

    fn inspect(&self) -> Message {
        Event::Show(Sheet::Inspect(self.selection())).into()
    }

    fn select(&self) -> Message {
        Event::Select(self.key).into()
    }

    fn tile<'a>(
        &self,
        art: &Art,
        details: bool,
        selected: bool,
        event: Option<Message>,
    ) -> Pane<'a> {
        let tile = if details {
            let subtitle = joined([Group::of(self.metadata).label().to_owned(), self.bag_name()]);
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
            let icon = self.icon(art, Icon::Slot);
            button(container(icon).center(Fill))
                .width(Fill)
                .height(Fill)
                .padding(2.5)
                .style(move |_, status| {
                    if selected {
                        return button::Style {
                            border: focus::border().rounded(8),
                            ..focus::style()
                        };
                    }
                    button::Style {
                        background: matches!(
                            status,
                            button::Status::Hovered | button::Status::Pressed
                        )
                        .then(|| color!(0xffd58a, 0.28).into()),
                        border: iced::border::rounded(8),
                        text_color: INK,
                        ..Default::default()
                    }
                })
        };
        match event {
            Some(message) => focus::confirm_button(tile, message),
            None => tile.into(),
        }
    }

    fn preview<'a>(&self, art: &Art, event: Option<Message>) -> Pane<'a> {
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
        let caption = if self.item.is_null() {
            String::new()
        } else {
            joined([quality.to_owned(), Group::of(self.metadata).label().into()])
        };
        let description = or(word(&self.metadata["desc"]), || {
            joined([word(&self.metadata["itype"]), word(&self.metadata["isub"])])
        });
        let info = joined([item_level(self.metadata), stack_size(self.item)]);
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
        let face = button(container(body).center(Fill))
            .padding(iced::Padding::new(12.).bottom(0.))
            .width(Fill)
            .height(Fill)
            .clip(true)
            .style(|theme, status| button::Style {
                text_color: skin::colors(theme).text,
                background: (status == button::Status::Hovered)
                    .then(|| skin::colors(theme).raised.into()),
                ..Default::default()
            });
        match event {
            Some(message) => focus::confirm_button(face, message),
            None => face.into(),
        }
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

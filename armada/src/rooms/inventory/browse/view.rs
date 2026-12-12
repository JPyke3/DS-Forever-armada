use super::*;
use crate::rooms::{coin_text, search};
use iced::widget::{button, column};

const CLOSE: Message = Message::BagBrowse(Event::Show(Sheet::Items));

pub(in crate::rooms) fn page<'a>(
    fields: &'a Value,
    art: &Art,
    state: &'a BagState,
    controls: Option<&'a InputControls>,
    glyphs: Glyphs,
) -> Pane<'a> {
    let actions = BagActions::new(fields, controls);
    if game_owns_view(&actions) {
        return bags(fields, art, state, controls).page();
    }
    let browser = &state.browse;
    if browser.sheet == Sheet::Options {
        return column![
            press(action(text(tr("Back to items")).size(15), false), CLOSE),
            bags(fields, art, state, controls).page(),
        ]
        .spacing(5)
        .height(Fill)
        .into();
    }
    let spread = Spread::new(state, &actions);
    match browser.sheet {
        Sheet::Filter(group) => return filters(&spread, group, browser.details, glyphs),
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
            let card = item_card(&actions, entry.item, CLOSE)
                .push(note(entry.place()))
                .push_maybe(actions.status().map(note))
                .push(options(glyphs));
            return surface(
                row![
                    container(entry.icon(art)).width(86).height(86),
                    pane_scroll(card)
                ]
                .spacing(18),
                Surface::Detail,
            )
            .into();
        }
        _ => {}
    }
    let doc = actions.doc;
    let mut bar = row![].spacing(8).align_y(Alignment::Center);
    if let (Some(free), Some(total)) = (count(&doc["free"]), count(&doc["total"]))
        && free <= total
    {
        bar = bar.push(note(tr_format(
            "{free} free of {total}",
            &[("free", &free), ("total", &total)],
        )));
    }
    if let Some(copper) = count(&doc["money"]).filter(|&c| c > 0) {
        bar = bar.push(note(coin_text(copper)).color(GOLD));
    }
    bar = bar
        .push(state.search.field(tr("Search"), false))
        .push_maybe((!state.search.query().is_empty()).then(|| {
            press(
                action(text(tr("Clear")).size(14), false),
                Message::Search(search::Event::Clear),
            )
        }))
        .push(press(
            action(text(layout_label(browser.details)).size(15), false),
            Event::Layout.into(),
        ))
        .push(options(glyphs));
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
    let pager = spread.pager(browser.filter, glyphs);
    let content: Pane<'_> = if let Some(entry) = spread.selected() {
        let grid = spread.grid(art, browser.details);
        if browser.details {
            column![grid, pager].spacing(6).height(Fill).into()
        } else {
            let side = column![entry.preview(art, glyphs), pager]
                .spacing(7)
                .height(Fill);
            row![container(grid).center(Fill), surface(side, Surface::Detail),]
                .height(Fill)
                .spacing(10)
                .into()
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
    column![bar, content]
        .push_maybe(
            actions
                .status()
                .map(|line| container(note(line)).center_x(Fill)),
        )
        .spacing(7)
        .height(Fill)
        .into()
}

fn command<'a>(glyphs: Glyphs, face: Face, caption: &'static str) -> Pane<'a> {
    let badge = glyphs.badge(face);
    row![
        text(badge.symbol).color(badge.ink).size(16),
        text(tr(caption)).size(15),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

fn options<'a>(glyphs: Glyphs) -> Pane<'a> {
    press(
        action(command(glyphs, Face::X, "Options"), false),
        Event::Show(Sheet::Options).into(),
    )
}

fn layout_label(details: bool) -> &'static str {
    tr(if details { "Overview" } else { "Details" })
}

fn filters<'a>(spread: &Spread<'_>, group: Group, details: bool, glyphs: Glyphs) -> Pane<'a> {
    let focus = spread
        .groups
        .iter()
        .find(|&&(g, _)| g == group)
        .map_or(Group::All, |&(g, _)| g);
    let mut choices = column![heading(tr("Item types"))].spacing(10);
    for pair in spread.groups.chunks(2) {
        let mut line = row![].spacing(8);
        for &(g, n) in pair {
            let selected = g == focus;
            let label = row![
                text(g.label()).font(SERIF).size(20).width(Fill),
                note(n.to_string()),
            ]
            .align_y(Alignment::Center);
            line = line.push(press(
                action(label, selected).width(Fill).padding([12, 16]),
                Event::Apply(g).into(),
            ));
        }
        if pair.len() == 1 {
            line = line.push(Space::with_width(Fill));
        }
        choices = choices.push(line);
    }
    choices = choices.push(
        row![
            press(
                action(command(glyphs, Face::A, "Show"), true),
                Event::Apply(focus).into()
            ),
            press(action(command(glyphs, Face::B, "Back"), false), CLOSE),
            press(
                action(command(glyphs, Face::X, "Show all"), false),
                Event::Apply(Group::All).into()
            ),
            press(
                action(command(glyphs, Face::Y, layout_label(details)), false),
                Event::Layout.into()
            ),
        ]
        .spacing(8),
    );
    surface(container(choices).center(Fill).padding(12), Surface::Detail).into()
}

impl Spread<'_> {
    fn pager<'a>(&self, group: Group, glyphs: Glyphs) -> Pane<'a> {
        let [left, right] = glyphs.shoulders().1;
        let page = self.page();
        let range = if page.is_empty() {
            "0".into()
        } else {
            tr_format(
                "{start}–{end} of {total}",
                &[
                    ("start", &(page.start + 1)),
                    ("end", &page.end),
                    ("total", &self.entries.len()),
                ],
            )
        };
        let turn = |next: bool, label: String| -> Pane<'a> {
            let button = action(text(label).size(16), false).padding([10, 8]);
            match self.turn(next) {
                Some(key) => press(button, Event::Select(key).into()),
                None => button.into(),
            }
        };
        let filter = column![
            row![
                command(glyphs, Face::Y, "Filter"),
                text("·"),
                text(group.label()).size(15)
            ]
            .spacing(5)
            .align_y(Alignment::Center),
            note(range).size(14),
        ]
        .align_x(Alignment::Center);
        row![
            turn(false, format!("{left}  ‹")),
            press(
                action(container(filter).center_x(Fill), group != Group::All)
                    .width(Fill)
                    .padding([3, 5]),
                Event::Show(Sheet::Filter(group)).into(),
            ),
            turn(true, format!("›  {right}")),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
    }

    fn grid<'a>(&self, art: &Art, details: bool) -> Pane<'a> {
        let page = self.page();
        let mut grid = column![].spacing(if details { 3 } else { 6 }).height(Fill);
        for row_index in 0..ROWS {
            let mut line = row![].spacing(if details { 4 } else { 6 }).height(Fill);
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
        if details {
            grid.into()
        } else {
            container(grid)
                .height(Fill)
                .width(Fill)
                .max_width(360)
                .max_height(360)
                .into()
        }
    }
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
            Some(2) => color("#7eed78"),
            Some(3) => color("#6dbaff"),
            Some(4) => color("#cf8fff"),
            Some(q) => color(ITEM_QUALITY[q]),
            None => INK,
        }
    }

    fn icon<'a>(&self, art: &Art) -> Pane<'a> {
        let icon: Pane<'a> = if let Some(icon) = art.icon(icon_id(&self.item["icon"])) {
            image(icon).width(Fill).height(Fill).into()
        } else {
            container(
                text(self.name())
                    .size(13)
                    .wrapping(text::Wrapping::WordOrGlyph),
            )
            .center(Fill)
            .clip(true)
            .into()
        };
        let mut layers = stack![icon].width(Fill).height(Fill);
        if let Some(n) = count(&self.item["count"]).filter(|&n| n > 1) {
            let badge = container(text(n.to_string()).color(Color::WHITE).size(15))
                .padding([0, 3])
                .style(|_| {
                    container::Style::default()
                        .background(Color::BLACK.scale_alpha(0.84))
                        .border(iced::border::rounded(3))
                });
            layers = layers.push(container(badge).align_right(Fill).align_bottom(Fill));
        }
        if is_quest(self.item) {
            layers = layers.push(container(heading("!").size(18)).padding([0, 3]));
            if quest_marked(self.item) {
                layers = layers.push(quest_dot());
            }
        }
        layers.into()
    }

    fn tile<'a>(&self, art: &Art, details: bool, selected: bool) -> Pane<'a> {
        let event = if selected {
            Event::Show(Sheet::Inspect(self.key))
        } else {
            Event::Select(self.key)
        };
        let face: Pane<'a> = if details {
            let subtitle = joined([self.group.label().to_owned(), self.bag_name()]);
            let label = column![
                heading(self.name())
                    .size(18)
                    .color(self.tint())
                    .wrapping(text::Wrapping::None),
                note(subtitle).size(14).wrapping(text::Wrapping::None),
            ]
            .width(Fill);
            row![container(self.icon(art)).width(46).height(46), label]
                .align_y(Alignment::Center)
                .height(Fill)
                .spacing(8)
                .into()
        } else {
            self.icon(art)
        };
        let edge = self
            .quality()
            .map(|_| self.tint())
            .or_else(|| is_quest(self.item).then_some(GOLD));
        let tile = action(face, selected)
            .width(Fill)
            .height(Fill)
            .clip(true)
            .padding(if details { 7 } else { 3 })
            .style(move |theme, status| {
                let colors = skin::colors(theme);
                let lit = selected || status == button::Status::Hovered;
                let mut style = skin::button_style(
                    theme,
                    if lit {
                        skin::Button::Selected
                    } else {
                        skin::Button::Bronze
                    },
                    status,
                );
                style.border.radius = if details { 3. } else { 7. }.into();
                style.border.width = if selected { 3. } else { 1. };
                style.border.color = if lit {
                    colors.focus
                } else if details {
                    colors.edge_dim
                } else {
                    edge.unwrap_or(colors.edge)
                };
                style
            });
        press(tile, event.into())
    }

    fn preview<'a>(&self, art: &Art, glyphs: Glyphs) -> Pane<'a> {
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
        let tint = self.tint();
        let icon = container(self.icon(art))
            .width(80)
            .height(80)
            .padding(4)
            .style(move |_| {
                container::Style::default()
                    .background(skin::INK)
                    .border(iced::border::rounded(9).width(1).color(tint))
            });
        let body = column![
            icon,
            heading(self.name()).size(24).color(tint),
            note(caption).color(GOLD),
        ]
        .push_maybe((!description.is_empty()).then(|| text(description).size(16)))
        .push_maybe((!info.is_empty()).then(|| text(info).size(16)))
        .push(note(self.place()))
        .push(command(glyphs, Face::A, "Inspect"))
        .align_x(Alignment::Center)
        .spacing(7);
        press(
            action(container(body).center(Fill), false)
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

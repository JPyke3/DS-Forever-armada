use super::*;
use iced::widget::{button, column};
use iced::{Alignment::Center, Radians, gradient::Linear};

const GOLDEN: Color = Color::from_rgb(1., 0.84, 0.57);
const CREAM: Color = Color::from_rgb(1., 0.93, 0.77);

fn tile<'a>(content: impl Into<Pane<'a>>, selected: bool) -> iced::widget::Button<'a, Msg> {
    button(container(content).center_y(Fill).width(Fill))
        .width(Fill)
        .height(Fill)
        .padding([3, 10])
        .clip(true)
        .style(move |_, state| {
            let hover = matches!(state, button::Status::Hovered | button::Status::Pressed);
            let background = if selected {
                Linear::new(Radians(1.9))
                    .add_stop(0., color("#884321"))
                    .add_stop(1., color("#452518"))
                    .into()
            } else if hover {
                color("#34261d").into()
            } else {
                color("#171214").scale_alpha(0.8).into()
            };
            button::Style {
                background: Some(background),
                text_color: CREAM,
                border: Border {
                    width: if selected { 2. } else { 0.5 },
                    color: if selected || hover {
                        GOLDEN
                    } else {
                        color("#48372c")
                    },
                    ..Default::default()
                },
                ..Default::default()
            }
        })
}

fn label<'a>(value: impl Into<String>, size: u16) -> iced::widget::Text<'a> {
    text(value.into())
        .shaping(text::Shaping::Advanced)
        .size(size)
        .wrapping(text::Wrapping::None)
}

fn strip<'a>(content: impl Into<Pane<'a>>) -> iced::widget::Button<'a, Msg> {
    button(container(content).center_x(Fill).center_y(Fill))
        .height(44)
        .width(Fill)
        .padding([0, 4])
        .clip(true)
        .style(|_, state| button::Style {
            background: Some(
                match state {
                    button::Status::Hovered | button::Status::Pressed => color("#38251a"),
                    _ => color("#130f0d"),
                }
                .into(),
            ),
            text_color: if state == button::Status::Disabled {
                MUTED.scale_alpha(0.6)
            } else {
                CREAM
            },
            ..Default::default()
        })
}

impl Browser<'_> {
    pub(in super::super) fn view<'a>(&self, art: &Art, display: Display, status: &str) -> Pane<'a> {
        let c = self.cursor;
        let mut page = column![].height(Fill).spacing(4);
        if matches!(c.screen, Screen::Inspect) {
            page = page.push(self.inspect(art, display));
        } else {
            let (layout, index, len) = match c.screen {
                Screen::Filters(i) => (Layout::Details, i, self.choices.len()),
                _ => (c.layout, self.at, self.visible.len()),
            };
            let base = index / layout.size() * layout.size();
            let end = (base + layout.size()).min(len);
            let limit = if matches!(c.screen, Screen::Filters(_)) {
                end
            } else {
                base + layout.size()
            };
            let mut grid = column![].height(Fill);
            for start in (base..limit).step_by(layout.columns()) {
                let mut band = row![].height(Fill);
                for i in start..start + layout.columns() {
                    if i >= end {
                        band = band.push(Space::new(Fill, Fill));
                    } else if matches!(c.screen, Screen::Filters(_)) {
                        let choice = &self.choices[i];
                        let face = row![
                            picture(art, choice.icon, choice.name, 46),
                            label(choice.name, 20).font(SERIF).width(Fill),
                            text(choice.count).size(16).color(GOLDEN),
                        ]
                        .align_y(Center)
                        .spacing(12);
                        band = band
                            .push(tile(face, i == index).on_press_maybe(self.apply(choice.filter)));
                    } else {
                        let card = &self.cards[self.visible[i]];
                        let face = self.card(card, art, display);
                        let screen = if i == index {
                            Screen::Inspect
                        } else {
                            Screen::Grid
                        };
                        band = band.push(press(
                            tile(face, i == index),
                            self.choose(self.visible[i], screen),
                        ));
                    }
                }
                grid = grid.push(band);
            }
            page = page.push(grid).push(self.pages(display, base, end, len));
        }
        let message = if !status.is_empty() {
            status
        } else if self.fields["spellsctl"]["note"] == "castbar-placed" {
            "Tap-to-cast slot updated."
        } else {
            &self.room.message
        };
        if !message.is_empty() {
            page = page.push(
                text(tr(message).to_owned())
                    .size(15)
                    .color(GOLDEN)
                    .width(Fill)
                    .center(),
            );
        }
        let command = |face, caption: &'static str, key| {
            let badge = display.glyphs.badge(face);
            let cap = container(label(badge.symbol, 16).color(badge.ink))
                .center_x(26)
                .center_y(26)
                .style(move |_| {
                    container::Style::default().border(Border {
                        color: badge.ink,
                        radius: 13.into(),
                        width: 1.,
                    })
                });
            let btn = strip(row![cap, label(tr(caption), 16)].align_y(Center).spacing(8));
            match self.press(key) {
                Some(msg) => focus::confirm_button(btn, msg),
                None => btn.into(),
            }
        };
        let mut actions = row![].spacing(4);
        if matches!(c.screen, Screen::Filters(_)) {
            actions = actions
                .push(command(Face::A, "Show", Navigate(Accept)))
                .push(command(Face::B, "Back", Navigate(Back)))
                .push(command(Face::X, "Show all", FaceLeft))
                .push(command(
                    Face::Y,
                    if c.layout == Layout::Details {
                        "Overview"
                    } else {
                        "Details"
                    },
                    FaceTop,
                ));
        } else {
            if matches!(c.screen, Screen::Grid) {
                actions = actions.push(command(Face::A, "Inspect", Navigate(Accept)));
                if c.filter != Filter::All {
                    actions = actions.push(command(Face::B, "Clear filter", Navigate(Back)));
                }
            } else {
                actions = actions.push(command(Face::B, "Back", Navigate(Back)));
            }
            if self.cards[c.index].entry.spell.is_some() {
                actions = actions.push(command(Face::X, "Bind", FaceLeft));
            }
            if matches!(c.screen, Screen::Grid) {
                actions = actions.push(command(Face::Y, "Filter", FaceTop));
            }
        }
        page.push(iced::widget::horizontal_rule(1))
            .push(actions)
            .into()
    }

    fn card<'a>(&self, card: &Card<'_>, art: &Art, display: Display) -> Pane<'a> {
        let entry = card.entry;
        let school = &self.room.sections[card.school].title;
        let details = self.cursor.layout == Layout::Details;
        let sub = if details || entry.subtitle.is_empty() {
            joined([school.clone(), entry.subtitle.clone()])
        } else {
            entry.subtitle.clone()
        };
        let mut metadata = row![].align_y(Center).spacing(6);
        let tint = match school.as_str() {
            "Frost" => color("#96dcff"),
            "Fire" => color("#ffab69"),
            "Arcane" => color("#d6adff"),
            _ => color("#e3c79e"),
        };
        metadata = metadata.push(label(sub, 14).color(tint));
        if let Some(binding) = card.bindings.first() {
            metadata = metadata.push(
                container(label(binding.badge(display), 13).color(GOLDEN))
                    .padding([0, 5])
                    .style(|_| {
                        container::Style::default()
                            .background(color("#100e0f"))
                            .border(Border {
                                color: color("#946e3b"),
                                width: 1.,
                                radius: 4.into(),
                            })
                    }),
            );
        }
        let title = text(entry.title.clone())
            .font(SERIF)
            .size(if details { 19 } else { 18 })
            .shaping(text::Shaping::Advanced);
        let mut words = column![
            container(title)
                .clip(true)
                .max_height(if details { 24 } else { 43 }),
            metadata
        ]
        .spacing(2)
        .width(Fill);
        if details && let Some(line) = entry.details.iter().find(|line| !line.is_empty()) {
            words = words.push(label(line, 13).color(INK));
        }
        row![picture(art, entry.icon, &entry.title, 46), words]
            .align_y(Center)
            .spacing(10)
            .into()
    }

    fn pages<'a>(&self, display: Display, base: usize, end: usize, len: usize) -> Pane<'a> {
        let filters = matches!(self.cursor.screen, Screen::Filters(_));
        let [lt, rt] = display.glyphs.shoulders().1;
        let school = |i: usize| &self.room.sections[self.cards[self.visible[i]].school].title;
        let turn = |key, trigger: &str| {
            let msg = self.press(key);
            let target =
                if msg.is_none() || filters || matches!(self.cursor.filter, Filter::School(_)) {
                    ""
                } else if key == TriggerLeft {
                    school(base - 1)
                } else {
                    school(end)
                };
            let caption = if key == TriggerLeft {
                format!("{trigger}  ‹  {target}")
            } else {
                format!("{target}  ›  {trigger}")
            };
            strip(label(caption, 15)).on_press_maybe(msg)
        };
        let current = if filters {
            tr("Filter spells")
        } else {
            self.choices
                .iter()
                .find(|f| f.filter == self.cursor.filter)
                .unwrap()
                .name
        };
        let range = format!("{}–{end} {} {len}", base + 1, tr("of"));
        let current = if filters {
            current.to_owned()
        } else {
            format!("{current}  ⌄")
        };
        let center = row![
            label(current, 17).color(GOLDEN),
            label(range, 15).color(INK)
        ]
        .align_y(Center)
        .spacing(14);
        let center = strip(center)
            .width(Length::FillPortion(2))
            .on_press_maybe(if filters { None } else { self.press(FaceTop) });
        row![turn(TriggerLeft, lt), center, turn(TriggerRight, rt)]
            .spacing(4)
            .height(44)
            .into()
    }

    fn inspect<'a>(&self, art: &Art, display: Display) -> Pane<'a> {
        let card = &self.cards[self.cursor.index];
        let entry = card.entry;
        let school = self.room.sections[card.school].title.clone();
        let title = column![
            text(entry.title.clone()).font(SERIF).size(26).color(CREAM),
            text(joined([school, entry.subtitle.clone()]))
                .color(GOLDEN)
                .size(17),
        ]
        .spacing(5);
        let mut body = column![
            row![picture(art, entry.icon, &entry.title, 64), title]
                .align_y(Center)
                .spacing(16)
        ]
        .spacing(12);
        for detail in entry.details.iter().filter(|d| !d.is_empty()) {
            body = body.push(text(detail.clone()).size(17));
        }
        if !card.bindings.is_empty() {
            let bindings = card
                .bindings
                .iter()
                .map(|b| b.name(display))
                .collect::<Vec<_>>()
                .join(", ");
            body = body.push(
                text(format!("{}   {bindings}", tr("Bound")))
                    .color(GOLDEN)
                    .size(16),
            );
        }
        let mut page = column![pane_scroll(body)].height(Fill).spacing(10);
        let lower = self.press(Navigate(Left));
        let higher = self.press(Navigate(Right));
        if lower.is_some() || higher.is_some() {
            let rank = |name: &str, msg| {
                action(label(name, 16).center().width(Fill), false)
                    .width(Fill)
                    .padding(10)
                    .on_press_maybe(msg)
            };
            page = page.push(
                row![
                    rank(&format!("‹  {}", tr("Lower rank")), lower),
                    rank(&format!("{}  ›", tr("Higher rank")), higher),
                ]
                .spacing(8),
            );
        }
        container(page)
            .style(skin::panel)
            .padding(18)
            .height(Fill)
            .width(Fill)
            .into()
    }
}

use super::*;
use crate::rooms::collection_style::{self as style, label, shadowed, tile};
use iced::widget::column;
use iced::{Alignment::Center, color};

const GOLDEN: Color = color!(0xffd58a);
const CREAM: Color = color!(0xffedc5);

impl Browser<'_> {
    pub(in super::super) fn view<'a>(
        &self,
        art: &Art,
        display: Display,
        status: &str,
        animate: bool,
    ) -> Pane<'a> {
        let c = self.cursor;
        let mut page = column![].height(Fill);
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
                            picture(art, choice.icon, choice.name, 50),
                            container(style::title(choice.name, 22.5, CREAM)).width(Fill),
                            label(choice.count.to_string(), 16.).color(color!(0xd4c2a0)),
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
            let grid =
                crate::companion::collection_grid(grid, index, base, layout.columns(), animate);
            page = page
                .push(style::sheet(grid))
                .push(self.pages(display, base, end, len));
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
        page.into()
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
        let tint = match school.as_str() {
            "Frost" => color("#96dcff"),
            "Fire" => color("#ffab69"),
            "Arcane" => color("#d6adff"),
            _ => color("#e3c79e"),
        };
        let subtitle = shadowed(
            || {
                label(&sub, 13.4)
                    .line_height(1.12)
                    .wrapping(text::Wrapping::WordOrGlyph)
            },
            tint,
        );
        let metadata = row![container(subtitle).width(Fill).max_height(32).clip(true)]
            .push_maybe(card.bindings.first().map(|b| b.chord(display, 21.)))
            .align_y(Center)
            .spacing(6);
        let heading = shadowed(
            || {
                let title = label(&entry.title, if details { 19.2 } else { 18.3 })
                    .font(skin::BOOK)
                    .line_height(1.03);
                if details {
                    title
                } else {
                    title.wrapping(text::Wrapping::WordOrGlyph)
                }
            },
            CREAM,
        );
        let mut words = column![
            container(heading)
                .clip(true)
                .max_height(if details { 22 } else { 39 }),
            metadata,
        ]
        .spacing(1)
        .width(Fill);
        if details && let Some(line) = entry.details.iter().find(|line| !line.is_empty()) {
            words = words.push(shadowed(
                || label(line, 12.25).line_height(1.22),
                color!(0xede2d3),
            ));
        }
        let icon = match art.icon(entry.icon) {
            Some(handle) => container(image_at(skin::icon::tinted(handle, tint), 44))
                .style(style::token)
                .into(),
            None => picture(art, None, &entry.title, 44),
        };
        row![icon, words].align_y(Center).spacing(10).into()
    }

    fn pages<'a>(&self, display: Display, base: usize, end: usize, len: usize) -> Pane<'a> {
        let filters = matches!(self.cursor.screen, Screen::Filters(_));
        let current = if filters {
            tr("Filter spells")
        } else {
            self.choices
                .iter()
                .find(|f| f.filter == self.cursor.filter)
                .unwrap()
                .name
        };
        let size = self.cursor.layout.size();
        let turn = |key| {
            let msg = self.press(key)?;
            let name = if filters {
                String::new()
            } else {
                let first = if key == TriggerLeft { base - size } else { end };
                let last = (first + size).min(len) - 1;
                let school =
                    |i: usize| &self.room.sections[self.cards[self.visible[i]].school].title;
                if matches!(self.cursor.filter, Filter::School(_)) {
                    format!("{}–{}", first + 1, last + 1)
                } else if school(first) == school(last) {
                    school(first).clone()
                } else {
                    format!("{}–{}", school(first), school(last))
                }
            };
            Some((name, msg))
        };
        style::Pager {
            keys: display.glyphs.shoulders().1,
            turns: [turn(TriggerLeft), turn(TriggerRight)],
            filter: current,
            open: if filters { None } else { self.press(FaceTop) },
            page: base..end,
            total: len,
        }
        .view(false)
    }

    fn inspect<'a>(&self, art: &Art, display: Display) -> Pane<'a> {
        let card = &self.cards[self.cursor.index];
        let entry = card.entry;
        let school = self.room.sections[card.school].title.clone();
        let title = column![
            text(entry.title.clone())
                .font(skin::BOOK)
                .size(26)
                .color(CREAM),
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
            let mut bindings = row![text(tr("Bound")).color(GOLDEN).size(16)]
                .align_y(Center)
                .spacing(12);
            for binding in &card.bindings {
                let context = binding.context();
                bindings = bindings.push(
                    row![binding.chord(display, 26.)]
                        .push_maybe((!context.is_empty()).then(|| {
                            text(context)
                                .size(16)
                                .color(GOLDEN)
                                .wrapping(text::Wrapping::WordOrGlyph)
                        }))
                        .align_y(Center)
                        .spacing(6),
                );
            }
            body = body.push(bindings.wrap());
        }
        let mut page = column![pane_scroll(body)].height(Fill).spacing(10);
        let lower = self.press(Navigate(Left));
        let higher = self.press(Navigate(Right));
        if lower.is_some() || higher.is_some() {
            let rank = |name: &str, msg| {
                action(label(name, 16.).center().width(Fill), false)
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

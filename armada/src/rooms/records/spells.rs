use super::*;
use crate::companion::controller::{Display, Face};
use crate::input_controls::{
    PadPress,
    spellbook::{BindingOp, Side},
};
use crate::platform::{PadButton, TriggerLayer};
use crate::rooms::Message as Msg;
use iced::widget::column;
use iced::{Alignment, Border, Color};
use std::time::Instant;

mod wings;

const PAGE: usize = 6;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cursor {
    tab: usize,
    tabs: bool,
    index: usize,
    rank: Option<u32>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Select(Cursor),
    Preview(u8),
}

#[derive(Default)]
pub(crate) struct State {
    cursor: Cursor,
    followed: Option<Selection>,
    trigger: u8,
    preview: wings::Preview,
}

#[derive(PartialEq)]
struct Selection {
    rank: Option<u32>,
    line: Option<u64>,
    page: usize,
    index: usize,
    tabs: bool,
    binding: bool,
}

fn select(cursor: Cursor) -> Msg {
    Msg::Book(Event::Select(cursor))
}

fn intent(ctl: &Value, spell: Spell, op: BindingOp) -> Option<Msg> {
    Some(Msg::Spell(SpellAction::Binding {
        spell,
        revision: ctl["wings"]["rev"].as_u64()?,
        op,
    }))
}

fn selected(room: &Room, id: u32) -> Option<Cursor> {
    room.sections.iter().enumerate().find_map(|(tab, section)| {
        let index = section
            .entries
            .iter()
            .position(|e| e.spell.is_some_and(|s| s.id == id))?;
        Some(Cursor {
            tab,
            tabs: false,
            index,
            rank: Some(id),
        })
    })
}

// The add-on owns the captured spell, including any hidden lower rank.
// A local cursor can point elsewhere until WoW accepts a direct row tap.
struct Target<'a> {
    dest: Destination,
    spell: Spell,
    item: &'a Value,
}

fn target(fields: &Value) -> Option<Target<'_>> {
    let ctl = &fields["spellsctl"];
    let dest = spellbook::destination(ctl)?;
    let id = icon_id(&ctl["bind"])?;
    if ctl["sel"] != id {
        return None;
    }
    let book = &fields["spellbook"];
    for (items, pet, limit) in [
        (&book["items"], false, 400),
        (&book["pet"]["items"], true, 40),
    ] {
        for item in rows(items, limit) {
            if item.get("id").unwrap_or(&item["a"]) == id
                && let Some(spell) = Spell::from_entry(item, pet)
            {
                return Some(Target { dest, spell, item });
            }
        }
    }
    None
}

impl State {
    pub(crate) fn update(&mut self, event: Event) {
        match event {
            Event::Select(cursor) => self.cursor = cursor,
            Event::Preview(set) => self.preview.select(set),
        }
    }

    pub(crate) fn trigger(&mut self, layer: Option<TriggerLayer>) {
        self.trigger = match layer.unwrap_or(TriggerLayer::Base) {
            TriggerLayer::Base => 1,
            TriggerLayer::Left => 2,
            TriggerLayer::Right => 3,
            TriggerLayer::Both => 4,
        };
        self.preview.select(self.trigger);
    }

    pub(crate) fn moving(&self) -> bool {
        self.preview.moving()
    }

    pub(crate) fn frame(&mut self, now: Instant) {
        self.preview.frame(now);
    }

    pub(crate) fn binding(&self, fields: &Value) -> bool {
        fields["spellsctl"]["wings"]["rev"].is_u64() && target(fields).is_some()
    }

    pub(crate) fn follow(&mut self, fields: &Value) {
        let ctl = &fields["spellsctl"];
        let next = (spellbook::book_room(ctl) && ctl["on"] == true).then(|| Selection {
            rank: icon_id(&ctl["sel"]),
            line: count(&ctl["line"]),
            page: count(&ctl["page"]).unwrap_or(1).clamp(1, 400) as usize - 1,
            index: count(&ctl["idx"]).unwrap_or(1).clamp(1, PAGE as u64) as usize - 1,
            tabs: ctl["tabs"] == true,
            binding: ctl["mode"] == "bind",
        });
        if self.followed == next {
            return;
        }
        self.followed = next;
        if !self.followed.as_ref().is_some_and(|s| s.binding) {
            self.preview.select(self.trigger.max(1));
        }
        let Some(selection) = &self.followed else {
            return;
        };
        let book = &fields["spellbook"];
        let room = spellbook(book, selection.rank);
        if let Some(mut cursor) = selection.rank.and_then(|id| selected(&room, id)) {
            cursor.tabs = selection.tabs;
            self.cursor = cursor;
        } else if let Some(line) = selection.line {
            // Passive entries and empty tabs have no bindable spell.
            let tab = rows(&book["lines"], 25)
                .filter(|l| !flag(&l["hide"]))
                .chain(std::iter::once(&book["pet"]))
                .position(|l| l["k"] == line);
            if let Some(tab) = tab.filter(|&t| t < room.sections.len()) {
                self.cursor = Cursor {
                    tab,
                    tabs: selection.tabs,
                    index: selection.page * PAGE + selection.index,
                    rank: None,
                };
            }
        }
    }

    pub(crate) fn press(&self, fields: &Value, key: PadPress) -> Option<Msg> {
        use PadButton::*;
        use PadPress::*;
        let ctl = &fields["spellsctl"];
        let book = &fields["spellbook"];
        if let Some(Target { dest, spell, .. }) = target(fields) {
            if key == Navigate(Back)
                && (self.trigger <= 1
                    || !ctl["wings"]["review"].is_null()
                    || matches!(dest, Destination::Bar { .. }))
            {
                return intent(ctl, spell, BindingOp::Back);
            }
            if !ctl["wings"]["review"].is_null() {
                return (key == Navigate(Accept))
                    .then(|| intent(ctl, spell, BindingOp::Replace))
                    .flatten();
            }
            if matches!(dest, Destination::Bar { .. }) {
                return None;
            }
            let pos: u8 = match key {
                Navigate(Left) => 1,
                Navigate(Up) => 2,
                Navigate(Right) => 3,
                Navigate(Down) => 4,
                FaceLeft => 5,
                FaceTop => 6,
                Navigate(Back) => 7,
                Navigate(Accept) => 8,
                _ => return None,
            };
            let set = self.preview.active;
            let slot = &ctl["wings"]["sets"][usize::from(set - 1)][usize::from(pos - 1)];
            if !slot.is_object() || slot["locked"] == true {
                return None;
            }
            return intent(
                ctl,
                spell,
                BindingOp::Pick {
                    set,
                    pos,
                    side: Side::Press,
                },
            );
        }
        let room = spellbook(book, self.cursor.rank);
        let mut c = self.cursor;
        c.tab = c.tab.min(room.sections.len().saturating_sub(1));
        let section = room.sections.get(c.tab)?;
        let len = section.entries.len();
        c.index = c.index.min(len.saturating_sub(1));
        match key {
            Navigate(Up) if c.index < 2 => c.tabs = true,
            Navigate(Down) if c.tabs => c.tabs = false,
            Navigate(Left) if c.tabs => {
                c.tab = c.tab.saturating_sub(1);
                c.index = 0;
            }
            Navigate(Right) if c.tabs => {
                c.tab = (c.tab + 1).min(room.sections.len() - 1);
                c.index = 0;
            }
            Navigate(Accept) | Select if !c.tabs => {
                return Some(Msg::Spell(SpellAction::Start(
                    section.entries.get(c.index)?.spell?,
                )));
            }
            PageLeft | PageRight => {
                c.tab = if key == PageLeft {
                    c.tab.saturating_sub(1)
                } else {
                    (c.tab + 1).min(room.sections.len() - 1)
                };
                c.index = 0;
            }
            Navigate(Left) => c.index = c.index.saturating_sub(1),
            Navigate(Right) if c.index + 1 < len => c.index += 1,
            Navigate(Down) if c.index + 2 < len => c.index += 2,
            Navigate(Up) => c.index = c.index.saturating_sub(2),
            FaceLeft | FaceTop if !c.tabs => {
                let spell = section.entries.get(c.index)?.spell?;
                let items = rows(&book["items"], 400);
                let entry = rows(&book["items"], 400)
                    .find(|e| Spell::from_entry(e, false) == Some(spell))?;
                let mut ranks: Vec<_> = items
                    .filter(|e| e["ln"] == entry["ln"] && e["n"] == entry["n"])
                    .filter_map(|e| Some((count(&e["sl"])?, Spell::from_entry(e, false)?)))
                    .collect();
                ranks.sort_by_key(|r| r.0);
                let i = ranks.iter().position(|r| r.1 == spell)?;
                let id = ranks
                    .get(i.checked_add_signed(if key == FaceLeft { -1 } else { 1 })?)?
                    .1
                    .id;
                return Some(select(selected(&spellbook(book, Some(id)), id)?));
            }
            _ => return None,
        }
        c.rank = None;
        Some(select(c))
    }

    pub(in crate::rooms) fn view<'a>(
        &self,
        fields: &Value,
        art: &Art,
        display: Display,
        status: &str,
    ) -> Pane<'a> {
        let ctl = &fields["spellsctl"];
        if let Some(binding) = target(fields) {
            return self.dialog(binding, fields, art, display, status);
        }
        let room = spellbook(&fields["spellbook"], self.cursor.rank);
        let tab = self.cursor.tab.min(room.sections.len().saturating_sub(1));
        let Some(section) = room.sections.get(tab) else {
            return column![
                heading(tr("Spellbook")),
                note(or(room.message, || tr(WAITING).into()))
            ]
            .into();
        };
        let bar = row(room.sections.iter().enumerate().map(|(i, s)| {
            press(
                action(
                    text(s.title.clone()).font(SERIF).size(16).center(),
                    i == tab,
                )
                .width(Fill),
                select(Cursor {
                    tab: i,
                    ..Default::default()
                }),
            )
        }))
        .spacing(5)
        .width(Fill);
        let index = self
            .cursor
            .index
            .min(section.entries.len().saturating_sub(1));
        let page = index / PAGE;
        let pages = section.entries.len().div_ceil(PAGE).max(1);
        let mut header = row![heading(section.title.clone()).color(PAPER_INK).width(Fill)]
            .align_y(Alignment::Center)
            .spacing(8);
        if pages > 1 {
            for (label, p) in [
                ("‹", page.checked_sub(1)),
                ("›", (page + 1 < pages).then_some(page + 1)),
            ] {
                if label == "›" {
                    header = header.push(text(format!("{}  /  {pages}", page + 1)).size(15));
                }
                header = header.push(
                    action(
                        text(label)
                            .shaping(text::Shaping::Advanced)
                            .size(18)
                            .center(),
                        false,
                    )
                    .width(45)
                    .on_press_maybe(p.map(|page| {
                        select(Cursor {
                            tab,
                            tabs: false,
                            index: page * PAGE,
                            rank: None,
                        })
                    })),
                );
            }
        }
        let mut list = column![header, iced::widget::horizontal_rule(1)]
            .spacing(5)
            .height(Fill);
        if !section.message.is_empty() {
            list = list.push(text(section.message.clone()));
        }
        for line in 0..3 {
            let mut band = row![].spacing(7).height(Fill);
            for col in 0..2 {
                let i = page * PAGE + line * 2 + col;
                let Some(entry) = section.entries.get(i) else {
                    band = band.push(Space::new(Fill, Fill));
                    continue;
                };
                let active = i == index && !self.cursor.tabs;
                let bound = &ctl["bound"];
                let label = entry
                    .spell
                    .filter(|spell| bound["id"] == spell.id)
                    .and_then(|_| binding_name(&bound["pad"], display));
                let mut caption =
                    column![text(entry.title.clone()).font(SERIF).size(18)].spacing(4);
                if let Some(label) = label {
                    caption = caption.push(text(label).size(15).color(if active {
                        color("#9df6cf")
                    } else {
                        color("#005844")
                    }));
                } else {
                    caption = caption.push(text(entry.subtitle.clone()).size(14));
                }
                let content = row![
                    picture(art, entry.icon, &entry.title, 48),
                    caption.width(Fill)
                ]
                .spacing(9)
                .align_y(Alignment::Center);
                let choose = select(Cursor {
                    tab,
                    index: i,
                    tabs: false,
                    rank: entry.spell.map(|s| s.id),
                });
                let info = iced::widget::button(content)
                    .style(move |_, _| iced::widget::button::Style {
                        text_color: if active { INK } else { PAPER_INK },
                        ..Default::default()
                    })
                    .width(Fill)
                    .padding(3);
                let mut card = row![hint(
                    press(info, choose),
                    entry
                        .details
                        .iter()
                        .filter(|d| !d.is_empty())
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("\n")
                )]
                .spacing(4)
                .align_y(Alignment::Center);
                if let Some(spell) = entry.spell {
                    card = card.push(focus::confirm_button(
                        red(tr("Bind")).width(74),
                        Msg::Spell(SpellAction::Start(spell)),
                    ));
                }
                band = band.push(
                    container(card)
                        .padding(7)
                        .width(Fill)
                        .center_y(Fill)
                        .clip(true)
                        .style(move |_| container::Style {
                            background: active.then(|| color("#513117").into()),
                            border: Border {
                                width: f32::from(active),
                                color: GOLD,
                                radius: 5.0.into(),
                            },
                            ..Default::default()
                        }),
                );
            }
            list = list.push(band);
        }
        let mut page = column![
            heading(tr("Spellbook")).center().width(Fill),
            bar,
            surface_art(list, Surface::Paper, art.kit("book_page_left"))
        ]
        .height(Fill)
        .spacing(6);
        let message = if !status.is_empty() {
            status
        } else if ctl["note"] == "castbar-placed" {
            "Tap-to-cast slot updated."
        } else {
            &room.message
        };
        let footer = if message.is_empty() && self.cursor.tabs {
            tr("Left / Right   Switch tab       Down   Choose spell").to_owned()
        } else if message.is_empty() {
            format!(
                "{}   {}       {}   {}                        {}   {}       {}   {}",
                display.glyphs.badge(Face::A).name,
                tr("Bind"),
                display.glyphs.badge(Face::B).name,
                tr("Back"),
                display.glyphs.badge(Face::X).name,
                tr("Lower rank"),
                display.glyphs.badge(Face::Y).name,
                tr("Higher rank")
            )
        } else {
            tr(message).into()
        };
        page = page.push(container(text(footer).size(15).color(GOLD)).center_x(Fill));
        page.into()
    }
}

fn picture<'a>(art: &Art, icon: Option<u32>, name: &str, size: u16) -> Pane<'a> {
    let face: Pane<'a> = match art.icon(icon) {
        Some(handle) => image_at(handle, size).into(),
        None => text(initials(name))
            .font(SERIF)
            .color(GOLD)
            .size(size as f32 * 0.43)
            .into(),
    };
    container(face)
        .center_x(size)
        .center_y(size)
        .style(skin::panel)
        .into()
}

fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|s| s.chars().next())
        .take(2)
        .collect()
}

fn red<'a>(caption: &str) -> iced::widget::Button<'a, Msg> {
    action(text(caption.to_owned()).size(16).center(), false)
        .padding([9, 10])
        .style(|t, s| skin::button_style(t, skin::Button::Red, s))
}

fn layer(set: u8, display: Display) -> String {
    let [left, right] = display.glyphs.shoulders().1;
    match set {
        2 => left.into(),
        3 => right.into(),
        4 => format!("{left} + {right}"),
        _ => tr("No triggers").into(),
    }
}

fn chord(set: u8, pos: u8, display: Display) -> String {
    let key = match pos {
        1..=4 => ["Left", "Up", "Right", "Down"][usize::from(pos) - 1],
        5..=8 => button_name(usize::from(pos) - 1, display),
        9 => "L3",
        _ => "R3",
    };
    if set == 1 {
        tr(key).into()
    } else {
        format!("{} + {}", layer(set, display), tr(key))
    }
}

fn binding_name(pad: &Value, display: Display) -> Option<String> {
    let set = count(&pad["b"]).filter(|i| (1..=4).contains(i))? as u8;
    let pos = count(&pad["p"]).filter(|i| (1..=10).contains(i))? as u8;
    let mut label = chord(set, pos, display);
    if pad["hold"] == true {
        label.push_str(if pad["double"] == 1 {
            " · 2×"
        } else {
            " · H"
        });
    }
    Some(joined([
        label,
        visible(pad["fight"] == true, "In combat"),
        word(&pad["formName"]),
    ]))
}

impl State {
    fn dialog<'a>(
        &self,
        binding: Target<'_>,
        fields: &Value,
        art: &Art,
        display: Display,
        status: &str,
    ) -> Pane<'a> {
        let ctl = &fields["spellsctl"];
        let bar = &fields["castbar"];
        let w = &ctl["wings"];
        let Target { spell, dest, item } = binding;
        let name = word(&item["n"]);
        let icon = icon_id(&item["i"]);
        let mut title = column![heading(format!("{} {}", tr("Bind"), name)).size(23)];
        let combat = matches!(
            dest,
            Destination::Controller { combat: true } | Destination::Bar { combat: true }
        );
        let context = if combat {
            tr("In combat")
        } else {
            tr("Out of combat")
        };
        let form = rows(&w["forms"], 10)
            .find(|f| f["id"] == w["form"])
            .map(|f| word(&f["n"]))
            .unwrap_or_default();
        let context = joined([context.to_string(), form]);
        title = title.push(
            text(joined([
                word(&item["sub"]),
                context.clone(),
                if w["review"]["alt"] == true {
                    tr("Alternate").into()
                } else {
                    tr("Press").into()
                },
            ]))
            .size(14),
        );
        let mut header = row![picture(art, icon, &name, 45), title.width(Fill)]
            .spacing(12)
            .align_y(Alignment::Center);
        if let Some(back) = intent(ctl, spell, BindingOp::Back) {
            header = header.push(
                action(
                    text(format!(
                        "{}   {}",
                        display.glyphs.badge(Face::B).name,
                        tr("Cancel")
                    )),
                    false,
                )
                .padding([10, 16])
                .on_press_maybe(w["review"].is_null().then_some(back)),
            );
        }
        let tab = |caption: &str, value| {
            action(
                text(tr(caption).to_string()).size(14).center(),
                value == dest,
            )
            .width(Fill)
            .on_press_maybe(
                (w["review"].is_null() && value != dest)
                    .then_some(Msg::Spell(SpellAction::Tab(spell, value))),
            )
        };
        let mut targets = row![
            tab("Out of combat", Destination::Controller { combat: false }),
            tab("In combat", Destination::Controller { combat: true }),
        ]
        .spacing(5);
        if ctl["cboff"] != true && spellbook::bar_available(bar, false) {
            targets = targets.push(tab("Tap to cast", Destination::Bar { combat: false }));
            if spellbook::bar_available(bar, true) {
                targets = targets.push(tab(
                    "Tap to cast in combat",
                    Destination::Bar { combat: true },
                ));
            }
        }
        if matches!(dest, Destination::Controller { .. })
            && let Some(forms) = w["forms"].as_array().filter(|f| !f.is_empty())
        {
            let next = forms
                .iter()
                .position(|f| f["id"] == w["form"])
                .map_or(1, |i| (i + 2) % (forms.len() + 1));
            let name = if next == 0 {
                tr("Caster").into()
            } else {
                word(&forms[next - 1]["n"])
            };
            targets = targets.push(
                action(text(format!("› {name}")).size(14).center(), false).on_press_maybe(
                    intent(ctl, spell, BindingOp::Form(next as u8))
                        .filter(|_| w["review"].is_null()),
                ),
            );
        }
        let mut page = column![header, targets].spacing(7).height(Fill);
        let info = if !status.is_empty() {
            status
        } else {
            match ctl["note"].as_str() {
                Some("bind-changed") => "The slot changed. Choose again.",
                Some("bind-same") => "This slot already casts that spell.",
                Some("bind-reserved") => "That button is reserved. Choose another.",
                Some("bind-failed") => "Binding failed. Choose a slot to retry.",
                Some("bind-cb-hidden") => "Show in combat is turned off in WoW.",
                _ => "",
            }
        };
        if let Destination::Bar { combat } = dest {
            page = page.push(note(tr(
                "Choose a slot. Choosing the same spell again removes it.",
            )));
            if ctl["cboff"] != true && spellbook::bar_available(bar, combat) {
                for group in BarSlot::ALL.chunks(4) {
                    let mut band = row![].spacing(5);
                    for &slot in group {
                        let number = slot.number();
                        let name = rows(&bar[if combat { "f" } else { "e" }], 8)
                            .find(|i| i["s"] == number)
                            .map(|item| cast_slot_name(item, &fields["spellbook"]))
                            .unwrap_or_else(|| tr("Empty").to_owned());
                        band = band.push(press(
                            action(
                                text(format!("{number} · {name}")).center(),
                                ctl["bcb"] == number,
                            )
                            .width(Fill)
                            .height(65),
                            Msg::Spell(SpellAction::Slot(spell, combat, slot)),
                        ));
                    }
                    page = page.push(band);
                }
            }
            return page.push(note(tr(info).to_owned())).into();
        }
        let Some(revision) = w["rev"].as_u64() else {
            return page
                .push(note(tr(
                    "Update the packaged Spellbook add-on to bind by touch.",
                )))
                .into();
        };
        let review = &w["review"];
        let diagram = wings::Diagram::new(&self.preview, spell, revision, w, display, art);
        let active = diagram.active;
        page = page.push(canvas(diagram).width(Fill).height(Fill));
        let help = if info.is_empty() {
            tr("Tap a slot or press a button. Hold to assign its alternate.")
        } else {
            tr(info)
        };
        page = page
            .push(iced::widget::horizontal_rule(1))
            .push(row![
                heading(layer(active, display))
                    .size(18)
                    .color(wings::accent(active))
                    .width(Fill),
                text(tr("D-pad on left    /    Face on right"))
                    .size(14)
                    .color(MUTED)
            ])
            .push(row![
                text(help.to_string()).size(14).width(Fill),
                text(tr("H   Hold      2×   Double tap"))
                    .size(13)
                    .color(MUTED)
            ]);
        let page = container(page)
            .padding(9)
            .width(Fill)
            .height(Fill)
            .style(|_| {
                container::Style::default()
                    .background(color("#100f12"))
                    .border(Border {
                        color: color("#967343"),
                        radius: 9.0.into(),
                        width: 1.0,
                    })
            });
        let (Some(set), Some(pos)) = (
            count(&review["set"]).filter(|s| (1..=4).contains(s)),
            count(&review["pos"]).filter(|p| (1..=10).contains(p)),
        ) else {
            return page.into();
        };
        let slot = &w["sets"][set as usize - 1][pos as usize - 1];
        let alt = review["alt"] == true;
        let old = &slot[if alt { "alt" } else { "press" }];
        let kept = &slot[if alt { "press" } else { "alt" }];
        let old_name = assignment_name(old);
        let alternate = if slot["alt"]["dt"] == 1 {
            tr("Double tap")
        } else {
            tr("Hold")
        };
        let (side, other) = if alt {
            (alternate, tr("Press"))
        } else {
            (tr("Press"), alternate)
        };
        let label = format!(
            "{}  /  {}  /  {}",
            chord(set as u8, pos as u8, display),
            side,
            context
        );
        let skill = |icon, name: &str, rank: &Value| {
            column![
                picture(art, icon, name, 60),
                text(name.to_owned()).center().font(SERIF).size(18)
            ]
            .push_maybe(
                rank.as_str()
                    .filter(|rank| !rank.is_empty())
                    .map(|rank| text(rank.to_owned()).size(14).color(MUTED)),
            )
            .width(Fill)
            .spacing(5)
            .align_x(Alignment::Center)
        };
        let mut modal = column![
            heading(tr_format("Replace {name}?", &[("name", &old_name)]))
                .center()
                .size(26),
            text(label).center().size(16),
            row![
                skill(icon_id(&old["i"]), &old_name, &review["rank"]),
                text("→")
                    .shaping(text::Shaping::Advanced)
                    .size(30)
                    .color(GOLD),
                skill(icon, &name, &item["sub"])
            ]
            .align_y(Alignment::Center),
        ]
        .align_x(Alignment::Center)
        .spacing(13);
        if kept.is_object() {
            modal = modal.push(
                text(tr_format(
                    "{side} still casts {name}.",
                    &[("side", &other), ("name", &assignment_name(kept))],
                ))
                .color(color("#bce9ff")),
            );
        }
        if !info.is_empty() {
            modal = modal.push(note(tr(info).to_owned()));
        }
        let back = action(
            text(format!(
                "{}   {}",
                display.glyphs.badge(Face::B).name,
                tr("Back")
            ))
            .center(),
            true,
        )
        .width(Fill)
        .padding(10);
        let replace = red(&format!(
            "{}   {}",
            display.glyphs.badge(Face::A).name,
            tr("Replace")
        ))
        .width(Fill);
        modal = modal.push(
            row![
                focus::confirm_button(back, intent(ctl, spell, BindingOp::Back).unwrap()),
                focus::confirm_button(replace, intent(ctl, spell, BindingOp::Replace).unwrap())
            ]
            .spacing(16),
        );
        let panel = container(modal)
            .padding(22)
            .width(Fill)
            .max_width(485)
            .style(|_| {
                container::Style::default()
                    .background(color("#251d18"))
                    .border(Border {
                        color: GOLD,
                        width: 1.5,
                        radius: 10.0.into(),
                    })
            });
        stack![
            page,
            container(panel)
                .center_x(Fill)
                .center_y(Fill)
                .style(|_| container::Style::default().background(Color::BLACK.scale_alpha(0.7)))
        ]
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PadButton::*;
    use PadPress::*;
    use serde_json::json;

    fn fields() -> Value {
        json!({"spellbook":{"lines":[{"k":1,"n":"General"},{"k":2,"n":"Frost"}],"items":[
            {"ln":1,"t":1,"sl":1,"id":1,"pas":true,"n":"Passive"},
            {"ln":2,"t":1,"sl":2,"id":2,"sub":"Rank 1","low":true,"n":"Nova","pv":12},
            {"ln":2,"t":1,"sl":3,"id":3,"sub":"Rank 2","n":"Nova","pv":4}
        ]}})
    }

    #[test]
    fn spellbook_only_opens_eligible_ranks_and_returns_to_the_chosen_spell() {
        let mut state = State::default();
        let mut fields = fields();
        assert!(state.press(&fields, Navigate(Accept)).is_none());
        for key in [Navigate(Up), Navigate(Right), Navigate(Down), FaceLeft] {
            let Some(Msg::Book(event)) = state.press(&fields, key) else {
                panic!("{key:?}")
            };
            state.update(event);
        }
        for key in [Select, Navigate(Accept)] {
            let Some(Msg::Spell(SpellAction::Start(spell))) = state.press(&fields, key) else {
                panic!("{key:?}")
            };
            assert_eq!(spell.id, 2);
        }
        fields["spellsctl"] = json!({"pg":"book","via":"touch","on":true,"sel":2,"line":2,
            "mode":"bind","bind":2,"wings":{"rev":6}});
        state.follow(&fields);
        assert!(state.binding(&fields));
        fields["spellsctl"] = json!({"pg":"book","via":"touch","on":true,"sel":2,"line":2,
            "mode":"book","note":"bound","bound":{"id":2,"pad":{"b":2,"p":3}}});
        state.follow(&fields);
        assert!(!state.binding(&fields));
        assert_eq!(
            (state.cursor.tab, state.cursor.index, state.cursor.rank),
            (1, 0, Some(2))
        );
    }

    #[test]
    fn spellbook_local_preview_never_retargets_a_pending_replacement() {
        let mut state = State::default();
        let mut fields = fields();
        fields["spellsctl"] = json!({"pg":"book","via":"touch","on":true,"sel":3,"mode":"bind",
            "bind":3,"wings":{"rev":8,"sets":[[],[{},{},{"press":{"id":42}}]]}});
        state.follow(&fields);
        state.trigger(Some(TriggerLayer::Left));
        assert!(state.moving());
        assert!(state.press(&fields, TriggerLeft).is_none());
        assert!(matches!(
            state.press(&fields, Navigate(Right)),
            Some(Msg::Spell(SpellAction::Binding {
                revision: 8,
                op: BindingOp::Pick {
                    set: 2,
                    pos: 3,
                    side: Side::Press
                },
                ..
            }))
        ));
        fields["spellsctl"]["wings"]["review"] = json!({"set":2,"pos":3});
        fields["spellsctl"]["wings"]["rev"] = json!(9);
        state.trigger(Some(TriggerLayer::Base));
        state.frame(Instant::now() + std::time::Duration::from_millis(101));
        assert!(!state.moving());
        assert!(state.press(&fields, Navigate(Down)).is_none());
        for (key, expected) in [(Accept, BindingOp::Replace), (Back, BindingOp::Back)] {
            let Some(Msg::Spell(SpellAction::Binding { op, revision, .. })) =
                state.press(&fields, Navigate(key))
            else {
                panic!("{key:?}")
            };
            assert_eq!((op, revision), (expected, 9));
        }
    }
}

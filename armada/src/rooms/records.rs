use crate::input_controls::spellbook::{self, BarSlot, Destination, Spell, SpellAction};
use crate::localization::{tr, tr_format};

use super::{
    Art, Entry, GOLD, INK, MUTED, PAPER_INK, Pane, SERIF, Surface, action, add_text,
    assignment_name, clean, color, count, entry_detail, entry_face, flag, heading, hint, icon_id,
    image_at, joined, list, note, number, or, pane_scroll, panel, press, rows, skin, stat, surface,
    surface_art, tabs, word,
};
use crate::companion::{
    controller::{self, Face},
    focus,
};
use iced::widget::{Column, Space, column, container, row, scrollable, text};
use iced::widget::{canvas, stack};
use iced::{Fill, Length};
use iced::{Point, Rectangle, Renderer, Theme};
use serde_json::Value;
use std::collections::BTreeMap;
use std::collections::{BTreeSet, HashMap};

mod buttons;

const WAITING: &str = "Waiting for this room's data from WoW.";

#[derive(Default)]
struct Room {
    sections: Vec<Section>,
    message: String,
    initial: usize,
}

struct Section {
    title: String,
    entries: Vec<Entry>,
    message: String,
    icon: Option<u32>,
    talent_links: BTreeMap<u64, TalentNode>,
    macro_create: Option<(i32, i32)>,
    controller: Option<controller::Display>,
}

struct TalentNode {
    position: (i32, i32),
    links: Vec<u64>,
}

impl Section {
    fn new(title: impl Into<String>, entries: Vec<Entry>, message: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            entries,
            message: message.into(),
            icon: None,
            talent_links: BTreeMap::new(),
            macro_create: None,
            controller: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    Spellbook,
    Talents,
    Professions,
    GroupFinder,
    Social,
    Macros,
    Controller(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    index: usize,
    title: String,
    spell: Option<Spell>,
}

#[derive(Clone, Debug)]
pub enum Message {
    Section(Scope, Selection),
    Entry(Scope, Selection, Selection, bool),
    Controller(usize),
}

#[derive(Default)]
pub struct State {
    sections: HashMap<Scope, Selection>,
    entries: HashMap<(Scope, usize), (String, Selection, bool)>,
    controller: usize,
}

impl State {
    pub fn update(&mut self, message: Message) {
        match message {
            Message::Section(scope, section) => {
                self.sections.insert(scope, section);
            }
            Message::Entry(scope, section, entry, hold) => {
                self.entries
                    .insert((scope, section.index), (section.title, entry, hold));
            }
            Message::Controller(mode) => self.controller = mode,
        }
    }
}

pub(super) fn view<'a>(
    name: &str,
    fields: &Value,
    art: &Art,
    state: &State,
    spell_status: &str,
) -> Pane<'a> {
    let (title, scope, room, prompt) = match name {
        "spellbook" | "spells" => (
            tr("Spellbook"),
            Scope::Spellbook,
            spellbook(&fields["spellbook"]),
            tr("Select a spell"),
        ),
        "talents" => (
            tr("Talents"),
            Scope::Talents,
            talents(&fields["talents"], &fields["talentsel"]),
            tr("Select a talent"),
        ),
        "professions" => (
            tr("Professions"),
            Scope::Professions,
            professions(&fields["professions"], &fields["recipes"]),
            tr("Select a recipe"),
        ),
        "group finder" | "groupfinder" => (
            tr("Group Finder"),
            Scope::GroupFinder,
            group_finder(&fields["groupfinder"], &fields["groupcatalogue"]),
            tr("Select an entry"),
        ),
        "social" => (
            tr("Social"),
            Scope::Social,
            social(&fields["social"]),
            tr("Select a player"),
        ),
        "macros" => (
            tr("Macros"),
            Scope::Macros,
            macros(&fields["macros"]),
            tr("Select a macro"),
        ),
        _ => return panel(note(tr(WAITING))).height(Fill).into(),
    };
    if scope == Scope::Spellbook {
        let ctl = &fields["spellsctl"];
        if spellbook::book_room(ctl)
            && ctl["on"] == true
            && matches!(ctl["mode"].as_str(), Some("bind" | "confirm" | "result"))
            && let Some(entry) = room.sections.iter().flat_map(|s| &s.entries).find(|e| {
                e.spell.is_some_and(|spell| {
                    ctl["sel"] == spell.id && (ctl["mode"] != "bind" || ctl["bind"] == spell.id)
                })
            })
        {
            return spell_dialog(entry, fields, spell_status);
        }
        let mut page = column![heading(title)];
        if !spell_status.is_empty() {
            page = page.push(note(spell_status.to_owned()));
        }
        if spellbook::book_room(ctl)
            && let Some(message) = spell_result(ctl)
        {
            page = page.push(note(message));
        }
        return page
            .push(reader(room, scope, prompt, art, state))
            .spacing(4)
            .height(Fill)
            .into();
    }
    column![heading(title), reader(room, scope, prompt, art, state)]
        .spacing(4)
        .height(Fill)
        .into()
}

fn spell_result(ctl: &Value) -> Option<String> {
    let note = ctl["note"].as_str()?;
    Some(match note {
        "castbar-placed" => tr("Tap-to-cast slot updated.").into(),
        "bind-kept" => tr("Controller binding kept.").into(),
        "bind-undone" => tr("Controller binding undone.").into(),
        "bind-cancel" => tr("Binding cancelled.").into(),
        "bind-cb-hidden" => tr("Show in combat is turned off in WoW.").into(),
        "bind-wait" | "bind-cb" | "bind-cb-on" | "bind-fight" | "bind-select" | "bind-form" => {
            return None;
        }
        other
            if other.starts_with("bind-")
                || other.starts_with("take-")
                || other.starts_with("pad-")
                || other.starts_with("castbar-") =>
        {
            format!("WoW: {}", other.replace('-', " "))
        }
        _ => return None,
    })
}

fn spell_dialog<'a>(entry: &Entry, fields: &Value, status: &str) -> Pane<'a> {
    let ctl = &fields["spellsctl"];
    let bar = &fields["castbar"];
    let spell = entry.spell.expect("bindable entry");
    let control = |label: String, selected, intent| {
        press(action(text(label), selected), super::Message::Spell(intent))
    };
    let mut page = column![heading(format!("{} · {}", tr("Bind"), entry.title))].spacing(8);
    let ack = &fields["spellsack"];
    if ack["id"] == spell.id && ack["item"].is_null() && ack["ok"] == false {
        page = page.push(text(format!("WoW: {}", word(&ack["why"]))));
    }
    if let Some(message) = spell_result(ctl) {
        page = page.push(text(message));
    }
    if !status.is_empty() {
        page = page.push(note(status.to_owned()));
    }
    if let Some(current) = spellbook::destination(ctl) {
        let combat = matches!(
            current,
            Destination::Controller { combat: true } | Destination::Bar { combat: true }
        );
        let binding_tab = |label: &str, dest| {
            control(
                tr(label).to_owned(),
                current == dest,
                SpellAction::Tab(spell, dest),
            )
        };
        page = page.push(
            row![
                binding_tab("Out of combat", Destination::Controller { combat: false }),
                binding_tab("In combat", Destination::Controller { combat: true }),
            ]
            .spacing(6),
        );
        if spellbook::bar_available(bar, false) {
            if ctl["cboff"] == true {
                page = page.push(note(tr("Tap to cast is turned off in WoW.")));
            } else {
                let mut tabs = row![binding_tab(
                    "Tap to cast",
                    Destination::Bar { combat: false }
                )]
                .spacing(6);
                if spellbook::bar_available(bar, true) {
                    tabs = tabs.push(binding_tab(
                        "Tap to cast in combat",
                        Destination::Bar { combat: true },
                    ));
                }
                page = page.push(tabs);
            }
        }
        match current {
            Destination::Controller { .. } => {
                page = page.push(text(tr("Hold ZL, ZR, both, or neither, then press the controller button to bind. Press B alone to cancel.")));
            }
            Destination::Bar { .. }
                if ctl["cboff"] != true && spellbook::bar_available(bar, combat) =>
            {
                page = page.push(text(tr(
                    "Choose a slot. Choosing the same spell again removes it.",
                )));
                for group in BarSlot::ALL.chunks(4) {
                    let mut buttons = row![].spacing(4);
                    for &slot in group {
                        let number = slot.number();
                        let item = rows(&bar[if combat { "f" } else { "e" }], 8)
                            .find(|i| i["s"] == number);
                        let name = item
                            .map(|item| cast_slot_name(item, &fields["spellbook"]))
                            .unwrap_or_default();
                        let label = if name.is_empty() {
                            format!("{} {number}", tr("Slot"))
                        } else {
                            format!("{number} · {name}")
                        };
                        buttons = buttons.push(
                            container(control(
                                label,
                                false,
                                SpellAction::Slot(spell, combat, slot),
                            ))
                            .width(Fill),
                        );
                    }
                    page = page.push(buttons);
                }
            }
            _ => {}
        }
    } else if ctl["mode"] == "confirm" {
        page = page.push(text(tr(
            "Keep this controller binding? Press A to keep it or B to undo.",
        )));
    } else if ctl["mode"] == "result" && ctl["note"] == "bound" {
        page = page.push(text(tr("Controller binding applied.")));
    }
    surface(pane_scroll(page), Surface::Detail).into()
}

fn cast_slot_name(item: &Value, book: &Value) -> String {
    if let Some(id) = item["id"].as_u64().filter(|_| item["k"].is_null())
        && let Some(spell) = rows(&book["items"], 400)
            .chain(rows(&book["pet"]["items"], 40))
            .find(|spell| spell["a"].as_u64() == Some(id) || spell["id"].as_u64() == Some(id))
    {
        return or(word(&spell["n"]), || assignment_name(item));
    }
    assignment_name(item)
}

fn reader<'a>(room: Room, scope: Scope, prompt: &str, art: &Art, state: &State) -> Pane<'a> {
    let mut page = column![].spacing(4).height(Fill);
    if room.sections.is_empty() {
        let locked = scope == Scope::Talents && !room.message.is_empty();
        let message = or(room.message, || tr(WAITING).into());
        return if locked {
            let nodes = column((0..5).map(|_| {
                row((0..4).map(|_| {
                    container(panel(Space::new(0, 0)).width(42).height(42))
                        .center_x(Fill)
                        .center_y(Fill)
                        .into()
                }))
                .height(Fill)
                .into()
            }))
            .height(Fill);
            stack![
                row![
                    surface(nodes, Surface::List).width(Length::FillPortion(7)),
                    surface(Space::new(0, 0), Surface::Detail).width(Length::FillPortion(5)),
                ]
                .spacing(3)
                .height(Fill),
                container(lock_status(message, art))
                    .center_x(Fill)
                    .center_y(Fill),
            ]
            .width(Fill)
            .height(Fill)
            .into()
        } else {
            surface(
                container(note(message)).center_x(Fill).center_y(Fill),
                Surface::List,
            )
            .into()
        };
    }
    let disabled_finder = scope == Scope::GroupFinder && !room.message.is_empty();
    if !disabled_finder {
        add_text(&mut page, room.message.clone(), MUTED);
    }
    let index = state
        .sections
        .get(&scope)
        .and_then(|selection| {
            room.sections
                .get(selection.index)
                .filter(|section| section.title == selection.title)
                .map(|_| selection.index)
                .or_else(|| {
                    room.sections
                        .iter()
                        .position(|section| section.title == selection.title)
                })
        })
        .unwrap_or_else(|| room.initial.min(room.sections.len() - 1));
    let section = &room.sections[index];
    let bar = tabs(room.sections.iter().enumerate().map(|(i, section)| {
        let mut face = row![].spacing(5).align_y(iced::Alignment::Center);
        let fallback = match (scope, i) {
            (Scope::Spellbook, _) => "icon_spellbook",
            (Scope::Talents, _) => "icon_talents",
            (Scope::Professions, 0) => "prof_overview",
            (Scope::GroupFinder, 0) => "tab_listing",
            (Scope::GroupFinder, 1) => "tab_browse",
            (Scope::GroupFinder, _) => "tab_wholist",
            (Scope::Social, 0) => "tab_friends",
            (Scope::Social, 1) => "tab_guild",
            (Scope::Social, 2) => "tab_raid",
            (Scope::Social, _) => "icon_social",
            (Scope::Macros | Scope::Professions | Scope::Controller(_), _) => "",
        };
        if let Some(icon) = art
            .icon(section.icon)
            .or_else(|| (!fallback.is_empty()).then(|| art.kit(fallback)).flatten())
        {
            face = face.push(image_at(icon, 28));
        }
        face = face.push(text(section.title.clone()).font(SERIF).size(16));
        press(
            action(face, i == index),
            super::Message::Record(Message::Section(
                scope,
                Selection {
                    index: i,
                    title: section.title.clone(),
                    spell: None,
                },
            )),
        )
    }));
    let selected = state
        .entries
        .get(&(scope, index))
        .filter(|(title, _, _)| *title == section.title)
        .map(|(_, entry, hold)| (entry, *hold));
    let pane = if disabled_finder && section.entries.is_empty() && section.message.is_empty() {
        surface(
            container(lock_status(room.message, art))
                .center_x(Fill)
                .center_y(Fill),
            Surface::List,
        )
        .into()
    } else {
        if disabled_finder {
            page = page.push(note(room.message));
        }
        section_view(section, scope, index, selected, prompt, art)
    };
    page.push(bar).push(pane).into()
}

fn lock_status<'a>(message: String, art: &Art) -> Pane<'a> {
    let icon: Pane<'a> = art.kit("talent_lock").map_or_else(
        || heading(tr("Locked")).size(20).into(),
        |icon| image_at(icon, 28).into(),
    );
    panel(
        column![icon, note(message)]
            .spacing(7)
            .align_x(iced::Alignment::Center),
    )
    .width(Length::Shrink)
    .padding([12, 20])
    .into()
}

fn profession_overview<'a>(message: String, art: &Art) -> Pane<'a> {
    let card = |title: &'static str, artwork: &'static str| {
        surface_art(
            container(
                column![
                    heading(title).size(22),
                    note(tr("Visit a profession trainer in WoW."))
                ]
                .spacing(5)
                .align_x(iced::Alignment::Center),
            )
            .center_x(Fill)
            .center_y(Fill),
            Surface::Detail,
            art.kit(artwork),
        )
    };
    surface(
        column![
            card(tr("First Profession"), "prof_card"),
            card(tr("Second Profession"), "prof_card"),
            row![
                card(tr("Cooking"), "prof_small_cooking"),
                card(tr("Fishing"), "prof_small_fishing"),
                card(tr("First Aid"), "prof_small_firstaid"),
            ]
            .spacing(4)
            .height(Fill),
            note(message),
        ]
        .spacing(4)
        .height(Fill),
        Surface::List,
    )
    .into()
}

fn section_view<'a>(
    section: &Section,
    scope: Scope,
    section_index: usize,
    selection: Option<(&Selection, bool)>,
    prompt: &str,
    art: &Art,
) -> Pane<'a> {
    if scope == Scope::Professions && section_index == 0 && section.entries.is_empty() {
        return profession_overview(section.message.clone(), art);
    }
    let book = scope == Scope::Spellbook;
    let paper = matches!(scope, Scope::Spellbook | Scope::Controller(_));
    let (list_surface, detail_surface, art_left, art_right) = if paper {
        (
            Surface::BookLeft,
            Surface::BookRight,
            "book_page_left",
            "book_page_right",
        )
    } else {
        (Surface::List, Surface::Detail, "pane_left", "pane_right")
    };
    let selected = selection
        .and_then(|(selection, _)| {
            section
                .entries
                .get(selection.index)
                .filter(|entry| entry.title == selection.title && entry.spell == selection.spell)
                .map(|_| selection.index)
                .or_else(|| {
                    section.entries.iter().position(|entry| {
                        entry.title == selection.title && entry.spell == selection.spell
                    })
                })
        })
        .or_else(|| section.entries.iter().position(|entry| entry.highlighted))
        .or_else(|| {
            ((book || matches!(scope, Scope::Controller(_))) && !section.entries.is_empty())
                .then_some(0)
        });
    let code = scope == Scope::Macros;
    let mut grid = BTreeMap::new();
    let mut entries = Vec::new();
    for (index, entry) in section.entries.iter().enumerate() {
        let position = entry.position.filter(|key| !grid.contains_key(key));
        let face: Pane<'a> = if position.is_some() {
            let mut face = column![]
                .spacing(3)
                .width(Fill)
                .align_x(iced::Alignment::Center);
            if let Some(icon) = art.icon(entry.icon) {
                face = face.push(image_at(icon, 40));
            }
            if let Some(controller) = section.controller
                && let Some(position) = position
            {
                face = face.push(pad_badge(position, controller, art, 18));
            }
            let title = container(
                text(entry.title.clone())
                    .size(13)
                    .align_x(iced::alignment::Horizontal::Center),
            )
            .clip(true)
            .max_height(36);
            face.push(title).into()
        } else {
            let mut face = entry_face(entry, art, if book { 45 } else { 34 });
            if book && art.icon(entry.icon).is_none() {
                face = row![
                    container(
                        text("▤")
                            .shaping(text::Shaping::Advanced)
                            .size(24)
                            .color(GOLD)
                    )
                    .style(skin::panel)
                    .center_x(45)
                    .center_y(45),
                    face,
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center);
            }
            face.into()
        };
        let active = selected == Some(index);
        let mut control = action(face, active).width(Fill);
        if book {
            control = control.style(move |theme, status| {
                let mut style = skin::button_style(theme, skin::Button::Bronze, status);
                let visible = active || status != iced::widget::button::Status::Active;
                style.background = visible.then(|| color("#b5864c").scale_alpha(0.37).into());
                style.border.width = if visible { 1.0 } else { 0.0 };
                style.text_color = PAPER_INK;
                style
            });
        }
        if position.is_some() {
            control = control.height(Fill).padding([3, 4]);
        }
        let select = |hold| {
            super::Message::Record(Message::Entry(
                scope,
                Selection {
                    index: section_index,
                    title: section.title.clone(),
                    spell: None,
                },
                Selection {
                    index,
                    title: entry.title.clone(),
                    spell: entry.spell,
                },
                hold,
            ))
        };
        let control = if let Some(controller) = section.controller.filter(|_| entry.hold.is_some())
        {
            focus::hold_button(control, select(false), select(true), controller.hold)
        } else {
            press(control, select(false))
        };
        if let Some(position) = position {
            grid.insert(position, hint(control, entry.title.clone()));
        } else {
            entries.push(control);
        }
    }
    let mut list = column![].spacing(6);
    if book {
        list = list.push(heading(section.title.clone()).size(23).color(PAPER_INK));
    }
    if !section.message.is_empty() && section.macro_create.is_none() {
        let message = text(section.message.clone()).size(15);
        list = list.push(message);
    }
    if let Some(position) = section.macro_create {
        grid.insert(
            position,
            container(
                column![heading("+").size(34), note(tr("New"))].align_x(iced::Alignment::Center),
            )
            .style(skin::panel)
            .center_x(Fill)
            .center_y(Fill)
            .into(),
        );
    }
    if scope == Scope::Controller(4)
        && !grid.is_empty()
        && let Some(icon) = art
            .icon(section.icon)
            .or_else(|| art.texture("home_logo_base.png"))
    {
        grid.insert(
            (2, 2),
            container(image_at(icon, 62))
                .center_x(Fill)
                .center_y(Fill)
                .into(),
        );
    }
    if !grid.is_empty() || section.controller.is_some() {
        list = list.push(positioned(
            grid,
            &section.talent_links,
            scope,
            section.controller,
            art,
        ));
    }
    if book {
        let mut spells = entries.into_iter();
        list = list.push(
            column(std::iter::from_fn(move || {
                let left = spells.next()?;
                let right = spells
                    .next()
                    .unwrap_or_else(|| Space::with_width(Fill).into());
                Some(row![left, right].spacing(4).into())
            }))
            .spacing(4),
        );
    } else {
        list = list.push(column(entries).spacing(5));
    }
    let detail_prompt = if section.entries.is_empty() {
        String::new()
    } else {
        prompt.to_owned()
    };
    let mut detail = column![text(detail_prompt).size(15)].spacing(8);
    if let Some(entry) = selected.and_then(|index| section.entries.get(index)) {
        detail = match &entry.hold {
            Some(hold) => match selection.filter(|(selection, _)| selection.title == entry.title) {
                Some((_, true)) => {
                    column![heading("Hold"), entry_detail(hold, art, false)].spacing(7)
                }
                Some((_, false)) => {
                    column![heading("Press"), entry_detail(entry, art, false)].spacing(7)
                }
                None => column![
                    heading("Press"),
                    entry_detail(entry, art, false),
                    heading("Hold"),
                    entry_detail(hold, art, false)
                ]
                .spacing(7),
            },
            None => entry_detail(entry, art, code),
        };
        if let Some(spell) = entry.spell {
            detail = detail.push(press(
                action(text(tr("Bind")), false),
                super::Message::Spell(SpellAction::Start(spell)),
            ));
        }
        if code && entry.details.is_empty() {
            detail = detail.push(note(tr("Select this macro in WoW to receive its text.")));
        }
    }
    if section.macro_create.is_some() {
        detail = detail.push(note(section.message.clone()));
    }
    let list = pane_scroll(list);
    let list: Pane<'a> = if matches!(scope, Scope::Controller(_)) {
        container(list.height(Length::Shrink))
            .center_y(Fill)
            .width(Fill)
            .into()
    } else {
        list.into()
    };
    let left = surface_art(list, list_surface, art.kit(art_left));
    if section.entries.is_empty()
        && !matches!(scope, Scope::Macros | Scope::Social | Scope::Controller(_))
    {
        return left.into();
    }
    row![
        left.width(Length::FillPortion(7)),
        surface_art(pane_scroll(detail), detail_surface, art.kit(art_right))
            .width(Length::FillPortion(5)),
    ]
    .spacing(if paper { 0 } else { 3 })
    .height(Fill)
    .into()
}

const GRID_GAP: f32 = 5.;

fn positioned<'a>(
    mut cells: BTreeMap<(i32, i32), Pane<'a>>,
    nodes: &BTreeMap<u64, TalentNode>,
    scope: Scope,
    controller: Option<controller::Display>,
    art: &Art,
) -> Pane<'a> {
    let is_talent = scope == Scope::Talents;
    let is_controller = matches!(scope, Scope::Controller(0..=3));
    let radial = scope == Scope::Controller(4);
    let fit_width = is_controller || radial;
    let columns = cells
        .keys()
        .map(|(x, _)| x + 1)
        .max()
        .unwrap_or(1)
        .max(if is_talent {
            4
        } else if radial {
            5
        } else {
            6
        });
    let rows = cells.keys().map(|(_, y)| y + 1).max().unwrap_or(1);
    let rows = if is_controller {
        rows.max(3)
    } else if radial {
        rows.max(5)
    } else {
        rows
    };
    let (width, height) = match scope {
        Scope::Talents => (106., 84.),
        Scope::Controller(_) => (82., 86.),
        _ => (84., 82.),
    };
    let grid_width = columns as f32 * (width + GRID_GAP) - GRID_GAP;
    let grid_height = rows as f32 * (height + GRID_GAP) - GRID_GAP;
    let grid = column((0..rows).map(|y| {
        row((0..columns).map(|x| {
            container(cells.remove(&(x, y)).unwrap_or_else(|| {
                if let Some(controller) = controller
                    && PAD_POSITIONS.contains(&(x, y))
                {
                    panel(pad_badge((x, y), controller, art, 23))
                        .center_x(Fill)
                        .center_y(Fill)
                        .into()
                } else {
                    Space::new(0, 0).into()
                }
            }))
            .width(if fit_width {
                Length::Fill
            } else {
                Length::Fixed(width)
            })
            .height(height)
            .into()
        }))
        .spacing(GRID_GAP)
        .into()
    }))
    .spacing(GRID_GAP);
    if fit_width {
        return container(grid).width(Fill).max_width(grid_width).into();
    }
    let links = LinkPaths {
        segments: nodes
            .values()
            .flat_map(|node| {
                node.links.iter().filter_map(|key| {
                    nodes
                        .get(key)
                        .filter(|target| node.position != target.position)
                        .map(|target| (node.position, target.position))
                })
            })
            .collect(),
        width,
        height,
    };
    let tree = stack![canvas(links).width(grid_width).height(grid_height), grid,];
    scrollable(tree)
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new(),
        ))
        .into()
}

struct LinkPaths {
    segments: Vec<((i32, i32), (i32, i32))>,
    width: f32,
    height: f32,
}

impl canvas::Program<super::Message> for LinkPaths {
    type State = ();

    fn draw(
        &self,
        _: &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let center = |(x, y): (i32, i32)| {
            Point::new(
                x as f32 * (self.width + GRID_GAP) + self.width / 2.,
                y as f32 * (self.height + GRID_GAP) + self.height / 2.,
            )
        };
        let tint = color("#bc9964");
        for (from, to) in &self.segments {
            let start = center(*from);
            let end = center(*to);
            let dx = end.x - start.x;
            let dy = end.y - start.y;
            let distance = dx.hypot(dy);
            let vx = dx / distance;
            let vy = dy / distance;
            let gap = (self.width / 2. / vx.abs()).min(self.height / 2. / vy.abs());
            let tip = Point::new(end.x - vx * gap, end.y - vy * gap);
            frame.stroke(
                &canvas::Path::line(start, tip),
                canvas::Stroke::default().with_width(2.).with_color(tint),
            );
            frame.fill(
                &canvas::Path::new(|path| {
                    path.move_to(tip);
                    path.line_to(Point::new(
                        tip.x - 7. * vx - 4. * vy,
                        tip.y - 7. * vy + 4. * vx,
                    ));
                    path.line_to(Point::new(
                        tip.x - 7. * vx + 4. * vy,
                        tip.y - 7. * vy - 4. * vx,
                    ));
                    path.close();
                }),
                tint,
            );
        }
        vec![frame.into_geometry()]
    }
}

fn spellbook(book: &Value) -> Room {
    if !book["lines"].is_array() {
        return Room::default();
    }
    let mut by_line = BTreeMap::<u64, Vec<&Value>>::new();
    for item in rows(&book["items"], 400) {
        if let Some(line) = count(&item["ln"]).filter(|n| *n > 0) {
            by_line.entry(line).or_default().push(item);
        }
    }
    let mut sections = Vec::new();
    let mut seen = BTreeSet::new();
    for line in rows(&book["lines"], 25) {
        let Some(id) =
            count(&line["k"]).filter(|n| *n > 0 && !flag(&line["hide"]) && seen.insert(*n))
        else {
            continue;
        };
        let mut items = by_line.remove(&id).unwrap_or_default();
        items.sort_by_key(|item| !word(&item["pf"]).is_empty());
        let entries = spell_rows(items, book, false);
        let message = visible(entries.is_empty(), "No spells on this tab.");
        let mut section = Section::new(
            or(word(&line["n"]), || {
                tr_format("Skill line {id}", &[("id", &id)])
            }),
            entries,
            message,
        );
        section.icon = icon_id(&line["i"]);
        sections.push(section);
    }
    let pet = &book["pet"];
    if flag(&pet["book"])
        && pet["items"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
    {
        sections.push(Section::new(
            or(word(&pet["n"]), || tr("Pet").into()),
            spell_rows(rows(&pet["items"], 40), book, true),
            tr("No visible pet spells."),
        ));
    }
    let message = if flag(&book["cut"]) {
        tr("WoW sent a shortened spellbook.")
    } else if sections.is_empty() {
        tr("No spellbook tabs were reported.")
    } else {
        ""
    };
    Room {
        sections,
        message: message.into(),
        ..Room::default()
    }
}

fn spell_rows<'a>(
    items: impl IntoIterator<Item = &'a Value>,
    book: &Value,
    pet: bool,
) -> Vec<Entry> {
    items
        .into_iter()
        .filter_map(|item| {
            let kind = count(&item["t"]);
            if kind == Some(4)
                || (flag(&item["pas"]) && flag(&book["pas"]))
                || (flag(&item["low"]) && !flag(&book["ranks"]))
            {
                return None;
            }
            let title = word(&item["n"]);
            if title.is_empty() {
                return None;
            }
            let subtitle = if kind == Some(2) {
                count(&item["lvl"])
                    .filter(|n| *n > count(&book["lvl"]).unwrap_or(0))
                    .map(|n| tr_format("Available at level {n}", &[("n", &n)]))
                    .unwrap_or_else(|| tr("See your trainer").into())
            } else {
                joined([
                    word(&item["sub"]),
                    visible(flag(&item["pas"]), "Passive"),
                    visible(flag(&item["cmd"]), "Pet command"),
                ])
            };
            Some(Entry {
                title,
                subtitle,
                spell: Spell::from_entry(item, pet),
                icon: icon_id(&item["i"]),
                details: vec![
                    clean(&item["d"], 1000, false),
                    word(&item["rg"]["t"]),
                    word(&item["tl"]["t"]),
                ],
                ..Entry::default()
            })
        })
        .collect()
}

fn visible(test: bool, caption: &'static str) -> String {
    if test {
        tr(caption).into()
    } else {
        String::new()
    }
}

fn fraction(a: &Value, b: &Value) -> String {
    count(a)
        .map(|a| {
            count(b)
                .map(|b| format!("{a} / {b}"))
                .unwrap_or_else(|| a.to_string())
        })
        .unwrap_or_default()
}

fn talents(tree: &Value, selected_doc: &Value) -> Room {
    if !tree.is_object() {
        return Room::default();
    }
    if tree["use"].as_bool() == Some(false) {
        return Room {
            message: or(word(&tree["lockw"]), || {
                count(&tree["unlock"])
                    .filter(|n| *n > 0)
                    .map(|n| tr_format("Talents unlock at level {n}.", &[("n", &n)]))
                    .unwrap_or_else(|| "Talents are locked.".into())
            }),
            ..Room::default()
        };
    }
    let mut schools = BTreeMap::new();
    for (i, school) in list(&tree["groups"], 8)
        .enumerate()
        .filter(|(_, value)| value.is_object())
    {
        let mut section = Section::new(
            or(word(&school["n"]), || {
                tr_format("School {number}", &[("number", &(i + 1))])
            }),
            Vec::new(),
            tr("No talents in this school."),
        );
        section.icon = icon_id(&school["i"]);
        schools.insert(i as u64 + 1, section);
    }
    let detail = selected_doc.get("sel").unwrap_or(selected_doc);
    let selected = count(&detail["id"]).filter(|_| !flag(&detail["none"]));
    let selected_school = number(&selected_doc["sch"], 1, 8);
    let mut school_of_selection = None;
    for node in rows(&tree["nodes"], 512) {
        let Some(id) = count(&node["id"]).filter(|n| *n > 0) else {
            continue;
        };
        let school = count(&node["g"])
            .filter(|key| *key != 0 && schools.contains_key(key))
            .unwrap_or(0);
        let status = match node["st"].as_str().unwrap_or("") {
            "full" => tr("Max rank"),
            "part" => tr("Partially ranked"),
            "open" => tr("Available"),
            "locked" => tr("Locked"),
            "grey" => tr("Unavailable"),
            _ => "",
        };
        let pending = match node["pend"].as_str().unwrap_or("") {
            "+" => tr("Staged addition"),
            "-" => tr("Staged removal"),
            _ => "",
        };
        let rank = fraction(&node["rk"], &node["max"]);
        let highlighted = selected == Some(id) && selected_school.is_none_or(|key| key == school);
        let mut details = Vec::new();
        if highlighted {
            school_of_selection = Some(school);
            details.extend([
                clean(&detail["d"], 1000, false),
                prefixed("Next rank: ", clean(&detail["dn"], 1000, false)),
            ]);
            for (key, field, prefix) in [("req", "t", ""), ("from", "n", tr("Prerequisite: "))] {
                for item in rows(&detail[key], 32) {
                    let text = word(&item[field]);
                    if !text.is_empty() {
                        details.push(format!(
                            "{prefix}{text} ({})",
                            if flag(&item["met"]) { "met" } else { "unmet" }
                        ));
                    }
                }
            }
        }
        let entry = Entry {
            title: or(word(&node["n"]), || {
                tr_format("Talent {id}", &[("id", &id)])
            }),
            subtitle: joined([prefixed("Rank ", rank), status.into(), pending.into()]),
            details,
            icon: icon_id(&node["i"]),
            highlighted,
            position: number(&node["c"], 0, 15)
                .zip(number(&node["r"], 0, 15))
                .map(|(x, y)| (x as i32, y as i32)),
            ..Entry::default()
        };
        let section = schools
            .entry(school)
            .or_insert_with(|| Section::new(tr("Other talents"), Vec::new(), ""));
        if let Some(position) = entry.position
            && !section
                .talent_links
                .values()
                .any(|node| node.position == position)
        {
            let links = list(&node["to"], 32).filter_map(count).collect();
            section
                .talent_links
                .entry(id)
                .or_insert(TalentNode { position, links });
        }
        section.entries.push(entry);
    }
    let other = schools.remove(&0);
    let initial = school_of_selection
        .and_then(|school| {
            if school == 0 {
                Some(schools.len())
            } else {
                schools.keys().position(|key| *key == school)
            }
        })
        .unwrap_or(0);
    let sections: Vec<_> = schools
        .into_values()
        .chain(other)
        .map(|mut section| {
            if !section.entries.is_empty() {
                section.message.clear();
            }
            section
        })
        .collect();
    let pool = &tree["pool"];
    let spec = number(&tree["g"], 1, 2)
        .zip(number(&tree["ng"], 1, 2))
        .filter(|(_, maximum)| *maximum > 1)
        .map(|(current, maximum)| {
            tr_format(
                "Specialization {current} / {maximum}",
                &[("current", &current), ("maximum", &maximum)],
            )
        })
        .unwrap_or_default();
    let message = joined([
        stat("Unspent points:", &pool["have"]),
        stat("Spent:", &pool["spent"]),
        visible(flag(&tree["staged"]), "Staged changes"),
        spec,
    ]);
    let message = or(message, || {
        visible(sections.is_empty(), "No talent tree was reported.")
    });
    Room {
        sections,
        message,
        initial,
    }
}

fn prefixed(prefix: &'static str, text: String) -> String {
    if text.is_empty() {
        text
    } else {
        format!("{}{text}", tr(prefix))
    }
}

fn skill(item: &Value) -> String {
    let modifier = item["mod"]
        .as_i64()
        .filter(|value| *value != 0)
        .map(|value| format!("{value:+} modifier"))
        .unwrap_or_default();
    joined([
        prefixed("Skill ", fraction(&item["rank"], &item["max"])),
        modifier,
    ])
}

fn professions(overview: &Value, book: &Value) -> Room {
    if !overview["list"].is_array() {
        return Room::default();
    }
    let active = icon_id(&overview["open"]);
    let entries: Vec<_> = rows(&overview["list"], 7)
        .filter_map(|item| {
            let id = icon_id(&item["id"])?;
            let details = rows(&item["btn"], 2)
                .filter_map(|control| {
                    let name = word(&control["n"]);
                    if name.is_empty() {
                        return None;
                    }
                    Some(match number(&control["trk"], 0, 1) {
                        Some(1) => tr_format("{name} (on)", &[("name", &name)]),
                        Some(0) => tr_format("{name} (off)", &[("name", &name)]),
                        _ => name,
                    })
                })
                .collect();
            Some(Entry {
                title: or(word(&item["name"]), || {
                    tr_format("Profession {id}", &[("id", &id)])
                }),
                subtitle: skill(item),
                icon: icon_id(&item["icon"]),
                highlighted: active == Some(id),
                details,
                ..Entry::default()
            })
        })
        .collect();
    let empty = if entries.is_empty() {
        tr("No professions were reported.")
    } else {
        ""
    };
    let mut room = Room {
        sections: vec![Section::new(tr("Overview"), entries, empty)],
        ..Room::default()
    };
    if active.is_none() {
        room.message = tr("Open a profession in WoW to receive its recipes.").into();
        return room;
    }
    if active != icon_id(&book["id"])
        || word(&overview["who"]) != word(&book["who"])
        || flag(&overview["foreign"]) != flag(&book["foreign"])
        || !book["r"].is_array()
    {
        room.message = joined([
            word(&overview["openName"]),
            tr("Waiting for WoW to send the open recipe book.").into(),
        ]);
        return room;
    }
    let categories: HashMap<_, _> = rows(&book["cats"], 512)
        .filter_map(|item| count(&item["id"]).map(|id| (id, word(&item["name"]))))
        .collect();
    let entries: Vec<_> = rows(&book["r"], 2000)
        .filter_map(|recipe| {
            let id = icon_id(&recipe["id"])?;
            let category = count(&recipe["cat"])
                .and_then(|id| categories.get(&id))
                .cloned()
                .unwrap_or_default();
            let subtitle = joined([
                category,
                stat("Craftable:", &recipe["n"]),
                visible(flag(&recipe["track"]), "Tracked"),
            ]);
            let mut details = vec![
                clean(&recipe["desc"], 1000, false),
                stat("Cooldown, seconds:", &recipe["cd"]),
                word(&recipe["why"]),
            ];
            details.extend(
                rows(&recipe["tip"], 16).map(|item| joined([word(&item["t"]), word(&item["r"])])),
            );
            details.extend(
                rows(&recipe["req"], 32)
                    .filter(|req| !flag(&req["met"]))
                    .map(|req| prefixed("Requires: ", word(&req["name"]))),
            );
            let reagents = rows(&recipe["reag"], 32)
                .filter_map(|reagent| {
                    let name = or(word(&reagent["name"]), || {
                        if let Some(item) = icon_id(&reagent["item"]) {
                            tr_format("Item {item}", &[("item", &item)])
                        } else if let Some(currency) = icon_id(&reagent["cur"]) {
                            tr_format("Currency {currency}", &[("currency", &currency)])
                        } else {
                            String::new()
                        }
                    });
                    if name.is_empty() {
                        return None;
                    }
                    Some(
                        count(&reagent["need"])
                            .map(|n| format!("{n} × {name}"))
                            .unwrap_or(name),
                    )
                })
                .collect::<Vec<_>>();
            details.push(prefixed("Reagents: ", reagents.join(", ")));
            Some(Entry {
                title: or(word(&recipe["name"]), || {
                    tr_format("Recipe {id}", &[("id", &id)])
                }),
                subtitle,
                details,
                icon: icon_id(&recipe["icon"]).or_else(|| icon_id(&recipe["out"]["icon"])),
                highlighted: icon_id(&overview["sel"]) == Some(id),
                ..Entry::default()
            })
        })
        .collect();
    let note = joined([
        skill(book),
        visible(flag(&book["foreign"]), "Foreign recipe book"),
        visible(entries.is_empty(), "No learned recipes reported."),
    ]);
    room.sections.push(Section::new(
        or(word(&book["name"]), || tr("Recipes").into()),
        entries,
        note,
    ));
    room
}

fn member_bits(item: &Value) -> String {
    let role = match item["role"].as_str().unwrap_or("") {
        "TANK" => tr("Tank"),
        "HEALER" => tr("Healer"),
        "DAMAGER" => tr("Damage"),
        _ => "",
    };
    let class = or(word(&item["cn"]), || {
        let class = word(&item["cls"]).to_lowercase();
        let mut chars = class.chars();
        chars
            .next()
            .map(|first| format!("{}{}", first.to_uppercase(), chars.as_str()))
            .unwrap_or_default()
    });
    joined([stat("Level", &item["lvl"]), class, role.into()])
}

fn person(item: &Value) -> Option<Entry> {
    let title = or(word(&item["tag"]), || word(&item["n"]));
    if title.is_empty() {
        return None;
    }
    let status = if item["on"].as_bool() == Some(false) {
        tr("Offline")
    } else if flag(&item["dnd"]) {
        tr("Do not disturb")
    } else if flag(&item["afk"]) {
        tr("Away")
    } else if flag(&item["on"]) {
        tr("Online")
    } else {
        ""
    };
    let character = word(&item["char"]);
    let realm = word(&item["realm"]);
    let character = if !character.is_empty() && !realm.is_empty() {
        format!("{character}-{realm}")
    } else {
        character
    };
    let subtitle = joined([
        character,
        status.into(),
        member_bits(item),
        or(word(&item["zone"]), || word(&item["area"])),
        visible(count(&item["rank"]) == Some(2), "Group leader"),
        visible(flag(&item["me"]), "You"),
    ]);
    Some(Entry {
        title,
        subtitle,
        details: vec![
            joined([word(&item["guild"]), word(&item["rank"])]),
            word(&item["note"]),
            word(&item["onote"]),
        ],
        ..Entry::default()
    })
}

fn group_finder(doc: &Value, catalogue: &Value) -> Room {
    if !doc.is_object() && !catalogue["cats"].is_array() {
        return Room::default();
    }
    let mut names = HashMap::new();
    let categories = rows(&catalogue["cats"], 64)
        .filter_map(|category| {
            let id = icon_id(&category["id"])?;
            let details = rows(&category["acts"], 512)
                .filter_map(|activity| {
                    let id = icon_id(&activity["id"])?;
                    let name = or(word(&activity["n"]), || {
                        or(word(&activity["full"]), || {
                            tr_format("Activity {id}", &[("id", &id)])
                        })
                    });
                    names.insert(id, name.clone());
                    Some(joined([name, visible(flag(&activity["sv"]), "Saved")]))
                })
                .collect();
            Some(Entry {
                title: or(word(&category["n"]), || {
                    tr_format("Category {id}", &[("id", &id)])
                }),
                details,
                ..Entry::default()
            })
        })
        .collect();
    let activities = |ids: &Value| {
        list(ids, 80)
            .filter_map(icon_id)
            .map(|id| {
                names
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| tr_format("Activity {id}", &[("id", &id)]))
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    if !doc.is_object() {
        return Room {
            sections: vec![Section::new(tr("Listing"), categories, "")],
            message: tr("Waiting for WoW's Group Finder state.").into(),
            ..Room::default()
        };
    }
    let listing = &doc["me"];
    let listed = match listing["on"].as_bool() {
        Some(true) => tr("Your listing is active."),
        Some(false) => tr("No active listing."),
        None => "",
    };
    let listing = [
        listed.to_owned(),
        activities(&listing["acts"]),
        prefixed("Draft: ", activities(&doc["draft"]["acts"])),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join("\n");
    let search = &doc["search"];
    let results: Vec<_> = rows(&search["res"], 40)
        .filter_map(|item| {
            let id = icon_id(&item["id"])?;
            let subtitle = joined([
                stat("Members:", &item["n"]),
                member_bits(item),
                visible(flag(&item["self"]), "Your listing"),
                visible(flag(&item["del"]), "Delisted"),
                visible(flag(&item["npf"]), "New players welcome"),
            ]);
            let mut details = vec![activities(&item["acts"])];
            details.extend(
                rows(&item["mem"], 40)
                    .map(|member| joined([word(&member["n"]), member_bits(member)])),
            );
            Some(Entry {
                title: or(word(&item["leader"]), || {
                    tr_format("Listing {id}", &[("id", &id)])
                }),
                subtitle,
                details,
                ..Entry::default()
            })
        })
        .collect();
    let state = match search["st"].as_str().unwrap_or("") {
        "searching" => tr("WoW is searching."),
        "idle" => tr("Use Group Finder in WoW to search."),
        "failed" | "error" => tr("The search failed in WoW."),
        "timeout" => tr("The search timed out in WoW."),
        _ if !search.is_object() => tr("WoW has not sent any group listings."),
        _ => "",
    };
    let summary = count(&search["total"])
        .filter(|n| *n > results.len() as u64)
        .map(|n| {
            tr_format(
                "Showing {shown} of {total} results.",
                &[("shown", &results.len()), ("total", &n)],
            )
        })
        .unwrap_or_default();
    let browse = joined([state.into(), word(&search["why"]), summary]);
    let who = &doc["who"];
    let people: Vec<_> = rows(&who["list"], 50).filter_map(person).collect();
    let who = if !who.is_object() {
        tr("WoW has not sent the Who list.").into()
    } else if let Some(total) = count(&who["total"]).filter(|n| *n > people.len() as u64) {
        tr_format(
            "Showing {shown} of {total} players.",
            &[("shown", &people.len()), ("total", &total)],
        )
    } else {
        visible(flag(&who["none"]), "Use Who in WoW to request results.")
    };
    let message = if doc["on"].as_bool() == Some(false) {
        tr("Group Finder is disabled in WoW.").into()
    } else if [doc["prem"].as_bool(), doc["can"].as_bool()].contains(&Some(false)) {
        let message = or(word(&doc["cannot"]), || {
            tr("Premade Group Finder is unavailable.").into()
        });
        if message == "LEVEL_TOO_LOW" {
            tr("Group Finder unlocks at a higher level.").into()
        } else {
            message
        }
    } else {
        String::new()
    };
    Room {
        sections: vec![
            Section::new(tr("Listing"), categories, listing),
            Section::new(tr("Browse"), results, browse),
            Section::new(tr("Who"), people, who),
        ],
        message,
        ..Room::default()
    }
}

fn social(doc: &Value) -> Room {
    if !doc.is_object() {
        return Room::default();
    }
    let sections = [
        ("friends", tr("Friends"), 100),
        ("guild", tr("Guild"), 600),
        ("group", tr("Party / Raid"), 40),
        ("ignore", tr("Ignore"), 100),
    ]
    .into_iter()
    .map(|(key, title, limit)| {
        let part = &doc[key];
        let status = if !part.is_object() {
            tr("Waiting for this list from WoW.")
        } else if flag(&part["failed"]) {
            tr("WoW could not read this list.")
        } else if key == "guild" && part["inGuild"].as_bool() == Some(false) {
            tr("You are not in a guild.")
        } else if key == "guild" && flag(&part["hidden"]) {
            tr("WoW is hiding the guild roster.")
        } else if key == "group" && part["kind"] == "none" {
            tr("You are not in a party or raid.")
        } else {
            ""
        };
        if !status.is_empty() {
            return Section::new(title, Vec::new(), status);
        }
        let mut entries: Vec<_> = rows(&part["bn"], if key == "friends" { 200 } else { 0 })
            .filter_map(person)
            .collect();
        entries.extend(rows(&part["list"], limit).filter_map(person));
        let message = if key == "guild" {
            let line = joined([
                word(&part["name"]),
                word(&part["rank"]),
                stat("Other members not sent:", &part["cut"]),
            ]);
            [line, clean(&part["motd"], 1000, false)]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
        } else if key == "group" && part["kind"] == "raid" {
            tr("Raid").into()
        } else if key == "group" && part["kind"] == "party" {
            tr("Party").into()
        } else {
            String::new()
        };
        Section::new(title, entries, message)
    })
    .collect();
    Room {
        sections,
        message: visible(
            flag(&doc["me"]["lock"]),
            "WoW reports a chat messaging lockdown.",
        ),
        ..Room::default()
    }
}

fn macros(doc: &Value) -> Room {
    if !doc.is_object() {
        return Room::default();
    }
    if flag(&doc["off"]) || !flag(&doc["ready"]) {
        return Room {
            message: if flag(&doc["off"]) {
                tr("Macros are disabled in WoW.").into()
            } else {
                tr("WoW has not loaded the macros yet.").into()
            },
            ..Room::default()
        };
    }
    let active = if doc["tab"] == "c" { "c" } else { "g" };
    let selected = number(&doc["cur"], 0, 23);
    let preview = &doc["mac"];
    let name = word(&preview["n"]);
    let body = or(
        list(&preview["lines"], 256)
            .filter(|line| line.is_string())
            .map(|line| clean(line, 255, true))
            .collect::<Vec<_>>()
            .join("\n"),
        || tr("Empty macro").into(),
    );
    let mut attached = false;
    let mut create = None;
    let mut entries: Vec<_> = list(&doc["cells"], 24)
        .enumerate()
        .filter_map(|(index, cell)| {
            if flag(&cell["plus"]) {
                create = Some((index as i32 % 6, index as i32 / 6));
                return None;
            }
            let title = word(&cell["n"]);
            if title.is_empty() {
                return None;
            }
            let highlighted = selected == Some(index as u64);
            let has_preview = highlighted && title == name;
            attached |= has_preview;
            Some(Entry {
                title,
                subtitle: visible(flag(&cell["lk"]), "Locked"),
                icon: icon_id(&cell["i"]),
                highlighted,
                details: if has_preview {
                    vec![body.clone()]
                } else {
                    Vec::new()
                },
                position: Some((index as i32 % 6, index as i32 / 6)),
                ..Entry::default()
            })
        })
        .collect();
    if !name.is_empty() && !attached {
        entries.push(Entry {
            title: name,
            subtitle: joined([
                tr("Selected in WoW").into(),
                visible(flag(&preview["lk"]), "Locked"),
            ]),
            icon: icon_id(&preview["i"]),
            highlighted: true,
            details: vec![body],
            ..Entry::default()
        });
    }
    let initial = usize::from(active == "c");
    let mut entries = Some(entries);
    let sections = [
        ("g", tr("General").into()),
        ("c", or(word(&doc["me"]), || tr("Character").into())),
    ]
    .into_iter()
    .map(|(key, title)| {
        let counts = &doc["cnt"][key];
        let slots = prefixed("Macro slots: ", fraction(&counts["n"], &counts["max"]));
        let (entries, note) = if key == active {
            let entries = entries.take().unwrap_or_default();
            let page = count(&doc["page"])
                .zip(count(&doc["pages"]))
                .map(|(page, max)| {
                    tr_format(
                        "WoW page {page} of {max}",
                        &[("page", &page), ("max", &max)],
                    )
                })
                .unwrap_or_default();
            let note = if create.is_some() {
                tr("Create macros in WoW.")
            } else if entries.is_empty() {
                tr("No macros were reported for this view.")
            } else {
                ""
            };
            (entries, joined([slots, page, note.into()]))
        } else {
            (
                Vec::new(),
                joined([slots, tr("WoW has not sent this tab's macros.").into()]),
            )
        };
        let mut section = Section::new(title, entries, note);
        if key == active {
            section.macro_create = create;
        }
        section
    })
    .collect();
    Room {
        sections,
        initial,
        ..Room::default()
    }
}

const PAD_POSITIONS: [(i32, i32); 8] = [
    (0, 1),
    (1, 0),
    (2, 1),
    (1, 2),
    (3, 1),
    (4, 0),
    (5, 1),
    (4, 2),
];
const DIRECTIONS: [(&str, &str); 4] = [
    ("D-pad Left", "◀"),
    ("D-pad Up", "▲"),
    ("D-pad Right", "▶"),
    ("D-pad Down", "▼"),
];

fn button_name(slot: usize, controller: controller::Display) -> &'static str {
    Face::for_slot(slot).map_or_else(
        || DIRECTIONS[slot].0,
        |face| controller.glyphs.badge(face).name,
    )
}

fn pad_badge<'a>(
    position: (i32, i32),
    controller: controller::Display,
    art: &Art,
    size: u16,
) -> Pane<'a> {
    let Some(index) = PAD_POSITIONS
        .iter()
        .position(|&coordinates| coordinates == position)
    else {
        return Space::new(0, 0).into();
    };
    let slot = controller.at_position(index);
    if let Some(face) = Face::for_slot(slot) {
        let badge = controller.glyphs.badge(face);
        if let Some(icon) = art.kit(badge.art) {
            return image_at(icon, size).into();
        }
        return text(badge.symbol)
            .shaping(text::Shaping::Advanced)
            .size(size)
            .color(badge.ink)
            .into();
    }
    text(DIRECTIONS[slot].1)
        .shaping(text::Shaping::Advanced)
        .size(size)
        .color(GOLD)
        .into()
}

pub(super) fn controller<'a>(
    world: &crate::world::World,
    art: &Art,
    room: &super::RoomState,
    controller: controller::Display,
    controls: Option<&crate::input_controls::InputControls>,
) -> Pane<'a> {
    let fields = &world.fields;
    let state = &room.records;
    let editor = buttons::Editor::new(world, art, controller, controls);
    if let Some(editor) = &editor
        && !editor.radial()
    {
        return editor.view(&room.spell_status);
    }
    const LAYERS: [(&str, &str); 4] =
        [("n", "Base"), ("lt", "ZL"), ("rt", "ZR"), ("lr", "ZL + ZR")];
    let actionbar = &fields["actionbar"];
    let padmap = &fields["padmap"];
    let party = &fields["partycfg"];
    let layouts = &actionbar["hud"]["L"];
    let modes = [
        tr("Live preview"),
        tr("Out of combat"),
        tr("In combat"),
        tr("Party mode"),
        tr("Spell radial"),
    ];
    let mode = if editor.is_some() {
        4
    } else {
        state.controller.min(modes.len() - 1)
    };
    let mode_tabs = tabs(modes.into_iter().enumerate().map(|(i, name)| {
        press(
            action(text(name).font(SERIF).size(16).center(), mode == i).height(36),
            super::Message::Record(Message::Controller(i)),
        )
    }));
    let mut title = row![heading(tr("Controller")).width(Fill)];
    if mode == 4 {
        title = title.push(press(
            action(text(tr("Open spell wheel")), false),
            super::Message::OpenSpellWheel,
        ));
    }
    let mut page = column![
        title,
        editor.as_ref().map_or(mode_tabs, buttons::Editor::tabs)
    ]
    .spacing(4)
    .height(Fill);
    if !room.spell_status.is_empty() {
        page = page.push(note(tr(&room.spell_status)));
    }
    let scope = Scope::Controller(mode);
    let mut sections = Vec::new();
    let initial;
    let prompt;
    if let Some(kind) = ["live", "normal", "combat", "party"].get(mode).copied() {
        initial = if kind == "live" {
            LAYERS
                .iter()
                .position(|(key, _)| Some(*key) == actionbar["activeLayer"].as_str())
                .unwrap_or(0)
        } else {
            0
        };
        prompt = tr("Select a button");
        for (index, (key, layer)) in LAYERS.into_iter().enumerate() {
            let mut entries = Vec::new();
            if kind == "live" {
                for action in rows(&layouts[key], 8) {
                    let Some(slot) = number(&action["p"], 1, 8) else {
                        continue;
                    };
                    let kind = action["k"].as_str().unwrap_or("");
                    let state = rows(&actionbar["hudS"]["L"][key], 8)
                        .find(|row| row["p"].as_u64() == Some(slot))
                        .unwrap_or(&Value::Null);
                    let look = &actionbar["hudS"]["F"][format!("{key}{slot}")];
                    if kind.is_empty() || look["e"].as_u64() == Some(0) {
                        continue;
                    }
                    let fixed = match action["fx"].as_str().unwrap_or(kind) {
                        "interact" => tr("Interact"),
                        "inspect" => tr("Inspect"),
                        "back" => tr("Back"),
                        "jump" => tr("Jump"),
                        _ => kind,
                    };
                    let cooldown =
                        if controller.cooldown_numbers && state["u"] != 0 && state["m"] != 1 {
                            world
                                .docs
                                .holds
                                .action_cd(
                                    index,
                                    slot as usize - 1,
                                    action,
                                    actionbar["hudS"]["c"] == true,
                                )
                                .and_then(|cd| cd.label(std::time::Instant::now()))
                        } else {
                            None
                        };
                    let state = if state["r"].as_u64() == Some(0) {
                        tr("Out of range")
                    } else if state["m"].as_u64() == Some(1) {
                        tr("Not enough power")
                    } else if state["u"].as_u64() == Some(0) {
                        tr("Unavailable")
                    } else {
                        ""
                    };
                    let slot = slot as usize - 1;
                    entries.push(Entry {
                        title: or(word(&action["n"]), || fixed.into()),
                        subtitle: joined([
                            button_name(slot, controller).into(),
                            cooldown.unwrap_or_default(),
                        ]),
                        position: Some(PAD_POSITIONS[controller.position_of(slot)]),
                        icon: icon_id(&look["i"]).or_else(|| icon_id(&action["i"])),
                        details: vec![state.into()],
                        ..Entry::default()
                    });
                }
            } else if kind == "party" {
                let prefix = match key {
                    "n" => "",
                    "lt" => "zl",
                    "rt" => "zr",
                    _ => continue,
                };
                for (slot, position) in [(4, "x"), (5, "y"), (6, "b"), (7, "a")] {
                    let assignment = match (prefix, position) {
                        ("", "y") => &party["yc"],
                        ("", "b") => &party["b"],
                        (_, "b") => continue,
                        _ => &party["slots"][format!("{prefix}{position}")],
                    };
                    if let Some(entry) = pad_assignment(slot, assignment, &Value::Null, controller)
                    {
                        entries.push(entry);
                    }
                }
            } else {
                let combat = kind == "combat";
                let Some(set) = rows(&padmap["sets"], 4)
                    .find(|set| count(&set["set"]) == Some(index as u64 + 1))
                else {
                    let mut section =
                        Section::new(tr(layer), Vec::new(), tr("Waiting for controller data"));
                    section.controller = Some(controller);
                    sections.push(section);
                    continue;
                };
                for slot in rows(&set["slots"], 8) {
                    let Some(position) = number(&slot["pos"], 1, 8) else {
                        continue;
                    };
                    let press = match (combat, slot["kind"].as_str()) {
                        (_, Some("none")) => &Value::Null,
                        (true, Some("fixed")) => &slot["cf"],
                        (true, _) => &slot["c"],
                        (false, Some("combat")) => &slot["o"],
                        (false, _) => slot,
                    };
                    if let Some(entry) = pad_assignment(
                        position as usize - 1,
                        press,
                        &slot[if combat { "hc" } else { "h" }],
                        controller,
                    ) {
                        entries.push(entry);
                    }
                }
            }
            let message = visible(entries.is_empty(), "No assignments for this layer.");
            let mut section = Section::new(tr(layer), entries, message);
            section.controller = Some(controller);
            sections.push(section);
        }
    } else {
        initial = 0;
        prompt = tr("Select a spell");
        for radial in rows(&fields["sradial"]["list"], 12) {
            let Some(index) = number(&radial["u"], 1, 12) else {
                continue;
            };
            const WHEEL: [(i32, i32); 8] = [
                (2, 0),
                (3, 1),
                (4, 2),
                (3, 3),
                (2, 4),
                (1, 3),
                (0, 2),
                (1, 1),
            ];
            let entries: Vec<_> = rows(&radial["items"], 12)
                .filter_map(controller_assignment)
                .enumerate()
                .map(|(index, mut entry)| {
                    entry.position = WHEEL.get(index).copied();
                    entry
                })
                .collect();
            let message = visible(entries.is_empty(), "No spells in this radial.");
            let mut section = Section::new(
                tr_format("Radial {index}", &[("index", &index)]),
                entries,
                message,
            );
            section.icon = icon_id(&radial["ic"]);
            sections.push(section);
        }
    }
    let message = visible(
        mode == 4 && sections.is_empty(),
        "Waiting for spell radials",
    );
    page = page.push(reader(
        Room {
            sections,
            message,
            initial,
        },
        scope,
        prompt,
        art,
        state,
    ));
    if let Some(key) = match mode {
        1 => Some("e"),
        2 => Some("f"),
        3 => Some("p"),
        _ => None,
    } {
        page = page.push(cast_belt(
            &fields["castbar"][key],
            &fields["spellbook"],
            art,
            |_, face| container(face).padding([5, 8]).style(skin::panel).into(),
        ));
    }
    page.into()
}

fn cast_belt<'a>(
    entries: &Value,
    book: &Value,
    art: &Art,
    control: impl Fn(BarSlot, Pane<'static>) -> Pane<'a>,
) -> Column<'a, super::Message> {
    let pane = column![heading(tr("Tap-to-cast bar")).size(15)].spacing(4);
    if !entries.is_array() {
        return pane.push(note(tr("Bar assignments unavailable")));
    }
    pane.push(
        row(BarSlot::ALL.map(|slot| {
            let entry = rows(entries, 8).find(|e| e["s"] == slot.number());
            let mut face = column![note(slot.number().to_string())]
                .width(Fill)
                .align_x(iced::Alignment::Center);
            if let Some(icon) = art.icon(entry.and_then(|entry| icon_id(&entry["i"]))) {
                face = face.push(image_at(icon, 30));
            } else {
                let name = entry
                    .map(|e| cast_slot_name(e, book))
                    .unwrap_or_else(|| "+".into());
                let short = if name.chars().count() > 7 {
                    format!("{}…", name.chars().take(6).collect::<String>())
                } else {
                    name
                };
                face = face.push(text(short).size(13).center());
            }
            container(control(slot, face.into())).width(Fill).into()
        }))
        .spacing(4),
    )
}

fn controller_assignment(doc: &Value) -> Option<Entry> {
    let name = assignment_name(doc);
    let icon = icon_id(&doc["i"]);
    if name.is_empty() && icon.is_none() {
        return None;
    }
    Some(Entry {
        title: or(name, || tr("Unknown assignment").into()),
        icon,
        details: vec![visible(doc["k"].as_bool() == Some(false), "Not learned")],
        ..Entry::default()
    })
}

fn pad_assignment(
    slot: usize,
    press: &Value,
    hold: &Value,
    controller: controller::Display,
) -> Option<Entry> {
    let press = controller_assignment(press);
    let mut hold = controller_assignment(hold);
    if press.is_none() && hold.is_none() {
        return None;
    }
    let name = button_name(slot, controller);
    if let Some(hold) = &mut hold {
        hold.subtitle = name.into();
    }
    let mut entry = press.unwrap_or_else(|| Entry::named("Unassigned".into()));
    entry.subtitle = name.into();
    entry.position = Some(PAD_POSITIONS[controller.position_of(slot)]);
    entry.hold = hold.map(Box::new);
    Some(entry)
}

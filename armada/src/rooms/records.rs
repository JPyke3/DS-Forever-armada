use super::{
    Art, Entry, INK, MUTED, Pane, action, add_text, clean, color, count, entry_detail, entry_face,
    flag, heading, hint, icon_id, image_at, joined, list, note, number, or, pane_scroll, panel,
    panel_style, press, rows, stat, tab, tabs, word,
};
use iced::widget::{Column, Space, column, container, row, scrollable, text};
use iced::widget::{canvas, stack};
use iced::{Fill, Length};
use iced::{Point, Rectangle, Renderer, Theme};
use serde_json::Value;
use std::collections::BTreeMap;
use std::collections::{BTreeSet, HashMap};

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
}

#[derive(Clone, Debug)]
pub enum Message {
    Section(Scope, Selection),
    Entry(Scope, Selection, Selection),
    Controller(usize),
}

#[derive(Default)]
pub struct State {
    sections: HashMap<Scope, Selection>,
    entries: HashMap<(Scope, usize), (String, Selection)>,
    controller: usize,
}

impl State {
    pub fn update(&mut self, message: Message) {
        match message {
            Message::Section(scope, section) => {
                self.sections.insert(scope, section);
            }
            Message::Entry(scope, section, entry) => {
                self.entries
                    .insert((scope, section.index), (section.title, entry));
            }
            Message::Controller(mode) => self.controller = mode,
        }
    }
}

pub(super) fn view<'a>(name: &str, fields: &Value, art: &Art, state: &State) -> Pane<'a> {
    let (scope, room, prompt) = match name {
        "spellbook" | "spells" => (
            Scope::Spellbook,
            spellbook(&fields["spellbook"]),
            "Select a spell",
        ),
        "talents" => (
            Scope::Talents,
            talents(&fields["talents"], &fields["talentsel"]),
            "Select a talent",
        ),
        "professions" => (
            Scope::Professions,
            professions(&fields["professions"], &fields["recipes"]),
            "Select a recipe",
        ),
        "group finder" | "groupfinder" => (
            Scope::GroupFinder,
            group_finder(&fields["groupfinder"], &fields["groupcatalogue"]),
            "Select an entry",
        ),
        "social" => (Scope::Social, social(&fields["social"]), "Select a player"),
        "macros" => (Scope::Macros, macros(&fields["macros"]), "Select a macro"),
        _ => return panel(note(WAITING)).height(Fill).into(),
    };
    reader(room, scope, prompt, art, state)
}

fn reader<'a>(room: Room, scope: Scope, prompt: &str, art: &Art, state: &State) -> Pane<'a> {
    let mut page = column![].spacing(8).height(Fill);
    add_text(&mut page, room.message.clone(), MUTED);
    if room.sections.is_empty() {
        return if room.message.is_empty() {
            page.push(note(WAITING)).into()
        } else {
            page.into()
        };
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
        if let Some(icon) = art.icon(section.icon) {
            face = face.push(image_at(icon, 22));
        }
        face = face.push(text(section.title.clone()).size(14));
        press(
            action(face, i == index),
            super::Message::Record(Message::Section(
                scope,
                Selection {
                    index: i,
                    title: section.title.clone(),
                },
            )),
        )
    }));
    let selected = state
        .entries
        .get(&(scope, index))
        .filter(|(title, _)| *title == section.title)
        .map(|(_, entry)| entry);
    let pane = section_view(section, scope, index, selected, prompt, art);
    page.push(bar).push(pane).into()
}

fn section_view<'a>(
    section: &Section,
    scope: Scope,
    section_index: usize,
    selection: Option<&Selection>,
    prompt: &str,
    art: &Art,
) -> Pane<'a> {
    if section.entries.is_empty() {
        return panel(note(or(section.message.clone(), || "No entries.".into())))
            .height(Fill)
            .into();
    }
    let mut content = column![].spacing(8).height(Fill);
    add_text(&mut content, section.message.clone(), MUTED);
    let selected = selection
        .and_then(|selection| {
            section
                .entries
                .get(selection.index)
                .filter(|entry| entry.title == selection.title)
                .map(|_| selection.index)
                .or_else(|| {
                    section
                        .entries
                        .iter()
                        .position(|entry| entry.title == selection.title)
                })
        })
        .or_else(|| section.entries.iter().position(|entry| entry.highlighted));
    let is_talent = scope == Scope::Talents;
    let code = scope == Scope::Macros;
    let mut grid = BTreeMap::new();
    let mut entries = column![].spacing(4);
    for (index, entry) in section.entries.iter().enumerate() {
        let position = entry.position.filter(|key| !grid.contains_key(key));
        let face: Pane<'a> = if position.is_some() {
            let mut face = column![].spacing(3).align_x(iced::Alignment::Center);
            if let Some(icon) = art.icon(entry.icon) {
                face = face.push(image_at(icon, if is_talent { 32 } else { 24 }));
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
            entry_face(entry, art, 30).into()
        };
        let mut control = action(face, selected == Some(index)).width(Fill);
        if position.is_some() {
            control = control.height(Fill);
        }
        let control = press(
            control,
            super::Message::Record(Message::Entry(
                scope,
                Selection {
                    index: section_index,
                    title: section.title.clone(),
                },
                Selection {
                    index,
                    title: entry.title.clone(),
                },
            )),
        );
        if let Some(position) = position {
            grid.insert(position, hint(control, entry.title.clone()));
        } else {
            entries = entries.push(control);
        }
    }
    let mut list = column![].spacing(6);
    if !grid.is_empty() {
        list = list.push(positioned(grid, &section.talent_links, is_talent));
    }
    let mut detail = column![note(prompt.to_owned())].spacing(8);
    if let Some(entry) = selected.and_then(|index| section.entries.get(index)) {
        detail = entry_detail(entry, art, code);
        if code && entry.details.is_empty() {
            detail = detail.push(note("Select this macro in WoW to receive its text."));
        }
    }
    content
        .push(
            row![
                panel(pane_scroll(list.push(entries))).width(Length::FillPortion(5)),
                panel(pane_scroll(detail)).width(Length::FillPortion(4)),
            ]
            .spacing(8)
            .height(Fill),
        )
        .into()
}

const GRID_GAP: f32 = 5.;

fn positioned<'a>(
    mut cells: BTreeMap<(i32, i32), Pane<'a>>,
    nodes: &BTreeMap<u64, TalentNode>,
    is_talent: bool,
) -> Pane<'a> {
    let columns = cells
        .keys()
        .map(|(x, _)| x + 1)
        .max()
        .unwrap_or(1)
        .max(if is_talent { 4 } else { 6 });
    let rows = cells.keys().map(|(_, y)| y + 1).max().unwrap_or(1);
    let width = if is_talent { 106. } else { 80. };
    let height = if is_talent { 76. } else { 66. };
    let grid_width = columns as f32 * (width + GRID_GAP) - GRID_GAP;
    let grid_height = rows as f32 * (height + GRID_GAP) - GRID_GAP;
    let grid = column((0..rows).map(|y| {
        row((0..columns).map(|x| {
            container(
                cells
                    .remove(&(x, y))
                    .unwrap_or_else(|| Space::new(0, 0).into()),
            )
            .width(width)
            .height(height)
            .into()
        }))
        .spacing(GRID_GAP)
        .into()
    }))
    .spacing(GRID_GAP);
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
        let mut section = Section::new(
            or(word(&line["n"]), || format!("Skill line {id}")),
            spell_rows(items, book),
            "No spells on this tab.",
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
            or(word(&pet["n"]), || "Pet".into()),
            spell_rows(rows(&pet["items"], 40), book),
            "No visible pet spells.",
        ));
    }
    let message = if flag(&book["cut"]) {
        "WoW sent a shortened spellbook."
    } else if sections.is_empty() {
        "No spellbook tabs were reported."
    } else {
        ""
    };
    Room {
        sections,
        message: message.into(),
        ..Room::default()
    }
}

fn spell_rows<'a>(items: impl IntoIterator<Item = &'a Value>, book: &Value) -> Vec<Entry> {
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
                    .map(|n| format!("Available at level {n}"))
                    .unwrap_or_else(|| "See your trainer".into())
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

fn visible(test: bool, text: &str) -> String {
    if test { text.into() } else { String::new() }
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
                    .map(|n| format!("Talents unlock at level {n}."))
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
            or(word(&school["n"]), || format!("School {}", i + 1)),
            Vec::new(),
            "No talents in this school.",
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
            "full" => "Max rank",
            "part" => "Partially ranked",
            "open" => "Available",
            "locked" => "Locked",
            "grey" => "Unavailable",
            _ => "",
        };
        let pending = match node["pend"].as_str().unwrap_or("") {
            "+" => "Staged addition",
            "-" => "Staged removal",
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
            for (key, field, prefix) in [("req", "t", ""), ("from", "n", "Prerequisite: ")] {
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
            title: or(word(&node["n"]), || format!("Talent {id}")),
            subtitle: joined([prefixed("Rank ", rank), status.into(), pending.into()]),
            details,
            icon: icon_id(&node["i"]),
            highlighted,
            position: number(&node["c"], 0, 15)
                .zip(number(&node["r"], 0, 15))
                .map(|(x, y)| (x as i32, y as i32)),
        };
        let section = schools
            .entry(school)
            .or_insert_with(|| Section::new("Other talents", Vec::new(), ""));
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
        .map(|(current, maximum)| format!("Specialization {current} / {maximum}"))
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

fn prefixed(prefix: &str, text: String) -> String {
    if text.is_empty() {
        text
    } else {
        format!("{prefix}{text}")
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
                        Some(1) => format!("{name} (on)"),
                        Some(0) => format!("{name} (off)"),
                        _ => name,
                    })
                })
                .collect();
            Some(Entry {
                title: or(word(&item["name"]), || format!("Profession {id}")),
                subtitle: skill(item),
                icon: icon_id(&item["icon"]),
                highlighted: active == Some(id),
                details,
                ..Entry::default()
            })
        })
        .collect();
    let empty = if entries.is_empty() {
        "No professions were reported."
    } else {
        ""
    };
    let mut room = Room {
        sections: vec![Section::new("Overview", entries, empty)],
        ..Room::default()
    };
    if active.is_none() {
        room.message = "Open a profession in WoW to receive its recipes.".into();
        return room;
    }
    if active != icon_id(&book["id"])
        || word(&overview["who"]) != word(&book["who"])
        || flag(&overview["foreign"]) != flag(&book["foreign"])
        || !book["r"].is_array()
    {
        room.message = joined([
            word(&overview["openName"]),
            "Waiting for WoW to send the open recipe book.".into(),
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
                            format!("Item {item}")
                        } else if let Some(currency) = icon_id(&reagent["cur"]) {
                            format!("Currency {currency}")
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
                title: or(word(&recipe["name"]), || format!("Recipe {id}")),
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
        or(word(&book["name"]), || "Recipes".into()),
        entries,
        note,
    ));
    room
}

fn member_bits(item: &Value) -> String {
    let role = match item["role"].as_str().unwrap_or("") {
        "TANK" => "Tank",
        "HEALER" => "Healer",
        "DAMAGER" => "Damage",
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
        "Offline"
    } else if flag(&item["dnd"]) {
        "Do not disturb"
    } else if flag(&item["afk"]) {
        "Away"
    } else if flag(&item["on"]) {
        "Online"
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
                        or(word(&activity["full"]), || format!("Activity {id}"))
                    });
                    names.insert(id, name.clone());
                    Some(joined([name, visible(flag(&activity["sv"]), "Saved")]))
                })
                .collect();
            Some(Entry {
                title: or(word(&category["n"]), || format!("Category {id}")),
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
                    .unwrap_or_else(|| format!("Activity {id}"))
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    if !doc.is_object() {
        return Room {
            sections: vec![Section::new("Listing", categories, "")],
            message: "Waiting for WoW's Group Finder state.".into(),
            ..Room::default()
        };
    }
    let listing = &doc["me"];
    let listed = match listing["on"].as_bool() {
        Some(true) => "Your listing is active.",
        Some(false) => "No active listing.",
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
                title: or(word(&item["leader"]), || format!("Listing {id}")),
                subtitle,
                details,
                ..Entry::default()
            })
        })
        .collect();
    let state = match search["st"].as_str().unwrap_or("") {
        "searching" => "WoW is searching.",
        "idle" => "Use Group Finder in WoW to search.",
        "failed" | "error" => "The search failed in WoW.",
        "timeout" => "The search timed out in WoW.",
        _ if !search.is_object() => "WoW has not sent any group listings.",
        _ => "",
    };
    let summary = count(&search["total"])
        .filter(|n| *n > results.len() as u64)
        .map(|n| format!("Showing {} of {n} results.", results.len()))
        .unwrap_or_default();
    let browse = joined([state.into(), word(&search["why"]), summary]);
    let who = &doc["who"];
    let people: Vec<_> = rows(&who["list"], 50).filter_map(person).collect();
    let who = if !who.is_object() {
        "WoW has not sent the Who list.".into()
    } else if let Some(total) = count(&who["total"]).filter(|n| *n > people.len() as u64) {
        format!("Showing {} of {total} players.", people.len())
    } else {
        visible(flag(&who["none"]), "Use Who in WoW to request results.")
    };
    let message = if doc["on"].as_bool() == Some(false) {
        "Group Finder is disabled in WoW.".into()
    } else if [doc["prem"].as_bool(), doc["can"].as_bool()].contains(&Some(false)) {
        let message = or(word(&doc["cannot"]), || {
            "Premade Group Finder is unavailable.".into()
        });
        if message == "LEVEL_TOO_LOW" {
            "Group Finder unlocks at a higher level.".into()
        } else {
            message
        }
    } else {
        String::new()
    };
    Room {
        sections: vec![
            Section::new("Listing", categories, listing),
            Section::new("Browse", results, browse),
            Section::new("Who", people, who),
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
        ("friends", "Friends", 100),
        ("guild", "Guild", 600),
        ("group", "Party / Raid", 40),
        ("ignore", "Ignore", 100),
    ]
    .into_iter()
    .map(|(key, title, limit)| {
        let part = &doc[key];
        let status = if !part.is_object() {
            "Waiting for this list from WoW."
        } else if flag(&part["failed"]) {
            "WoW could not read this list."
        } else if key == "guild" && part["inGuild"].as_bool() == Some(false) {
            "You are not in a guild."
        } else if key == "guild" && flag(&part["hidden"]) {
            "WoW is hiding the guild roster."
        } else if key == "group" && part["kind"] == "none" {
            "You are not in a party or raid."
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
            "Raid".into()
        } else if key == "group" && part["kind"] == "party" {
            "Party".into()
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
                "Macros are disabled in WoW.".into()
            } else {
                "WoW has not loaded the macros yet.".into()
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
        || "Empty macro".into(),
    );
    let mut attached = false;
    let mut create = false;
    let mut entries: Vec<_> = list(&doc["cells"], 24)
        .enumerate()
        .filter_map(|(index, cell)| {
            if flag(&cell["plus"]) {
                create = true;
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
            })
        })
        .collect();
    if !name.is_empty() && !attached {
        entries.push(Entry {
            title: name,
            subtitle: joined([
                "Selected in WoW".into(),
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
        ("g", "General".into()),
        ("c", or(word(&doc["me"]), || "Character".into())),
    ]
    .into_iter()
    .map(|(key, title)| {
        let counts = &doc["cnt"][key];
        let slots = prefixed("Macro slots: ", fraction(&counts["n"], &counts["max"]));
        let (entries, note) = if key == active {
            let entries = entries.take().unwrap_or_default();
            let page = count(&doc["page"])
                .zip(count(&doc["pages"]))
                .map(|(page, max)| format!("WoW page {page} of {max}"))
                .unwrap_or_default();
            let note = if create {
                "Create macros in WoW."
            } else if entries.is_empty() {
                "No macros were reported for this view."
            } else {
                ""
            };
            (entries, joined([slots, page, note.into()]))
        } else {
            (
                Vec::new(),
                joined([slots, "WoW has not sent this tab's macros.".into()]),
            )
        };
        Section::new(title, entries, note)
    })
    .collect();
    Room {
        sections,
        initial,
        ..Room::default()
    }
}

pub(super) fn controller<'a>(fields: &Value, art: &Art, state: &State) -> Pane<'a> {
    const LAYERS: [(&str, &str); 4] =
        [("n", "Base"), ("lt", "ZL"), ("rt", "ZR"), ("lr", "ZL + ZR")];
    const POSITIONS: [&str; 8] = [
        "D-pad Left",
        "D-pad Up",
        "D-pad Right",
        "D-pad Down",
        "X",
        "Y",
        "B",
        "A",
    ];
    let actionbar = &fields["actionbar"];
    let padmap = &fields["padmap"];
    let party = &fields["partycfg"];
    let layouts = &actionbar["hud"]["L"];
    let modes = [
        "Live preview",
        "Out of combat",
        "In combat",
        "Party mode",
        "Spell radial",
    ];
    let mode = state.controller.min(modes.len() - 1);
    let mut page = column![tabs(modes.into_iter().enumerate().map(|(i, name)| {
        tab(
            name,
            mode == i,
            super::Message::Record(Message::Controller(i)),
        )
    }))]
    .spacing(8)
    .height(Fill);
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
        prompt = "Select a button";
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
                        "interact" => "Interact",
                        "inspect" => "Inspect",
                        "back" => "Back",
                        "jump" => "Jump",
                        _ => kind,
                    };
                    let state = if state["r"].as_u64() == Some(0) {
                        "Out of range"
                    } else if state["m"].as_u64() == Some(1) {
                        "Not enough power"
                    } else if state["u"].as_u64() == Some(0) {
                        "Unavailable"
                    } else {
                        ""
                    };
                    entries.push(Entry {
                        title: or(word(&action["n"]), || fixed.into()),
                        subtitle: POSITIONS[slot as usize - 1].into(),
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
                for position in ["X", "Y", "A"] {
                    let assignment = if key == "n" && position == "Y" {
                        &party["yc"]
                    } else {
                        &party["slots"][format!("{prefix}{}", position.to_ascii_lowercase())]
                    };
                    if let Some(entry) = controller_assignment(position, assignment, &Value::Null) {
                        entries.push(entry);
                    }
                }
            } else {
                let combat = kind == "combat";
                let Some(set) = rows(&padmap["sets"], 4)
                    .find(|set| count(&set["set"]) == Some(index as u64 + 1))
                else {
                    sections.push(Section::new(
                        layer,
                        Vec::new(),
                        "Waiting for controller data",
                    ));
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
                    if let Some(entry) = controller_assignment(
                        POSITIONS[position as usize - 1],
                        press,
                        &slot[if combat { "hc" } else { "h" }],
                    ) {
                        entries.push(entry);
                    }
                }
            }
            let message = visible(entries.is_empty(), "No assignments for this layer.");
            sections.push(Section::new(layer, entries, message));
        }
    } else {
        initial = 0;
        prompt = "Select a spell";
        for radial in rows(&fields["sradial"]["list"], 12) {
            let Some(index) = number(&radial["u"], 1, 12) else {
                continue;
            };
            let entries = rows(&radial["items"], 12)
                .filter_map(|item| controller_assignment("", item, &Value::Null))
                .collect();
            sections.push(Section::new(
                format!("Radial {index}"),
                entries,
                "No spells in this radial.",
            ));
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
        page = page.push(cast_belt(&fields["castbar"][key], art));
    }
    page.into()
}

fn cast_belt<'a>(entries: &Value, art: &Art) -> Column<'a, super::Message> {
    let pane = column![heading("Tap-to-cast bar").size(15)].spacing(4);
    if !entries.is_array() {
        return pane.push(note("Bar assignments unavailable"));
    }
    let mut slots = [None; 8];
    for entry in rows(entries, 32) {
        if let Some(index) = number(&entry["s"], 1, 8) {
            slots[index as usize - 1] = Some(entry);
        }
    }
    pane.push(tabs(slots.into_iter().enumerate().map(|(index, entry)| {
        let name = entry
            .map(assignment_name)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "Unassigned".into());
        let mut face = row![note(format!("{}", index + 1))]
            .spacing(5)
            .align_y(iced::Alignment::Center);
        if let Some(icon) = art.icon(entry.and_then(|entry| icon_id(&entry["i"]))) {
            face = face.push(image_at(icon, 22));
        }
        face = face.push(text(name).size(13).color(INK));
        container(face).padding([3, 6]).style(panel_style).into()
    })))
}

fn assignment_name(doc: &Value) -> String {
    or(word(&doc["n"]), || {
        or(word(&doc["key"]), || {
            icon_id(&doc["id"])
                .map(|id| format!("Game ID {id}"))
                .unwrap_or_default()
        })
    })
}

fn controller_assignment(position: &str, press: &Value, hold: &Value) -> Option<Entry> {
    let name = assignment_name(press);
    let hold_name = assignment_name(hold);
    let icon = icon_id(&press["i"]);
    if name.is_empty() && hold_name.is_empty() && icon.is_none() {
        return None;
    }
    Some(Entry {
        title: or(name, || "Unknown assignment".into()),
        subtitle: position.into(),
        icon,
        details: vec![
            visible(press["k"].as_bool() == Some(false), "Not learned"),
            prefixed("Hold: ", hold_name),
        ],
        ..Entry::default()
    })
}

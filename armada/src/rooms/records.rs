use super::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

const WAITING: &str = "Waiting for this room's data from WoW.";

#[derive(Default)]
struct Room {
    sections: Vec<Section>,
    message: String,
    initial: u32,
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

pub(super) fn render(name: &str, fields: &Value, art: &Art) -> gtk::Widget {
    let (room, prompt) = match name {
        "spellbook" | "spells" => (spellbook(&fields["spellbook"]), "Select a spell"),
        "talents" => (
            talents(&fields["talents"], &fields["talentsel"]),
            "Select a talent",
        ),
        "professions" => (
            professions(&fields["professions"], &fields["recipes"]),
            "Select a recipe",
        ),
        "group finder" | "groupfinder" => (
            group_finder(&fields["groupfinder"], &fields["groupcatalogue"]),
            "Select an entry",
        ),
        "social" => (social(&fields["social"]), "Select a player"),
        "macros" => (macros(&fields["macros"]), "Select a macro"),
        _ => (
            Room {
                message: WAITING.into(),
                ..Room::default()
            },
            "",
        ),
    };
    let page = column(8, &["reader-room"]);
    page.set_vexpand(true);
    add_text(&page, &room.message, &["reader-summary"]);
    if !room.sections.is_empty() {
        let tabs = styled(gtk::Notebook::new(), &["reader-tabs", "ds-room-tabs"]);
        tabs.set_vexpand(true);
        tabs.set_scrollable(true);
        for section in room.sections {
            let tab = row(5, &[]);
            if let Some(texture) = art.icon(section.icon) {
                tab.append(&image(&texture, 25));
            }
            add_text(&tab, &section.title, &["reader-tab-title"]);
            tabs.append_page(&section_view(section, prompt, art, name), Some(&tab));
        }
        tabs.connect_map(move |tabs| tabs.set_current_page(Some(room.initial)));
        page.append(&tabs);
    } else if room.message.is_empty() {
        add_text(&page, WAITING, &["reader-note"]);
    }
    page.upcast()
}

fn section_view(section: Section, prompt: &str, art: &Art, name: &str) -> gtk::Widget {
    let content = column(8, &["reader-content"]);
    margins(&content, 8);
    if section.entries.is_empty() {
        add_text(
            &content,
            &or(section.message, || "No entries.".into()),
            &["reader-note"],
        );
        return content.upcast();
    }
    add_text(&content, &section.message, &["reader-note"]);
    let panes = gtk::Paned::new(gtk::Orientation::Horizontal);
    panes.set_vexpand(true);
    panes.set_position(350);
    let entries = column(4, &[]);
    let grid = gtk::Grid::builder()
        .column_homogeneous(true)
        .column_spacing(5)
        .row_spacing(5)
        .build();
    let detail = column(8, &["reader-detail"]);
    margins(&detail, 10);
    add_text(&detail, prompt, &["reader-note"]);
    let mut occupied = BTreeSet::new();
    let mut initial = None;
    for entry in section.entries {
        let position = entry.position.filter(|position| occupied.insert(*position));
        let talent_node = name == "talents" && position.is_some();
        let control = styled(
            gtk::Button::new(),
            &[
                "reader-entry",
                if talent_node {
                    "reader-node"
                } else {
                    "reader-list-row"
                },
            ],
        );
        let face = if talent_node {
            control.set_valign(gtk::Align::Center);
            let face = column(3, &[]);
            if let Some(texture) = art.icon(entry.icon) {
                face.append(&image(&texture, 42));
            }
            let title = label(&entry.title, &["reader-entry-title"]);
            title.set_xalign(0.5);
            title.set_lines(2);
            title.set_ellipsize(gtk::pango::EllipsizeMode::End);
            face.append(&title);
            face
        } else {
            entry_face(&entry, art, 36)
        };
        control.set_child(Some(&face));
        accessible(&control, &entry.title);
        control.set_tooltip_text(Some(&entry.title));
        if entry.highlighted && initial.is_none() {
            initial = Some(control.clone());
        }
        if let Some((x, y)) = position {
            grid.attach(&control, x, y, 1, 1);
        } else {
            entries.append(&control);
        }
        let weak = detail.downgrade();
        let art = art.clone();
        let code = name == "macros";
        control.connect_clicked(move |_| {
            if let Some(detail) = weak.upgrade() {
                entry_detail(&detail, &entry, &art, code);
                if code && entry.details.is_empty() {
                    add_text(
                        &detail,
                        "Select this macro in WoW to receive its text.",
                        &["reader-note"],
                    );
                }
            }
        });
    }
    if !occupied.is_empty() {
        if section.talent_links.is_empty() {
            entries.prepend(&grid);
        } else {
            let tree = talent_grid(&grid, &occupied, section.talent_links);
            entries.prepend(&tree);
        }
    }
    panes.set_start_child(Some(&framed(
        &scroller(&entries),
        art.kit("pane_left"),
        "reader-left",
        1.,
    )));
    panes.set_end_child(Some(&framed(
        &scroller(&detail),
        art.kit("pane_right"),
        "reader-right",
        1.,
    )));
    content.append(&panes);
    if let Some(control) = initial {
        control.emit_clicked();
    }
    content.upcast()
}

fn talent_grid(
    grid: &gtk::Grid,
    occupied: &BTreeSet<(i32, i32)>,
    nodes: BTreeMap<u64, TalentNode>,
) -> gtk::Overlay {
    let columns = occupied
        .iter()
        .map(|(x, _)| x + 1)
        .max()
        .unwrap_or(0)
        .max(4);
    let rows = occupied.iter().map(|(_, y)| y + 1).max().unwrap_or(1);
    grid.set_row_homogeneous(true);
    for x in 0..columns {
        for y in 0..rows {
            if !occupied.contains(&(x, y)) {
                let empty = column(0, &["reader-node-space"]);
                grid.attach(&empty, x, y, 1, 1);
            }
        }
    }
    let lines = gtk::DrawingArea::new();
    lines.set_can_target(false);
    lines.set_draw_func(move |_, cr, width, height| {
        let spacing = 5.;
        let cell_width = (f64::from(width) - spacing * f64::from(columns - 1)) / f64::from(columns);
        let cell_height = (f64::from(height) - spacing * f64::from(rows - 1)) / f64::from(rows);
        let center = |(x, y): (i32, i32)| {
            (
                f64::from(x) * (cell_width + spacing) + cell_width / 2.,
                f64::from(y) * (cell_height + spacing) + cell_height / 2.,
            )
        };
        cr.set_source_rgb(0.64, 0.50, 0.30);
        cr.set_line_width(2.);
        for node in nodes.values() {
            let (x0, y0) = center(node.position);
            for link in &node.links {
                let Some(target) = nodes
                    .get(link)
                    .filter(|target| target.position != node.position)
                else {
                    continue;
                };
                let (x1, y1) = center(target.position);
                let distance = (x1 - x0).hypot(y1 - y0);
                if distance <= 1. {
                    continue;
                }
                let dx = (x1 - x0) / distance;
                let dy = (y1 - y0) / distance;
                let gap = 38_f64.min(distance / 2.);
                let (tip_x, tip_y) = (x1 - gap * dx, y1 - gap * dy);
                cr.move_to(x0, y0);
                cr.line_to(tip_x, tip_y);
                let _ = cr.stroke();
                let (base_x, base_y) = (tip_x - 9. * dx, tip_y - 9. * dy);
                cr.move_to(tip_x, tip_y);
                cr.line_to(base_x - 5. * dy, base_y + 5. * dx);
                cr.line_to(base_x + 5. * dy, base_y - 5. * dx);
                cr.close_path();
                let _ = cr.fill();
            }
        }
    });
    let tree = gtk::Overlay::new();
    tree.add_css_class("reader-tree");
    tree.set_vexpand(false);
    tree.set_child(Some(&lines));
    tree.add_overlay(grid);
    tree.set_measure_overlay(grid, true);
    tree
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
        .unwrap_or(0) as u32;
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
    let initial = u32::from(active == "c");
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

pub(super) fn controller(fields: &Value, art: &Art) -> gtk::Widget {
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
    let notebook = styled(gtk::Notebook::new(), &["reader-room", "ds-room-tabs"]);
    notebook.set_scrollable(true);
    notebook.set_vexpand(true);
    for (kind, title) in [
        ("live", "Live preview"),
        ("normal", "Out of combat"),
        ("combat", "In combat"),
        ("party", "Party mode"),
    ] {
        let tabs = styled(gtk::Notebook::new(), &["ds-room-tabs"]);
        tabs.set_scrollable(true);
        tabs.set_vexpand(true);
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
                    tabs.append_page(
                        &label("Waiting for controller data", &["reader-note"]),
                        Some(&label(layer, &[])),
                    );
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
            let pane = section_view(
                Section::new(layer, entries, message),
                "Select a button",
                art,
                "controller",
            );
            tabs.append_page(&pane, Some(&label(layer, &[])));
        }
        if kind == "live" {
            let active = LAYERS
                .iter()
                .position(|(key, _)| Some(*key) == actionbar["activeLayer"].as_str())
                .unwrap_or(0);
            tabs.connect_map(move |tabs| tabs.set_current_page(Some(active as u32)));
        }
        if let Some(key) = match kind {
            "normal" => Some("e"),
            "combat" => Some("f"),
            "party" => Some("p"),
            _ => None,
        } {
            let pane = column(8, &[]);
            pane.append(&tabs);
            pane.append(&cast_belt(&fields["castbar"][key], art));
            notebook.append_page(&pane, Some(&label(title, &[])));
        } else {
            notebook.append_page(&tabs, Some(&label(title, &[])));
        }
    }

    let radials = styled(gtk::Notebook::new(), &["ds-room-tabs"]);
    radials.set_scrollable(true);
    for radial in rows(&fields["sradial"]["list"], 12) {
        let Some(index) = number(&radial["u"], 1, 12) else {
            continue;
        };
        let name = format!("Radial {index}");
        let entries = rows(&radial["items"], 12)
            .filter_map(|item| controller_assignment("", item, &Value::Null))
            .collect();
        let pane = section_view(
            Section::new(&name, entries, "No spells in this radial."),
            "Select a spell",
            art,
            "controller",
        );
        radials.append_page(&pane, Some(&label(&name, &[])));
    }
    let radial: gtk::Widget = if radials.n_pages() == 0 {
        label("Waiting for spell radials", &["reader-note"]).upcast()
    } else {
        radials.upcast()
    };
    notebook.append_page(&radial, Some(&label("Spell radial", &[])));
    notebook.upcast()
}

fn cast_belt(entries: &Value, art: &Art) -> gtk::Box {
    let pane = column(3, &[]);
    add_text(&pane, "Tap-to-cast bar", &["controller-subhead"]);
    if !entries.is_array() {
        add_text(&pane, "Bar assignments unavailable", &["reader-note"]);
        return pane;
    }
    let belt = row(3, &[]);
    belt.set_homogeneous(true);
    let mut slots = [None; 8];
    for entry in rows(entries, 32) {
        if let Some(index) = number(&entry["s"], 1, 8) {
            slots[index as usize - 1] = Some(entry);
        }
    }
    for (index, entry) in slots.into_iter().enumerate() {
        let tile = column(2, &["controller-slot"]);
        let name = entry
            .map(assignment_name)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "Unassigned".into());
        if let Some(texture) = art.icon(entry.and_then(|entry| icon_id(&entry["i"]))) {
            tile.append(&image(&texture, 28));
        }
        let caption = label(&(index + 1).to_string(), &[]);
        caption.set_xalign(0.5);
        tile.append(&caption);
        tile.set_tooltip_text(Some(&name));
        accessible(&tile, &format!("{}: {name}", index + 1));
        belt.append(&tile);
    }
    pane.append(&belt);
    pane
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

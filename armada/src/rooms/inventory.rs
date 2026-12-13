pub(super) mod browse;

use crate::companion::controller::{self, Face};
use crate::input_controls::{
    InputControls,
    bags::{Action, Item},
};
use crate::localization::{tr, tr_format};

use super::{
    Art, EDGE, Entry, GOLD, INK, ITEM_QUALITY, MUTED, Message, Pane, QUEST_GREY, RoomState, SERIF,
    Surface, action, add_text, bag_actions::BagActions, clean, color, count, entry_detail, flag,
    heading, hint, icon_id, image_at, joined, list, location, note, number, or, pane_scroll, panel,
    portrait, press, quest_color, ratio, rows, skin, stat, surface, surface_art, tab, tabs, word,
};
use iced::widget::{Column, Space, column, container, image, progress_bar, row, stack, text};
use iced::{Color, Fill, Length};
use serde_json::Value;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

const MAX_SLOTS: u64 = 240;
const BAG_COLUMNS: usize = 6;
const MAX_ITEM_QUESTS: usize = 64;

fn is_quest(item: &Value) -> bool {
    flag(&item["quest"])
        || item["cls"] == 12
        || item["itype"] == "Quest"
        || item["qs"].is_array()
        || item["qst"].is_string()
}

fn quest_marked(item: &Value) -> bool {
    match item["qst"].as_str() {
        Some("done" | "notlog" | "none") => true,
        Some("start") => {
            let mut starts = rows(&item["qs"], MAX_ITEM_QUESTS)
                .filter(|q| flag(&q["st"]))
                .peekable();
            starts.peek().is_some() && starts.all(|q| q["ws"] == "done")
        }
        _ => false,
    }
}

fn quest_dot<'a>() -> Pane<'a> {
    let dot = container(Space::new(12, 12)).style(|_| {
        container::Style::default()
            .background(color(QUEST_GREY))
            .border(iced::border::rounded(7).width(2).color(Color::BLACK))
    });
    container(dot).padding(4).align_right(Fill).into()
}

pub(super) fn quest_lines(item: &Value, doc: &Value) -> Vec<(String, Color)> {
    let mut logged = Vec::new();
    let mut other = Vec::new();
    let grey = color(QUEST_GREY);
    for quest in rows(&item["qs"], MAX_ITEM_QUESTS) {
        let title = word(&quest["t"]);
        let tint = color(quest_color(quest, doc));
        if flag(&quest["st"]) {
            let mut line = if title.is_empty() {
                tr("Starts a quest").to_owned()
            } else {
                tr_format("Starts a quest: {title}", &[("title", &title)])
            };
            let status = quest["ws"].as_str();
            match status {
                Some("log") => line.push_str(tr(" (in your log)")),
                Some("done") => line.push_str(tr(" (already done)")),
                _ => {}
            }
            other.push((line, if status == Some("done") { grey } else { tint }));
        } else if flag(&quest["nl"]) {
            let caption = match (title.is_empty(), flag(&quest["dn"])) {
                (false, false) => "For {title} — not in your log",
                (false, true) => "For {title} — quest done",
                (true, false) => "For a quest — not in your log",
                (true, true) => "For a quest — quest done",
            };
            other.push((tr_format(caption, &[("title", &title)]), grey));
        } else if !title.is_empty() {
            logged.push((title, tint));
        }
    }
    if !logged.is_empty() {
        let heading = if logged.len() == 1 {
            tr("Quest").to_owned()
        } else {
            tr_format("Quests ({count})", &[("count", &logged.len())])
        };
        logged.insert(0, (heading, GOLD));
    } else if other.is_empty() && item["qst"] == "none" {
        other.push((tr("No quest in your log uses this").to_owned(), grey));
    }
    logged.extend(other);
    logged
}

#[derive(Default)]
pub(crate) struct Bag<'a> {
    slots: usize,
    pub(crate) info: Option<&'a Value>,
    items: BTreeMap<usize, &'a Value>,
    duplicates: BTreeSet<usize>,
}

impl<'a> Bag<'a> {
    pub(crate) fn contents(&self) -> impl Iterator<Item = (Item, &'a Value)> + '_ {
        self.items.iter().filter_map(|(slot, &row)| {
            if self.duplicates.contains(slot) {
                return None;
            }
            Some((Item::parse(row)?, row))
        })
    }
}

pub(crate) fn inventory(doc: &Value) -> BTreeMap<u64, Bag<'_>> {
    let mut bags = BTreeMap::<u64, Bag<'_>>::new();
    for info in rows(&doc["bags"], MAX_SLOTS as usize) {
        if let (Some(id), Some(slots)) = (
            number(&info["bag"], 0, 5),
            number(&info["slots"], 1, MAX_SLOTS),
        ) {
            bags.insert(
                id,
                Bag {
                    slots: slots as usize,
                    info: Some(info),
                    ..Bag::default()
                },
            );
        }
    }
    let explicit = !bags.is_empty();
    let mut loose = Vec::new();
    for item in rows(&doc["items"], MAX_SLOTS as usize) {
        if let (Some(id), Some(slot)) = (
            number(&item["bag"], 0, 5),
            number(&item["slot"], 1, MAX_SLOTS),
        ) {
            let bag = if explicit {
                bags.get_mut(&id)
            } else {
                Some(bags.entry(id).or_default())
            };
            if let Some(bag) = bag {
                if !explicit || slot as usize <= bag.slots {
                    if bag.items.insert(slot as usize, item).is_some() {
                        bag.duplicates.insert(slot as usize);
                    }
                    if !explicit {
                        bag.slots = bag.slots.max(slot as usize);
                    }
                }
            }
        } else if !explicit && item.get("bag").is_none() && item.get("slot").is_none() {
            loose.push(item);
        }
    }
    if !explicit {
        let other: usize = bags
            .iter()
            .filter(|(id, _)| **id > 0)
            .map(|(_, bag)| bag.slots)
            .sum();
        let backpack = bags.entry(0).or_default();
        let mut loose = loose.into_iter();
        for slot in 1..=MAX_SLOTS as usize {
            if let std::collections::btree_map::Entry::Vacant(entry) = backpack.items.entry(slot) {
                let Some(item) = loose.next() else { break };
                entry.insert(item);
                backpack.slots = backpack.slots.max(slot);
            }
        }
        let total = number(&doc["total"], 0, MAX_SLOTS).unwrap_or(0) as usize;
        backpack.slots = backpack.slots.max(total.saturating_sub(other));
        if other == 0 {
            backpack.info = Some(doc);
        }
    }
    bags.retain(|_, bag| bag.slots > 0);
    bags
}

pub(super) fn item_names(fields: &Value) -> Vec<String> {
    rows(&fields["bags"]["items"], MAX_SLOTS as usize)
        .map(|item| word(&item["name"]))
        .collect()
}

#[derive(Default)]
pub(super) struct BagState {
    browse: browse::Browser,
    pub search: super::search::Search,
    pub closed: BTreeSet<u64>,
    pub item: Option<(u64, usize)>,
    pub grouped: bool,
    pub hide_cursor: bool,
}

fn bag_name(id: u64, info: &Value) -> String {
    or(word(&info["name"]), || {
        if id == 0 {
            tr("Backpack").into()
        } else {
            tr_format("Bag {id}", &[("id", &id)])
        }
    })
}

fn live_key(actions: &BagActions) -> Option<(u64, usize)> {
    actions
        .cursor()
        .map(|slot| (u64::from(slot.bag), slot.slot as usize))
}

impl BagState {
    fn selected(&self, actions: &BagActions) -> Option<(u64, usize)> {
        let live = live_key(actions);
        if actions.modal() {
            live
        } else {
            self.item.or(live.filter(|_| !self.hide_cursor))
        }
    }

    pub(super) fn has_detail(&self, fields: &Value) -> bool {
        let actions = BagActions::new(fields, None);
        if actions.disenchant_open() {
            return false;
        }
        if actions.modal() {
            return true;
        }
        if self.grouped && !actions.trash_active() {
            return false;
        }
        if actions.carrying() {
            return true;
        }
        let Some((bag, slot)) = self.selected(&actions) else {
            return false;
        };
        !self.closed.contains(&bag)
            && inventory(actions.doc)
                .get(&bag)
                .and_then(|b| b.items.get(&slot))
                .is_some_and(|item| {
                    word(&item["name"])
                        .to_lowercase()
                        .contains(&self.search.query().trim().to_lowercase())
                })
    }
}

pub(super) struct Bags<'a> {
    header: Column<'a, Message>,
    grid: Pane<'a>,
    inspection: Option<Pane<'a>>,
}

impl<'a> Bags<'a> {
    pub(super) fn page(self) -> Pane<'a> {
        let list = container(self.grid).width(Length::FillPortion(3));
        let content = if let Some(inspection) = self.inspection {
            row![list, container(inspection).width(Length::FillPortion(2))].spacing(8)
        } else {
            row![list]
        };
        self.header.push(content.height(Fill)).into()
    }

    pub(super) fn pod(self) -> (Pane<'a>, Option<Pane<'a>>) {
        (self.header.push(self.grid).into(), self.inspection)
    }
}

pub(super) fn bags<'a>(
    fields: &'a Value,
    art: &Art,
    state: &'a BagState,
    controls: Option<&'a InputControls>,
    display: controller::Display,
) -> Bags<'a> {
    let actions = BagActions::new(fields, controls);
    if let Some(grid) = actions.disenchant(art, display) {
        return Bags {
            header: column![],
            grid,
            inspection: None,
        };
    }
    let doc = actions.doc;
    let trash = actions.trash_active();
    let grouped_view = state.grouped && !trash;
    let live_cursor = live_key(&actions);
    let selected = state.selected(&actions);
    let mut header = row![heading(tr(if trash { "Destroy mode" } else { "Bags" }))]
        .spacing(12)
        .align_y(iced::Alignment::Center);
    if let (Some(free), Some(total)) = (count(&doc["free"]), count(&doc["total"]))
        && free <= total
    {
        header = header.push(note(tr_format(
            "{free} free of {total}",
            &[("free", &free), ("total", &total)],
        )));
    }
    if !trash {
        header = header.push(press(
            action(
                text(tr(if grouped_view { "Slots" } else { "Grouped" })).size(14),
                grouped_view,
            ),
            Message::BagGrouped,
        ));
    }
    header = header.push(Space::with_width(Fill));
    if let Some(copper) = count(&doc["money"]) {
        for (name, amount, suffix) in [
            ("gold", copper / 10_000, "g"),
            ("silver", copper / 100 % 100, "s"),
            ("copper", copper % 100, "c"),
        ] {
            if amount == 0 && !(copper == 0 && suffix == "c") {
                continue;
            }
            header = if let Some(icon) = art
                .texture(&format!("ui/ui-{name}icon.png"))
                .or_else(|| art.kit(&format!("coin_{name}")))
            {
                header.push(row![note(amount.to_string()), image_at(icon, 15)].spacing(3))
            } else {
                header.push(note(format!("{amount}{suffix}")))
            };
        }
    }
    let search = state.search.field(tr("Search"), false);
    let inventory = inventory(doc);
    let show_bag_names = inventory.len() > 1;
    let query = state.search.query().trim().to_lowercase();
    let mut buttons = Vec::with_capacity(inventory.len());
    let empty_slot = art
        .texture("ui/ui-backpack-emptyslot.png")
        .or_else(|| art.kit("slot"));
    let mut body = column![].spacing(10);
    let mut visible_bags = false;
    let mut matching = false;
    let mut inspection = None;
    for (id, bag) in inventory {
        let info = bag.info.unwrap_or(&Value::Null);
        let name = bag_name(id, info);
        let caption = number(&info["free"], 0, bag.slots as u64)
            .map(|n| tr_format("{name}, {n} free", &[("name", &name), ("n", &n)]))
            .unwrap_or_else(|| name.clone());
        let shown = !state.closed.contains(&id);
        let face: Pane<'a> = if let Some(icon) = art.icon(icon_id(&info["icon"])).or_else(|| {
            if id == 0 {
                art.texture("ui/button-backpack-up.png")
                    .or_else(|| art.kit("icon_bags"))
            } else {
                art.texture("ui/ui-paperdoll-slot-bag.png")
            }
        }) {
            image_at(icon, 34).into()
        } else {
            text(name.clone()).font(SERIF).size(15).into()
        };
        buttons.push(hint(
            press(action(face, shown).height(48), Message::BagToggle(id)),
            caption,
        ));
        if !shown {
            continue;
        }
        visible_bags = true;
        if show_bag_names {
            body = body.push(heading(name).size(16));
        }
        for start in (1..=bag.slots).step_by(BAG_COLUMNS) {
            let mut line = row![].spacing(4).width(Fill);
            for slot in start..start + BAG_COLUMNS {
                let tile: Pane<'a> = if slot > bag.slots {
                    Space::with_width(Fill).into()
                } else if let Some(item) = bag
                    .items
                    .get(&slot)
                    .filter(|item| word(&item["name"]).to_lowercase().contains(&query))
                {
                    matching = true;
                    let name = or(word(&item["name"]), || tr("Unknown item").into());
                    let quantity = count(&item["count"]).filter(|n| *n > 1);
                    let quality = number(&item["quality"], 0, 8);
                    let quality_edge = quality
                        .filter(|quality| *quality > 1)
                        .map(|quality| color(ITEM_QUALITY[quality as usize]));
                    let is_quest = is_quest(item);
                    let face: Pane<'a> = if let Some(icon) = art.icon(icon_id(&item["icon"])) {
                        container(image(icon).width(Fill).height(Fill))
                            .center_x(Fill)
                            .center_y(Fill)
                            .into()
                    } else {
                        container(text(name.clone()).size(14).center())
                            .center_x(Fill)
                            .center_y(Fill)
                            .into()
                    };
                    let mut face = stack![face];
                    if let Some(quantity) = quantity {
                        face = face.push(
                            container(text(quantity.to_string()).size(14).color(Color::WHITE))
                                .align_right(Fill)
                                .align_bottom(Fill)
                                .padding(4),
                        );
                    }
                    if is_quest {
                        face = face.push(container(heading("!").size(18)).padding(4));
                        if quest_marked(item) {
                            face = face.push(quest_dot());
                        }
                    }
                    let selected = selected == Some((id, slot));
                    if selected && !grouped_view && !actions.modal() {
                        inspection =
                            Some(item_card(&actions, item, Message::BagItem(None), display));
                    }
                    hint(
                        press(
                            action(face, selected)
                                .width(Fill)
                                .height(88)
                                .padding(3)
                                .clip(true)
                                .style(move |theme, status| {
                                    let kind = if selected {
                                        skin::Button::Selected
                                    } else {
                                        skin::Button::Bronze
                                    };
                                    let mut style = skin::button_style(theme, kind, status);
                                    if !selected
                                        && matches!(status, iced::widget::button::Status::Active)
                                    {
                                        style.border.color = quality_edge.unwrap_or(if is_quest {
                                            GOLD
                                        } else {
                                            EDGE
                                        });
                                    }
                                    style
                                }),
                            actions
                                .select_item(item, id, slot)
                                .unwrap_or(Message::BagItem(Some((id, slot)))),
                        ),
                        name,
                    )
                } else {
                    let tile = if let Some(icon) = &empty_slot {
                        container(image(icon.clone()).width(Fill).height(Fill))
                    } else {
                        container(Space::new(0, 0))
                    };
                    let tile = tile
                        .style(|theme| {
                            let mut style = skin::panel(theme);
                            style.border.color = color("#655b4a");
                            style
                        })
                        .padding(3)
                        .center_x(Fill)
                        .center_y(88);
                    if query.is_empty()
                        && !grouped_view
                        && actions.carrying()
                        && let Some(message) = actions.select(id, slot)
                    {
                        press(
                            action(tile, selected == Some((id, slot)))
                                .width(Fill)
                                .padding(0),
                            message,
                        )
                        .into()
                    } else {
                        tile.into()
                    }
                };
                line = line.push(tile);
            }
            body = body.push(line);
        }
    }
    let page = column![header].spacing(8).height(Fill);
    let body = if grouped_view && visible_bags {
        grouped(doc, art, state, &query)
    } else if !visible_bags {
        column![note(if !doc["items"].is_array() {
            tr("Waiting for your bags")
        } else if buttons.is_empty() {
            tr("No bag items")
        } else {
            tr("All bags closed")
        })]
    } else if !query.is_empty() && !matching {
        column![note(tr("No items match your search."))]
    } else {
        body
    };
    let inspection = actions.dialog().or_else(|| {
        if !grouped_view && actions.carrying() {
            actions.move_card(actions.cursor().filter(|_| selected == live_cursor))
        } else {
            inspection
        }
    });
    let grid = surface_art(pane_scroll(body), Surface::Stone, art.kit("ground_rock")).into();
    let inspection = inspection.map(|card| surface(pane_scroll(card), Surface::Detail).into());
    let header = page
        .push(
            panel(
                row![
                    row(buttons).spacing(4).wrap(),
                    search,
                    if trash && !actions.modal() {
                        actions.button(
                            display.command_label(Face::Y, "{button}  Suggested"),
                            Action::Suggested,
                        )
                    } else {
                        actions.button("Sort", Action::Sort)
                    },
                    actions.trash_button(display),
                ]
                .push_maybe(
                    (!trash && doc["de"].is_object())
                        .then(|| actions.button("Disenchant", Action::OpenDisenchant)),
                )
                .spacing(10)
                .align_y(iced::Alignment::Center),
            )
            .padding([5, 8]),
        )
        .push_maybe(actions.status().map(note));
    Bags {
        header,
        grid,
        inspection,
    }
}

fn grouped<'a>(doc: &Value, art: &Art, state: &BagState, query: &str) -> Column<'a, Message> {
    let mut groups = BTreeMap::<(String, Option<u64>), (u64, Option<u32>)>::new();
    for item in rows(&doc["items"], MAX_SLOTS as usize) {
        let name = word(&item["name"]);
        if name.is_empty()
            || !name.to_lowercase().contains(query)
            || item["bag"]
                .as_u64()
                .is_some_and(|bag| state.closed.contains(&bag))
        {
            continue;
        }
        let key = (name, item["id"].as_u64());
        let total = groups.entry(key).or_insert((0, icon_id(&item["icon"])));
        total.0 = total.0.saturating_add(count(&item["count"]).unwrap_or(1));
    }
    if groups.is_empty() {
        return column![note(tr("No items match your search."))];
    }
    let mut list = column![].spacing(6);
    for ((name, _), (quantity, icon)) in groups {
        let mut line = row![].spacing(8).align_y(iced::Alignment::Center);
        if let Some(icon) = art.icon(icon) {
            line = line.push(image_at(icon, 28));
        }
        list = list.push(
            line.push(text(name).width(Fill))
                .push(note(quantity.to_string())),
        );
    }
    list
}

fn item_level(item: &Value) -> String {
    number(&item["ilvl"], 1, 10_000)
        .map(|n| tr_format("Item level {n}", &[("n", &n)]))
        .unwrap_or_default()
}

fn stack_size(item: &Value) -> String {
    count(&item["count"])
        .filter(|n| *n > 1)
        .map(|n| tr_format("Stack of {n}", &[("n", &n)]))
        .unwrap_or_default()
}

fn item_card<'a>(
    actions: &BagActions<'a>,
    item: &'a Value,
    close: Message,
    display: controller::Display,
) -> Column<'a, Message> {
    let details = [
        if item["cls"] == 12 || item["itype"] == "Quest" {
            String::new()
        } else {
            joined([word(&item["itype"]), word(&item["isub"])])
        },
        if is_quest(item) {
            tr("Quest item").into()
        } else {
            String::new()
        },
        item_level(item),
        stack_size(item),
    ];
    let mut card = inspect(
        or(word(&item["name"]), || tr("Unknown item").into()),
        details,
        number(&item["quality"], 0, 8),
        close,
    );
    for (line, tint) in quest_lines(item, actions.doc) {
        add_text(&mut card, line, tint);
    }
    actions.inspect(card, item, display)
}

fn inspect<'a>(
    title: String,
    details: impl IntoIterator<Item = String>,
    quality: Option<u64>,
    close: Message,
) -> Column<'a, Message> {
    let tint = quality.map_or(GOLD, |quality| color(ITEM_QUALITY[quality as usize]));
    let mut card = column![
        row![
            heading(title).color(tint).width(Fill),
            press(action(text(tr("Close")).size(13), false), close),
        ]
        .spacing(7)
    ]
    .spacing(7);
    for line in details {
        add_text(&mut card, line, INK);
    }
    card
}

pub(super) fn character<'a>(fields: &Value, art: &Art, state: &RoomState) -> Pane<'a> {
    let doc = &fields["character"];
    let player = &fields["player"];
    let who = &doc["who"];
    let name = or(word(&who["name"]), || word(&player["name"]));
    if name.is_empty() {
        return panel(note(tr("Waiting for game data"))).height(Fill).into();
    }
    let class = or(word(&who["cls"]), || word(&player["class"]));
    let identity = or(word(&who["line"]), || {
        joined([
            or(stat("Level", &who["lvl"]), || {
                stat("Level", &player["level"])
            }),
            word(&who["race"]),
            class.clone(),
        ])
    });
    let overview = row![heading(name), note(identity)]
        .spacing(10)
        .align_y(iced::Alignment::Center);
    let xp = &doc["xp"];
    let pages = [
        ("", tr("Character")),
        ("rep", tr("Reputation")),
        ("sk", tr("Skills")),
        ("pvp", tr("PvP")),
        ("cur", tr("Currency")),
        ("sx", tr("Statistics")),
    ];
    let current = state.character_page.min(pages.len() - 1);
    let navigation = container(
        row(pages
            .iter()
            .enumerate()
            .map(|(i, (_, name))| tab(*name, i == current, Message::CharacterPage(i))))
        .spacing(5)
        .wrap(),
    )
    .center_x(Fill);
    let body: Pane<'a> = if current == 0 {
        let equipped = fields
            .get("equipped")
            .filter(|v| v.is_object())
            .unwrap_or(&fields["bags"]["equipped"]);
        let (doll, detail) = equipment(
            equipped,
            &or(word(&who["clsFile"]), || class),
            art,
            state.equipment,
            &state.portrait,
        );
        let sections = [("st", "Stats"), ("sets", "Gear sets"), ("pet", "Pet")];
        let section = state.character_section.min(sections.len() - 1);
        let mut sidebar = column![].spacing(6).height(Fill);
        if let Some(detail) = detail {
            sidebar = sidebar.push(pane_scroll(detail));
        } else {
            let (key, _) = sections[section];
            let bar =
                tabs(sections.iter().enumerate().map(|(i, (_, name))| {
                    tab(tr(name), i == section, Message::CharacterSection(i))
                }));
            let mut entries = character_records(doc, &Value::Null, key, art);
            if key == "st" {
                let place = location(&fields["map"]);
                let item_level = scalar(&equipped["ilvl"]);
                let experience = flag(&xp["show"])
                    .then(|| or(word(&xp["text"]), || fraction(&xp["cur"], &xp["max"])))
                    .unwrap_or_default();
                if !place.is_empty() || !item_level.is_empty() || !experience.is_empty() {
                    entries = entries.push(panel(heading(tr("Overview")).size(17)).padding([3, 6]));
                    for (label, value) in [
                        ("Experience", experience),
                        ("Item level", item_level),
                        ("Location", place),
                    ] {
                        if !value.is_empty() {
                            entries = entries.push(stat_line(tr(label), value));
                        }
                    }
                    if flag(&xp["show"])
                        && let Some(fill) = ratio(&xp["cur"], &xp["max"])
                    {
                        entries = entries.push(progress_bar(0.0..=1.0, fill as f32).height(4));
                    }
                }
            }
            sidebar = sidebar.push(bar).push(pane_scroll(entries));
        }
        row![
            surface_art(pane_scroll(doll), Surface::List, art.kit("pane_left"))
                .width(Length::FillPortion(6)),
            surface_art(sidebar, Surface::Detail, art.kit("pane_right"))
                .width(Length::FillPortion(5))
        ]
        .spacing(8)
        .height(Fill)
        .into()
    } else {
        let entries = character_records(doc, &fields["pvp"], pages[current].0, art);
        surface(pane_scroll(entries), Surface::Detail).into()
    };
    column![overview, navigation, body]
        .spacing(7)
        .height(Fill)
        .into()
}

fn stat_line<'a>(label: impl Into<String>, value: String) -> Pane<'a> {
    row![
        note(label).color(GOLD).width(Length::FillPortion(2)),
        text(value)
            .size(15)
            .width(Length::FillPortion(3))
            .align_x(iced::alignment::Horizontal::Right),
    ]
    .spacing(8)
    .into()
}

fn scalar(value: &Value) -> String {
    if value.is_number() {
        value.to_string()
    } else {
        word(value)
    }
}

fn fraction(current: &Value, max: &Value) -> String {
    count(current)
        .map(|n| {
            count(max)
                .map(|m| format!("{n} / {m}"))
                .unwrap_or_else(|| n.to_string())
        })
        .unwrap_or_default()
}

fn character_records(doc: &Value, pvp: &Value, key: &str, art: &Art) -> Column<'static, Message> {
    let mut entries = column![].spacing(6);
    let mut shown = false;
    if key == "st" || key == "pet" {
        if key == "pet" && doc["petinfo"].is_object() {
            let pet = &doc["petinfo"];
            let details = ["xpText", "happyText", "loyalty", "diet"]
                .map(|key| word(&pet[key]))
                .to_vec();
            let entry = Entry {
                title: or(word(&pet["name"]), || tr("Pet").into()),
                subtitle: word(&pet["line"]),
                icon: icon_id(&pet["icon"]),
                details,
                ..Entry::default()
            };
            shown = true;
            character_record(&mut entries, &entry, art, None);
        }
        for section in rows(&doc[key], 36) {
            let title = word(&section["h"]);
            shown |= !title.is_empty();
            if !title.is_empty() {
                entries = entries.push(panel(heading(title).size(17)).padding([3, 6]));
            }
            for stat in rows(&section["r"], 120) {
                let name = or(word(&stat["l"]), || word(&stat["k"]));
                if !name.is_empty() {
                    let value = or(scalar(&stat["v"]), || "?".into());
                    let details = list(&stat["t"], 8)
                        .map(|tip| clean(tip, 1000, false))
                        .collect::<Vec<_>>()
                        .join("\n");
                    shown = true;
                    entries = entries.push(stat_line(name, value));
                    add_text(&mut entries, details, MUTED);
                }
            }
        }
    } else if key == "pvp" {
        let rank = &pvp["rank"];
        let lines = &rank["lines"];
        if flag(&rank["ok"]) {
            let entry = Entry {
                title: or(word(&lines["rank"]), || {
                    or(word(&rank["title"]), || tr("Rank").into())
                }),
                subtitle: or(word(&lines["progress"]), || scalar(&rank["level"])),
                details: ["season", "seasonProgress", "desc"]
                    .map(|key| word(&lines[key]))
                    .to_vec(),
                ..Entry::default()
            };
            shown = true;
            character_record(
                &mut entries,
                &entry,
                art,
                ratio(&rank["earned"], &rank["threshold"]),
            );
        } else {
            let unavailable = word(&rank["unavailable"]);
            shown |= !unavailable.is_empty();
            add_text(&mut entries, unavailable, MUTED);
        }
        let honor = &pvp["honor"];
        let currency = &honor["currency"];
        let entry = Entry {
            title: or(word(&currency["name"]), || tr("Honor").into()),
            subtitle: or(scalar(&currency["have"]), || scalar(&honor["unitHonor"])),
            icon: icon_id(&currency["icon"]),
            ..Entry::default()
        };
        if !entry.subtitle.is_empty() {
            shown = true;
            character_record(&mut entries, &entry, art, None);
        }
        for (key, name) in [
            ("hkToday", tr("Honorable kills today")),
            ("hkLife", tr("Lifetime honorable kills")),
        ] {
            let kills = stat(name, &honor[key]);
            shown |= !kills.is_empty();
            add_text(&mut entries, kills, MUTED);
        }
    } else {
        for item in rows(&doc[key], 1000) {
            let name = word(&item["n"]);
            if name.is_empty() {
                continue;
            }
            if flag(&item["h"]) && !flag(&item["hb"]) {
                shown = true;
                add_text(&mut entries, name, GOLD);
                continue;
            }
            let bar = &item["bar"];
            let (value, fill) = match key {
                "rep" => (
                    joined([word(&bar["st"]), word(&bar["p"])]),
                    ratio(&bar["cur"], &bar["max"]),
                ),
                "sk" => (word(&item["bt"]), ratio(&item["rank"], &item["max"])),
                "cur" => (or(word(&item["qt"]), || scalar(&item["q"])), None),
                "sets" => (
                    joined([
                        if flag(&item["eq"]) {
                            tr("Equipped").into()
                        } else {
                            String::new()
                        },
                        count(&item["lost"])
                            .filter(|n| *n > 0)
                            .map(|n| tr_format("{n} missing", &[("n", &n)]))
                            .unwrap_or_default(),
                    ]),
                    None,
                ),
                _ => (scalar(&item["v"]), None),
            };
            let mut details = vec![clean(&item["desc"], 1000, false), word(&item["note"])];
            details.extend(
                rows(&item[if key == "sk" { "w" } else { "rows" }], 25)
                    .map(|line| joined([word(&line["l"]), scalar(&line["v"])])),
            );
            if flag(&item["fold"]) {
                details.push(tr("Collapsed in WoW").into());
            }
            shown = true;
            character_record(
                &mut entries,
                &Entry {
                    title: name,
                    subtitle: value,
                    details,
                    icon: icon_id(&item["icon"]),
                    ..Entry::default()
                },
                art,
                fill,
            );
        }
    }
    if key != "st" && !shown {
        add_text(
            &mut entries,
            if doc[key].is_array() || (key == "pvp" && pvp.is_object()) {
                tr("No entries.")
            } else {
                tr("WoW hasn’t published this data.")
            },
            MUTED,
        );
    }
    entries
}

fn character_record<'a>(
    entries: &mut Column<'a, Message>,
    entry: &Entry,
    art: &Art,
    fill: Option<f64>,
) {
    let mut card = entry_detail(entry, art);
    if let Some(fill) = fill {
        card = card.push(progress_bar(0.0..=1.0, fill as f32).height(5));
    }
    *entries = std::mem::replace(entries, column![]).push(panel(card));
}

fn equipment<'a>(
    doc: &Value,
    class: &str,
    art: &Art,
    selected: Option<u64>,
    portrait: &portrait::Portrait,
) -> (Column<'a, Message>, Option<Column<'a, Message>>) {
    let mut slots: BTreeMap<_, _> = rows(&doc["slots"], 19)
        .filter_map(|entry| number(&entry["slot"], 1, 19).map(|slot| (slot, entry)))
        .collect();
    if flag(&doc["ammoNeeded"]) {
        slots.insert(0, &doc["ammo"]);
    }
    const POSITIONS: [(u64, &str, &str, i32, i32); 20] = [
        (1, "Head", "head", 0, 0),
        (2, "Neck", "neck", 0, 1),
        (3, "Shoulder", "shoulder", 0, 2),
        (15, "Back", "rear", 0, 3),
        (5, "Chest", "chest", 0, 4),
        (4, "Shirt", "shirt", 0, 5),
        (19, "Tabard", "tabard", 0, 6),
        (9, "Wrist", "wrists", 0, 7),
        (10, "Hands", "hands", 3, 0),
        (6, "Waist", "waist", 3, 1),
        (7, "Legs", "legs", 3, 2),
        (8, "Feet", "feet", 3, 3),
        (11, "Finger 1", "finger", 3, 4),
        (12, "Finger 2", "rfinger", 3, 5),
        (13, "Trinket 1", "trinket", 3, 6),
        (14, "Trinket 2", "trinket", 3, 7),
        (16, "Main Hand", "mainhand", 0, 8),
        (17, "Off Hand", "secondaryhand", 1, 8),
        (18, "Ranged", "ranged", 2, 8),
        (0, "Ammo", "ranged", 3, 8),
    ];
    let class = class.to_ascii_lowercase();
    let crest = class
        .bytes()
        .all(|byte| byte.is_ascii_alphabetic())
        .then(|| art.kit(&format!("class_{class}")))
        .flatten();
    let mut columns = [column![].spacing(5), column![].spacing(5)];
    let mut weapons = row![].spacing(5);
    let mut detail = None;
    for (slot, name, art_name, x, y) in POSITIONS {
        if (slot == 0 && !flag(&doc["ammoNeeded"]))
            || (slot == 18 && doc["rangedShown"].as_bool() == Some(false))
        {
            continue;
        }
        let item = slots.get(&slot).copied().unwrap_or(&Value::Null);
        let slot_name = or(word(&item["name"]), || {
            if slot == 18 && flag(&doc["relic"]) {
                tr("Relic").into()
            } else {
                tr(name).into()
            }
        });
        let title = or(word(&item["item"]), || {
            if icon_id(&item["id"]).is_some() {
                tr("Unknown item").into()
            } else {
                String::new()
            }
        });
        let info = joined([slot_name.clone(), title.clone()]);
        let mut face = column![].width(Fill).align_x(iced::Alignment::Center);
        if let Some(icon) = art
            .icon(icon_id(&item["icon"]))
            .or_else(|| art.texture(&format!("ui/ui-paperdoll-slot-{art_name}.png")))
        {
            face = face.push(image_at(icon, 42));
        } else {
            face = face.push(
                text(
                    if title.is_empty() {
                        slot_name.as_str()
                    } else {
                        title.as_str()
                    }
                    .to_owned(),
                )
                .size(12)
                .center(),
            );
        }
        let control = hint(
            press(
                action(face, selected == Some(slot))
                    .width(62)
                    .height(52)
                    .padding(3),
                Message::Equipment(Some(slot)),
            ),
            info,
        );
        if selected == Some(slot) {
            let details = vec![
                slot_name,
                stat("Item level", &item["ilvl"]),
                count(&item["dur"])
                    .map(|n| tr_format("Durability {n}%", &[("n", &n)]))
                    .unwrap_or_default(),
                stat("Quantity", &item["count"]),
            ];
            let mut card = inspect(
                or(title, || tr("Empty slot").into()),
                details,
                number(&item["quality"], 0, 8),
                Message::Equipment(None),
            );
            if item["tip"].is_array() {
                use super::item_tip;
                let lines = item_tip::tooltip(column![].spacing(4), &item["tip"]);
                card = card.push(item_tip::capped(lines, &item["tip"], item_tip::ROOM, 300.));
            }
            detail = Some(card);
        }
        if y == 8 {
            weapons = weapons.push(control);
        } else {
            let side = &mut columns[usize::from(x > 0)];
            *side = std::mem::replace(side, column![]).push(control);
        }
    }
    let mut preview = column![].spacing(6).align_x(iced::Alignment::Center);
    if let Some(photo) = &portrait.image {
        preview = preview.push(image(photo.clone()).width(Fill).height(316));
    } else if let Some(crest) = crest {
        preview = preview.push(image(crest).width(Fill).height(205));
    } else {
        let mark = match class.as_str() {
            "warrior" => "⚔",
            "paladin" => "☼",
            "hunter" => "➶",
            "rogue" => "♠",
            "priest" => "✧",
            "shaman" => "ϟ",
            "mage" => "✶",
            "warlock" => "☽",
            "druid" => "♣",
            _ => "♙",
        };
        preview = preview.push(
            text(mark)
                .shaping(text::Shaping::Advanced)
                .size(84)
                .color(MUTED),
        );
    }
    let capture = action(
        text(tr(if portrait.image.is_some() {
            "Refresh preview"
        } else {
            "Capture preview"
        }))
        .size(15),
        false,
    );
    preview = if portrait.busy() {
        preview.push(capture)
    } else {
        preview.push(press(capture, Message::CapturePortrait))
    };
    if !portrait.status.is_empty() {
        preview = preview.push(note(portrait.status.clone()).center());
    }
    let [left, right] = columns;
    let doll = column![
        row![left, preview.width(Fill), right]
            .spacing(4)
            .align_y(iced::Alignment::Center),
        container(weapons).center_x(Fill)
    ]
    .spacing(6);
    (doll, detail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bag_quest_counts_and_colors_refer_to_logged_quests_only() {
        let doc = json!({"plv":12, "qtr":7});
        let item = json!({"qst":"log", "qs":[
            {"t":"The Collector", "st":true, "ws":"log", "lv":5},
            {"t":"Brotherhood of Thieves", "lv":4},
            {"t":"Red Leather Bandanas", "lv":15},
            {"t":"Trivial", "lv":13, "tv":true}
        ]});
        assert_eq!(
            quest_lines(&item, &doc),
            [
                ("Quests (3)".into(), GOLD),
                ("Brotherhood of Thieves".into(), color(QUEST_GREY)),
                ("Red Leather Bandanas".into(), color("#ff9859")),
                ("Trivial".into(), color(QUEST_GREY)),
                (
                    "Starts a quest: The Collector (in your log)".into(),
                    color("#8bd278")
                ),
            ]
        );
        assert!(!quest_marked(&item));
        let old = json!({"qs":[{"t":"Goldtooth", "lv":9}, {"t":"\u{0001}"}]});
        assert_eq!(
            quest_lines(&old, &doc),
            [
                ("Quest".into(), GOLD),
                ("Goldtooth".into(), color("#8bd278")),
            ]
        );
        assert!(!quest_marked(&old));
    }

    #[test]
    fn bag_quest_dot_distinguishes_unused_items_from_available_starters_and_unknowns() {
        let grey = color(QUEST_GREY);
        for (item, line) in [
            (json!({"qst":"none"}), "No quest in your log uses this"),
            (
                json!({"qst":"done", "qs":[{"nl":true, "dn":true, "t":"A Letter"}]}),
                "For A Letter — quest done",
            ),
            (
                json!({"qst":"notlog", "qs":[{"nl":true}]}),
                "For a quest — not in your log",
            ),
            (
                json!({"qst":"start", "qs":[{"st":true, "ws":"done"}]}),
                "Starts a quest (already done)",
            ),
        ] {
            assert!(quest_marked(&item));
            assert_eq!(quest_lines(&item, &Value::Null), [(line.into(), grey)]);
        }
        for item in [
            json!({"quest":true}),
            json!({"qst":"start"}),
            json!({"qst":"start", "qs":[{"st":true,"ws":"done"},{"st":true}]}),
            json!({"qst":"start", "qs":[{"st":true, "ws":"log"}]}),
        ] {
            assert!(!quest_marked(&item));
        }
        assert!(quest_lines(&json!({"quest":true}), &Value::Null).is_empty());
    }
}

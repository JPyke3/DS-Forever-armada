use std::collections::HashMap;

use iced::widget::{
    Column, Row, Space, column, container, image, opaque, progress_bar, row, scrollable, stack,
    text, tooltip,
};
use iced::{Alignment, Color, Element, Fill, Length};
use serde_json::Value;

use super::{
    CALENDAR, CHAT, GOLD, MAP, MUTED, Message, Page, action, focus, icon_button, panel,
    styled_button,
};
use crate::terrain::TerrainWorker;
use crate::terrain_view::TerrainView;

#[derive(Default)]
struct Slot {
    label: String,
    icon: Option<u32>,
}

struct PartyMember {
    name: String,
    detail: String,
    selected: bool,
}

struct Quest {
    title: String,
    detail: String,
}

struct ChatLine {
    message: String,
    color: Color,
}

pub(super) struct Dashboard {
    pub compact: bool,
    pub quest_docked: bool,
    pub quest_expanded: bool,
    pub live_hud: bool,
    controller_live: bool,
    previous: [Value; 4],
    calendar: Option<image::Handle>,
    swapped: bool,
    actions: [Slot; 8],
    belt: Option<[Slot; 8]>,
    icon_cache: HashMap<u32, Option<image::Handle>>,
    hud_status: String,
    clock: String,
    bag_space: String,
    xp: Option<(f32, String)>,
    zone: String,
    zone_color: Color,
    location: String,
    party: Option<Vec<PartyMember>>,
    chat: Vec<ChatLine>,
    quest: Option<Quest>,
}

impl Dashboard {
    pub fn new(calendar: Option<image::Handle>) -> Self {
        Self {
            compact: false,
            quest_docked: false,
            quest_expanded: true,
            live_hud: false,
            controller_live: false,
            previous: Default::default(),
            calendar,
            swapped: crate::platform::steam_face_swap() != Some(false),
            actions: Default::default(),
            belt: None,
            icon_cache: HashMap::new(),
            hud_status: "Waiting for controller".into(),
            clock: String::new(),
            bag_space: String::new(),
            xp: None,
            zone: "Waiting for map data".into(),
            zone_color: GOLD,
            location: String::new(),
            party: None,
            chat: Vec::new(),
            quest: None,
        }
    }

    pub fn update(&mut self, fields: &Value) {
        for (index, key) in ["map", "party", "chat", "quests"].into_iter().enumerate() {
            let current = &fields[key];
            if &self.previous[index] == current {
                continue;
            }
            match key {
                "map" => self.update_map(current),
                "party" => self.party = party_members(current),
                "chat" => self.chat = chat_lines(current),
                _ => {
                    let quest = focused_quest(current);
                    if quest.as_ref().map(|quest| &quest.title)
                        != self.quest.as_ref().map(|quest| &quest.title)
                    {
                        self.quest_expanded = true;
                    }
                    self.quest = quest;
                }
            }
            self.previous[index].clone_from(current);
        }
        self.update_hud(fields);
    }

    fn update_map(&mut self, place: &Value) {
        self.zone = "Waiting for map data".into();
        self.zone_color = GOLD;
        self.location.clear();
        if place["ok"].as_bool() == Some(false) {
            return;
        }
        let zone = clean_text(&place["zone"]);
        let subzone = clean_text(&place["subzone"]);
        if !subzone.is_empty() {
            self.zone.clone_from(&subzone);
        } else if !zone.is_empty() {
            self.zone.clone_from(&zone);
        }
        self.zone_color = match place["pvp"].as_str() {
            Some("hostile") => Color::from_rgb8(255, 120, 96),
            Some("contested") => Color::from_rgb8(255, 205, 46),
            _ => GOLD,
        };
        let coordinates = point(place)
            .map(|(x, y)| format!("{:.1}%, {:.1}%", x * 100.0, y * 100.0))
            .unwrap_or_default();
        let subzone = if subzone == zone {
            String::new()
        } else {
            subzone
        };
        self.location = joined([zone, subzone, coordinates]);
    }

    fn update_hud(&mut self, fields: &Value) {
        let bar = &fields["actionbar"];
        let active = bar["activeLayer"]
            .as_str()
            .filter(|key| matches!(*key, "n" | "lt" | "rt" | "lr"))
            .unwrap_or("n");
        let hud = &bar["hud"];
        let mut actions: [Option<&Value>; 8] = [None; 8];
        for action in rows(&hud["L"][active]).take(8) {
            if let Some(index) = slot_number(&action["p"]) {
                actions[index] = Some(action);
            }
        }
        let state = &bar["hudS"];
        let combat = state["c"].as_bool() == Some(true);
        let fight =
            combat && (state["aa"].as_bool() == Some(true) || state["ar"].as_bool() == Some(true));
        let live = hud["ok"].as_bool() == Some(true) && state["bu"].as_u64() != Some(0);
        self.controller_live = live;
        self.live_hud = live
            && hud["L"].as_object().is_some_and(|layers| {
                layers
                    .values()
                    .any(|layer| layer.as_array().is_some_and(|actions| !actions.is_empty()))
            });

        let toolbar = &fields["padmap"]["dpad"];
        self.actions = std::array::from_fn(|index| {
            let slot = if self.swapped && index >= 4 {
                index ^ 1
            } else {
                index
            };
            if slot < 4 && live && !combat && toolbar["on"].as_bool() == Some(true) {
                let binding = clean_text(&toolbar["d"][(slot + 1).to_string()]);
                if !binding.is_empty() {
                    return Slot {
                        label: title_case(&binding),
                        icon: None,
                    };
                }
            }
            match actions[slot] {
                Some(item) => Slot {
                    label: action_name(item),
                    icon: file_id(&item["look"]["i"]).or_else(|| file_id(&item["i"])),
                },
                None => Slot::default(),
            }
        });

        let bags = &fields["bags"];
        self.hud_status = if live {
            bags["money"]
                .as_u64()
                .map(|copper| {
                    format!(
                        "{}g  {}s  {}c",
                        copper / 10_000,
                        copper / 100 % 100,
                        copper % 100
                    )
                })
                .unwrap_or_default()
        } else {
            "Waiting for controller".into()
        };
        self.bag_space = if live {
            bags["free"]
                .as_u64()
                .zip(bags["total"].as_u64())
                .filter(|(free, total)| free <= total)
                .map(|(free, total)| format!("{}/{total}", total - free))
                .unwrap_or_default()
        } else {
            String::new()
        };

        let xp = &fields["character"]["xp"];
        self.xp = xp["cur"]
            .as_f64()
            .zip(xp["max"].as_f64().filter(|max| *max > 0.0))
            .filter(|_| xp["show"].as_bool() == Some(true))
            .map(|(cur, max)| ((cur / max).clamp(0.0, 1.0) as f32, clean_text(&xp["text"])));

        let belt = &fields["castbar"];
        let show_combat = belt["show"].as_u64() == Some(1);
        let show_party =
            fields["party"]["on"].as_bool() == Some(true) && belt["ps"].as_u64() == Some(1);
        self.belt = (!fight || show_combat || show_party).then(|| {
            let mut slots = [None; 8];
            for (key, enabled) in [("e", true), ("f", fight && show_combat), ("p", show_party)] {
                if !enabled {
                    continue;
                }
                for entry in rows(&belt[key]).take(32) {
                    if let Some(index) = slot_number(&entry["s"]) {
                        slots[index] = Some(entry);
                    }
                }
            }
            slots.map(|item| {
                let Some(item) = item else {
                    return Slot::default();
                };
                let count = item["ct"]
                    .as_u64()
                    .filter(|count| *count > 1)
                    .map(|count| count.to_string())
                    .unwrap_or_default();
                Slot {
                    label: joined([action_name(item), count]),
                    icon: file_id(&item["i"]),
                }
            })
        });
    }

    pub fn tick(&mut self, worker: Option<&TerrainWorker>) {
        if self.controller_live
            && !self.compact
            && let Ok(time) = glib::DateTime::now_local().and_then(|time| time.format("%-I:%M %p"))
        {
            self.clock = time.to_string();
        }
        let Some(worker) = worker else { return };
        while let Some((id, image)) = worker.take_icon() {
            self.icon_cache
                .insert(id, image.map(|image| image.handle()));
        }
        for id in self
            .actions
            .iter()
            .chain(self.belt.iter().flatten())
            .filter_map(|slot| slot.icon)
        {
            if !self.icon_cache.contains_key(&id) {
                worker.request_icon(id);
            }
        }
    }

    pub fn view<'a>(&'a self, map: &'a TerrainView) -> Element<'a, Message> {
        let quest = self.quest.as_ref().map(|quest| {
            let control = focus::button(
                styled_button(text(format!("!   {}", quest.title)).color(GOLD).size(16))
                    .width(Fill),
                Message::QuestExpand,
            );
            let contents = column![control].push_maybe(
                (self.quest_expanded && !quest.detail.is_empty())
                    .then(|| container(text(&quest.detail).size(14)).padding([4, 8])),
            );
            panel(contents).width(Fill)
        });
        let (left_quest, map_quest) = if self.quest_docked {
            (quest, None)
        } else {
            (None, quest)
        };
        let party = self.party.as_ref().map(|members| self.party_view(members));
        let map_header = row![
            focus::button_with_id(
                styled_button(text(&self.zone).color(self.zone_color).center().width(Fill))
                    .width(Fill),
                Message::Show(Page::Room(MAP)),
                Some("dashboard-zone"),
            ),
            container(icon_button(
                "Calendar",
                CALENDAR.fallback,
                self.calendar.as_ref(),
                23.0,
                false,
                Message::Show(Page::Room(CALENDAR)),
            ))
            .width(44),
        ]
        .spacing(5)
        .align_y(Alignment::Center);
        let mut map = stack![map.view().map(Message::DashboardMap)].height(Fill);
        if let Some(quest) = map_quest {
            map = map.push(container(opaque(quest)).padding(6).width(Fill));
        }
        let map_contents = column![map_header].spacing(5).push(map).push(
            text(&self.location)
                .size(14)
                .color(MUTED)
                .center()
                .width(Fill),
        );
        let dashboard = column![
            self.controller(),
            row![
                Column::new()
                    .push_maybe(left_quest)
                    .push_maybe(party)
                    .push(self.chat_view())
                    .spacing(7)
                    .width(Fill)
                    .height(Fill),
                panel(map_contents).padding(7).width(Fill).height(Fill),
            ]
            .spacing(8)
            .height(Fill),
        ]
        .spacing(7)
        .padding(8)
        .height(Fill);
        dashboard
            .push_maybe(self.belt.as_ref().map(|slots| {
                panel(Row::with_children(slots.iter().map(|slot| self.slot(slot, None))).spacing(3))
                    .padding(4)
            }))
            .push_maybe(self.xp.as_ref().map(|(fraction, detail)| {
                tooltip(
                    progress_bar(0.0..=1.0, *fraction).height(7),
                    text(detail).size(13),
                    tooltip::Position::Top,
                )
            }))
            .into()
    }

    fn controller(&self) -> Element<'_, Message> {
        let face = if self.swapped {
            ["Y", "X", "A", "B"]
        } else {
            ["X", "Y", "B", "A"]
        };
        let mut contents = row![
            shoulder("L"),
            self.pad_group(0, ["Left", "Up", "Right", "Down"])
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        if !self.compact {
            let info = Column::new()
                .align_x(Alignment::Center)
                .spacing(3)
                .push_maybe(self.controller_live.then(|| text(&self.clock).size(17)))
                .push(text(&self.hud_status).size(13).color(MUTED).center())
                .push_maybe((!self.bag_space.is_empty()).then(|| {
                    tooltip(
                        text(&self.bag_space).size(13).color(MUTED),
                        "Used bag slots",
                        tooltip::Position::Bottom,
                    )
                }));
            contents = contents.push(container(info).width(120).align_x(Alignment::Center));
        }
        panel(contents.push(self.pad_group(4, face)).push(shoulder("R")))
            .padding(6)
            .width(Fill)
            .into()
    }

    fn pad_group(&self, start: usize, keys: [&'static str; 4]) -> Element<'_, Message> {
        let slot = |index| self.slot(&self.actions[start + index], Some(keys[index]));
        if self.compact {
            return Row::with_children((0..4).map(slot))
                .spacing(3)
                .width(Fill)
                .into();
        }
        let empty = || Space::with_width(Fill);
        column![
            row![empty(), slot(1), empty()].spacing(3),
            row![slot(0), empty(), slot(2)].spacing(3),
            row![empty(), slot(3), empty()].spacing(3),
        ]
        .spacing(2)
        .width(Fill)
        .into()
    }

    fn slot<'a>(&'a self, slot: &'a Slot, key: Option<&'static str>) -> Element<'a, Message> {
        let icon = slot.icon.and_then(|id| self.icon_cache.get(&id)?.as_ref());
        let mut contents = Column::new().align_x(Alignment::Center).spacing(1);
        if let Some(handle) = icon {
            let size = if self.compact { 15 } else { 22 };
            contents = contents.push(image(handle.clone()).width(size).height(size));
        }
        if !slot.label.is_empty() {
            let display: String = slot.label.chars().take(15).collect();
            contents = contents.push(tooltip(
                text(display).size(11).center(),
                text(&slot.label).size(13),
                tooltip::Position::Top,
            ));
        }
        contents = contents.push_maybe(key.map(|name| text(name).color(GOLD).size(12)));
        panel(contents)
            .width(Fill)
            .height(if key.is_some() && self.compact {
                34
            } else {
                42
            })
            .center_x(Fill)
            .center_y(if key.is_some() && self.compact {
                34
            } else {
                42
            })
            .padding(2)
            .into()
    }

    fn party_view<'a>(&self, members: &'a [PartyMember]) -> Element<'a, Message> {
        let mut contents: Column<'a, Message> = Column::new().spacing(3).width(Fill);
        if members.is_empty() {
            contents = contents.push(text("No party members").size(14));
        }
        for member in members {
            let title = text(&member.name)
                .size(16)
                .color(Color::from_rgb8(72, 197, 226));
            let entry = column![title].push_maybe(
                (!member.detail.is_empty()).then(|| text(&member.detail).size(12).color(MUTED)),
            );
            contents = contents.push(container(entry).width(Fill).padding([3, 7]).style(
                move |theme: &iced::Theme| {
                    let palette = theme.extended_palette();
                    container::Style::default().background(if member.selected {
                        palette.primary.weak.color
                    } else {
                        palette.background.base.color
                    })
                },
            ));
        }
        panel(scrollable(contents).height(Length::Shrink))
            .padding(5)
            .max_height(160)
            .width(Fill)
            .into()
    }

    fn chat_view(&self) -> Element<'_, Message> {
        let mut lines = Column::new().height(Length::Shrink).spacing(4);
        if self.chat.is_empty() {
            lines = lines.push(text("Waiting for chat").size(14).color(MUTED));
        }
        lines = lines.extend(
            self.chat
                .iter()
                .map(|line| text(&line.message).size(14).color(line.color).into()),
        );
        let scroll = scrollable(container(lines).padding(7).width(Fill))
            .height(Fill)
            .anchor_bottom();
        panel(column![
            scroll,
            action("Chat", Message::Show(Page::Room(CHAT)))
        ])
        .height(Fill)
        .width(Fill)
        .into()
    }
}

fn shoulder(name: &'static str) -> Element<'static, Message> {
    panel(text(name).size(16).color(GOLD))
        .padding([7, 11])
        .into()
}

fn party_members(party: &Value) -> Option<Vec<PartyMember>> {
    let party_mode = party["on"].as_bool() == Some(true);
    if !party_mode && party["grp"].as_bool() != Some(true) {
        return None;
    }
    let mut members = Vec::new();
    let mut has_pet = false;
    for (index, member) in rows(&party["m"]).take(6).enumerate() {
        let unit = clean_text(&member["u"]);
        if unit.is_empty() {
            continue;
        }
        has_pet |= unit == "pet";
        let kind = match unit.as_str() {
            "player" => "You",
            "pet" => "Pet",
            _ => "",
        };
        let status = if member["off"].as_bool() == Some(true) {
            "Offline"
        } else if member["dead"].as_bool() == Some(true) {
            "Dead"
        } else if member["rng"].as_bool() == Some(false) {
            "Out of range"
        } else {
            ""
        };
        let level = member["lv"]
            .as_u64()
            .filter(|level| *level > 0)
            .map(|level| format!("Level {level}"))
            .unwrap_or_default();
        let role = clean_text(&member["role"]);
        let detail = joined([
            kind.into(),
            level,
            title_case(&clean_text(&member["c"])),
            if role == "NONE" {
                String::new()
            } else {
                title_case(&role)
            },
            status.into(),
        ]);
        let name = clean_text(&member["n"]);
        members.push(PartyMember {
            name: if name.is_empty() {
                "Unknown member".into()
            } else {
                name
            },
            detail,
            selected: party_mode && party["box"].as_u64() == Some((index + 1) as u64),
        });
    }
    let pet = &party["pd"];
    if !has_pet && pet.is_object() {
        let name = clean_text(&pet["n"]);
        members.push(PartyMember {
            name: if name.is_empty() { "Pet".into() } else { name },
            detail: if pet["k"].as_str() == Some("call") {
                "Pet away"
            } else {
                "Pet dead"
            }
            .into(),
            selected: false,
        });
    }
    Some(members)
}

fn chat_lines(chat: &Value) -> Vec<ChatLine> {
    rows(&chat["lines"])
        .take(160)
        .filter_map(|line| {
            let message = text_with_limit(&line["text"], 800);
            if message.is_empty() {
                return None;
            }
            let color = match line["ch"].as_str() {
                Some("say") => Color::from_rgb8(255, 245, 225),
                Some("yell") => Color::from_rgb8(255, 85, 85),
                Some("party") => Color::from_rgb8(170, 170, 255),
                Some("raid") => Color::from_rgb8(255, 128, 63),
                Some("guild" | "officer") => Color::from_rgb8(64, 255, 64),
                Some("whisper") => Color::from_rgb8(255, 128, 255),
                Some("channel" | "general" | "trade") => Color::from_rgb8(255, 192, 163),
                Some("loot") => Color::from_rgb8(92, 255, 105),
                Some("system") => Color::from_rgb8(255, 255, 56),
                _ => Color::from_rgb8(232, 220, 192),
            };
            Some(ChatLine { message, color })
        })
        .collect()
}

fn focused_quest(quests: &Value) -> Option<Quest> {
    let focus = quests["focus"].as_u64().filter(|id| *id > 0);
    let quest = focus
        .and_then(|id| {
            rows(&quests["list"])
                .take(100)
                .find(|quest| quest["id"].as_u64() == Some(id))
        })
        .or_else(|| {
            rows(&quests["list"])
                .take(100)
                .find(|quest| quest["focus"].as_bool() == Some(true))
        })?;
    let title = clean_text(&quest["title"]);
    let status = [
        ("failed", "Failed"),
        ("ready", "Ready to turn in"),
        ("done", "Complete"),
    ]
    .into_iter()
    .find_map(|(flag, status)| (quest[flag].as_bool() == Some(true)).then_some(status));
    let detail = status
        .into_iter()
        .map(str::to_owned)
        .chain(rows(&quest["obj"]).take(3).map(|obj| {
            let title = clean_text(&obj["t"]);
            let progress = obj["have"]
                .as_u64()
                .zip(obj["need"].as_u64().filter(|need| *need > 0))
                .map(|(have, need)| format!("{have}/{need}"))
                .filter(|progress| !title.contains(progress))
                .unwrap_or_default();
            joined([title, progress])
        }))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Some(Quest {
        title: if title.is_empty() {
            "Untitled quest".into()
        } else {
            title
        },
        detail,
    })
}

fn slot_number(value: &Value) -> Option<usize> {
    value
        .as_u64()
        .filter(|pos| (1..=8).contains(pos))
        .map(|index| index as usize - 1)
}

fn file_id(value: &Value) -> Option<u32> {
    value
        .as_u64()
        .and_then(|id| u32::try_from(id).ok())
        .filter(|id| *id != 0)
}

fn point(value: &Value) -> Option<(f64, f64)> {
    let x = value["x"].as_f64()?;
    let y = value["y"].as_f64()?;
    ((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)).then_some((x, y))
}

fn action_name(entry: &Value) -> String {
    ["n", "nm", "name", "fx", "k"]
        .into_iter()
        .find_map(|key| {
            let value = clean_text(&entry[key]);
            (!value.is_empty()).then(|| {
                if matches!(key, "fx" | "k") {
                    title_case(&value)
                } else {
                    value
                }
            })
        })
        .unwrap_or_default()
}

fn rows(value: &Value) -> impl Iterator<Item = &Value> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry.is_object())
}

fn clean_text(value: &Value) -> String {
    text_with_limit(value, 240)
}

fn text_with_limit(value: &Value, limit: usize) -> String {
    value
        .as_str()
        .unwrap_or_default()
        .chars()
        .take(limit)
        .filter(|character| !character.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

fn title_case(text: &str) -> String {
    let mut characters = text.chars();
    characters
        .next()
        .map(|first| {
            format!(
                "{}{}",
                first.to_uppercase(),
                characters.as_str().to_lowercase()
            )
        })
        .unwrap_or_default()
}

fn joined<const N: usize>(parts: [String; N]) -> String {
    parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use iced::widget::{
    Column, Space, button, canvas, column, container, image, opaque, row, scrollable, stack, text,
    tooltip,
};
use iced::{Alignment, Border, Color, Element, Fill, Length, Theme};
use serde_json::Value;

use super::controller::{self, Face, Glyphs};
use super::icons::LiveIcons;
use super::navigation::{art_handle, icon_art, kit_art, room_glyph};
use super::{CALENDAR, CHAT, MAP, Message, Page, focus};
use crate::localization::{tr, tr_format};
use crate::skin::{self, GOLD, SERIF};
use crate::terrain_view::TerrainView;

mod hud;

use hud::{CastBelt, ControllerBand, DockTrack, active_cast};

const FRAME_EDGE: Color = Color::from_rgb(0.46, 0.39, 0.29);
const QUEST_BLUE: Color = Color::from_rgb(0.52, 0.81, 1.0);
const DIRECTIONS: [&str; 4] = ["left", "up", "right", "down"];
const FACE_PLATES: [&str; 4] = ["x", "y", "b", "a"];

#[derive(Default)]
struct Slot {
    label: String,
    icon: Option<u32>,
    checked: bool,
    count: Option<u64>,
    art: Option<String>,
}

struct PartyMember {
    name: String,
    detail: String,
    class: String,
    selected: bool,
}

struct Cast {
    name: String,
    ends: Instant,
    duration: f32,
    channel: bool,
}

struct Experience {
    fill: f32,
    rested: f32,
    detail: String,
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
    previous: [Value; 5],
    art: HashMap<String, image::Handle>,
    plates: [Option<image::Handle>; 8],
    calendar: Option<image::Handle>,
    actions: [Slot; 8],
    belt: Option<[Slot; 8]>,
    icons: Rc<LiveIcons>,
    money: Option<u64>,
    combat: bool,
    fight: bool,
    cast: Option<Cast>,
    clock: String,
    bag_space: String,
    xp: Option<Experience>,
    zone: String,
    zone_color: Color,
    location: String,
    party: Option<Vec<PartyMember>>,
    chat: Vec<ChatLine>,
    quest: Option<Quest>,
}

impl Dashboard {
    pub fn new(assets: &Path, icons: Rc<LiveIcons>) -> Self {
        let mut art = HashMap::new();
        for key in [
            "fixed_interact",
            "fixed_inspect",
            "fixed_jump",
            "coin_gold",
            "coin_silver",
            "coin_copper",
            "classicon_druid",
            "classicon_hunter",
            "classicon_mage",
            "classicon_paladin",
            "classicon_priest",
            "classicon_rogue",
            "classicon_shaman",
            "classicon_warlock",
            "classicon_warrior",
            "ring_square",
            "track_pip",
        ] {
            if let Some(image) = kit_art(assets, key) {
                art.insert(key.to_owned(), image);
            }
        }
        for glyphs in [Glyphs::Nintendo, Glyphs::Xbox, Glyphs::PlayStation] {
            for face in [Face::X, Face::Y, Face::B, Face::A] {
                let key = glyphs.badge(face).art;
                if let Some(image) = kit_art(assets, key) {
                    art.insert(key.to_owned(), image);
                }
            }
        }
        for key in ["home", "chat", "map", "controller", "bags"] {
            if let Some(image) = icon_art(assets, key) {
                art.insert(key.to_owned(), image);
            }
        }
        let plates = std::array::from_fn(|index| {
            let name = if index < 4 {
                format!("ui/cast/slot_dpad_{}.png", DIRECTIONS[index])
            } else {
                format!("ui/cast/slot_face_xbox_{}.png", FACE_PLATES[index - 4])
            };
            art_handle(assets, &name)
        });
        Self {
            compact: false,
            quest_docked: false,
            quest_expanded: true,
            live_hud: false,
            controller_live: false,
            previous: Default::default(),
            art,
            plates,
            calendar: icon_art(assets, "calendar"),
            actions: Default::default(),
            belt: None,
            icons,
            money: None,
            combat: false,
            fight: false,
            cast: None,
            clock: String::new(),
            bag_space: String::new(),
            xp: None,
            zone: tr("Waiting for map data").into(),
            zone_color: GOLD,
            location: String::new(),
            party: None,
            chat: Vec::new(),
            quest: None,
        }
    }

    pub fn update(&mut self, fields: &Value) {
        let action_state = &fields["actionbar"]["hudS"];
        for (index, current) in [
            &fields["map"],
            &fields["party"],
            &fields["chat"],
            &fields["quests"],
            action_state,
        ]
        .into_iter()
        .enumerate()
        {
            if &self.previous[index] == current {
                continue;
            }
            match index {
                0 => self.update_map(current),
                1 => self.party = party_members(current),
                2 => self.chat = chat_lines(current),
                3 => {
                    let quest = focused_quest(current);
                    if quest.as_ref().map(|quest| &quest.title)
                        != self.quest.as_ref().map(|quest| &quest.title)
                    {
                        self.quest_expanded = true;
                    }
                    self.quest = quest;
                }
                _ => self.cast = active_cast(current),
            }
            self.previous[index].clone_from(current);
        }
        self.update_hud(fields);
    }

    fn update_map(&mut self, place: &Value) {
        self.zone = tr("Waiting for map data").into();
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
        let party_mode = fields["party"]["on"].as_bool() == Some(true);
        self.combat = combat;
        self.fight = fight && !party_mode;
        let live = hud["ok"].as_bool() == Some(true) && state["bu"].as_u64() != Some(0);
        self.controller_live = live;
        self.live_hud = live
            && hud["L"].as_object().is_some_and(|layers| {
                layers
                    .values()
                    .any(|layer| layer.as_array().is_some_and(|actions| !actions.is_empty()))
            });

        let toolbar = &fields["padmap"]["dpad"];
        self.actions = std::array::from_fn(|slot| {
            if slot < 4 && active == "n" && live && !combat && toolbar["on"].as_bool() == Some(true)
            {
                let binding = &toolbar["d"][(slot + 1).to_string()];
                if let Some(binding) = binding.as_str().filter(|value| !value.is_empty()) {
                    let art = match binding {
                        "chat" | "home" | "map" => Some(binding.into()),
                        "radial" => Some("controller".into()),
                        _ => None,
                    };
                    return Slot {
                        label: tr(&title_case(binding)).into(),
                        art,
                        ..Slot::default()
                    };
                }
            }
            let Some(item) = actions[slot] else {
                return Slot::default();
            };
            let look = &state["F"][format!("{active}{}", slot + 1)];
            if look["e"].as_u64() == Some(0) {
                return Slot::default();
            }
            let icon = file_id(&look["i"])
                .or_else(|| file_id(&item["look"]["i"]))
                .or_else(|| file_id(&item["i"]));
            let checked = rows(&state["L"][active]).take(8).any(|entry| {
                slot_number(&entry["p"]) == Some(slot) && entry["chk"].as_u64() == Some(1)
            });
            let art = match item["fx"].as_str() {
                Some("interact") => Some("fixed_interact".into()),
                Some("inspect") => Some("fixed_inspect".into()),
                Some("jump") => Some("fixed_jump".into()),
                _ => None,
            };
            Slot {
                label: action_name(item),
                icon,
                checked,
                art,
                ..Slot::default()
            }
        });

        let bags = &fields["bags"];
        self.money = if live { bags["money"].as_u64() } else { None };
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
            .map(|(cur, max)| Experience {
                fill: (cur / max).clamp(0.0, 1.0) as f32,
                rested: ((cur + xp["rest"].as_f64().unwrap_or_default().max(0.0)) / max)
                    .clamp(0.0, 1.0) as f32,
                detail: clean_text(&xp["text"]),
            });

        let belt = &fields["castbar"];
        let show_combat = belt["show"].as_u64() == Some(1);
        let show_party = party_mode && belt["ps"].as_u64() == Some(1);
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
                Slot {
                    label: action_name(item),
                    icon: file_id(&item["i"]),
                    count: item["ct"].as_u64().filter(|count| *count > 1),
                    ..Slot::default()
                }
            })
        });
    }

    pub fn tick(&mut self) {
        if self.controller_live
            && !self.compact
            && let Ok(time) = glib::DateTime::now_local().and_then(|time| time.format("%-I:%M %p"))
        {
            self.clock = time.to_string();
        }
    }

    pub fn view<'a>(
        &'a self,
        map: &'a TerrainView,
        scale: f32,
        controller: controller::Display,
    ) -> Element<'a, Message> {
        let quest = self.quest.as_ref().map(|quest| {
            let arrow = if self.quest_expanded { "−" } else { "+" };
            let control = focus::button(
                flat_button(
                    text(format!("{arrow} !  {}", quest.title))
                        .font(SERIF)
                        .color(QUEST_BLUE)
                        .size(29.0 * scale)
                        .wrapping(iced::widget::text::Wrapping::None),
                )
                .width(Fill),
                Message::QuestExpand,
            );
            let contents = column![control].push_maybe(
                (self.quest_expanded && !quest.detail.is_empty()).then(|| {
                    container(text(&quest.detail).font(SERIF).size(23.0 * scale)).padding([1, 12])
                }),
            );
            container(stack![
                contents.padding([4, 12]).width(Fill),
                accent(|theme| skin::colors(theme).accent),
            ])
            .clip(true)
            .width(Fill)
            .style(|theme| framed(theme, Color::from_rgba(0.085, 0.069, 0.08, 0.88)))
        });
        let (left_quest, map_quest) = if self.quest_docked {
            (quest, None)
        } else {
            (None, quest)
        };

        let calendar: Element<'_, Message> = match &self.calendar {
            Some(art) => image(art.clone())
                .width(30.0 * scale)
                .height(30.0 * scale)
                .into(),
            None => room_glyph("calendar", 22.0 * scale, true).into(),
        };
        let map_header = row![
            focus::button_with_id(
                map_button(
                    text(&self.zone)
                        .font(SERIF)
                        .size(31.0 * scale)
                        .style(move |theme| text::Style {
                            color: Some(if self.zone_color == GOLD {
                                skin::colors(theme).accent
                            } else {
                                self.zone_color
                            }),
                        })
                        .wrapping(iced::widget::text::Wrapping::None)
                        .center()
                        .width(Fill)
                )
                .width(Fill)
                .height(53.0 * scale),
                Message::Show(Page::Room(MAP)),
                Some("dashboard-zone"),
            ),
            tooltip(
                focus::button(
                    map_button(iced::widget::center(calendar))
                        .width(52.0 * scale)
                        .height(53.0 * scale),
                    Message::Show(Page::Room(CALENDAR)),
                ),
                tr("Calendar"),
                tooltip::Position::Top,
            ),
        ]
        .spacing(8.0 * scale);

        let mut map = stack![map.view().map(Message::DashboardMap)].height(Fill);
        if let Some(quest) = map_quest {
            map = map.push(container(opaque(quest)).width(Fill));
        }
        let map_contents = column![
            map_header,
            map,
            text(&self.location)
                .size(14.0 * scale)
                .color(Color::from_rgb8(183, 195, 232))
                .center()
                .width(Fill),
        ]
        .spacing(8.0 * scale);
        let controller_height = if self.fight {
            416.0
        } else if self.compact {
            138.0
        } else {
            226.0
        };
        column![
            canvas(ControllerBand {
                dashboard: self,
                scale,
                controller,
            })
            .width(Fill)
            .height(controller_height * scale),
            row![
                Column::new()
                    .push_maybe(left_quest)
                    .push_maybe(
                        self.party
                            .as_ref()
                            .map(|members| self.party_view(members, scale))
                    )
                    .push(self.chat_view(scale))
                    .spacing(8.0 * scale)
                    .width(Fill)
                    .height(Fill),
                container(map_contents)
                    .style(|theme| framed(theme, Color::from_rgb8(37, 59, 121)))
                    .padding(9.0 * scale)
                    .width(Fill)
                    .height(Fill),
            ]
            .spacing(8.0 * scale)
            .height(Fill),
        ]
        .push_maybe(self.belt.as_ref().map(|slots| {
            canvas(CastBelt {
                dashboard: self,
                slots,
            })
            .width(Fill)
            .height(132.0 * scale)
        }))
        .spacing(8.0 * scale)
        .padding(8.0 * scale)
        .height(Fill)
        .into()
    }

    pub(super) fn dock_track(&self, height: f32, in_room: bool) -> Element<'_, Message> {
        let track = canvas(DockTrack {
            dashboard: self,
            in_room,
        })
        .width(Fill)
        .height(height);
        let detail = if in_room {
            self.cast_progress().map(|(cast, _)| cast.name.as_str())
        } else {
            None
        }
        .or_else(|| self.xp.as_ref().map(|xp| xp.detail.as_str()));
        match detail.filter(|detail| !detail.is_empty()) {
            Some(detail) => tooltip(track, text(detail).size(13), tooltip::Position::Top).into(),
            None => track.into(),
        }
    }

    fn slot_art(&self, slot: &Slot) -> Option<image::Handle> {
        slot.icon
            .and_then(|id| self.icons.get(id))
            .or_else(|| self.art.get(slot.art.as_deref()?).cloned())
    }

    fn cast_progress(&self) -> Option<(&Cast, f32)> {
        let cast = self.cast.as_ref()?;
        let left = cast.ends.checked_duration_since(Instant::now())?;
        let remaining = (left.as_secs_f32() / cast.duration).clamp(0.0, 1.0);
        Some((
            cast,
            if cast.channel {
                remaining
            } else {
                1.0 - remaining
            },
        ))
    }

    fn party_view<'a>(&'a self, members: &'a [PartyMember], scale: f32) -> Element<'a, Message> {
        let mut contents: Column<'a, Message> = Column::new().spacing(3).width(Fill);
        if members.is_empty() {
            contents = contents.push(text(tr("No party members")).size(14));
        }
        for member in members {
            let size = 38.0 * scale;
            let avatar: Element<'_, Message> = match self.art.get(&member.class) {
                Some(art) => image(art.clone()).width(size).height(size).into(),
                None => {
                    let initial = member.name.chars().next().unwrap_or('?');
                    container(
                        text(initial)
                            .font(SERIF)
                            .size(25.0 * scale)
                            .color(QUEST_BLUE),
                    )
                    .center_x(size)
                    .center_y(size)
                    .style(|theme| framed(theme, Color::from_rgb8(30, 33, 39)))
                    .into()
                }
            };
            let title = text(&member.name)
                .font(SERIF)
                .size(24.0 * scale)
                .color(Color::from_rgb8(72, 197, 226));
            let entry = column![title].push_maybe((!member.detail.is_empty()).then(|| {
                text(&member.detail)
                    .size(16.0 * scale)
                    .style(skin::muted_text)
            }));
            let selected = member.selected;
            contents = contents.push(
                container(stack![
                    row![avatar, entry]
                        .align_y(Alignment::Center)
                        .spacing(10.0 * scale)
                        .padding([5, 11])
                        .width(Fill),
                    accent(move |theme| if selected {
                        skin::colors(theme).accent
                    } else {
                        Color::from_rgb8(61, 182, 209)
                    }),
                ])
                .width(Fill)
                .style(move |theme| {
                    let colors = skin::colors(theme);
                    let color = match (selected, skin::is_classic(theme)) {
                        (true, true) => Color::from_rgb8(43, 33, 17),
                        (true, false) => colors.selected,
                        (false, _) => colors.ink,
                    };
                    container::Style::default().background(color)
                }),
            );
        }
        container(scrollable(contents).height(Length::Shrink))
            .style(|theme| framed(theme, skin::PANEL))
            .padding(7.0 * scale)
            .max_height(160.0 * scale)
            .width(Fill)
            .into()
    }

    fn chat_view(&self, scale: f32) -> Element<'_, Message> {
        let mut lines = Column::new().height(Length::Shrink).spacing(4);
        if self.chat.is_empty() {
            lines = lines.push(
                text(tr("Waiting for chat"))
                    .size(17.0 * scale)
                    .style(skin::muted_text),
            );
        }
        lines = lines.extend(self.chat.iter().map(|line| {
            text(&line.message)
                .size(18.0 * scale)
                .color(line.color)
                .into()
        }));
        let scroll = scrollable(container(lines).padding([5, 10]).width(Fill))
            .height(Length::Shrink)
            .anchor_bottom();
        container(column![
            container(scroll).align_bottom(Fill).width(Fill),
            focus::button(
                flat_button(
                    text(tr("Chat"))
                        .style(skin::muted_text)
                        .size(18.0 * scale)
                        .center()
                        .width(Fill)
                )
                .width(Fill),
                Message::Show(Page::Room(CHAT)),
            )
        ])
        .height(Fill)
        .width(Fill)
        .style(|theme| framed(theme, skin::PANEL))
        .into()
    }
}

fn accent(color: impl Fn(&Theme) -> Color + 'static) -> Element<'static, Message> {
    container(Space::new(4, Fill))
        .style(move |theme| container::Style::default().background(color(theme)))
        .into()
}

fn framed(theme: &Theme, classic_fill: Color) -> container::Style {
    let colors = skin::colors(theme);
    let classic = skin::is_classic(theme);
    container::Style::default()
        .background(if classic { classic_fill } else { colors.panel })
        .border(Border {
            color: if classic { FRAME_EDGE } else { colors.edge },
            width: 3.0,
            radius: 9.0.into(),
        })
}

fn flat_button<'a>(content: impl Into<Element<'a, Message>>) -> button::Button<'a, Message> {
    button(content).padding([4, 8]).style(|theme, status| {
        let colors = skin::colors(theme);
        let hover = if skin::is_classic(theme) {
            Color::from_rgb8(50, 39, 24)
        } else {
            colors.selected
        };
        button::Style {
            background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                .then_some(hover.into()),
            text_color: colors.text,
            ..button::Style::default()
        }
    })
}

fn map_button<'a>(content: impl Into<Element<'a, Message>>) -> button::Button<'a, Message> {
    button(content).padding([1, 6]).style(|theme, status| {
        let colors = skin::colors(theme);
        let classic = skin::is_classic(theme);
        button::Style {
            text_color: colors.accent,
            background: Some(
                if classic {
                    Color::from_rgb8(14, 20, 39)
                } else {
                    colors.field
                }
                .into(),
            ),
            border: Border {
                color: if status == button::Status::Hovered {
                    colors.accent
                } else if classic {
                    Color::from_rgb8(129, 115, 95)
                } else {
                    colors.edge
                },
                width: 3.0,
                radius: 9.0.into(),
            },
            ..button::Style::default()
        }
    })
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
            "player" => tr("You"),
            "pet" => tr("Pet"),
            _ => "",
        };
        let status = if member["off"].as_bool() == Some(true) {
            tr("Offline")
        } else if member["dead"].as_bool() == Some(true) {
            tr("Dead")
        } else if member["rng"].as_bool() == Some(false) {
            tr("Out of range")
        } else {
            ""
        };
        let level = member["lv"]
            .as_u64()
            .filter(|level| *level > 0)
            .map(|level| tr_format("Level {level}", &[("level", &level)]))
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
                tr("Unknown member").into()
            } else {
                name
            },
            detail,
            class: format!(
                "classicon_{}",
                clean_text(&member["c"]).to_ascii_lowercase()
            ),
            selected: party_mode && party["box"].as_u64() == Some((index + 1) as u64),
        });
    }
    let pet = &party["pd"];
    if !has_pet && pet.is_object() {
        let name = clean_text(&pet["n"]);
        members.push(PartyMember {
            name: if name.is_empty() {
                tr("Pet").into()
            } else {
                name
            },
            detail: if pet["k"].as_str() == Some("call") {
                tr("Pet away")
            } else {
                tr("Pet dead")
            }
            .into(),
            class: String::new(),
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
        ("failed", tr("Failed")),
        ("ready", tr("Ready to turn in")),
        ("done", tr("Complete")),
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
            tr("Untitled quest").into()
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
                    tr(&title_case(&value)).into()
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

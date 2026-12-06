use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use gtk::{gdk, glib, pango, prelude::*};
use serde_json::Value;

use super::{button, clear, column, icon_button, label, set_text};
use crate::terrain::{MapRequest, MapView, TerrainWorker};
use crate::terrain_view::TerrainView;

#[derive(Default, PartialEq)]
struct Radar {
    position: Option<(f64, f64)>,
    facing: f64,
    markers: Vec<(bool, f64, f64)>,
}

struct IconSlot {
    id: Cell<Option<u32>>,
    image: gtk::Image,
}

impl IconSlot {
    fn new() -> Self {
        let image = gtk::Image::new();
        image.set_pixel_size(24);
        image.set_visible(false);
        Self {
            id: Cell::new(None),
            image,
        }
    }
}

pub(super) struct Dashboard {
    pub root: gtk::Box,
    pub zone: gtk::Button,
    pub calendar: gtk::Button,
    pub chat_link: gtk::Button,
    left: gtk::Box,
    map_overlay: gtk::Overlay,
    party: gtk::Box,
    chat: gtk::Box,
    chat_scroll: gtk::ScrolledWindow,
    chat_follow: Rc<Cell<bool>>,
    quest: gtk::Expander,
    quest_title: gtk::Label,
    quest_detail: gtk::Label,
    location: gtk::Label,
    map_canvas: gtk::DrawingArea,
    radar: Rc<RefCell<Radar>>,
    place: Rc<RefCell<Value>>,
    terrain: Option<Rc<RefCell<TerrainView>>>,
    hud: gtk::Box,
    hud_groups: [gtk::Grid; 2],
    hud_slots: Vec<gtk::Box>,
    action_icons: Vec<IconSlot>,
    cast_icons: Vec<IconSlot>,
    icon_cache: RefCell<HashMap<u32, Option<gdk::Texture>>>,
    worker: Option<Rc<TerrainWorker>>,
    hud_center: gtk::Box,
    clock: gtk::Label,
    bag_space: gtk::Label,
    action_labels: Vec<gtk::Label>,
    action_order: [usize; 8],
    hud_status: gtk::Label,
    belt: gtk::Box,
    cast_slots: Vec<gtk::Label>,
    xp: gtk::ProgressBar,
    previous: RefCell<[Value; 4]>,
}

impl Dashboard {
    pub fn live_hud(&self, fields: &Value) -> bool {
        let bar = &fields["actionbar"];
        self.hud.is_mapped()
            && bar["hud"]["ok"].as_bool() == Some(true)
            && bar["hudS"]["bu"].as_u64() != Some(0)
            && bar["hud"]["L"].as_object().is_some_and(|layers| {
                layers
                    .values()
                    .any(|layer| layer.as_array().is_some_and(|actions| !actions.is_empty()))
            })
    }

    pub fn new(assets: &Path, worker: Option<Rc<TerrainWorker>>) -> Self {
        let root = column(8);
        root.add_css_class("home-dashboard");

        let hud = gtk::Box::builder().spacing(13).build();
        hud.add_css_class("companion-hud");
        hud.set_tooltip_text(Some("Live controller HUD (read-only)"));
        root.append(&hud);
        let shoulder = |name| {
            let shoulder = label(name);
            shoulder.add_css_class("companion-shoulder");
            shoulder.set_valign(gtk::Align::Center);
            shoulder.set_xalign(0.5);
            shoulder
        };
        let group = || {
            gtk::Grid::builder()
                .column_spacing(2)
                .column_homogeneous(true)
                .row_homogeneous(true)
                .hexpand(true)
                .build()
        };
        let hud_groups = [group(), group()];
        let hud_center = column(3);
        hud_center.set_valign(gtk::Align::Center);
        let clock = label("");
        clock.set_xalign(0.5);
        clock.add_css_class("companion-clock");
        hud_center.append(&clock);
        let hud_status = label("");
        hud_status.set_xalign(0.5);
        hud_status.add_css_class("ds-muted");
        hud_center.append(&hud_status);
        let bag_space = label("");
        bag_space.set_xalign(0.5);
        bag_space.add_css_class("ds-muted");
        hud_center.append(&bag_space);
        hud.append(&shoulder("L"));
        hud.append(&hud_groups[0]);
        hud.append(&hud_center);
        hud.append(&hud_groups[1]);
        hud.append(&shoulder("R"));

        let swap = crate::platform::steam_face_swap() != Some(false);
        let face = if swap {
            ["Y", "X", "A", "B"]
        } else {
            ["X", "Y", "B", "A"]
        };
        let mut action_labels = Vec::new();
        let mut action_icons = Vec::new();
        let mut hud_slots = Vec::new();
        for (index, key) in ["◀", "▲", "▶", "▼"].into_iter().chain(face).enumerate() {
            let slot = column(0);
            slot.set_hexpand(true);
            slot.add_css_class(if index < 4 {
                "companion-dpad"
            } else {
                "companion-face"
            });
            let action = label("—");
            action.set_xalign(0.5);
            action.set_ellipsize(pango::EllipsizeMode::End);
            let icon = IconSlot::new();
            slot.append(&icon.image);
            slot.append(&action);
            let keycap = label(key);
            keycap.set_xalign(0.5);
            keycap.add_css_class("ds-muted");
            slot.append(&keycap);
            hud_slots.push(slot);
            action_labels.push(action);
            action_icons.push(icon);
        }

        let columns = gtk::Box::builder()
            .spacing(8)
            .homogeneous(true)
            .vexpand(true)
            .margin_start(8)
            .margin_end(8)
            .build();
        root.append(&columns);

        let left = column(8);
        columns.append(&left);
        let party = column(4);
        party.add_css_class("home-party");
        party.set_visible(false);
        left.append(&party);

        let chat_panel = column(0);
        chat_panel.add_css_class("home-chat");
        chat_panel.set_vexpand(true);
        left.append(&chat_panel);
        let chat_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        let chat = column(4);
        chat.set_valign(gtk::Align::End);
        chat.set_margin_top(8);
        chat.set_margin_bottom(8);
        chat.set_margin_start(10);
        chat.set_margin_end(10);
        let chat_follow = Rc::new(Cell::new(true));
        let follow = chat_follow.clone();
        chat_scroll
            .vadjustment()
            .connect_changed(move |adjustment| {
                if follow.get() {
                    adjustment.set_value(adjustment.upper() - adjustment.page_size());
                }
            });
        chat_scroll.set_child(Some(&chat));
        chat_panel.append(&chat_scroll);
        let chat_link = button("Chat", "home-rail");
        chat_link.add_css_class("home-chat-link");
        chat_link.set_tooltip_text(Some("Open full chat log"));
        chat_panel.append(&chat_link);

        let map_overlay = gtk::Overlay::new();
        map_overlay.set_vexpand(true);
        columns.append(&map_overlay);
        let map = column(0);
        map.add_css_class("home-map");
        map.add_css_class("home-no-terrain");
        map_overlay.set_child(Some(&map));
        let map_head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        map_head.add_css_class("home-map-header");
        let zone = button("Waiting for map data", "home-zone");
        zone.set_hexpand(true);
        zone.set_tooltip_text(Some("Open full map"));
        if let Some(child) = zone.child().and_downcast::<gtk::Label>() {
            child.set_ellipsize(pango::EllipsizeMode::End);
        }
        map_head.append(&zone);
        let calendar = icon_button(assets, "Calendar", "calendar", "▦", 28);
        calendar.add_css_class("home-calendar");
        map_head.append(&calendar);
        map.append(&map_head);

        let quest = gtk::Expander::builder()
            .expanded(true)
            .valign(gtk::Align::Start)
            .margin_start(8)
            .margin_end(8)
            .margin_top(70)
            .build();
        quest.add_css_class("home-quest");
        quest.set_visible(false);
        let quest_title = label("");
        quest_title.set_ellipsize(pango::EllipsizeMode::End);
        quest_title.add_css_class("home-quest-title");
        quest.set_label_widget(Some(&quest_title));
        let quest_detail = label("");
        quest_detail.set_wrap(true);
        quest_detail.set_wrap_mode(pango::WrapMode::WordChar);
        quest_detail.set_lines(4);
        quest_detail.set_ellipsize(pango::EllipsizeMode::End);
        quest_detail.add_css_class("home-quest-detail");
        quest.set_child(Some(&quest_detail));
        map_overlay.add_overlay(&quest);

        let map_canvas = gtk::DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .content_height(48)
            .build();
        let radar = Rc::new(RefCell::new(Radar::default()));
        let place = Rc::new(RefCell::new(Value::Null));
        let terrain = worker
            .clone()
            .map(|worker| TerrainView::new(worker, MapView::Dashboard));
        let position = radar.clone();
        let paint_terrain = terrain.clone();
        map_canvas.set_draw_func(move |_, context, width, height| {
            let terrain = paint_terrain.as_ref().map(|terrain| terrain.borrow());
            position.borrow().draw(
                context,
                f64::from(width),
                f64::from(height),
                terrain.as_deref(),
            );
        });
        map.append(&map_canvas);
        let location = label("");
        let terrain_status = label("Terrain unavailable");
        for ilabel in [&location, &terrain_status] {
            ilabel.set_xalign(0.5);
            ilabel.set_ellipsize(pango::EllipsizeMode::End);
            ilabel.add_css_class("home-location");
            map.append(ilabel);
        }
        if let Some(terrain) = &terrain {
            let position = place.clone();
            TerrainView::connect(
                terrain,
                &map_canvas,
                &terrain_status,
                move |width, height| MapRequest::from_map(&position.borrow(), width, height),
            );
        }

        let belt = gtk::Box::builder()
            .spacing(4)
            .homogeneous(true)
            .margin_start(8)
            .margin_end(8)
            .build();
        belt.add_css_class("companion-belt");
        let mut cast_icons = Vec::new();
        let cast_slots = (0..8)
            .map(|_| {
                let slot = label("");
                slot.set_ellipsize(pango::EllipsizeMode::End);
                slot.set_xalign(0.5);
                let icon = IconSlot::new();
                let contents = column(1);
                contents.append(&icon.image);
                contents.append(&slot);
                belt.append(&contents);
                cast_icons.push(icon);
                slot
            })
            .collect();
        root.append(&belt);
        let xp = gtk::ProgressBar::builder()
            .margin_start(2)
            .margin_end(2)
            .build();
        xp.add_css_class("companion-xp");
        xp.set_visible(false);
        root.append(&xp);

        let dash = Self {
            root,
            zone,
            calendar,
            chat_link,
            left,
            map_overlay,
            party,
            chat,
            chat_scroll,
            chat_follow,
            quest,
            quest_title,
            quest_detail,
            location,
            map_canvas,
            radar,
            place,
            terrain,
            hud,
            hud_groups,
            hud_slots,
            action_icons,
            cast_icons,
            icon_cache: RefCell::default(),
            worker,
            hud_center,
            clock,
            bag_space,
            action_labels,
            action_order: if swap {
                [0, 1, 2, 3, 5, 4, 7, 6]
            } else {
                [0, 1, 2, 3, 4, 5, 6, 7]
            },
            hud_status,
            belt,
            cast_slots,
            xp,
            previous: RefCell::default(),
        };
        dash.set_compact(false);
        dash.render_chat(&Value::Null);
        dash
    }

    pub fn set_compact(&self, compact: bool) {
        self.hud_center.set_visible(!compact);
        let cross = [(0, 1), (1, 0), (2, 1), (1, 2)];
        for (index, slot) in self.hud_slots.iter().enumerate() {
            let group = &self.hud_groups[index / 4];
            if slot.parent().is_some() {
                group.remove(slot);
            }
            let position = index % 4;
            let (x, y) = if compact {
                (position as i32, 0)
            } else {
                cross[position]
            };
            group.attach(slot, x, y, 1, 1);
        }
        if compact {
            self.hud.add_css_class("compact");
        } else {
            self.hud.remove_css_class("compact");
        }
    }

    pub fn dock_quest(&self, docked: bool) {
        if docked {
            self.map_overlay.remove_overlay(&self.quest);
            self.quest.set_margin_start(0);
            self.quest.set_margin_end(0);
            self.quest.set_margin_top(0);
            self.left.prepend(&self.quest);
        } else {
            self.left.remove(&self.quest);
            self.quest.set_margin_start(8);
            self.quest.set_margin_end(8);
            self.quest.set_margin_top(70);
            self.map_overlay.add_overlay(&self.quest);
        }
    }

    pub fn update(&self, fields: &Value) {
        let mut previous = self.previous.borrow_mut();
        for (index, key) in ["map", "party", "chat", "quests"].into_iter().enumerate() {
            let new = &fields[key];
            if *new != previous[index] {
                match key {
                    "map" => self.render_map(new),
                    "party" => self.render_party(new),
                    "chat" => self.render_chat(new),
                    _ => self.render_quest(new),
                }
                previous[index] = new.clone();
            }
        }
        self.render_hud(fields);
    }

    fn render_map(&self, place: &Value) {
        let previous = self.place.replace(place.clone());
        if (previous["mapID"] != place["mapID"]
            || previous["cont"] != place["cont"]
            || previous["indoors"] != place["indoors"]
            || previous["rect"] != place["rect"])
            && let Some(terrain) = &self.terrain
        {
            terrain.borrow_mut().clear();
            self.map_canvas.queue_draw();
        }
        let valid = place["ok"].as_bool() != Some(false);
        let position = valid.then(|| point(place)).flatten();
        let zone = text(&place["zone"]);
        let subzone = text(&place["subzone"]);
        let zone_label = if !valid {
            ""
        } else if subzone.is_empty() {
            &zone
        } else {
            &subzone
        };
        self.zone.set_label(if zone_label.is_empty() {
            "Waiting for map data"
        } else {
            zone_label
        });
        for state in ["hostile", "contested"] {
            if valid && place["pvp"].as_str() == Some(state) {
                self.zone.add_css_class(state);
            } else {
                self.zone.remove_css_class(state);
            }
        }
        let coordinates = position
            .map(|(x, y)| format!("{:.1}%, {:.1}%", x * 100.0, y * 100.0))
            .unwrap_or_default();
        let full_location = if valid {
            joined([
                zone.clone(),
                if zone == subzone {
                    String::new()
                } else {
                    subzone
                },
                coordinates,
            ])
        } else {
            String::new()
        };
        set_text(&self.location, &full_location);
        let radar = Radar {
            position,
            facing: place["facing"].as_f64().unwrap_or_default(),
            markers: ["pois", "quests"]
                .into_iter()
                .flat_map(|kind| {
                    rows(&place[kind]).take(120).filter_map(move |marker| {
                        point(marker).map(|(x, y)| (kind == "quests", x, y))
                    })
                })
                .collect(),
        };
        if radar != *self.radar.borrow() {
            self.radar.replace(radar);
            self.map_canvas.queue_draw();
        }
    }

    fn render_party(&self, party: &Value) {
        let party_mode = party["on"].as_bool() == Some(true);
        self.party
            .set_visible(party_mode || party["grp"].as_bool() == Some(true));
        clear(&self.party);
        let mut has_pet = false;
        for (index, member) in rows(&party["m"]).take(6).enumerate() {
            let unit = text(&member["u"]);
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
            let role = text(&member["role"]);
            let detail = joined([
                kind.into(),
                level,
                title_case(&text(&member["c"])),
                if role == "NONE" {
                    String::new()
                } else {
                    title_case(&role)
                },
                status.into(),
            ]);
            let name = text(&member["n"]);
            let selected = party_mode && party["box"].as_u64() == Some((index + 1) as u64);
            self.party.append(&party_row(
                if name.is_empty() {
                    "Unknown member"
                } else {
                    &name
                },
                &detail,
                selected,
            ));
        }
        let pet = &party["pd"];
        if !has_pet && pet.is_object() {
            let name = text(&pet["n"]);
            let status = if pet["k"].as_str() == Some("call") {
                "Pet away"
            } else {
                "Pet dead"
            };
            self.party.append(&party_row(
                if name.is_empty() { "Pet" } else { &name },
                status,
                false,
            ));
        }
        if self.party.first_child().is_none() {
            self.party.append(&label("No party members"));
        }
    }

    fn render_chat(&self, chat: &Value) {
        let adjustment = self.chat_scroll.vadjustment();
        self.chat_follow
            .set(adjustment.value() + adjustment.page_size() >= adjustment.upper() - 4.0);
        clear(&self.chat);
        for line in rows(&chat["lines"]).take(160) {
            let message = text_with_limit(&line["text"], 800);
            if message.is_empty() {
                continue;
            }
            let row = label("");
            row.set_wrap(true);
            row.set_wrap_mode(pango::WrapMode::WordChar);
            let color = match line["ch"].as_str() {
                Some("say") => "#fff5e1",
                Some("yell") => "#ff5555",
                Some("party") => "#aaaaff",
                Some("raid") => "#ff803f",
                Some("guild" | "officer") => "#40ff40",
                Some("whisper") => "#ff80ff",
                Some("channel" | "general" | "trade") => "#ffc0a3",
                Some("loot") => "#5cff69",
                Some("system") => "#ffff38",
                _ => "#e8dcc0",
            };
            row.set_markup(&format!(
                "<span foreground=\"{color}\">{}</span>",
                glib::markup_escape_text(&message)
            ));
            self.chat.append(&row);
        }
        if self.chat.first_child().is_none() {
            let empty = label("Waiting for chat");
            empty.add_css_class("ds-muted");
            self.chat.append(&empty);
        }
    }

    fn render_quest(&self, quests: &Value) {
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
            });
        self.quest.set_visible(quest.is_some());
        let Some(quest) = quest else {
            self.quest_title.set_text("");
            return;
        };
        let title = text(&quest["title"]);
        let title = if title.is_empty() {
            "Untitled quest"
        } else {
            &title
        };
        let decorated = format!("!   {title}");
        if self.quest_title.text() != decorated {
            self.quest_title.set_markup(&format!(
                "<span foreground=\"#ffd100\">!   </span>{}",
                glib::markup_escape_text(title)
            ));
            self.quest.set_expanded(true);
        }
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
                let title = text(&obj["t"]);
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
        set_text(&self.quest_detail, &detail);
    }

    pub fn update_clock(&self) {
        if let Ok(time) = glib::DateTime::now_local().and_then(|time| time.format("%l:%M %p")) {
            set_text(&self.clock, time.trim_start());
        }
        self.update_icons();
    }

    fn update_icons(&self) {
        let Some(worker) = &self.worker else { return };
        let mut cache = self.icon_cache.borrow_mut();
        while let Some((id, image)) = worker.take_icon() {
            cache.insert(id, image.map(|image| image.texture()));
        }
        for slot in self.action_icons.iter().chain(&self.cast_icons) {
            let id = slot.id.get();
            if let Some(id) = id.filter(|id| !cache.contains_key(id)) {
                worker.request_icon(id);
            }
            let texture = id.and_then(|id| cache.get(&id)).and_then(Option::as_ref);
            if slot.image.paintable().as_ref() != texture.map(|texture| texture.upcast_ref()) {
                slot.image.set_paintable(texture);
            }
            slot.image.set_visible(texture.is_some());
        }
    }

    fn render_hud(&self, fields: &Value) {
        let bar = &fields["actionbar"];
        let active = bar["activeLayer"]
            .as_str()
            .filter(|key| matches!(*key, "n" | "lt" | "rt" | "lr"))
            .unwrap_or("n");
        let hud = &bar["hud"];
        let mut actions: [Option<&Value>; 8] = [None; 8];
        for action in rows(&hud["L"][active]).take(8) {
            if let Some(index) = action["p"].as_u64().filter(|pos| (1..=8).contains(pos)) {
                actions[index as usize - 1] = Some(action);
            }
        }
        let state = &bar["hudS"];
        let combat = state["c"].as_bool() == Some(true);
        let fight =
            combat && (state["aa"].as_bool() == Some(true) || state["ar"].as_bool() == Some(true));
        let live = hud["ok"].as_bool() == Some(true) && state["bu"].as_u64() != Some(0);
        let toolbar = &fields["padmap"]["dpad"];
        for (index, badge) in self.action_labels.iter().enumerate() {
            let slot = self.action_order[index];
            let binding = if slot < 4 && live && !combat && toolbar["on"].as_bool() == Some(true) {
                text(&toolbar["d"][(slot + 1).to_string()])
            } else {
                String::new()
            };
            let name = if binding.is_empty() {
                actions[slot].map(action_name).unwrap_or_default()
            } else {
                title_case(&binding)
            };
            set_text(badge, &name);
            let icon = binding
                .is_empty()
                .then(|| actions[slot])
                .flatten()
                .and_then(|item| file_id(&item["look"]["i"]).or_else(|| file_id(&item["i"])));
            self.action_icons[index].id.set(icon);
        }

        let bags = &fields["bags"];
        let money = bags["money"]
            .as_u64()
            .map(|copper| {
                format!(
                    "{}g  {}s  {}c",
                    copper / 10_000,
                    copper / 100 % 100,
                    copper % 100
                )
            })
            .unwrap_or_default();
        let space = bags["free"]
            .as_u64()
            .zip(bags["total"].as_u64())
            .filter(|(free, total)| free <= total)
            .map(|(free, total)| format!("{}/{total}", total - free))
            .unwrap_or_default();
        self.clock.set_visible(live);
        self.bag_space.set_visible(live && !space.is_empty());
        set_text(
            &self.hud_status,
            if live {
                &money
            } else {
                "Waiting for controller"
            },
        );
        set_text(&self.bag_space, &space);
        self.bag_space.set_tooltip_text(Some("Used bag slots"));

        let xp = &fields["character"]["xp"];
        let amount = xp["cur"]
            .as_f64()
            .zip(xp["max"].as_f64().filter(|max| *max > 0.0));
        self.xp
            .set_visible(xp["show"].as_bool() == Some(true) && amount.is_some());
        if let Some((cur, max)) = amount {
            self.xp.set_fraction((cur / max).clamp(0.0, 1.0));
            let xp_text = text(&xp["text"]);
            self.xp
                .set_tooltip_text((!xp_text.is_empty()).then_some(&xp_text));
        }

        let belt = &fields["castbar"];
        let show_combat = belt["show"].as_u64() == Some(1);
        let show_party =
            fields["party"]["on"].as_bool() == Some(true) && belt["ps"].as_u64() == Some(1);
        self.belt.set_visible(!fight || show_combat || show_party);
        let mut slots = [None; 8];
        for (key, enabled) in [("e", true), ("f", fight && show_combat), ("p", show_party)] {
            if !enabled {
                continue;
            }
            for entry in rows(&belt[key]).take(32) {
                if let Some(index) = entry["s"].as_u64().filter(|pos| (1..=8).contains(pos)) {
                    slots[index as usize - 1] = Some(entry);
                }
            }
        }
        for ((slot, icon), item) in self.cast_slots.iter().zip(&self.cast_icons).zip(slots) {
            let name = item.map(action_name).unwrap_or_default();
            let count = item
                .and_then(|item| item["ct"].as_u64())
                .filter(|count| *count > 1)
                .map(|count| count.to_string())
                .unwrap_or_default();
            set_text(slot, &joined([name, count]));
            icon.id.set(item.and_then(|item| file_id(&item["i"])));
        }
        self.update_icons();
    }
}

fn file_id(value: &Value) -> Option<u32> {
    value
        .as_u64()
        .and_then(|id| u32::try_from(id).ok())
        .filter(|id| *id != 0)
}

impl Radar {
    fn draw(
        &self,
        cr: &gtk::cairo::Context,
        width: f64,
        height: f64,
        terrain: Option<&TerrainView>,
    ) {
        let radius = width.min(height) * 0.35;
        let (cx, cy) = (width / 2.0, height / 2.0);
        let painted = terrain.is_some_and(|terrain| terrain.draw(cr, width, height));
        if !painted {
            cr.set_source_rgb(0.19, 0.27, 0.51);
            cr.set_line_width(1.0);
            for section in [0.25, 0.50, 0.75] {
                cr.move_to(width * section, 0.0);
                cr.line_to(width * section, height);
                cr.move_to(0.0, height * section);
                cr.line_to(width, height * section);
            }
            let _ = cr.stroke();
        }
        let Some((x, y)) = self.position else { return };
        for &(quest, px, py) in &self.markers {
            let (mx, my) = if let Some(terrain) = terrain.filter(|_| painted) {
                let Some(point) = terrain.project(Some((px, py)), width, height) else {
                    continue;
                };
                point
            } else {
                let dx = (px - x) * radius * 8.0;
                let dy = (py - y) * radius * 8.0;
                if dx.hypot(dy) > radius {
                    continue;
                }
                (cx + dx, cy + dy)
            };
            if quest {
                cr.set_source_rgb(1.0, 0.82, 0.0);
                cr.move_to(mx - 2.0, my + 5.0);
                let _ = cr.show_text("!");
            } else {
                cr.set_source_rgb(0.55, 0.70, 0.82);
                cr.arc(mx, my, 2.5, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
        }
        let (player_x, player_y) = terrain
            .and_then(|terrain| terrain.project(None, width, height))
            .unwrap_or((cx, cy));
        cr.translate(player_x, player_y);
        cr.rotate(-self.facing);
        cr.move_to(0.0, -12.0);
        cr.line_to(7.0, 8.0);
        cr.line_to(0.0, 4.0);
        cr.line_to(-7.0, 8.0);
        cr.close_path();
        cr.set_source_rgb(0.05, 0.06, 0.08);
        cr.set_line_width(2.5);
        let _ = cr.stroke_preserve();
        cr.set_source_rgb(0.84, 0.87, 0.89);
        let _ = cr.fill();
    }
}

fn party_row(name: &str, detail: &str, selected: bool) -> gtk::Box {
    let row = column(1);
    row.add_css_class("home-row");
    if selected {
        row.add_css_class("home-picked");
    }
    let name = label(name);
    name.set_ellipsize(pango::EllipsizeMode::End);
    row.append(&name);
    if !detail.is_empty() {
        let detail = label(detail);
        detail.add_css_class("ds-muted");
        detail.set_ellipsize(pango::EllipsizeMode::End);
        row.append(&detail);
    }
    row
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
            let value = text(&entry[key]);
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

fn text(value: &Value) -> String {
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

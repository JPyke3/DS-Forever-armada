use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use iced::widget::{
    Column, Space, button, canvas, column, container, image, opaque, row, scrollable, stack, text,
    tooltip,
};
use iced::{Alignment, Border, Color, Element, Fill, Length, Theme};
use serde_json::Value;

use super::bottom::{
    self, Belt, CardLook, CardSize, Docks, Edge, Layout, Pane, Part, Preferences,
    Quest as QuestPlacement, Rest, Scene, Widget,
};
use super::controller::{self, Face, Glyphs, skills};
use super::icons::LiveIcons;
use super::navigation::{art_handle, icon_art, kit_art, room_glyph, surface::surface};
use super::{CALENDAR, CHAT, MAP, Message, Navigation, Page, focus};
use crate::input_controls::{TouchCast, context::Unit};
use crate::localization::{tr, tr_format};
use crate::platform::TriggerLayer;
use crate::rooms::{self, chat};
use crate::skin::{self, GOLD, SERIF};
use crate::terrain_view::{MinimapOverlay, TerrainView};
use crate::world::{
    Docs, SkillAlerts, SkillLook,
    holds::{Charge, Cooldown},
};

pub(super) mod bags;
pub(super) mod belt;
mod clock;
mod wings;
pub(super) use hud::UpperBand;
pub(super) use wings::Pieces;
pub(super) use wings::Slide;
mod hold;
mod hud;
mod tracking;

use clock::ClockBand;

use belt::CastBelt;
use hud::{ControllerBand, DockTrack, active_cast};
use tracking::TrackingBars;

const OVERVIEW_GOAL_HEIGHT: f32 = 112.;
const FRAME_EDGE: Color = Color::from_rgb(0.46, 0.39, 0.29);
const QUEST_BLUE: Color = Color::from_rgb(0.52, 0.81, 1.0);
const DIRECTIONS: [&str; 4] = ["left", "up", "right", "down"];
const FACE_PLATES: [&str; 4] = ["x", "y", "b", "a"];
const HUD_LAYERS: [(TriggerLayer, &str); 4] = [
    (TriggerLayer::Base, "n"),
    (TriggerLayer::Left, "lt"),
    (TriggerLayer::Right, "rt"),
    (TriggerLayer::Both, "lr"),
];

#[derive(Default)]
struct Slot {
    label: String,
    icon: Option<u32>,
    checked: bool,
    count: Option<u64>,
    art: Option<String>,
    dimmed: bool,
    touch_cast: Option<TouchCast>,
    spell: Option<i64>,
    alert: Option<SkillLook>,
    alternate: Option<Alternate>,
    charge: Option<Charge>,
    cooldown: Option<Cooldown>,
    item: Option<u64>,
}

struct Alternate {
    cooldown: Option<Cooldown>,
    icon: Option<u32>,
    label: String,
    alert: Option<SkillLook>,
}

/// Controller places are side-specific. Only the cast belt uses the by-spell fallback.
fn skill_alert(
    alerts: &SkillAlerts,
    look: Option<SkillLook>,
    assigned: i64,
    shown: Option<i64>,
    state: Option<&Value>,
    cooldown: Option<Cooldown>,
) -> Option<SkillLook> {
    let look = look?;
    if !alerts.fight || assigned <= 0 {
        return None;
    }
    if look.buff {
        return alerts.missing.contains(&assigned).then_some(look);
    }
    (shown == Some(assigned)
        && state.is_none_or(|s| s["u"] == 1 && s["cd"] != 1)
        && cooldown.is_none_or(|cd| cd.ends <= Instant::now()))
    .then_some(look)
}

fn usable(status: Option<&Value>) -> bool {
    status.is_none_or(|s| s["u"] != 0 && s["m"] != 1)
}

fn spell_id(entry: &Value) -> Option<i64> {
    let kind = entry["k"].as_str().or_else(|| entry["t"].as_str());
    entry["rk"]
        .as_i64()
        .filter(|&n| n > 0)
        .or_else(|| entry["ms"].as_i64())
        .or_else(|| {
            matches!(kind, None | Some("spell"))
                .then(|| entry["id"].as_i64())
                .flatten()
        })
        .filter(|&n| n > 0)
}

fn spell_state(state: &Value, id: Option<i64>) -> Option<&Value> {
    let id = id?;
    rows(&state["fs"]).take(512).find(|s| s["i"] == id)
}

struct PartyMember {
    unit: Option<Unit>,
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

struct Swing {
    ends: Instant,
    duration: f32,
}

impl Swing {
    fn progress(&self, now: Instant) -> Option<f32> {
        let left = self.ends.checked_duration_since(now)?;
        Some((1.0 - left.as_secs_f32() / self.duration).clamp(0.0, 1.0))
    }
}

struct BeltSlots {
    base: [Option<Slot>; 8],
    combat: [Option<Slot>; 8],
    party: [Option<Slot>; 8],
    show_party: bool,
    show_combat: bool,
}

impl BeltSlots {
    fn visible(&self, combat: bool, party: bool) -> [Option<&Slot>; 8] {
        std::array::from_fn(|index| {
            (party && self.show_party)
                .then(|| self.party[index].as_ref())
                .flatten()
                .or_else(|| {
                    (combat && self.show_combat)
                        .then(|| self.combat[index].as_ref())
                        .flatten()
                })
                .or(self.base[index].as_ref())
        })
    }
}

struct Quest {
    title: String,
    details: Vec<String>,
    next: usize,
}

#[derive(Clone, Copy)]
pub(super) enum Mode {
    Play {
        reveal: f32,
        compact: f32,
        menus: bool,
        touch_cast: bool,
        height: f32,
    },
    Preview {
        scene: Scene,
        lifted: Option<Widget>,
    },
}

pub(super) struct Dashboard {
    pub(super) bags: bags::Cursor,
    pub live_hud: bool,
    pub top: wings::TopBar,
    grow: wings::Slide,
    now: Instant,
    controller_live: bool,
    pub(super) active_layer: TriggerLayer,
    pub(super) flash: super::navigation::motion::Motion,
    local_trigger_layer: Option<TriggerLayer>,
    previous: [Value; 6],
    art: HashMap<String, image::Handle>,
    plates: [Option<image::Handle>; 8],
    calendar: Option<image::Handle>,
    actions: [Slot; 8],
    belt: Option<BeltSlots>,
    pub(super) editor: belt::Editor,
    icons: Rc<LiveIcons>,
    combat: bool,
    fight: bool,
    party_mode: bool,
    cast: Option<Cast>,
    swings: [Option<Swing>; 2],
    clock: ClockBand,
    tracking: TrackingBars,
    pub(super) zone: String,
    zone_color: Color,
    location: String,
    party: Option<Vec<PartyMember>>,
    quest: Option<Quest>,
    polestar: Option<Quest>,
    guide_step: Option<(i64, i64)>,
    automatic_focus: bool,
    task: Option<Quest>,
}

impl Dashboard {
    pub fn new(assets: &Path, pack: Option<&Path>, icons: Rc<LiveIcons>, ui_scale: f32) -> Self {
        let mut art = HashMap::new();
        for key in [
            "fixed_interact",
            "fixed_inspect",
            "fixed_jump",
            "pad_rev_a",
            "pad_rev_b",
            "pad_rev_x",
            "pad_rev_y",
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
            bags: Default::default(),
            live_hud: false,
            top: Default::default(),
            grow: Default::default(),
            now: Instant::now(),
            controller_live: false,
            active_layer: TriggerLayer::Base,
            flash: super::navigation::motion::Motion::new(240, 1.),
            local_trigger_layer: None,
            previous: Default::default(),
            art,
            plates,
            calendar: icon_art(assets, "calendar"),
            actions: Default::default(),
            belt: None,
            editor: Default::default(),
            icons,
            combat: false,
            fight: false,
            party_mode: false,
            cast: None,
            swings: [None, None],
            clock: ClockBand::default(),
            tracking: TrackingBars::new(pack, ui_scale),
            zone: tr("Waiting for map data").into(),
            zone_color: GOLD,
            location: String::new(),
            party: None,
            quest: None,
            polestar: None,
            guide_step: None,
            automatic_focus: false,
            task: None,
        }
    }

    pub(super) fn set_task(&mut self, task: Option<(String, Vec<String>)>) {
        self.task = task.map(|(title, details)| Quest {
            title,
            details,
            next: 0,
        });
    }

    pub fn update(&mut self, fields: &Value, docs: &Docs, now: Instant) {
        let action_state = &fields["actionbar"]["hudS"];
        for (index, current) in [
            &fields["map"],
            &fields["party"],
            &fields["quests"],
            action_state,
            &fields["castbar"],
            &fields["itemcd"],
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
                2 => {
                    self.quest = focused_quest(current);
                    let focused = current["focus"].as_u64();
                    self.automatic_focus = focused.is_some()
                        && focused != current["pk"]["q"].as_u64()
                        && rows(&current["list"])
                            .take(100)
                            .any(|q| q["id"].as_u64() == focused && q["watch"] == 0);
                }
                3 => {
                    let previous = &self.previous[index];
                    if self.cast.is_none() || current["cs"] != previous["cs"] {
                        self.cast = active_cast(current, now);
                    }
                    for (swing, key) in self.swings.iter_mut().zip(["sw", "so"]) {
                        if swing.is_none() || current[key] != previous[key] {
                            *swing = active_swing(current, key, now);
                        }
                    }
                }
                4 => self.belt = cast_belt(current),
                _ => self.clock.update_items(current),
            }
            self.previous[index].clone_from(current);
        }
        self.top.observe(fields, now);
        self.update_hud(fields, docs);
        if self.top.live {
            self.grow = Default::default();
        } else {
            self.grow.set(self.fight && !self.party_mode, now);
        }
        self.editor
            .sync(&fields["castbar"], self.combat, self.party_mode);
        self.tracking.update(&fields["character"]);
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

    fn update_hud(&mut self, fields: &Value, docs: &Docs) {
        let bar = &fields["actionbar"];
        let hud = &bar["hud"];
        let state = &bar["hudS"];
        let combat = state["c"].as_bool() == Some(true);
        let fight =
            combat && (state["aa"].as_bool() == Some(true) || state["ar"].as_bool() == Some(true));
        let party_mode = fields["party"]["on"].as_bool() == Some(true);
        self.combat = combat;
        self.fight = fight;
        self.party_mode = party_mode;
        let live = hud["ok"].as_bool() == Some(true) && state["bu"].as_u64() != Some(0);
        self.controller_live = live;
        self.live_hud = live
            && hud["L"].as_object().is_some_and(|layers| {
                layers
                    .values()
                    .any(|layer| layer.as_array().is_some_and(|actions| !actions.is_empty()))
            });

        let alerts = docs.alerts.as_ref().filter(|a| live && combat && a.fight);
        if let Some(belt) = &mut self.belt {
            for layer in [&mut belt.base, &mut belt.combat, &mut belt.party] {
                for (i, entry) in layer.iter_mut().enumerate() {
                    let Some(slot) = entry else { continue };
                    let status = spell_state(state, slot.spell);
                    slot.cooldown = docs
                        .holds
                        .cast_cd(i, slot.item)
                        .filter(|_| !slot.dimmed && usable(status));
                    slot.alert = alerts.and_then(|a| {
                        let id = slot.spell?;
                        skill_alert(
                            a,
                            a.looks.get(&id).copied(),
                            id,
                            Some(id),
                            status,
                            slot.cooldown,
                        )
                    });
                }
            }
        }
        self.update_actions(fields, docs);
        self.clock.update_bags(&fields["bags"], &fields["equipped"]);
    }

    pub(super) fn set_trigger_layer(
        &mut self,
        layer: Option<TriggerLayer>,
        fields: &Value,
        docs: &Docs,
    ) {
        self.local_trigger_layer = layer;
        if self.controller_live {
            self.update_actions(fields, docs);
        }
    }

    fn update_actions(&mut self, fields: &Value, docs: &Docs) {
        let bar = &fields["actionbar"];
        let hud = &bar["hud"];
        let state = &bar["hudS"];
        let bars_usable = state["bu"].as_u64() != Some(0);
        let live = self.controller_live;
        let layer = if bars_usable {
            // A local release also takes precedence over a delayed WoW report.
            HUD_LAYERS
                .iter()
                .position(|&(layer, key)| {
                    live && self.local_trigger_layer == Some(layer) && hud["L"][key].is_array()
                })
                .or_else(|| {
                    HUD_LAYERS
                        .iter()
                        .position(|&(_, key)| bar["activeLayer"] == key)
                })
                .unwrap_or(0)
        } else {
            0
        };
        self.active_layer = HUD_LAYERS[layer].0;
        let active = HUD_LAYERS[layer].1;
        let set = layer as u8 + 1;
        let mut actions: [Option<&Value>; 8] = [None; 8];
        for action in rows(&hud["L"][active]).take(8) {
            if let Some(index) = slot_number(&action["p"]) {
                actions[index] = Some(action);
            }
        }

        // A harmful press can arm the upper bar before combat starts.
        let fight_slots = self.combat || self.top.away;
        let party_mode = self.party_mode;
        let toolbar = &fields["padmap"]["dpad"];
        let show_toolbar = hud["ok"] == true
            && layer == 0
            && !fight_slots
            && !party_mode
            && (toolbar["on"] == true
                || (toolbar["want"] == true && (!bars_usable || toolbar["aside"] == "room")));
        let alerts = docs
            .alerts
            .as_ref()
            .filter(|a| live && self.combat && a.fight);
        self.actions = std::array::from_fn(|slot| {
            if slot < 4 && show_toolbar {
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
                // An empty toolbar place must not expose the action underneath it.
                return Slot::default();
            }
            let pos = slot as u8 + 1;
            let mapping = skills::assignment(&fields["padmap"], set, pos);
            let overlay = if fight_slots && !party_mode {
                match mapping["kind"].as_str() {
                    Some("fixed") => &mapping["cf"],
                    Some("combat") => &mapping["c"],
                    _ => &Value::Null,
                }
            } else {
                &Value::Null
            };
            let item = if overlay.is_object() {
                overlay
            } else {
                actions[slot].unwrap_or(&Value::Null)
            };
            let look = &state["F"][format!("{active}{}", slot + 1)];
            if !overlay.is_object() && look["e"].as_u64() == Some(0) {
                return Slot::default();
            }
            let icon = file_id(&overlay["i"])
                .or_else(|| file_id(&look["i"]))
                .or_else(|| file_id(&item["look"]["i"]))
                .or_else(|| file_id(&item["i"]));
            let spell = spell_id(item);
            let status = if overlay.is_object() {
                spell_state(state, spell)
            } else {
                rows(&state["L"][active])
                    .take(8)
                    .find(|entry| slot_number(&entry["p"]) == Some(slot))
            };
            let cooldown = docs
                .holds
                .action_cd(layer, slot, item, fight_slots)
                .filter(|_| live && item.is_object() && item["k"] != "" && usable(status));
            let checked = status.is_some_and(|s| s["chk"] == 1);
            let place = alerts
                .filter(|_| !party_mode)
                .and_then(|a| Some((a, a.place(set, pos)?)));
            let alert =
                place.and_then(|(a, p)| skill_alert(a, p.press, p.id, spell, status, cooldown));
            let alt = &mapping[if fight_slots { "hc" } else { "h" }];
            let alternate = (live && !party_mode && alt.is_object()).then(|| {
                let id = spell_id(alt);
                Alternate {
                    cooldown: docs
                        .holds
                        .hold_cd(layer, slot)
                        .filter(|_| usable(spell_state(state, id))),
                    icon: file_id(&alt["i"]),
                    label: action_name(alt),
                    alert: place.and_then(|(a, p)| {
                        skill_alert(
                            a,
                            p.hold,
                            p.hold_id,
                            id,
                            spell_state(state, id),
                            docs.holds.hold_cd(layer, slot),
                        )
                    }),
                }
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
                cooldown,
                art,
                // A combat override can replace the spell shown by the underlying
                // secure cell. Only the displayed action may advertise a tap.
                touch_cast: TouchCast::from_report(&item["c"]),
                spell,
                alert,
                charge: if live && !party_mode {
                    docs.holds.charge(layer, slot)
                } else {
                    None
                },
                alternate,
                ..Slot::default()
            }
        });
    }

    pub fn charging(&self) -> bool {
        let now = Instant::now();
        self.actions
            .iter()
            .any(|s| s.charge.and_then(|c| c.progress(now)).is_some())
    }

    pub(super) fn animating(&self, home: bool, cast_visible: bool, prefs: Preferences) -> bool {
        self.top.moving()
            || (cast_visible && self.cast_progress().is_some())
            || (home
                && (self.grow.moving()
                    || self.editor.animating()
                    || self.charging()
                    || (self.swing_visible(prefs)
                        && self
                            .swings
                            .iter()
                            .flatten()
                            .any(|swing| swing.ends > self.now))))
    }

    fn swing_visible(&self, prefs: Preferences) -> bool {
        self.combat && (self.fight || self.top.away) && !self.top.cast && prefs.swing_timer
    }

    pub(super) fn frame(&mut self, now: Instant) {
        self.now = now;
        self.top.tick(now);
        self.grow.tick(now);
        self.editor.tick(now);
    }

    pub fn tick(&mut self, now: Instant) {
        self.frame(now);
        if self.controller_live
            && let Ok(time) = glib::DateTime::now_local().and_then(|time| time.format("%-I:%M %p"))
        {
            self.clock.time = time.to_string();
        }
    }

    pub(super) fn has_party(&self) -> bool {
        self.party.is_some()
    }

    pub(super) fn scene(&self) -> Scene {
        if self.party_mode {
            Scene::Party
        } else if self.fight {
            Scene::Combat
        } else {
            Scene::Rest
        }
    }

    pub(super) fn can_hold(&self, widget: Option<Widget>) -> bool {
        !(self.combat || self.party_mode && widget == Some(Widget::Party))
    }

    fn widget<'a>(
        &self,
        content: impl Into<Element<'a, Message>>,
        widget: Widget,
        mode: Mode,
        scale: f32,
    ) -> Element<'a, Message> {
        let content = content.into();
        match mode {
            Mode::Play { .. }
                if !matches!(widget, Widget::Map | Widget::Belt) && self.can_hold(Some(widget)) =>
            {
                stack![content, hold::watch(Some(widget), scale)].into()
            }
            Mode::Play { .. } => content,
            Mode::Preview { lifted, .. } => {
                let selected = lifted == Some(widget);
                let action: Message = if selected {
                    bottom::Event::Drop
                } else {
                    bottom::Event::Lift(widget)
                }
                .into();
                let layer = button(Space::new(Fill, Fill))
                    .padding(0)
                    .width(Fill)
                    .height(Fill)
                    .on_press(action.clone())
                    .style(move |theme, status| {
                        let colors = skin::colors(theme);
                        let mut style = button::Style::default();
                        if selected || status == button::Status::Hovered {
                            style.border = Border {
                                color: colors.accent,
                                width: if selected { 4.0 } else { 1.0 },
                                radius: 8.0.into(),
                            };
                            style.background = Some(
                                Color {
                                    a: 0.12,
                                    ..colors.accent
                                }
                                .into(),
                            );
                        }
                        style
                    });
                focus::control(stack![content, opaque(layer)], action, None)
            }
        }
    }

    pub(super) fn sync_guide(&mut self, docs: &Docs, enabled: bool) {
        self.polestar = enabled.then(|| guide_objective(docs)).flatten();
        self.guide_step = docs
            .polestar
            .guide
            .as_ref()
            .filter(|g| g.have && !g.none && !g.complete)
            .and_then(|g| Some((g.shown.or(g.live)?, g.steps)));
    }

    fn guide_card(&self) -> bool {
        self.polestar.is_some()
            && self.task.is_none()
            && (self.quest.is_none() || self.automatic_focus)
    }

    fn card(&self) -> Option<&Quest> {
        if self.guide_card() {
            self.polestar.as_ref()
        } else {
            self.task.as_ref().or(self.quest.as_ref())
        }
    }

    fn quest_view(
        &self,
        docks: Docks,
        scale: f32,
        height: f32,
        mode: Mode,
    ) -> Option<Element<'_, Message>> {
        if docks.quest == QuestPlacement::Off {
            return None;
        }
        if self.card().is_none() && matches!(mode, Mode::Play { .. }) {
            return None;
        }
        let frame = self.quest_card(docks, scale, height, 1.);
        Some(self.widget(frame, Widget::Quest, mode, scale))
    }

    pub(super) fn quest_height(&self, docks: Docks, scale: f32) -> Option<f32> {
        let quest = self.card()?;
        let lines = match docks.look() {
            CardLook::Name => 0,
            CardLook::Line => usize::from(quest.next < quest.details.len()),
            CardLook::Full => quest.details.len().min(6),
        };
        let font = if docks.card_size == CardSize::Large {
            1.2
        } else {
            1.0
        };
        Some(scale * font * (51.0 + 29.0 * lines as f32))
    }

    pub(super) fn quest_card(
        &self,
        docks: Docks,
        scale: f32,
        height: f32,
        alpha: f32,
    ) -> Element<'_, Message> {
        let quest = self.card();
        let title = quest.map_or_else(|| tr("Focused quest"), |q| &q.title);
        let look = docks.look();
        let font = scale
            * if docks.card_size == CardSize::Large {
                1.2
            } else {
                1.0
            };
        let guide = self.guide_card();
        let headline = text(if guide {
            title.to_owned()
        } else {
            format!("!  {title}")
        })
        .font(skin::BOOK)
        .color(Color::from_rgb8(255, 224, 160).scale_alpha(alpha))
        .size(32.0 * font)
        .wrapping(text::Wrapping::None)
        .width(Fill);
        let mut contents =
            column![headline.line_height(iced::Pixels(34.0 * font))].spacing(3.0 * scale);
        if look != CardLook::Name
            && let Some(q) = quest
        {
            let details = if look == CardLook::Line {
                q.details
                    .get(q.next)
                    .map(std::slice::from_ref)
                    .unwrap_or_default()
            } else {
                &q.details[..]
            };
            if !details.is_empty() && height >= 80.0 * font {
                let mut body = text(details.join("\n"))
                    .style(move |theme| text::Style {
                        color: Some(skin::colors(theme).text.scale_alpha(alpha)),
                    })
                    .size(23.0 * font)
                    .font(SERIF)
                    .width(Fill);
                if look == CardLook::Line {
                    body = body.wrapping(text::Wrapping::None);
                }
                let line_height = 29.0 * font;
                let lines = ((height - 51.0 * font) / line_height).floor().max(1.0);
                let detail = container(scrollable(body.line_height(iced::Pixels(line_height))))
                    .max_height(lines * line_height);
                contents = contents.push(detail);
            }
        }
        let card = focus::button(
            flat_button(contents)
                .width(Fill)
                .padding([7.0 * scale, 16.0 * scale]),
            bottom::Event::TapQuest.into(),
        );
        let mut line = row![].align_y(Alignment::Center);
        if self.polestar.is_some() {
            let shortcut = focus::button(
                flat_button(rooms::polestar_mark(
                    "star",
                    Color::from_rgb8(244, 206, 133).scale_alpha(alpha),
                    34. * scale,
                ))
                .padding([7. * scale, 10. * scale]),
                Message::OpenPolestar,
            );
            line = line.push(tooltip(shortcut, text("Polestar"), tooltip::Position::Top));
        }
        container(stack![
            line.push(card),
            accent(move |theme| skin::colors(theme).accent.scale_alpha(alpha))
        ])
        .max_height(height)
        .clip(true)
        .width(Fill)
        .style(move |theme| {
            let mut style = framed(theme, Color::from_rgba(0.085, 0.069, 0.08, 0.92));
            style.background = style.background.map(|b| b.scale_alpha(alpha));
            style.border.color = style.border.color.scale_alpha(alpha);
            style
        })
        .into()
    }

    fn overview_goal<'a>(&self, quest: &'a Quest, scale: f32) -> Element<'a, Message> {
        let context = if self.guide_card() {
            self.guide_step
                .map(|(step, total)| format!("Polestar  ·  {} {step}/{total}", tr("Step")))
                .unwrap_or_else(|| "Polestar".into())
        } else {
            tr("Focused quest").into()
        };
        let caption = if let Some(next) = quest.details.get(quest.next) {
            format!("{context}  ·  {next}")
        } else {
            context
        };
        let highlight = move |theme: &Theme, status| {
            let colors = skin::colors(theme);
            let glow = match status {
                button::Status::Hovered => 0.22,
                button::Status::Pressed => 0.42,
                _ => 0.,
            };
            button::Style {
                text_color: colors.text,
                border: iced::border::rounded(24. * scale),
                shadow: iced::Shadow {
                    color: colors.accent.scale_alpha(glow),
                    blur_radius: 32. * scale,
                    ..Default::default()
                },
                ..Default::default()
            }
        };
        let emblem = self.polestar.as_ref().map(|_| {
            focus::button(
                button(super::navigation::guide_icon(86. * scale))
                    .style(highlight)
                    .padding(8. * scale),
                Message::OpenPolestar,
            )
        });
        let lines = |caption: String, shadow: Option<Color>| {
            column![
                text(caption)
                    .size(24. * scale)
                    .wrapping(text::Wrapping::None)
                    .width(Fill)
                    .color_maybe(shadow),
                text(&quest.title)
                    .font(skin::BOOK)
                    .size(44. * scale)
                    .wrapping(text::Wrapping::None)
                    .width(Fill)
                    .color(shadow.unwrap_or(Color::from_rgb8(255, 226, 164))),
            ]
        };
        let contents = stack![
            container(lines(caption.clone(), Some(Color::BLACK.scale_alpha(0.9))))
                .padding(iced::padding::top(2. * scale)),
            lines(caption, None),
        ];
        let body = focus::button(
            button(
                row![
                    contents,
                    text("›")
                        .size(44. * scale)
                        .font(skin::BOOK)
                        .style(skin::accent_text),
                ]
                .align_y(Alignment::Center),
            )
            .style(highlight)
            .padding([9. * scale, 14. * scale])
            .width(Fill),
            if self.guide_card() {
                Message::OpenPolestar
            } else {
                bottom::Event::TapQuest.into()
            },
        );
        container(
            row![]
                .push_maybe(emblem)
                .push(body)
                .align_y(Alignment::Center),
        )
        .padding([0., 22. * scale])
        .width(Fill)
        .center_y(OVERVIEW_GOAL_HEIGHT * scale)
        .into()
    }

    pub fn view<'a>(
        &'a self,
        map: &'a TerrainView,
        chat: &'a chat::State,
        scale: f32,
        controller: controller::Display,
        layout: Layout,
        prefs: Preferences,
        fields: &'a Value,
        buffs: Option<Element<'a, Message>>,
        start: Option<Element<'a, Message>>,
        mode: Mode,
    ) -> Element<'a, Message> {
        let (preview, touch_cast, height) = match mode {
            Mode::Play {
                touch_cast, height, ..
            } => (None, touch_cast && self.controller_live, height),
            Mode::Preview { scene, .. } => (
                Some(scene),
                false,
                1080.0 - Navigation::height(layout.xp_bar),
            ),
        };
        let (combat, fight, party_mode) = preview
            .map_or((self.combat, self.fight, self.party_mode), |scene| {
                (scene != Scene::Rest, scene != Scene::Rest, scene.party())
            });
        let mut docks = layout.docks(preview.unwrap_or_else(|| self.scene()));
        let overview = preview.is_none()
            && !self.has_party()
            && matches!(layout.belt, Belt::Off | Belt::Across | Belt::Map)
            && docks == Docks::default();
        let slide = if preview.is_some() {
            0.
        } else {
            self.top.slide()
        };
        let grow = if preview.is_some() {
            if layout.controller_grows(fight, party_mode) {
                1.
            } else {
                0.
            }
        } else if layout.combat == bottom::Combat::SameSize {
            0.
        } else {
            self.grow.eased()
        };
        let thin = layout.rest == Rest::Thin;
        let (compact, reveal) = match mode {
            Mode::Play {
                compact, reveal, ..
            } => (compact, reveal),
            Mode::Preview { .. } => (0., 1.),
        };
        let rest_height = hud::band_height(thin, compact);
        let band_height = rest_height + grow * (hud::COMBAT_HEIGHT - rest_height);
        let strip = if self.top.cast { 0. } else { 42. };
        let controller_height =
            (band_height * (1. - slide)).max(if slide > 0. { strip } else { 0. });
        let belt = if layout.belt != Belt::Off && (!combat || layout.belt_combat) {
            self.belt
                .as_ref()
                .map(|belt| belt.visible(combat, party_mode))
                .or_else(|| preview.map(|_| [None; 8]))
        } else {
            None
        };
        let available = |pane| {
            let has_belt = match layout.belt {
                Belt::Chat => pane == Pane::Chat,
                Belt::Map => pane == Pane::Map,
                _ => true,
            };
            height
                - controller_height
                - 24.0
                - if docks.bag_dock == Some(pane) {
                    bags::HEIGHT + 8.
                } else {
                    0.
                }
                - if has_belt && belt.is_some() {
                    140.0
                } else {
                    0.0
                }
        };
        let minimum = |pane| if pane == Pane::Map { 240.0 } else { 100.0 };
        let party_pane = docks.party_dock.pane();
        let row_height = layout.party_height(fight, party_mode);
        let party_height = self.party.as_ref().map_or(0.0, |members| {
            let wanted = 14.0 + (row_height + 3.0) * members.len().max(1) as f32;
            wanted
                .min(280.0)
                .min((available(party_pane) - minimum(party_pane) - 8.0).max(48.0))
        });
        let remaining = |pane| {
            available(pane)
                - if pane == party_pane && self.has_party() {
                    party_height + 8.0
                } else {
                    0.0
                }
        };
        let mut card_height = docks
            .quest_pane()
            .map_or(0.0, |pane| remaining(pane) - minimum(pane) - 8.0);
        if docks.quest != QuestPlacement::Off && card_height < 80.0 {
            docks.quest = QuestPlacement::Map;
        }
        if docks.quest == QuestPlacement::Map {
            card_height = (remaining(Pane::Map) - 172.0).max(56.0);
        }
        let mut quest = if overview {
            None
        } else {
            self.quest_view(docks, scale, card_height * scale, mode)
        };
        let map_hold =
            || (preview.is_none() && !combat).then(|| hold::watch(Some(Widget::Map), scale));
        let calendar: Element<'_, Message> = match &self.calendar {
            Some(art) => image(art.clone())
                .width(30.0 * scale)
                .height(30.0 * scale)
                .into(),
            None => room_glyph("calendar", 22.0 * scale, true).into(),
        };
        let zone_action = if preview.is_some() {
            bottom::Event::Lift(Widget::Map).into()
        } else {
            Message::Show(Page::Room(MAP))
        };
        let menus = !combat && matches!(mode, Mode::Play { menus: true, .. });
        let map_header = row![]
            .push_maybe(start)
            .push_maybe(overview.then(|| Space::with_width(Fill)))
            .push(
                stack![focus::button_with_id(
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
                    .width(if overview {
                        Length::Fixed(256. * scale)
                    } else {
                        Fill
                    })
                    .height(53.0 * scale),
                    zone_action,
                    Some("dashboard-zone"),
                )]
                .push_maybe(map_hold()),
            )
            .align_y(Alignment::Center)
            .push_maybe(menus.then(|| {
                tooltip(
                    focus::button(
                        map_button(iced::widget::center(room_glyph(
                            "character",
                            24.0 * scale,
                            true,
                        )))
                        .width(52.0 * scale)
                        .height(53.0 * scale),
                        Message::ReadMenu(Unit::Player),
                    ),
                    tr("Player menu"),
                    tooltip::Position::Top,
                )
            }))
            .push(tooltip(
                focus::button(
                    map_button(iced::widget::center(calendar))
                        .width(52.0 * scale)
                        .height(53.0 * scale),
                    Message::Show(Page::Room(CALENDAR)),
                ),
                tr("Calendar"),
                tooltip::Position::Top,
            ))
            .spacing(8.0 * scale);

        let goal = overview.then(|| self.card()).flatten();
        let overlay = overview.then(|| {
            let shade = iced::gradient::Linear::new(iced::Degrees(180.))
                .add_stop(0., Color::BLACK.scale_alpha(0.38))
                .add_stop(0.34, Color::TRANSPARENT);
            let ink = Color::from_rgb8(14, 10, 8);
            let (shade, bottom) = if goal.is_some() {
                let shade = shade
                    .add_stop(0.54, Color::TRANSPARENT)
                    .add_stop(0.65, ink.scale_alpha(0.10))
                    .add_stop(0.76, ink.scale_alpha(0.48))
                    .add_stop(0.85, ink.scale_alpha(0.76))
                    .add_stop(1., ink.scale_alpha(0.91));
                (shade, OVERVIEW_GOAL_HEIGHT * scale)
            } else {
                let shade = shade
                    .add_stop(0.75, Color::TRANSPARENT)
                    .add_stop(1., ink.scale_alpha(0.84));
                (shade, 0.)
            };
            MinimapOverlay {
                shade: shade.into(),
                bottom,
            }
        });
        let mut map = stack![Space::new(Fill, Fill)]
            .push_maybe(map_hold())
            .push(map.view(scale, overlay).map(Message::DashboardMap));
        if matches!(mode, Mode::Preview { .. }) {
            map = stack![self.widget(map, Widget::Map, mode, scale)];
        }
        let mut map_quest = if docks.quest == QuestPlacement::Map {
            quest.take()
        } else {
            None
        };
        let guide_card = if self.guide_card() {
            map_quest.take()
        } else {
            None
        };
        let map_contents: Element<'_, Message> = if overview {
            let actions = container(map_header)
                .padding([6. * scale, 25. * scale])
                .width(Fill);
            let header = surface(
                actions.into(),
                iced::Vector::new(0., -74. * scale * (1. - reveal)),
                false,
            );
            let region = map.push(column![header].push_maybe(buffs.map(opaque)).width(Fill));
            let width = ((1. - reveal) * 500.).round() as u16;
            let region = row![]
                .push_maybe((width > 0).then(|| Space::with_width(Length::FillPortion(width))))
                .push(
                    container(region)
                        .width(Length::FillPortion(1000 - width))
                        .height(Fill),
                )
                .height(Fill);
            let region = stack![Space::new(Fill, Fill)]
                .push_maybe((width > 0).then(|| {
                    image(super::navigation::SKY.clone())
                        .width(Fill)
                        .height(Fill)
                        .content_fit(iced::ContentFit::Cover)
                        .opacity(0.72_f32)
                }))
                .push(region);
            let goal = goal.map(|q| {
                let card = self.widget(self.overview_goal(q, scale), Widget::Quest, mode, scale);
                let goal = surface(
                    card,
                    iced::Vector::new(0., OVERVIEW_GOAL_HEIGHT * scale * (1. - reveal)),
                    false,
                );
                container(goal).align_bottom(Fill)
            });
            region.push_maybe(goal).into()
        } else {
            if map_quest.is_some() || buffs.is_some() {
                map = map.push(
                    column![]
                        .push_maybe(map_quest.map(opaque))
                        .push_maybe(buffs.map(opaque))
                        .spacing(4)
                        .width(Fill),
                );
            }
            column![map_header, map]
                .push_maybe(guide_card)
                .push(
                    text(&self.location)
                        .size(14.0 * scale)
                        .color(Color::from_rgb8(183, 195, 232))
                        .center()
                        .width(Fill),
                )
                .spacing(8.0 * scale)
                .into()
        };
        let mut map_panel = Some(
            container(map_contents)
                .style(move |theme| {
                    if overview {
                        container::Style::default().background(skin::colors(theme).ink)
                    } else {
                        framed(theme, Color::from_rgb8(37, 59, 121))
                    }
                })
                .padding(if overview { 0. } else { 9.0 * scale })
                .width(Fill)
                .height(Fill),
        );
        let draw_belt =
            |slots, range| self.belt_view(slots, range, scale, mode, controller.cooldown_numbers);
        let belt_at = |placement, edge| {
            belt.filter(|_| layout.belt == placement && layout.belt_edge == edge)
                .map(|slots| draw_belt(slots, 0..8))
        };
        let mut pane_view = |pane| {
            let placement = if pane == Pane::Chat {
                Belt::Chat
            } else {
                Belt::Map
            };
            let mut panel = Column::new().push_maybe(belt_at(placement, Edge::Above));
            for part in docks.column(pane, self.has_party()) {
                panel = match part {
                    Part::Body(Pane::Map) => panel.push_maybe(map_panel.take()),
                    Part::Body(Pane::Chat) => panel.push(self.widget(
                        self.chat_view(chat, scale),
                        Widget::Chat,
                        mode,
                        scale,
                    )),
                    Part::Party => panel.push_maybe(self.party.as_ref().map(|members| {
                        self.widget(
                            self.party_view(members, scale, row_height, party_height, menus),
                            Widget::Party,
                            mode,
                            scale,
                        )
                    })),
                    Part::Quest => panel.push_maybe(quest.take()),
                };
            }
            if docks.bag_dock == Some(pane) {
                let strip = self.bag_strip(&fields["bags"], scale, controller, preview.is_some());
                panel = panel.push(self.widget(strip, Widget::Bags, mode, scale));
            }
            panel
                .push_maybe(belt_at(placement, Edge::Below))
                .push_maybe(
                    belt.filter(|_| layout.belt == Belt::Split).map(|slots| {
                        draw_belt(slots, if pane == Pane::Chat { 0..4 } else { 4..8 })
                    }),
                )
                .spacing(8.0 * scale)
                .width(Fill)
                .height(Fill)
        };
        let [left, right] = docks.panes();
        let band = ControllerBand {
            dashboard: self,
            scale,
            controller,
            combat,
            grow,
            thin,
            prefs,
            touch_cast,
            slide,
            compact,
            overlay: None,
        };
        let wings = stack![band.view(controller_height * scale)].push_maybe(
            (preview.is_none() && !combat).then(|| {
                hold::watch_if(None, scale, move |p, bounds| {
                    band.slot_at(p, bounds).is_none()
                })
            }),
        );
        let mut panes = row![].spacing(8.0 * scale).height(Fill);
        if overview {
            panes = panes.push(pane_view(Pane::Map));
        } else {
            panes = panes.push(pane_view(left)).push(pane_view(right));
        }
        let mut home = column![]
            .push_maybe(belt_at(Belt::Across, Edge::Above))
            .push(panes)
            .push_maybe(belt_at(Belt::Across, Edge::Below));
        // An explicitly configured upper combat HUD slides out at the top edge.
        let home = if layout.combat == bottom::Combat::Top || preview.is_some() {
            column![wings, home]
        } else {
            home = home.push(wings);
            home
        }
        .spacing(if overview { 0. } else { 8.0 * scale })
        .padding(if overview { 0. } else { 8.0 * scale })
        .height(Fill);
        let mut layers = stack![home];
        if preview.is_none()
            && let Some(pane) = docks.bag_dock
            && let Some(item) = self.bags.tooltip()
        {
            let belt_below = belt.is_some()
                && (layout.belt == Belt::Split
                    || layout.belt_edge == Edge::Below
                        && (layout.belt == Belt::Across
                            || matches!(
                                (pane, layout.belt),
                                (Pane::Chat, Belt::Chat) | (Pane::Map, Belt::Map)
                            )));
            let bottom = bags::HEIGHT
                + 16.
                + if belt_below { 140. } else { 0. }
                + if layout.combat == bottom::Combat::Top {
                    0.
                } else {
                    controller_height + 8.
                };
            layers = layers.push(bags::tooltip(fields, item, scale, height, bottom));
        }
        layers.into()
    }

    pub(super) fn room_wings(
        &self,
        scale: f32,
        controller: controller::Display,
        rest: Rest,
        prefs: Preferences,
        compact: f32,
        touch_cast: bool,
    ) -> Element<'_, Message> {
        let thin = rest == Rest::Thin;
        ControllerBand {
            dashboard: self,
            scale,
            controller,
            combat: self.combat,
            grow: 0.,
            thin,
            prefs,
            touch_cast: touch_cast && self.controller_live,
            slide: 0.,
            compact,
            overlay: None,
        }
        .view(hud::band_height(thin, compact) * scale)
    }

    pub(super) fn combat_overlay(
        &self,
        scale: f32,
        controller: controller::Display,
        prefs: Preferences,
        progress: f32,
        started: Option<Instant>,
    ) -> Element<'_, Message> {
        canvas(ControllerBand {
            dashboard: self,
            scale,
            controller,
            combat: true,
            grow: 1.,
            thin: false,
            prefs,
            touch_cast: self.controller_live && started.is_some(),
            slide: 0.,
            compact: 0.,
            overlay: Some(hud::CombatOverlay { progress, started }),
        })
        .width(Fill)
        .height(Fill)
        .into()
    }

    fn belt_view<'a>(
        &'a self,
        slots: [Option<&'a Slot>; 8],
        range: std::ops::Range<usize>,
        scale: f32,
        mode: Mode,
        numbers: bool,
    ) -> Element<'a, Message> {
        let belt = CastBelt {
            numbers,
            dashboard: self,
            slots,
            range,
            interactive: matches!(mode, Mode::Play { .. }),
        };
        let strip = canvas(belt.clone()).width(Fill).height(132.0 * scale);
        if matches!(mode, Mode::Preview { .. }) {
            return self.widget(strip, Widget::Belt, mode, scale);
        }
        let hold = (!self.combat).then(|| {
            hold::watch_if(Some(Widget::Belt), scale, move |p, bounds| {
                belt.slot_at(p, bounds).is_none()
            })
        });
        stack![strip].push_maybe(hold).into()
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
        .or_else(|| self.tracking.detail());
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
        if self.top.cast {
            return None;
        }
        let cast = self.cast.as_ref()?;
        let left = cast.ends.checked_duration_since(self.now)?;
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

    fn party_view<'a>(
        &'a self,
        members: &'a [PartyMember],
        scale: f32,
        row_height: f32,
        max_height: f32,
        menus: bool,
    ) -> Element<'a, Message> {
        let mut contents: Column<'a, Message> = Column::new().spacing(3.0 * scale).width(Fill);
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
            let plate = container(stack![
                row![avatar, entry]
                    .align_y(Alignment::Center)
                    .spacing(10.0 * scale)
                    .padding([0.0, 11.0 * scale])
                    .height(row_height * scale)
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
            });
            contents = if menus && let Some(unit) = member.unit {
                contents.push(focus::button(
                    button(plate).padding(0).style(button::text),
                    Message::ReadMenu(unit),
                ))
            } else {
                contents.push(plate)
            };
        }
        container(scrollable(contents).height(Length::Shrink))
            .style(|theme| framed(theme, skin::PANEL))
            .padding(7.0 * scale)
            .max_height(max_height * scale)
            .width(Fill)
            .into()
    }

    pub(super) fn chat_band(
        chat: &chat::State,
        scale: f32,
        alpha: f32,
    ) -> Element<'static, Message> {
        let (label, tint, unread) = chat.band();
        focus::button(
            map_button(
                row![
                    text(if unread { "●" } else { " " })
                        .shaping(text::Shaping::Advanced)
                        .size(21. * scale)
                        .color(GOLD.scale_alpha(alpha))
                        .width(30. * scale),
                    text(label)
                        .font(SERIF)
                        .size(31. * scale)
                        .color(tint.scale_alpha(alpha))
                        .center()
                        .width(Fill)
                        .wrapping(iced::widget::text::Wrapping::None),
                    text(if chat.menu_open() { "▴" } else { "▾" })
                        .shaping(text::Shaping::Advanced)
                        .size(25. * scale)
                        .width(30. * scale)
                ]
                .align_y(Alignment::Center),
            )
            .style(move |theme, status| {
                let mut style = map_button_style(theme, status);
                style.background = style.background.map(|b| b.scale_alpha(alpha));
                style.border.color = style.border.color.scale_alpha(alpha);
                style.text_color = style.text_color.scale_alpha(alpha);
                style
            })
            .width(Fill)
            .height(53. * scale),
            Message::Room(rooms::Message::Chat(chat::Message::Menu(chat::Menu::Home))),
        )
    }

    pub(super) fn chat_lines(chat: &chat::State, scale: f32, alpha: f32) -> Element<'_, Message> {
        let mut messages = chat.lines().peekable();
        let mut lines = Column::new().height(Length::Shrink).spacing(4);
        if messages.peek().is_none() {
            lines = lines.push(text(tr("Waiting for chat")).size(17.0 * scale).style(
                move |theme| {
                    let mut style = skin::muted_text(theme);
                    style.color = style.color.map(|color| color.scale_alpha(alpha));
                    style
                },
            ));
        }
        lines = lines.extend(messages.map(|(line, tint)| {
            text(line)
                .shaping(text::Shaping::Advanced)
                .font(skin::body_font())
                .size(27.0 * scale)
                .color(tint.scale_alpha(alpha))
                .into()
        }));
        let scroll = scrollable(container(lines).padding([5, 10]).width(Fill))
            .height(Length::Shrink)
            .anchor_bottom();
        container(scroll).align_bottom(Fill).width(Fill).into()
    }

    fn chat_view<'a>(&self, chat: &'a chat::State, scale: f32) -> Element<'a, Message> {
        container(column![
            container(Self::chat_band(chat, scale, 1.))
                .padding([6.0 * scale, 9.0 * scale])
                .width(Fill),
            Self::chat_lines(chat, scale, 1.),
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
            width: 1.2,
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
    button(content).padding([1, 6]).style(map_button_style)
}

fn map_button_style(theme: &Theme, status: button::Status) -> button::Style {
    let colors = skin::colors(theme);
    let classic = skin::is_classic(theme);
    button::Style {
        text_color: colors.accent,
        background: Some(
            if classic {
                Color::from_rgba(0.07, 0.05, 0.04, 0.66)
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
            width: 1.2,
            radius: 9.0.into(),
        },
        ..button::Style::default()
    }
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
            unit: Unit::parse(&unit),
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
            unit: None,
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

fn guide_objective(docs: &Docs) -> Option<Quest> {
    let ps = &docs.polestar;
    let guide = ps.guide.as_ref().filter(|g| g.have)?;
    let detail = guide
        .shown
        .or(guide.live)
        .and_then(|step| ps.details.get(&(guide.stamp, step)));
    let goal = detail.and_then(|d| d.goals.iter().find(|g| Some(g.goal) == d.current));
    let step = ps.step.as_ref().filter(|_| !guide.none && !guide.complete);
    let action = step
        .and_then(|s| s.action.as_ref().or(s.words.as_ref()))
        .or_else(|| goal?.text.as_ref());
    let title = step
        .and_then(|s| s.quest_title.as_ref())
        .or_else(|| detail?.title.as_ref())
        .or_else(|| step?.title.as_ref())
        .or(guide.title.as_ref())
        .cloned()
        .unwrap_or_else(|| "Polestar".into());
    let next = if guide.waiting {
        Some(tr("Choose your path").into())
    } else if guide.complete {
        Some(tr("Guide complete").into())
    } else if guide.none {
        Some(tr("Choose guide").into())
    } else {
        action.cloned().or_else(|| {
            guide
                .shown
                .map(|n| format!("{} {n}/{}", tr("Step"), guide.steps))
        })
    };
    Some(Quest {
        title,
        details: next.into_iter().collect(),
        next: 0,
    })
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
    let mut details: Vec<_> = status.into_iter().map(str::to_owned).collect();
    let mut next = status.map(|_| 0);
    for obj in rows(&quest["obj"]) {
        let title = clean_text(&obj["t"]);
        let counts = obj["have"]
            .as_u64()
            .zip(obj["need"].as_u64().filter(|need| *need > 0));
        let progress = counts
            .map(|(have, need)| format!("{have}/{need}"))
            .filter(|progress| !title.contains(progress))
            .unwrap_or_default();
        let line = joined([title, progress]);
        if line.is_empty() {
            continue;
        }
        if obj["f"] != true && !counts.is_some_and(|(have, need)| have >= need) {
            next.get_or_insert(details.len());
        }
        details.push(line);
    }
    Some(Quest {
        title: if title.is_empty() {
            tr("Untitled quest").into()
        } else {
            title
        },
        details,
        next: next.unwrap_or(0),
    })
}

fn cast_belt(report: &Value) -> Option<BeltSlots> {
    report["e"].as_array()?;
    let layer = |key| {
        let mut slots = std::array::from_fn(|_| None);
        for entry in rows(&report[key]).take(32) {
            if let Some(index) = slot_number(&entry["s"]) {
                let count = entry["ct"].as_u64();
                slots[index] = Some(Slot {
                    label: action_name(entry),
                    spell: spell_id(entry),
                    item: (entry["k"] == "item")
                        .then(|| entry["id"].as_u64())
                        .flatten(),
                    icon: file_id(&entry["i"]),
                    count: count.filter(|&count| count != 1 || entry["cons"].as_u64() == Some(1)),
                    dimmed: entry["q"].as_u64() == Some(1)
                        || entry["miss"].as_u64() == Some(1)
                        || count == Some(0),
                    ..Slot::default()
                });
            }
        }
        slots
    };
    Some(BeltSlots {
        base: layer("e"),
        combat: layer("f"),
        party: layer("p"),
        show_party: report["ps"].as_u64() == Some(1),
        show_combat: report["show"] == 1,
    })
}

fn active_swing(state: &Value, key: &str, now: Instant) -> Option<Swing> {
    let swing = &state[key];
    let (start, duration, game_time) = (
        swing["s"].as_f64()?,
        swing["d"].as_f64()?,
        state["g"].as_f64()?,
    );
    let end = start + duration;
    if !(start <= game_time && game_time < end) {
        return None;
    }
    let duration = Duration::try_from_secs_f64(duration).ok()?;
    let left = Duration::try_from_secs_f64(end - game_time).ok()?;
    Some(Swing {
        ends: now.checked_add(left)?,
        duration: duration.as_secs_f32(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn guide_shortcut_and_objective_preserve_player_picks_and_professions() {
        use std::io::Write;
        let mut log = tempfile::NamedTempFile::new().unwrap();
        for (i, doc) in [
            json!({"type":"pguide","have":true,"gs":712,"s":2,"n":4}),
            json!({"type":"pstep","qt":"Watch duty","a":"Talk to the guard"}),
        ]
        .into_iter()
        .enumerate()
        {
            writeln!(log, "[N][Lua] WCB1|{}|1/1|{}", i + 1, doc).unwrap();
        }
        let mut replay = crate::world::WorldLog::new(log.path().into());
        assert!(replay.poll());
        let docs = &replay.world.docs;
        let mut home = Dashboard::new(Path::new(""), None, Rc::new(LiveIcons::new(false)), 1.);
        let mut fields =
            json!({"quests":{"focus":23,"list":[{"id":23,"title":"Delivery","watch":0}]}});
        home.update(&fields, docs, Instant::now());
        home.sync_guide(docs, true);
        assert_eq!(home.card().unwrap().details, ["Talk to the guard"]);
        fields["quests"]["pk"] = json!({"q":23});
        home.update(&fields, docs, Instant::now());
        assert_eq!(home.card().unwrap().title, "Delivery");
        home.set_task(Some(("Alchemy".into(), vec![])));
        assert_eq!(home.card().unwrap().title, "Alchemy");
        home.sync_guide(docs, false);
        assert!(home.polestar.is_none());
        home.set_task(None);
        assert_eq!(home.card().unwrap().title, "Delivery");
    }

    #[test]
    fn combat_timers_advance_between_reports_and_keep_their_deadlines_on_resend() {
        let mut dashboard = Dashboard::new(Path::new(""), None, Rc::new(LiveIcons::new(false)), 1.);
        let start = Instant::now();
        let docs = Docs::default();
        let mut fields = json!({"actionbar":{"hudS":{
            "c":true,"aa":true,"g":100,
            "cs":{"s":100,"e":102,"nm":"Heal"},"sw":{"s":100,"d":2}
        }}});
        dashboard.update(&fields, &docs, start);
        dashboard.frame(start + Duration::from_millis(500));
        assert_eq!(dashboard.cast_progress().unwrap().1, 0.25);
        assert_eq!(
            dashboard.swings[0]
                .as_ref()
                .unwrap()
                .progress(dashboard.now),
            Some(0.25)
        );

        // The repeated report took an extra quarter second to reach the companion.
        fields["actionbar"]["hudS"]["g"] = json!(100.25);
        dashboard.update(&fields, &docs, dashboard.now);
        dashboard.frame(start + Duration::from_secs(1));
        assert_eq!(dashboard.cast_progress().unwrap().1, 0.5);
        assert_eq!(
            dashboard.swings[0]
                .as_ref()
                .unwrap()
                .progress(dashboard.now),
            Some(0.5)
        );

        fields["actionbar"]["hudS"]["cs"] = json!({"s":101,"e":103,"nm":"Drain","k":"h"});
        fields["actionbar"]["hudS"]["g"] = json!(101);
        dashboard.update(&fields, &docs, dashboard.now);
        dashboard.frame(start + Duration::from_millis(1250));
        let (cast, progress) = dashboard.cast_progress().unwrap();
        assert_eq!(cast.name, "Drain");
        assert_eq!(progress, 0.875);
        fields["actionbar"]["hudS"]["cs"] = Value::Null;
        dashboard.update(&fields, &docs, dashboard.now);
        assert!(dashboard.cast_progress().is_none());
    }

    #[test]
    fn focused_card_keeps_every_objective_and_selects_the_next_unfinished_one() {
        let quests = json!({"focus":9,"list":[{"id":9,"title":"Deliver the Letter","obj":[
            {"t":"Find the messenger","f":true},
            {"t":"Letters","have":2,"need":2},
            {"t":"Collect seals 1/3","have":1,"need":3},
            {"t":"Speak to the captain"}
        ]}]});
        let card = focused_quest(&quests).unwrap();
        assert_eq!(card.details[card.next], "Collect seals 1/3");
        assert_eq!(
            card.details,
            [
                "Find the messenger",
                "Letters · 2/2",
                "Collect seals 1/3",
                "Speak to the captain"
            ]
        );
    }
}

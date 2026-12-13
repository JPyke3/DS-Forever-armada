use iced::widget::image::Handle;
use iced::widget::{
    Button, Column, Row, Scrollable, Text, button, column, container, image, progress_bar, row,
    scrollable, stack, text, tooltip,
};
use iced::{Color, ContentFit, Element, Fill, Length, Task, Theme};
use serde_json::Value;
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::LazyLock;

use crate::companion::{controller, focus, focus::button as press, icons::LiveIcons};
use crate::localization::{tr, tr_format};
use crate::skin::{self, EDGE, GOLD, MUTED, SERIF, TEXT as INK};
use crate::terrain_view::TerrainView;
use crate::world::{Docs, World};

pub(crate) mod auras;
mod bag_actions;
pub(crate) use bag_actions::follow_disenchant;
mod calendar;
pub(crate) mod chat;
mod collection_style;
pub(crate) mod collections;
mod finder;
mod inventory;
pub(crate) mod item_tip;
mod journal;
pub(crate) mod legacy;
pub(crate) mod macros;
pub(crate) mod npc;
pub(crate) mod portrait;
pub(crate) mod professions;
pub(crate) mod quests;
pub(crate) use quests::polestar_mark;
mod records;
pub(crate) use records::spells::Gesture as SpellbookGesture;
mod search;
pub(crate) mod social;
pub(crate) mod typing;

type Pane<'a> = Element<'a, Message>;

#[derive(Clone, Debug)]
pub enum Message {
    Aura(auras::Event),
    Profession(professions::Event),
    OpenTracked(String, professions::Target),
    Macro(macros::Event),
    Npc(npc::Event),
    Finder(crate::input_controls::finder::Intent),
    OpenLegacy,
    Legacy(legacy::Event),
    Collections(collections::Event),
    Social(social::Event),
    Chat(chat::Message),
    Quest(quests::Action),
    Journal(journal::Message),
    JournalPortraitsLoaded(journal::PortraitResult),
    Search(search::Event),
    BagBrowse(inventory::browse::Event),
    BagToggle(u64),
    BagItem(Option<(u64, usize)>),
    BagGrouped,
    BagCommand(crate::input_controls::bags::Intent),
    SpaceLook(crate::world::interact::Target),
    CharacterPage(usize),
    CharacterSection(usize),
    Equipment(Option<u64>),
    CapturePortrait,
    Calendar(calendar::Message),
    Record(records::Message),
    Book(records::spells::Event),
    OpenSpellWheel,
    Spell(crate::input_controls::spellbook::SpellAction),
    Map(crate::terrain_view::Message),
}

pub struct RoomState {
    pub(crate) atlas: crate::art::dungeons::Atlas,
    pub(crate) auras: auras::State,
    pub(crate) macros: macros::State,
    pub(crate) legacy: legacy::State,
    pub(crate) npc: npc::State,
    pub(crate) collections: collections::State,
    pub(crate) social: social::State,
    pub(crate) chat: chat::State,
    pub(crate) professions: professions::State,
    pub(crate) quests: quests::State,
    journal: journal::State,
    bags: inventory::BagState,
    character_page: usize,
    character_section: usize,
    equipment: Option<u64>,
    pub(crate) portrait: portrait::Portrait,
    calendar: calendar::State,
    records: records::State,
    pub(crate) book: records::spells::State,
    pub(crate) spell_status: String,
    art: RefCell<Option<Art>>,
    live_icons: Rc<LiveIcons>,
}

impl RoomState {
    pub(crate) fn new(
        live_icons: Rc<LiveIcons>,
        addons: PathBuf,
        atlas: crate::art::dungeons::Atlas,
    ) -> Self {
        Self {
            atlas,
            auras: auras::State::default(),
            macros: Default::default(),
            legacy: Default::default(),
            npc: Default::default(),
            collections: Default::default(),
            social: Default::default(),
            chat: chat::State::default(),
            professions: Default::default(),
            quests: Default::default(),
            journal: journal::State::new(addons),
            bags: Default::default(),
            character_page: 0,
            character_section: 0,
            equipment: None,
            portrait: portrait::Portrait::default(),
            calendar: Default::default(),
            records: Default::default(),
            book: Default::default(),
            spell_status: String::new(),
            art: RefCell::default(),
            live_icons,
        }
    }

    pub fn update(
        &mut self,
        message: Message,
        world: &World,
        controls: Option<&mut crate::input_controls::InputControls>,
    ) -> Task<Message> {
        match message {
            Message::Chat(_) => {}
            Message::Quest(_) => {}
            Message::Journal(message) => {
                return self.journal.update(
                    message,
                    world,
                    &self.atlas,
                    &mut self.quests,
                    controls,
                );
            }
            Message::JournalPortraitsLoaded(result) => self.journal.finish_portraits(result),
            Message::Search(_) => {}
            Message::BagBrowse(event) => {
                return self.bags.update_browse(event, world, controls.as_deref());
            }
            Message::BagToggle(bag) => {
                if !self.bags.closed.remove(&bag) {
                    self.bags.closed.insert(bag);
                    if self.bags.item.is_some_and(|(id, _)| id == bag) {
                        self.bags.item = None;
                    }
                }
            }
            Message::BagItem(item) => {
                self.bags.item = item;
                self.bags.hide_cursor = item.is_none();
            }
            Message::BagGrouped => {
                self.bags.grouped = !self.bags.grouped;
                self.bags.item = None;
            }
            Message::CharacterPage(page) => {
                self.character_page = page;
                self.equipment = None;
            }
            Message::CharacterSection(section) => self.character_section = section,
            Message::Equipment(slot) => self.equipment = slot,
            Message::Calendar(message) => self.calendar.update(message),
            Message::Book(event) => {
                if let Some(save) = self.book.update(event, &world.fields) {
                    let result = if world.in_world
                        && let Some(controls) = controls
                    {
                        let _ = controls.take_spell_save_result();
                        controls
                            .spell_action(save)
                            .map_err(|error| error.to_string())
                    } else {
                        Err("Connect to WoW with Respec to save this binding.".into())
                    };
                    if let Err(error) = result {
                        self.book.finish_save(Err(error), &world.fields);
                    }
                }
            }
            Message::Record(message) => self.records.update(message),
            Message::Profession(_)
            | Message::OpenTracked(..)
            | Message::Npc(_)
            | Message::Finder(_)
            | Message::OpenLegacy
            | Message::Macro(_)
            | Message::Legacy(_)
            | Message::Collections(_)
            | Message::Social(_)
            | Message::Aura(_)
            | Message::CapturePortrait
            | Message::BagCommand(_)
            | Message::SpaceLook(_)
            | Message::Spell(_)
            | Message::Map(_)
            | Message::OpenSpellWheel => {}
        }
        Task::none()
    }

    pub(crate) fn quest_room(&self, room: &str) -> bool {
        matches!(room, "map" | "quests") && !self.journal.is_open(room)
    }

    pub(crate) fn back_label(&self, room: &str) -> Option<&'static str> {
        if room == "npc" {
            Some("Back")
        } else if room == "legacy" {
            Some(if self.legacy.from_talents {
                "Back to Talents"
            } else {
                "Back to Home"
            })
        } else if self.journal.is_open(room) {
            Some("Back")
        } else if self.quest_room(room) && self.quests.back_action(room).is_some() {
            Some(if room == "map" && !self.quests.full_map() {
                "Close quest"
            } else {
                "Back"
            })
        } else {
            None
        }
    }

    pub(crate) fn journal_map(&self, docs: &Docs) -> Option<Value> {
        let spot = self.journal.spot(docs)?;
        let (x, y) = spot.coordinates;
        Some(match spot.world {
            Some((c, wx, wy)) => {
                serde_json::json!({"mapID":spot.map,"x":x,"y":y,"cont":c,"wx":wx,"wy":wy})
            }
            None => serde_json::json!({"mapID":spot.map,"x":x,"y":y}),
        })
    }

    pub(crate) fn step_floor(&self, docs: &Docs, next: bool) -> Option<Message> {
        self.journal.step(&self.atlas, docs, next)
    }

    pub(crate) fn atlas_run(&mut self, docs: &Docs) -> Option<u32> {
        let run = docs
            .dungeon
            .as_ref()
            .filter(|r| r.instance)
            .and_then(|r| u32::try_from(r.id?).ok());
        if self.atlas.building {
            self.atlas
                .poll(self.journal.selected_map(&self.atlas, docs).or(run));
        }
        run.filter(|id| self.atlas.dungeons.iter().any(|d| d.map == *id))
    }

    pub(crate) fn open_journal(&mut self, world: &World) -> Task<Message> {
        self.update(Message::Journal(journal::Message::Open), world, None)
    }

    pub(crate) fn close_journal(&mut self) {
        self.journal.close();
    }

    pub(crate) fn poll_journal(&mut self, room: &str, docs: &Docs) -> Task<Message> {
        if self.journal.is_open(room) {
            self.journal.poll(docs, &self.atlas)
        } else {
            Task::none()
        }
    }

    pub(crate) fn back_journal(&mut self, room: &str, world: &World) -> Option<Task<Message>> {
        self.journal
            .is_open(room)
            .then(|| self.update(Message::Journal(journal::Message::Back), world, None))
    }

    pub(crate) fn leave_room(&mut self, room: &str) {
        self.journal.close();
        self.quests.leave();
        self.bags.search.dismiss();
        if room == "spellbook" {
            self.book.leave();
        }
        if room == "bags" {
            self.bags.leave();
            return;
        }
        if room == "macros" {
            self.macros = Default::default();
        }
        if room == "chat" {
            self.chat.leave();
        } else {
            self.dismiss_detail(room);
        }
    }

    pub(crate) fn update_search(
        &mut self,
        room: &str,
        event: search::Event,
        world: &World,
        options: typing::Options,
        controls: Option<&mut crate::input_controls::InputControls>,
    ) {
        match room {
            "collections" => {
                self.collections
                    .update_search(event, &world.docs.collections, options)
            }
            "bags" => {
                if self
                    .bags
                    .search
                    .update(event, options, || inventory::item_names(&world.fields))
                {
                    self.bags.reset_selection();
                }
            }
            "professions" => self.professions.update_search(event, world, options),
            "npc" => self.npc.update_search(event, world, controls, options),
            _ => {}
        }
    }

    pub(crate) fn bag_search_mode(&mut self, fields: &Value, open: bool) {
        if open {
            self.bags.search.open(inventory::item_names(fields));
        } else {
            self.bags.search.dismiss();
        }
    }

    pub(crate) fn navigate_search(
        &mut self,
        room: &str,
        press: crate::input_controls::PadPress,
    ) -> Option<Task<Message>> {
        let search = match room {
            "collections" => self.collections.search_mut(),
            "bags" => &mut self.bags.search,
            "professions" => &mut self.professions.search,
            "npc" => &mut self.npc.search,
            _ => return None,
        };
        search.is_open().then(|| {
            search
                .navigate(press)
                .map_or_else(Task::none, |event| Task::done(Message::Search(event)))
        })
    }

    pub(crate) fn follow_bag_cursor(&mut self) {
        self.bags.reset_selection();
        self.bags.hide_cursor = false;
    }

    pub fn dismiss_detail(&mut self, room: &str) -> bool {
        match room {
            "bags" => self.bags.dismiss(),
            "professions" => self.professions.search.dismiss(),
            "character" => self.equipment.take().is_some(),
            "calendar" => self.calendar.dismiss_detail(),
            "chat" => self.chat.dismiss_board(),
            _ => false,
        }
    }

    pub(crate) fn icon(&self, root: &Path, id: u32) -> Option<Handle> {
        self.art(root).icon(Some(id))
    }

    pub(crate) fn cache_bag_icons(&self, root: &Path, fields: &Value) {
        let ids = rows(&fields["bags"]["items"], inventory::MAX_SLOTS as usize)
            .filter_map(|row| icon_id(&row["icon"]))
            .collect();
        let art = self.art(root);
        self.live_icons.inventory(ids, |id| {
            art.icon(Some(id));
        });
    }

    pub(crate) fn bag_pod<'a>(
        &'a self,
        world: &'a World,
        root: &Path,
        controls: Option<&'a crate::input_controls::InputControls>,
        typing: typing::Options,
        display: controller::Display,
    ) -> (Pane<'a>, Option<Pane<'a>>) {
        let (grid, detail) = inventory::bags(
            &world.fields,
            &self.art(root),
            &self.bags,
            controls.filter(|_| world.live_bags),
            display,
        )
        .pod();
        (with_search(grid, &self.bags.search, typing), detail)
    }

    pub(crate) fn bag_detail(&self, world: &World) -> bool {
        self.bags.has_detail(&world.fields)
    }

    pub(crate) fn aura_widget(&self, world: &World, root: &Path) -> Option<Pane<'static>> {
        auras::widget(world, &self.art(root), 4)
    }

    fn art(&self, root: &Path) -> Art {
        let mut art = self.art.borrow_mut();
        if let Some(current) = art.as_ref().filter(|art| art.0.root == root) {
            return current.clone();
        }
        let current = Art::new(root, Rc::clone(&self.live_icons));
        *art = Some(current.clone());
        current
    }
}

pub fn view<'a>(
    room: &str,
    world: &'a World,
    assets: &'a Path,
    state: &'a RoomState,
    map: &'a TerrainView,
    controller: controller::Display,
    ui_scale: f32,
    viewport: iced::Size,
    standalone: bool,
    controls: Option<&'a crate::input_controls::InputControls>,
    typing: typing::Options,
    animate: bool,
) -> Pane<'a> {
    let art = state.art(assets);
    let fields = &world.fields;
    let contents = match room.to_ascii_lowercase().as_str() {
        "map" | "quests" if state.journal.is_open(room) => {
            journal::view(room, world, &art, state, map, controls)
        }
        "map" => state.quests.map_view(
            world,
            &art,
            map,
            controller.command_badge(controller::Face::A),
        ),
        "buffs" => auras::view(world, &art, &state.auras, viewport, controls, controller),
        "npc" => npc::view(world, &state.npc, controls, &art, typing),
        "character" => inventory::character(fields, &art, state),
        "bags" => inventory::browse::page(
            fields,
            &art,
            &state.bags,
            controls.filter(|_| world.live_bags),
            controller,
            animate,
        ),
        "quests" => column![]
            .push_maybe(state.professions.tracker.list())
            .push(state.quests.view(world, &art, controller, map, standalone))
            .spacing(5)
            .into(),
        "professions" => state
            .professions
            .view(world, &art, controls, typing, controller),
        "social" => state
            .social
            .view(&fields["social"], &art, controls, animate, controller),
        "collections" => {
            collections::view(&world.docs.collections, &state.collections, &art, controls)
        }
        "macros" => macros::view(&fields["macros"], &state.macros, &art, controls, controller),
        "legacy" => legacy::view(&world.docs.legacy, &state.legacy, &art, controls),
        "talents" => column![
            legacy::entrance(&world.docs.legacy),
            records::view(room, fields, &art, &state.records, controls)
        ]
        .spacing(5)
        .into(),
        "calendar" => calendar::view(&fields["calendar"], &art, &state.calendar, ui_scale),
        "chat" => state.chat.view(
            viewport.width,
            ui_scale,
            controls,
            typing,
            chat::Layout::Room,
        ),
        "spellbook" | "spells" => {
            state
                .book
                .view(fields, &art, controller, &state.spell_status, animate)
        }
        "controller" => records::controller(world, &art, state, controller, controls),
        name => records::view(name, fields, &art, &state.records, controls),
    };
    let search = match room {
        "bags" => Some(&state.bags.search),
        "collections" => Some(state.collections.search()),
        _ => None,
    };
    let contents = if let Some(search) = search {
        with_search(contents, search, typing)
    } else {
        contents
    };
    let flush = room == "quests" && state.quests.active_tab() == quests::Tab::Polestar;
    container(contents)
        .padding([0, if flush { 0 } else { 4 }])
        .width(Fill)
        .height(Fill)
        .into()
}

fn with_search<'a>(
    contents: Pane<'a>,
    search: &'a search::Search,
    typing: typing::Options,
) -> Pane<'a> {
    column![contents]
        .push_maybe(search.keyboard(typing))
        .height(Fill)
        .spacing(4)
        .into()
}

pub(crate) const ITEM_QUALITY: [&str; 9] = [
    "#9d9d9d", "#ffffff", "#1eff00", "#0070dd", "#a335ee", "#ff8000", "#e6cc80", "#00ccff",
    "#00ccff",
];

static MARKUP: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"\|c[0-9a-fA-F]{8}|\|cn[A-Z0-9_]+:|\|r|\|[TA][^|]*\|[ta]|\|H[^|]*\|h([^|]*)\|h",
    )
    .expect("valid WoW markup pattern")
});

fn clean(value: &Value, limit: usize, code: bool) -> String {
    let bounded: String = value
        .as_str()
        .unwrap_or("")
        .chars()
        .take(limit)
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    if code {
        bounded
    } else {
        MARKUP.replace_all(&bounded, "$1").trim().to_owned()
    }
}

pub(crate) fn word(value: &Value) -> String {
    clean(value, 256, false)
}

pub(crate) fn number(value: &Value, min: u64, max: u64) -> Option<u64> {
    value.as_u64().filter(|n| (min..=max).contains(n))
}

pub(crate) fn count(value: &Value) -> Option<u64> {
    number(value, 0, 9_999_999_999_999_999)
}

pub(crate) fn icon_id(value: &Value) -> Option<u32> {
    number(value, 1, u32::MAX as u64).map(|id| id as u32)
}

fn flag(value: &Value) -> bool {
    value.as_bool() == Some(true)
}

fn list(value: &Value, limit: usize) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten().take(limit)
}

pub(crate) fn rows(value: &Value, limit: usize) -> impl Iterator<Item = &Value> {
    list(value, limit).filter(|row| row.is_object())
}

pub(crate) fn assignment_name(doc: &Value) -> String {
    or(word(&doc["n"]), || {
        or(word(&doc["key"]), || {
            icon_id(&doc["id"])
                .map(|id| tr_format("Game ID {id}", &[("id", &id)]))
                .unwrap_or_default()
        })
    })
}

pub(crate) fn or(value: String, fallback: impl FnOnce() -> String) -> String {
    if value.is_empty() { fallback() } else { value }
}

fn joined<const N: usize>(values: [String; N]) -> String {
    values
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn stat(caption: &'static str, value: &Value) -> String {
    count(value)
        .map(|n| format!("{} {n}", tr(caption)))
        .unwrap_or_default()
}

pub(crate) fn coin_text(copper: u64) -> String {
    [
        (copper / 10_000, "g"),
        (copper / 100 % 100, "s"),
        (copper % 100, "c"),
    ]
    .into_iter()
    .filter(|(amount, _)| *amount > 0)
    .map(|(amount, unit)| format!("{amount}{unit}"))
    .collect::<Vec<_>>()
    .join(" ")
}

fn ratio(current: &Value, max: &Value) -> Option<f64> {
    let max = max.as_f64().filter(|max| *max > 0.)?;
    Some((current.as_f64()? / max).clamp(0., 1.))
}

const PAPER_INK: Color = Color::from_rgb(0.20, 0.11, 0.05);

pub(crate) fn color(hex: &str) -> Color {
    let rgb = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0xeee5cf);
    Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

fn heading<'a>(title: impl Into<String>) -> Text<'a> {
    skin::heading(title.into(), 26).shaping(text::Shaping::Advanced)
}

fn note<'a>(value: impl Into<String>) -> Text<'a> {
    text(value.into()).size(15).style(skin::muted_text)
}

fn add_text<'a>(pane: &mut Column<'a, Message>, value: impl Into<String>, tint: Color) {
    let value = value.into();
    if !value.is_empty() {
        *pane = std::mem::replace(pane, column![]).push(text(value).color(tint));
    }
}

fn panel<'a>(content: impl Into<Pane<'a>>) -> container::Container<'a, Message> {
    container(content)
        .padding(10)
        .width(Fill)
        .style(skin::panel)
}

#[derive(Clone, Copy)]
enum Surface {
    Stone,
    List,
    Detail,
    Paper,
    BookLeft,
    BookRight,
}

impl Surface {
    fn style(self, theme: &Theme) -> container::Style {
        if matches!(self, Self::Stone | Self::List | Self::Detail) && !skin::is_classic(theme) {
            return skin::panel(theme);
        }
        let stops: &[(f32, &str)] = match self {
            Self::Stone => &[(0.0, "#302b25"), (1.0, "#211e1b")],
            Self::List => &[(0.0, "#302418"), (1.0, "#100c08")],
            Self::Detail => &[(0.0, "#412b1d"), (1.0, "#100c08")],
            Self::Paper => &[(0.0, "#efce97"), (1.0, "#cb9f66")],
            Self::BookLeft => &[
                (0.0, "#b58654"),
                (0.13, "#efce97"),
                (0.88, "#efcb92"),
                (1.0, "#a57243"),
            ],
            Self::BookRight => &[
                (0.0, "#8a5a32"),
                (0.17, "#efcb92"),
                (0.88, "#efce97"),
                (1.0, "#bc8a55"),
            ],
        };
        let angle = if matches!(self, Self::BookLeft | Self::BookRight) {
            std::f32::consts::FRAC_PI_2
        } else {
            std::f32::consts::PI
        };
        let mut style = skin::panel(theme);
        style.background = Some(
            iced::gradient::Linear::new(iced::Radians(angle))
                .add_stops(
                    stops
                        .iter()
                        .map(|&(offset, tint)| iced::gradient::ColorStop {
                            offset,
                            color: color(tint),
                        }),
                )
                .into(),
        );
        style.text_color = Some(self.text_color(theme));
        style
    }

    fn text_color(self, theme: &Theme) -> Color {
        match self {
            Self::Paper | Self::BookLeft | Self::BookRight => PAPER_INK,
            _ => skin::colors(theme).text,
        }
    }
}

fn surface<'a>(
    content: impl Into<Pane<'a>>,
    material: Surface,
) -> container::Container<'a, Message> {
    surface_art(content, material, None)
}

fn surface_art<'a>(
    content: impl Into<Pane<'a>>,
    material: Surface,
    artwork: Option<Handle>,
) -> container::Container<'a, Message> {
    static GRAIN: LazyLock<Handle> =
        LazyLock::new(|| Handle::from_bytes(include_bytes!("../art/room_grain.png").as_slice()));

    let (handle, opacity): (_, f32) = match artwork {
        Some(handle) => (handle, 1.0),
        None => (
            GRAIN.clone(),
            if matches!(material, Surface::Stone) {
                0.14
            } else {
                0.06
            },
        ),
    };
    let background = image(handle)
        .content_fit(ContentFit::Fill)
        .width(Fill)
        .height(Fill)
        .opacity(opacity);
    container(stack![
        container(background)
            .width(Fill)
            .height(Fill)
            .style(move |theme| material.style(theme)),
        container(content)
            .width(Fill)
            .height(Fill)
            .padding(10)
            .style(move |theme| container::Style::default().color(material.text_color(theme))),
    ])
    .width(Fill)
    .height(Fill)
    .clip(true)
}

fn pane_scroll<'a>(content: impl Into<Pane<'a>>) -> Scrollable<'a, Message> {
    scrollable(container(content).width(Fill).padding(iced::Padding {
        right: 12.,
        ..iced::Padding::ZERO
    }))
    .width(Fill)
    .height(Fill)
}

fn action<'a>(content: impl Into<Pane<'a>>, selected: bool) -> Button<'a, Message> {
    let kind = if selected {
        skin::Button::Selected
    } else {
        skin::Button::Bronze
    };
    button(content)
        .padding([6, 10])
        .style(move |theme, status| skin::button_style(theme, kind, status))
}

fn cursor_action<'a>(content: impl Into<Pane<'a>>, focused: bool) -> Button<'a, Message> {
    focus::highlight(action(content, false), focused)
}

fn hint<'a>(content: impl Into<Pane<'a>>, description: impl Into<String>) -> Pane<'a> {
    tooltip(
        content,
        container(note(description)).padding(6).style(skin::panel),
        tooltip::Position::Top,
    )
    .gap(3)
    .into()
}

fn tabs<'a>(controls: impl IntoIterator<Item = Pane<'a>>) -> Pane<'a> {
    row(controls).spacing(5).width(Fill).wrap().into()
}

fn tab<'a>(caption: impl Into<String>, selected: bool, message: Message) -> Pane<'a> {
    press(
        action(text(caption.into()).font(SERIF).size(16), selected),
        message,
    )
}

fn image_at<'a>(handle: Handle, size: u16) -> image::Image<Handle> {
    image(handle).width(size).height(size)
}

#[derive(Clone)]
struct Art(Rc<ArtSource>);

struct ArtSource {
    root: PathBuf,
    pack: Option<PathBuf>,
    icon_pack: OnceCell<Option<RefCell<IconPack>>>,
    icons: RefCell<HashMap<u32, Option<Handle>>>,
    live_icons: Rc<LiveIcons>,
}

impl Art {
    fn new(root: &Path, live_icons: Rc<LiveIcons>) -> Self {
        Self(Rc::new(ArtSource {
            root: root.to_owned(),
            pack: std::env::var_os("DSF_ART_DIR").map(PathBuf::from),
            icon_pack: OnceCell::new(),
            icons: RefCell::new(HashMap::new()),
            live_icons,
        }))
    }

    fn path(&self, relative: &str) -> Option<PathBuf> {
        self.0
            .pack
            .iter()
            .chain([&self.0.root, &self.0.root.join("art")])
            .map(|root| root.join(relative))
            .find(|path| path.is_file())
    }

    fn texture(&self, relative: &str) -> Option<Handle> {
        self.path(relative).map(Handle::from_path)
    }

    fn kit(&self, name: &str) -> Option<Handle> {
        self.texture(&format!("ui/kit/{name}.png"))
    }

    fn bag_icon(&self, id: Option<u32>, rim: Color) -> Option<Handle> {
        Some(self.0.live_icons.bag_icon(id?, self.icon(id)?, rim))
    }

    fn icon(&self, id: Option<u32>) -> Option<Handle> {
        let id = id?;
        if let Some(icon) = self.0.icons.borrow().get(&id) {
            return icon.clone().or_else(|| self.0.live_icons.get(id));
        }
        let icon = self.kit(&format!("fid_{id}")).or_else(|| {
            self.0
                .icon_pack
                .get_or_init(|| IconPack::open(self.path("icons.pak")?).map(RefCell::new))
                .as_ref()?
                .borrow_mut()
                .icon(id)
        });
        let mut icons = self.0.icons.borrow_mut();
        if icons.len() >= 2048 {
            icons.retain(|&id, _| self.0.live_icons.in_inventory(id));
        }
        icons.insert(id, icon.clone());
        icon.or_else(|| self.0.live_icons.get(id))
    }
}

struct IconPack {
    file: File,
    base: u64,
    ids: Vec<u32>,
    offsets: Vec<u32>,
}

impl IconPack {
    fn open(path: PathBuf) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let mut header = [0; 12];
        file.read_exact(&mut header).ok()?;
        if &header[..4] != b"WCI1" {
            return None;
        }
        let size = u32::from_le_bytes(header[4..8].try_into().ok()?) as usize;
        let base = u32::from_le_bytes(header[8..12].try_into().ok()?) as u64;
        if !(1..=200_000).contains(&size) || base < (16 + 8 * size) as u64 {
            return None;
        }
        let mut index = vec![0; 8 * size + 4];
        file.read_exact(&mut index).ok()?;
        let mut words = index
            .chunks_exact(4)
            .map(|word| u32::from_le_bytes(word.try_into().unwrap()));
        let ids = words.by_ref().take(size).collect();
        let offsets = words.collect();
        Some(Self {
            file,
            base,
            ids,
            offsets,
        })
    }

    fn icon(&mut self, id: u32) -> Option<Handle> {
        let index = self.ids.binary_search(&id).ok()?;
        let start = self.offsets[index];
        let size = self.offsets[index + 1].checked_sub(start)?;
        if !(1..=65_536).contains(&size) {
            return None;
        }
        self.file
            .seek(SeekFrom::Start(self.base + u64::from(start)))
            .ok()?;
        let mut bytes = vec![0; size as usize];
        self.file.read_exact(&mut bytes).ok()?;
        Some(Handle::from_bytes(bytes))
    }
}

#[derive(Default)]
struct Entry {
    title: String,
    subtitle: String,
    details: Vec<String>,
    icon: Option<u32>,
    highlighted: bool,
    position: Option<(i32, i32)>,
    hold: Option<Box<Entry>>,
    spell: Option<crate::input_controls::spellbook::Spell>,
}

impl Entry {
    fn named(title: String) -> Self {
        Self {
            title,
            ..Self::default()
        }
    }
}

fn entry_face<'a>(entry: &Entry, art: &Art, size: u16) -> Row<'a, Message> {
    let mut content = row![].spacing(8).align_y(iced::Alignment::Center);
    if let Some(icon) = art.icon(entry.icon) {
        content = content.push(image_at(icon, size));
    }
    let mut words = column![text(entry.title.clone()).font(SERIF).size(18)].spacing(3);
    if !entry.subtitle.is_empty() {
        words = words.push(text(entry.subtitle.clone()).size(14));
    }
    content.push(words)
}

fn entry_detail<'a>(entry: &Entry, art: &Art) -> Column<'a, Message> {
    let mut detail = column![entry_face(entry, art, 42)].spacing(7);
    for line in entry.details.iter().filter(|text| !text.is_empty()) {
        detail = detail.push(text(line.clone()));
    }
    detail
}

const QUEST_GREY: &str = "#a5a29b";

fn quest_color(quest: &Value, doc: &Value) -> &'static str {
    if flag(&quest["trivial"]) || flag(&quest["tv"]) {
        return QUEST_GREY;
    }
    let level = |value: &Value| number(value, 1, 10_000).map(|n| n as i64);
    let (Some(quest), Some(player)) = (level(&quest["lv"]), level(&doc["plv"])) else {
        return "#f3cf83";
    };
    let range = count(&doc["trivRange"])
        .or_else(|| count(&doc["qtr"]))
        .unwrap_or(5);
    match quest - player {
        5.. => "#ff6d62",
        3..=4 => "#ff9859",
        -2..=2 => "#ffdc6a",
        diff if diff >= -(range as i64) => "#8bd278",
        _ => QUEST_GREY,
    }
}

fn point(value: &Value) -> Option<(f64, f64)> {
    let coordinate = |c: &Value| c.as_f64().filter(|n| (0. ..=1.).contains(n));
    Some((coordinate(&value["x"])?, coordinate(&value["y"])?))
}

fn location(place: &Value) -> String {
    if place["ok"].as_bool() == Some(false) {
        return String::new();
    }
    let zone = word(&place["zone"]);
    let mut subzone = word(&place["subzone"]);
    if subzone == zone {
        subzone.clear();
    }
    let coordinates = point(place)
        .map(|(x, y)| format!("{:.1}%, {:.1}%", x * 100., y * 100.))
        .unwrap_or_default();
    joined([zone, subzone, coordinates])
}

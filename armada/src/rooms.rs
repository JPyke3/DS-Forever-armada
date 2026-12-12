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

use crate::companion::{controller, focus::button as press, icons::LiveIcons};
use crate::localization::{tr, tr_format};
use crate::skin::{self, EDGE, GOLD, MUTED, SERIF, TEXT as INK};
use crate::terrain_view::TerrainView;
use crate::world::{Docs, World};

pub(crate) mod auras;
mod bag_actions;
mod calendar;
pub(crate) mod chat;
mod inventory;
mod journal;
pub(crate) mod portrait;
mod records;

type Pane<'a> = Element<'a, Message>;

#[derive(Clone, Debug)]
pub enum Message {
    Aura(auras::Event),
    Chat(chat::Message),
    Quest(QuestKey),
    Journal(journal::Message),
    JournalPortraitsLoaded(journal::PortraitResult),
    BagQuery(String),
    BagToggle(u64),
    BagItem(Option<(u64, usize)>),
    BagGrouped,
    BagCommand(crate::input_controls::bags::Intent),
    CharacterPage(usize),
    CharacterSection(usize),
    Equipment(Option<u64>),
    CapturePortrait,
    Calendar(calendar::Message),
    Record(records::Message),
    OpenSpellWheel,
    Spell(crate::input_controls::spellbook::SpellAction),
    Map(crate::terrain_view::Message),
}

pub struct RoomState {
    pub(crate) auras: auras::State,
    pub(crate) chat: chat::State,
    quest: Option<QuestKey>,
    journal: journal::State,
    bags: inventory::BagState,
    character_page: usize,
    character_section: usize,
    equipment: Option<u64>,
    pub(crate) portrait: portrait::Portrait,
    calendar: calendar::State,
    records: records::State,
    pub(crate) spell_status: String,
    art: RefCell<Option<Art>>,
    live_icons: Rc<LiveIcons>,
}

impl RoomState {
    pub(crate) fn new(live_icons: Rc<LiveIcons>, addons: PathBuf) -> Self {
        Self {
            auras: auras::State::default(),
            chat: chat::State::default(),
            quest: None,
            journal: journal::State::new(addons),
            bags: Default::default(),
            character_page: 0,
            character_section: 0,
            equipment: None,
            portrait: portrait::Portrait::default(),
            calendar: Default::default(),
            records: Default::default(),
            spell_status: String::new(),
            art: RefCell::default(),
            live_icons,
        }
    }

    pub fn update(&mut self, message: Message, docs: &Docs) -> Task<Message> {
        match message {
            Message::Chat(message) => return self.chat.update(message),
            Message::Quest(quest) => self.quest = Some(quest),
            Message::Journal(message) => return self.journal.update(message, docs),
            Message::JournalPortraitsLoaded(result) => self.journal.finish_portraits(result),
            Message::BagQuery(query) => {
                self.bags.query = query;
                self.bags.item = None;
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
            Message::Record(message) => self.records.update(message),
            Message::Aura(_)
            | Message::CapturePortrait
            | Message::BagCommand(_)
            | Message::Spell(_)
            | Message::Map(_)
            | Message::OpenSpellWheel => {}
        }
        Task::none()
    }

    pub(crate) fn poll_journal(&mut self, room: &str, docs: &Docs) -> Task<Message> {
        if self.journal.is_open(room) {
            self.journal.poll(docs)
        } else {
            Task::none()
        }
    }

    pub(crate) fn back_journal(&mut self, room: &str, docs: &Docs) -> Option<Task<Message>> {
        self.journal
            .is_open(room)
            .then(|| self.journal.update(journal::Message::Back, docs))
    }

    pub(crate) fn leave_room(&mut self, room: &str) {
        self.journal.close();
        self.dismiss_detail(room);
    }

    pub(crate) fn follow_bag_cursor(&mut self) {
        self.bags.item = None;
        self.bags.hide_cursor = false;
    }

    pub fn dismiss_detail(&mut self, room: &str) -> bool {
        match room {
            "bags" => self.bags.item.take().is_some(),
            "character" => self.equipment.take().is_some(),
            "calendar" => self.calendar.dismiss_detail(),
            "chat" => self.chat.dismiss_board(),
            _ => false,
        }
    }

    pub(crate) fn icon(&self, root: &Path, id: u32) -> Option<Handle> {
        self.art(root).icon(Some(id))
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
    controls: Option<&'a crate::input_controls::InputControls>,
) -> Pane<'a> {
    let art = state.art(assets);
    let fields = &world.fields;
    let contents = match room.to_ascii_lowercase().as_str() {
        "map" | "quests" if state.journal.is_open(room) => {
            journal::view(room, &world.docs, &art, &state.journal)
        }
        "map" => map_room(&fields["map"], map, auras::widget(world, &art, 6)),
        "buffs" => auras::view(
            world,
            &art,
            &state.auras,
            viewport,
            controls,
            controller.glyphs,
        ),
        "character" => inventory::character(fields, &art, state),
        "bags" => inventory::bags(
            fields,
            &art,
            &state.bags,
            controls.filter(|_| world.live_bags),
        ),
        "quests" => quests(&fields["quests"], &art, state.quest.as_ref()),
        "calendar" => calendar::view(&fields["calendar"], &art, &state.calendar, ui_scale),
        "chat" => state.chat.view(&fields["chat"], ui_scale),
        "controller" => records::controller(world, &art, state, controller, controls),
        name => records::view(name, fields, &art, &state.records, &state.spell_status),
    };
    container(contents)
        .padding([0, 4])
        .width(Fill)
        .height(Fill)
        .into()
}

const ITEM_QUALITY: [&str; 9] = [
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

fn coin_text(copper: u64) -> String {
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

fn color(hex: &str) -> Color {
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
            icons.clear();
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

fn entry_detail<'a>(entry: &Entry, art: &Art, code: bool) -> Column<'a, Message> {
    let mut detail = column![entry_face(entry, art, 42)].spacing(7);
    for line in entry.details.iter().filter(|text| !text.is_empty()) {
        let text = text(line.clone());
        detail = detail.push(if code {
            text.font(iced::Font::MONOSPACE)
        } else {
            text
        });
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestKey {
    id: Option<u64>,
    title: String,
}

struct Quest<'a> {
    key: QuestKey,
    source: &'a Value,
    zone: String,
    status: &'static str,
    tag: &'static str,
    objectives: Vec<Objective>,
}

impl Quest<'_> {
    fn title(&self) -> &str {
        if self.key.title.is_empty() {
            tr("Untitled quest")
        } else {
            &self.key.title
        }
    }
}

struct Objective {
    line: String,
    have: u64,
    need: u64,
    done: bool,
}

fn quests<'a>(doc: &Value, art: &Art, selected: Option<&QuestKey>) -> Pane<'a> {
    let focus_id = count(&doc["focus"]).filter(|id| *id > 0);
    let sources: Vec<_> = rows(&doc["list"], 100).collect();
    let focused = focus_id
        .and_then(|id| {
            sources
                .iter()
                .position(|quest| count(&quest["id"]) == Some(id))
        })
        .or_else(|| sources.iter().position(|quest| flag(&quest["focus"])));
    let quests: Vec<_> = sources
        .into_iter()
        .enumerate()
        .map(|(index, quest)| {
            let id = count(&quest["id"]).filter(|id| *id > 0);
            let status = if flag(&quest["failed"]) {
                "Failed"
            } else if flag(&quest["ready"]) || flag(&quest["done"]) {
                "Ready to turn in"
            } else {
                ""
            };
            let tag = if focused == Some(index) {
                tr("Focused")
            } else if count(&quest["watch"]).is_some() {
                tr("Tracked")
            } else {
                ""
            };
            let objectives = rows(&quest["obj"], 32)
                .map(|obj| {
                    let have = count(&obj["have"]);
                    let need = count(&obj["need"]).unwrap_or(0);
                    let title = word(&obj["t"]);
                    let progress = have.filter(|_| need > 0).map(|n| format!("{n}/{need}"));
                    let line = match progress {
                        Some(progress) if !title.contains(&progress) => joined([title, progress]),
                        _ => title,
                    };
                    Objective {
                        line: or(line, || tr("Objective").into()),
                        have: have.unwrap_or(0),
                        need,
                        done: flag(&obj["f"]),
                    }
                })
                .collect();
            Quest {
                key: QuestKey {
                    id,
                    title: word(&quest["title"]),
                },
                source: quest,
                zone: word(&quest["zone"]),
                status,
                tag,
                objectives,
            }
        })
        .collect();
    let total = count(&doc["maxQ"])
        .filter(|n| *n > 0)
        .map(|total| format!("{} / {total}", quests.len()));
    let page = column![
        row![heading(tr("Quests")).size(22)]
            .push_maybe(total.map(note))
            .push(iced::widget::horizontal_space())
            .push(journal::door("Dungeon Journal"))
            .spacing(9)
            .align_y(iced::Alignment::Center),
    ]
    .spacing(5)
    .height(Fill);
    let selected_index = selected
        .and_then(|key| {
            quests.iter().position(|quest| match key.id {
                Some(id) => quest.key.id == Some(id),
                None => quest.key == *key,
            })
        })
        .or(focused)
        .unwrap_or(0);
    let Some(selected) = quests.get(selected_index) else {
        return page
            .push(surface(
                note(if doc["list"].is_array() {
                    tr("Your quest log is empty.")
                } else {
                    tr("Waiting for quests")
                }),
                Surface::List,
            ))
            .into();
    };

    let mut list = column![].spacing(5);
    let mut previous_zone = "";
    for (index, quest) in quests.iter().enumerate() {
        if !quest.zone.is_empty() && quest.zone != previous_zone {
            list = list.push(note(quest.zone.clone()));
        }
        previous_zone = &quest.zone;
        let mut face = column![
            heading(quest.title())
                .size(21)
                .color(color(quest_color(quest.source, doc)))
        ]
        .spacing(4)
        .width(Fill);
        let pending: Vec<_> = quest.objectives.iter().filter(|obj| !obj.done).collect();
        let summary = if !quest.status.is_empty() {
            tr(quest.status).into()
        } else {
            match pending.as_slice() {
                [] => word(&quest.source["wp"]),
                [one] => one.line.clone(),
                [one, rest @ ..] => tr_format(
                    "{objective}  +{count} more",
                    &[("objective", &one.line), ("count", &rest.len())],
                ),
            }
        };
        add_text(&mut face, joined([summary, quest.tag.into()]), MUTED);
        if !quest.objectives.is_empty() {
            let have: u64 = quest
                .objectives
                .iter()
                .map(|obj| {
                    if obj.need > 0 {
                        obj.have.min(obj.need)
                    } else {
                        u64::from(obj.done)
                    }
                })
                .sum();
            let need: u64 = quest.objectives.iter().map(|obj| obj.need.max(1)).sum();
            face = face.push(
                progress_bar(0.0..=1.0, (have as f64 / need as f64) as f32)
                    .height(4)
                    .style(|_| progress_bar::Style {
                        background: skin::INK.into(),
                        bar: GOLD.into(),
                        border: iced::Border::default(),
                    }),
            );
        }
        list = list.push(press(
            action(
                row![heading("!").size(24), face]
                    .spacing(10)
                    .align_y(iced::Alignment::Center),
                index == selected_index,
            )
            .width(Fill),
            Message::Quest(quest.key.clone()),
        ));
    }
    let detail = quest_detail(selected, doc, art);
    page.push(
        row![
            surface_art(pane_scroll(list), Surface::List, art.kit("pane_left"))
                .width(Length::FillPortion(7)),
            surface_art(pane_scroll(detail), Surface::Detail, art.kit("pane_right"))
                .width(Length::FillPortion(5))
        ]
        .spacing(8)
        .height(Fill),
    )
    .into()
}

fn quest_detail<'a>(quest: &Quest<'_>, doc: &Value, art: &Art) -> Column<'a, Message> {
    let mut detail =
        column![heading(quest.title()).color(color(quest_color(quest.source, doc)))].spacing(9);
    add_text(
        &mut detail,
        joined([
            count(&quest.source["lv"])
                .filter(|n| *n > 0)
                .map(|n| tr_format("Level {level}", &[("level", &n)]))
                .unwrap_or_default(),
            quest.zone.clone(),
            quest.tag.into(),
        ]),
        MUTED,
    );
    add_text(
        &mut detail,
        tr(quest.status),
        if flag(&quest.source["failed"]) {
            color("#ff8273")
        } else {
            color("#8bd278")
        },
    );
    let waypoint = word(&quest.source["wp"]);
    if !waypoint.is_empty() {
        detail =
            detail.push(text(tr_format("Next: {waypoint}", &[("waypoint", &waypoint)])).color(INK));
    }
    if !quest.objectives.is_empty() {
        detail = detail.push(heading(tr("Objectives")).size(16));
        for objective in &quest.objectives {
            let (mark, tint) = if objective.done {
                ("✓", color("#8bd278"))
            } else {
                ("•", INK)
            };
            detail = detail.push(text(format!("{mark} {}", objective.line)).color(tint));
        }
    }
    if let Some(rewards) = quest_rewards(&quest.source["rw"], art) {
        detail = detail.push(panel(rewards).style(|theme| Surface::Paper.style(theme)));
    }
    let description = clean(&quest.source["desc"], 4000, false);
    if !description.is_empty() {
        detail = detail.push(panel(
            column![
                heading(tr("Description")).size(16),
                text(description).color(INK)
            ]
            .spacing(6),
        ));
    }
    detail
}

fn quest_rewards<'a>(rewards: &Value, art: &Art) -> Option<Column<'a, Message>> {
    let mut paper = column![heading(tr("Rewards")).size(21).color(PAPER_INK)].spacing(6);
    let mut has_rewards = false;
    for (key, name, limit) in [
        ("ch", tr("Choose one"), 10),
        (
            "it",
            if rewards["ch"]
                .as_array()
                .is_some_and(|choices| !choices.is_empty())
            {
                tr("You will also receive")
            } else {
                tr("You will receive")
            },
            10,
        ),
        ("sp", tr("You will learn"), 4),
    ] {
        let mut header = false;
        for reward in rows(&rewards[key], limit) {
            let mut title = word(&reward["n"]);
            if title.is_empty() {
                if key == "sp" || icon_id(&reward["id"]).is_none() {
                    continue;
                }
                title = "…".into();
            }
            if !header {
                paper = paper.push(note(name).color(PAPER_INK));
                header = true;
                has_rewards = true;
            }
            let tint = if reward["u"].as_bool() == Some(false) {
                title.push_str(tr(" · Unusable"));
                color("#ff8273")
            } else {
                let colors = [
                    "#aaa59f", "#fff4dc", "#86e25e", "#81bbff", "#d096fa", "#ffb653", "#ead4aa",
                    "#9fe1f1",
                ];
                color(colors[number(&reward["q"], 0, 7).unwrap_or(1) as usize])
            };
            let mut reward_row = row![].spacing(7).align_y(iced::Alignment::Center);
            if let Some(icon) = art.icon(icon_id(&reward["ic"])) {
                reward_row = reward_row.push(image_at(icon, 32));
            }
            reward_row = reward_row.push(text(title).color(tint));
            if let Some(quantity) = count(&reward["c"]).filter(|n| *n > 1) {
                reward_row = reward_row.push(note(format!("×{quantity}")));
            }
            paper = paper.push(panel(reward_row).padding([5, 8]));
        }
    }
    let amount = |key, name| {
        count(&rewards[key])
            .filter(|n| *n > 0)
            .map(|n| format!("{name} {n}"))
            .unwrap_or_default()
    };
    let summary = joined([
        amount("xp", tr("Experience")),
        coin_text(count(&rewards["m"]).unwrap_or(0)),
        amount("hon", tr("Honor")),
    ]);
    has_rewards |= !summary.is_empty();
    add_text(&mut paper, summary, PAPER_INK);
    has_rewards.then_some(paper)
}

fn map_room<'a>(place: &Value, map: &'a TerrainView, buffs: Option<Pane<'a>>) -> Pane<'a> {
    let title = or(word(&place["subzone"]), || word(&place["zone"]));
    let header = Row::new()
        .push(heading(title).width(Fill))
        .push_maybe(buffs)
        .push(journal::door("Dungeons"))
        .spacing(9)
        .align_y(iced::Alignment::Center);
    let mut page = column![header].spacing(4).height(Fill);
    if place.is_null() || place["ok"].as_bool() == Some(false) {
        return page
            .push(panel(note(tr("Waiting for map data"))).height(Fill))
            .into();
    }
    page = page.push(
        panel(map.view(1.0).map(Message::Map))
            .padding(0)
            .height(Fill),
    );
    let current = location(place);
    if !current.is_empty() {
        page = page.push(note(current));
    }
    page.height(Fill).into()
}

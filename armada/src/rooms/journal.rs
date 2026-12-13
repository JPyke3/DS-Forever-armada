use std::collections::HashMap;
use std::path::{Path, PathBuf};

use iced::widget::image::Handle;
use iced::widget::{Column, Row, column, container, row, scrollable, text};
use iced::{Alignment, Fill, Task};
use unicode_casefold::UnicodeCaseFold;

use crate::art::tga;
use crate::companion::focus;
use crate::world::{
    Docs, Dungeon, JournalBoss, JournalEntry, JournalHeader, JournalItem, JournalPage,
    JournalQuest, JournalQuestStatus,
};

use super::{
    Art, MARKUP, Message as RoomMessage, Pane, Surface, action, color, heading, image_at, joined,
    note, pane_scroll, panel, surface, tab, tr, tr_format,
};

mod book;
mod floor;

use super::quests::{self, QuestKey};
use crate::art::dungeons::Atlas;
use crate::input_controls::InputControls;
use crate::world::{JournalQuestSpot, World};
use book::{Details, Entry, entries, find, killed, same_name};

#[derive(Clone, Debug)]
pub enum Message {
    Open,
    Back,
    Dungeon(String),
    Section(Section),
    Floor(usize),
    Track(i64, bool),
    Route,
}

#[derive(Debug, Default, PartialEq, Eq)]
enum Screen {
    #[default]
    Room,
    Opening,
    Index,
    Dungeon {
        name: String,
        section: Section,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Section {
    Bosses,
    Quests,
    Loot(String),
    Log(QuestKey),
    Spot(i64, String),
}

pub(super) struct State {
    screen: Screen,
    addons: PathBuf,
    portraits: Portraits,
    floor: usize,
    last_run: Option<(u32, Option<String>, i64)>,
    error: Option<String>,
}

impl State {
    pub(super) fn new(addons: PathBuf) -> Self {
        Self {
            screen: Screen::Room,
            addons,
            portraits: Portraits::default(),
            floor: 0,
            last_run: None,
            error: None,
        }
    }

    pub(super) fn is_open(&self, room: &str) -> bool {
        matches!(room, "map" | "quests") && self.screen != Screen::Room
    }

    pub(super) fn close(&mut self) {
        self.screen = Screen::Room;
        self.last_run = None;
        self.error = None;
    }

    pub(super) fn spot<'a>(&self, docs: &'a Docs) -> Option<&'a JournalQuestSpot> {
        let Screen::Dungeon {
            name,
            section: Section::Spot(id, title),
        } = &self.screen
        else {
            return None;
        };
        docs.journal
            .named_page(name)?
            .quests
            .iter()
            .find(|q| q.id == *id && q.name == *title)?
            .start
            .as_ref()
    }

    pub(super) fn selected_map(&self, atlas: &Atlas, docs: &Docs) -> Option<u32> {
        let Screen::Dungeon { name, .. } = &self.screen else {
            return None;
        };
        find(&entries(docs, atlas), name)?.site.map(|s| s.map)
    }

    pub(super) fn step(&self, atlas: &Atlas, docs: &Docs, next: bool) -> Option<RoomMessage> {
        let Screen::Dungeon {
            name,
            section: Section::Bosses | Section::Loot(_),
        } = &self.screen
        else {
            return None;
        };
        let n = find(&entries(docs, atlas), name)?.site?.floors.len();
        if n < 2 {
            return None;
        }
        Some(RoomMessage::Journal(Message::Floor(
            (self.floor + if next { 1 } else { n - 1 }) % n,
        )))
    }

    pub(super) fn update(
        &mut self,
        message: Message,
        world: &World,
        atlas: &Atlas,
        quests: &mut quests::State,
        controls: Option<&mut InputControls>,
    ) -> Task<RoomMessage> {
        let docs = &world.docs;
        self.error = None;
        match message {
            Message::Open => {
                self.screen = Screen::Opening;
                self.sync(docs, atlas);
            }
            Message::Back => match &mut self.screen {
                Screen::Dungeon { section, .. } if matches!(section, Section::Loot(_)) => {
                    *section = Section::Bosses
                }
                Screen::Dungeon { section, .. }
                    if matches!(section, Section::Log(_) | Section::Spot(..)) =>
                {
                    *section = Section::Quests
                }
                Screen::Dungeon { .. } => self.screen = Screen::Index,
                _ => self.close(),
            },
            Message::Dungeon(name) => self.open(name, docs, atlas),
            Message::Section(next) => {
                if let Screen::Dungeon { name, section } = &mut self.screen {
                    if let Section::Loot(boss) = &next
                        && let Some(site) = find(&entries(docs, atlas), name).and_then(|e| e.site)
                        && let Some(i) = boss_floor(site, boss, self.floor)
                    {
                        self.floor = i;
                    }
                    *section = next;
                }
            }
            Message::Floor(i) => {
                if let Screen::Dungeon { section, .. } = &mut self.screen {
                    self.floor = i;
                    *section = Section::Bosses;
                }
            }
            Message::Track(id, on) => {
                let current = log_quest(world, id);
                if current.is_some_and(|q| q["watch"].as_u64().is_some() != on) {
                    self.error = match controls {
                        Some(c) => c.watch_quest(id, on).err().map(|e| e.to_string()),
                        None => {
                            Some(tr("Inspect only. Start WoW with Respec to track quests.").into())
                        }
                    };
                }
                return Task::none();
            }
            Message::Route => {
                if !quests.polestar_enabled() {
                    return Task::none();
                }
                if let Some(spot) = self.spot(docs)
                    && !docs.corpse_run()
                {
                    let (x, y) = spot.coordinates;
                    let task = quests.update(
                        "map",
                        quests::Action::Command(
                            crate::input_controls::polestar::Command::Navigate {
                                map: spot.map,
                                x,
                                y,
                            },
                        ),
                        world,
                        controls,
                    );
                    self.error = quests.take_error();
                    return task;
                }
                return Task::none();
            }
        }
        if self.screen == Screen::Room {
            focus::set("journal-door")
        } else {
            Task::batch([
                scrollable::snap_to(
                    scrollable::Id::new("journal-scroll"),
                    scrollable::RelativeOffset::START,
                ),
                focus::set("journal-back"),
            ])
        }
    }

    fn open(&mut self, name: String, docs: &Docs, atlas: &Atlas) {
        self.floor = 0;
        self.last_run = None;
        self.screen = Screen::Dungeon {
            name,
            section: Section::Bosses,
        };
        self.sync(docs, atlas);
    }

    fn sync(&mut self, docs: &Docs, atlas: &Atlas) {
        let list = entries(docs, atlas);
        if self.screen == Screen::Opening {
            if let Some(here) = list.iter().find(|e| e.here) {
                self.floor = 0;
                self.last_run = None;
                self.screen = Screen::Dungeon {
                    name: here.name.into(),
                    section: Section::Bosses,
                };
            } else if !list.is_empty() || docs.journal.header.as_ref().is_some_and(|h| h.ok) {
                self.screen = Screen::Index;
            }
        }
        let Screen::Dungeon { name, section } = &mut self.screen else {
            return;
        };
        let Some(entry) = find(&list, name) else {
            self.screen = Screen::Index;
            return;
        };
        if entry.name != name {
            *name = entry.name.into();
        }
        if let Section::Spot(id, title) = section
            && entry.page(docs).is_none_or(|p| {
                !p.quests
                    .iter()
                    .any(|q| q.id == *id && q.name == *title && q.start.is_some())
            })
        {
            *section = Section::Quests;
        }
        let (Some(site), Some(run)) = (entry.site, entry.run(docs)) else {
            self.last_run = None;
            return;
        };
        let key = (site.map, run.subzone.clone(), run.kill_count);
        if self.last_run.as_ref() == Some(&key) {
            return;
        }
        self.last_run = Some(key);
        if let Some(sub) = &run.subzone
            && let Some(i) = site
                .floors
                .iter()
                .position(|f| f.subzones.iter().any(|s| same_name(s, sub)))
        {
            self.floor = i;
        }
        if run.event.as_deref() == Some("kill")
            && let Some(name) = run.kills.last().and_then(|k| k.name.as_deref())
            && let Some(i) = boss_floor(site, name, self.floor)
        {
            self.floor = i
        }
    }

    pub(super) fn poll(&mut self, docs: &Docs, atlas: &Atlas) -> Task<RoomMessage> {
        self.sync(docs, atlas);
        let Screen::Dungeon {
            name,
            section: Section::Bosses | Section::Loot(_),
        } = &self.screen
        else {
            return Task::none();
        };
        let Some(page) = docs.journal.named_page(name) else {
            return Task::none();
        };
        self.portraits.load(&self.addons, page)
    }

    pub(super) fn finish_portraits(&mut self, result: PortraitResult) {
        self.portraits.loading = false;
        self.portraits.images = result.0;
    }
}

fn boss_floor(site: &crate::art::dungeons::Dungeon, name: &str, current: usize) -> Option<usize> {
    let index = site.bosses.iter().position(|n| same_name(n, name))?;
    let mut matches = site
        .floors
        .iter()
        .enumerate()
        .filter(|(_, f)| f.pins.iter().any(|p| p.0 == index))
        .map(|(i, _)| i);
    let first = matches.next()?;
    Some(if matches.any(|i| i == current) {
        current
    } else {
        first
    })
}

fn log_quest(world: &World, id: i64) -> Option<&serde_json::Value> {
    world.fields["quests"]["list"]
        .as_array()?
        .iter()
        .take(100)
        .find(|q| id > 0 && q["id"].as_i64() == Some(id))
}

#[derive(Clone, Debug)]
pub struct PortraitResult(HashMap<String, Handle>);

#[derive(Default)]
struct Portraits {
    requested: Vec<String>,
    images: HashMap<String, Handle>,
    loading: bool,
}

impl Portraits {
    fn load(&mut self, addons: &Path, page: &JournalPage) -> Task<RoomMessage> {
        if self.loading {
            return Task::none();
        }
        let mut paths: Vec<_> = page
            .bosses
            .iter()
            .filter_map(|boss| boss.portrait.clone())
            .collect();
        paths.sort_unstable();
        paths.dedup();
        if self.requested == paths {
            return Task::none();
        }
        self.requested.clone_from(&paths);
        self.loading = true;
        let addons = addons.to_owned();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    paths
                        .into_iter()
                        .filter_map(|path| {
                            let picture = tga::read(&addons, &path).ok()?;
                            let mut rgba = Vec::with_capacity(picture.argb.len() * 4);
                            for argb in picture.argb {
                                let [alpha, red, green, blue] = argb.to_be_bytes();
                                rgba.extend([red, green, blue, alpha]);
                            }
                            let handle = if picture.width > 128 || picture.height > 128 {
                                let source = ::image::RgbaImage::from_raw(
                                    picture.width,
                                    picture.height,
                                    rgba,
                                )?;
                                let thumb = ::image::imageops::thumbnail(&source, 128, 128);
                                Handle::from_rgba(thumb.width(), thumb.height(), thumb.into_raw())
                            } else {
                                Handle::from_rgba(picture.width, picture.height, rgba)
                            };
                            Some((path, handle))
                        })
                        .collect()
                })
                .await
                .unwrap_or_default()
            },
            |images| RoomMessage::JournalPortraitsLoaded(PortraitResult(images)),
        )
    }

    fn image(&self, boss: &JournalBoss, art: &Art) -> Option<Handle> {
        boss.portrait
            .as_ref()
            .and_then(|name| self.images.get(name))
            .cloned()
            .or_else(|| art.icon(boss.picture))
            .or_else(|| art.kit("mm_rare"))
    }
}

pub(super) fn door<'a>(caption: &'static str) -> Pane<'a> {
    focus::button_with_id(
        action(text(tr(caption)).font(super::SERIF).size(16), false),
        RoomMessage::Journal(Message::Open),
        Some("journal-door"),
    )
}

pub(super) fn view<'a>(
    room: &str,
    world: &'a World,
    art: &Art,
    rooms: &'a super::RoomState,
    map: &'a crate::terrain_view::TerrainView,
    controls: Option<&InputControls>,
) -> Pane<'a> {
    let state = &rooms.journal;
    let docs = &world.docs;
    let header = docs.journal.header.as_ref().filter(|h| h.ok);
    let list = entries(docs, &rooms.atlas);
    let selected = match &state.screen {
        Screen::Dungeon { name, section } => find(&list, name).map(|e| (e, section)),
        _ => None,
    };
    let back = match selected {
        Some((_, Section::Loot(_))) => "Back to bosses",
        Some((_, Section::Spot(..) | Section::Log(_))) => "Back to journal",
        Some(_) => "All dungeons",
        None if room == "map" => "Back to map",
        None => "Back to quests",
    };
    let mut bar = row![focus::button_with_id(
        action(text(tr(back)).size(15), false),
        RoomMessage::Journal(Message::Back),
        Some("journal-back")
    )]
    .align_y(Alignment::Center)
    .spacing(9);
    let content = if let Some((entry, section)) = selected {
        let run = entry.run(docs);
        let details = entry.details(docs);
        let level = dungeon_level(entry);
        let here = if entry.here { tr("You are here") } else { "" };
        let meta = joined([
            level,
            entry
                .journal
                .and_then(|e| e.location.clone())
                .unwrap_or_default(),
            here.into(),
        ]);
        bar = bar.push(
            container(card(
                art.icon(entry.journal.and_then(|e| e.icon))
                    .or_else(|| art.kit("finder_cat_dungeons")),
                entry.name.to_owned(),
                meta,
                39,
                "◇",
            ))
            .width(Fill),
        );
        if !matches!(section, Section::Log(_) | Section::Spot(..)) {
            bar = bar.push(section_tabs(header, section));
        }
        match section {
            Section::Log(key) => quests::linked_log(&world.fields["quests"], art, key),
            Section::Spot(_, title) => {
                if let Some(spot) = state.spot(docs) {
                    let mut spot_view = column![
                        heading(title.clone()).size(20),
                        note(spot_label(spot)),
                        map.room_view(crate::terrain_view::Navigation::Journal)
                            .map(RoomMessage::Map),
                    ]
                    .spacing(6)
                    .height(Fill);
                    if rooms.quests.polestar_enabled()
                        && !docs.corpse_run()
                        && spot.map < 36u32.pow(3)
                    {
                        spot_view = spot_view.push(focus::button(
                            action(text(tr("Route here")), false),
                            RoomMessage::Journal(Message::Route),
                        ));
                    }
                    spot_view.push_maybe(state.error.clone().map(note)).into()
                } else {
                    status("This quest is no longer listed.")
                }
            }
            Section::Quests => {
                let notice = state.error.as_deref().or_else(|| {
                    controls
                        .map(InputControls::quest_status)
                        .filter(|s| !s.is_empty())
                });
                if details.quests.is_empty()
                    && entry.journal.is_some()
                    && entry.page(docs).is_none()
                {
                    status("Waiting for this dungeon's details.")
                } else {
                    column![quests(&details, art, world)]
                        .push_maybe(notice.map(|s| note(s.to_owned())))
                        .spacing(5)
                        .height(Fill)
                        .into()
                }
            }
            Section::Bosses | Section::Loot(_) => {
                let board = match section {
                    Section::Loot(name) => details
                        .bosses
                        .iter()
                        .find(|b| same_name(&b.name, name))
                        .map_or_else(
                            || status("This boss is no longer listed."),
                            |boss| loot(boss, art, &state.portraits),
                        ),
                    _ if details.bosses.is_empty()
                        && entry.journal.is_some()
                        && entry.page(docs).is_none() =>
                    {
                        status("Waiting for this dungeon's details.")
                    }
                    _ => bosses(&details, run, art, &state.portraits, entry.site.is_some()),
                };
                if let Some(site) = entry.site
                    && let Some(floor) = site.floors.get(state.floor)
                {
                    let selected = match section {
                        Section::Loot(name) => Some(name.as_str()),
                        _ => None,
                    };
                    let plan = floor::view(&rooms.atlas, site, floor, run, world, selected);
                    let mut page = column![].spacing(6).height(Fill);
                    if site.floors.len() > 1 {
                        page =
                            page.push(super::tabs(site.floors.iter().enumerate().map(|(i, f)| {
                                let label = if f.label.is_empty() {
                                    format!("{} {}", tr("Floor"), i + 1)
                                } else {
                                    f.label.clone()
                                };
                                tab(
                                    label,
                                    i == state.floor,
                                    RoomMessage::Journal(Message::Floor(i)),
                                )
                            })));
                    }
                    page.push(
                        row![
                            container(plan)
                                .width(iced::Length::FillPortion(3))
                                .height(Fill),
                            container(board)
                                .width(iced::Length::FillPortion(2))
                                .height(Fill),
                        ]
                        .spacing(7)
                        .height(Fill),
                    )
                    .into()
                } else {
                    board
                }
            }
        }
    } else {
        bar = bar.push(heading(tr("Dungeon Journal")).size(24));
        if list.is_empty() {
            status(if rooms.atlas.building {
                "Reading dungeon maps from local game files…"
            } else if header.is_some() {
                "No dungeons listed."
            } else if docs.journal.header.is_some() {
                "Enable ForeverDungeonJournal in WoW to view the Dungeon Journal."
            } else {
                "Waiting for Dungeon Journal data from WoW."
            })
        } else {
            let plv = world.fields["player"]["level"]
                .as_i64()
                .filter(|&n| n > 0)
                .or_else(|| header.map(|h| h.player_level))
                .unwrap_or_default();
            browse(&list, plv, art, docs)
        }
    };
    column![bar, content].spacing(8).height(Fill).into()
}

fn status<'a>(caption: &'static str) -> Pane<'a> {
    surface(note(tr(caption)), Surface::List).into()
}

fn browse<'a>(list: &[Entry], plv: i64, art: &Art, docs: &Docs) -> Pane<'a> {
    let mut cards = Column::new().spacing(6).width(Fill);
    for (group, label) in ["You are here", "For your level", "All dungeons"]
        .into_iter()
        .enumerate()
    {
        let mut first = true;
        for entry in list {
            let [low, high] = entry.levels();
            let index = if entry.here {
                0
            } else if low > 0 && (low..=high.max(low)).contains(&plv) {
                1
            } else {
                2
            };
            if group != index {
                continue;
            }
            if first {
                cards = cards.push(heading(tr(label)).size(18));
                first = false;
            }
            let details = entry.details(docs);
            let (bosses, quests) =
                if let Some(book) = entry.journal.filter(|_| entry.page(docs).is_none()) {
                    (
                        book.bosses.max(details.bosses.len() as i64),
                        book.quests.max(details.quests.len() as i64),
                    )
                } else {
                    (details.bosses.len() as i64, details.quests.len() as i64)
                };
            let summary = joined([
                dungeon_level(entry),
                entry
                    .journal
                    .and_then(|e| e.location.clone())
                    .unwrap_or_default(),
                tr_format("Bosses {count}", &[("count", &bosses)]),
                tr_format("Quests {count}", &[("count", &quests)]),
            ]);
            cards = cards.push(focus::button(
                action(
                    card(
                        art.icon(entry.journal.and_then(|e| e.icon))
                            .or_else(|| art.kit("finder_cat_dungeons")),
                        entry.name.to_owned(),
                        summary,
                        42,
                        "◇",
                    ),
                    false,
                )
                .width(Fill),
                RoomMessage::Journal(Message::Dungeon(entry.name.into())),
            ));
        }
    }
    journal_scroll(cards)
}

fn dungeon_level(entry: &Entry) -> String {
    let [low, high] = entry.levels();
    if low > 0 && high > low {
        tr_format("Levels {low}–{high}", &[("low", &low), ("high", &high)])
    } else {
        level(low).unwrap_or_default()
    }
}

fn level(value: i64) -> Option<String> {
    (value > 0).then(|| tr_format("Level {level}", &[("level", &value)]))
}

fn section_tabs<'a>(header: Option<&JournalHeader>, section: &Section) -> Pane<'a> {
    let tabs = header.map_or(&[][..], |h| h.tabs.as_slice());
    let mut controls = [
        ("bosses", "Bosses", Message::Section(Section::Bosses)),
        ("quests", "Quests", Message::Section(Section::Quests)),
    ];
    let order = |key| {
        tabs.iter()
            .position(|(tab, _)| tab == key)
            .unwrap_or(usize::MAX)
    };
    controls.sort_by_key(|(key, _, _)| order(*key));
    row(controls.into_iter().map(|(key, label, message)| {
        let caption = tabs
            .iter()
            .find(|(tab, _)| tab == key)
            .map_or(tr(label), |(_, name)| name);
        let selected = matches!(section, Section::Quests) == (key == "quests");
        tab(caption.to_owned(), selected, RoomMessage::Journal(message))
    }))
    .spacing(5)
    .into()
}

fn bosses<'a>(
    page: &Details,
    run: Option<&Dungeon>,
    art: &Art,
    portraits: &Portraits,
    numbered: bool,
) -> Pane<'a> {
    if page.bosses.is_empty() {
        return status("No bosses listed.");
    }
    let cards = page.bosses.iter().enumerate().fold(
        Column::new().spacing(6).width(Fill),
        |column, (index, boss)| {
            let killed = killed(run, &boss.name);
            let summary = joined([
                level(boss.level).unwrap_or_default(),
                tr_format("Drops {count}", &[("count", &boss.items.len())]),
                if killed {
                    tr("Killed").to_owned()
                } else {
                    String::new()
                },
            ]);
            column.push(focus::button(
                action(
                    card(
                        portraits.image(boss, art),
                        if numbered {
                            format!("{}. {}", index + 1, boss.name)
                        } else {
                            boss.name.clone()
                        },
                        summary,
                        if numbered { 32 } else { 54 },
                        "✦",
                    ),
                    false,
                )
                .width(Fill),
                RoomMessage::Journal(Message::Section(Section::Loot(boss.name.clone()))),
            ))
        },
    );
    journal_scroll(cards)
}

fn loot<'a>(boss: &JournalBoss, art: &Art, portraits: &Portraits) -> Pane<'a> {
    let mut items = column![
        card(
            portraits.image(boss, art),
            boss.name.clone(),
            level(boss.level).unwrap_or_default(),
            70,
            "✦"
        ),
        heading(tr("Drops")).size(18),
    ]
    .spacing(7);
    if boss.items.is_empty() {
        items = items.push(note(tr("No drops listed.")));
    }
    for item in &boss.items {
        items = items.push(item_row(item, art));
    }
    journal_scroll(items)
}

fn quests<'a>(page: &Details, art: &Art, world: &World) -> Pane<'a> {
    if page.quests.is_empty() {
        return status("No dungeon quests listed.");
    }
    let cards = page
        .quests
        .iter()
        .fold(Column::new().spacing(8), |column, quest| {
            column.push(panel(quest_card(quest, art, world)))
        });
    journal_scroll(cards)
}

fn spot_label(start: &JournalQuestSpot) -> String {
    let map = start
        .label
        .clone()
        .unwrap_or_else(|| tr_format("Map {id}", &[("id", &start.map)]));
    let (x, y) = start.coordinates;
    let coordinates = format!("{:.1}, {:.1}", x * 100., y * 100.);
    tr_format(
        "Starts at {place} ({coordinates})",
        &[("place", &map), ("coordinates", &coordinates)],
    )
}

fn quest_card<'a>(quest: &JournalQuest, art: &Art, world: &World) -> Column<'a, RoomMessage> {
    let log = log_quest(world, quest.id);
    let progress = match quest.status {
        Some(JournalQuestStatus::Completed) => tr("Completed"),
        Some(JournalQuestStatus::InLog) => tr("In your log"),
        Some(JournalQuestStatus::Available) => tr("Not yet completed"),
        None if log.is_some() => tr("In your log"),
        None => "",
    };
    let summary = joined([
        level(quest.level).unwrap_or_default(),
        quest.faction.clone().unwrap_or_default(),
        progress.to_owned(),
    ]);
    let icon = art.kit(match quest.status {
        Some(JournalQuestStatus::Completed) => "icon_turnin",
        _ => "icon_quests",
    });
    let mut card = column![card(icon, quest.name.clone(), summary, 28, "!")].spacing(5);
    if let Some(objective) = &quest.objective {
        card = card.push(text(MARKUP.replace_all(objective, "$1").into_owned()).size(16));
    }
    let mut links = Vec::new();
    if let Some(q) = log {
        links.push(tab(
            tr("Quest log"),
            false,
            RoomMessage::Journal(Message::Section(Section::Log(QuestKey::by_id(
                quest.id as u64,
            )))),
        ));
        let tracked = q["watch"].as_u64().is_some();
        links.push(focus::confirm_button(
            action(
                text(tr(if tracked { "Untrack" } else { "Track" })).size(16),
                false,
            ),
            RoomMessage::Journal(Message::Track(quest.id, !tracked)),
        ));
    }
    if let Some(start) = &quest.start {
        card = card.push(note(spot_label(start)));
        links.push(tab(
            tr("Show on map"),
            false,
            RoomMessage::Journal(Message::Section(Section::Spot(
                quest.id,
                quest.name.clone(),
            ))),
        ));
    }
    if !links.is_empty() {
        card = card.push(super::tabs(links));
    }
    if quest.reward_text.is_some() || !quest.rewards.is_empty() {
        card = card.push(heading(tr("Rewards")).size(16));
        if let Some(rewards) = &quest.reward_text {
            card = card.push(note(MARKUP.replace_all(rewards, "$1").into_owned()));
        }
        for item in &quest.rewards {
            card = card.push(item_row(item, art));
        }
    }
    card
}

fn card<'a>(
    icon: Option<Handle>,
    title: String,
    detail: String,
    size: u16,
    fallback: &'static str,
) -> Row<'a, RoomMessage> {
    let label =
        column![heading(title).size(18)].push_maybe((!detail.is_empty()).then(|| note(detail)));
    row![icon_tile(icon, size, fallback), label]
        .spacing(9)
        .align_y(Alignment::Center)
}

fn icon_tile<'a>(icon: Option<Handle>, size: u16, fallback: &'static str) -> Pane<'a> {
    match icon {
        Some(handle) => image_at(handle, size).into(),
        None => container(heading(fallback).size(size / 2))
            .center_x(size)
            .center_y(size)
            .style(crate::skin::panel)
            .into(),
    }
}

fn item_row<'a>(item: &JournalItem, art: &Art) -> Row<'a, RoomMessage> {
    let name = item
        .name
        .clone()
        .unwrap_or_else(|| tr_format("Item {id}", &[("id", &item.id)]));
    let title = text(name).size(16);
    let title = match item
        .quality
        .and_then(|quality| super::ITEM_QUALITY.get(usize::from(quality)))
    {
        Some(tint) => title.color(color(tint)),
        None => title,
    };
    let label = column![title].push_maybe(item.slot.clone().map(note));
    row![icon_tile(art.icon(item.icon), 32, "◇"), label]
        .spacing(8)
        .align_y(Alignment::Center)
}

fn journal_scroll(content: Column<'_, RoomMessage>) -> Pane<'_> {
    surface(
        pane_scroll(content).id(scrollable::Id::new("journal-scroll")),
        Surface::List,
    )
    .into()
}

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use iced::widget::image::Handle;
use iced::widget::{Column, Row, column, container, row, scrollable, text};
use iced::{Alignment, Fill, Task};
use unicode_casefold::UnicodeCaseFold;

use crate::art::tga;
use crate::companion::focus;
use crate::world::{
    Docs, Dungeon, Journal, JournalBoss, JournalEntry, JournalHeader, JournalItem, JournalPage,
    JournalQuest, JournalQuestStatus,
};

use super::{
    Art, MARKUP, Message as RoomMessage, Pane, Surface, action, color, heading, image_at, joined,
    note, pane_scroll, panel, surface, tab, tr, tr_format,
};

#[derive(Clone, Debug)]
pub enum Message {
    Open,
    Back,
    Dungeon(String),
    Section(Section),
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
}

pub(super) struct State {
    screen: Screen,
    addons: PathBuf,
    portraits: Portraits,
}

impl State {
    pub(super) fn new(addons: PathBuf) -> Self {
        Self {
            screen: Screen::Room,
            addons,
            portraits: Portraits::default(),
        }
    }

    pub(super) fn is_open(&self, room: &str) -> bool {
        matches!(room, "map" | "quests") && self.screen != Screen::Room
    }

    pub(super) fn close(&mut self) {
        self.screen = Screen::Room;
    }

    pub(super) fn update(&mut self, message: Message, docs: &Docs) -> Task<RoomMessage> {
        match message {
            Message::Open => {
                self.screen = Screen::Opening;
                self.sync(docs);
            }
            Message::Back => {
                self.screen = match &self.screen {
                    Screen::Dungeon {
                        name,
                        section: Section::Loot(_),
                    } => Screen::Dungeon {
                        name: name.clone(),
                        section: Section::Bosses,
                    },
                    Screen::Dungeon { .. } => Screen::Index,
                    _ => Screen::Room,
                };
            }
            Message::Dungeon(name) => {
                self.screen = Screen::Dungeon {
                    name,
                    section: Section::Bosses,
                }
            }
            Message::Section(next) => {
                if let Screen::Dungeon { section, .. } = &mut self.screen {
                    *section = next;
                }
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

    fn sync(&mut self, docs: &Docs) {
        let Some(header) = &docs.journal.header else {
            return;
        };
        if self.screen == Screen::Opening && header.ok {
            self.screen = current(header, docs.dungeon.as_ref()).map_or(Screen::Index, |entry| {
                Screen::Dungeon {
                    name: entry.name.clone(),
                    section: Section::Bosses,
                }
            });
        }
        if let Screen::Dungeon { name, .. } = &self.screen
            && (!header.ok || !header.dungeons.iter().any(|entry| entry.name == *name))
        {
            self.screen = Screen::Index;
        }
    }

    pub(super) fn poll(&mut self, docs: &Docs) -> Task<RoomMessage> {
        self.sync(docs);
        let Screen::Dungeon {
            name,
            section: Section::Bosses | Section::Loot(_),
        } = &self.screen
        else {
            return Task::none();
        };
        let Some(page) = docs
            .journal
            .header
            .as_ref()
            .and_then(|header| header.dungeons.iter().find(|entry| entry.name == *name))
            .and_then(|entry| docs.journal.page(entry.key))
        else {
            return Task::none();
        };
        self.portraits.load(&self.addons, page)
    }

    pub(super) fn finish_portraits(&mut self, result: PortraitResult) {
        self.portraits.loading = false;
        self.portraits.images = result.0;
    }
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

pub(super) fn view<'a>(room: &str, docs: &Docs, art: &Art, state: &State) -> Pane<'a> {
    let journal = &docs.journal;
    let header = journal.header.as_ref().filter(|header| header.ok);
    let dungeon = match (&state.screen, header) {
        (Screen::Dungeon { name, section }, Some(header)) => header
            .dungeons
            .iter()
            .find(|entry| entry.name == *name)
            .map(|entry| (header, entry, section)),
        _ => None,
    };
    let back = match dungeon {
        Some((_, _, Section::Loot(_))) => "Back to bosses",
        Some(_) => "All dungeons",
        None if room == "map" => "Back to map",
        None => "Back to quests",
    };
    let controls = row![
        focus::button_with_id(
            action(text(tr(back)).size(15), false),
            RoomMessage::Journal(Message::Back),
            Some("journal-back"),
        ),
        heading(tr("Dungeon Journal")).size(24),
    ]
    .spacing(12)
    .align_y(Alignment::Center);

    let content = match (dungeon, header) {
        (Some((header, entry, section)), _) => dungeon_view(
            journal,
            header,
            entry,
            section,
            docs.dungeon.as_ref(),
            art,
            &state.portraits,
        ),
        (_, Some(header)) => browse(header, current(header, docs.dungeon.as_ref()), art),
        _ => status(if journal.header.is_some() {
            "Enable ForeverDungeonJournal in WoW to view the Dungeon Journal."
        } else {
            "Waiting for Dungeon Journal data from WoW."
        }),
    };
    column![controls, content].spacing(8).height(Fill).into()
}

fn status<'a>(caption: &'static str) -> Pane<'a> {
    surface(note(tr(caption)), Surface::List).into()
}

fn current<'a>(header: &'a JournalHeader, dungeon: Option<&Dungeon>) -> Option<&'a JournalEntry> {
    if !header.ok {
        return None;
    }
    if header.why.as_deref() == Some("here") {
        return header
            .dungeons
            .iter()
            .find(|entry| entry.key == header.current);
    }
    let run = dungeon
        .filter(|run| run.instance && matches!(run.kind.as_deref(), Some("party" | "raid")))?;
    let name = run.name.as_deref()?;
    header
        .dungeons
        .iter()
        .find(|entry| same_name(&entry.name, name))
}

fn same_name(first: &str, second: &str) -> bool {
    first.trim().case_fold().eq(second.trim().case_fold())
}

fn groups<'a>(
    header: &'a JournalHeader,
    here: Option<&JournalEntry>,
) -> [Vec<&'a JournalEntry>; 3] {
    let mut sections = [Vec::new(), Vec::new(), Vec::new()];
    for entry in &header.dungeons {
        let group = if here.is_some_and(|here| here.key == entry.key) {
            0
        } else if entry.low > 0
            && (entry.low..=entry.high.max(entry.low)).contains(&header.player_level)
        {
            1
        } else {
            2
        };
        sections[group].push(entry);
    }
    sections
}

fn browse<'a>(header: &JournalHeader, here: Option<&JournalEntry>, art: &Art) -> Pane<'a> {
    if header.dungeons.is_empty() {
        return status("No dungeons listed.");
    }
    let mut cards = Column::new().spacing(6).width(Fill);
    for (label, entries) in ["You are here", "For your level", "All dungeons"]
        .into_iter()
        .zip(groups(header, here))
    {
        if !entries.is_empty() {
            cards = cards.push(heading(tr(label)).size(18));
        }
        for entry in entries {
            let summary = joined([
                dungeon_level(entry),
                entry.location.clone().unwrap_or_default(),
                tr_format("Bosses {count}", &[("count", &entry.bosses)]),
                tr_format("Quests {count}", &[("count", &entry.quests)]),
            ]);
            cards = cards.push(focus::button(
                action(
                    card(
                        art.icon(entry.icon)
                            .or_else(|| art.kit("finder_cat_dungeons")),
                        entry.name.clone(),
                        summary,
                        42,
                        "◇",
                    ),
                    false,
                )
                .width(Fill),
                RoomMessage::Journal(Message::Dungeon(entry.name.clone())),
            ));
        }
    }
    journal_scroll(cards)
}

fn dungeon_level(entry: &JournalEntry) -> String {
    if entry.low > 0 && entry.high > entry.low {
        tr_format(
            "Levels {low}–{high}",
            &[("low", &entry.low), ("high", &entry.high)],
        )
    } else {
        level(entry.low).unwrap_or_default()
    }
}

fn level(value: i64) -> Option<String> {
    (value > 0).then(|| tr_format("Level {level}", &[("level", &value)]))
}

fn dungeon_view<'a>(
    journal: &Journal,
    header: &JournalHeader,
    entry: &JournalEntry,
    section: &Section,
    run: Option<&Dungeon>,
    art: &Art,
    portraits: &Portraits,
) -> Pane<'a> {
    let here = current(header, run).is_some_and(|here| here.key == entry.key);
    let meta = joined([
        dungeon_level(entry),
        entry.location.clone().unwrap_or_default(),
        if here {
            tr("You are here").to_owned()
        } else {
            String::new()
        },
    ]);
    let page = column![
        card(
            art.icon(entry.icon)
                .or_else(|| art.kit("finder_cat_dungeons")),
            entry.name.clone(),
            meta,
            48,
            "◇"
        ),
        section_tabs(header, section)
    ]
    .spacing(7)
    .height(Fill);
    let Some(details) = journal.page(entry.key) else {
        return page
            .push(status("Waiting for this dungeon's details."))
            .into();
    };
    let dungeon_run = run.filter(|run| {
        here && run.instance
            && run
                .name
                .as_deref()
                .is_some_and(|name| same_name(name, &entry.name))
    });
    let content = match section {
        Section::Bosses => bosses(details, dungeon_run, art, portraits),
        Section::Loot(name) => details
            .bosses
            .iter()
            .find(|boss| boss.name == *name)
            .map_or_else(
                || status("This boss is no longer listed."),
                |boss| loot(boss, art, portraits),
            ),
        Section::Quests => quests(details, art),
    };
    page.push(content).into()
}

fn section_tabs<'a>(header: &JournalHeader, section: &Section) -> Pane<'a> {
    let mut controls = [
        ("bosses", "Bosses", Message::Section(Section::Bosses)),
        ("quests", "Quests", Message::Section(Section::Quests)),
    ];
    let order = |key| {
        header
            .tabs
            .iter()
            .position(|(tab, _)| tab == key)
            .unwrap_or(usize::MAX)
    };
    controls.sort_by_key(|(key, _, _)| order(*key));
    super::tabs(controls.into_iter().map(|(key, label, message)| {
        let caption = header
            .tabs
            .iter()
            .find(|(tab, _)| tab == key)
            .map_or(tr(label), |(_, name)| name);
        let selected = matches!(section, Section::Quests) == (key == "quests");
        tab(caption.to_owned(), selected, RoomMessage::Journal(message))
    }))
}

fn bosses<'a>(
    page: &JournalPage,
    run: Option<&Dungeon>,
    art: &Art,
    portraits: &Portraits,
) -> Pane<'a> {
    if page.bosses.is_empty() {
        return status("No bosses listed.");
    }
    let cards = page
        .bosses
        .iter()
        .fold(Column::new().spacing(6).width(Fill), |column, boss| {
            let killed = run.is_some_and(|run| {
                run.kills.iter().any(|kill| {
                    kill.name
                        .as_deref()
                        .is_some_and(|name| same_name(name, &boss.name))
                })
            });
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
                        boss.name.clone(),
                        summary,
                        54,
                        "✦",
                    ),
                    false,
                )
                .width(Fill),
                RoomMessage::Journal(Message::Section(Section::Loot(boss.name.clone()))),
            ))
        });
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

fn quests<'a>(page: &JournalPage, art: &Art) -> Pane<'a> {
    if page.quests.is_empty() {
        return status("No dungeon quests listed.");
    }
    let cards = page
        .quests
        .iter()
        .fold(Column::new().spacing(8), |column, quest| {
            column.push(panel(quest_card(quest, art)))
        });
    journal_scroll(cards)
}

fn quest_card<'a>(quest: &JournalQuest, art: &Art) -> Column<'a, RoomMessage> {
    let progress = match quest.status {
        Some(JournalQuestStatus::Completed) => tr("Completed"),
        Some(JournalQuestStatus::InLog) => tr("In your log"),
        Some(JournalQuestStatus::Available) => tr("Not yet completed"),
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
    if let Some(start) = &quest.start {
        let map = start
            .label
            .clone()
            .unwrap_or_else(|| tr_format("Map {id}", &[("id", &start.map)]));
        let (x, y) = start.coordinates;
        let coordinates = format!("{:.1}, {:.1}", x * 100.0, y * 100.0);
        card = card.push(note(tr_format(
            "Starts at {place} ({coordinates})",
            &[("place", &map), ("coordinates", &coordinates)],
        )));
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

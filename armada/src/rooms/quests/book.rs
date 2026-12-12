use super::*;
use crate::world::{AvailQuest, ChainStatus, ChainStep, DoneQuest, QuestieZone};
use iced::widget::column;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Chains,
    Completed,
    Available,
    Zones,
}

const PAGES: [(Page, &str); 4] = [
    (Page::Chains, "Quest chains"),
    (Page::Completed, "Completed"),
    (Page::Available, "Available here"),
    (Page::Zones, "Zone progress"),
];
const PAGE_SIZE: usize = 40;

#[derive(Clone, Copy, Debug, Default)]
pub struct Cursor {
    page: Page,
    index: usize,
    zone: Option<(i64, usize)>,
    from: Option<(Page, usize)>,
    set: Option<i64>,
}

enum Entry<'a> {
    Chain(&'a [ChainStep]),
    Done(&'a DoneQuest),
    Available(&'a AvailQuest),
    Zone(&'a QuestieZone),
}

fn zone_name(book: &Questie, id: i64) -> &str {
    book.header
        .as_ref()
        .and_then(|h| h.zone_names.get(&id))
        .map_or(tr("Other"), String::as_str)
}

fn level(n: i64) -> String {
    if n > 0 {
        format!("{} {n}", tr("Level"))
    } else {
        String::new()
    }
}

impl Entry<'_> {
    fn title(&self, book: &Questie) -> String {
        match self {
            Self::Chain(steps) => {
                let title = steps
                    .iter()
                    .find(|s| s.status == ChainStatus::InLog)
                    .or_else(|| steps.first())
                    .map_or("", |s| &s.name);
                format!(
                    "{} · {}/{}",
                    title,
                    steps
                        .iter()
                        .filter(|s| s.status == ChainStatus::Completed)
                        .count(),
                    steps.len()
                )
            }
            Self::Done(q) => q.name.clone(),
            Self::Available(q) => q.name.clone().unwrap_or_else(|| format!("#{}", q.id)),
            Self::Zone(z) => format!("{} · {}/{}", zone_name(book, z.id), z.done, z.total),
        }
    }

    fn follow(&self, cursor: Cursor, book: &Questie) -> Option<Cursor> {
        let (page, index, zone) = match self {
            Self::Zone(z) => (Page::Completed, 0, Some((z.id, cursor.index))),
            Self::Done(q) if q.chain > 0 => {
                let page = (q.chain - 1) / 20 + 1;
                let chain = (q.chain - 1) as usize % 20;
                book.chains.get(&page)?.get(chain)?;
                let index = book
                    .chains
                    .range(..page)
                    .map(|(_, rows)| rows.len())
                    .sum::<usize>()
                    + chain;
                (Page::Chains, index, cursor.zone)
            }
            Self::Available(q) => {
                let index = book
                    .chains
                    .values()
                    .flatten()
                    .position(|chain| chain.iter().any(|s| s.id == q.id))?;
                (Page::Chains, index, None)
            }
            _ => return None,
        };
        Some(Cursor {
            page,
            index,
            zone,
            from: Some((cursor.page, cursor.index)),
            ..cursor
        })
    }

    fn detail<'a>(
        &self,
        cursor: Cursor,
        book: &Questie,
        badge: controller::Badge,
    ) -> Column<'a, Message> {
        let mut view = column![heading(self.title(book)).size(20)].spacing(9);
        match self {
            Self::Chain(steps) => {
                for step in *steps {
                    let (label, tint) = match step.status {
                        ChainStatus::Completed => ("Completed", Color::from_rgb(0.5, 0.83, 0.45)),
                        ChainStatus::InLog => ("In log", GOLD),
                        ChainStatus::Upcoming => ("Upcoming", MUTED),
                    };
                    view = view
                        .push(
                            text(joined([tr(label).into(), level(step.level)]))
                                .size(14)
                                .color(tint),
                        )
                        .push(text(or(step.name.clone(), || format!("#{}", step.id))));
                }
            }
            Self::Done(q) => {
                view = view.push(note(joined([
                    level(q.level),
                    zone_name(book, q.zone).into(),
                ])))
            }
            Self::Available(q) => {
                view = view.push(note(level(q.level.unwrap_or_default())));
                if let Some(name) = &q.giver_name {
                    view = view.push(text(name.clone()));
                }
                if let Some((x, y)) = q.x.zip(q.y) {
                    view = view.push(note(format!("{:.1}%, {:.1}%", x * 100., y * 100.)));
                }
            }
            Self::Zone(z) => {
                view = view.push(note(level(z.level)));
                if z.total > 0 {
                    view = view.push(progress_bar(0.0..=z.total as f32, z.done as f32).height(7));
                }
            }
        }
        if let Some(next) = self.follow(cursor, book) {
            let label = if next.page == Page::Completed {
                "Completed quests"
            } else {
                "Show chain"
            };
            view = view.push(confirm(badge, label, msg(Action::Book(next))));
        }
        view
    }
}

impl Cursor {
    pub(super) fn sync(&mut self, book: &Questie) {
        let set = book.header.as_ref().filter(|h| h.ok).map(|h| h.set);
        if self.set != set {
            *self = Self {
                page: self.page,
                set,
                ..Self::default()
            };
        }
    }

    pub(super) fn back(self) -> Option<Self> {
        let (page, index) = self.from?;
        Some(Self {
            page,
            index,
            from: self
                .zone
                .filter(|_| page == Page::Completed)
                .map(|(_, zone_index)| (Page::Zones, zone_index)),
            zone: self.zone.filter(|_| page == Page::Completed),
            ..self
        })
    }

    fn entries(self, book: &Questie) -> Vec<Entry<'_>> {
        let Some(h) = book
            .header
            .as_ref()
            .filter(|h| h.ok && !h.indexing && !h.failed)
        else {
            return vec![];
        };
        match self.page {
            Page::Chains => book
                .chains
                .values()
                .flatten()
                .map(|chain| Entry::Chain(chain))
                .collect(),
            Page::Completed => book
                .done
                .values()
                .flatten()
                .filter(|q| self.zone.is_none_or(|(id, _)| id == q.zone))
                .map(Entry::Done)
                .collect(),
            Page::Available => book
                .available
                .iter()
                .filter(|a| a.map == Some(h.here_map))
                .flat_map(|a| a.quests.iter())
                .map(Entry::Available)
                .collect(),
            Page::Zones => h.zones.iter().map(Entry::Zone).collect(),
        }
    }

    fn switch(self, page: Page) -> Self {
        Self {
            page,
            set: self.set,
            ..Self::default()
        }
    }

    pub(super) fn press(self, book: &Questie, button: PadButton) -> Action {
        use PadButton::*;
        let entries = self.entries(book);
        let index = self.index.min(entries.len().saturating_sub(1));
        match button {
            Left | Right => {
                let n = PAGES.iter().position(|(p, _)| *p == self.page).unwrap();
                Action::Book(
                    self.switch(
                        PAGES[moved(n, if button == Left { -1 } else { 1 }, PAGES.len())].0,
                    ),
                )
            }
            Up | Down => Action::Book(Self {
                index: moved(index, if button == Up { -1 } else { 1 }, entries.len()),
                ..self
            }),
            Accept => entries
                .get(index)
                .and_then(|e| e.follow(self, book))
                .map_or(Action::Idle, Action::Book),
            Back => Action::Idle,
        }
    }

    pub(super) fn reveal(self, book: &Questie) -> Task<Message> {
        let len = self
            .entries(book)
            .len()
            .saturating_sub(self.index / PAGE_SIZE * PAGE_SIZE)
            .min(PAGE_SIZE);
        reveal(self.index % PAGE_SIZE, len)
    }

    pub(super) fn view<'a>(
        self,
        book: &Questie,
        map: Option<u64>,
        badge: controller::Badge,
    ) -> Pane<'a> {
        let Some(h) = book.header.as_ref() else {
            return note(tr("Waiting for Questie")).into();
        };
        let tabs = row(PAGES.map(|(page, title)| {
            section_tab(
                tr(title),
                page == self.page,
                Action::Book(self.switch(page)),
            )
        }))
        .spacing(4);
        let page = column![tabs].spacing(6).height(Fill);
        let entries = self.entries(book);
        let visible = self.page != Page::Available || map.is_none_or(|m| m as i64 == h.here_map);
        let index = self.index.min(entries.len().saturating_sub(1));
        let Some(entry) = entries.get(index).filter(|_| visible) else {
            let label = if h.failed {
                "Questie could not read this character."
            } else if h.indexing {
                "Indexing Questie…"
            } else if !visible
                || (self.page == Page::Chains && book.chains.len() < h.chain_pages as usize)
                || (self.page == Page::Completed && book.done.len() < h.pages as usize)
            {
                "Waiting for Questie"
            } else {
                match self.page {
                    Page::Chains => "No quest chains yet.",
                    Page::Completed => "No completed quests here.",
                    Page::Available => "No available quests here.",
                    Page::Zones => "No zone progress yet.",
                }
            };
            return page.push(panel(note(tr(label)))).into();
        };
        let start = index / PAGE_SIZE * PAGE_SIZE;
        let mut list = column![].spacing(4);
        for (i, entry) in entries.iter().enumerate().skip(start).take(PAGE_SIZE) {
            list = list.push(press(
                choice_row(
                    heading(entry.title(book))
                        .size(18)
                        .color(if i == index { GOLD } else { INK }),
                    i == index,
                ),
                msg(Action::Book(if i == index {
                    entry
                        .follow(self, book)
                        .unwrap_or(Self { index: i, ..self })
                } else {
                    Self { index: i, ..self }
                })),
            ));
        }
        let mut footer = row![].spacing(8).align_y(iced::Alignment::Center);
        if start > 0 {
            footer = footer.push(tab(
                tr("Previous"),
                false,
                msg(Action::Book(Self {
                    index: start - 1,
                    ..self
                })),
            ));
        }
        footer = footer.push(note(format!("{} / {}", index + 1, entries.len())));
        if start + PAGE_SIZE < entries.len() {
            footer = footer.push(tab(
                tr("Next"),
                false,
                msg(Action::Book(Self {
                    index: start + PAGE_SIZE,
                    ..self
                })),
            ));
        }
        if let Some((zone, _)) = self.zone.filter(|_| self.page == Page::Completed) {
            footer = footer.push(note(zone_name(book, zone).to_owned()));
        }
        if self.page == Page::Available {
            footer = footer.push(note(h.here_name.clone().unwrap_or_default()));
        }
        page.push(
            row![
                column![list_scroll(list), footer].spacing(5).width(Fill),
                details(container(entry.detail(self, book, badge)).padding([10, 8]))
            ]
            .spacing(8)
            .height(Fill),
        )
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_back_restores_filtered_quest_then_the_original_zone() {
        let zone = QuestieZone {
            id: 47,
            done: 1,
            total: 3,
            level: 20,
            map: 47,
        };
        let done = DoneQuest {
            id: 101,
            name: String::new(),
            level: 20,
            zone: 47,
            chain: 1,
        };
        let mut book = Questie::default();
        book.chains.insert(1, vec![vec![]]);
        let zones = Cursor {
            page: Page::Zones,
            index: 3,
            ..Cursor::default()
        };
        let filtered = Entry::Zone(&zone).follow(zones, &book).unwrap();
        let chain = Entry::Done(&done).follow(filtered, &book).unwrap();
        let back = chain.back().unwrap();
        assert_eq!((back.page, back.zone), (Page::Completed, Some((47, 3))));
        let back = back.back().unwrap();
        assert_eq!((back.page, back.index, back.zone), (Page::Zones, 3, None));
        assert!(back.back().is_none());
    }
}

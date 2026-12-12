use super::*;
use crate::art::dungeons::{Atlas, Dungeon as Site};
use std::borrow::Cow;
use std::collections::HashSet;

fn norm(s: &str) -> String {
    let folded: String = s.trim().case_fold().collect();
    let name = folded.strip_prefix("the ").unwrap_or(&folded);
    glib::normalize(name, glib::NormalizeMode::Default)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

pub(super) fn same_name(a: &str, b: &str) -> bool {
    !a.is_empty() && (a == b || norm(a) == norm(b))
}

pub(super) fn killed(run: Option<&Dungeon>, name: &str) -> bool {
    run.is_some_and(|r| {
        r.kills
            .iter()
            .any(|k| k.name.as_deref().is_some_and(|n| same_name(n, name)))
    })
}

#[derive(Default)]
pub(super) struct Details<'a> {
    pub bosses: Vec<Cow<'a, JournalBoss>>,
    pub quests: Vec<Cow<'a, JournalQuest>>,
}

pub(super) struct Entry<'a> {
    pub name: &'a str,
    pub site: Option<&'a Site>,
    pub journal: Option<&'a JournalEntry>,
    pub here: bool,
}

impl<'a> Entry<'a> {
    pub fn levels(&self) -> [i64; 2] {
        let [low, high] = self.site.and_then(|d| d.levels).unwrap_or_default();
        [
            self.journal.filter(|e| e.low > 0).map_or(low, |e| e.low),
            self.journal.filter(|e| e.high > 0).map_or(high, |e| e.high),
        ]
    }

    pub fn run<'d>(&self, docs: &'d Docs) -> Option<&'d Dungeon> {
        docs.dungeon.as_ref().filter(|r| {
            r.instance
                && self.here
                && self.site.zip(r.id).map_or_else(
                    || r.name.as_deref().is_some_and(|n| same_name(n, self.name)),
                    |(site, id)| i64::from(site.map) == id,
                )
        })
    }

    pub fn page<'d>(&self, docs: &'d Docs) -> Option<&'d JournalPage> {
        docs.journal.page(self.journal?.key)
    }

    pub fn details<'d>(&self, docs: &'d Docs) -> Details<'d> {
        let mut page = Details::default();
        let mut ids = HashSet::new();
        if let Some(source) = self.page(docs) {
            page.bosses.extend(source.bosses.iter().map(Cow::Borrowed));
            page.quests.extend(
                source
                    .quests
                    .iter()
                    .filter(|q| q.id <= 0 || ids.insert(q.id))
                    .map(Cow::Borrowed),
            );
        }
        let Some(site) = self.site else { return page };
        let mut extra = std::mem::take(&mut page.bosses);
        for name in &site.bosses {
            let boss = extra
                .iter()
                .position(|b| same_name(name, &b.name))
                .map(|i| extra.remove(i))
                .unwrap_or_else(|| {
                    Cow::Owned(JournalBoss {
                        name: name.clone(),
                        ..Default::default()
                    })
                });
            page.bosses.push(boss);
        }
        page.bosses.extend(extra);
        if let Some(db) = &docs.questie.dungeons {
            let mut more: Vec<_> = site
                .areas
                .iter()
                .filter_map(|id| db.areas.get(&i64::from(*id)))
                .flatten()
                .filter(|q| q.id > 0 && ids.insert(q.id))
                .collect();
            more.sort_by_key(|q| (q.level, &q.name));
            page.quests.extend(more.into_iter().map(|q| {
                Cow::Owned(JournalQuest {
                    id: q.id,
                    name: q.name.clone(),
                    level: q.level,
                    ..JournalQuest::default()
                })
            }));
        }
        page
    }
}

pub(super) fn entries<'a>(docs: &'a Docs, atlas: &'a Atlas) -> Vec<Entry<'a>> {
    let run = docs.dungeon.as_ref().filter(|r| r.instance);
    let map = run.and_then(|r| u32::try_from(r.id?).ok());
    let header = docs.journal.header.as_ref().filter(|h| h.ok);
    let mut entries = Vec::new();
    let mut claimed = HashSet::new();
    let listed: Vec<_> = atlas
        .dungeons
        .iter()
        .filter(|d| !d.areas.is_empty() || Some(d.map) == map)
        .map(|site| (norm(&site.name), site))
        .collect();
    if let Some(header) = header {
        for journal in &header.dungeons {
            let name = norm(&journal.name);
            let site = listed
                .iter()
                .filter(|(n, _)| *n == name || n.len() >= 6 && name.starts_with(n))
                .max_by_key(|(n, _)| n.len())
                .map(|(_, site)| *site);
            if let Some(d) = site {
                claimed.insert(d.map);
            }
            entries.push(Entry {
                name: &journal.name,
                site,
                journal: Some(journal),
                here: false,
            });
        }
    }
    for (_, site) in listed {
        if !claimed.contains(&site.map) {
            entries.push(Entry {
                name: &site.name,
                site: Some(site),
                journal: None,
                here: false,
            });
        }
    }
    let reported = |e: &Entry| {
        header.is_some_and(|h| {
            h.why.as_deref() == Some("here") && e.journal.is_some_and(|j| j.key == h.current)
        })
    };
    let here = map
        .and_then(|id| {
            entries
                .iter()
                .enumerate()
                .filter(|(_, e)| e.site.is_some_and(|d| d.map == id))
                .max_by_key(|(_, e)| {
                    (
                        reported(e),
                        e.site.is_some_and(|d| same_name(e.name, &d.name)),
                    )
                })
                .map(|(i, _)| i)
        })
        .or_else(|| entries.iter().position(reported))
        .or_else(|| {
            run.filter(|r| matches!(r.kind.as_deref(), Some("party" | "raid")))
                .and_then(|r| {
                    entries.iter().position(|e| {
                        r.name
                            .as_deref()
                            .is_some_and(|name| same_name(name, e.name))
                    })
                })
        });
    if let Some(i) = here {
        entries[i].here = true
    }
    entries.sort_by_key(|e| {
        let [lo, hi] = e.levels();
        (lo <= 0, lo, hi, e.name)
    });
    entries
}

pub(super) fn find<'a, 'b>(list: &'b [Entry<'a>], name: &str) -> Option<&'b Entry<'a>> {
    list.iter()
        .find(|e| e.name == name)
        .or_else(|| list.iter().find(|e| e.site.is_some_and(|d| d.name == name)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::WorldLog;
    use std::io::Write;

    #[test]
    fn shared_journal_keeps_one_quest_and_opens_its_own_destination() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut reader = WorldLog::new(file.path().into());
        write!(
            file,
            "{}{}",
            include_str!("../../../../.agents/skills/verify-armada/fixtures/world.log"),
            include_str!("../../../../.agents/skills/verify-armada/fixtures/dungeon.log")
        )
        .unwrap();
        assert!(reader.poll());
        let world = &reader.world;
        let mut atlas = Atlas::default();
        atlas.dungeons.push(Site {
            map: 33,
            name: "The Tést Keep".into(),
            areas: vec![209, 10014],
            levels: Some([22, 30]),
            bosses: vec!["Rethilgore".into()],
            floors: Vec::new(),
        });
        let list = entries(&world.docs, &atlas);
        assert_eq!(list.len(), 2);
        let current = list.iter().find(|d| d.here).unwrap();
        let page = current.details(&world.docs);
        assert_eq!(current.site.unwrap().map, 33);
        assert_eq!(page.quests.len(), 2);
        assert_eq!(page.quests[1].name, "Open the Cellar");
        assert_eq!(
            page.quests[0].rewards[0].name.as_deref(),
            Some("Keeper's Torch")
        );
        assert_eq!(page.bosses.len(), 2);
        assert_eq!(
            page.bosses[0].items[0].name.as_deref(),
            Some("Moonstone Band")
        );
        assert!(killed(current.run(&world.docs), "Rethilgore"));
        let mut state = State::new(PathBuf::new());
        let mut quests = quests::State::default();
        for m in [
            Message::Open,
            Message::Section(Section::Quests),
            Message::Section(Section::Spot(202, "Find the Silver Key".into())),
        ] {
            let _ = state.update(m, world, &atlas, &mut quests, None);
        }
        let spot = state.spot(&world.docs).unwrap();
        assert_eq!(spot.world, Some((0, -100., 217.5)));
        assert_eq!((spot.map, spot.coordinates), (1429, (0.28, 0.53)));
        let _ = state.update(Message::Back, world, &atlas, &mut quests, None);
        assert!(
            matches!(&state.screen,Screen::Dungeon{name,section:Section::Quests} if name=="Test Keep")
        );
        let _ = state.update(Message::Back, world, &atlas, &mut quests, None);
        assert_eq!(state.screen, Screen::Index);
        let _ = state.update(Message::Back, world, &atlas, &mut quests, None);
        assert!(!state.is_open("map"));
    }
}

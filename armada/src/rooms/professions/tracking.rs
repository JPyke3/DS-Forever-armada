use super::*;
use crate::launch::{Settings, edit_profile};
use iced::widget::column;
use serde::{Deserialize, Serialize};
use std::{fs, io};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Target {
    Recipe(u32, u32),
}

#[derive(Serialize, Deserialize)]
struct Tracked {
    target: Target,
    data: Value,
}

#[derive(Default, Serialize, Deserialize)]
struct Tasks {
    entries: Vec<Tracked>,
    focused: bool,
}

pub(crate) struct Tracker {
    owner: String,
    tasks: Tasks,
    path: PathBuf,
    pub(super) error: Option<String>,
    last_quest: Option<u64>,
}

impl Default for Tracker {
    fn default() -> Self {
        Self {
            owner: String::new(),
            tasks: Tasks::default(),
            path: Settings::config_dir().join("tracked-tasks.json"),
            error: None,
            last_quest: None,
        }
    }
}

fn who(world: &World) -> &str {
    world.fields["professions"]["who"]
        .as_str()
        .unwrap_or("")
        .trim()
}

fn recipe_snapshot(r: &Value) -> Value {
    serde_json::json!({"name":r["name"],"id":r["id"],"icon":r["icon"],"reag":r["reag"],"cat":r["cat"]})
}

impl Tracker {
    pub(crate) fn sync(&mut self, world: &World) {
        let owner = who(world);
        let quests = &world.fields["quests"];
        let focus = quests["focus"].as_u64().filter(|id| *id > 0).or_else(|| {
            rows(&quests["list"], 100)
                .find(|q| q["focus"] == true)
                .and_then(|q| q["id"].as_u64())
        });
        if owner != self.owner {
            self.owner = owner.into();
            self.tasks = Tasks::default();
            self.error = None;
            if !owner.is_empty() {
                match fs::read(&self.path).and_then(|data| {
                    let mut profiles: HashMap<String, Tasks> = serde_json::from_slice(&data)?;
                    Ok(profiles.remove(owner).unwrap_or_default())
                }) {
                    Ok(tasks) => self.tasks = tasks,
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => self.error = Some(format!("Could not read tracked tasks. {err}")),
                }
            }
        } else if focus.is_some() && self.last_quest.is_some() && self.last_quest != focus {
            self.release();
        }
        self.last_quest = focus;
    }

    fn save(&mut self) {
        let result = fs::create_dir_all(self.path.parent().unwrap()).and_then(|_| {
            edit_profile(&self.path, |profiles| {
                profiles.insert(self.owner.clone(), serde_json::to_value(&self.tasks)?);
                Ok(())
            })
        });
        self.error = result
            .err()
            .map(|e| format!("Could not save tracked tasks. {e}"));
    }

    pub(crate) fn release(&mut self) {
        if std::mem::take(&mut self.tasks.focused) {
            self.save();
        }
    }

    fn contains(&self, key: Target) -> bool {
        self.tasks.entries.iter().any(|entry| entry.target == key)
    }

    pub(super) fn snapshot(&self, target: Target) -> Option<&Value> {
        self.tasks
            .entries
            .iter()
            .find(|entry| entry.target == target)
            .map(|entry| &entry.data)
    }

    pub(super) fn change(&mut self, world: &World, owner: &str, target: Target, on: bool) {
        if owner.is_empty()
            || owner != who(world)
            || owner != self.owner
            || self.contains(target) == on
        {
            return;
        }
        if on {
            let data = match target {
                Target::Recipe(id, rid) => {
                    let (book, _) = book(world, id);
                    let Some(r) = recipe(book, rid) else { return };
                    if book["who"] != owner || book["foreign"] == true {
                        return;
                    }
                    recipe_snapshot(r)
                }
            };
            self.tasks.entries.insert(0, Tracked { target, data });
            self.tasks.entries.truncate(10);
            self.tasks.focused = true;
        } else {
            if self.focus() == Some(target) {
                self.tasks.focused = false;
            }
            self.tasks.entries.retain(|entry| entry.target != target);
        }
        self.save();
    }

    pub(crate) fn focus(&self) -> Option<Target> {
        self.tasks
            .entries
            .first()
            .filter(|_| self.tasks.focused)
            .map(|entry| entry.target)
    }

    pub(super) fn toggle(&self, target: Target) -> Event {
        Event::Track(self.owner.clone(), target, !self.contains(target))
    }

    pub(super) fn button(&self, target: Target) -> Pane<'static> {
        let label = if self.contains(target) {
            "Untrack recipe"
        } else {
            "Track recipe"
        };
        let button = action(text(tr(label)).size(15), self.contains(target));
        if self.owner.is_empty() {
            button.into()
        } else {
            confirm_button(button, Message::Profession(self.toggle(target)))
        }
    }

    pub(crate) fn home(&self, world: &World) -> Option<(String, Vec<String>)> {
        let target = self.focus()?;
        if who(world) != self.owner {
            return None;
        }
        let entry = self.tasks.entries.first()?;
        match target {
            Target::Recipe(id, rid) => {
                let r = recipe(book(world, id).0, rid).unwrap_or(&entry.data);
                let mut lines = Vec::new();
                let mut can = None;
                for item in rows(&r["reag"], 32) {
                    let have = have(world, item);
                    let need = count(&item["need"]).unwrap_or(1).max(1);
                    lines.push(format!("{have}/{need} {}", word(&item["name"])));
                    can = Some(can.unwrap_or(u64::MAX).min(have / need));
                }
                if let Some(n) = can.filter(|&n| n > 0) {
                    lines.insert(0, format!("Can make {n}"));
                }
                Some((word(&r["name"]), lines))
            }
        }
    }

    pub(crate) fn list(&self) -> Option<Pane<'static>> {
        if self.tasks.entries.is_empty() {
            return None;
        }
        let mut list = column![].spacing(3);
        for entry in &self.tasks.entries {
            let key = entry.target;
            let open = Message::OpenTracked(self.owner.clone(), key);
            let untrack = Message::Profession(self.toggle(key));
            list = list.push(
                row![
                    press(
                        action(
                            text(word(&entry.data["name"])).size(16),
                            self.focus() == Some(key)
                        )
                        .width(Fill),
                        open
                    ),
                    confirm_button(action(text("Untrack").size(15), false), untrack)
                ]
                .spacing(4),
            );
        }
        Some(
            scrollable(list)
                .height(Length::Fixed(44. * self.tasks.entries.len().min(2) as f32))
                .into(),
        )
    }
}

impl State {
    pub(crate) fn can_open_tracked(&self, world: &World, owner: &str, key: Target) -> bool {
        let Target::Recipe(id, _) = key;
        world.in_world
            && owner == who(world)
            && owner == self.tracker.owner
            && self.tracker.contains(key)
            && line(world, id).is_some()
    }

    pub(crate) fn open_tracked(&mut self, world: &World, key: Target) {
        let Target::Recipe(id, rid) = key;
        self.update(Event::Page(Some(id)), world, None);
        self.recipe = Some(rid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn newest_recipe_wins_and_the_tracker_follows_bags_and_character() {
        let dir = tempfile::tempdir().unwrap();
        let new = || Tracker {
            path: dir.path().join("tasks.json"),
            ..Tracker::default()
        };
        let mut tracker = new();
        let mut w = World::default();
        w.fields = json!({"professions":{"who":"Test-Realm","open":165,"list":[{"id":165,"craft":true}]},"recipes":{"who":"Test-Realm","id":165,"r":[{"id":1,"name":"Belt"},{"id":2,"name":"Vest","reag":[{"item":12,"name":"Hide","need":2}]}]},"bags":{"items":[{"id":12,"count":6}]},"quests":{"focus":1}});
        tracker.sync(&w);
        tracker.change(&w, "Test-Realm", Target::Recipe(165, 1), true);
        tracker.change(&w, "Test-Realm", Target::Recipe(165, 2), true);
        assert_eq!(
            tracker.home(&w).unwrap(),
            ("Vest".into(), vec!["Can make 3".into(), "6/2 Hide".into()])
        );
        w.fields["recipes"] = Value::Null;
        w.fields["bags"]["items"][0]["count"] = json!(1);
        let mut restored = new();
        restored.sync(&w);
        assert_eq!(restored.home(&w).unwrap().1, ["1/2 Hide"]);
        w.fields["professions"]["who"] = json!("Other-Realm");
        restored.sync(&w);
        assert!(restored.home(&w).is_none());
        w.fields["professions"]["who"] = json!("Test-Realm");
        w.fields["quests"]["focus"] = json!(2);
        tracker.sync(&w);
        assert!(tracker.focus().is_none());
        assert!(tracker.contains(Target::Recipe(165, 2)));
        restored.sync(&w);
        restored.change(&w, "Test-Realm", Target::Recipe(165, 2), false);
        assert!(restored.focus().is_none());
        assert!(restored.contains(Target::Recipe(165, 1)));
    }
}

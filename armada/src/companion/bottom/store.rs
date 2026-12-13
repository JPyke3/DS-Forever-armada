use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

use super::{Defaults, Docks, Layout, LayoutChange, Preferences, Scene, Setting};
use crate::localization::tr_format;
use crate::rooms::chat;

type Document = Map<String, Value>;

const ICED_LAYOUT: &str = "iced_home_layout";

pub(super) struct Store {
    path: PathBuf,
    legacy: LegacyLayout,
    document: Document,
}

#[derive(Default)]
struct LegacyLayout {
    thin: Option<bool>,
    docked: Option<bool>,
}

pub(super) enum Edit<'a> {
    CastHint,
    Setting(Setting),
    Chat(&'a str, &'a chat::Preferences),
    Layout(Option<&'a str>, LayoutChange),
    ShowQuest(Option<&'a str>, Scene, bool),
    Tap(Option<&'a str>, Scene),
    Draft(Option<&'a str>, Layout, Layout),
    Classic(&'a str),
    Share(&'a str),
    Defaults(Defaults),
}

impl Store {
    pub(super) fn new(companion_settings: &Path) -> (Self, String) {
        let path = companion_settings.with_file_name("bottom-screen.json");
        let legacy = fs::read(companion_settings)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .map(|value| LegacyLayout {
                thin: value["thin_controller"].as_bool(),
                docked: value["dock_quest"].as_bool(),
            })
            .unwrap_or_default();
        let (mut document, feedback) = match read(&path) {
            Ok(document) => (document, String::new()),
            Err(error) => (
                Document::new(),
                tr_format(
                    "Could not read Bottom screen settings. {error}",
                    &[("error", &error)],
                ),
            ),
        };
        legacy.import(&mut document);
        (
            Self {
                path,
                legacy,
                document,
            },
            feedback,
        )
    }

    pub(super) fn cast_hinted(&self) -> bool {
        self.document
            .get("cast_edit_hinted")
            .is_some_and(|v| v == true)
    }

    pub(super) fn preferences(&self) -> Preferences {
        Preferences::decode(Preferences::default(), self.document.get("settings"))
    }

    pub(super) fn chat(&self, character: &str) -> chat::Preferences {
        decode_field(self.document.get("chat"), character).unwrap_or_default()
    }

    pub(super) fn layout(&self, character: Option<&str>) -> Layout {
        layout(&self.document, character)
    }

    pub(super) fn update(&mut self, edit: Edit<'_>) -> io::Result<()> {
        let directory = self.path.parent().expect("settings path has a directory");
        fs::create_dir_all(directory)?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.with_extension("lock"))?;
        lock.lock()?;
        let mut document = read(&self.path)?;
        self.legacy.import(&mut document);
        document.insert(ICED_LAYOUT.to_owned(), true.into());
        match edit {
            Edit::CastHint => {
                document.insert("cast_edit_hinted".into(), true.into());
            }
            Edit::Chat(character, prefs) => {
                object(&mut document, "chat")
                    .insert(character.into(), Value::Object(encode(prefs)));
            }
            Edit::Setting(setting) => {
                let mut prefs =
                    Preferences::decode(Preferences::default(), document.get("settings"));
                setting.apply(&mut prefs);
                let entry = object(&mut document, "settings");
                let key = setting.key();
                let saved = encode(&prefs);
                entry.insert(key.into(), saved[key].clone());
            }
            Edit::Layout(character, change) => {
                let mut current = layout(&document, character);
                change.apply(&mut current);
                save_layout(&mut document, character, current);
            }
            Edit::ShowQuest(character, scene, visible) => {
                let mut current = layout(&document, character);
                current.show_quest(scene, visible);
                save_layout(&mut document, character, current);
            }
            Edit::Tap(character, scene) => {
                let mut current = layout(&document, character);
                let mut docks = current.docks(scene);
                docks.tap();
                current.set_docks(scene, docks);
                save_layout(&mut document, character, current);
            }
            Edit::Draft(character, initial, draft) => {
                let current = layout(&document, character);
                save_layout(
                    &mut document,
                    character,
                    merge_draft(current, initial, draft),
                );
            }
            Edit::Classic(character) => {
                let classic = layout(&document, Some(character)).classic();
                save_layout(&mut document, Some(character), classic);
            }
            Edit::Share(character) => {
                let shared = layout(&document, Some(character));
                save_layout(&mut document, None, shared);
                document.remove("characters");
            }
            Edit::Defaults(scope) => {
                if scope.layouts() {
                    for key in ["default_home", "characters"] {
                        document.remove(key);
                    }
                }
                if scope.settings()
                    && let Some(settings) =
                        document.get_mut("settings").and_then(Value::as_object_mut)
                {
                    let defaults = encode(&Preferences::default());
                    settings.retain(|key, _| !defaults.contains_key(key));
                }
            }
        }
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(&mut file, &document)?;
        file.write_all(b"\n")?;
        file.as_file().sync_all()?;
        file.persist(&self.path)?;
        self.document = document;
        Ok(())
    }
}

impl LegacyLayout {
    fn import(&self, document: &mut Document) {
        if document.contains_key(ICED_LAYOUT) || (self.thin.is_none() && self.docked.is_none()) {
            return;
        }
        let saved = object(document, "default_home");
        if let Some(thin) = self.thin {
            saved.insert(
                "rest".into(),
                if thin { "Thin row" } else { "Diamonds" }.into(),
            );
        }
        if let Some(docked) = self.docked {
            // The Iced preview could not represent a hidden GTK quest.
            if docked || saved.get("quest").and_then(Value::as_str) != Some("Off") {
                saved.insert(
                    "quest".into(),
                    if docked { "Above chat" } else { "On map" }.into(),
                );
            }
        }
    }
}

fn read(path: &Path) -> io::Result<Document> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(Into::into),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Document::new()),
        Err(error) => Err(error),
    }
}

fn layout(document: &Document, character: Option<&str>) -> Layout {
    let default = Layout::decode(Layout::default(), document.get("default_home"));
    let saved = character.and_then(|key| document.get("characters")?.get(key));
    Layout::decode(default, saved)
}

fn merge_draft(current: Layout, initial: Layout, draft: Layout) -> Layout {
    if current == initial {
        return draft;
    }
    fn changes<T: Serialize>(before: T, after: T) -> Value {
        let before = encode(&before);
        let mut patch = encode(&after);
        patch.retain(|key, value| before[key] != *value);
        Value::Object(patch)
    }

    let mut merged = Layout::decode(current, Some(&changes(initial, draft)));
    // A Rest edit also snapshots inherited scenes. Only apply edits to their effective fields.
    for (scene, page) in [
        (Scene::Combat, &mut merged.combat_docks),
        (Scene::Party, &mut merged.party_docks),
    ] {
        if let Some(docks) = page {
            let patch = changes(initial.docks(scene), draft.docks(scene));
            *docks = Docks::decode(current.docks(scene), Some(&patch));
        }
    }
    merged
}

fn save_layout(document: &mut Document, character: Option<&str>, layout: Layout) {
    let entry = match character {
        Some(key) => object(object(document, "characters"), key),
        None => object(document, "default_home"),
    };
    entry.extend(encode(&layout));
}

fn object<'a>(parent: &'a mut Document, key: &str) -> &'a mut Document {
    let value = parent.entry(key).or_insert(Value::Null);
    if !value.is_object() {
        *value = Value::Object(Document::new());
    }
    value.as_object_mut().unwrap()
}

pub(super) fn decode_field<T: DeserializeOwned>(record: Option<&Value>, key: &str) -> Option<T> {
    T::deserialize(record?.get(key)?).ok()
}

fn encode(record: &impl Serialize) -> Document {
    let Value::Object(document) = serde_json::to_value(record).expect("Bottom settings serialize")
    else {
        unreachable!("Bottom settings are objects");
    };
    document
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::companion::bottom::{Belt, CardLook, CardSize, Combat, Quest, Rest};
    use serde_json::json;

    #[test]
    fn saved_docks_survive_visibility_changes_without_moving_other_scenes() {
        use super::super::{Pane, PartyDock, Side};
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("companion-settings.json");
        let profile = json!({
            "default_home": {
                "bag_dock": "Map", "chat_side": "Left", "quest": "On map", "rest": "Thin row",
                "belt": "Split", "xp_bar": false, "combat": "Same size",
                "combat_docks": {"quest": "Off", "bag_dock": "Chat"},
                "party_docks": {"quest": "Under party", "party_dock": "BelowMap", "chat_side": "Right"}
            }
        });
        fs::write(
            path.with_file_name("bottom-screen.json"),
            profile.to_string(),
        )
        .unwrap();
        let (mut store, _) = Store::new(&path);
        let original = store.layout(None);
        assert_eq!(original.rest, Rest::Thin);
        assert_eq!(original.belt, Belt::Split);
        assert!(!original.xp_bar);
        assert_eq!(original.combat, Combat::SameSize);
        assert_eq!(original.docks(Scene::Rest).bag_dock, Some(Pane::Map));
        assert_eq!(original.docks(Scene::Combat).quest, Quest::Off);
        assert_eq!(original.docks(Scene::Combat).bag_dock, Some(Pane::Chat));
        assert_eq!(original.docks(Scene::Party).party_dock, PartyDock::BelowMap);
        assert_eq!(original.docks(Scene::Party).chat_side, Side::Right);
        store
            .update(Edit::ShowQuest(Some("one"), Scene::Combat, true))
            .unwrap();
        let (store, _) = Store::new(&path);
        let saved = store.layout(Some("one"));
        assert_eq!(saved.docks(Scene::Combat).quest, Quest::Map);
        assert_eq!(saved.docks(Scene::Combat).bag_dock, Some(Pane::Chat));
        assert_eq!(saved.docks(Scene::Party), original.docks(Scene::Party));
        assert_eq!(saved.rest_docks, original.rest_docks);
        assert_eq!(store.layout(Some("two")), original);
        assert!(store.preferences().bags);
    }

    #[test]
    fn wings_renderer_is_global_but_top_combat_and_cast_are_per_character() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("companion-settings.json");
        let (mut store, _) = Store::new(&path);
        assert!(store.preferences().app_wings);
        store
            .update(Edit::Setting(Setting::AppWings(false)))
            .unwrap();
        for change in [
            LayoutChange::Combat(Combat::Top),
            LayoutChange::CastTop(true),
        ] {
            store.update(Edit::Layout(Some("one"), change)).unwrap();
        }
        let (saved, _) = Store::new(&path);
        assert!(!saved.preferences().app_wings);
        assert_eq!(saved.layout(Some("one")).combat, Combat::Top);
        assert!(saved.layout(Some("one")).cast_top);
        assert_eq!(saved.layout(Some("two")).combat, Combat::Grow);
        assert!(!saved.layout(Some("two")).cast_top);
    }

    #[test]
    fn chat_choices_survive_a_restart_only_for_their_character() {
        use crate::world::chat::Channel;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("companion-settings.json");
        let (mut store, _) = Store::new(&path);
        let prefs = chat::Preferences {
            tab: Some(Channel::Guild),
            hidden: ["loot".to_owned()].into(),
            talk: Channel::Named("Trade".into()),
        };
        store.update(Edit::Chat("player-realm", &prefs)).unwrap();
        let (store, _) = Store::new(&path);
        assert!(store.chat("player-realm") == prefs);
        assert!(store.chat("player-other") == chat::Preferences::default());
    }

    #[test]
    fn old_layouts_keep_their_places_and_taps_survive_reload_per_character_and_scene() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("companion-settings.json");
        let file = path.with_file_name("bottom-screen.json");
        fs::write(
            &file,
            json!({
                "default_home": {"quest":"Off"},
                "characters": {
                    "one": {"quest":"Above chat", "other": 42},
                    "two": {"quest":"On map", "card_size":"S"},
                }
            })
            .to_string(),
        )
        .unwrap();
        let (mut store, _) = Store::new(&path);
        let character = Some("one");
        let original = store.layout(character).docks(Scene::Rest);
        assert_eq!(original.quest, Quest::Chat);
        assert_eq!(original.look(), CardLook::Full);
        for (size, look) in [
            (CardSize::Small, CardLook::Name),
            (CardSize::Small, CardLook::Line),
            (CardSize::Medium, CardLook::Full),
        ] {
            store.update(Edit::Tap(character, Scene::Rest)).unwrap();
            (store, _) = Store::new(&path);
            let saved = store.layout(character);
            let docks = saved.docks(Scene::Rest);
            assert_eq!(
                (docks.quest, docks.card_size, docks.look()),
                (Quest::Chat, size, look)
            );
            assert_eq!(saved.docks(Scene::Party), original);
            assert_eq!(saved.docks(Scene::Combat), original);
        }
        assert_eq!(read(&file).unwrap()["characters"]["one"]["other"], 42);
        assert_eq!(store.layout(Some("two")).rest_docks.look(), CardLook::Line);
        assert_eq!(store.layout(None).rest_docks.quest, Quest::Off);

        let initial = store.layout(character);
        let mut draft = initial;
        draft.set_docks(
            Scene::Party,
            Docks {
                quest: Quest::UnderParty,
                card_size: CardSize::Large,
                ..original
            },
        );
        store
            .update(Edit::Draft(character, initial, draft))
            .unwrap();
        store.update(Edit::Tap(character, Scene::Party)).unwrap();
        (store, _) = Store::new(&path);
        assert_eq!(store.layout(character), draft);
        store.update(Edit::Share("one")).unwrap();
        assert_eq!(store.layout(Some("two")), draft);
        store.update(Edit::Classic("one")).unwrap();
        assert_eq!(
            store.layout(character).docks(Scene::Party),
            Layout::default().rest_docks
        );
    }

    #[test]
    fn visibility_draft_preserves_concurrent_single_screen_card_edits() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("companion-settings.json");
        let (mut store, _) = Store::new(&path);
        let (mut concurrent, _) = Store::new(&path);
        let character = Some("eira-realm");
        let initial = store.layout(character);
        let mut draft = initial;
        draft.show_quest(Scene::Rest, false);
        draft.show_quest(Scene::Combat, false);
        for scene in [Scene::Combat, Scene::Party] {
            concurrent.update(Edit::Tap(character, scene)).unwrap();
        }
        store
            .update(Edit::Draft(character, initial, draft))
            .unwrap();
        let saved = store.layout(character);
        assert_eq!(saved.docks(Scene::Rest).quest, Quest::Off);
        assert_eq!(saved.docks(Scene::Combat).quest, Quest::Off);
        assert_eq!(saved.docks(Scene::Combat).look(), CardLook::Name);
        assert_eq!(saved.docks(Scene::Party).quest, Quest::Map);
        assert_eq!(saved.docks(Scene::Party).look(), CardLook::Name);
    }

    #[test]
    fn gtk_fields_fall_back_individually_and_iced_preview_choices_migrate_once() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("companion-settings.json");
        let bottom = path.with_file_name("bottom-screen.json");
        fs::write(&path, r#"{"thin_controller":true,"dock_quest":false}"#).unwrap();
        fs::write(
            &bottom,
            serde_json::to_vec(&json!({
                "default_home": {"quest":"Off","combat":"Same size"},
                "settings": {"gold":false,"rank_badges":true,"indoors":9999},
                "characters": {"eira-realm": {"xp_bar":false,"quest":"garbage"}},
                "top_screen": {"minimap":"hide"}
            }))
            .unwrap(),
        )
        .unwrap();
        let (mut store, error) = Store::new(&path);
        assert!(error.is_empty());
        assert_eq!(store.layout(None).rest, Rest::Thin);
        let character = store.layout(Some("eira-realm"));
        assert_eq!(character.rest_docks.quest, Quest::Off);
        assert_eq!(character.combat, Combat::SameSize);
        assert!(!character.xp_bar);
        assert!(!store.preferences().gold);
        assert_eq!(store.preferences().indoors.yards(), 60);
        store
            .update(Edit::Layout(None, LayoutChange::Rest(Rest::Diamonds)))
            .unwrap();
        let (mut store, _) = Store::new(&path);
        assert_eq!(store.layout(None).rest, Rest::Diamonds);
        store.update(Edit::Defaults(Defaults::Everything)).unwrap();
        let actual = read(&bottom).unwrap();
        assert_eq!(actual["top_screen"]["minimap"], "hide");
        assert_eq!(actual["settings"]["rank_badges"], true);
    }

    #[test]
    fn each_reset_scope_clears_only_its_own_records() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("companion-settings.json");
        let bottom = path.with_file_name("bottom-screen.json");
        let write = || {
            fs::write(
                &bottom,
                serde_json::to_vec(&json!({
                    "default_home": {"quest":"Off"},
                    "settings": {"gold":false},
                    "characters": {"eira-realm": {"xp_bar":false}}
                }))
                .unwrap(),
            )
            .unwrap();
        };

        write();
        let (mut store, _) = Store::new(&path);
        store.update(Edit::Defaults(Defaults::Layouts)).unwrap();
        assert_eq!(store.layout(None).rest_docks.quest, Quest::Map);
        assert!(store.layout(Some("eira-realm")).xp_bar);
        assert!(!store.preferences().gold, "a layouts reset keeps the flags");

        write();
        let (mut store, _) = Store::new(&path);
        store.update(Edit::Defaults(Defaults::Settings)).unwrap();
        assert_eq!(store.layout(None).rest_docks.quest, Quest::Off);
        assert!(!store.layout(Some("eira-realm")).xp_bar);
        assert!(
            store.preferences().gold,
            "a settings reset clears the flags"
        );
    }

    #[test]
    fn classic_and_share_follow_the_character_and_draft_keeps_unedited_fields() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("companion-settings.json");
        let (mut store, _) = Store::new(&path);
        let (mut concurrent, _) = Store::new(&path);
        let character = Some("eira-realm");
        let initial = store.layout(character);
        let draft = Layout {
            belt: Belt::Split,
            xp_bar: false,
            ..initial
        };
        concurrent
            .update(Edit::Layout(
                character,
                LayoutChange::Combat(Combat::SameSize),
            ))
            .unwrap();
        store
            .update(Edit::Draft(character, initial, draft))
            .unwrap();
        assert_eq!(store.layout(character).combat, Combat::SameSize);
        assert!(!store.layout(character).xp_bar);
        assert!(store.layout(Some("other-realm")).xp_bar);
        store.update(Edit::Classic(character.unwrap())).unwrap();
        assert_eq!(store.layout(character).belt, Belt::Split);
        assert!(store.layout(character).xp_bar);
        store.update(Edit::Share(character.unwrap())).unwrap();
        assert_eq!(store.layout(Some("other-realm")), store.layout(character));
        assert_eq!(store.layout(None).combat, Combat::SameSize);
    }
}

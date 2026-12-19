//! Frame limit vs Forever Smart Graphics, from DS Forever `SmartGraphics.kt` at
//! `91c027c060e8` (the 2026-12-03 rule: only the frame limit, and only while
//! smart mode is on). Render size is not a launcher setting here. Low-memory
//! graphics still apply.

use std::{fs, path::Path, sync::LazyLock};

use regex::bytes::Regex;
use serde_json::{Map, Value};

const FOLDER: &str = "ForeverSmartGraphics";

static ADDON_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?im-u)^(?:\xEF\xBB\xBF)?[ \t]*(ForeverSmartGraphics)[ \t]*:[ \t]*(enabled|disabled)[ \t]*\r?$",
    )
    .unwrap()
});

/// The add-on's `on` from a fresh hub document. `i` 1 means it is loaded.
pub(crate) fn smart_mode_seen(doc: &Map<String, Value>) -> Option<bool> {
    if doc.get("type").and_then(Value::as_str) != Some("fsg")
        || doc.get("i").and_then(Value::as_u64) != Some(1)
    {
        return None;
    }
    match doc.get("on").and_then(Value::as_u64) {
        Some(1) => Some(true),
        Some(0) => Some(false),
        _ => None,
    }
}

/// In charge and smart mode on. A folder the game's add-on list does not name
/// stays in charge (the game's default is on). Every naming file saying
/// disabled takes it out of charge. Smart mode never seen is the add-on's
/// own default, off.
pub(crate) fn frame_limit_aside(flavor: &Path, smart_on: bool) -> bool {
    smart_on && present(flavor) && listed_enabled(flavor) != Some(false)
}

fn present(flavor: &Path) -> bool {
    let addons = flavor.join("Interface/AddOns");
    let Ok(folders) = addons.read_dir() else {
        return false;
    };
    folders.flatten().any(|folder| {
        folder.file_name().eq_ignore_ascii_case(FOLDER)
            && folder.file_type().is_ok_and(|info| info.is_dir())
            && folder.path().read_dir().is_ok_and(|entries| {
                entries.flatten().any(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .ends_with(".toc")
                        && entry.file_type().is_ok_and(|info| info.is_file())
                })
            })
    })
}

/// `Some(true)` when any `AddOns.txt` enables the folder, `Some(false)` when
/// every file that names it disables it, `None` when none names it.
fn listed_enabled(flavor: &Path) -> Option<bool> {
    let accounts = flavor.join("WTF/Account");
    if !accounts.symlink_metadata().is_ok_and(|info| info.is_dir()) {
        return None;
    }
    let mut saw = false;
    let mut enabled = false;
    let mut lists = Vec::new();
    for account in child_dirs(&accounts) {
        lists.push(account.join("AddOns.txt"));
        for realm in child_dirs(&account) {
            for character in child_dirs(&realm) {
                lists.push(character.join("AddOns.txt"));
            }
        }
    }
    for path in lists {
        if !path.symlink_metadata().is_ok_and(|info| info.is_file()) {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        for found in ADDON_LINE.captures_iter(&bytes) {
            saw = true;
            if found[2].eq_ignore_ascii_case(b"enabled") {
                enabled = true;
            }
        }
    }
    if enabled {
        Some(true)
    } else if saw {
        Some(false)
    } else {
        None
    }
}

fn child_dirs(root: &Path) -> Vec<std::path::PathBuf> {
    let Ok(entries) = root.read_dir() else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| !entry.file_name().eq_ignore_ascii_case("SavedVariables"))
        .map(|entry| entry.path())
        .filter(|path| path.symlink_metadata().is_ok_and(|info| info.is_dir()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> std::path::PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("dsf-smart-{}-{number}", std::process::id()));
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn smart_mode_comes_only_from_a_loaded_fsg_document() {
        let mut doc = Map::new();
        assert_eq!(smart_mode_seen(&doc), None);
        doc.insert("type".into(), "fsg".into());
        doc.insert("i".into(), 0.into());
        doc.insert("on".into(), 1.into());
        assert_eq!(smart_mode_seen(&doc), None);
        doc.insert("i".into(), 1.into());
        assert_eq!(smart_mode_seen(&doc), Some(true));
        doc.insert("on".into(), 0.into());
        assert_eq!(smart_mode_seen(&doc), Some(false));
        doc.insert("on".into(), 2.into());
        assert_eq!(smart_mode_seen(&doc), None);
    }

    #[test]
    fn the_frame_limit_steps_aside_only_while_smart_mode_is_on() {
        let root = scratch();
        let flavor = root.join("_forever_");
        let addon = flavor.join("Interface/AddOns/ForeverSmartGraphics");
        fs::create_dir_all(&addon).unwrap();
        assert!(!frame_limit_aside(&flavor, true));
        fs::write(
            addon.join("ForeverSmartGraphics.toc"),
            b"## Interface: 11507\n",
        )
        .unwrap();
        assert!(!frame_limit_aside(&flavor, false));
        assert!(frame_limit_aside(&flavor, true));

        let account = flavor.join("WTF/Account/Player");
        fs::create_dir_all(&account).unwrap();
        fs::write(
            account.join("AddOns.txt"),
            b"ForeverSmartGraphics: disabled\r\n",
        )
        .unwrap();
        assert!(!frame_limit_aside(&flavor, true));

        let hero = account.join("Realm/Hero");
        fs::create_dir_all(&hero).unwrap();
        fs::write(
            hero.join("AddOns.txt"),
            "\u{feff}foreversmartgraphics: enabled\n",
        )
        .unwrap();
        assert!(frame_limit_aside(&flavor, true));
        let _ = fs::remove_dir_all(root);
    }
}

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, DirEntry, OpenOptions},
    io::{self, Read},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::LazyLock,
};

use glib::{ChecksumType, compute_checksum_for_data};
use regex::bytes::{Captures, Regex};

use super::{
    CHINA_SIGN_IN, Game, GameResolution, LaunchPreferences, Region, atomic_write, edit_profile,
    game_config,
};
use crate::dependencies::{Options, SPOKEN};
use game_config::{ResolutionJournal, append};

const CONFIG: &str = "WTF/Config.wtf";
const TEXTURE_JOURNAL: &str = "WTF/.armada-low-memory-graphics.json";
const RESOLUTION_JOURNAL: &str = "WTF/.armada-game-resolution.json";
const ADDONS: &str = "Interface/AddOns";

static PORTAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?im-u)^((?:\xEF\xBB\xBF)?[ \t]*SET[ \t]+portal[ \t]+)("[^"\r\n]*"|[^" \t\r\n]+)"#,
    )
    .unwrap()
});

fn china_portal(config: &[u8]) -> bool {
    PORTAL.captures_iter(config).any(|entry| {
        entry[2].eq_ignore_ascii_case(b"cn") || entry[2].eq_ignore_ascii_case(b"\"cn\"")
    })
}

pub(super) fn has_china_portal(game: &Game) -> io::Result<bool> {
    Ok(read_existing(game.flavor(), Path::new(CONFIG))?
        .is_some_and(|(bytes, _)| china_portal(&bytes)))
}

pub(crate) fn prepare_for_launch(
    assets: &Path,
    game: &Game,
    region: &str,
    region_selected: bool,
    profile_path: &Path,
    enhancements: bool,
) -> Result<LaunchPreferences, String> {
    edit_profile(profile_path, |profile| {
        let preferences =
            LaunchPreferences::from_profile(profile, &game.root, false).unwrap_or_default();
        prepare(
            assets,
            game,
            region,
            region_selected,
            preferences,
            enhancements.then(|| {
                Options::read(&profile_path.with_file_name("addon-options.json")).unwrap_or_else(
                    |error| {
                        eprintln!("Using default add-on options. {error}");
                        Options::default()
                    },
                )
            }),
        )?;
        let mut preferences = preferences;
        preferences.update_smart_frame_limit(
            game,
            enhancements
                && preferences.frame_limit.is_some()
                && profile
                    .get("smart_mode")
                    .and_then(serde_json::Value::as_bool)
                    == Some(true),
        );
        if preferences.apply_fidelityfx {
            profile.remove("apply_fidelityfx");
        }
        Ok(preferences)
    })
    .map_err(|error| format!("Could not prepare the game files. {error}"))
}

pub(super) fn prepare(
    assets: &Path,
    game: &Game,
    region: &str,
    region_selected: bool,
    preferences: LaunchPreferences,
    options: Option<Options>,
) -> io::Result<()> {
    let enhancements = options.is_some();
    let region = Region::parse(region).map_err(invalid)?;
    let manifest = bundled_manifest(assets)?;
    let managed = manifest
        .keys()
        .filter(|relative| {
            relative
                .extension()
                .is_some_and(|extension| extension == "toc")
        })
        .map(|relative| relative.iter().next().unwrap().to_str().unwrap().to_owned())
        .collect();
    let files = if let Some(options) = options {
        let mut files = bundled_files(assets, manifest)?;
        if let Some((_, data)) = files
            .iter_mut()
            .find(|(name, _)| name == Path::new("WowCompanionInteract/SpokenOptions.lua"))
        {
            let close = options.get(&SPOKEN, &SPOKEN.options[0]);
            let accept = options.get(&SPOKEN, &SPOKEN.options[1]);
            *data = format!("local _, options = ...\noptions.spoken = {{ close = {close}, accept = {accept} }}\n").into_bytes();
        }
        Some(files)
    } else {
        None
    };
    let mut changes = Vec::new();
    let config_path = PathBuf::from(CONFIG);
    let current = read_existing(game.flavor(), &config_path)?;
    let saved_resolution = read_existing(game.flavor(), Path::new(RESOLUTION_JOURNAL))?
        .map(|(data, mode)| ResolutionJournal::read(&data).map(|journal| (journal, mode)))
        .transpose()?;
    let updated = configure(
        current.as_ref().map_or(&[], |(data, _)| data),
        game,
        region,
        region_selected,
        enhancements,
        preferences.game_resolution.is_none() && saved_resolution.is_none(),
    );
    if game.product == "wowf" && china_portal(&updated) {
        return Err(invalid(CHINA_SIGN_IN));
    }
    let recovery = PathBuf::from(TEXTURE_JOURNAL);
    let saved = read_existing(game.flavor(), &recovery)?;
    let update = game_config::prepare(
        &updated,
        saved.as_ref().map(|(data, _)| data.as_slice()),
        preferences,
    )?;
    let saved_mode = saved.as_ref().map(|(_, mode)| *mode);
    if let Some(record) = update.journal_before {
        changes.push((recovery.clone(), record, saved_mode));
    }
    push_change(&mut changes, config_path, current, update.bytes);
    if let Some(record) = update.journal_after {
        changes.push((recovery.clone(), record, saved_mode));
    }

    let flavor_info = PathBuf::from(".flavor.info");
    if read_existing(game.flavor(), &flavor_info)?.is_none() {
        let wanted = format!("Product Flavor!STRING:0\n{}\n", game.product);
        changes.push((flavor_info, wanted.into_bytes(), None));
    }

    crate::dependencies::reconcile_launch_addons(game.flavor(), &managed, enhancements).map_err(
        |error| {
            io::Error::new(
                error.kind(),
                format!(
                    "Could not prepare add-ons in {}. {error}",
                    game.flavor().join("Interface").display()
                ),
            )
        },
    )?;

    if let Some(files) = files {
        for (relative, wanted) in files {
            let path = Path::new(ADDONS).join(relative);
            let current = read_existing(game.flavor(), &path)?;
            push_change(&mut changes, path, current, wanted);
        }
        for path in addon_lists(game.flavor())? {
            if path.is_symlink() {
                continue;
            }
            let path = path.strip_prefix(game.flavor()).unwrap().to_path_buf();
            let current = read_existing(game.flavor(), &path)?;
            if let Some((data, _)) = current.as_ref() {
                let updated = enable_addons(data, &managed);
                push_change(&mut changes, path, current, updated);
            }
        }
    }

    for (relative, data, mode) in changes {
        let path = game.flavor().join(relative);
        fs::create_dir_all(path.parent().unwrap())?;
        atomic_write(&path, &data, mode)?;
    }
    if saved.is_some() && !preferences.low_memory_graphics {
        fs::remove_file(game.flavor().join(recovery))?;
    }
    prepare_resolution(
        game.flavor(),
        preferences.game_resolution.unwrap_or_default(),
        saved_resolution,
    )?;
    Ok(())
}

fn prepare_resolution(
    flavor: &Path,
    resolution: GameResolution,
    saved: Option<(ResolutionJournal, u32)>,
) -> io::Result<()> {
    if saved.is_none() && resolution == GameResolution::Default {
        return Ok(());
    }
    let (mut config, mode) = read_existing(flavor, Path::new(CONFIG))?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Config.wtf disappeared."))?;
    if saved
        .as_ref()
        .is_some_and(|(journal, _)| journal.is_current(&config, resolution))
    {
        return Ok(());
    }
    let config_path = flavor.join(CONFIG);
    let journal_path = flavor.join(RESOLUTION_JOURNAL);
    let directory = fs::File::open(config_path.parent().unwrap())?;
    let write = |path: &Path, bytes: &[u8], mode| {
        atomic_write(path, bytes, mode)?;
        directory.sync_all()
    };
    if let Some((mut journal, journal_mode)) = saved {
        let restored = journal.restore(&config)?;
        if restored != config {
            write(&journal_path, &journal.mark_pending()?, Some(journal_mode))?;
            write(&config_path, &restored, Some(mode))?;
            config = restored;
        }
        fs::remove_file(&journal_path)?;
        directory.sync_all()?;
    }
    if let Some((mut journal, wanted)) = ResolutionJournal::apply(&config, resolution) {
        write(&journal_path, &journal.mark_pending()?, None)?;
        write(&config_path, &wanted, Some(mode))?;
        write(&journal_path, &journal.mark_applied()?, None)?;
    }
    Ok(())
}

fn bundled_manifest(assets: &Path) -> io::Result<BTreeMap<PathBuf, String>> {
    let manifest = fs::read_to_string(assets.join("manifest.txt"))?;
    if !manifest.is_ascii() {
        return Err(invalid("The bundled add-on manifest must be ASCII."));
    }
    let mut lines = manifest.lines();
    let set = lines.next().and_then(|line| line.strip_prefix("set "));
    if !set.is_some_and(|set| !set.is_empty() && set.bytes().all(|byte| byte.is_ascii_digit())) {
        return Err(invalid(
            "The bundled add-on manifest has no valid set header.",
        ));
    }
    let mut files = BTreeMap::new();
    for line in lines.filter(|line| !line.is_empty()) {
        let (digest, name) = line
            .split_once("  ")
            .ok_or_else(|| invalid("Invalid bundled add-on entry."))?;
        if digest.len() != 32
            || !digest.bytes().all(|byte| byte.is_ascii_hexdigit())
            || name.contains(['\\', ':', '\0'])
            || !name.contains('/')
            || name
                .split('/')
                .any(|component| matches!(component, "" | "." | ".."))
        {
            return Err(invalid("Invalid bundled add-on entry."));
        }
        if files
            .insert(PathBuf::from(name), digest.to_owned())
            .is_some()
        {
            return Err(invalid(format!("Duplicate bundled add-on file {name}.")));
        }
    }
    if files.is_empty() {
        return Err(invalid("The bundled add-on manifest has no files."));
    }
    Ok(files)
}

fn bundled_files(
    assets: &Path,
    manifest: BTreeMap<PathBuf, String>,
) -> io::Result<Vec<(PathBuf, Vec<u8>)>> {
    manifest
        .into_iter()
        .map(|(relative, digest)| {
            let data = fs::read(assets.join("addons").join(&relative))?;
            if !compute_checksum_for_data(ChecksumType::Md5, &data)
                .is_some_and(|actual| actual.as_str().eq_ignore_ascii_case(&digest))
            {
                return Err(invalid(format!(
                    "Bundled add-on checksum mismatch for {}.",
                    relative.display()
                )));
            }
            Ok((relative, data))
        })
        .collect()
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn read_existing(flavor: &Path, relative: &Path) -> io::Result<Option<(Vec<u8>, u32)>> {
    let mut path = flavor.to_path_buf();
    for parent in relative.parent().unwrap().iter() {
        path.push(parent);
        match path.symlink_metadata() {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => {
                return Err(invalid(format!(
                    "Expected a real directory at {}.",
                    path.display()
                )));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        }
    }
    path.push(relative.file_name().unwrap());
    match path.symlink_metadata() {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(invalid(format!(
                "Expected a regular file at {}.",
                path.display()
            )));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(invalid(format!(
            "Expected a regular file at {}.",
            path.display()
        )));
    }
    let mut data = Vec::new();
    file.read_to_end(&mut data)?;
    Ok(Some((data, metadata.permissions().mode() & 0o7777)))
}

fn push_change(
    changes: &mut Vec<(PathBuf, Vec<u8>, Option<u32>)>,
    path: PathBuf,
    current: Option<(Vec<u8>, u32)>,
    wanted: Vec<u8>,
) {
    if !current.as_ref().is_some_and(|(data, _)| *data == wanted) {
        changes.push((path, wanted, current.map(|(_, mode)| mode)));
    }
}

fn addon_lists(flavor: &Path) -> io::Result<Vec<PathBuf>> {
    let wtf = flavor.join("WTF");
    let accounts = wtf.join("Account");
    if !wtf.symlink_metadata().is_ok_and(|info| info.is_dir())
        || !accounts.symlink_metadata().is_ok_and(|info| info.is_dir())
    {
        return Ok(Vec::new());
    }
    let mut paths = Vec::new();
    for account in real_directories(&accounts)? {
        paths.push(account.path().join("AddOns.txt"));
        for realm in real_directories(&account.path())? {
            for character in real_directories(&realm.path())? {
                paths.push(character.path().join("AddOns.txt"));
            }
        }
    }
    Ok(paths)
}

fn real_directories(root: &Path) -> io::Result<Vec<DirEntry>> {
    let entries = match root.read_dir() {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut directories = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_name().eq_ignore_ascii_case("SavedVariables") && entry.file_type()?.is_dir()
        {
            directories.push(entry);
        }
    }
    Ok(directories)
}

fn enable_addons(config: &[u8], managed: &BTreeSet<String>) -> Vec<u8> {
    static DISABLED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?m-u)^((?:\xEF\xBB\xBF)?[ \t]*([A-Za-z0-9_]+)[ \t]*:[ \t]*)disabled([ \t]*\r?)$",
        )
        .unwrap()
    });
    DISABLED
        .replace_all(config, |groups: &Captures<'_>| {
            if std::str::from_utf8(&groups[2]).is_ok_and(|name| managed.contains(name)) {
                [&groups[1], b"enabled", &groups[3]].concat()
            } else {
                groups[0].to_vec()
            }
        })
        .into_owned()
}

fn configure(
    existing: &[u8],
    game: &Game,
    region: Region,
    region_selected: bool,
    enhancements: bool,
    legacy_window_defaults: bool,
) -> Vec<u8> {
    static CVAR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?im-u)^((?:\xEF\xBB\xBF)?[ \t]*SET[ \t]+([A-Za-z0-9_]+)[ \t]+")([^"\r\n]*)""#,
        )
        .unwrap()
    });
    static KEYS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?im-u)^(?:\xEF\xBB\xBF)?[ \t]*SET[ \t]+([A-Za-z0-9_]+)[ \t]+").unwrap()
    });
    let portal = if game.product == "wow_classic_beta" {
        "test"
    } else {
        region.portal()
    };
    let forced: &[_] = if enhancements {
        &["developerLog", "GamePadEnable", "InputDeviceInterfaceStyle"]
    } else {
        &["GamePadEnable", "InputDeviceInterfaceStyle"]
    };
    let mut config = CVAR
        .replace_all(existing, |groups: &Captures<'_>| {
            if forced
                .iter()
                .any(|key| groups[2].eq_ignore_ascii_case(key.as_bytes()))
            {
                [&groups[1], b"1\""].concat()
            } else {
                groups[0].to_vec()
            }
        })
        .into_owned();
    if region_selected && game.product == "wowf" {
        config = PORTAL
            .replace_all(&config, |entry: &Captures<'_>| {
                [&entry[1], b"\"", portal.as_bytes(), b"\""].concat()
            })
            .into_owned();
    }
    let mut keys: BTreeSet<_> = KEYS
        .captures_iter(&config)
        .map(|found| found[1].to_ascii_lowercase())
        .collect();
    // The old launcher adds a well-formed enabled line even when a broken
    // existing declaration has the key but no quoted value.
    for key in forced {
        if !CVAR
            .captures_iter(&config)
            .any(|found| found[2].eq_ignore_ascii_case(key.as_bytes()))
        {
            append(&mut config, key, "1");
            keys.insert(key.as_bytes().to_ascii_lowercase());
        }
    }
    for (key, value) in [
        ("textLocale", "enUS"),
        ("audioLocale", "enUS"),
        ("portal", portal),
        ("agentUID", &game.product),
        ("gxApi", "D3D11"),
        ("graphicsQuality", "0"),
        ("gxMaximize", "1"),
        ("gxWindowedResolution", "1920x1080"),
        ("GamepadDisableTooltips", "1"),
        ("GamePadTurnWithCamera", "1"),
    ] {
        if !legacy_window_defaults && matches!(key, "gxMaximize" | "gxWindowedResolution") {
            continue;
        }
        if !keys.contains(&key.as_bytes().to_ascii_lowercase()) {
            append(&mut config, key, value);
        }
    }
    // WoW's automatic scale at Android's default 720p is 1.0. Keep either saved scale key.
    if !keys.contains(b"useuiscale".as_slice()) && !keys.contains(b"uiscale".as_slice()) {
        append(&mut config, "useUiScale", "1");
        append(&mut config, "uiScale", "1");
    }
    config
}

use std::{io, sync::LazyLock};

use regex::bytes::{Captures, Regex};
use serde::{Deserialize, Serialize};

use super::LaunchPreferences;

const BOM: &[u8] = b"\xef\xbb\xbf";
const CENTERING: &str = "GamePadCursorCentering";
const RESAMPLE: &str = "ResampleQuality";
const TEXTURES: [[(&str, &str); 3]; 2] = [
    [
        ("worldBaseMip", "2"),
        ("graphicsTextureResolution", "0"),
        ("componentTextureLevel", "1"),
    ],
    [
        ("RAIDworldBaseMip", "2"),
        ("raidGraphicsTextureResolution", "0"),
        ("RAIDcomponentTextureLevel", "1"),
    ],
];

#[derive(Deserialize, Serialize)]
struct TextureJournal {
    // GTK's journal stores each complete Config.wtf line as hex.
    textures: [Vec<String>; 2],
    applied: bool,
}

pub(super) struct ConfigUpdate {
    pub bytes: Vec<u8>,
    pub journal_before: Option<Vec<u8>>,
    pub journal_after: Option<Vec<u8>>,
}

pub(super) fn prepare(
    config: &[u8],
    saved: Option<&[u8]>,
    preferences: LaunchPreferences,
) -> io::Result<ConfigUpdate> {
    let mut update = prepare_textures_and_account(config, saved, preferences)?;
    let account_and_textures = std::mem::take(&mut update.bytes);
    let lines = account_and_textures
        .strip_prefix(BOM)
        .unwrap_or(&account_and_textures)
        .split_inclusive(|&byte| byte == b'\n');
    if account_and_textures.starts_with(BOM) {
        update.bytes.extend_from_slice(BOM);
    }
    for line in lines {
        let replace = cvar(line).is_some_and(|entry| {
            entry[1].eq_ignore_ascii_case(CENTERING.as_bytes())
                || (preferences.apply_fidelityfx
                    && entry[1].eq_ignore_ascii_case(RESAMPLE.as_bytes()))
        });
        if !replace {
            update.bytes.extend_from_slice(line);
        }
    }
    if preferences.apply_fidelityfx {
        append(&mut update.bytes, RESAMPLE, "3");
    }
    if preferences.reticle_tooltip() {
        append(&mut update.bytes, CENTERING, "1");
    }
    Ok(update)
}

fn prepare_textures_and_account(
    config: &[u8],
    saved: Option<&[u8]>,
    preferences: LaunchPreferences,
) -> io::Result<ConfigUpdate> {
    let mut update = ConfigUpdate {
        bytes: config.to_vec(),
        journal_before: None,
        journal_after: None,
    };
    if !preferences.ask_game_account && !preferences.low_memory_graphics && saved.is_none() {
        return Ok(update);
    }

    let mut lines: Vec<_> = config
        .strip_prefix(BOM)
        .unwrap_or(config)
        .split_inclusive(|&byte| byte == b'\n')
        .collect();
    if preferences.ask_game_account {
        lines.retain(|line| {
            !cvar(line).is_some_and(|entry| {
                entry[1].eq_ignore_ascii_case(b"accountList")
                    && entry[2]
                        .split(|&byte| byte == b'|')
                        .any(|name| name.trim_ascii_start().starts_with(b"!"))
            })
        });
    }
    update.bytes.clear();
    if config.starts_with(BOM) {
        update.bytes.extend_from_slice(BOM);
    }
    if !preferences.low_memory_graphics && saved.is_none() {
        update.bytes.extend(lines.into_iter().flatten());
        return Ok(update);
    }

    let mut active: [Vec<&[u8]>; 2] = Default::default();
    for &line in &lines {
        if let Some(group) = texture_group(line) {
            active[group].push(line);
        }
    }
    let mut journal: TextureJournal = if let Some(saved) = saved {
        serde_json::from_slice(saved).map_err(|_| invalid_journal())?
    } else {
        TextureJournal {
            textures: active
                .each_ref()
                .map(|group| group.iter().map(hex::encode).collect()),
            applied: false,
        }
    };
    let newline = if config.windows(2).any(|bytes| bytes == b"\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut replacements = [None, None];
    for (index, (saved_lines, settings)) in journal.textures.iter().zip(TEXTURES).enumerate() {
        let original = saved_lines
            .iter()
            .map(|line| {
                let bytes = hex::decode(line).map_err(|_| invalid_journal())?;
                if texture_group(&bytes) != Some(index) {
                    return Err(invalid_journal());
                }
                Ok(bytes)
            })
            .collect::<io::Result<Vec<_>>>()?;
        let reduced =
            settings.map(|(key, value)| format!("SET {key} \"{value}\"{newline}").into_bytes());
        let prior = texture_values(&original);
        let wanted = texture_values(&reduced);
        let current = texture_values(&active[index]);
        if wanted == prior {
            continue;
        }
        if preferences.low_memory_graphics && !journal.applied && current == prior {
            replacements[index] = Some(reduced.into());
        } else if !preferences.low_memory_graphics && current == wanted {
            replacements[index] = Some(original);
        }
    }

    for line in lines {
        if texture_group(line).is_none_or(|group| replacements[group].is_none()) {
            update.bytes.extend_from_slice(line);
        }
    }
    for line in replacements.into_iter().flatten().flatten() {
        if !update.bytes.is_empty() && update.bytes != BOM && !update.bytes.ends_with(b"\n") {
            update.bytes.extend_from_slice(newline.as_bytes());
        }
        update.bytes.extend_from_slice(&line);
    }
    if preferences.low_memory_graphics && !journal.applied {
        if saved.is_none() {
            update.journal_before = Some(journal_bytes(&journal)?);
        }
        journal.applied = true;
        update.journal_after = Some(journal_bytes(&journal)?);
    }
    Ok(update)
}

pub(super) fn append(config: &mut Vec<u8>, key: &str, value: &str) {
    let newline: &[u8] = if config.windows(2).any(|bytes| bytes == b"\r\n") {
        b"\r\n"
    } else {
        b"\n"
    };
    if !config.is_empty() && config.as_slice() != BOM && !config.ends_with(b"\n") {
        config.extend_from_slice(newline);
    }
    config.extend_from_slice(format!("SET {key} \"{value}\"").as_bytes());
    config.extend_from_slice(newline);
}

fn cvar(line: &[u8]) -> Option<Captures<'_>> {
    static CVAR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i-u)\A[ \t]*SET[ \t]+([A-Za-z0-9_]+)[ \t]+"([^"\r\n]*)"[ \t]*(?:\r?\n)?\z"#)
            .unwrap()
    });
    CVAR.captures(line)
}

fn texture_group(line: &[u8]) -> Option<usize> {
    let entry = cvar(line)?;
    TEXTURES.iter().position(|group| {
        group
            .iter()
            .any(|(key, _)| entry[1].eq_ignore_ascii_case(key.as_bytes()))
    })
}

fn texture_values(lines: &[impl AsRef<[u8]>]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut values: Vec<_> = lines
        .iter()
        .filter_map(|line| cvar(line.as_ref()))
        .map(|entry| (entry[1].to_ascii_lowercase(), entry[2].to_vec()))
        .collect();
    values.sort_unstable();
    values
}

fn journal_bytes(journal: &TextureJournal) -> io::Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(journal)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn invalid_journal() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Armada’s low-memory graphics recovery record is invalid.",
    )
}

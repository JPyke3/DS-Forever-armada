use std::{io, sync::LazyLock};

use regex::bytes::{Captures, Match, Regex};
use serde::{Deserialize, Serialize};

use super::{GameResolution, LaunchPreferences};

const BOM: &[u8] = b"\xef\xbb\xbf";
const CENTERING: &str = "GamePadCursorCentering";
const RESAMPLE: &str = "ResampleQuality";
const RENDER_SCALE: &str = "RenderScale";
const LEGACY_WINDOW_KEYS: [&str; 4] = [
    "gxWindow",
    "gxMaximize",
    "gxWindowedResolution",
    "gxFullscreenResolution",
];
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

#[derive(Deserialize, Serialize)]
pub(super) struct ResolutionJournal {
    resolution: GameResolution,
    originals: ResolutionOriginals,
    applied: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum ResolutionOriginals {
    LegacyWindow([Option<Vec<String>>; 4]),
    RenderScale { render_scale: Vec<String> },
}

impl ResolutionJournal {
    pub fn read(saved: &[u8]) -> io::Result<Self> {
        let journal: Self =
            serde_json::from_slice(saved).map_err(|_| invalid_resolution_journal())?;
        if render_scale(journal.resolution).is_none() {
            return Err(invalid_resolution_journal());
        }
        Ok(journal)
    }

    pub fn is_current(&self, config: &[u8], resolution: GameResolution) -> bool {
        self.applied
            && self.resolution == resolution
            && matches!(self.originals, ResolutionOriginals::RenderScale { .. })
            && render_scale(resolution)
                .is_some_and(|wanted| scale_is_set(&current_values(config, RENDER_SCALE), wanted))
    }

    pub fn mark_pending(&mut self) -> io::Result<Vec<u8>> {
        self.applied = false;
        journal_bytes(self)
    }

    pub fn mark_applied(&mut self) -> io::Result<Vec<u8>> {
        self.applied = true;
        journal_bytes(self)
    }

    pub fn apply(config: &[u8], resolution: GameResolution) -> Option<(Self, Vec<u8>)> {
        let wanted = render_scale(resolution)?;
        let current = current_values(config, RENDER_SCALE);
        if scale_is_set(&current, wanted) {
            return None;
        }
        let bytes = rewrite_values(
            config,
            RENDER_SCALE,
            std::iter::repeat_n(wanted.as_bytes(), current.len()),
            current.is_empty().then_some(wanted),
        );
        Some((
            Self {
                resolution,
                originals: ResolutionOriginals::RenderScale {
                    render_scale: current.into_iter().map(hex::encode).collect(),
                },
                applied: false,
            },
            bytes,
        ))
    }

    pub fn restore(&self, config: &[u8]) -> io::Result<Vec<u8>> {
        let mut restored = config.to_vec();
        match &self.originals {
            ResolutionOriginals::LegacyWindow(originals) => {
                let size = match self.resolution {
                    GameResolution::Default => return Err(invalid_resolution_journal()),
                    GameResolution::P720 => "1280x720",
                    GameResolution::P540 => "960x540",
                };
                for ((key, wanted), original) in LEGACY_WINDOW_KEYS
                    .into_iter()
                    .zip(["1", "0", size, size])
                    .zip(originals)
                {
                    if let Some(original) = original {
                        restore_values(&mut restored, key, wanted, original)?;
                    }
                }
            }
            ResolutionOriginals::RenderScale {
                render_scale: original,
            } => {
                let wanted =
                    render_scale(self.resolution).ok_or_else(invalid_resolution_journal)?;
                restore_values(&mut restored, RENDER_SCALE, wanted, original)?;
            }
        }
        Ok(restored)
    }
}

fn render_scale(resolution: GameResolution) -> Option<&'static str> {
    match resolution {
        GameResolution::Default => None,
        GameResolution::P720 => Some("0.666667"),
        GameResolution::P540 => Some("0.5"),
    }
}

fn scale_is_set(current: &[&[u8]], wanted: &str) -> bool {
    !current.is_empty() && current.iter().all(|value| matches_scale(value, wanted))
}

fn matches_scale(value: &[u8], wanted: &str) -> bool {
    let number = |bytes| std::str::from_utf8(bytes).ok()?.parse::<f64>().ok();
    // WoW can write the same scale with different decimal precision.
    number(value)
        .zip(number(wanted.as_bytes()))
        .is_some_and(|(value, wanted)| (value - wanted).abs() < 0.000_000_5)
}

fn restore_values(
    config: &mut Vec<u8>,
    key: &str,
    wanted: &str,
    original: &[String],
) -> io::Result<()> {
    let values = original
        .iter()
        .map(|encoded| {
            let value = hex::decode(encoded).map_err(|_| invalid_resolution_journal())?;
            if value
                .iter()
                .any(|byte| matches!(byte, b'"' | b'\r' | b'\n'))
            {
                return Err(invalid_resolution_journal());
            }
            Ok(value)
        })
        .collect::<io::Result<Vec<_>>>()?;
    let current = current_values(config, key);
    if current.len() == values.len().max(1)
        && current.iter().all(|value| {
            if key == RENDER_SCALE {
                matches_scale(value, wanted)
            } else {
                *value == wanted.as_bytes()
            }
        })
    {
        *config = rewrite_values(config, key, values.iter().map(Vec::as_slice), None);
    }
    Ok(())
}

fn cvar_value<'a>(line: &'a [u8], key: &str) -> Option<Match<'a>> {
    let entry = cvar(line)?;
    entry[1]
        .eq_ignore_ascii_case(key.as_bytes())
        .then(|| entry.get(2).unwrap())
}

fn current_values<'a>(config: &'a [u8], key: &str) -> Vec<&'a [u8]> {
    config
        .strip_prefix(BOM)
        .unwrap_or(config)
        .split_inclusive(|&b| b == b'\n')
        .filter_map(|line| cvar_value(line, key).map(|value| value.as_bytes()))
        .collect()
}

fn rewrite_values<'a>(
    config: &[u8],
    key: &str,
    mut replacements: impl Iterator<Item = &'a [u8]>,
    added: Option<&str>,
) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(config.len());
    let lines = if let Some(lines) = config.strip_prefix(BOM) {
        bytes.extend_from_slice(BOM);
        lines
    } else {
        config
    };
    if let Some(value) = added {
        bytes.extend_from_slice(format!("SET {key} \"{value}\"").as_bytes());
        bytes.extend_from_slice(newline(config));
    }
    for line in lines.split_inclusive(|&b| b == b'\n') {
        if let Some(value) = cvar_value(line, key) {
            if let Some(replacement) = replacements.next() {
                bytes.extend_from_slice(&line[..value.start()]);
                bytes.extend_from_slice(replacement);
                bytes.extend_from_slice(&line[value.end()..]);
            }
        } else {
            bytes.extend_from_slice(line);
        }
    }
    bytes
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
    let newline = newline(config);
    if !config.is_empty() && config.as_slice() != BOM && !config.ends_with(b"\n") {
        config.extend_from_slice(newline);
    }
    config.extend_from_slice(format!("SET {key} \"{value}\"").as_bytes());
    config.extend_from_slice(newline);
}

fn newline(config: &[u8]) -> &'static [u8] {
    if config.windows(2).any(|bytes| bytes == b"\r\n") {
        b"\r\n"
    } else {
        b"\n"
    }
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

fn journal_bytes(journal: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(journal)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn invalid_resolution_journal() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Respec’s render scale recovery record is invalid.",
    )
}

fn invalid_journal() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Respec’s low-memory graphics recovery record is invalid.",
    )
}

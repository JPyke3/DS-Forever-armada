use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Default, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) enum Channel {
    #[default]
    Say,
    Yell,
    Party,
    Raid,
    Guild,
    Named(String),
    Whisper(String),
}

pub(crate) fn base(name: &str) -> &str {
    let name = name
        .split_once(". ")
        .filter(|(prefix, _)| !prefix.is_empty() && prefix.bytes().all(|c| c.is_ascii_digit()))
        .map_or(name, |(_, rest)| rest);
    name.split(" - ").next().unwrap_or_default().trim()
}

pub(crate) fn partner(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() || name.len() > 48 {
        return None;
    }
    let letters = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphabetic());
    let valid = if let Some((first, realm)) = name.split_once('-') {
        letters(first) && !realm.is_empty() && realm.bytes().all(|b| b.is_ascii_alphanumeric())
    } else if let Some((first, realm)) = name.split_once(' ') {
        letters(first) && letters(realm)
    } else {
        letters(name)
    };
    valid.then(|| name.replace(' ', "-"))
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Available {
    pub group: Channel,
    pub guild: bool,
    pub joined: Vec<Joined>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Joined {
    pub number: u32,
    pub name: String,
    pub full_name: String,
}

impl Available {
    pub fn read(chat: &Value) -> Option<Self> {
        let can = &chat["can"];
        let party = can["party"].as_bool()?;
        let group = if can["raid"].as_bool()? {
            Channel::Raid
        } else if party {
            Channel::Party
        } else {
            Channel::Say
        };
        let mut joined = Vec::new();
        for item in can["chans"].as_array().into_iter().flatten().take(64) {
            let Some(id) = item["i"]
                .as_u64()
                .and_then(|id| u32::try_from(id).ok())
                .filter(|id| *id > 0)
            else {
                continue;
            };
            let Some(full_name) = item["n"].as_str() else {
                continue;
            };
            let name = base(full_name);
            if name.is_empty() || full_name.len() > 256 || full_name.contains(char::is_control) {
                continue;
            }
            if joined.iter().any(|other: &Joined| other.number == id) {
                return None;
            }
            joined.push(Joined {
                number: id,
                name: name.to_owned(),
                full_name: full_name.to_owned(),
            });
        }
        joined.sort_by_key(|channel| channel.number);
        let mut seen = std::collections::HashSet::new();
        joined.retain(|channel| seen.insert(channel.name.to_lowercase()));
        Some(Self {
            group,
            guild: can["guild"] == true,
            joined,
        })
    }

    pub fn joined(&self, name: &str) -> Option<&Joined> {
        self.joined
            .iter()
            .find(|channel| channel.name.eq_ignore_ascii_case(name))
    }

    pub fn allows(&self, channel: &Channel) -> bool {
        match channel {
            Channel::Say | Channel::Yell => true,
            Channel::Party => matches!(self.group, Channel::Party | Channel::Raid),
            Channel::Raid => self.group == Channel::Raid,
            Channel::Guild => self.guild,
            Channel::Named(name) => self.joined(name).is_some(),
            Channel::Whisper(name) => partner(name).as_ref() == Some(name),
        }
    }
}

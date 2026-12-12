use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::localization::tr;
use crate::world::chat::{Available, Channel, base, partner};

use super::{chat_color, color, rows};

// None is All. Yell is a send target only, grouped with Say in the log.
pub(crate) type Tab = Option<Channel>;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Preferences {
    pub tab: Tab,
    pub hidden: BTreeSet<String>,
    pub talk: Channel,
}

#[derive(Default)]
pub(super) struct Tabs {
    pub prefs: Preferences,
    pub all: Channel,
    pub can: Available,
    partners: Vec<String>,
    last: u64,
    unread: Vec<Tab>,
}

const FILTERS: &[(&str, &str)] = &[
    ("say", "Say"),
    ("emote", "Emote"),
    ("yell", "Yell"),
    ("whisper", "Whisper"),
    ("party", "Party"),
    ("raid", "Raid"),
    ("guild", "Guild"),
    ("officer", "Officer"),
    ("xp", "Experience"),
    ("honor", "Honor"),
    ("rep", "Reputation"),
    ("skill", "Skill-ups"),
    ("loot", "Item Loot"),
    ("money", "Money"),
    ("npc", "Creatures"),
    ("system", "System"),
    ("error", "Errors"),
    ("info", "Progress"),
];

fn kind(line: &Value) -> &str {
    match line["ch"].as_str().unwrap_or_default() {
        "party_leader" | "instance" | "instance_chat" | "instance_chat_leader" => "party",
        "raid_leader" | "raid_warning" => "raid",
        "text_emote" => "emote",
        "whisper_inform" | "bn_whisper" | "bn_whisper_inform" => "whisper",
        "currency" => "money",
        "channel" => "channel",
        k if FILTERS.iter().any(|(key, _)| *key == k) => k,
        _ => "system",
    }
}

fn channel_name(line: &Value) -> &str {
    base(line["chan"].as_str().unwrap_or_default())
}

fn same_person(a: &str, b: &str) -> bool {
    let (a_name, a_realm) = a
        .split_once('-')
        .map_or((a, None), |(name, realm)| (name, Some(realm)));
    let (b_name, b_realm) = b
        .split_once('-')
        .map_or((b, None), |(name, realm)| (name, Some(realm)));
    a_name.eq_ignore_ascii_case(b_name)
        && a_realm
            .zip(b_realm)
            .is_none_or(|(a, b)| a.eq_ignore_ascii_case(b))
}

impl Channel {
    fn matches_line(&self, line: &Value) -> bool {
        let k = kind(line);
        match self {
            Self::Say => matches!(k, "say" | "yell" | "emote"),
            Self::Yell => k == "yell",
            Self::Party => k == "party",
            Self::Raid => k == "raid",
            Self::Guild => matches!(k, "guild" | "officer"),
            Self::Named(name) => k == "channel" && channel_name(line).eq_ignore_ascii_case(name),
            Self::Whisper(name) => {
                k == "whisper"
                    && line["who"]
                        .as_str()
                        .and_then(partner)
                        .is_some_and(|who| same_person(&who, name))
            }
        }
    }

    pub(super) fn caption(&self) -> String {
        match self {
            Self::Whisper(name) => format!("→ {name}"),
            Self::Named(name) => name.clone(),
            _ => tr(self.label()).to_owned(),
        }
    }

    pub(super) fn tint(&self) -> iced::Color {
        color(chat_color(match self {
            Self::Say => "say",
            Self::Yell => "yell",
            Self::Party => "party",
            Self::Raid => "raid",
            Self::Guild => "guild",
            Self::Named(_) => "channel",
            Self::Whisper(_) => "whisper",
        }))
    }
}

impl Tabs {
    pub fn choices(&self, for_send: bool) -> Vec<Tab> {
        let mut choices = if for_send {
            vec![Some(Channel::Say), Some(Channel::Yell)]
        } else {
            vec![None, Some(Channel::Say)]
        };
        choices.extend(
            [Channel::Party, Channel::Raid, Channel::Guild]
                .into_iter()
                .filter(|target| self.can.allows(target))
                .map(Some),
        );
        choices.extend(
            self.can
                .joined
                .iter()
                .map(|channel| Some(Channel::Named(channel.name.clone()))),
        );
        choices.extend(
            self.partners
                .iter()
                .take(if for_send { 6 } else { 3 })
                .map(|name| Some(Channel::Whisper(name.clone()))),
        );
        if !for_send {
            let selected = self.selected();
            if matches!(&selected, Some(Channel::Whisper(_))) && !choices.contains(&selected) {
                choices.push(selected);
            }
        }
        choices
    }

    pub fn selected(&self) -> Tab {
        match self.prefs.tab.as_ref()? {
            Channel::Whisper(name) => self
                .partners
                .iter()
                .take(3)
                .any(|who| same_person(name, who))
                .then(|| Channel::Whisper(name.clone())),
            Channel::Named(name) => self
                .can
                .joined(name)
                .map(|channel| Channel::Named(channel.name.clone())),
            Channel::Yell => None,
            target => self.can.allows(target).then(|| target.clone()),
        }
    }

    pub fn target(&self) -> Channel {
        self.selected().unwrap_or_else(|| self.all.clone())
    }

    pub fn shows(&self, tab: &Tab, line: &Value) -> bool {
        if let Some(channel) = tab {
            return channel.matches_line(line);
        }
        match kind(line) {
            "channel" => !self
                .prefs
                .hidden
                .contains(&format!("chan:{}", channel_name(line).to_lowercase())),
            k => !self.prefs.hidden.contains(k),
        }
    }

    pub fn filters(&self) -> Vec<(String, String)> {
        FILTERS
            .iter()
            .map(|(k, label)| (k.to_string(), tr(label).to_string()))
            .chain(self.can.joined.iter().map(|channel| {
                (
                    format!("chan:{}", channel.name.to_lowercase()),
                    channel.name.clone(),
                )
            }))
            .collect()
    }

    pub fn read(&mut self) {
        let tab = self.selected();
        self.unread.retain(|other| other != &tab);
    }

    pub fn unread(&self, tab: &Tab) -> bool {
        self.unread.contains(tab)
    }

    pub fn other_unread(&self) -> bool {
        let selected = self.selected();
        self.unread.iter().any(|other| *other != selected)
    }

    pub fn refresh(&mut self, doc: &Value, looking: bool) {
        let had_tab = self.selected().is_some();
        let can = Available::read(doc).unwrap_or_default();
        for target in [&mut self.all, &mut self.prefs.talk] {
            if can.group != self.can.group
                && can.group != Channel::Say
                && !matches!(target, Channel::Whisper(_))
            {
                *target = can.group.clone();
            } else if !can.allows(target) {
                *target = Channel::Say;
            }
        }
        self.can = can;
        let last = self.last;
        let fresh = rows(&doc["lines"], 160)
            .filter(|l| l["i"].as_u64().is_some_and(|i| i > last))
            .collect::<Vec<_>>();
        for line in &fresh {
            self.last = self.last.max(line["i"].as_u64().unwrap());
            if !matches!(line["ch"].as_str(), Some("whisper" | "whisper_inform"))
                || line["bn"] == true
            {
                continue;
            }
            let Some(mut who) = line["who"].as_str().and_then(partner) else {
                continue;
            };
            if let Some(i) = self.partners.iter().position(|n| same_person(n, &who)) {
                let prev = self.partners.remove(i);
                if prev.len() >= who.len() {
                    who = prev;
                }
            }
            self.partners.insert(0, who);
            self.partners.truncate(20);
        }
        if had_tab && self.selected().is_none() {
            self.prefs.tab = None;
        }
        let tabs = self.choices(false);
        self.unread.retain(|key| tabs.contains(key));
        for line in fresh {
            if line["dir"] == "out"
                || line["me"] == true
                || line["ch"].as_str().is_some_and(|s| s.ends_with("_inform"))
                || !matches!(
                    kind(line),
                    "party" | "raid" | "guild" | "officer" | "whisper"
                )
            {
                continue;
            }
            let key = tabs
                .iter()
                .flatten()
                .find(|t| t.matches_line(line))
                .cloned();
            if !self.unread.contains(&key) {
                self.unread.push(key);
            }
        }
        if looking {
            self.read();
        }
    }
}

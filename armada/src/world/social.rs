use serde_json::{Map, Value};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    Friends,
    Guild,
    Group,
    Requests,
    Allies,
    Ignore,
}

pub(crate) fn valid_part(part: &str, data: &Value) -> bool {
    if part == "me" {
        return super::nonempty_object(data);
    }
    let Some(tab) = Tab::parse(part) else {
        return false;
    };
    data["failed"] == true
        || data["list"].is_array()
        || match tab {
            Tab::Friends => data["bn"].is_array(),
            Tab::Guild => data["inGuild"].is_boolean(),
            Tab::Group => matches!(data["kind"].as_str(), Some("none" | "party" | "raid")),
            Tab::Allies => data["on"].is_boolean(),
            Tab::Requests | Tab::Ignore => false,
        }
}

pub(crate) fn code(me: &Value, key: &str) -> Option<u32> {
    let codes = me["codes"].as_object()?;
    let col = codes.get(key)?.as_u64().filter(|c| *c < 40)?;
    (codes.values().filter(|v| **v == col).count() == 1).then_some(col as u32)
}

impl Tab {
    pub(crate) const MAIN: [Self; 3] = [Self::Friends, Self::Guild, Self::Group];
    pub(crate) const SUB: [Self; 3] = [Self::Requests, Self::Allies, Self::Ignore];

    pub(crate) fn parse(part: &str) -> Option<Self> {
        Self::MAIN
            .into_iter()
            .chain(Self::SUB)
            .find(|t| t.part() == part)
    }

    pub(crate) fn part(self) -> &'static str {
        match self {
            Self::Friends => "friends",
            Self::Guild => "guild",
            Self::Group => "group",
            Self::Requests => "requests",
            Self::Allies => "allies",
            Self::Ignore => "ignore",
        }
    }

    pub(crate) fn view(self) -> &'static str {
        match self {
            Self::Friends => "vfriends",
            Self::Guild => "vguild",
            Self::Group => "vgroup",
            Self::Requests => "vreq",
            Self::Allies => "vallies",
            Self::Ignore => "vignore",
        }
    }

    pub(crate) fn available(self, me: &Value) -> bool {
        match self {
            Self::Requests => code(me, self.view()).is_some(),
            Self::Allies => code(me, self.view()).is_some() && me["sys"]["recentAllies"] == true,
            _ => true,
        }
    }

    pub(crate) fn rows(self, part: &Value) -> impl Iterator<Item = Row<'_>> {
        let limit = match self {
            _ if part["failed"] == true => 0,
            Self::Guild if part["inGuild"] == false || part["hidden"] == true => 0,
            Self::Group if part["kind"] == "none" => 0,
            Self::Allies if part["on"] != true || part["ready"] != true => 0,
            Self::Guild => 600,
            Self::Friends | Self::Allies | Self::Ignore => 100,
            Self::Requests | Self::Group => 40,
        };
        let bn = if self == Self::Friends && limit != 0 {
            500
        } else {
            0
        };
        let battle_net = part["bn"]
            .as_array()
            .into_iter()
            .flatten()
            .take(bn)
            .filter_map(|data| {
                let tag = name(&data["tag"])?;
                let character = name(&data["char"]).map(|n| match name(&data["realm"]) {
                    Some(realm) => format!("{n}-{realm}"),
                    None => n.to_owned(),
                });
                Some(Row {
                    data,
                    id: Id::BattleNet {
                        tag: tag.into(),
                        character,
                    },
                })
            });
        battle_net.chain(
            part["list"]
                .as_array()
                .into_iter()
                .flatten()
                .take(limit)
                .filter_map(move |data| {
                    let id = if self == Self::Requests {
                        Id::Request(data["rk"].as_u64().filter(|k| *k > 0)?)
                    } else {
                        Id::Player(name(&data["n"])?.into())
                    };
                    Some(Row { data, id })
                }),
        )
    }
}

fn name(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|n| !n.trim().is_empty() && n.len() <= 256 && !n.contains(char::is_control))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Id {
    Player(String),
    BattleNet {
        tag: String,
        character: Option<String>,
    },
    Request(u64),
}

impl Id {
    pub(crate) fn character(&self) -> Option<&str> {
        match self {
            Self::Player(n) => Some(n),
            Self::BattleNet { character, .. } => character.as_deref(),
            Self::Request(_) => None,
        }
    }

    pub(crate) fn matches_pick(&self, doc: &Map<String, Value>) -> bool {
        let n = doc.get("n").and_then(Value::as_str);
        match self {
            Self::Request(k) => doc.get("rk").is_some_and(|v| v == k) && n.is_none(),
            Self::Player(name) => {
                n == Some(name.as_str()) && !doc.contains_key("tag") && !doc.contains_key("rk")
            }
            Self::BattleNet {
                tag,
                character: Some(name),
            } => n == Some(name.as_str()) && doc.get("tag").is_some_and(|v| v == tag),
            Self::BattleNet { .. } => false,
        }
    }
}

pub(crate) struct Row<'a> {
    pub(crate) id: Id,
    pub(crate) data: &'a Value,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) tab: Tab,
    pub(crate) id: Id,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Pick(u32),
    Slide { base: u64, down: bool },
}

impl Selection {
    pub(crate) fn row<'a>(&self, part: &'a Value) -> Option<Row<'a>> {
        let mut matches = self.tab.rows(part).filter(|r| r.id == self.id);
        let row = matches.next()?;
        matches.next().is_none().then_some(row)
    }

    // The add-on numbers actionable rows in wire order, before display filters and sorting.
    pub(crate) fn step(&self, part: &Value) -> Option<Step> {
        let row = self.row(part)?;
        if let Some(slot) = row.data.get("slot") {
            let col = slot.as_u64().filter(|n| *n < 40)?;
            return (self
                .tab
                .rows(part)
                .filter(|r| r.data["slot"] == col)
                .count()
                == 1)
                .then_some(Step::Pick(col as u32));
        }
        let base = part["sb"].as_u64()?;
        let total = part["sn"].as_u64()?;
        let mut before = false;
        let mut after = false;
        let mut found = false;
        for r in self.tab.rows(part) {
            if r.id == self.id {
                found = true;
            } else if r.data["slot"].as_u64().is_some_and(|n| n < 40) {
                before |= !found;
                after |= found;
            }
        }
        match (before, after) {
            (true, false) if base.saturating_add(40) < total => {
                Some(Step::Slide { base, down: true })
            }
            (false, true) if base > 0 => Some(Step::Slide { base, down: false }),
            _ => None,
        }
    }

    pub(crate) fn actions(&self, doc: &Value) -> Vec<Action> {
        use Action::*;
        let me = &doc["me"];
        let Some(row) = self.row(&doc[self.tab.part()]) else {
            return vec![];
        };
        let mut actions = Vec::new();
        let mut offer = |a: Action| {
            if a == Whisper || code(me, a.code()).is_some() {
                actions.push(a);
            }
        };
        if self.tab == Tab::Requests {
            offer(Accept);
            offer(Decline);
            return actions;
        }
        let Some(n) = self.id.character() else {
            return actions;
        };
        if row.data["me"] == true
            || me["n"] == n
            || n.split_once('-')
                .is_some_and(|(who, realm)| me["n"] == who && me["realm"] == realm)
        {
            return actions;
        }
        let online = row.data["on"] == true;
        if online && self.tab != Tab::Ignore && me["lock"] != true {
            offer(Whisper);
        }
        let contains = |tab: Tab| tab.rows(&doc[tab.part()]).any(|r| r.data["n"] == n);
        if matches!(self.tab, Tab::Friends | Tab::Guild | Tab::Allies)
            && online
            && me["canInvite"] != false
            && !contains(Tab::Group)
        {
            offer(Invite);
        }
        let sys = &me["sys"];
        if matches!(self.tab, Tab::Guild | Tab::Allies | Tab::Group)
            && (sys["titleFriends"] == true || sys["legacyFriends"] == true)
            && !contains(Tab::Friends)
        {
            offer(AddFriend);
        }
        match self.tab {
            Tab::Friends if matches!(self.id, Id::Player(_)) => {
                offer(Unfriend);
                offer(Ignore);
            }
            Tab::Allies => offer(Ignore),
            Tab::Guild => {
                let can = &doc["guild"]["can"];
                if can["promote"] == true {
                    offer(Promote);
                }
                if can["demote"] == true {
                    offer(Demote);
                }
                if can["remove"] == true {
                    offer(Remove);
                }
            }
            Tab::Ignore => offer(Unignore),
            _ => {}
        }
        actions
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Whisper,
    Invite,
    AddFriend,
    Unfriend,
    Ignore,
    Unignore,
    Accept,
    Decline,
    Remove,
    Promote,
    Demote,
}

impl Action {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Whisper => "",
            Self::Invite => "invite",
            Self::AddFriend => "addfriend",
            Self::Unfriend => "unfriend",
            Self::Ignore => "ignore",
            Self::Unignore => "unignore",
            Self::Accept => "accept",
            Self::Decline => "decline",
            Self::Remove => "gremove",
            Self::Promote => "gpromote",
            Self::Demote => "gdemote",
        }
    }

    pub(crate) fn confirm(self) -> bool {
        matches!(
            self,
            Self::Decline
                | Self::Unfriend
                | Self::Ignore
                | Self::Remove
                | Self::Promote
                | Self::Demote
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn complete_lists_keep_their_wire_order_and_reach_the_last_window() {
        let bn: Vec<_> = (0..500).map(|i| json!({"tag":format!("Tag{i}")})).collect();
        let mut list: Vec<_> = (0..600)
            .map(|i| json!({"n":format!("Player{i}")}))
            .collect();
        for i in 0..40 {
            list[i + 20]["slot"] = json!(i);
        }
        let friends = json!({"bn":bn, "list":&list[..100]});
        let guild = json!({"inGuild":true,"sb":20,"sn":600,"list":list});
        assert_eq!(Tab::Friends.rows(&friends).count(), 600);
        assert_eq!(
            Tab::Friends.rows(&friends).nth(499).unwrap().data["tag"],
            "Tag499"
        );
        assert_eq!(Tab::Guild.rows(&guild).count(), 600);
        let step = |i| {
            Selection {
                tab: Tab::Guild,
                id: Id::Player(format!("Player{i}")),
            }
            .step(&guild)
        };
        assert_eq!(
            step(0),
            Some(Step::Slide {
                base: 20,
                down: false
            })
        );
        assert_eq!(step(52), Some(Step::Pick(32)));
        assert_eq!(
            step(599),
            Some(Step::Slide {
                base: 20,
                down: true
            })
        );
    }

    #[test]
    fn a_missing_slot_between_two_players_is_not_a_slide() {
        let part =
            json!({"sb":20,"sn":80,"list":[{"n":"One","slot":0},{"n":"Me"},{"n":"Two","slot":1}]});
        assert_eq!(
            Selection {
                tab: Tab::Guild,
                id: Id::Player("Me".into())
            }
            .step(&part),
            None
        );
    }

    #[test]
    fn subviews_require_advertised_codes_and_allies_require_the_system() {
        let mut doc = json!({
            "me":{"codes":{"vreq":24,"vallies":25,"accept":26,"decline":31,"invite":0,"addfriend":5,"ignore":7},
                  "sys":{"recentAllies":true,"titleFriends":true}},
            "allies":{"on":true,"ready":true,"list":[{"n":"Tank","on":true},{"n":"Healer","on":false}]},
            "requests":{"n":2,"list":[{"rk":7,"slot":0},{"rk":8,"slot":1}]}
        });
        let req = Selection {
            tab: Tab::Requests,
            id: Id::Request(8),
        };
        let ally = |n: &str| Selection {
            tab: Tab::Allies,
            id: Id::Player(n.into()),
        };
        assert_eq!(req.step(&doc["requests"]), Some(Step::Pick(1)));
        assert_eq!(req.actions(&doc), [Action::Accept, Action::Decline]);
        assert_eq!(
            ally("Tank").actions(&doc),
            [
                Action::Whisper,
                Action::Invite,
                Action::AddFriend,
                Action::Ignore
            ]
        );
        assert_eq!(
            ally("Healer").actions(&doc),
            [Action::AddFriend, Action::Ignore]
        );
        doc["group"] = json!({"list":[{"n":"Tank"}]});
        doc["me"]["sys"]["titleFriends"] = json!(false);
        assert_eq!(
            ally("Tank").actions(&doc),
            [Action::Whisper, Action::Ignore]
        );
        assert!(Tab::Allies.available(&doc["me"]));
        doc["me"]["sys"]["recentAllies"] = json!(false);
        assert!(!Tab::Allies.available(&doc["me"]));
        assert!(Tab::Requests.available(&doc["me"]));
        doc["me"]["codes"] = json!({"vfriends":28});
        assert!(!Tab::Requests.available(&doc["me"]));
        assert!(req.actions(&doc).is_empty());
    }
}

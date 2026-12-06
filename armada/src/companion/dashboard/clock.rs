use std::time::{Duration, Instant};

use serde_json::Value;

use super::{clean_text, rows};
use crate::companion::bottom::Preferences;

#[derive(Default)]
pub(super) struct ClockBand {
    pub(super) time: String,
    hearthstone: Option<Cooldown>,
    teleport: Option<Cooldown>,
    pet: Option<&'static str>,
    money: Option<u64>,
    bags: Option<(u64, u64)>,
    ammo: Option<(u64, u64)>,
}

struct Cooldown {
    label: String,
    ready_at: Option<Instant>,
}

impl Cooldown {
    fn new(label: String, report: &Value) -> Self {
        let ready_at = report["l"]
            .as_f64()
            .and_then(|seconds| Duration::try_from_secs_f64(seconds).ok())
            .and_then(|left| Instant::now().checked_add(left));
        Self { label, ready_at }
    }

    fn remaining(&self, now: Instant) -> String {
        let Some(left) = self
            .ready_at
            .and_then(|ready| ready.checked_duration_since(now))
        else {
            return String::new();
        };
        let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

impl ClockBand {
    pub(super) fn update_items(&mut self, report: &Value) {
        let hearth = &report["hs"];
        self.hearthstone = (hearth.as_object().is_some_and(|info| !info.is_empty())
            && hearth["have"].as_bool() != Some(false))
        .then(|| Cooldown::new("Hearthstone".into(), &report["t"]["6948"]));
        let teleport = &report["tp"];
        self.teleport = teleport["id"].as_u64().filter(|&id| id > 0).map(|_| {
            let name = clean_text(&teleport["n"]);
            Cooldown::new(
                if name.is_empty() {
                    "Class teleport".into()
                } else {
                    name
                },
                &teleport["cd"],
            )
        });
        self.pet = match report["pet"]["h"].as_u64() {
            Some(1) => Some("Unhappy"),
            Some(2) => Some("Content"),
            Some(3) => Some("Happy"),
            _ => None,
        };
    }

    pub(super) fn update_bags(&mut self, bags: &Value, equipped: &Value) {
        self.money = bags["money"].as_u64();
        self.bags = bags["free"]
            .as_u64()
            .zip(bags["total"].as_u64())
            .filter(|(free, total)| free <= total)
            .map(|(free, total)| (total - free, total));
        let equipped = bags["equipped"]
            .as_object()
            .map_or(equipped, |_| &bags["equipped"]);
        self.ammo = ammo_count(bags, equipped);
    }

    pub(super) fn badges(&self, prefs: Preferences) -> Vec<(&str, String)> {
        let now = Instant::now();
        let mut badges = Vec::new();
        for (show, item) in [
            (prefs.hearthstone, &self.hearthstone),
            (prefs.teleport, &self.teleport),
        ] {
            if show && let Some(item) = item {
                badges.push((item.label.as_str(), item.remaining(now)));
            }
        }
        if prefs.gold
            && let Some(copper) = self.money
        {
            let mut money = [
                (copper / 10_000, 'g'),
                (copper / 100 % 100, 's'),
                (copper % 100, 'c'),
            ]
            .into_iter()
            .filter(|(amount, _)| *amount > 0)
            .map(|(amount, unit)| format!("{amount}{unit}"))
            .collect::<Vec<_>>()
            .join(" ");
            if money.is_empty() {
                money = "0c".into();
            }
            badges.push(("Gold", money));
        }
        if prefs.bags
            && let Some((used, total)) = self.bags
        {
            badges.push(("Bag slots", format!("{used}/{total}")));
        }
        if prefs.ammo
            && let Some((count, capacity)) = self.ammo
        {
            let value = if capacity > 0 {
                format!("{count}/{capacity}")
            } else {
                count.to_string()
            };
            badges.push(("Ammo", value));
        }
        if prefs.pet
            && let Some(mood) = self.pet
        {
            badges.push(("Pet happiness", mood.into()));
        }
        badges
    }
}

fn ammo_count(bags: &Value, equipped: &Value) -> Option<(u64, u64)> {
    let ammo = &equipped["ammo"];
    let id = ammo["id"].as_u64().filter(|&id| id > 0);
    let mut quiver = false;
    let slots: u64 = rows(&bags["bags"])
        .take(6)
        .filter(|bag| bag["fam"].as_u64().is_some_and(|family| family & 3 != 0))
        .map(|bag| {
            quiver = true;
            bag["slots"]
                .as_u64()
                .filter(|&slots| slots <= 256)
                .unwrap_or_default()
        })
        .sum();
    if id.is_none() && !quiver && equipped["ammoNeeded"].as_bool() != Some(true) {
        return None;
    }
    let mut total = 0_u64;
    let mut stack = 200;
    if let Some(id) = id {
        for count in rows(&bags["items"])
            .take(512)
            .filter(|item| item["id"].as_u64() == Some(id))
            .filter_map(|item| {
                item["count"]
                    .as_u64()
                    .filter(|&count| count <= 10_u64.pow(16))
            })
        {
            total = total.saturating_add(count);
            stack = stack.max(count);
        }
    }
    let count = ammo["count"]
        .as_u64()
        .filter(|&count| count <= 10_u64.pow(16))
        .unwrap_or(total);
    let stack = ammo["stack"]
        .as_u64()
        .filter(|&size| (1..=10_u64.pow(9)).contains(&size))
        .unwrap_or(stack);
    Some((count, slots.saturating_mul(stack)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn clock_controls_filter_cooldowns_inventory_and_pet_badges() {
        let mut clock = ClockBand::default();
        clock.update_items(&json!({
            "hs": {"have":true}, "t": {"6948":{"l":68}},
            "tp": {"id":3561,"n":"Teleport: Stormwind"}, "pet":{"h":3}
        }));
        clock.update_bags(
            &json!({
                "money":120003, "free":4, "total":32,
                "bags":[{"fam":1,"slots":4}], "items":[{"id":2512,"count":99}]
            }),
            &json!({"ammo":{"id":2512,"stack":200}}),
        );
        assert_eq!(
            clock.badges(Preferences::default()),
            [
                ("Hearthstone", "1:08".into()),
                ("Teleport: Stormwind", String::new()),
                ("Gold", "12g 3c".into()),
                ("Bag slots", "28/32".into()),
                ("Ammo", "99/800".into()),
                ("Pet happiness", "Happy".into())
            ]
        );
        assert_eq!(
            clock.badges(Preferences {
                hearthstone: false,
                teleport: false,
                gold: false,
                bags: false,
                ammo: false,
                pet: false,
                ..Preferences::default()
            }),
            []
        );
    }
}

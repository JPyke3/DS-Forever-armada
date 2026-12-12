use serde_json::{Value, json};

use crate::localization::tr;
use crate::rooms::{number, rows, word};

fn slots(equip: &str, dual_wield: bool) -> &'static [u64] {
    match equip {
        "INVTYPE_HEAD" => &[1],
        "INVTYPE_NECK" => &[2],
        "INVTYPE_SHOULDER" => &[3],
        "INVTYPE_BODY" => &[4],
        "INVTYPE_CHEST" | "INVTYPE_ROBE" => &[5],
        "INVTYPE_WAIST" => &[6],
        "INVTYPE_LEGS" => &[7],
        "INVTYPE_FEET" => &[8],
        "INVTYPE_WRIST" => &[9],
        "INVTYPE_HAND" => &[10],
        "INVTYPE_FINGER" => &[11, 12],
        "INVTYPE_TRINKET" => &[13, 14],
        "INVTYPE_CLOAK" => &[15],
        "INVTYPE_WEAPON" if dual_wield => &[16, 17],
        "INVTYPE_WEAPON" | "INVTYPE_WEAPONMAINHAND" | "INVTYPE_2HWEAPON" => &[16],
        "INVTYPE_WEAPONOFFHAND" | "INVTYPE_SHIELD" | "INVTYPE_HOLDABLE" => &[17],
        "INVTYPE_RANGED" | "INVTYPE_RANGEDRIGHT" | "INVTYPE_THROWN" | "INVTYPE_RELIC" => &[18],
        "INVTYPE_TABARD" => &[19],
        _ => &[],
    }
}

fn diff(item: &Value, worn: &[&Value]) -> Vec<Value> {
    let mut stats: Vec<(String, String, f64)> = Vec::new();
    for (piece, sign) in std::iter::once((item, 1.)).chain(worn.iter().map(|&piece| (piece, -1.))) {
        for stat in rows(&piece["stats"], 64) {
            let key = word(&stat["k"]);
            let Some(value) = stat["v"].as_f64() else {
                continue;
            };
            if key.is_empty() {
                continue;
            }
            if let Some((_, _, total)) = stats.iter_mut().find(|(k, ..)| k == &key) {
                *total += sign * value;
            } else {
                let name = crate::rooms::or(word(&stat["n"]), || key.clone());
                stats.push((key, name, sign * value));
            }
        }
    }
    stats
        .into_iter()
        .filter(|(_, _, n)| n.is_finite() && n.abs() > 1e-9)
        .map(|(_, name, n)| {
            let amount = if n.fract() == 0. {
                format!("{n:+}")
            } else {
                format!("{n:+.1}")
            };
            json!({"t": format!("{amount} {name}"), "c": if n > 0. { "00ff00" } else { "ff2020" }})
        })
        .collect()
}

pub(super) fn changes(tip: &Value, row: &Value, equipped: &Value) -> Vec<Value> {
    let equip = row["equip"].as_str().unwrap_or_default();
    let two_hand = equip == "INVTYPE_2HWEAPON";
    let cards = || rows(&tip["cmp"], 4).filter(|c| c["pair"].is_null());
    let mut targets = slots(equip, equipped["dw"] == true).to_vec();
    let given: Vec<_> = cards().filter_map(|c| number(&c["slot"], 1, 19)).collect();
    if given.iter().any(|slot| !targets.contains(slot)) {
        targets = given;
    }
    let mut changes = Vec::new();
    let mut header = None;
    for slot in targets {
        let card = cards().find(|c| c["slot"] == slot).unwrap_or(&Value::Null);
        let worn: Vec<_> = rows(&equipped["slots"], 19)
            .filter(|s| s["slot"] == slot || two_hand && s["slot"] == 17)
            .collect();
        let lines = card["lines"].as_array().map_or(&[][..], Vec::as_slice);
        let delta = if let Some(n) = number(&card["dn"], 1, lines.len().min(64) as u64) {
            let start = lines.len() - n as usize;
            if start > 0 && !word(&lines[start - 1]["t"]).is_empty() {
                header.get_or_insert_with(|| lines[start - 1].clone());
            }
            lines[start..].to_vec()
        } else if card["diff"].is_array() {
            rows(&card["diff"], 64).cloned().collect()
        } else {
            diff(row, &worn)
        };
        if !delta.is_empty() {
            let name = worn
                .first()
                .map(|s| crate::rooms::or(word(&s["item"]), || word(&s["name"])))
                .unwrap_or_default();
            changes.push((name, delta));
        }
    }
    if changes.is_empty() {
        return Vec::new();
    }
    let mut out = vec![header.unwrap_or_else(|| json!({"t":tr("Stat changes"),"c":"ffd100"}))];
    let label = changes.len() > 1;
    for (name, delta) in changes {
        if label {
            out.push(json!({"t":crate::rooms::or(name,||tr("Empty").into()),"c":"aaaaaa"}));
        }
        out.extend(delta);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_deltas_replace_local_stats_and_omit_the_worn_tooltip() {
        let tip = json!({"cmp":[{"slot":5,"dn":2,"lines":[{"t":"Old Tunic"},{"t":"Changes","c":"ffd100"},
            {"t":"+9 Stamina","c":"00ff00"},{"t":"-40 Armor","c":"ff2020"}]}]});
        let row = json!({"equip":"INVTYPE_CHEST","stats":[{"k":"Armor","v":10}]});
        assert_eq!(
            changes(&tip, &row, &Value::Null),
            tip["cmp"][0]["lines"].as_array().unwrap()[1..]
        );
    }

    #[test]
    fn compare_counts_both_hands_once_and_keeps_empty_ring_gains_separate() {
        let equipped = json!({"slots":[
            {"slot":16,"stats":[{"k":"str","v":3}]},
            {"slot":17,"stats":[{"k":"str","v":2},{"k":"Armor","v":4}]},
            {"slot":11,"item":"Band","stats":[{"k":"str","v":1}]}
        ]});
        let mut item =
            json!({"equip":"INVTYPE_2HWEAPON","stats":[{"k":"str","n":"Strength","v":8}]});
        let lines = changes(&Value::Null, &item, &equipped);
        assert_eq!(lines[1], json!({"t":"+3 Strength","c":"00ff00"}));
        assert_eq!(lines[2], json!({"t":"-4 Armor","c":"ff2020"}));
        item["equip"] = json!("INVTYPE_FINGER");
        let lines = changes(&Value::Null, &item, &equipped);
        assert_eq!(lines[1]["t"], "Band");
        assert_eq!(lines[2]["t"], "+7 Strength");
        assert_eq!(lines[4]["t"], "+8 Strength");
    }
}

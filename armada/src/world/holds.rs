use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

const LAYERS: [&str; 4] = ["bare", "lt", "rt", "ltrt"];
const TICK: Duration = Duration::from_millis(200);

/// Feedback only. The game router keeps the down edge and decides tap, hold or double tap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Charge {
    layer: usize,
    started: Instant,
    fills: Instant,
    until: Instant,
}

impl Charge {
    pub fn progress(self, now: Instant) -> Option<f32> {
        if now >= self.until {
            None
        } else if now >= self.fills {
            Some(1.)
        } else {
            Some(
                now.saturating_duration_since(self.started).as_secs_f32()
                    / (self.fills - self.started).as_secs_f32(),
            )
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cooldown {
    pub ends: Instant,
    duration: f64,
}

impl Cooldown {
    fn new(at: Instant, left: f64, duration: f64) -> Option<Self> {
        (left > 0. && left <= duration && duration <= 86400.).then(|| Self {
            ends: at + Duration::from_secs_f64(left),
            duration,
        })
    }

    fn report(at: Instant, cd: &Value) -> Option<Self> {
        if cd["g"] == true || cd["g"] == 1 {
            return None;
        }
        let left = cd["l"].as_f64()?;
        Self::new(at, left, cd["d"].as_f64().unwrap_or(left))
    }

    pub fn label(self, now: Instant) -> Option<String> {
        let left = self.ends.checked_duration_since(now)?.as_secs_f64();
        if self.duration <= 1.5 || left <= 0. {
            return None;
        }
        Some(if left.ceil() >= 60. {
            format!("{}m", (left / 60.).ceil().min(999.) as u32)
        } else {
            (left.ceil() as u32).to_string()
        })
    }
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Holds {
    pressed: [Option<Charge>; 8],
    faces: [[Option<Cooldown>; 8]; 4],
    alternate: [[Option<Cooldown>; 8]; 4],
    cast: [Option<Cooldown>; 8],
    items: HashMap<u64, Cooldown>,
    actions: [[Option<Cooldown>; 8]; 4],
}

impl Holds {
    pub fn charge(&self, layer: usize, slot: usize) -> Option<Charge> {
        self.pressed[slot].filter(|c| c.layer == layer)
    }

    pub fn action_cd(
        &self,
        layer: usize,
        slot: usize,
        item: &Value,
        combat: bool,
    ) -> Option<Cooldown> {
        if item["k"] == "item" {
            return self
                .items
                .get(&item["id"].as_u64()?)
                .copied()
                .or(self.actions[layer][slot]);
        }
        self.faces[layer][slot]
            .filter(|_| combat || layer != 0)
            .or(self.actions[layer][slot])
    }

    pub fn cast_cd(&self, slot: usize, item: Option<u64>) -> Option<Cooldown> {
        match item {
            Some(id) => self.items.get(&id).copied(),
            None => self.cast[slot],
        }
    }

    pub fn hold_cd(&self, layer: usize, slot: usize) -> Option<Cooldown> {
        self.alternate[layer][slot]
    }

    pub(super) fn observe(&mut self, doc: &Map<String, Value>, at: Instant) -> bool {
        match doc["type"].as_str() {
            Some("facecd" | "holdcd" | "trigcd" | "castcd") => {
                let cooldown = |key: String| Cooldown::report(at, doc.get("k")?.get(key)?);
                match doc["type"].as_str() {
                    Some("holdcd") => {
                        self.alternate = LAYERS.map(|name| {
                            std::array::from_fn(|i| cooldown(format!("{name}:{}", i + 1)))
                        })
                    }
                    Some("trigcd") => {
                        for (layer, key) in ["lt", "rt", "lr"].into_iter().enumerate() {
                            self.faces[layer + 1] =
                                std::array::from_fn(|i| cooldown(format!("{key}{}", i + 1)));
                        }
                    }
                    Some("facecd") => {
                        self.faces[0] = std::array::from_fn(|i| cooldown((i + 1).to_string()))
                    }
                    _ => self.cast = std::array::from_fn(|i| cooldown((i + 1).to_string())),
                }
                true
            }
            Some("itemcd") => {
                self.items.clear();
                if let Some(items) = doc.get("t").and_then(Value::as_object) {
                    for (id, report) in items {
                        if let (Ok(id), Some(cd)) = (id.parse(), Cooldown::report(at, report)) {
                            self.items.insert(id, cd);
                        }
                    }
                }
                true
            }
            Some("full" | "pos") => {
                let Some(state) = doc.get("actionbar").and_then(|bar| bar.get("hudS")) else {
                    return false;
                };
                let Some(clock) = state["g"].as_f64() else {
                    return false;
                };
                let old = self.actions;
                for (layer, key) in ["n", "lt", "rt", "lr"].into_iter().enumerate() {
                    let Some(rows) = state["L"][key].as_array() else {
                        continue;
                    };
                    self.actions[layer] = [None; 8];
                    for row in rows.iter().take(8) {
                        let Some(pos @ 1..=8) = row["p"].as_u64() else {
                            continue;
                        };
                        let i = pos as usize - 1;
                        if row["cd"] == 1 && row["g"] != 1 {
                            self.actions[layer][i] = match (row["st"].as_f64(), row["du"].as_f64())
                            {
                                (Some(start), Some(duration)) => {
                                    Cooldown::new(at, start + duration - clock, duration)
                                }
                                _ => old[layer][i],
                            };
                        }
                    }
                }
                old != self.actions
            }
            Some("facecast") => {
                let Some(pos @ 1..=8) = doc.get("pos").and_then(Value::as_u64) else {
                    return false;
                };
                let current = &mut self.pressed[pos as usize - 1];
                let before = *current;
                match doc.get("hk").and_then(Value::as_str) {
                    Some("keep") => {
                        *current = None;
                        if !doc.get("dt").is_some_and(|v| v == 1 || v == true)
                            && let Some(layer) = LAYERS
                                .iter()
                                .position(|&l| doc.get("lay").is_some_and(|v| v == l))
                            && let Some(n @ 2..=6) = doc.get("need").and_then(Value::as_u64)
                        {
                            let fills = at + TICK * (n as u32 - 1);
                            *current = Some(Charge {
                                layer,
                                started: at,
                                fills,
                                until: fills + Duration::from_secs(2),
                            });
                        }
                    }
                    Some("look") => {
                        if let Some(c) = current {
                            // The first clock sample can be up to a tick after key-down.
                            c.fills += at.saturating_duration_since(c.started).min(TICK);
                        }
                    }
                    Some("ready" | "rel") => {
                        let release = doc["hk"] == "rel";
                        if release && !doc.get("kind").is_some_and(|k| k == "slothold") {
                            *current = None;
                        } else if let Some(c) = current {
                            c.fills = at;
                            if release {
                                c.until = at + TICK;
                            }
                        }
                    }
                    _ => *current = None,
                }
                before != *current
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cooldown_numbers_follow_the_same_deadline_on_both_bars_during_a_quiet_fight() {
        let at = Instant::now();
        let mut holds = Holds::default();
        for doc in [
            json!({"type":"full","actionbar":{"hudS":{"g":10,"L":{"n":[{"p":1,"cd":1,"st":5,"du":70}]}}}}),
            json!({"type":"castcd","k":{"1":{"l":65,"d":70},"2":{"l":1.5,"d":1.5},"3":{"l":2,"d":4,"g":1}}}),
            json!({"type":"trigcd","k":{"rt1":{"l":65,"d":70,"e":true}}}),
            json!({"type":"itemcd","t":{"11":{"l":65,"d":70}}}),
        ] {
            holds.observe(doc.as_object().unwrap(), at);
        }
        for cd in [
            holds.action_cd(0, 0, &Value::Null, false),
            holds.action_cd(2, 0, &Value::Null, true),
            holds.cast_cd(0, None),
            holds.cast_cd(1, Some(11)),
        ] {
            let cd = cd.unwrap();
            let label = |ms| cd.label(at + Duration::from_millis(ms));
            assert_eq!(label(0).as_deref(), Some("2m"));
            assert_eq!(label(5001).as_deref(), Some("1m"));
            assert_eq!(label(31000).as_deref(), Some("34"));
            assert_eq!(label(64999).as_deref(), Some("1"));
            assert_eq!(label(65000), None);
        }
        assert_eq!(holds.cast_cd(1, None).unwrap().label(at), None);
        assert_eq!(holds.cast_cd(2, None), None);
        holds.observe(json!({"type":"castcd"}).as_object().unwrap(), at);
        assert_eq!(holds.cast_cd(0, None), None);
    }

    #[test]
    fn router_hold_fills_the_whole_ring_and_tap_or_double_tap_never_leaves_it_behind() {
        let t = Instant::now();
        let mut holds = Holds::default();
        let press = json!({"type":"facecast","hk":"keep","pos":6,"lay":"lt","need":3});
        let send = |h: &mut Holds, v: &Value, ms| {
            h.observe(v.as_object().unwrap(), t + Duration::from_millis(ms));
        };
        send(&mut holds, &press, 0);
        assert!(holds.charge(0, 5).is_none());
        let charge = holds.charge(1, 5).unwrap();
        assert_eq!(charge.progress(t + TICK), Some(0.5));
        assert_eq!(charge.progress(t + TICK * 2), Some(1.));
        assert!(charge.progress(t + Duration::from_secs(4)).is_none());
        send(
            &mut holds,
            &json!({"type":"facecast","pos":6,"hk":"look"}),
            80,
        );
        assert!(holds.charge(1, 5).unwrap().progress(t + TICK * 2).unwrap() < 1.);
        send(
            &mut holds,
            &json!({"type":"facecast","pos":6,"hk":"ready"}),
            410,
        );
        assert_eq!(
            holds
                .charge(1, 5)
                .unwrap()
                .progress(t + Duration::from_millis(410)),
            Some(1.)
        );
        send(
            &mut holds,
            &json!({"type":"facecast","pos":6,"hk":"rel","kind":"slothold"}),
            500,
        );
        let fired = holds.charge(1, 5).unwrap();
        assert_eq!(fired.progress(t + TICK * 3), Some(1.));
        assert_eq!(fired.progress(t + TICK * 4), None);
        send(&mut holds, &press, 900);
        send(
            &mut holds,
            &json!({"type":"facecast","pos":6,"hk":"rel","kind":"slot"}),
            930,
        );
        assert_eq!(holds.charge(1, 5), None);
        let mut double = press;
        double["dt"] = json!(1);
        send(&mut holds, &double, 1000);
        assert_eq!(holds.charge(1, 5), None);
    }
}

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

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Holds {
    pressed: [Option<Charge>; 8],
    faces: [Option<Instant>; 8],
    alternate: [[Option<Instant>; 8]; 4],
}

impl Holds {
    pub fn charge(&self, layer: usize, slot: usize) -> Option<Charge> {
        self.pressed[slot].filter(|c| c.layer == layer)
    }

    pub fn face_cd(&self, slot: usize) -> Option<Instant> {
        self.faces[slot]
    }

    pub fn hold_cd(&self, layer: usize, slot: usize) -> Option<Instant> {
        self.alternate[layer][slot]
    }

    pub(super) fn observe(&mut self, doc: &Map<String, Value>, at: Instant) -> bool {
        match doc["type"].as_str() {
            Some("facecd" | "holdcd") => {
                let cooldown = |key: String| {
                    let cd = doc.get("k")?.get(key)?;
                    let left = cd["l"].as_f64().filter(|&v| v > 0. && v <= 86400.)?;
                    (cd["g"] != true && cd["g"] != 1).then(|| at + Duration::from_secs_f64(left))
                };
                if doc["type"] == "facecd" {
                    self.faces = std::array::from_fn(|i| cooldown((i + 1).to_string()));
                } else {
                    self.alternate = LAYERS
                        .map(|name| std::array::from_fn(|i| cooldown(format!("{name}:{}", i + 1))));
                }
                true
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

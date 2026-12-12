use super::*;

#[derive(Clone, PartialEq)]
pub(super) struct Binding {
    set: u8,
    pos: u8,
    combat: bool,
    alternate: &'static str,
    form: String,
}

impl Binding {
    fn pad(pad: &Value) -> Option<Self> {
        Some(Self {
            set: number(&pad["b"], 1, 4)? as u8,
            pos: number(&pad["p"], 1, 10)? as u8,
            combat: flag(&pad["fight"]),
            alternate: if !flag(&pad["hold"]) {
                ""
            } else if pad["double"] == 1 {
                "2×"
            } else {
                "H"
            },
            form: word(&pad["formName"]),
        })
    }

    pub(super) fn name(&self, display: Display) -> String {
        joined([
            chord(self.set, self.pos, display),
            self.alternate.into(),
            visible(self.combat, "In combat"),
            self.form.clone(),
        ])
    }

    pub(super) fn badge(&self, display: Display) -> String {
        let key = match self.pos {
            1..=4 => ["←", "↑", "→", "↓"][usize::from(self.pos - 1)],
            5..=8 => {
                display
                    .badge_at(display.position_of(usize::from(self.pos - 1)))
                    .unwrap()
                    .symbol
            }
            9 => "L3",
            _ => "R3",
        };
        let [left, right] = display.glyphs.shoulders().1;
        let layer = match self.set {
            2 => format!("{left}+"),
            3 => format!("{right}+"),
            4 => format!("{left}+{right}+"),
            _ => String::new(),
        };
        format!("{layer}{key} {}", self.alternate)
            .trim_end()
            .to_owned()
    }
}

// Use the confirmation immediately, including before the next map or book snapshot.
pub(super) fn collect(fields: &Value) -> HashMap<u32, Vec<Binding>> {
    let mut map = HashMap::<u32, Vec<Binding>>::new();
    let mut add = |id: &Value, binding: Binding| {
        if let Some(id) = icon_id(id) {
            let labels = map.entry(id).or_default();
            if !labels.contains(&binding) {
                labels.push(binding);
            }
        }
    };
    let bound = &fields["spellsctl"]["bound"];
    if let Some(binding) = Binding::pad(&bound["pad"]) {
        add(&bound["id"], binding);
    }
    for bank in rows(&fields["padmap"]["sets"], 4) {
        let Some(set) = number(&bank["set"], 1, 4) else {
            continue;
        };
        for slot in rows(&bank["slots"], 10) {
            let Some(pos) = number(&slot["pos"], 1, 10) else {
                continue;
            };
            let (normal, combat) = match slot["kind"].as_str() {
                Some("spell") => (slot, &Value::Null),
                Some("combat") => (&slot["o"], &slot["c"]),
                Some("fixed") => (&Value::Null, &slot["cf"]),
                _ => (&Value::Null, &Value::Null),
            };
            for (entry, fight, hold) in [
                (normal, false, false),
                (combat, true, false),
                (&slot["h"], false, true),
                (&slot["hc"], true, true),
            ] {
                if entry["item"] == true || !entry["t"].is_null() {
                    continue;
                }
                add(
                    &entry["id"],
                    Binding {
                        set: set as u8,
                        pos: pos as u8,
                        combat: fight,
                        alternate: if !hold {
                            ""
                        } else if entry["dt"] == 1 {
                            "2×"
                        } else {
                            "H"
                        },
                        form: String::new(),
                    },
                );
            }
        }
    }
    let book = &fields["spellbook"];
    for item in rows(&book["items"], 400).chain(rows(&book["pet"]["items"], 40)) {
        for binding in rows(&item["pad"], 40).filter_map(Binding::pad) {
            add(item.get("id").unwrap_or(&item["a"]), binding);
        }
    }
    map
}

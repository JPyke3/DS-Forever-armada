use super::*;
use crate::world::{Box4, PartyGeo, World};

pub(super) const fn rect(x: f32, y: f32, width: f32, height: f32) -> Rectangle {
    Rectangle {
        x,
        y,
        width,
        height,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Dock {
    Map,
    Chat,
    Quest,
    Bags,
    Party(Party),
}

impl Dock {
    pub fn same(self, other: Self) -> bool {
        match (self, other) {
            (Self::Party(a), Self::Party(b)) => a.unit == b.unit,
            _ => self == other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Party {
    pub glyph: Option<&'static str>,
    pub unit: u8,
    pub health: Rectangle,
    pub power: Rectangle,
    pub selected: bool,
    pub target: bool,
    pub live: bool,
}

impl Party {
    pub fn bars(&self) -> Rectangle {
        self.health.union(&self.power)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Layer {
    pub dock: Dock,
    pub bounds: Rectangle,
    pub covered: bool,
}

#[derive(Default)]
pub(super) struct Plan {
    pub layers: Vec<Layer>,
    pub frame: Option<Rectangle>,
    pub side: Option<Rectangle>,
    pub menu: Option<Rectangle>,
}

pub(in crate::companion) fn combat(world: &World) -> bool {
    let fields = &world.fields;
    fields["actionbar"]["hudS"]["c"] == true
        || fields["party"]["fight"] == true
        || fields["hub"]["combat"] == true
}

fn binding(keys: &Value, unit: u8, display: controller::Display) -> Option<&'static str> {
    if !keys.is_object() {
        return Some(["↑", "→", "↓", "←"][usize::from(unit) - 1]);
    }
    match keys[format!("p{unit}")].as_str()? {
        "PADDUP" => Some("↑"),
        "PADDRIGHT" => Some("→"),
        "PADDDOWN" => Some("↓"),
        "PADDLEFT" => Some("←"),
        key => controller::Face::for_key(key).map(|face| display.command_badge(face).symbol),
    }
}

impl Plan {
    pub fn visible_party(&self, unit: u8) -> bool {
        self.layers
            .iter()
            .any(|l| matches!(l.dock,Dock::Party(p) if p.unit==unit) && !l.covered)
    }

    pub fn new(
        world: &World,
        viewport: Size,
        page: Page,
        expanded: bool,
        quest_height: Option<f32>,
        bag_detail: bool,
        display: controller::Display,
    ) -> Self {
        let (w, h) = (viewport.width, viewport.height);
        let mut plan = Self::default();
        if !world.in_world {
            return plan;
        }
        let fight = combat(world);
        let y = (h - 1080.) * 0.5;
        let hub = rect((w - 96.) / 2., h - 112., 96., 96.);
        plan.menu = Some(hub);
        match page {
            Page::Room(CHAT) => plan.frame = Some(rect(16., y + 152., 792., 912.)),
            Page::Room(MAP) if expanded => {
                plan.frame = Some(rect(16., y + 136., w - 520., 792.));
                plan.side = Some(rect(w - 488., y + 136., 472., 792.));
            }
            Page::Room(MAP) => plan.frame = Some(rect(w - 880., y + 16., 864., 624.)),
            Page::Room(QUESTS) => plan.frame = Some(rect(16., y + 16., 1016., 744.)),
            Page::Room(BAGS) => {
                plan.frame = Some(rect(w - 648., h - 660., 632., 540.));
                if bag_detail {
                    plan.side = Some(rect(w - 1160., h - 560., 496., 300.));
                }
            }
            _ => {}
        }
        let map_size = if fight { 240. } else { 320. };
        let map = rect(w - map_size - 16., 16., map_size, map_size);
        plan.add(Dock::Map, map);
        if let Some(height) = quest_height {
            plan.add(
                Dock::Quest,
                rect(map.x, map.y + map_size + 8., map_size, height),
            );
        }
        plan.add(
            Dock::Chat,
            rect(
                16.,
                if fight { 16. } else { 514. },
                440.,
                if fight { 226. } else { 238. },
            ),
        );
        plan.add(Dock::Bags, rect(w - 168., h - 104., 152., 88.));
        if let Some(geo) = &world.docs.party_geo
            && geo.on
            && world.fields["party"]["on"] == true
        {
            plan.party(geo, &world.fields, viewport, display);
        }
        plan
    }

    fn add(&mut self, dock: Dock, bounds: Rectangle) {
        let covered = [self.frame, self.side, self.menu]
            .into_iter()
            .flatten()
            .any(|cover| bounds.intersection(&cover).is_some());
        self.layers.push(Layer {
            dock,
            bounds,
            covered,
        });
    }

    fn party(
        &mut self,
        geo: &PartyGeo,
        fields: &Value,
        viewport: Size,
        display: controller::Display,
    ) {
        let party = &fields["party"];
        if geo.width <= 0. || geo.height <= 0. {
            return;
        }
        let k = viewport.height as f64 / geo.height;
        let dx = (viewport.width as f64 - geo.width * k) / 2.;
        let project = |b: Box4| {
            let x = (dx + b.x * k).round();
            let y = (b.y * k).round();
            let r = rect(
                x as f32,
                y as f32,
                ((dx + (b.x + b.w) * k).round() - x) as f32,
                (((b.y + b.h) * k).round()) as f32 - y as f32,
            );
            (r.width > 0.
                && r.height > 0.
                && r.x >= 0.
                && r.y >= 0.
                && r.x + r.width <= viewport.width
                && r.y + r.height <= viewport.height)
                .then_some(r)
        };
        let selected = party["box"]
            .as_u64()
            .and_then(|n| n.checked_sub(1))
            .and_then(|i| party["m"].get(i as usize))
            .and_then(|m| m["u"].as_str());
        for row in &geo.rows {
            let Some(unit) = ["party1", "party2", "party3", "party4"]
                .iter()
                .position(|u| *u == row.unit)
                .map(|i| i as u8 + 1)
            else {
                continue;
            };
            let (Some(frame), Some(health), Some(power)) = (
                project(row.frame),
                row.health.and_then(project),
                row.power.and_then(project),
            ) else {
                continue;
            };
            let bars = health.union(&power);
            if frame.width > viewport.width / 3.
                || frame.height > viewport.height / 4.
                || bars.intersection(&frame.expand(2.)) != Some(bars)
            {
                continue;
            }
            let layer = Party {
                unit,
                health,
                power,
                glyph: binding(&fields["lbmap"], unit, display),
                selected: selected == Some(row.unit.as_str()),
                target: geo.target.as_deref() == Some(&row.unit),
                live: party["aside"].is_null() || party["fight"] == true,
            };
            let right = (health.x + health.width + 30.).max(frame.x + frame.width);
            let bottom = (bars.y + bars.height + 8.).max(frame.y + frame.height);
            self.add(
                Dock::Party(layer),
                rect(frame.x, frame.y, right - frame.x, bottom - frame.y),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::PartyRow;
    use serde_json::json;

    fn party_world() -> World {
        let mut world = World::default();
        world.in_world = true;
        world.fields =
            json!({"party":{"on":true,"aside":"bags","box":2,"m":[{"u":"player"},{"u":"party3"}]}});
        let row = |unit: &str, x| PartyRow {
            unit: unit.into(),
            frame: Box4 {
                x,
                y: 640.,
                w: 300.,
                h: 64.,
            },
            health: Some(Box4 {
                x: x + 36.,
                y: 664.,
                w: 190.,
                h: 18.,
            }),
            power: Some(Box4 {
                x: x + 36.,
                y: 684.,
                w: 190.,
                h: 10.,
            }),
        };
        world.docs.party_geo = Some(PartyGeo {
            on: true,
            width: 1920.,
            height: 1080.,
            version: None,
            target: Some("party1".into()),
            rows: vec![row("party3", 370.), row("party1", 1150.), row("pet", 800.)],
        });
        world
    }

    #[test]
    fn projected_party_follows_units_and_skips_covered_rows() {
        let world = party_world();
        let plan = Plan::new(
            &world,
            Size::new(2120., 1080.),
            Page::Room(BAGS),
            false,
            None,
            true,
            controller::State::new().display(),
        );
        let rows: Vec<_> = plan
            .layers
            .iter()
            .filter_map(|l| match l.dock {
                Dock::Party(p) => Some((l.covered, p)),
                _ => None,
            })
            .collect();
        assert_eq!(rows.len(), 2);
        assert!(!rows[0].0 && rows[0].1.selected && !rows[0].1.live);
        assert_eq!(rows[0].1.health.x, 506.);
        assert!(rows[1].0 && rows[1].1.target);
    }

    #[test]
    fn reported_shortcuts_replace_defaults_including_unbound_units() {
        let display = controller::State::new().display();
        assert_eq!(binding(&Value::Null, 3, display), Some("↓"));
        let reported = json!({"p3":"PADDLEFT"});
        assert_eq!(binding(&reported, 3, display), Some("←"));
        assert_eq!(binding(&reported, 4, display), None);
    }

    #[test]
    fn a_pod_only_covers_docks_it_intersects() {
        for (page, map, chat) in [
            (CHAT, false, true),
            (QUESTS, false, true),
            (MAP, true, false),
            (BAGS, false, false),
        ] {
            let plan = Plan::new(
                &party_world(),
                Size::new(1920., 1080.),
                Page::Room(page),
                false,
                Some(120.),
                false,
                controller::State::new().display(),
            );
            let hidden = |dock| plan.layers.iter().find(|l| l.dock == dock).unwrap().covered;
            assert_eq!((hidden(Dock::Map), hidden(Dock::Chat)), (map, chat));
        }
    }
}

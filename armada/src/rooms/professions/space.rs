use super::*;
use crate::input_controls::bags::{Action as BagAction, Intent as BagIntent, Mode};
use crate::world::CraftSpace;
use iced::widget::column;
use std::time::{Duration, Instant};

const GRID: &str = "profession-space";
const COLUMNS: usize = 6; // Interact.lua N.MS_COLS
const HEADER: f32 = 24.;
const TILE: f32 = 68.;
const GAP: f32 = 5.;

fn cursor_offset(dialog: &CraftSpace) -> f32 {
    let selected = dialog.cursor.as_deref().and_then(|key| {
        let mut parts = key.strip_prefix("bag ")?.split_whitespace();
        Some((
            parts.next()?.parse::<u64>().ok()?,
            parts.next()?.parse::<u64>().ok()?,
        ))
    });
    let Some((selected_bag, slot)) = selected else {
        return 0.;
    };
    let mut y = 0.;
    for bag in rows(&dialog.craft["space"]["bags"], 5) {
        let Some(b) = number(&bag["bag"], 0, 4) else {
            continue;
        };
        let slots = number(&bag["slots"], 1, 40).unwrap_or(0);
        y += HEADER + GAP;
        if b == selected_bag && (1..=slots).contains(&slot) {
            let row = (slot - 1) / COLUMNS as u64;
            return (y + (row as f32 - 1.) * (TILE + GAP)).max(0.);
        }
        y += slots.div_ceil(COLUMNS as u64) as f32 * (TILE + GAP);
    }
    0.
}

pub(crate) fn follow_space(dialog: &CraftSpace) -> Task<Message> {
    scrollable::scroll_to(
        scrollable::Id::new(GRID),
        scrollable::AbsoluteOffset {
            x: 0.,
            y: cursor_offset(dialog),
        },
    )
}

enum Visit {
    Taking(Instant),
    Requested(Instant),
    Grid,
    Returning(Instant),
}

pub(super) struct Trip {
    request: Intent,
    visit: Visit,
}

impl State {
    pub(crate) fn start_disenchant(&mut self, world: &World, request: Intent) -> bool {
        if !request.matches(self.page, self.recipe, self.count)
            || request.recheck_space(world).is_none()
            || !world.live_bags
            || world.fields["professions"]["cb"] != false
        {
            return false;
        }
        self.trip = Some(Trip {
            request,
            visit: Visit::Taking(Instant::now() + Duration::from_secs(6)),
        });
        true
    }

    pub(crate) fn from_craft(&self) -> bool {
        self.trip.is_some()
    }

    pub(crate) fn leave_trip(&mut self) {
        self.trip = None;
    }

    pub(crate) fn resume(&mut self) {
        if let Some(trip) = &mut self.trip {
            trip.visit = Visit::Returning(Instant::now() + Duration::from_secs(6));
        }
    }

    pub(crate) fn advance_trip(&mut self, world: &World, controls: &mut InputControls) -> bool {
        let Some(trip) = &mut self.trip else {
            return false;
        };
        if !trip.request.matches(self.page, self.recipe, self.count) {
            self.trip = None;
            return false;
        }
        let Some(recheck) = trip.request.recheck_space(world) else {
            self.trip = None;
            return false;
        };
        let ctl = &world.fields["bagsctl"];
        let bags = &world.fields["bags"];
        let mode = Mode::parse(ctl);
        let now = Instant::now();
        match trip.visit {
            Visit::Taking(until) if now < until => {
                let open = BagIntent::new(ctl, BagAction::OpenDisenchant);
                if world.live_bags && controls.can_bag_action(open, bags) {
                    controls.bag_action(open, bags);
                    trip.visit = Visit::Requested(until);
                }
            }
            Visit::Requested(until) if now < until => {
                if mode == Some(Mode::Disenchant) {
                    trip.visit = Visit::Grid;
                }
            }
            Visit::Grid => return mode == Some(Mode::Grid),
            Visit::Returning(until) if now < until => {
                if ctl["on"] != true
                    && ctl["resume"] != true
                    && world.fields["professions"]["mode"] == "page"
                    && controls.can_profession(world, &recheck)
                {
                    controls.profession_action(world, &recheck);
                    self.trip = None;
                }
            }
            _ => self.trip = None,
        }
        false
    }

    pub(crate) fn space_intent(
        &self,
        world: &World,
        dialog: &CraftSpace,
        de: bool,
    ) -> Option<Intent> {
        let key = icon_id(&dialog.craft["k"])?;
        let action = if de {
            Action::Disenchant(key)
        } else {
            Action::Back(key)
        };
        Intent::new(world, self.page?, self.recipe?, action)
    }

    pub(crate) fn back_space(&self, world: &World, controls: &mut InputControls) -> bool {
        let Some(d) = world.docs.interact.as_ref().and_then(|v| v.craft.as_ref()) else {
            return false;
        };
        if let Some(intent) = self.space_intent(world, d, false) {
            controls.profession_action(world, &intent);
            return true;
        }
        false
    }

    pub(super) fn make_space(
        &self,
        world: &World,
        dialog: &CraftSpace,
        art: &Art,
        controls: Option<&InputControls>,
        display: controller::Display,
    ) -> Pane<'static> {
        use controller::Face;

        let craft = &dialog.craft;
        let space = &craft["space"];
        let want = &space["want"];
        let mut buttons = row![game_button(
            "Back to recipe",
            world,
            controls,
            self.space_intent(world, dialog, false)
        )]
        .spacing(8);
        if craft["de"] == true {
            buttons = buttons.push(game_button(
                "Disenchant",
                world,
                controls,
                self.space_intent(world, dialog, true),
            ));
        }
        let mut content = column![
            heading("Make Space"),
            text(format!(
                "{} × {}   ·   {} / {} free slots",
                count(&craft["count"]).unwrap_or(1),
                word(&craft["name"]),
                count(&want["free"]).unwrap_or(0),
                count(&want["need"]).unwrap_or(1)
            ))
            .color(GOLD),
            buttons,
        ]
        .spacing(6);
        let cursor = dialog.cursor.as_deref();
        let rare = &space["rare"];
        if controls.is_none() {
            content = content.push(note("Inspect only. Start WoW with Respec to make space."));
        } else if !rare.is_null() {
            content = content.push(
                text(tr_format(
                    "Delete {item}? Press {accept} to confirm or {back} to cancel.",
                    &[
                        ("item", &word(&rare["name"])),
                        ("accept", &display.command_badge(Face::A).symbol),
                        ("back", &display.command_badge(Face::B).symbol),
                    ],
                ))
                .color(GOLD),
            );
        } else if space["delete"] == true {
            content = content.push(note(display.command_label(
                Face::A,
                "Use the D-pad to choose an item. Hold {button} and release to delete it.",
            )));
        }
        let mut grid = column![].spacing(GAP);
        for bag in rows(&space["bags"], 5) {
            let Some(b) = number(&bag["bag"], 0, 4) else {
                continue;
            };
            grid = grid.push(
                heading(or(word(&bag["name"]), || format!("Bag {b}")))
                    .size(18)
                    .height(HEADER),
            );
            let slots = number(&bag["slots"], 1, 40).unwrap_or(0);
            for first in (1..=slots).step_by(COLUMNS) {
                let mut tiles = row![].spacing(4);
                for n in first..first + COLUMNS as u64 {
                    if n > slots {
                        tiles = tiles.push(iced::widget::horizontal_space());
                        continue;
                    }
                    let item = rows(&bag["items"], 40)
                        .find(|i| i["slot"] == n)
                        .unwrap_or(&Value::Null);
                    let id = count(&item["id"]).unwrap_or(0);
                    let key = format!("bag {b} {n} {id}");
                    let selected = cursor == Some(&key);
                    let label = if id == 0 {
                        "Empty".into()
                    } else {
                        let name = or(word(&item["name"]), || format!("Item {id}"));
                        match count(&item["count"]) {
                            Some(n) if n > 1 => format!("{name} × {n}"),
                            _ => name,
                        }
                    };
                    if selected {
                        content = content.push(
                            text(format!("Bag {b} · Slot {n} · {label}"))
                                .size(16)
                                .color(GOLD),
                        );
                    }
                    let face = column![]
                        .push_maybe(art.icon(icon_id(&item["icon"])).map(|h| image_at(h, 26)))
                        .push(
                            text(label)
                                .size(13)
                                .color(if selected { GOLD } else { INK }),
                        );
                    tiles = tiles.push(
                        container(face)
                            .padding(4)
                            .width(Fill)
                            .height(TILE)
                            .clip(true)
                            .style(move |theme| {
                                let mut style = skin::panel(theme);
                                if selected {
                                    style.border = iced::Border::default().color(GOLD).width(2);
                                }
                                style
                            }),
                    );
                }
                grid = grid.push(tiles);
            }
        }
        content
            .push(pane_scroll(grid).id(scrollable::Id::new(GRID)))
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn follow_each_bag_from_its_own_first_row() {
        let mut d = CraftSpace {
            craft: json!({"space":{"bags":[{"bag":0,"slots":16},{"bag":2,"slots":18}]}}),
            cursor: Some("bag 2 7 104".into()),
            pad: Value::Null,
            captured: true,
        };
        assert_eq!(cursor_offset(&d), 2. * (HEADER + GAP) + 3. * (TILE + GAP));
        d.cursor = Some("lootde".into());
        assert_eq!(cursor_offset(&d), 0.);
    }
}

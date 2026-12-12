use super::*;
use crate::world::{GuideTrain, LevelSmith};
use iced::widget::column;

pub(super) fn current(world: &World, id: u32) -> Option<&LevelSmith> {
    let guide = world.docs.levelsmith.as_ref()?;
    let owner = tracking::who(world);
    let name = line(world, id)?["name"].as_str()?;
    (guide.profession.to_lowercase() == name.to_lowercase()
        && guide
            .who
            .as_ref()
            .is_none_or(|who| owner.is_empty() || who == owner))
    .then_some(guide)
}

fn matched_recipe(g: &LevelSmith, book: &Value) -> Option<u32> {
    if g.done || !g.learned {
        return None;
    }
    if let Some(rid) = g.recipe_id.and_then(|n| u32::try_from(n).ok())
        && recipe(book, rid).is_some()
    {
        return Some(rid);
    }
    let name = g.recipe.as_ref()?.to_lowercase();
    rows(&book["r"], 2000)
        .find_map(|r| (r["name"].as_str()?.to_lowercase() == name).then(|| icon_id(&r["id"]))?)
}

pub(super) fn title(g: &LevelSmith) -> &str {
    if g.done {
        tr("Route complete")
    } else {
        g.recipe
            .as_deref()
            .unwrap_or(tr("Next step not matched yet"))
    }
}

fn training(t: &GuideTrain) -> String {
    let what = t.how.clone().unwrap_or_else(|| format!("Train {}", t.rank));
    match t.status.as_str() {
        "ready" => {
            let place = t
                .trainer
                .iter()
                .chain(&t.zone)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            if place.is_empty() {
                format!("{what} now")
            } else {
                format!("{what} now · {place}")
            }
        }
        "level" => format!("{what} at level {}", t.level),
        _ => format!("{what} at skill {}", t.at),
    }
}

fn progress(g: &LevelSmith) -> String {
    if g.steps > 0 && !g.done {
        format!("Step {}/{} · {}/{}", g.step, g.steps, g.skill, g.total)
    } else {
        format!("{}/{}", g.skill, g.total)
    }
}

fn instructions(g: &LevelSmith) -> Vec<String> {
    let mut lines = Vec::new();
    if g.recipe.is_some() && !g.done {
        if g.crafts > 0 {
            let target = if g.to > 0 {
                format!(" (to skill {})", g.to)
            } else {
                String::new()
            };
            lines.push(format!("Craft {} more{target}", g.crafts));
        } else if g.to > 0 {
            lines.push(format!("Until skill {}", g.to));
        }
        if !g.learned {
            lines.push(g.get.as_ref().map_or_else(
                || "Learn it first".into(),
                |source| format!("Learn it first · {source}"),
            ));
        }
        if g.grey {
            lines.push("Grey now. This recipe no longer grants skill points.".into());
            lines.extend(g.alt.iter().cloned());
        }
        for mat in &g.mats {
            let name = mat
                .name
                .clone()
                .unwrap_or_else(|| format!("Item {}", mat.item));
            lines.push(format!("{}/{} {name}", mat.have, mat.need));
        }
    }
    if let Some(t) = &g.train
        && t.status == "ready"
    {
        lines.push(training(t));
    }
    lines
}

pub(super) fn card(g: &LevelSmith) -> (String, Vec<String>) {
    let mut lines = instructions(g);
    lines.push(progress(g));
    (title(g).into(), lines)
}

impl State {
    pub(super) fn guide_page(&self, world: &World, id: u32, g: &LevelSmith) -> Pane<'static> {
        let mut details = column![
            text(format!("LevelSmith · {}", progress(g)))
                .size(17)
                .color(GOLD),
            heading(title(g).to_owned()).size(22),
        ]
        .spacing(6);
        if current(world, id).is_none() {
            details = details.push(note("Last seen guide"));
        }
        if !g.done && g.from > 0 && g.to > 0 {
            details = details.push(note(format!("Skill {} to {}", g.from, g.to)));
        }
        let mut buttons = row![self.tracker.button(Target::Guide(id))].spacing(6);
        if let Some(rid) = matched_recipe(g, book(world, id).0) {
            buttons = buttons.push(press(
                action(text(tr("View recipe")).size(15), false),
                Message::Profession(Event::Recipe(id, rid)),
            ));
        }
        details = details.push(buttons);
        for line in instructions(g) {
            details = details.push(text(line).size(17).color(INK));
        }
        if let Some(t) = &g.train
            && t.status != "ready"
        {
            details = details.push(note(training(t)));
        }
        surface(pane_scroll(details), Surface::Detail)
            .width(Length::FillPortion(11))
            .into()
    }
}

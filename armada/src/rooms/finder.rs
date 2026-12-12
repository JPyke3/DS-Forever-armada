use super::*;
use crate::companion::focus::confirm_button;
use crate::input_controls::{
    InputControls,
    finder::{self, Target},
};
use iced::widget::column;

pub(super) struct Dungeons<'a> {
    g: &'a Value,
    category: &'a Value,
    controls: Option<&'a InputControls>,
}

impl<'a> Dungeons<'a> {
    pub(super) fn new(fields: &'a Value, controls: Option<&'a InputControls>) -> Option<Self> {
        Some(Self {
            g: &fields["groupfinder"],
            category: finder::dungeons(&fields["groupcatalogue"])?,
            controls,
        })
    }

    fn button(&self, label: String, target: Target, selected: bool) -> Pane<'static> {
        let face = action(text(label).size(17), selected).width(Fill);
        if let Some(intent) = self
            .controls
            .and_then(|c| c.finder_intent(self.category, &self.g["draft"], target))
        {
            confirm_button(face, Message::Finder(intent))
        } else {
            face.into()
        }
    }

    pub(super) fn view(&self) -> Pane<'static> {
        let draft = &self.g["draft"];
        let mut page = column![].spacing(5);
        if let Some(reason) = finder::lock(self.g) {
            page = page.push(note(or(word(&self.g["cannot"]), || tr(reason).into())));
        } else if let Some(c) = self.controls {
            if !c.finder_status().is_empty() {
                page = page.push(note(c.finder_status().to_owned()));
            } else if self.g["pad"]["rows"]["gfl"] != 51 {
                page = page.push(note(tr(
                    "Dungeon controls are unavailable at this resolution.",
                )));
            }
        } else {
            page = page.push(note(tr("Start WoW with Armada to edit this draft.")));
        }
        if draft["cat"] != 2 {
            return page
                .push(self.button(tr("Start a Dungeons draft").into(), Target::Dungeons, false))
                .into();
        }
        add_text(&mut page, word(&draft["why"]), GOLD);
        let chosen = |a: &Value| list(&draft["acts"], 512).any(|id| id == &a["id"]);
        let acts = || rows(&self.category["acts"], 512);
        let mut lines = column![].spacing(4);
        for group in rows(&self.category["grp"], 64) {
            let Some(id) = icon_id(&group["id"]) else {
                continue;
            };
            let members = || acts().filter(|a| a["g"] == id);
            let total = members().count();
            if total == 0 {
                continue;
            }
            let on = members().filter(|a| chosen(a)).count();
            let name = or(word(&group["n"]), || tr("Dungeons").into());
            lines = lines.push(self.button(
                format!("{name}   {on} / {total}"),
                Target::Group(id),
                on > 0,
            ));
        }
        for a in acts() {
            let Some(id) = icon_id(&a["id"]) else {
                continue;
            };
            let on = chosen(a);
            let name = or(word(&a["n"]), || {
                or(word(&a["full"]), || format!("{} {id}", tr("Activity")))
            });
            let label = joined([
                format!("{}  {name}", if on { "[x]" } else { "[ ]" }),
                if flag(&a["sv"]) {
                    tr("Saved").into()
                } else {
                    String::new()
                },
            ]);
            lines = lines.push(self.button(label, Target::Activity(id), on));
        }
        page.push(surface(pane_scroll(lines), Surface::List))
            .height(Fill)
            .into()
    }
}

use super::{
    BagActions, item_name,
    item_tip::{self, tooltip},
};
use crate::companion::controller::{Display, Face};
use crate::companion::focus::confirm_button;
use crate::input_controls::bags::{Action, DisenchantTarget, Mode};
use crate::localization::tr;
use crate::rooms::{
    Art, GOLD, ITEM_QUALITY, Message, Pane, Surface, action, color, heading, hint, icon_id,
    image_at, note, number, or, pane_scroll, panel, rows, skin, surface, surface_art, word,
};
use iced::widget::{Column, Space, column, container, row, scrollable, stack, text};
use iced::{Alignment, Color, Fill, Length, Task};
use serde_json::Value;

const COLUMNS: usize = 10;
const TILE: f32 = 58.;
const GAP: f32 = 4.;
const GRID: &str = "disenchant-grid";
const TIP: &str = "disenchant-tooltip";

pub(crate) fn follow_disenchant(bulk: &Value) -> Task<Message> {
    let index = number(&bulk["sel"], 1, 100).unwrap_or(1) as usize - 1;
    let scroll = |id: &'static str, y| {
        scrollable::scroll_to(
            scrollable::Id::new(id),
            scrollable::AbsoluteOffset { x: 0., y },
        )
    };
    Task::batch([
        scroll(
            GRID,
            (index / COLUMNS).saturating_sub(1) as f32 * (TILE + GAP),
        ),
        scroll(TIP, number(&bulk["xs"], 0, 1000).unwrap_or(0) as f32 * 36.),
    ])
}

impl<'a> BagActions<'a> {
    fn resuming(&self) -> bool {
        self.ctl["resume"] == true && self.ctl["bulk"].is_object()
    }

    pub fn disenchant_open(&self) -> bool {
        self.mode == Some(Mode::Disenchant) || self.resuming()
    }

    pub fn disenchant(&self, art: &Art, display: Display) -> Option<Pane<'a>> {
        if !self.disenchant_open() {
            return None;
        }
        let resume = self.resuming();
        let bulk = &self.ctl["bulk"];
        let list = bulk["list"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let list = &list[..list.len().min(100)];
        let selected = DisenchantTarget::selected(self.ctl);
        let title = or(word(&bulk["n"]), || tr("Disenchant").into());
        let header = row![]
            .push_maybe(art.icon(icon_id(&bulk["i"])).map(|icon| image_at(icon, 30)))
            .push(heading(title))
            .push(note(list.len().to_string()))
            .push(Space::with_width(Fill))
            .push_maybe(self.status().map(note))
            .align_y(Alignment::Center)
            .spacing(10);
        let mut grid = Column::new().spacing(GAP);
        for (r, entries) in list.chunks(COLUMNS).enumerate() {
            let mut line = row![].spacing(GAP).height(TILE);
            for (c, entry) in entries.iter().enumerate() {
                let active = bulk["sel"] == (r * COLUMNS + c + 1) as u64;
                line = line.push(self.disenchant_tile(entry, active, art));
            }
            for _ in entries.len()..COLUMNS {
                line = line.push(Space::with_width(Fill));
            }
            grid = grid.push(line);
        }
        if list.is_empty() {
            grid = grid.push(note(tr("Nothing to disenchant")));
        }
        let mut body = column![
            surface_art(
                pane_scroll(grid).id(scrollable::Id::new(GRID)),
                Surface::Stone,
                art.kit("ground_rock")
            )
            .height(Length::FillPortion(3))
        ]
        .spacing(6);
        let waiting = resume || self.ctl["covered"] == true || bulk["loot"] == true;
        let loot = &bulk["lw"];
        let modal = if resume || self.ctl["covered"] == true {
            None
        } else if let Some(dialog) = self.loot_window(loot, art, display) {
            Some(dialog)
        } else if !waiting && bulk["ask"].is_object() {
            let target = selected.filter(|t| Some(*t) == DisenchantTarget::parse(&bulk["ask"]));
            let name = target
                .and_then(|t| t.item(self.doc))
                .map(item_name)
                .unwrap_or_else(|| tr("Item details unavailable").into());
            Some(
                column![
                    heading(tr("Disenchant this item?")).size(21),
                    text(name),
                    row![
                        self.disenchant_button(
                            &display.command_label(Face::A, "{button}  Yes"),
                            target.map(Action::ConfirmDisenchant)
                        ),
                        self.button(
                            display.command_label(Face::B, "{button}  No"),
                            Action::Back(Mode::Disenchant)
                        )
                    ]
                    .spacing(8)
                ]
                .spacing(12),
            )
        } else {
            None
        };
        if !waiting
            && modal.is_none()
            && let Some(item) = selected.and_then(|t| t.item(self.doc))
        {
            let details = self.disenchant_tooltip(item, display);
            body = body.push(surface(details, Surface::Detail).height(Length::FillPortion(2)));
        }
        let mut window = stack![body.height(Fill)];
        if let Some(dialog) = modal {
            window = window.push(iced::widget::opaque(
                container(panel(dialog).max_width(380).padding(16))
                    .center_x(Fill)
                    .center_y(Fill)
                    .style(|_| {
                        container::Style::default().background(Color::from_rgba(0., 0., 0., 0.48))
                    }),
            ));
        }
        let status = match self.ctl["note"].as_str() {
            _ if resume || self.ctl["covered"] == true => "Finish looting in WoW.",
            _ if bulk["fight"] == true => "Cannot disenchant in combat.",
            _ if bulk["cast"].is_object() => "Disenchanting…",
            _ if bulk["busy"] == true || bulk["pending"] == true => "Waiting for WoW.",
            _ if bulk["loot"] == true => "Loot open",
            Some("de-moved") => "The item is no longer in that slot.",
            Some("de-refused" | "de-cast" | "de-nocell") => "WoW refused to disenchant this item.",
            Some("de-expired" | "de-loot-stale") => "Press again to disenchant.",
            Some("de-locked") => "Locked",
            Some("de-gameask-PAD1" | "de-gameask-PAD2") => "Confirm in WoW.",
            _ => "",
        };
        let label = if bulk["nxt"] == true {
            tr("Getting ready").to_owned()
        } else {
            display.command_label(Face::A, "{button}  Disenchant")
        };
        let back = display.command_label(
            Face::B,
            if bulk["stop"] == true {
                "{button}  Stop"
            } else {
                "{button}  Close"
            },
        );
        let footer = row![
            note(tr(status)).width(Fill),
            self.disenchant_button(&label, selected.map(Action::Disenchant)),
            self.disenchant_button(
                &back,
                bulk["ask"]
                    .is_null()
                    .then_some(Action::Back(Mode::Disenchant))
            )
        ]
        .align_y(Alignment::Center)
        .spacing(8);
        Some(
            column![header, window.height(Fill), footer]
                .spacing(7)
                .height(Fill)
                .into(),
        )
    }

    fn loot_window(
        &self,
        loot: &Value,
        art: &Art,
        display: Display,
    ) -> Option<Column<'a, Message>> {
        let drops: Vec<_> = rows(&loot["items"], 20)
            .filter(|drop| icon_id(&drop["i"]).is_some())
            .collect();
        if drops.is_empty() {
            return None;
        }
        let mut items = column![].spacing(6);
        let height = (drops.len() as f32 * 48.).min(190.);
        for drop in drops {
            let quality = number(&drop["q"], 0, 8).unwrap_or(1);
            let name = word(&drop["n"]);
            let amount = number(&drop["c"], 1, u32::MAX.into()).unwrap_or(1);
            items = items.push(
                row![]
                    .push_maybe(art.icon(icon_id(&drop["i"])).map(|icon| image_at(icon, 36)))
                    .push(
                        text(name)
                            .color(color(ITEM_QUALITY[quality as usize]))
                            .width(Fill),
                    )
                    .push_maybe((drop["lk"] == true).then(|| note(tr("Locked"))))
                    .push(note(format!("×{amount}")))
                    .height(42)
                    .spacing(10)
                    .align_y(Alignment::Center),
            );
        }
        let label = if loot["taking"] == true {
            tr("Looting…").to_owned()
        } else {
            display.command_label(Face::A, "{button}  Loot All")
        };
        Some(
            column![
                heading(tr("Items")).size(21),
                pane_scroll(items).height(height),
                self.disenchant_button(&label, Some(Action::LootAll))
            ]
            .spacing(10),
        )
    }

    fn disenchant_tooltip(&self, item: &Value, display: Display) -> Pane<'a> {
        let bulk = &self.ctl["bulk"];
        let tip = &self.ctl["tip"];
        let mut own = column![].spacing(3);
        if tip["lines"]
            .as_array()
            .is_some_and(|lines| !lines.is_empty())
        {
            own = tooltip(own, &tip["lines"]);
        } else {
            own = own.push(heading(item_name(item)).size(18));
        }
        let mut details = row![item_tip::capped(own, tip, item_tip::ROOM, 600.)].spacing(12);
        if bulk["xh"] == true {
            let mut equipped = column![heading(tr("Equipped")).size(16)].spacing(3);
            for comparison in rows(&tip["cmp"], 4) {
                equipped = tooltip(equipped, &comparison["lines"]);
            }
            details = details.push(pane_scroll(equipped).id(scrollable::Id::new(TIP)));
        } else if rows(&tip["cmp"], 1).next().is_some() {
            details = details
                .push(note(display.command_label(Face::X, "Hold {button} to compare")).color(GOLD));
        }
        details.into()
    }

    fn disenchant_button(&self, label: &str, command: Option<Action>) -> Pane<'a> {
        let face = action(text(label.to_owned()).size(16), false);
        match command.and_then(|action| self.command(action)) {
            Some(message) => confirm_button(face, message),
            None => face.into(),
        }
    }

    fn disenchant_tile(&self, entry: &Value, active: bool, art: &Art) -> Pane<'a> {
        let Some(target) = DisenchantTarget::parse(entry) else {
            return Space::with_width(Fill).into();
        };
        let item = target.item(self.doc);
        let name = item
            .map(item_name)
            .unwrap_or_else(|| tr("Item details unavailable").into());
        let icon = item.and_then(|row| art.icon(icon_id(&row["icon"])));
        let content: Pane<'a> = if let Some(icon) = icon {
            image_at(icon, 52).into()
        } else {
            text(name.clone()).size(12).center().into()
        };
        let mut tile = stack![container(content).center_x(Fill).center_y(Fill)];
        if entry["up"] == true {
            tile = tile.push(
                text("↑")
                    .shaping(text::Shaping::Advanced)
                    .size(18)
                    .color(color("#1eff00")),
            );
        }
        if entry["lk"] == true || item.is_some_and(|row| row["locked"] == true) {
            tile = tile.push(container(text(tr("Locked")).size(12)).align_bottom(Fill));
        }
        let face = action(tile, active)
            .padding(3)
            .width(Fill)
            .height(TILE)
            .clip(true)
            .style(move |theme, status| {
                let mut style = skin::button_style(
                    theme,
                    if active {
                        skin::Button::Selected
                    } else {
                        skin::Button::Bronze
                    },
                    status,
                );
                style.border.color = if active {
                    GOLD
                } else {
                    color(ITEM_QUALITY[target.quality as usize])
                };
                style.border.width = if active { 3. } else { 1. };
                style
            });
        let command = if active {
            Action::Disenchant(target)
        } else {
            Action::Select(target.slot)
        };
        let tile: Pane<'a> = match self.command(command) {
            Some(message) => confirm_button(face, message),
            None => face.into(),
        };
        hint(tile, name)
    }
}

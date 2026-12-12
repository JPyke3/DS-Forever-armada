use iced::widget::{Column, Row, Space, column, container, row, text};
use iced::{Color, Fill};
use serde_json::Value;

use crate::input_controls::{
    InputControls,
    bags::{
        Action, Direction, Intent, Item, Menu, Mode, RightClick, Slot, destroy_item,
        selected_suggestion,
    },
};
use crate::localization::{tr, tr_format};

use super::{
    GOLD, INK, Message, Pane, action, add_text, clean, coin_text, count, heading, joined, list,
    note, number, or, press, rows, skin, word,
};

pub(super) struct BagActions<'a> {
    pub doc: &'a Value,
    ctl: &'a Value,
    bind: &'a Value,
    controls: Option<&'a InputControls>,
    mode: Option<Mode>,
}

impl<'a> BagActions<'a> {
    pub fn new(fields: &'a Value, controls: Option<&'a InputControls>) -> Self {
        let ctl = &fields["bagsctl"];
        Self {
            doc: &fields["bags"],
            ctl,
            bind: &fields["spellsctl"],
            controls,
            mode: Mode::parse(ctl),
        }
    }

    pub fn cursor(&self) -> Option<Slot> {
        match self.mode {
            Some(Mode::Destroy) => Slot::parse(&self.ctl["dest"]),
            Some(Mode::DestroyPicker) => {
                selected_suggestion(self.ctl, self.doc).map(|item| item.slot)
            }
            _ if self.ctl["bar"].is_object() => None,
            _ => Slot::parse(&self.ctl["cur"]),
        }
    }

    pub fn modal(&self) -> bool {
        !matches!(self.mode, None | Some(Mode::Grid | Mode::Trash))
    }

    pub fn trash_active(&self) -> bool {
        self.mode.is_some() && self.ctl["trash"] == true
    }

    pub fn trash_button(&self) -> Pane<'a> {
        let active = self.trash_active();
        let (label, command) = if active && !self.modal() {
            ("B  Done", Action::Back(Mode::Trash))
        } else {
            ("Trash", Action::EnterTrash)
        };
        let focused = self.ctl["bar"]["k"] == "trash";
        let bar = |width, height| {
            container(Space::new(width, height)).style(move |_| {
                container::Style::default().background(if active {
                    Color::from_rgb8(255, 116, 83)
                } else {
                    GOLD
                })
            })
        };
        let can = column![bar(6, 2), bar(16, 2), bar(12, 10)]
            .spacing(1)
            .align_x(iced::Alignment::Center);
        let face = action(row![can, text(tr(label)).size(14)].spacing(6), false).style(
            move |theme, status| {
                let mut style = skin::button_style(
                    theme,
                    if active {
                        skin::Button::Red
                    } else {
                        skin::Button::Bronze
                    },
                    status,
                );
                if focused {
                    style.border.color = GOLD;
                    style.border.width = 2.0;
                }
                style
            },
        );
        match self.command(command) {
            Some(message) => press(face, message),
            None => face.into(),
        }
    }

    pub fn carrying(&self) -> bool {
        self.mode == Some(Mode::Grid) && self.ctl["pick"].is_object()
    }

    fn command(&self, action: Action) -> Option<Message> {
        let intent = Intent::new(self.ctl, action);
        self.controls
            .filter(|controls| controls.can_bag_action(intent, self.doc))
            .map(|_| Message::BagCommand(intent))
    }

    pub fn select(&self, bag: u64, slot: usize) -> Option<Message> {
        let slot = Slot {
            bag: bag.try_into().ok()?,
            slot: slot.try_into().ok()?,
        };
        self.command(Action::Select(slot))
    }

    pub fn select_item(&self, row: &Value, bag: u64, slot: usize) -> Option<Message> {
        if self.mode == Some(Mode::Trash)
            && let Some(item) = Item::parse(row)
            && let Some(request) = self.command(Action::RequestDestroy(item))
        {
            return Some(request);
        }
        self.select(bag, slot)
    }

    pub fn button(&self, label: &'static str, command: Action) -> Pane<'a> {
        self.control(label, self.command(command))
    }

    fn control(&self, label: &'static str, message: Option<Message>) -> Pane<'a> {
        let face = action(text(tr(label)).size(14), false);
        match message {
            Some(message) => press(face, message).into(),
            None => face.into(),
        }
    }

    pub fn status(&self) -> Option<String> {
        if let Some(error) = self
            .controls
            .map(InputControls::bag_status)
            .filter(|status| !status.is_empty())
        {
            return Some(tr(error).to_string());
        }
        let label = match self.ctl["note"].as_str() {
            Some("destroying") => "Waiting for WoW to confirm destruction…",
            Some("destroyed") => "Item destroyed.",
            Some("destroy-unsure") => "WoW could not confirm that the item was destroyed.",
            Some("destroy-combat") => "You cannot destroy an item in combat.",
            Some("destroy-refused") => "WoW refused to destroy the item.",
            Some("destroy-rare") if self.mode != Some(Mode::Destroy) => "Destroy this item in WoW.",
            Some("dpick-none" | "dpick-empty") => "No items suggested for destruction.",
            Some("moved" | "empty") => "The item is no longer in that slot.",
            Some("cursor") => "Put down the item on the WoW cursor first.",
            Some("placed") => "Item moved.",
            Some("split") => "Stack split.",
            Some("no-space") => "There is no empty slot for the new stack.",
            Some("equip-nouse") => "Your character cannot wear this item.",
            Some("bind-notready") => "WoW could not open the Bind box.",
            Some("take-skip-window:MerchantFrame") if self.mode.is_none() => {
                "The merchant has the controller."
            }
            _ if self.ctl["covered"] == true => "Finish looting in WoW to return to your bags.",
            _ if self.controls.is_none() => {
                "Inspect only. Start WoW with Armada to use bag controls."
            }
            _ => return None,
        };
        Some(tr(label).to_string())
    }

    fn item(&self, slot: Slot) -> Option<&'a Value> {
        slot.item(self.doc)
    }

    fn cursor_item(&self) -> Option<&'a Value> {
        self.item(self.cursor()?)
    }

    pub fn inspect(&self, mut card: Column<'a, Message>, row: &'a Value) -> Column<'a, Message> {
        if self.cursor() == Slot::parse(row) {
            let tip = &self.ctl["tip"];
            card = tooltip(card, &tip["lines"]);
            for comparison in rows(&tip["cmp"], 4) {
                card = card.push(heading(tr("Equipped")).size(15));
                card = tooltip(
                    card,
                    if comparison["diff"].is_array() {
                        &comparison["diff"]
                    } else {
                        &comparison["lines"]
                    },
                );
            }
        }
        let Some(item) = Item::parse(row) else {
            return card;
        };
        if self.mode == Some(Mode::Trash) {
            return card.push(self.button("A  Destroy", Action::RequestDestroy(item)));
        }
        let mut buttons = Row::new().spacing(7);
        if let Some(right) = RightClick::of(row, &self.doc["ctx"]) {
            buttons = buttons.push(self.button(right.word(), Action::Use(item, right)));
        }
        if self.mode == Some(Mode::Grid) {
            buttons = buttons
                .push(self.button("Move", Action::Pick(item)))
                .push(self.button("More", Action::More(item)));
        }
        card.push(buttons.wrap())
    }

    pub fn move_card(&self, slot: Option<Slot>) -> Option<Column<'a, Message>> {
        let from = Slot::parse(&self.ctl["pick"])?;
        Some(
            column![
                heading(tr("Move item")),
                note(
                    self.item(from)
                        .map(item_name)
                        .unwrap_or_else(|| tr("Item in hand").into())
                ),
                note(tr("Choose a destination slot, then put the item down.")),
                row![
                    self.control(
                        "Put down",
                        slot.filter(|slot| *slot != from)
                            .and_then(|slot| self.command(Action::Put(slot)))
                    ),
                    self.button("Cancel", Action::Drop),
                ]
                .spacing(8),
            ]
            .spacing(8),
        )
    }

    pub fn dialog(&self) -> Option<Column<'a, Message>> {
        let mode = self.mode?;
        let cancel = || self.button("Cancel", Action::Back(mode));
        let accept = |label| self.button(label, Action::Accept(mode));
        let back = || self.button("Back", Action::Back(mode));
        let name = || {
            self.cursor_item()
                .map(item_name)
                .unwrap_or_else(|| tr("Item").into())
        };
        let directions = |vertical| {
            let pairs = if vertical {
                [(Direction::Up, "Up"), (Direction::Down, "Down")]
            } else {
                [(Direction::Left, "Previous"), (Direction::Right, "Next")]
            };
            row(pairs
                .into_iter()
                .map(|(direction, label)| self.button(label, Action::Step(mode, direction))))
            .spacing(8)
        };
        Some(match mode {
            Mode::Grid | Mode::Trash => return None,
            Mode::Menu => {
                let mut menu = column![heading(tr("Item actions")), note(name())].spacing(8);
                for value in list(&self.ctl["menus"], 4) {
                    if let Some(choice) = Menu::parse(value) {
                        menu = menu.push(self.button(choice.word(), Action::Menu(choice)));
                    }
                }
                menu.push(back())
            }
            Mode::DestroyPicker => {
                let picker = &self.ctl["dpick"];
                let choose = selected_suggestion(self.ctl, self.doc)
                    .and_then(|item| self.command(Action::RequestDestroy(item)));
                self.choices("Suggested", picker, "sel", |entry| {
                    let slot = Slot::parse(entry);
                    let Some(item) = slot
                        .and_then(|slot| self.item(slot))
                        .filter(|item| item["id"] == entry["id"])
                    else {
                        return (tr("Item details unavailable").into(), None);
                    };
                    let mut name = stack_name(item);
                    if entry["sec"] == "i" {
                        name = joined([tr("This item").to_owned(), name]);
                    }
                    if let Some(value) = count(&entry["v"]) {
                        name = joined([name, coin_text(value)]);
                    }
                    (name, slot)
                })
                .push(row![self.control("Choose", choose), back()].spacing(8))
            }
            Mode::Destroy => {
                let item = self.cursor_item();
                let key = item.and_then(Item::parse);
                let verified = key
                    .filter(|key| self.ctl["itemId"].is_null() || destroy_item(self.ctl, *key))
                    .and(item);
                let rare = self.ctl["rare"] == true;
                let mut card = column![
                    heading(tr(if rare {
                        "Destroy in WoW"
                    } else {
                        "Destroy item?"
                    })),
                    note(
                        verified
                            .map(stack_name)
                            .unwrap_or_else(|| tr("Item details unavailable").into())
                    ),
                ]
                .spacing(10);
                if let Some(item) = verified {
                    for (line, tint) in super::inventory::quest_lines(item, self.doc) {
                        add_text(&mut card, line, tint);
                    }
                }
                if rare {
                    card = card
                        .push(note(tr("Rare or better items must be deleted in WoW.")))
                        .push(self.button("Okay", Action::Back(mode)));
                } else {
                    let yes =
                        action(text(tr("Yes, destroy")).size(14), false).style(|theme, status| {
                            skin::button_style(theme, skin::Button::Red, status)
                        });
                    let confirm =
                        match key.and_then(|item| self.command(Action::ConfirmDestroy(item))) {
                            Some(message) => crate::companion::focus::confirm_button(yes, message),
                            None => yes.into(),
                        };
                    card = card
                        .push(note(tr(
                            "This permanently deletes the selected item or stack.",
                        )))
                        .push_maybe(self.ctl["itemCount"].is_null().then(|| {
                            note(tr(
                                "WoW could not verify this stack. Cancel or destroy it in WoW.",
                            ))
                        }))
                        .push(row![confirm, self.button("No", Action::Back(mode))].spacing(8));
                }
                card
            }
            Mode::Split => {
                let amount = self.ctl["amount"].as_u64().unwrap_or(1);
                column![
                    heading(tr("Split stack")),
                    note(name()),
                    heading(tr_format("Amount: {amount}", &[("amount", &amount)])),
                    row![
                        self.button("−10", Action::Step(mode, Direction::Down)),
                        self.button("−1", Action::Step(mode, Direction::Left)),
                        self.button("+1", Action::Step(mode, Direction::Right)),
                        self.button("+10", Action::Step(mode, Direction::Up)),
                    ]
                    .spacing(8),
                    row![accept("Split"), cancel()].spacing(8),
                ]
                .spacing(8)
            }
            Mode::Compare => {
                let tip = &self.ctl["tip"];
                let mut card = tooltip(
                    column![heading(tr("Compare")), note(name())].spacing(8),
                    &tip["lines"],
                );
                for comparison in rows(&tip["cmp"], 4) {
                    card = card.push(heading(tr("Equipped")).size(15));
                    card = tooltip(card, &comparison["lines"]);
                }
                if tip["cmp"].is_null() {
                    card = card.push(note(tr("Waiting for WoW’s comparison.")));
                }
                card.push(back())
            }
            Mode::Bind => {
                let item = &self.bind["bitem"];
                let matches = self.bind["via"] == "bags" && item["id"] == self.ctl["boxItem"];
                let state = matches.then(|| self.bind["mode"].as_str()).flatten();
                let line = match state {
                    Some("confirm") => "Keep this binding?",
                    Some("result") => "WoW has answered the binding request.",
                    _ => "Press the button or chord to bind on your controller.",
                };
                let mut card = column![
                    heading(tr("Bind to a button")),
                    note(or(word(&item["n"]), name)),
                    note(tr(line))
                ]
                .spacing(8);
                if matches!(state, Some("confirm" | "result")) {
                    card = card.push(
                        row![
                            accept(if state == Some("confirm") {
                                "Keep"
                            } else {
                                "Okay"
                            }),
                            self.button(
                                if state == Some("confirm") {
                                    "Undo"
                                } else {
                                    "Back"
                                },
                                Action::Back(mode)
                            ),
                        ]
                        .spacing(8),
                    );
                } else {
                    card = card.push(cancel());
                }
                card
            }
            Mode::Equip => {
                let eq = &self.ctl["eq"];
                let mut card =
                    column![heading(tr("Choose equipment slot")), note(name())].spacing(8);
                for (i, target) in rows(&eq["targets"], 19).into_iter().enumerate() {
                    let name = or(word(&target["name"]), || {
                        tr_format("Slot {slot}", &[("slot", &(i + 1))])
                    });
                    let tint = if eq["at"] == (i + 1) as u64 {
                        GOLD
                    } else {
                        INK
                    };
                    add_text(&mut card, name, tint);
                    let why = word(&target["why"]);
                    if !why.is_empty() {
                        card = card.push(note(why));
                    }
                }
                card.push(directions(false))
                    .push(row![accept("Equip here"), cancel()].spacing(8))
            }
            Mode::BindAsk => column![
                heading(tr("Confirm binding in WoW")),
                note(tr("Answer the game’s equipment prompt to continue."))
            ]
            .spacing(8),
            Mode::Equipping => column![
                heading(tr("Equipping")),
                note(tr("Waiting for WoW to finish."))
            ]
            .spacing(8),
            Mode::Target => {
                let target = &self.ctl["target"];
                self.choices("Choose an item", target, "sel", |entry| {
                    (item_name(entry), None)
                })
                .push(directions(true))
                .push(row![accept("Apply"), cancel()].spacing(8))
            }
            Mode::Bulk => {
                let bulk = &self.ctl["bulk"];
                let mut card = if bulk["ask"].is_object() {
                    column![heading(tr("Disenchant this item?")), note(name())].spacing(8)
                } else {
                    self.choices("Disenchant", bulk, "sel", |entry| {
                        let slot = number(&entry["b"], 0, 5)
                            .zip(number(&entry["s"], 1, 40))
                            .map(|(bag, slot)| Slot {
                                bag: bag as u32,
                                slot: slot as u32,
                            });
                        (
                            slot.and_then(|slot| self.item(slot))
                                .map(item_name)
                                .unwrap_or_else(|| item_name(entry)),
                            slot,
                        )
                    })
                };
                if bulk["busy"] == true || bulk["loot"] == true {
                    card = card.push(note(tr("Waiting for WoW.")));
                } else if bulk["ask"].is_object() || rows(&bulk["list"], 1).next().is_some() {
                    card = card.push(note(tr(
                        "Press A on your controller to disenchant the selected item.",
                    )));
                }
                card.push(back())
            }
            Mode::Search => column![
                heading(tr("Search bags")),
                note(tr("Type in the search box above.")),
                self.button("Done", Action::EndSearch)
            ]
            .spacing(8),
            Mode::BagMenu => {
                let menu = &self.ctl["barmenu"];
                column![heading(tr("Equipped bag")), note(item_name(menu))]
                    .spacing(8)
                    .push(directions(true))
                    .push(note(tr("Use your controller to move or unequip this bag.")))
                    .push(back())
            }
            Mode::Unknown => column![note(tr(
                "Use the game controller to finish this bag action."
            ))],
        })
    }

    fn choices(
        &self,
        title: &'static str,
        values: &Value,
        index: &str,
        entry: impl Fn(&Value) -> (String, Option<Slot>),
    ) -> Column<'a, Message> {
        let mut card = column![heading(tr(title))].spacing(7);
        for (i, value) in rows(&values["list"], 240).into_iter().enumerate() {
            let (name, slot) = entry(value);
            let selected = values[index] == (i + 1) as u64;
            let face = text(name)
                .size(15)
                .width(Fill)
                .color(if selected { GOLD } else { INK });
            if let Some(message) = slot.and_then(|slot| self.command(Action::Select(slot))) {
                card = card.push(press(action(face, selected).width(Fill), message));
            } else {
                card = card.push(face);
            }
        }
        card
    }
}

fn item_name(item: &Value) -> String {
    or(word(&item["name"]), || {
        or(word(&item["n"]), || tr("Unknown item").into())
    })
}

fn stack_name(item: &Value) -> String {
    let name = item_name(item);
    match count(&item["count"]) {
        Some(count) if count > 1 => format!("{name} × {count}"),
        _ => name,
    }
}

fn tooltip<'a>(mut card: Column<'a, Message>, lines: &Value) -> Column<'a, Message> {
    for line in rows(lines, 40) {
        let left = clean(&line["t"], 350, false);
        let right = clean(&line["r"], 120, false);
        if !left.is_empty() || !right.is_empty() {
            card = card.push(
                row![
                    text(left).size(14).width(Fill).color(tint(&line["c"])),
                    text(right).size(14).color(tint(&line["rc"])),
                ]
                .spacing(6),
            );
        }
    }
    card
}

fn tint(value: &Value) -> Color {
    value
        .as_str()
        .filter(|rgb| rgb.len() == 6)
        .and_then(|rgb| u32::from_str_radix(rgb, 16).ok())
        .map(|rgb| Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
        .unwrap_or(INK)
}

use super::*;
use crate::companion::focus::confirm_button;
use crate::input_controls::{InputControls, npc::Action};
use crate::keyboard;
use crate::world::npc::{Contents, Purchase, Window};
use iced::advanced::widget::{Id, operation};
use iced::widget::column;
use iced::widget::text_editor::{Action as EditAction, Edit};
use std::sync::Arc;

const SEARCH_FIELD: &str = "auction-search";

#[derive(Debug, Clone)]
pub(crate) struct Event(Arc<Window>, Action);

#[derive(Default)]
pub(crate) struct State {
    pub(super) search: search::Search,
    cursor: String,
    selected: Option<(u64, u64)>,
    index: usize,
    item: Option<u64>,
}

pub(crate) fn window(world: &World) -> Option<&Arc<Window>> {
    world.docs.interact.as_ref()?.window.as_ref()
}

impl State {
    pub(crate) fn sync(&mut self, w: &Window) -> Task<Message> {
        let Contents::Auction(a) = &w.contents else {
            *self = Self::default();
            return Task::none();
        };
        if let Some(value) = &a.editing {
            if !self.search.is_open() {
                self.search.set_query(value);
                self.search
                    .open(a.results.iter().map(|result| result.name.clone()).collect());
                return iced::advanced::widget::operate(operation::scope(
                    Id::new(SEARCH_FIELD),
                    operation::focusable::focus_next(),
                ));
            }
        } else {
            self.search.dismiss();
        }
        let item = a.item.as_ref().map(|i| i.id);
        let moved = self.cursor != w.cursor || self.item != item;
        let old = self.index;
        if item != self.item {
            self.selected = None;
            self.index = 0;
        }
        self.item = item;
        let rows: Vec<_> = if let Some(it) = &a.item {
            it.listings
                .iter()
                .map(|r| (format!("ahrow {}", r.row), (r.id.unwrap_or_default(), 0)))
                .collect()
        } else {
            a.results
                .iter()
                .map(|r| (format!("ahres {}", r.row), (r.id, r.level)))
                .collect()
        };
        if rows.is_empty() {
            return Task::none();
        }
        let current = rows.iter().position(|(key, _)| key == &w.cursor);
        let kept = rows.iter().position(|(_, id)| Some(*id) == self.selected);
        self.index = if moved {
            current.or(kept)
        } else {
            kept.or(current)
        }
        .unwrap_or(self.index)
        .min(rows.len() - 1);
        self.selected = Some(rows[self.index].1);
        self.cursor = w.cursor.clone();
        if moved || old != self.index {
            let y = self.index as f32 / rows.len().saturating_sub(1).max(1) as f32;
            return scrollable::snap_to(
                scrollable::Id::new("auction-rows"),
                scrollable::RelativeOffset { x: 0., y },
            );
        }
        Task::none()
    }

    pub(crate) fn search_open(&self) -> bool {
        self.search.is_open()
    }

    pub(crate) fn update_search(
        &mut self,
        event: search::Event,
        world: &World,
        controls: Option<&mut InputControls>,
        options: typing::Options,
    ) {
        if !self.search.is_open() {
            return;
        }
        let action = match event {
            search::Event::Edit(EditAction::Edit(Edit::Enter)) => {
                Action::Search(self.search.query())
            }
            search::Event::Key(keyboard::Message::Close) => Action::Back,
            event => {
                self.search.update(event, options, Vec::new);
                return;
            }
        };
        if let (Some(w), Some(c)) = (window(world), controls) {
            c.npc_action(w, action);
        }
    }
}

pub(crate) fn run(
    Event(shown, action): Event,
    world: &World,
    controls: Option<&mut InputControls>,
) {
    if let (Some(w), Some(c)) = (window(world), controls)
        && Arc::ptr_eq(w, &shown)
    {
        c.npc_action(w, action);
    }
}

struct View<'a> {
    window: &'a Arc<Window>,
    controls: Option<&'a InputControls>,
}

impl View<'_> {
    fn button(&self, label: impl Into<String>, op: Action, selected: bool) -> Pane<'static> {
        self.choice(label, op, selected, false)
    }

    fn choice(
        &self,
        label: impl Into<String>,
        op: Action,
        selected: bool,
        focused: bool,
    ) -> Pane<'static> {
        let face = focus::highlight(action(text(label.into()).size(16), selected), focused);
        if self
            .controls
            .is_some_and(|c| c.npc_enabled(self.window, &op))
        {
            confirm_button(face, Message::Npc(Event(self.window.clone(), op)))
        } else {
            face.into()
        }
    }
}

pub(super) fn view<'a>(
    world: &'a World,
    state: &'a State,
    controls: Option<&'a InputControls>,
    art: &Art,
    typing: typing::Options,
) -> Pane<'a> {
    let Some(w) = window(world) else {
        return note("Waiting for WoW.").into();
    };
    let view = View {
        window: w,
        controls,
    };
    let status = if w.blocked {
        "Game controls unavailable."
    } else {
        controls.map_or(
            "Inspect only. Start WoW with Respec to use these controls.",
            InputControls::npc_status,
        )
    };
    let a = match &w.contents {
        Contents::Bank(bank) => {
            return bank_view(&view, bank, world.docs.dialogs.as_ref(), art, status);
        }
        Contents::Auction(a) => a,
    };
    let mut page = column![
        row![heading("Auction House"), note(status)]
            .spacing(18)
            .align_y(iced::Alignment::Center)
    ]
    .spacing(7);
    if let Some(keyboard) = state.search.keyboard(typing) {
        let submit = Action::Search(state.search.query());
        let field = container(state.search.field("Search auctions", false))
            .id(container::Id::new(SEARCH_FIELD))
            .width(Fill);
        return page
            .push(row![field, view.button("Search", submit, false)].spacing(8))
            .push(keyboard)
            .into();
    }
    if a.tab != "browse" {
        return page
            .push(note("Switch to Buy to browse listings."))
            .push(view.button("Buy", Action::Browse, false))
            .into();
    }
    let search = if a.search.is_empty() {
        "Search items".into()
    } else {
        format!("Search · {}", a.search)
    };
    page = page.push(
        row![
            view.choice(search, Action::Edit, false, w.cursor == "ahedit text"),
            note(a.money.map(coin_text).unwrap_or_default())
        ]
        .spacing(12)
        .align_y(iced::Alignment::Center),
    );
    if !a.answer.is_empty() {
        page = page.push(text(a.answer.clone()).color(GOLD));
    }
    if !a.ready {
        page = page.push(note("Waiting for the Auction House."));
    }
    let mut list = column![].spacing(5);
    let mut detail = column![].spacing(7);
    let tip_key;
    if let Some(it) = &a.item {
        list = list.push(text(it.name.clone()).font(SERIF).color(GOLD).size(20));
        for (i, r) in it.listings.iter().enumerate() {
            let price = r.price.map(coin_text).unwrap_or_else(|| "No buyout".into());
            let label = format!(
                "{} × {}{}",
                r.count,
                price,
                if r.mine { " · Yours" } else { "" }
            );
            list = if it.commodity {
                list.push(note(label))
            } else {
                list.push(view.choice(
                    label,
                    Action::Inspect(r.row),
                    state.index == i,
                    matches!(a.purchase, Purchase::Idle) && w.cursor == format!("ahrow {}", r.row),
                ))
            };
        }
        if it.listings.is_empty() {
            list = list.push(note("Waiting for listings…"));
        }
        let current = it.listings.get(state.index);
        tip_key = if it.commodity {
            "ahbuy".into()
        } else {
            current
                .map(|r| format!("ahrow {}", r.row))
                .unwrap_or_default()
        };
        detail = detail.push(text(it.name.clone()).size(20).color(GOLD));
        match a.purchase {
            Purchase::Idle if it.commodity => {
                detail = detail
                    .push(
                        row![
                            view.button("−", Action::Quantity(false), false),
                            text(format!("{} / {}", it.quantity, it.available)),
                            view.button("+", Action::Quantity(true), false)
                        ]
                        .align_y(iced::Alignment::Center)
                        .spacing(8),
                    )
                    .push(view.choice(
                        "Review price",
                        Action::Review(None),
                        false,
                        w.cursor == "ahbuy",
                    ));
            }
            Purchase::Idle => {
                if let Some(r) = current {
                    let price = r.price.map(coin_text).unwrap_or_else(|| "No buyout".into());
                    detail = detail
                        .push(note(format!(
                            "Listing {} · {price}",
                            r.id.unwrap_or_default()
                        )))
                        .push(view.button("Review purchase", Action::Review(Some(r.row)), false));
                }
            }
            Purchase::Review { total, count, row } => {
                let id = row.and_then(|n| it.listings.iter().find(|r| r.row == n)?.id);
                if let Some(id) = id {
                    detail = detail.push(note(format!("Listing {id}")));
                }
                detail = detail
                    .push(text(format!("Buy {count} for {}?", coin_text(total))).color(GOLD))
                    .push(view.button("Confirm purchase", Action::Confirm, true))
                    .push(view.button("Cancel", Action::Back, false));
            }
            Purchase::Waiting => detail = detail.push(note("Waiting for the total from WoW.")),
            Purchase::Changed => {
                detail = detail.push(note("The listing changed. Go back and review it again."))
            }
            Purchase::Placing => detail = detail.push(note("Waiting for the purchase result.")),
        }
    } else {
        detail = detail
            .push(view.choice("Reset", Action::Reset, false, w.cursor == "ahreset"))
            .push(view.choice(
                "Favorites",
                Action::Favorites,
                a.favorites,
                w.cursor == "ahcat fav",
            ));
        for (i, c) in a.categories.iter().enumerate() {
            detail = detail.push(view.choice(
                c.name.clone(),
                Action::Category(i),
                c.selected,
                w.cursor == format!("ahcat {}", c.key),
            ));
        }
        for (i, r) in a.results.iter().enumerate() {
            let price = r.price.map(coin_text).unwrap_or_default();
            let label = format!("{} × {} · {price}", r.name, r.count);
            list = list.push(
                row![
                    view.choice(
                        label,
                        Action::Result(i),
                        state.index == i,
                        w.cursor == format!("ahres {}", r.row)
                    ),
                    view.button("Stats", Action::Inspect(r.row), false)
                ]
                .spacing(4),
            );
        }
        if a.results.is_empty() {
            list = list.push(note("Search or choose a category."));
        }
        tip_key = a
            .results
            .get(state.index)
            .map(|r| format!("ahres {}", r.row))
            .unwrap_or_default();
    }
    if let Some((key, lines)) = &a.tip
        && (key == &tip_key || key == "ahbuy" && a.item.is_some())
    {
        let stats = column(lines.iter().map(|l| text(l.clone()).size(15).into())).spacing(3);
        detail = if a.item.is_some() {
            column![detail, stats]
        } else {
            column![stats, detail]
        }
        .spacing(8);
    }
    let list = panel(pane_scroll(list).id(scrollable::Id::new("auction-rows")))
        .height(Fill)
        .width(Length::FillPortion(3));
    let detail = panel(pane_scroll(detail))
        .height(Fill)
        .width(Length::FillPortion(2));
    let body = if a.item.is_some() {
        row![list, detail]
    } else {
        row![detail, list]
    };
    page.push(body.spacing(8).height(Fill)).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn auction_cursor_follows_the_auction_then_holds_its_position_while_empty() {
        let mut state = State::default();
        let mut refresh = |ids: &[u64], cur: &str| {
            let rows: Vec<_> = ids
                .iter()
                .enumerate()
                .map(|(i, id)| json!({"i":i+1,"auction":id,"count":1}))
                .collect();
            let d = json!({"iv":"i193","holder":"npc","nav":{"on":true,"cur":cur},"auction":{"item":{"id":5,"rows":rows}}});
            let _ = state.sync(&Window::parse(d.as_object().unwrap()).unwrap());
            state.selected
        };
        assert_eq!(refresh(&[1, 2, 3], "ahrow 2"), Some((2, 0)));
        assert_eq!(refresh(&[1, 3, 2], "ahrow 2"), Some((2, 0)));
        assert_eq!(refresh(&[], ""), Some((2, 0)));
        assert_eq!(refresh(&[1, 3], ""), Some((3, 0)));
    }
}

fn bank_view(
    view: &View,
    bank: &crate::world::npc::Bank,
    dialogs: Option<&crate::world::Dialogs>,
    art: &Art,
    status: &str,
) -> Pane<'static> {
    let mut page = column![
        row![
            heading(if bank.account { "Account Bank" } else { "Bank" }),
            note(status.to_string())
        ]
        .align_y(iced::Alignment::Center)
        .spacing(20)
    ]
    .spacing(8);
    if let Some(dialogs) = dialogs.filter(|d| !d.list.is_empty()) {
        if let [d] = dialogs.list.as_slice()
            && d.is_bank_purchase()
        {
            let mut question = column![
                text(d.text.clone().unwrap_or_default())
                    .size(22)
                    .color(GOLD)
            ]
            .spacing(12);
            if let Some(sub) = &d.sub {
                question = question.push(note(sub.clone()));
            }
            let buttons = d
                .buttons
                .iter()
                .filter(|b| matches!(b.slot, 1 | 2))
                .filter_map(|b| {
                    Some(view.button(
                        b.label.clone()?,
                        Action::Answer(Box::new(d.clone()), b.slot),
                        false,
                    ))
                });
            page = page.push(panel(question.push(tabs(buttons))));
        }
        return page
            .push(note(
                "Use WoW’s dialog if the controls are unavailable here.",
            ))
            .into();
    }
    let mut tabs_row = row![view.button("Bank", Action::Account(false), !bank.account)].spacing(6);
    if bank.account_cell.is_some() || bank.account {
        tabs_row = tabs_row.push(view.button("Account Bank", Action::Account(true), bank.account));
    }
    if let Some(money) = bank.money {
        tabs_row = tabs_row.push(note(format!("Balance · {}", coin_text(money))));
    }
    page = page.push(tabs_row.align_y(iced::Alignment::Center));
    page = page.push(tabs(bank.tabs.iter().enumerate().map(
        |(i, (_, name, _))| {
            view.choice(
                or(name.clone(), || format!("Tab {}", i + 1)),
                Action::Page(i),
                i + 1 == bank.page,
                view.window.cursor == format!("bkpage {}", i + 1),
            )
        },
    )));
    if let Some(cost) = bank.cost {
        page = page.push(
            row![
                view.button(
                    format!("Purchase tab · {}", coin_text(cost)),
                    Action::PurchaseTab,
                    false
                ),
                note(if bank.purchase {
                    "WoW will ask you to confirm."
                } else if bank.money.is_some_and(|m| m < cost) {
                    "Not enough money."
                } else {
                    "Purchase unavailable in WoW."
                })
            ]
            .spacing(10)
            .align_y(iced::Alignment::Center),
        );
    }
    let inventory = |title: &str, slots: &[crate::world::npc::BankSlot], deposit: bool| {
        let mut items = column![text(title.to_owned()).size(18).color(GOLD)].spacing(6);
        for (i, s) in slots.iter().enumerate() {
            let name = format!(
                "{} × {}",
                or(s.name.clone(), || format!("Item {}", s.id)),
                s.count
            );
            let (verb, op) = if deposit {
                ("Deposit", Action::Deposit(i))
            } else {
                ("Withdraw", Action::Withdraw(i))
            };
            let on = view.window.cursor == format!("bkslot {} {}", s.bag, s.slot);
            items = items.push(
                row![]
                    .push_maybe(art.icon(s.icon).map(|h| image_at(h, 26)))
                    .push(text(name).size(14).width(Fill))
                    .push(view.choice(verb, op, false, on))
                    .spacing(5)
                    .align_y(iced::Alignment::Center),
            );
        }
        if slots.is_empty() {
            items = items.push(note("Empty"));
        }
        panel(pane_scroll(items)).height(Fill)
    };
    page.push(
        row![
            inventory("Bank items", &bank.slots, false),
            inventory("Bags", &bank.bags, true)
        ]
        .spacing(8)
        .height(Fill),
    )
    .into()
}

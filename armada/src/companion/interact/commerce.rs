use super::*;
use crate::localization::tr_format;
use crate::world::interact::commerce::{Commerce, Listing, Refusal, Terms};
use iced::widget::{column, horizontal_rule, image};
use serde_json::Map;

const SHORT: Color = Color::from_rgb(1., 0.455, 0.4);

pub(super) struct Receipt {
    command: String,
    message: String,
    at: Instant,
}

impl Receipt {
    pub(super) fn parse(doc: &Map<String, Value>) -> Option<Self> {
        let cmd = doc.get("cmd")?.as_str()?;
        let parts = match cmd.split_whitespace().next()? {
            "buy" => 3,
            "tradein" => 4,
            _ => return None,
        };
        let command = cmd
            .split_whitespace()
            .take(parts)
            .collect::<Vec<_>>()
            .join(" ");
        let why = doc.get("why").and_then(Value::as_str);
        let message = match (doc.get("ok")?.as_bool()?, why) {
            (false, Some(reason)) => reason.chars().take(160).collect(),
            (true, Some("asks")) => tr("The game asks first").to_owned(),
            (true, _) if parts == 3 => tr_format("Bought {n}", &[("n", &doc.get("n")?.as_u64()?)]),
            _ => return None,
        };
        Some(Self {
            command,
            message,
            at: Instant::now(),
        })
    }
}

fn amount(n: u64) -> String {
    match n {
        ..100_000 => n.to_string(),
        ..10_000_000 => format!("{}k", n / 1000),
        _ => format!("{}m", n / 1_000_000),
    }
}

fn currency(name: &str) -> &str {
    if name.is_empty() {
        tr("currency")
    } else {
        name
    }
}

impl Commerce {
    pub(super) fn title(&self) -> &'static str {
        if self.vendor {
            tr("Vendor")
        } else {
            tr("Trade")
        }
    }
}

impl Companion {
    pub(super) fn commerce_card<'a>(&'a self, market: &'a Commerce) -> Element<'a, Message> {
        let head = row![
            skin::heading(market.title(), 25),
            text(market.name.as_deref().unwrap_or(""))
                .size(18)
                .width(Fill),
            text(market.money.map(rooms::coin_text).unwrap_or_default()).color(skin::GOLD),
            button(text(tr("Hide")))
                .padding([6, 12])
                .on_press(Message::ToggleCommerce(self.interact.revision))
        ]
        .spacing(14)
        .align_y(iced::Center);
        let mut list = column![].spacing(10).padding([0, 10]);
        for entry in &market.rows {
            list = list
                .push(self.listing(market, entry))
                .push(horizontal_rule(1));
        }
        if market.rows.is_empty() {
            list = list.push(text(tr("No items available.")));
        }
        let tip = self
            .window_tip()
            .and_then(|t| rooms::item_tip::card(&t.data, rooms::item_tip::WINDOW, 380., false))
            .map(|body| container(body.map(Message::Room)).width(245));
        let body = row![scrollable(list).height(Fill).width(Fill)]
            .push_maybe(tip)
            .spacing(12)
            .height(Fill);
        let mut content = column![head, body].spacing(16);
        if let Some(receipt) = &self.interact.receipt
            && receipt.at.elapsed() < Duration::from_secs(4)
            && market
                .rows
                .iter()
                .any(|r| r.item.command() == receipt.command)
        {
            content = content.push(skin::heading(&receipt.message, 18));
        }
        let hint = match &self.controls {
            None => tr("Preview only. Game actions are unavailable."),
            Some(ctrl) => ctrl
                .interact_error()
                .unwrap_or_else(|| tr("Close this window in WoW.")),
        };
        container(content.push(text(hint).size(14).style(skin::muted_text)))
            .width(Fill)
            .max_width(720)
            .max_height(580)
            .padding(20)
            .style(skin::panel)
            .into()
    }

    fn listing<'a>(&'a self, market: &Commerce, entry: &'a Listing) -> Element<'a, Message> {
        let rev = self.interact.revision;
        let item = entry.item;
        let quantity = self
            .interact
            .quantity
            .filter(|(key, _)| *key == item)
            .map_or(1, |(_, q)| q);
        let refusal = entry.refusal(quantity, market.money);
        let tint = if refusal.is_some() { SHORT } else { skin::TEXT };
        let icon = |id: Option<u32>, size: u16| {
            id.and_then(|i| self.icons.get(i))
                .map(|h| image(h).width(size).height(size))
        };
        let n = u64::from(entry.stack) * u64::from(quantity);
        let mut title = row![text(&entry.name).size(18)].spacing(6);
        if n > 1 {
            title = title.push(text(format!("×{n}")).color(skin::GOLD));
        }
        let mut details = column![title].spacing(5).width(Fill);
        let mut buttons = row![].spacing(8).align_y(iced::Center);
        match &entry.terms {
            Terms::Purchase {
                price, costs, most, ..
            } => {
                let mut line = row![].spacing(12).align_y(iced::Center);
                if *price > 0 || costs.is_empty() {
                    let price = if *price == 0 {
                        tr("Free").to_owned()
                    } else {
                        rooms::coin_text(price * u64::from(quantity))
                    };
                    line = line.push(text(price).size(15).color(tint));
                }
                for cost in costs {
                    let label = format!(
                        "{} {}",
                        amount(cost.amount * u64::from(quantity)),
                        currency(&cost.name)
                    );
                    line = line.push(
                        row![]
                            .push_maybe(icon(cost.icon, 20))
                            .push(text(label).size(15).color(tint))
                            .spacing(5)
                            .align_y(iced::Center),
                    );
                }
                details = details.push(line.wrap());
                if *most > 1 {
                    let step = |label: &'static str, count| {
                        let face = button(text(label).size(17)).padding([6, 10]);
                        if (1..=*most).contains(&count) {
                            focus::confirm_button(face, Message::Quantity(rev, item, count))
                        } else {
                            face.into()
                        }
                    };
                    buttons = buttons
                        .push(step("−", quantity - 1))
                        .push(text(quantity.to_string()))
                        .push(step("+", quantity + 1));
                }
            }
            Terms::Trade { remaining, .. } => {
                if let Some(time) = remaining {
                    details = details.push(
                        text(tr_format("Trade time left: {time}", &[("time", time)]))
                            .size(15)
                            .color(skin::GOLD),
                    );
                }
            }
        }
        if let Some(reason) = refusal {
            let why = match reason {
                Refusal::Currency(name) => {
                    tr_format("You need more {name}", &[("name", &currency(name))])
                }
                Refusal::Money => tr("Not enough money").to_owned(),
                Refusal::SoldOut => tr("Sold out").to_owned(),
                Refusal::Locked => tr("Locked").to_owned(),
                Refusal::Unavailable => tr("Unavailable").to_owned(),
            };
            details = details.push(text(why).size(15).color(SHORT));
        }
        let label = if market.vendor {
            tr("Buy")
        } else {
            tr("Add to trade")
        };
        let face = button(text(label).size(16)).padding([9, 14]);
        let action = if self.controls.is_some() && market.cell(item, quantity).is_some() {
            focus::confirm_button(face, Message::Interact(rev, Action::Submit(item, quantity)))
        } else {
            face.into()
        };
        row![]
            .push_maybe(icon(entry.icon, 40))
            .push(details)
            .push(buttons.push(action))
            .spacing(10)
            .align_y(iced::Center)
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn purchase_question_is_not_a_receipt_for_the_item() {
        let mut doc = json!({"cmd":"buy 3 7003 1:20000:5:c3149x10","ok":true,"why":"asks","n":5});
        let pending = Receipt::parse(doc.as_object().unwrap()).unwrap();
        assert_eq!(pending.message, "The game asks first");
        assert_eq!(pending.command, "buy 3 7003");
        doc["why"] = Value::Null;
        assert_eq!(
            Receipt::parse(doc.as_object().unwrap()).unwrap().message,
            "Bought 5"
        );
        doc["ok"] = json!(false);
        assert!(Receipt::parse(doc.as_object().unwrap()).is_none());
    }

    #[test]
    fn amounts_are_truncated_without_rounding_up() {
        assert_eq!(amount(99_999), "99999");
        assert_eq!(amount(125_999), "125k");
        assert_eq!(amount(10_999_999), "10m");
    }
}

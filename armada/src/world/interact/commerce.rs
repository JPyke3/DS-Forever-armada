use super::{Object, cell, doc_flag, doc_object, doc_rows, doc_text, doc_whole};
use crate::world::{Docs, count, positive_id};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Item {
    Buy { index: u32, id: u32 },
    Trade { bag: u32, slot: u32, id: u32 },
}

impl Item {
    pub(crate) fn command(self) -> String {
        match self {
            Self::Buy { index, id } => format!("buy {index} {id}"),
            Self::Trade { bag, slot, id } => format!("tradein {bag} {slot} {id}"),
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Cost {
    pub icon: Option<u32>,
    pub name: String,
    pub amount: u64,
    pub have: Option<u64>,
}

impl Cost {
    fn parse(value: &Value) -> Option<Self> {
        let c = value.as_object()?;
        Some(Self {
            icon: c.get("icon").and_then(positive_id),
            name: doc_text(c, "name", 120).unwrap_or_default(),
            amount: count(c.get("n")).filter(|n| *n > 0)?,
            have: match c.get("have") {
                None | Some(Value::Null) => None,
                v => Some(count(v)?),
            },
        })
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Terms {
    Purchase {
        price: u64,
        costs: Vec<Cost>,
        available: i64,
        purchasable: bool,
        most: u32,
    },
    Trade {
        remaining: Option<String>,
        locked: bool,
    },
}

#[derive(Debug, PartialEq)]
pub(crate) struct Listing {
    pub item: Item,
    pub name: String,
    pub icon: Option<u32>,
    pub stack: u32,
    pub terms: Terms,
    pub cell: Option<u32>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Commerce {
    pub vendor: bool,
    pub name: Option<String>,
    pub money: Option<u64>,
    pub rows: Vec<Listing>,
    pub blocked: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Refusal<'a> {
    Currency(&'a str),
    Money,
    SoldOut,
    Locked,
    Unavailable,
}

impl Listing {
    fn parse(row: &Object, merchant: Option<&Object>) -> Option<Self> {
        let id = positive_id(row.get("id")?)?;
        let (item, stack, terms) = if let Some(m) = merchant {
            let index = positive_id(row.get("i")?)?;
            let price = count(row.get("price"))?;
            let stack = positive_id(row.get("stack")?)?;
            let available = doc_whole(row, "avail").unwrap_or(-1);
            let costs = if doc_flag(row, "ext") {
                let costs = row.get("costs")?.as_array()?;
                if !(1..=5).contains(&costs.len()) {
                    return None;
                }
                costs.iter().map(Cost::parse).collect::<Option<Vec<_>>>()?
            } else {
                vec![]
            };
            let mut most = row.get("max").and_then(positive_id).unwrap_or(stack) / stack;
            let limit = m.get("qtyMax").and_then(positive_id).unwrap_or(1);
            most = most.min(limit).clamp(1, 40);
            if let Ok(left @ 1..) = u32::try_from(available) {
                most = most.min(left);
            }
            (
                Item::Buy { index, id },
                stack,
                Terms::Purchase {
                    price,
                    costs,
                    available,
                    most,
                    purchasable: row.get("buyable").is_none_or(|b| b == true),
                },
            )
        } else {
            if doc_flag(row, "bound") {
                return None;
            }
            let bag = u32::try_from(doc_whole(row, "bag")?)
                .ok()
                .filter(|n| *n <= 4)?;
            let slot = positive_id(row.get("s")?)?;
            let stack = row.get("n").and_then(positive_id).unwrap_or(1);
            (
                Item::Trade { bag, slot, id },
                stack,
                Terms::Trade {
                    remaining: doc_text(row, "lt", 100),
                    locked: doc_flag(row, "locked"),
                },
            )
        };
        Some(Self {
            item,
            stack,
            terms,
            cell: cell(row, "slot"),
            name: doc_text(row, "name", 160).unwrap_or_else(|| format!("Item {id}")),
            icon: row.get("icon").and_then(positive_id),
        })
    }

    pub(crate) fn refusal(&self, quantity: u32, money: Option<u64>) -> Option<Refusal<'_>> {
        match &self.terms {
            Terms::Trade { locked, .. } => {
                if *locked {
                    return Some(Refusal::Locked);
                }
                if quantity != 1 {
                    return Some(Refusal::Unavailable);
                }
            }
            Terms::Purchase {
                price,
                costs,
                available,
                most,
                purchasable,
            } => {
                if *available == 0 {
                    return Some(Refusal::SoldOut);
                }
                if !*purchasable || !(1..=*most).contains(&quantity) {
                    return Some(Refusal::Unavailable);
                }
                let k = u64::from(quantity);
                for cost in costs {
                    if cost.have.is_some_and(|have| have < cost.amount * k) {
                        return Some(Refusal::Currency(&cost.name));
                    }
                }
                if price * k > money.unwrap_or_default() {
                    return Some(Refusal::Money);
                }
            }
        }
        None
    }
}

impl Commerce {
    pub(in crate::world) fn parse(doc: &Object, nav: &Object) -> Option<Self> {
        if !matches!(doc.get("iv")?.as_str(), Some("i194" | "i195")) {
            return None;
        }
        let merchant = doc_object(doc, "merchant");
        let trade = doc_object(doc, "trade");
        let (name, money, rows) = match (merchant, trade) {
            (Some(m), None) => (
                doc_object(m, "npc").and_then(|n| doc_text(n, "name", 100)),
                count(m.get("money")),
                doc_rows(m, "items", 500),
            ),
            (None, Some(t)) => (doc_text(t, "who", 100), None, doc_rows(t, "bags", 200)),
            _ => return None,
        };
        let blocked = doc_flag(doc, "combat")
            || doc_object(nav, "fight").is_some()
            || trade.is_some_and(|t| {
                ["edit", "enchant", "dest"]
                    .iter()
                    .any(|key| t.contains_key(*key))
            });
        Some(Self {
            vendor: merchant.is_some(),
            name,
            money,
            blocked,
            rows: rows
                .into_iter()
                .filter_map(|r| Listing::parse(r, merchant))
                .collect(),
        })
    }

    pub(crate) fn cell(&self, item: Item, quantity: u32) -> Option<u32> {
        let mut matches = self.rows.iter().filter(|row| row.item == item);
        let row = matches.next()?;
        let cell = row.cell?;
        if self.blocked
            || matches.next().is_some()
            || row.refusal(quantity, self.money).is_some()
            || self.rows.iter().filter(|r| r.cell == Some(cell)).count() != 1
        {
            return None;
        }
        Some(cell)
    }
}

impl Docs {
    pub(crate) fn commerce(&self) -> Option<&Commerce> {
        if self.dialog().is_some() || self.space().is_some() {
            return None;
        }
        self.interact.as_ref()?.commerce.as_ref()
    }
}

use super::*;
use std::sync::Arc;

#[derive(Debug, PartialEq)]
pub(crate) struct Window {
    pub cursor: String,
    pub held: bool,
    pub close: Option<u32>,
    pub blocked: bool,
    pub contents: Contents,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Contents {
    Auction(Auction),
}

#[derive(Debug, PartialEq)]
pub(crate) struct Auction {
    pub tab: String,
    pub ready: bool,
    pub money: Option<u64>,
    pub search: String,
    pub editing: Option<String>,
    pub favorites: bool,
    pub categories: Vec<Category>,
    pub results: Vec<ResultRow>,
    pub item: Option<Item>,
    pub purchase: Purchase,
    pub answer: String,
    pub tip: Option<(String, Vec<String>)>,
    pub cells: BTreeMap<String, u32>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Category {
    pub name: String,
    pub key: String,
    pub selected: bool,
    pub slot: Option<u32>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct ResultRow {
    pub row: u32,
    pub id: u64,
    pub level: u64,
    pub name: String,
    pub price: Option<u64>,
    pub slot: Option<u32>,
    pub count: u64,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Item {
    pub id: u64,
    pub name: String,
    pub quantity: u64,
    pub available: u64,
    pub commodity: bool,
    pub listings: Vec<Listing>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Listing {
    pub row: u32,
    pub id: Option<u64>,
    pub price: Option<u64>,
    pub count: u64,
    pub mine: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Purchase {
    Idle,
    Waiting,
    Review {
        row: Option<u32>,
        total: u64,
        count: u64,
    },
    Changed,
    Placing,
}

fn positive(v: &Value) -> Option<u64> {
    v.as_u64().filter(|&n| n > 0)
}

fn column(v: &Value) -> Option<u32> {
    v.as_u64().filter(|&n| n < 40).map(|n| n as u32)
}

fn rows(v: &Value, limit: usize) -> impl Iterator<Item = &Value> {
    v.as_array()
        .into_iter()
        .flatten()
        .take(limit)
        .filter(|r| r.is_object())
}

fn label(v: &Value) -> String {
    v.as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(256)
        .collect()
}

impl Window {
    pub(crate) fn parse(doc: &Map<String, Value>) -> Option<Arc<Self>> {
        let nav = doc.get("nav").unwrap_or(&Value::Null);
        let held = nav["on"] == true && doc.get("holder").is_some_and(|v| v == "npc");
        if !held && (doc.contains_key("holder") || doc.get("mode").is_some_and(|v| v == true)) {
            return None;
        }
        let contents = match (doc.get("auction"), doc.get("bank")) {
            (Some(au), None) if au.is_object() => Contents::Auction(Auction::parse(au, doc)),
            _ => return None,
        };
        Some(Arc::new(Self {
            cursor: if held {
                label(&nav["cur"])
            } else {
                doc.get("tip").map(|t| label(&t["key"])).unwrap_or_default()
            },
            held,
            close: doc.get("act").and_then(|a| column(&a["close"])),
            blocked: doc.get("iv")?.as_str()? != "i193"
                || doc.get("combat").is_some_and(|v| v != false)
                || doc.contains_key("fight")
                || nav["fight"].is_object()
                || ["trade", "loot", "qfull", "craft"]
                    .iter()
                    .any(|k| doc.contains_key(*k)),
            contents,
        }))
    }
}

impl Item {
    fn purchase(&self, b: &Value) -> Option<Purchase> {
        if b["waiting"] == true {
            return Some(Purchase::Waiting);
        }
        let total = positive(&b["total"])?;
        let count = positive(&b["qty"])?;
        if b["armed"] != true {
            return None;
        }
        let row = if self.commodity {
            if b["kind"] != "commodity" || count != self.quantity || count > self.available {
                return None;
            }
            None
        } else {
            let id = positive(&b["auction"])?;
            let r = self.listings.iter().find(|r| r.id == Some(id))?;
            if b["kind"] != "item"
                || b["row"] != r.row
                || r.price != Some(total)
                || r.count != count
                || r.mine
            {
                return None;
            }
            Some(r.row)
        };
        Some(Purchase::Review { row, total, count })
    }
}

impl Auction {
    fn parse(au: &Value, doc: &Map<String, Value>) -> Self {
        let it = &au["item"];
        let item = positive(&it["id"]).map(|id| Item {
            id,
            name: label(&it["name"]),
            commodity: it["commodity"] == true,
            quantity: positive(&au["qty"]).unwrap_or_default(),
            available: positive(&it["avail"]).unwrap_or_default(),
            listings: rows(&it["rows"], 40)
                .filter_map(|r| {
                    Some(Listing {
                        row: positive(&r["i"]).filter(|i| *i <= 40)? as u32,
                        id: positive(&r["auction"]),
                        price: positive(&r["price"]),
                        count: positive(&r["count"])?,
                        mine: r["mine"] != false && !r["mine"].is_null(),
                    })
                })
                .collect(),
        });
        let purchase = if !au["placing"].is_null() {
            Purchase::Placing
        } else if !au["buy"].is_null() {
            item.as_ref()
                .and_then(|i| i.purchase(&au["buy"]))
                .unwrap_or(Purchase::Changed)
        } else {
            Purchase::Idle
        };
        let mut cells: BTreeMap<_, _> = au["act"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), column(v)?)))
            .collect();
        let editing = doc.get("kbd").and_then(|k| {
            if k["name"] != "ahtext" {
                return None;
            }
            if let Some(col) = column(&k["off"]) {
                cells.insert("off".into(), col);
            }
            Some(label(&k["text"]))
        });
        Self {
            tab: label(&au["tab"]),
            ready: au["ready"] == true && au["search"]["open"] != true,
            money: au["money"].as_u64(),
            search: label(&au["search"]["text"]),
            editing,
            favorites: au["fav"] == true,
            purchase,
            answer: label(&au["buyMsg"]["words"]),
            item,
            cells,
            categories: rows(&au["cats"], 80)
                .map(|r| Category {
                    name: label(&r["name"]),
                    key: label(&r["i"]),
                    selected: r["sel"] == true,
                    slot: column(&r["slot"]),
                })
                .collect(),
            results: rows(&au["results"], 60)
                .filter_map(|r| {
                    Some(ResultRow {
                        row: positive(&r["i"]).filter(|i| *i <= 60)? as u32,
                        id: positive(&r["id"])?,
                        level: r["lvl"].as_u64().unwrap_or_default(),
                        name: label(&r["name"]),
                        price: positive(&r["price"]),
                        count: positive(&r["count"]).unwrap_or_default(),
                        slot: column(&r["slot"]),
                    })
                })
                .collect(),
            tip: doc.get("tip").map(|t| {
                (
                    label(&t["key"]),
                    rows(&t["lines"], MAX_TIP_LINES)
                        .map(|l| format!("{} {}", label(&l["t"]), label(&l["r"])))
                        .collect(),
                )
            }),
        }
    }
}

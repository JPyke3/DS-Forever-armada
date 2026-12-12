use super::*;
use crate::world::npc::{Auction, Contents, Purchase, Window};
use crate::world::{Dialog, Dialogs};
use std::collections::VecDeque;
use std::sync::Arc;

const CHANGED: &str = "The window changed. Check the selection again.";
const WAIT: &str = "Waiting for WoW.";
const STALE: &str = "Waiting for current game controls.";

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    Back,
    Browse,
    Edit,
    Search(String),
    Reset,
    Favorites,
    Category(usize),
    Result(usize),
    Inspect(u32),
    Quantity(bool),
    Review(Option<u32>),
    Confirm,
    Account(bool),
    Page(usize),
    Deposit(usize),
    Withdraw(usize),
    PurchaseTab,
    Answer(Box<Dialog>, i64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Cell(pub &'static str, pub u32);

impl Cell {
    pub(super) fn aim(self, hub: &Value, pad: &Value) -> Result<TouchAim, &'static str> {
        let Self(name, col) = self;
        let (index, size) = match name {
            "ipick" => (7, 40),
            "iact" => (8, 40),
            "idlg" => (9, 40),
            "itrain" => (30, 3),
            "chq" => (23, 40),
            "chr" => (24, 40),
            "chs" => (25, 40),
            "chcmd" => (26, 4),
            "ibuy" => (27, 40),
            "iqty" => (29, 40),
            "gfl" => (51, 40),
            _ => return Err(BAD_CELL),
        };
        let row = TapRow::parse(hub, name)?;
        if hub["rows"][name] != index
            || row.columns != size
            || pad["rows"][name] != index
            || row != TapRow::parse(pad, name)?
        {
            return Err(BAD_CELL);
        }
        row.aim(col)
    }
}

pub(super) struct Report<T> {
    pub data: T,
    pub pad: Value,
    pub stamp: SystemTime,
}

impl<T> Report<T> {
    pub(super) fn taps(
        &self,
        hub: &FreshHub,
        now: Clock,
        cells: &[Cell],
    ) -> Result<Vec<Tap>, &'static str> {
        if self.stamp < hub.first_published
            || self.stamp > now.wall
            || now.wall >= self.stamp + FRESH_TIME
        {
            return Err(STALE);
        }
        cells
            .iter()
            .map(|cell| {
                let mut tap = hub.tap(cell.aim(&hub.data["pad"], &self.pad)?, now);
                tap.expires = tap.expires.min(self.stamp + FRESH_TIME);
                Ok(tap)
            })
            .collect()
    }
}

struct Search {
    letters: VecDeque<Cell>,
    len: usize,
    hash: u32,
    sent: Clock,
    verified: bool,
}

impl Search {
    fn new(word: &str, now: Clock) -> Option<Self> {
        if word.len() > 64 || word.contains('|') || word.chars().any(char::is_control) {
            return None;
        }
        let mut letters = VecDeque::from([Cell("chq", 13)]);
        let mut hash = 0;
        for byte in word.bytes() {
            hash = (hash * 31 + u32::from(byte)) % 16_777_213;
            let mut c = u32::from(byte);
            if c >= 128 {
                letters.push_back(Cell("chcmd", c / 64));
                c = 32 + c % 64;
            }
            letters.push_back(match c {
                32..=47 => Cell("chq", c - 8),
                48..=87 => Cell("chr", c - 48),
                88..=126 => Cell("chs", c - 88),
                _ => return None,
            });
        }
        Some(Self {
            letters,
            len: word.len(),
            hash,
            sent: now,
            verified: false,
        })
    }
}

#[derive(Default)]
pub(super) struct Feed {
    report: Option<Report<Arc<Window>>>,
    search: Option<Search>,
    bank_request: Option<SystemTime>,
    dialog: Option<Report<Option<Dialog>>>,
    sent: Option<Action>,
    pub status: String,
}

impl Feed {
    pub(super) fn observe(&mut self, doc: &Map<String, Value>, stamp: Option<SystemTime>) {
        let Some(stamp) = stamp else {
            *self = Self::default();
            return;
        };
        if self.report.as_ref().is_some_and(|r| r.stamp > stamp) {
            *self = Self::default();
            return;
        }
        match doc["type"].as_str() {
            Some("dialogs") => {
                let Some(popups) = Dialogs::parse(doc) else {
                    return;
                };
                if popups.list.is_empty() && popups.rolls.is_empty() {
                    if self.dialog.take().is_some() {
                        self.bank_request = None;
                        self.sent = None;
                        self.status.clear();
                    }
                    return;
                }
                let data = match popups.list.as_slice() {
                    [d] if popups.version.as_deref() == Some("d37")
                        && popups.touch
                        && popups.rolls.is_empty()
                        && d.which.as_deref() == Some("CONFIRM_BUY_BANK_TAB")
                        && (1..=4).contains(&d.id)
                        && d.on_top.is_none()
                        && d.text.is_some()
                        && d.never.is_none()
                        && !d.guarded
                        && d.delay.is_none()
                        && doc["list"].as_array().is_some_and(|rows| rows.len() == 1) =>
                    {
                        Some(d.clone())
                    }
                    _ => None,
                };
                self.dialog = Some(Report {
                    stamp,
                    data,
                    pad: doc.get("pad").cloned().unwrap_or_default(),
                });
            }
            Some("interact") => {
                let Some(data) = Window::parse(doc) else {
                    *self = Self::default();
                    return;
                };
                if self.report.as_ref().is_none_or(|r| r.data != data) {
                    let same_bank = matches!((&data.contents,self.report.as_ref().map(|r|&r.data.contents)),
                        (Contents::Bank(new),Some(Contents::Bank(old))) if new.account==old.account && new.cost==old.cost && new.tabs==old.tabs && new.page==old.page);
                    if !same_bank || data.blocked {
                        self.bank_request = None;
                    }
                    let keep = (same_bank
                        && matches!(self.sent, Some(Action::PurchaseTab | Action::Answer(..))))
                        || matches!(self.sent, Some(Action::Confirm))
                            && matches!(&data.contents,Contents::Auction(a) if matches!(a.purchase,Purchase::Review{..}));
                    if !keep {
                        self.sent = None;
                        self.status.clear();
                    }
                }
                if data.blocked
                    || !matches!(&data.contents,Contents::Auction(a) if a.editing.is_some())
                {
                    self.search = None;
                }
                self.report = Some(Report {
                    stamp,
                    pad: doc.get("pad").cloned().unwrap_or_default(),
                    data,
                });
            }
            Some("interactack")
                if doc.get("ok") == Some(&Value::Bool(false)) && self.report.is_some() =>
            {
                self.sent = None;
                self.search = None;
                self.status = doc
                    .get("why")
                    .and_then(Value::as_str)
                    .unwrap_or("WoW declined the request.")
                    .chars()
                    .take(180)
                    .collect();
            }
            Some("chatt")
                if let Some(search) = &mut self.search
                    && stamp >= search.sent.wall =>
            {
                if doc.get("field").and_then(Value::as_str) != Some("ahtext")
                    || doc.get("ok") != Some(&Value::Bool(true))
                {
                    self.search = None;
                    self.status = CHANGED.into();
                } else {
                    search.verified = search.letters.is_empty()
                        && doc.get("h").and_then(Value::as_u64) == Some(search.hash.into())
                        && doc.get("len").and_then(Value::as_u64) == Some(search.len as u64);
                }
            }
            _ => {}
        }
    }
}

fn cells(window: &Window, action: &Action) -> Option<Vec<Cell>> {
    let direct = |slot: Option<u32>| Some(vec![Cell("iact", slot?)]);
    let a = match &window.contents {
        Contents::Auction(a) => a,
        Contents::Bank(b) => {
            let transfer = |r: &crate::world::npc::BankSlot| {
                Some(vec![Cell("iqty", r.slot - 1), Cell("ibuy", r.cell?)])
            };
            return match action {
                Action::Back => direct(window.close),
                Action::Account(true) if !b.account => direct(b.account_cell),
                Action::Account(false) if b.account => direct(b.character_cell),
                Action::Page(n) if n + 1 != b.page => direct(b.tabs.get(*n)?.2),
                Action::Deposit(n) => transfer(b.bags.get(*n)?),
                Action::Withdraw(n) => transfer(b.slots.get(*n)?),
                Action::PurchaseTab if b.purchase => Some(vec![Cell("itrain", 2)]),
                _ => None,
            };
        }
    };
    let slot = |name: &str| a.cells.get(name).copied();
    let row = |i: Option<u32>, name: &str| {
        let mut v = vec![];
        if let Some(i) = i {
            v.push(Cell("iqty", i.checked_sub(1)?));
        }
        v.push(Cell("iact", slot(name)?));
        Some(v)
    };
    if a.editing.is_some() {
        return match action {
            Action::Back => direct(slot("off")),
            Action::Search(_) => direct(slot("search")),
            _ => None,
        };
    }
    if action == &Action::Back {
        return direct(
            if a.item.is_some()
                || a.tab != "browse"
                || a.favorites
                || a.categories.iter().any(|c| c.selected)
            {
                slot("back")
            } else {
                window.close
            },
        );
    }
    if action == &Action::Browse {
        return direct(slot("browse"));
    }
    if a.tab != "browse" || !a.ready {
        return None;
    }
    match (&a.purchase, action) {
        (Purchase::Review { row: i, total, .. }, Action::Confirm) if a.money? >= *total => {
            row(*i, if i.is_some() { "list" } else { "buy" })
        }
        (Purchase::Idle, Action::Inspect(i)) => row(Some(*i), "inspect"),
        (Purchase::Idle, Action::Quantity(up)) if a.item.as_ref()?.commodity => {
            direct(slot(if *up { "more" } else { "less" }))
        }
        (Purchase::Idle, Action::Review(i)) if can_review(a, *i) => row(*i, "review"),
        (Purchase::Idle, Action::Edit) => direct(slot("edit_text")),
        (Purchase::Idle, Action::Reset) => direct(slot("reset")),
        (Purchase::Idle, Action::Favorites) => Some(vec![Cell("ipick", slot("favs")?)]),
        (Purchase::Idle, Action::Category(n)) => {
            Some(vec![Cell("ipick", a.categories.get(*n)?.slot?)])
        }
        (Purchase::Idle, Action::Result(n)) if a.item.is_none() => {
            Some(vec![Cell("ibuy", a.results.get(*n)?.slot?)])
        }
        _ => None,
    }
}

fn can_review(a: &Auction, row: Option<u32>) -> bool {
    let Some(it) = &a.item else {
        return false;
    };
    if it.commodity {
        return row.is_none() && it.quantity > 0 && it.quantity <= it.available;
    }
    it.listings.iter().any(|r| {
        Some(r.row) == row
            && r.id.is_some()
            && !r.mine
            && r.price.is_some_and(|p| a.money.is_some_and(|m| m >= p))
    })
}

impl InputControls {
    pub(super) fn window_ready(&self, now: Clock) -> Result<&FreshHub, &'static str> {
        if self.pending.is_some()
            || self.state.setting.is_some()
            || self.spell_request_pending()
            || self.state.next.is_some_and(|at| now.steady < at)
        {
            return Err(WAIT);
        }
        let hub = self.state.fresh_hub(now)?;
        self.state.settings_ready(hub, now)?;
        Ok(hub)
    }

    fn npc_taps(
        &self,
        window: &Window,
        action: &Action,
        now: Clock,
    ) -> Result<Vec<Tap>, &'static str> {
        let feed = &self.state.npc;
        let report = feed.report.as_ref().ok_or(STALE)?;
        if report.data.as_ref() != window || window.blocked {
            return Err(CHANGED);
        }
        if let Action::Answer(shown, k) = action {
            let dialog = feed.dialog.as_ref().ok_or(CHANGED)?;
            let sent = feed.bank_request.ok_or(CHANGED)?;
            let Contents::Bank(bank) = &window.contents else {
                return Err(CHANGED);
            };
            if dialog.stamp < sent
                || now.wall >= sent + FRESH_TIME
                || dialog.data.as_ref() != Some(shown)
                || !matches!(k, 1 | 2)
                || (*k == 1 && !bank.purchase)
            {
                return Err(CHANGED);
            }
            let col = shown
                .buttons
                .iter()
                .find(|b| b.slot == *k && b.enabled && b.label.is_some())
                .and_then(|b| b.column)
                .filter(|col| i64::from(*col) == (shown.id - 1) * 6 + k - 1)
                .ok_or(CHANGED)?;
            let hub = self.window_ready(now)?;
            report.taps(hub, now, &[])?;
            return dialog.taps(hub, now, &[Cell("idlg", col)]);
        }
        if feed.dialog.is_some()
            || feed.bank_request.is_some() && action != &Action::Back
            || feed.sent.as_ref() == Some(action)
            || feed.search.is_some()
        {
            return Err(WAIT);
        }
        report.taps(
            self.window_ready(now)?,
            now,
            &cells(window, action).ok_or(CHANGED)?,
        )
    }

    pub(crate) fn npc_enabled(&self, window: &Window, action: &Action) -> bool {
        self.npc_taps(window, action, Clock::now()).is_ok()
    }

    pub(crate) fn npc_status(&self) -> &str {
        &self.state.npc.status
    }

    pub(crate) fn npc_action(&mut self, window: &Window, action: Action) {
        if let Err(e) = self.npc_at(window, action, Clock::now()) {
            self.state.npc.status = e.to_string();
        }
    }

    pub(super) fn npc_at(&mut self, window: &Window, action: Action, now: Clock) -> io::Result<()> {
        self.collect_reply();
        let taps = self
            .npc_taps(window, &action, now)
            .map_err(io::Error::other)?;
        if let Action::Search(word) = &action {
            self.state.npc.search =
                Some(Search::new(word, now).ok_or_else(|| {
                    io::Error::other("Use up to 64 bytes without | or line breaks.")
                })?);
            self.state.npc.status = "Checking the search with WoW…".into();
            self.advance_search(now);
        } else {
            self.post_batch(taps, PostOrigin::Npc, now.steady)?;
            let feed = &mut self.state.npc;
            feed.bank_request = matches!(action, Action::PurchaseTab).then_some(now.wall);
            feed.status = if feed.bank_request.is_some() {
                "Check WoW’s confirmation before buying."
            } else {
                WAIT
            }
            .into();
            feed.sent = Some(action);
        }
        Ok(())
    }

    pub(crate) fn leave_npc(&mut self) {
        self.state.npc.search = None;
        self.state.npc.bank_request = None;
        self.state.npc.sent = None;
    }

    pub(super) fn advance_search(&mut self, now: Clock) {
        let Some(mut search) = self.state.npc.search.take() else {
            return;
        };
        let Some(report) = &self.state.npc.report else {
            return;
        };
        if now.steady >= search.sent.steady + FRESH_TIME {
            self.state.npc.status = "WoW did not verify the search.".into();
            return;
        }
        if self.pending.is_some()
            || self.state.next.is_some_and(|at| now.steady < at)
            || search.letters.is_empty() && !search.verified
        {
            self.state.npc.search = Some(search);
            return;
        }
        let mut batch = Vec::new();
        if search.verified {
            // Submit only to the auction field, never to Chat's Send cell.
            let Contents::Auction(a) = &report.data.contents else {
                return;
            };
            let Some(&col) = a.cells.get("search") else {
                return;
            };
            batch.push(Cell("iact", col));
        } else {
            // TapPad ignores a repeated cell within 250 ms.
            while let Some(&next) = search.letters.front() {
                if batch.contains(&next) {
                    break;
                }
                batch.push(next);
                search.letters.pop_front();
            }
        }
        let taps = self
            .window_ready(now)
            .and_then(|hub| report.taps(hub, now, &batch));
        match taps
            .map_err(io::Error::other)
            .and_then(|taps| self.post_batch(taps, PostOrigin::Npc, now.steady))
        {
            Ok(()) if !search.verified => self.state.npc.search = Some(search),
            Ok(()) => self.state.npc.status = WAIT.into(),
            Err(e) => self.state.npc.status = e.to_string(),
        }
    }
}

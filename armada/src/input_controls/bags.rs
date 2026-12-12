use super::*;

const USE_WINDOW: Duration = Duration::from_secs(1);
const TAKE_RETRY: Duration = Duration::from_millis(1500);
const CHANGED: &str = "Your bags changed. Select the item again.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Slot {
    pub bag: u32,
    pub slot: u32,
}

impl Slot {
    pub(crate) fn parse(value: &Value) -> Option<Self> {
        Some(Self {
            bag: integer(&value["bag"], 0, 5)?,
            slot: integer(&value["slot"], 1, 40)?,
        })
    }

    fn is_in(self, bags: &Value) -> bool {
        bags["bags"].as_array().is_some_and(|layout| {
            layout.iter().any(|bag| {
                bag["bag"] == self.bag && integer(&bag["slots"], self.slot, 40).is_some()
            })
        })
    }

    pub(crate) fn item(self, bags: &Value) -> Option<&Value> {
        let mut matches = bags["items"]
            .as_array()?
            .iter()
            .filter(|row| Self::parse(row) == Some(self));
        let row = matches.next()?;
        matches.next().is_none().then_some(row)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub slot: Slot,
    pub id: u32,
    count: Option<u32>,
}

impl Item {
    pub(crate) fn parse(value: &Value) -> Option<Self> {
        Some(Self {
            slot: Slot::parse(value)?,
            id: integer(&value["id"], 1, u32::MAX)?,
            count: integer(&value["count"], 1, u32::MAX),
        })
    }

    fn find(self, bags: &Value) -> Option<&Value> {
        if !self.slot.is_in(bags) {
            return None;
        }
        let row = self.slot.item(bags)?;
        (Self::parse(row) == Some(self)).then_some(row)
    }

    pub(crate) fn home_tip(self, bags: &Value) -> Option<&Value> {
        let answer = &bags["htip"];
        (Slot::parse(answer) == Some(self.slot) && answer["id"] == self.id)
            .then_some(&answer["tip"])
            .filter(|tip| tip.is_object() && (tip["key"].is_null() || self.matches_tip(tip)))
    }

    pub(crate) fn matches_tip(self, tip: &Value) -> bool {
        tip["key"] == format!("bag {} {} {}", self.slot.bag, self.slot.slot, self.id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Grid,
    Trash,
    Menu,
    DestroyPicker,
    Destroy,
    Split,
    Compare,
    Bind,
    Equip,
    BindAsk,
    Equipping,
    Target,
    Disenchant,
    Search,
    BagMenu,
    Unknown,
}

impl Mode {
    pub(crate) fn parse(ctl: &Value) -> Option<Self> {
        (ctl["on"] == true).then(|| match ctl["mode"].as_str() {
            Some("grid") if ctl["trash"] == true => Self::Trash,
            Some("grid") => Self::Grid,
            Some("menu") => Self::Menu,
            Some("dpick") => Self::DestroyPicker,
            Some("destroy") => Self::Destroy,
            Some("split") => Self::Split,
            Some("compare") => Self::Compare,
            Some("bindbox") => Self::Bind,
            Some("equip") => Self::Equip,
            Some("bindask") => Self::BindAsk,
            Some("equipping") => Self::Equipping,
            Some("target") => Self::Target,
            Some("bulk") => Self::Disenchant,
            Some("search") => Self::Search,
            Some("barmenu") => Self::BagMenu,
            _ => Self::Unknown,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DisenchantTarget {
    pub slot: Slot,
    pub id: u32,
    pub quality: u32,
}

impl DisenchantTarget {
    pub(crate) fn parse(entry: &Value) -> Option<Self> {
        Some(Self {
            slot: Slot {
                bag: integer(&entry["b"], 0, 5)?,
                slot: integer(&entry["s"], 1, 40)?,
            },
            id: integer(&entry["id"], 1, u32::MAX)?,
            quality: integer(&entry["q"], 2, 8)?,
        })
    }

    pub(crate) fn item(self, bags: &Value) -> Option<&Value> {
        let item = self.slot.item(bags)?;
        (item["id"] == self.id && item["quality"] == self.quality).then_some(item)
    }

    pub(crate) fn selected(ctl: &Value) -> Option<Self> {
        let bulk = &ctl["bulk"];
        let index = integer(&bulk["sel"], 1, 100)? as usize - 1;
        let entry = &bulk["list"][index];
        let target = Self::parse(entry)?;
        (Slot::parse(&ctl["cur"]) == Some(target.slot) && ctl["cursorItem"] == target.id)
            .then_some(target)
    }

    fn ready(ctl: &Value, bags: &Value) -> Option<Self> {
        let bulk = &ctl["bulk"];
        let target = Self::selected(ctl)?;
        let row = target.item(bags)?;
        let mut entries = bulk["list"]
            .as_array()?
            .iter()
            .filter(|entry| Self::parse(entry).is_some_and(|other| other.slot == target.slot));
        (entries.next()?["lk"] != true
            && entries.next().is_none()
            && target.slot.is_in(bags)
            && row["count"] == 1
            && row["locked"] != true
            && bulk["loot"] != true
            && bulk["lw"].is_null())
        .then_some(target)
    }
}

fn disenchant_active(ctl: &Value) -> bool {
    let bulk = &ctl["bulk"];
    Mode::parse(ctl) == Some(Mode::Disenchant)
        && ctl["armada"] == true
        && ctl["trash"] == false
        && ctl["bar"].is_null()
        && ctl["pick"].is_null()
        && ctl["covered"] != true
        && ctl["resume"] != true
        && bulk["fight"] != true
        && bulk["busy"] != true
        && bulk["cast"].is_null()
        && bulk["nxt"] != true
        && bulk["xh"] != true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Menu {
    Split,
    Bind,
    Destroy,
    Compare,
}

impl Menu {
    pub(crate) fn parse(value: &Value) -> Option<Self> {
        Some(match value.as_str()? {
            "split" => Self::Split,
            "bind" => Self::Bind,
            "destroy" => Self::Destroy,
            "compare" => Self::Compare,
            _ => return None,
        })
    }

    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Split => "Split stack",
            Self::Bind => "Bind to a button",
            Self::Destroy => "Destroy",
            Self::Compare => "Compare",
        }
    }

    pub(crate) fn enabled(self, ctl: &Value) -> bool {
        ctl["menus"].as_array().is_some_and(|names| {
            names
                .iter()
                .enumerate()
                .any(|(i, name)| Self::parse(name) == Some(self) && ctl["usable"][i] == true)
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RightClick {
    Sell,
    NoSale,
    Deposit,
    Attach,
    Trade,
    Auction,
    StartQuest,
    Read,
    Locked,
    Open,
    Equip,
    Use,
}

impl RightClick {
    pub(crate) fn of(item: &Value, ctx: &Value) -> Option<Self> {
        Some(match ctx.as_str() {
            Some("merchant") if item["noValue"] == true => Self::NoSale,
            Some("merchant") => Self::Sell,
            Some("bank" | "guildbank") => Self::Deposit,
            Some("mail") => Self::Attach,
            Some("trade") => Self::Trade,
            Some("auction") => Self::Auction,
            _ if item["qstart"] == true => Self::StartQuest,
            _ if item["readable"] == true => Self::Read,
            _ if item["lockedBox"] == true => Self::Locked,
            _ if item["opens"] == true => Self::Open,
            _ if item["equip"]
                .as_str()
                .is_some_and(|w| !w.is_empty() && w != "INVTYPE_NON_EQUIP_IGNORE") =>
            {
                Self::Equip
            }
            _ if item["use"] == true => Self::Use,
            _ => return None,
        })
    }

    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Sell => "Sell",
            Self::NoSale => "No sale",
            Self::Deposit => "Deposit",
            Self::Attach => "Attach",
            Self::Trade => "Trade",
            Self::Auction => "Auction",
            Self::StartQuest => "Start Quest",
            Self::Read => "Read",
            Self::Locked => "Locked",
            Self::Open => "Open",
            Self::Equip => "Equip",
            Self::Use => "Use",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    HomeTip(Item),
    Select(Slot),
    Use(Item, RightClick),
    More(Item),
    Pick(Item),
    Put(Slot),
    Drop,
    Menu(Menu),
    EnterTrash,
    Suggested,
    RequestDestroy(Item),
    ConfirmDestroy(Item),
    Accept(Mode),
    Back(Mode),
    Step(Mode, Direction),
    Sort,
    OpenDisenchant,
    Disenchant(DisenchantTarget),
    ConfirmDisenchant(DisenchantTarget),
    LootAll,
    EndSearch,
}

impl Action {
    fn offer(self, ctl: &Value) -> Option<u32> {
        match self {
            Self::ConfirmDestroy(_) => integer(&ctl["confirmCol"], 8, 9),
            Self::Disenchant(_) | Self::ConfirmDisenchant(_) => {
                integer(&ctl["bulk"]["col"], 40, 59)
            }
            Self::LootAll => integer(&ctl["bulk"]["lw"]["col"], 40, 59),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReportKey {
    sid: u64,
    seq: u64,
}

impl ReportKey {
    fn parse(ctl: &Value) -> Option<Self> {
        Some(Self {
            sid: ctl["sid"].as_u64()?,
            seq: ctl["seq"].as_u64()?,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Intent {
    key: Option<ReportKey>,
    action: Action,
    offer: Option<u32>,
}

impl Intent {
    pub(crate) fn new(ctl: &Value, action: Action) -> Self {
        Self {
            key: ReportKey::parse(ctl),
            action,
            offer: action.offer(ctl),
        }
    }

    pub(crate) fn selects_slot(self) -> bool {
        matches!(self.action, Action::Select(_))
    }
}

pub(crate) fn live_publication(
    line: &[u8],
    started: SystemTime,
    now: SystemTime,
) -> Option<SystemTime> {
    let stamp = publication_time(line, now)?;
    (stamp >= started && now.duration_since(stamp).is_ok_and(|age| age < FRESH_TIME))
        .then_some(stamp)
}

pub(crate) fn controller(doc: &Map<String, Value>) -> Option<&Value> {
    match doc.get("type")?.as_str()? {
        "full" | "pos" => doc.get("bags")?.get("ctl"),
        "bagsctl" => doc.get("ctl"),
        _ => None,
    }
    .filter(|ctl| ctl["on"].is_boolean())
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Cell {
    row: String,
    col: u32,
}

impl Cell {
    fn new(row: impl Into<String>, col: u32) -> Self {
        Self {
            row: row.into(),
            col,
        }
    }

    fn bag(slot: Slot) -> Self {
        Self::new(format!("bag{}", slot.bag), slot.slot - 1)
    }

    fn aim(&self, pad: &Value) -> Result<TouchAim, &'static str> {
        TapRow::parse(pad, &self.row)?.aim(self.col)
    }
}

fn move_cursor(slot: Slot, enhanced: bool) -> Option<Vec<Cell>> {
    if !enhanced {
        return None;
    }
    Some(vec![
        Cell::new("bagsort", slot.bag + 1),
        Cell::new("bmv", slot.slot - 1),
    ])
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RoutedUse {
    Bag(Slot, u32),
    Inventory(u32),
    Disenchant(DisenchantTarget, u32),
}

impl RoutedUse {
    fn cell(self, ctl: &Value, bags: &Value, combat: bool) -> Option<Cell> {
        if ctl["covered"] == true || routed_use(ctl)? != self {
            return None;
        }
        match self {
            Self::Bag(slot, id) if slot.is_in(bags) && slot.item(bags)?["id"] == id => {
                Some(Cell::bag(slot))
            }
            Self::Inventory(col) => Some(Cell::new("binv", col)),
            Self::Disenchant(target, col)
                if !combat && DisenchantTarget::ready(ctl, bags)? == target =>
            {
                Some(Cell::new("binv", col))
            }
            _ => None,
        }
    }
}

fn routed_use(ctl: &Value) -> Option<RoutedUse> {
    let request = &ctl["use"];
    if ctl["on"] != true
        || ctl["trash"] == true
        || request["seq"].as_u64()? != ctl["seq"].as_u64()?
    {
        return None;
    }
    if Mode::parse(ctl) == Some(Mode::Disenchant) {
        return match ctl["note"].as_str()? {
            "de-stop" if request["stopcast"] == true && ctl["bulk"]["stop"] == true => {
                Some(RoutedUse::Inventory(39))
            }
            "de-stopping" if request["stop"] == true => Some(RoutedUse::Inventory(19)),
            "de-go" | "de-go-asked"
                if disenchant_active(ctl)
                    && ctl["bulk"]["pending"] == true
                    && ctl["bulk"]["ask"].is_null() =>
            {
                let target = DisenchantTarget::selected(ctl)?;
                if Slot::parse(request)? != target.slot
                    || request["id"] != target.id
                    || (target.quality >= 3) != (ctl["note"] == "de-go-asked")
                {
                    return None;
                }
                Some(RoutedUse::Disenchant(
                    target,
                    integer(&request["cell"], 20, 38)?,
                ))
            }
            _ => None,
        };
    }
    if matches!(ctl["note"].as_str(), Some("de-go" | "de-go-asked"))
        || (!request["cell"].is_null() && !request["id"].is_null())
    {
        return None;
    }
    let inventory_cell = if request["stop"] == true {
        Some(19)
    } else if request["stopcast"] == true {
        Some(39)
    } else {
        integer(&request["inv"], 1, 19)
            .map(|slot| slot - 1)
            .or_else(|| integer(&request["cell"], 20, 38))
    };
    inventory_cell.map(RoutedUse::Inventory).or_else(|| {
        Some(RoutedUse::Bag(
            Slot::parse(request)?,
            integer(&request["id"], 1, u32::MAX)?,
        ))
    })
}

pub(crate) fn destroy_item(ctl: &Value, item: Item) -> bool {
    Slot::parse(&ctl["dest"]) == Some(item.slot)
        && ctl["itemId"] == item.id
        && ctl["itemCount"]
            .as_u64()
            .is_none_or(|n| item.count.map(u64::from) == Some(n))
}

pub(crate) fn selected_suggestion(ctl: &Value, bags: &Value) -> Option<Item> {
    let picker = &ctl["dpick"];
    let index = integer(&picker["sel"], 1, 240)? as usize - 1;
    let entry = &picker["list"][index];
    let item = Item::parse(Slot::parse(entry)?.item(bags)?)?;
    (entry["id"] == item.id).then_some(item)
}

fn route(intent: Intent, ctl: &Value, bags: &Value, combat: bool) -> Option<Vec<Cell>> {
    if intent.key != ReportKey::parse(ctl)
        || ctl["covered"] == true
        || intent.offer != intent.action.offer(ctl)
    {
        return None;
    }
    let mode = Mode::parse(ctl);
    let grid = mode == Some(Mode::Grid);
    let cursor = Slot::parse(&ctl["cur"]);
    let carrying = Slot::parse(&ctl["pick"]).is_some();
    let on_item = |item: Item| {
        cursor == Some(item.slot)
            && ctl["bar"].is_null()
            && ctl["cursorItem"]
                .as_u64()
                .is_none_or(|id| id == u64::from(item.id))
            && item.find(bags).is_some()
    };
    let touch = |col| Some(vec![Cell::new("bmvq", col)]);
    let enhanced = ctl["armada"] == true;
    let can_destroy = enhanced && intent.key.is_some() && !combat && ctl["pick"].is_null();
    let bulk = &ctl["bulk"];
    let can_press =
        || intent.key.is_some() && !combat && disenchant_active(ctl) && bulk["pending"] != true;
    let accept = || enhanced.then(|| vec![Cell::new("bagsort", 7)]);
    let utility = || (enhanced && ctl["utilityCol"] == 16).then(|| vec![Cell::new("bagsort", 16)]);
    match intent.action {
        Action::HomeTip(item)
            if ctl["on"] == false
                && ctl["resume"] != true
                && ctl["pick"].is_null()
                && bags["mv"]["r"] == "bmv"
                && bags["mv"]["n"] == "bagsort"
                && bags["mv"]["b"] == 10
                && item.home_tip(bags).is_none() =>
        {
            item.find(bags)?;
            // bags-htip1 uses the shared row's bag name, not Armada's cursor columns.
            Some(vec![
                Cell::new("bmvq", 27),
                Cell::new("bmvq", 14),
                Cell::new("bagsort", 10 + item.slot.bag),
                Cell::new("bmv", item.slot.slot - 1),
            ])
        }
        Action::Select(slot)
            if slot.is_in(bags)
                && matches!(mode, Some(Mode::Grid | Mode::Trash | Mode::DestroyPicker)) =>
        {
            move_cursor(slot, enhanced)
        }
        Action::Use(item, word) if !carrying && (mode.is_none() || (grid && on_item(item))) => {
            let row = item.find(bags)?;
            if RightClick::of(row, &bags["ctx"]) != Some(word)
                || matches!(word, RightClick::Locked | RightClick::NoSale)
                || row["locked"] == true
            {
                return None;
            }
            let needs_picker =
                word == RightClick::Equip || (word == RightClick::Use && row["kit"] == true);
            if bags["ctx"].is_null() && needs_picker {
                let bag_in_combat = combat
                    && matches!(
                        row["equip"].as_str(),
                        Some("INVTYPE_BAG" | "INVTYPE_QUIVER")
                    );
                return if grid && !bag_in_combat {
                    touch(22)
                } else {
                    None
                };
            }
            Some(vec![Cell::bag(item.slot)])
        }
        Action::More(item) if grid && !carrying && on_item(item) => touch(32),
        Action::Pick(item) if grid && !carrying && on_item(item) => accept(),
        Action::Put(slot) if grid && carrying && cursor == Some(slot) && slot.is_in(bags) => {
            accept()
        }
        Action::Drop if grid && carrying => touch(39),
        Action::Menu(menu) if mode == Some(Mode::Menu) && menu.enabled(ctl) => match menu {
            Menu::Split => touch(19),
            Menu::Bind if !combat => accept(),
            Menu::Destroy if !combat => touch(21),
            Menu::Compare => utility(),
            _ => None,
        },
        Action::EnterTrash if grid && can_destroy && ctl["trash"] == false => {
            Some(vec![Cell::new("bmvq", 27), Cell::new("bmvq", 11)])
        }
        Action::Suggested if mode == Some(Mode::Trash) && can_destroy && ctl["bar"].is_null() => {
            touch(32)
        }
        Action::RequestDestroy(item) if can_destroy => {
            let selected = match mode {
                Some(Mode::Trash) => {
                    cursor == Some(item.slot)
                        && ctl["bar"].is_null()
                        && ctl["cursorItem"] == item.id
                }
                Some(Mode::DestroyPicker) => selected_suggestion(ctl, bags) == Some(item),
                _ => false,
            };
            if !selected || item.count.is_none() || item.find(bags)?["locked"] == true {
                return None;
            }
            // Armada's A cell opens the item's prompt and is inert in a confirmation.
            accept()
        }
        Action::ConfirmDestroy(item)
            if can_destroy
                && mode == Some(Mode::Destroy)
                && ctl["rare"] != true
                && ctl["itemCount"].is_u64()
                && destroy_item(ctl, item) =>
        {
            let row = item.find(bags)?;
            let col = intent.offer?;
            if integer(&row["quality"], 0, 2).is_none() || row["locked"] == true {
                return None;
            }
            Some(vec![Cell::new("bagsort", col)])
        }
        Action::Accept(expected) if mode == Some(expected) => match expected {
            Mode::Split | Mode::Bind | Mode::Equip | Mode::Target => accept(),
            _ => None,
        },
        Action::Back(expected) if mode == Some(expected) && expected != Mode::Grid => touch(33),
        Action::Step(expected, dir) if mode == Some(expected) => touch(match dir {
            Direction::Left => 34,
            Direction::Right => 35,
            Direction::Up => 37,
            Direction::Down => 38,
        }),
        Action::Sort if !combat && !carrying && (mode.is_none() || grid) => {
            Some(vec![Cell::new("bagsort", 0)])
        }
        Action::OpenDisenchant if !combat && grid && !carrying && bags["de"].is_object() => {
            utility()
        }
        Action::Select(slot)
            if can_press()
                && bulk["ask"].is_null()
                && bulk["loot"] != true
                && bulk["lw"].is_null()
                && slot.is_in(bags)
                && bulk["list"]
                    .as_array()?
                    .iter()
                    .take(100)
                    .filter_map(DisenchantTarget::parse)
                    .any(|entry| entry.slot == slot && entry.item(bags).is_some()) =>
        {
            move_cursor(slot, enhanced)
        }
        Action::Disenchant(target) | Action::ConfirmDisenchant(target)
            if can_press() && DisenchantTarget::ready(ctl, bags)? == target =>
        {
            match intent.action {
                Action::Disenchant(_) if bulk["ask"].is_null() => touch(intent.offer?),
                Action::ConfirmDisenchant(_)
                    if target.quality >= 3 && DisenchantTarget::parse(&bulk["ask"])? == target =>
                {
                    touch(intent.offer?)
                }
                _ => None,
            }
        }
        Action::LootAll
            if can_press()
                && bulk["loot"] == true
                && bulk["ask"].is_null()
                && bulk["lw"]["own"] == true
                && bulk["lw"]["taking"] != true
                && bulk["lw"]["items"].as_array()?.iter().take(20).any(|item| {
                    integer(&item["s"], 1, 20).is_some()
                        && integer(&item["i"], 1, u32::MAX).is_some()
                        && item["lk"] != true
                }) =>
        {
            touch(intent.offer?)
        }
        Action::EndSearch if mode == Some(Mode::Search) => utility(),
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct BagFeed {
    current: Option<(SystemTime, Value)>,
    use_request: Option<(SystemTime, RoutedUse)>,
    visit: Visit,
    sent: Option<(Option<ReportKey>, Action, Instant)>,
    pub(super) status: String,
}

#[derive(Default)]
enum Visit {
    #[default]
    Outside,
    Taking {
        retry: Instant,
        expires: Instant,
        first: bool,
    },
    Inside,
    Leaving(Instant),
}

impl BagFeed {
    pub(super) fn reset_reports(&mut self) {
        self.current = None;
        self.use_request = None;
        self.sent = None;
        self.status.clear();
    }

    pub(super) fn observe(&mut self, doc: &Map<String, Value>, stamp: SystemTime) {
        let Some(ctl) = controller(doc) else { return };
        if let Some((at, prior)) = &self.current {
            if stamp < *at {
                return;
            }
            if let (Some(old), Some(new)) = (ReportKey::parse(prior), ReportKey::parse(ctl))
                && old.sid == new.sid
            {
                if new.seq < old.seq {
                    return;
                }
                if new.seq > old.seq {
                    self.use_request = routed_use(ctl).map(|request| (stamp, request));
                    self.status.clear();
                }
            } else {
                self.use_request = None;
            }
        }
        self.current = Some((stamp, ctl.clone()));
    }

    fn current(&self, now: Clock, hub: &FreshHub) -> Option<&Value> {
        let (stamp, ctl) = self.current.as_ref()?;
        (now.wall
            .duration_since(*stamp)
            .is_ok_and(|age| age < FRESH_TIME)
            && *stamp >= hub.first_published)
            .then_some(ctl)
    }

    fn still_waiting(&self, intent: Intent, now: Instant) -> bool {
        self.sent.is_some_and(|(key, action, until)| {
            (key == intent.key || action == Action::Sort)
                && action == intent.action
                && (now < until || intent.offer.is_some())
        })
    }
}

impl InputControls {
    pub(crate) fn enter_bags(&mut self) {
        let now = Instant::now();
        self.state.bags.visit = Visit::Taking {
            retry: now,
            expires: now + POST_TIME * 2,
            first: true,
        };
        self.state.bags.status.clear();
    }

    pub(crate) fn leave_bags(&mut self) {
        self.state.bags.visit = Visit::Leaving(Instant::now() + POST_TIME);
        self.state.bags.use_request = None;
    }

    pub(crate) fn finish_bags(&mut self) -> bool {
        self.collect_reply();
        self.advance_bags_at(Clock::now(), &Value::Null, false);
        !matches!(self.state.bags.visit, Visit::Leaving(_))
    }

    pub(crate) fn bag_status(&self) -> &str {
        &self.state.bags.status
    }

    pub(crate) fn can_bag_action(&self, intent: Intent, bags: &Value) -> bool {
        self.bag_taps(intent, bags, Clock::now()).is_ok()
    }

    pub(crate) fn bag_action(&mut self, intent: Intent, bags: &Value) {
        self.bag_action_at(intent, bags, Clock::now());
    }

    pub(super) fn bag_action_at(&mut self, intent: Intent, bags: &Value, now: Clock) {
        self.collect_reply();
        let result = self.bag_taps(intent, bags, now).and_then(|taps| {
            self.post_batch(taps, PostOrigin::Bag, now.steady)
                .map_err(|_| "WoW touch transport is unavailable.")
        });
        match result {
            Ok(()) => {
                self.state.bags.sent = Some((intent.key, intent.action, now.steady + TAKE_RETRY));
                self.state.bags.status.clear();
            }
            Err(reason) => self.state.bags.status = reason.into(),
        }
    }

    fn bag_hub(&self, now: Clock) -> Result<&FreshHub, &'static str> {
        let hub = self.state.fresh_hub(now)?;
        if hub.data["typing"] != false
            || !hub.data["combat"].is_boolean()
            || self
                .state
                .settled_at
                .is_some_and(|until| now.steady < until)
        {
            return Err("Waiting for WoW bag controls.");
        }
        if self.pending.is_some()
            || self.state.next.is_some_and(|next| now.steady < next)
            || !matches!(self.state.quit, Quit::Idle)
        {
            return Err("Waiting for WoW to receive the previous action.");
        }
        Ok(hub)
    }

    pub(super) fn bag_taps(
        &self,
        intent: Intent,
        bags: &Value,
        now: Clock,
    ) -> Result<Vec<Tap>, &'static str> {
        let hub = self.bag_hub(now)?;
        let ctl = self.state.bags.current(now, hub).ok_or(CHANGED)?;
        if self.state.bags.still_waiting(intent, now.steady) {
            return Err("Waiting for WoW to confirm the bag action.");
        }
        let cells = route(intent, ctl, bags, hub.data["combat"] == true).ok_or(CHANGED)?;
        cells
            .iter()
            .map(|cell| {
                let mut tap = hub.tap(cell.aim(&hub.data["pad"])?, now);
                if matches!(intent.action, Action::Use(..) | Action::HomeTip(_))
                    || intent.offer.is_some()
                {
                    tap.expires = tap.expires.min(now.wall + USE_WINDOW);
                }
                Ok(tap)
            })
            .collect()
    }

    pub(crate) fn advance_bags(&mut self, bags: &Value, room_open: bool) {
        self.advance_bags_at(Clock::now(), bags, room_open);
    }

    pub(super) fn advance_bags_at(&mut self, now: Clock, bags: &Value, room_open: bool) {
        let feed = &mut self.state.bags;
        if !room_open
            || feed
                .use_request
                .as_ref()
                .is_some_and(|(stamp, ..)| now.wall >= *stamp + USE_WINDOW)
        {
            feed.use_request = None;
        }
        match feed.visit {
            Visit::Taking { expires, .. } | Visit::Leaving(expires) if now.steady >= expires => {
                feed.visit = Visit::Outside;
            }
            _ => {}
        }
        let Ok(hub) = self.bag_hub(now) else { return };
        let Some(ctl) = self.state.bags.current(now, hub) else {
            return;
        };
        let mut attempt = None;
        let mut new_visit = None;
        let mut drop_use = false;
        match self.state.bags.visit {
            Visit::Taking { .. } if ctl["on"] == true || ctl["resume"] == true => {
                new_visit = Some(Visit::Inside)
            }
            Visit::Taking {
                retry,
                expires,
                first,
            } if now.steady >= retry => {
                let door = Cell::new("bag0", 39);
                let cell = if first
                    && bags["gameDoors"] == true
                    && ctl["open"] == false
                    && hub.data["combat"] == false
                    && door.aim(&hub.data["pad"]).is_ok()
                {
                    door
                } else {
                    Cell::new("bmvq", 29)
                };
                attempt = Some((cell, None));
                new_visit = Some(if first {
                    Visit::Taking {
                        retry: now.steady + TAKE_RETRY,
                        expires,
                        first: false,
                    }
                } else {
                    Visit::Inside
                });
            }
            Visit::Leaving(_) if ctl["on"] == true || ctl["resume"] == true => {
                let door = Cell::new("bag0", 38);
                let cell = if (bags.is_null() || bags["gameDoors"] == true)
                    && ctl["open"] == true
                    && hub.data["combat"] == false
                    && door.aim(&hub.data["pad"]).is_ok()
                {
                    door
                } else {
                    Cell::new("bmvq", 30)
                };
                attempt = Some((cell, None));
                new_visit = Some(Visit::Outside);
            }
            Visit::Leaving(_) => {}
            _ => {
                if let Some((stamp, request)) = self.state.bags.use_request {
                    if let Some(cell) = request.cell(ctl, bags, hub.data["combat"] == true) {
                        attempt = Some((cell, Some(stamp + USE_WINDOW)));
                    } else {
                        drop_use = true;
                    }
                }
            }
        }
        if let Some((cell, deadline)) = attempt {
            let tap = cell.aim(&hub.data["pad"]).ok().and_then(|aim| {
                let mut tap = hub.tap(aim, now);
                if let Some(deadline) = deadline {
                    tap.expires = tap.expires.min(deadline);
                }
                (tap.expires > now.wall).then_some(tap)
            });
            if deadline.is_some() {
                self.state.bags.use_request = None;
            }
            if let Some(tap) = tap {
                let _ = self.post(tap, PostOrigin::Bag, now.steady);
            }
        }
        if drop_use {
            self.state.bags.use_request = None;
        }
        if let Some(visit) = new_visit {
            self.state.bags.visit = visit;
        }
    }
}

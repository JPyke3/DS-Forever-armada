use super::*;
use crate::companion::focus::confirm_button;
use crate::input_controls::{InputControls, PadPress, social::Pick};
use crate::platform::PadButton;
use crate::world::social::{Action, Id, Row as Member, Selection, Tab};
use iced::widget::column;
use std::cmp::Reverse;

mod friends;
use friends::{Layout, Menu, Scope};

const LIST: &str = "social-list";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Sort {
    #[default]
    Default,
    Name,
    Level,
    Zone,
    Rank,
}

impl Sort {
    fn label(self) -> &'static str {
        tr(match self {
            Sort::Default => "Default",
            Sort::Name => "Name",
            Sort::Level => "Level",
            Sort::Zone => "Zone",
            Sort::Rank => "Rank",
        })
    }
}

#[derive(Default)]
struct Filter {
    scope: Scope,
    sort: Sort,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Tab(Tab),
    Menu(Menu),
    Show(Scope),
    Layout,
    Focus(Selection),
    Back,
    Online,
    Sort,
    Select(Selection),
    Whisper(Selection),
    Act(Pick, Action),
    Confirm(Pick, Action),
    Cancel,
}

pub(crate) struct State {
    tab: Tab,
    friends: Filter,
    layout: Layout,
    menu: Option<(Menu, Event)>,
    guild: Filter,
    selected: Option<Selection>,
    focus: Option<Event>,
    confirm: Option<(Pick, Action)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            tab: Tab::Friends,
            friends: Filter {
                scope: Scope::All,
                sort: Sort::Name,
            },
            layout: Layout::Overview,
            menu: None,
            guild: Filter::default(),
            selected: None,
            focus: None,
            confirm: None,
        }
    }
}

fn main_tab(tab: Tab) -> Tab {
    if Tab::SUB.contains(&tab) {
        Tab::Friends
    } else {
        tab
    }
}

fn label(tab: Tab) -> &'static str {
    tr(match tab {
        Tab::Friends => "Friends",
        Tab::Guild => "Guild",
        Tab::Group => "Party / Raid",
        Tab::Requests => "Friend Requests",
        Tab::Allies => "Recent Allies",
        Tab::Ignore => "Ignore",
    })
}

fn tab_caption(tab: Tab, doc: &Value) -> String {
    if tab == Tab::Requests {
        let n = count(&doc["requests"]["n"])
            .or_else(|| count(&doc["friends"]["req"]))
            .unwrap_or_default();
        tr_format("Requests ({n})", &[("n", &n)])
    } else {
        label(tab).into()
    }
}

fn title(id: &Id) -> &str {
    match id {
        Id::Request(_) => tr("Friend request"),
        Id::Player(name) => name,
        Id::BattleNet { tag, .. } => tag,
    }
}

fn zone(data: &Value) -> String {
    or(word(&data["zone"]), || word(&data["area"]))
}

fn class_icon(art: &Art, data: &Value) -> Option<Handle> {
    let cls = data["cls"].as_str().filter(|cls| {
        !cls.is_empty() && cls.len() <= 24 && cls.bytes().all(|b| b.is_ascii_alphabetic())
    })?;
    art.kit(&format!("classicon_{}", cls.to_lowercase()))
}

fn action_name(act: Action) -> &'static str {
    tr(match act {
        Action::Whisper => "Whisper",
        Action::Invite => "Invite",
        Action::AddFriend => "Add Friend",
        Action::Unfriend => "Remove Friend",
        Action::Ignore => "Ignore",
        Action::Unignore => "Unignore",
        Action::Accept => "Accept",
        Action::Decline => "Decline",
        Action::Remove => "Remove from Guild",
        Action::Promote => "Promote",
        Action::Demote => "Demote",
    })
}

fn scroll(y: f32) -> Task<Message> {
    scrollable::snap_to(
        scrollable::Id::new(LIST),
        scrollable::RelativeOffset { x: 0., y },
    )
}

impl State {
    fn filter(&self) -> Option<&Filter> {
        match self.tab {
            Tab::Friends => Some(&self.friends),
            Tab::Guild => Some(&self.guild),
            _ => None,
        }
    }

    fn members<'a>(&self, doc: &'a Value) -> Vec<Member<'a>> {
        let mut rows: Vec<_> = self.tab.rows(&doc[self.tab.part()]).collect();
        if let Some(filter) = self.filter() {
            rows.retain(filter.scope.predicate(doc));
            if filter.sort != Sort::Default {
                rows.sort_by_cached_key(|r| title(&r.id).to_lowercase());
                match filter.sort {
                    Sort::Default | Sort::Name => {}
                    Sort::Level => rows.sort_by_key(|r| Reverse(count(&r.data["lvl"]))),
                    Sort::Zone => rows.sort_by_cached_key(|r| {
                        let z = zone(r.data).to_lowercase();
                        (z.is_empty(), z)
                    }),
                    Sort::Rank => rows.sort_by_key(|r| count(&r.data["ri"]).unwrap_or(u64::MAX)),
                }
            }
            if self.tab == Tab::Guild || filter.sort == Sort::Default {
                rows.sort_by_key(|r| !flag(&r.data["on"]));
            }
        }
        rows
    }

    fn visible(&self, doc: &Value, sel: &Selection) -> bool {
        sel.tab == self.tab
            && self.tab.available(&doc["me"])
            && sel
                .row(&doc[self.tab.part()])
                .is_some_and(|row| self.filter().is_none_or(|f| f.scope.predicate(doc)(&row)))
    }

    fn header(&self, doc: &Value) -> Vec<Event> {
        let mut entries = Tab::MAIN.map(Event::Tab).to_vec();
        if main_tab(self.tab) == Tab::Friends {
            entries.extend(
                Tab::SUB
                    .into_iter()
                    .filter(|t| t.available(&doc["me"]))
                    .map(Event::Tab),
            );
        }
        if self.tab == Tab::Guild {
            entries.extend([Event::Online, Event::Sort]);
        }
        entries
    }

    fn buttons(
        &self,
        doc: &Value,
        controls: Option<&InputControls>,
    ) -> Vec<(Action, Option<Event>)> {
        let Some(sel) = &self.selected else {
            return vec![];
        };
        let pick = controls
            .and_then(InputControls::social_pick)
            .filter(|p| p.selection == *sel);
        sel.actions(doc)
            .into_iter()
            .map(|act| {
                let event = if act == Action::Whisper {
                    Some(Event::Whisper(sel.clone()))
                } else {
                    pick.filter(|p| controls.is_some_and(|c| c.can_social(doc, p, act)))
                        .map(|p| Event::Act(p.clone(), act))
                };
                (act, event)
            })
            .collect()
    }

    pub(crate) fn enter(&mut self, controls: Option<&mut InputControls>) {
        self.tab = Tab::Friends;
        self.menu = None;
        self.focus = None;
        self.selected = None;
        self.confirm = None;
        if let Some(c) = controls {
            c.select_social();
        }
    }

    pub(crate) fn sync(&mut self, doc: &Value, mut controls: Option<&mut InputControls>) {
        if !self.tab.available(&doc["me"]) {
            self.enter(controls);
            return;
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|sel| !self.visible(doc, sel))
        {
            self.selected = None;
            self.focus = None;
            if let Some(c) = controls.as_deref_mut() {
                c.clear_social();
            }
        }
        if let Some((pick, act)) = &self.confirm
            && (self.selected.as_ref() != Some(&pick.selection)
                || controls.as_ref().and_then(|c| c.social_pick()) != Some(pick)
                || !pick.fresh(*act, std::time::SystemTime::now())
                || !pick.selection.actions(doc).contains(act))
        {
            self.confirm = None;
            self.focus = None;
        }
        if let Some(c) = controls {
            c.advance_social(doc, self.tab, self.selected.as_ref());
        }
    }

    pub(crate) fn back(&mut self, controls: Option<&mut InputControls>) -> bool {
        if self.menu.take().is_some() {
            return true;
        }
        if self.confirm.take().is_some() {
            self.focus = self.selected.clone().map(Event::Select);
        } else if let Some(sel) = self.selected.take() {
            self.focus = Some(Event::Select(sel));
            if let Some(c) = controls {
                c.clear_social();
            }
        } else if self.tab == Tab::Friends && self.friends.scope != Scope::All {
            self.friends.scope = Scope::All;
        } else if Tab::SUB.contains(&self.tab) {
            let previous = self.tab;
            self.enter(controls);
            self.focus = Some(Event::Tab(previous));
        } else {
            return false;
        }
        true
    }

    pub(crate) fn whisper(&self, doc: &Value, sel: &Selection) -> Option<String> {
        (self.confirm.is_none()
            && self.selected.as_ref() == Some(sel)
            && self.visible(doc, sel)
            && sel.actions(doc).contains(&Action::Whisper))
        .then(|| sel.id.character().map(str::to_owned))
        .flatten()
    }

    pub(crate) fn update(
        &mut self,
        event: Event,
        doc: &Value,
        controls: Option<&mut InputControls>,
    ) -> Task<Message> {
        let browsing = self.tab == Tab::Friends && self.selected.is_none();
        match event {
            Event::Back => {
                self.back(controls);
                return Task::none();
            }
            Event::Menu(menu) if browsing => {
                self.open_menu(menu, doc);
                return Task::none();
            }
            Event::Focus(sel) if browsing && self.menu.is_none() && self.visible(doc, &sel) => {
                self.focus = Some(Event::Select(sel));
                return Task::none();
            }
            Event::Layout if browsing => {
                self.layout = self.layout.other();
                self.menu = None;
                return Task::none();
            }
            Event::Show(scope) if browsing => {
                self.friends.scope = scope;
                self.menu = None;
                return Task::none();
            }
            Event::Tab(tab) if self.header(doc).contains(&Event::Tab(tab)) => {
                self.menu = None;
                if tab == Tab::Friends && self.tab == Tab::Friends {
                    return Task::none();
                }
                self.tab = if tab == self.tab && Tab::SUB.contains(&tab) {
                    Tab::Friends
                } else {
                    tab
                };
                self.focus = Some(Event::Tab(tab));
            }
            Event::Online | Event::Sort if self.filter().is_some() => {
                let f = if self.tab == Tab::Guild {
                    &mut self.guild
                } else {
                    &mut self.friends
                };
                if event == Event::Online {
                    f.scope = if f.scope == Scope::Online {
                        Scope::All
                    } else {
                        Scope::Online
                    };
                } else {
                    f.sort = match f.sort {
                        Sort::Default => Sort::Name,
                        Sort::Name if self.tab == Tab::Guild => Sort::Rank,
                        Sort::Name | Sort::Rank => Sort::Level,
                        Sort::Level => Sort::Zone,
                        Sort::Zone => Sort::Default,
                    };
                }
                if browsing {
                    if let Some((_, focus)) = &mut self.menu {
                        *focus = event;
                    }
                    return Task::none();
                }
                self.focus = Some(event);
            }
            Event::Select(sel) if self.menu.is_none() && self.visible(doc, &sel) => {
                self.focus = Some(Event::Select(sel.clone()));
                self.confirm = None;
                if let Some(c) = controls {
                    if sel.actions(doc).iter().any(|a| *a != Action::Whisper) {
                        c.select_social();
                    } else {
                        c.clear_social();
                    }
                }
                self.selected = Some(sel);
                return Task::none();
            }
            Event::Act(ref pick, act) | Event::Confirm(ref pick, act) => {
                let Some(c) = controls else {
                    return Task::none();
                };
                if self.selected.as_ref() != Some(&pick.selection)
                    || !self.visible(doc, &pick.selection)
                    || !c.can_social(doc, pick, act)
                {
                    return Task::none();
                }
                match (&self.confirm, &event) {
                    (None, Event::Act(..)) if act.confirm() => {
                        self.confirm = Some((pick.clone(), act));
                        self.focus = Some(Event::Cancel);
                        return Task::none();
                    }
                    (None, Event::Act(..)) => {}
                    (Some((target, operation)), Event::Confirm(..))
                        if target == pick && *operation == act => {}
                    _ => return Task::none(),
                }
                c.social_action(doc, pick, act);
                self.confirm = None;
                self.focus = Some(Event::Select(pick.selection.clone()));
                return Task::none();
            }
            Event::Cancel if self.confirm.is_some() => {
                self.back(controls);
                return Task::none();
            }
            _ => return Task::none(),
        }
        self.confirm = None;
        self.selected = None;
        if let Some(c) = controls {
            c.select_social();
        }
        scroll(0.)
    }

    pub(crate) fn navigate(
        &mut self,
        press: PadPress,
        doc: &Value,
        controls: Option<&InputControls>,
    ) -> Task<Message> {
        use PadButton::*;
        use PadPress::*;
        let activate = |e| Task::done(Message::Social(e));
        let forward = matches!(press, Navigate(Right | Down));
        let cycle = |events: &[Event], active: &Event| {
            let i = events.iter().position(|e| e == active).unwrap_or(0);
            events[(i + if forward { 1 } else { events.len() - 1 }) % events.len()].clone()
        };
        let current = self.focus.clone().unwrap_or(Event::Tab(self.tab));
        if let Some((pick, act)) = &self.confirm {
            let confirm = Event::Confirm(pick.clone(), *act);
            match press {
                Navigate(Accept) if current == confirm || current == Event::Cancel => {
                    return activate(current);
                }
                Navigate(Left | Right | Up | Down) => {
                    self.focus = Some(if current == Event::Cancel {
                        confirm
                    } else {
                        Event::Cancel
                    })
                }
                _ => {}
            }
            return Task::none();
        }
        if self.tab == Tab::Friends {
            return self
                .navigate_friends(press, doc, controls)
                .map_or_else(Task::none, activate);
        }
        if press == Navigate(Accept) {
            return activate(current);
        }
        let choices = self.buttons(doc, controls);
        if matches!(press, FaceLeft | FaceTop) {
            let shortcut = match (press, self.tab) {
                (FaceLeft, Tab::Requests) => Action::Accept,
                (FaceTop, Tab::Requests) => Action::Decline,
                (FaceLeft, Tab::Ignore) => Action::Unignore,
                (FaceLeft, _) => Action::Whisper,
                _ => {
                    self.focus = choices.into_iter().rev().find_map(|(_, e)| e);
                    return Task::none();
                }
            };
            return choices
                .into_iter()
                .find(|(a, _)| *a == shortcut)
                .and_then(|(_, event)| event)
                .map_or_else(Task::none, activate);
        }
        let buttons: Vec<_> = choices.into_iter().filter_map(|(_, event)| event).collect();
        let headers = self.header(doc);
        match (&current, press) {
            (Event::Select(_), Navigate(Right)) if !buttons.is_empty() => {
                self.focus = buttons.first().cloned()
            }
            (Event::Select(_), Navigate(Left | Right)) => self.focus = Some(Event::Tab(self.tab)),
            (Event::Act(..) | Event::Whisper(_), Navigate(Left)) => {
                self.focus = self.selected.clone().map(Event::Select)
            }
            (Event::Act(..) | Event::Whisper(_), Navigate(Up | Down | Right))
                if !buttons.is_empty() =>
            {
                self.focus = Some(cycle(&buttons, &current))
            }
            (_, Navigate(Left | Right)) => self.focus = Some(cycle(&headers, &current)),
            (_, Navigate(Up | Down) | TriggerLeft | TriggerRight) => {
                let rows = self.members(doc);
                if rows.is_empty() {
                    return Task::none();
                }
                let i = rows
                    .iter()
                    .position(|r| matches!(&current, Event::Select(sel) if r.id == sel.id));
                if press == Navigate(Up) && i == Some(0) {
                    self.focus = Some(Event::Tab(self.tab));
                    return Task::none();
                }
                let last = rows.len() - 1;
                let index = match press {
                    TriggerLeft => i.unwrap_or(0).saturating_sub(8),
                    TriggerRight => (i.unwrap_or(0) + 8).min(last),
                    Navigate(Up) => i.map_or(last, |i| i - 1),
                    _ => i.map_or(0, |i| (i + 1).min(last)),
                };
                if self
                    .selected
                    .as_ref()
                    .is_some_and(|s| s.id != rows[index].id)
                {
                    self.selected = None;
                }
                self.focus = Some(Event::Select(Selection {
                    tab: self.tab,
                    id: rows[index].id.clone(),
                }));
                return scroll(index as f32 / last.max(1) as f32);
            }
            _ => {}
        }
        Task::none()
    }
}

fn days(n: u64) -> String {
    match n {
        0 => tr("Today").into(),
        1 => tr("1 day ago").into(),
        _ => tr_format("{n} days ago", &[("n", &n)]),
    }
}

fn ago(hours: u64) -> String {
    match hours {
        0 => tr("less than an hour ago").into(),
        1 => tr("1 hour ago").into(),
        2..24 => tr_format("{n} hours ago", &[("n", &hours)]),
        _ => days(hours / 24),
    }
}

fn last_online(data: &Value) -> Option<u64> {
    count(&data["ago"]).or_else(|| {
        let at = count(&data["last"]).filter(|t| *t > 0)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs();
        Some(now.saturating_sub(at) / 3600)
    })
}

#[derive(Clone, Copy)]
enum Presence {
    Online,
    Away,
    Busy,
    Offline,
}

impl Presence {
    fn label(self) -> &'static str {
        tr(match self {
            Self::Online => "Online",
            Self::Away => "Away",
            Self::Busy => "Do not disturb",
            Self::Offline => "Offline",
        })
    }
}

fn presence(data: &Value) -> Option<Presence> {
    if data["on"] == false {
        Some(Presence::Offline)
    } else if flag(&data["dnd"]) || data["st"] == 2 {
        Some(Presence::Busy)
    } else if flag(&data["afk"]) || data["st"] == 1 {
        Some(Presence::Away)
    } else if flag(&data["on"]) {
        Some(Presence::Online)
    } else {
        None
    }
}

fn summary(r: &Member<'_>) -> String {
    let data = r.data;
    if matches!(r.id, Id::Request(_)) {
        return joined([
            count(&data["days"]).map(days).unwrap_or_default(),
            word(&data["note"]),
        ]);
    }
    let status = match presence(data) {
        Some(Presence::Online) | None => "",
        Some(p) => p.label(),
    };
    joined([
        status.into(),
        records::member_bits(data),
        zone(data),
        word(&data["rank"]),
        if flag(&data["pin"]) {
            tr("Pinned").into()
        } else {
            String::new()
        },
    ])
}

fn detail(r: &Member<'_>, tab: Tab) -> Column<'static, Message> {
    let data = r.data;
    let mut card = column![heading(title(&r.id)).size(22)].spacing(6);
    if tab != Tab::Requests {
        if let Some(e) = records::person(data) {
            card = card.push(text(e.subtitle).size(16));
        }
        if flag(&data["fav"]) {
            card = card.push(note(tr("Favorite")));
        }
        if flag(&data["pin"]) {
            card = card.push(note(tr("Pinned")));
        }
    }
    let mut field = |caption: &str, value: String| {
        if !value.is_empty() {
            add_text(&mut card, format!("{} · {value}", tr(caption)), INK);
        }
    };
    if tab == Tab::Requests {
        if let Some(n) = count(&data["days"]) {
            field("Sent", days(n));
        }
        field("Note", word(&data["note"]));
        return card;
    }
    if tab == Tab::Allies {
        field("Activity", word(&data["what"]));
        if let Some(hours) = count(&data["ago"]) {
            field("Last met", ago(hours));
        }
    } else if data["on"] == false {
        if let Some(hours) = last_online(data) {
            field("Last online", ago(hours));
        }
    }
    field("Game", word(&data["game"]));
    field("Guild", word(&data["guild"]));
    field("Rank", word(&data["rank"]));
    field("Note", word(&data["note"]));
    field("Officer", word(&data["onote"]));
    card
}

fn empty(tab: Tab, part: &Value) -> &'static str {
    tr(if !part.is_object() {
        "Waiting for this list from WoW."
    } else if flag(&part["failed"]) {
        "WoW could not read this list."
    } else {
        match tab {
            Tab::Guild if part["inGuild"] == false => "You are not in a guild.",
            Tab::Guild if flag(&part["hidden"]) => "WoW is hiding the guild roster.",
            Tab::Group if part["kind"] == "none" => "You are not in a party or raid.",
            Tab::Requests => "No friend requests",
            Tab::Allies if part["on"] == true && part["ready"] != true => "Loading",
            Tab::Allies => "No recent allies",
            _ => "No entries",
        }
    })
}

impl State {
    fn card(&self, doc: &Value, controls: Option<&InputControls>) -> Column<'static, Message> {
        let part = &doc[self.tab.part()];
        let mut card = column![].spacing(8);
        if let Some(sel) = &self.selected
            && let Some(r) = sel.row(part)
        {
            card = card.push(detail(&r, self.tab));
            if let Some((pick, act)) = &self.confirm {
                let question = if *act == Action::Decline {
                    tr("Decline this friend request?").to_owned()
                } else {
                    format!("{} · {}?", action_name(*act), title(&r.id))
                };
                let confirm = Event::Confirm(pick.clone(), *act);
                let mut buttons = row![press(
                    cursor_action(
                        text(tr("Cancel")).font(SERIF).size(16),
                        self.focus == Some(Event::Cancel)
                    ),
                    Message::Social(Event::Cancel)
                )]
                .spacing(6);
                let button = cursor_action(
                    text(action_name(*act)),
                    self.focus.as_ref() == Some(&confirm),
                );
                buttons =
                    buttons.push(if controls.is_some_and(|c| c.can_social(doc, pick, *act)) {
                        confirm_button(button, Message::Social(confirm))
                    } else {
                        button.into()
                    });
                card = card.push(text(question).color(GOLD)).push(buttons.wrap());
            } else {
                let mut buttons = row![].spacing(6);
                for (act, event) in self.buttons(doc, controls) {
                    let focused = event.is_some() && self.focus == event;
                    let b = cursor_action(text(action_name(act)).size(16), focused);
                    buttons = buttons.push(match event {
                        Some(e) => confirm_button(b, Message::Social(e)),
                        None => b.into(),
                    });
                }
                card = card.push(buttons.wrap());
            }
            if let Some(c) = controls {
                if !c.social_status().is_empty() {
                    card = card.push(note(tr(c.social_status())));
                }
            } else {
                card = card.push(note(tr(
                    "Inspect only. Start WoW with Respec to use social actions.",
                )));
            }
        } else {
            if self.tab == Tab::Guild {
                add_text(&mut card, clean(&part["motd"], 1000, false), INK);
            }
            card = card.push(note(tr(if self.tab == Tab::Requests {
                "Select a friend request"
            } else {
                "Select a player"
            })));
        }
        card
    }

    pub(super) fn view(
        &self,
        doc: &Value,
        art: &Art,
        controls: Option<&InputControls>,
        animate: bool,
        display: controller::Display,
    ) -> Pane<'static> {
        if self.tab == Tab::Friends {
            return self.friends_view(doc, art, controls, animate, display);
        }
        let part = &doc[self.tab.part()];
        let mut top = row![heading(tr("Social"))]
            .align_y(iced::Alignment::Center)
            .spacing(7);
        let mut tools = row![].spacing(6).align_y(iced::Alignment::Center);
        let mut filters = row![].spacing(6);
        let current = self.focus.clone().unwrap_or(Event::Tab(self.tab));
        for event in self.header(doc) {
            let focused = current == event;
            let button = |caption: String, selected: bool| {
                press(
                    focus::highlight(
                        action(text(caption).font(SERIF).size(16), selected),
                        focused,
                    ),
                    Message::Social(event.clone()),
                )
            };
            match event {
                Event::Tab(t) if Tab::MAIN.contains(&t) => {
                    let icon = match t {
                        Tab::Guild => "tab_guild",
                        Tab::Group => "tab_raid",
                        _ => "tab_friends",
                    };
                    let face = row![]
                        .push_maybe(art.kit(icon).map(|h| image_at(h, 24)))
                        .push(text(label(t)).font(SERIF).size(16))
                        .spacing(5)
                        .align_y(iced::Alignment::Center);
                    top = top.push(press(
                        focus::highlight(action(face, main_tab(self.tab) == t), focused),
                        Message::Social(event),
                    ));
                }
                Event::Tab(t) => {
                    let caption = tab_caption(t, doc);
                    tools = tools.push(button(caption, self.tab == t));
                }
                Event::Online => {
                    let online = self.filter().unwrap().scope == Scope::Online;
                    filters = filters.push(button(
                        tr(if online { "Online" } else { "All" }).into(),
                        online,
                    ));
                }
                Event::Sort => {
                    let sort = self.filter().unwrap().sort.label();
                    filters = filters.push(button(format!("{} · {sort}", tr("Sort")), false));
                }
                _ => {}
            }
        }
        let mut page = column![top].spacing(6).height(Fill);
        if main_tab(self.tab) == Tab::Friends {
            page = page.push(tools);
        }
        if flag(&doc["me"]["lock"]) {
            page = page.push(note(tr("WoW reports a chat messaging lockdown.")));
        }
        if self.tab == Tab::Guild {
            let guild = joined([
                word(&part["name"]),
                word(&part["rank"]),
                stat("Other members not sent:", &part["cut"]),
            ]);
            if !guild.is_empty() {
                page = page.push(note(guild));
            }
        }
        let rows = self.members(doc);
        let mut list = column![].spacing(4);
        let grouped = self.filter().is_some();
        let online = rows.iter().take_while(|r| flag(&r.data["on"])).count();
        if grouped
            && part.is_object()
            && !flag(&part["failed"])
            && !flag(&part["hidden"])
            && part["inGuild"] != false
        {
            list = list.push(note(format!("{} ({online})", tr("Online"))));
        }
        if rows.is_empty() {
            list = list.push(note(empty(self.tab, part)));
        }
        for (i, r) in rows.iter().enumerate() {
            if grouped && i == online {
                list = list.push(note(format!("{} ({})", tr("Offline"), rows.len() - online)));
            }
            let sel = Selection {
                tab: self.tab,
                id: r.id.clone(),
            };
            let event = Event::Select(sel.clone());
            let selected = self.selected.as_ref() == Some(&sel);
            let mut face = row![].spacing(8).align_y(iced::Alignment::Center);
            if let Some(icon) = class_icon(art, r.data) {
                face = face.push(image_at(icon, 28));
            }
            let title = text(title(&r.id).to_owned())
                .font(SERIF)
                .size(18)
                .wrapping(text::Wrapping::None);
            let title = if flag(&r.data["on"]) {
                title.color(color("#8ee394"))
            } else {
                title
            };
            let sub = summary(r);
            let words = column![
                title,
                text(sub).size(14).height(18).wrapping(text::Wrapping::None)
            ]
            .spacing(2)
            .clip(true);
            face = face.push(words.width(Fill));
            list = list.push(confirm_button(
                focus::highlight(action(face, selected), current == event).width(Fill),
                Message::Social(event),
            ));
        }
        let mut body = column![].spacing(6);
        if grouped {
            body = body.push(filters);
        } else {
            let caption = match (self.tab, part["kind"].as_str()) {
                (Tab::Group, Some("party")) => tr("Party"),
                (Tab::Group, Some("raid")) => tr("Raid"),
                _ => label(self.tab),
            };
            body = body.push(heading(caption).size(18));
        }
        body = body.push(pane_scroll(list).id(scrollable::Id::new(LIST)));
        let card = self.card(doc, controls);
        page.push(
            row![
                surface(body, Surface::List).width(Length::FillPortion(7)),
                surface(pane_scroll(card), Surface::Detail).width(Length::FillPortion(5)),
            ]
            .spacing(4)
            .height(Fill),
        )
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn friends_and_guild_keep_separate_filters_and_walk_the_display_order() {
        let doc = json!({
            "friends":{"bn":[{"tag":"First","on":false}],"list":[{"n":"Zed","on":true},{"n":"Ash","on":true}]},
            "guild":{"inGuild":true,"list":[{"n":"Zed","on":true,"ri":0},{"n":"Ash","on":true,"ri":2},{"n":"C","on":false}]}
        });
        let mut state = State::default();
        let names = |state: &State| {
            state
                .members(&doc)
                .iter()
                .map(|m| title(&m.id).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&state), ["Ash", "First", "Zed"]);
        let _ = state.update(Event::Show(Scope::Online), &doc, None);
        assert_eq!(names(&state), ["Ash", "Zed"]);
        let select = state
            .navigate_friends(PadPress::Navigate(PadButton::Accept), &doc, None)
            .unwrap();
        let _ = state.update(select, &doc, None);
        let ash = Selection {
            tab: Tab::Friends,
            id: Id::Player("Ash".into()),
        };
        assert_eq!(state.whisper(&doc, &ash).as_deref(), Some("Ash"));
        let _ = state.navigate(PadPress::Navigate(PadButton::Down), &doc, None);
        assert_eq!(state.focus, Some(Event::Whisper(ash.clone())));
        assert!(state.back(None));
        assert_eq!(state.whisper(&doc, &ash), None);
        let _ = state.update(Event::Tab(Tab::Guild), &doc, None);
        assert_eq!(names(&state), ["Zed", "Ash", "C"]);
        let _ = state.update(Event::Sort, &doc, None);
        assert_eq!(names(&state), ["Ash", "Zed", "C"]);
        let _ = state.update(Event::Sort, &doc, None);
        assert_eq!(names(&state), ["Zed", "Ash", "C"]);
        let _ = state.update(Event::Tab(Tab::Friends), &doc, None);
        assert_eq!(names(&state), ["Ash", "Zed"]);
    }

    #[test]
    fn back_clears_selection_then_subview_and_revoked_capabilities_close_it() {
        let mut doc = json!({"me":{"codes":{"vreq":24,"vallies":25},"sys":{"recentAllies":true}},
            "requests":{"list":[{"rk":9},{"rk":10}]}});
        let mut state = State::default();
        let _ = state.update(Event::Tab(Tab::Requests), &doc, None);
        let _ = state.update(
            Event::Select(Selection {
                tab: Tab::Requests,
                id: Id::Request(10),
            }),
            &doc,
            None,
        );
        assert!(state.back(None));
        assert_eq!(state.tab, Tab::Requests);
        assert!(state.back(None));
        assert_eq!(state.tab, Tab::Friends);
        assert!(!state.back(None));
        let _ = state.update(Event::Tab(Tab::Allies), &doc, None);
        assert_eq!(state.tab, Tab::Allies);
        doc["me"]["sys"]["recentAllies"] = json!(false);
        state.sync(&doc, None);
        assert_eq!(state.tab, Tab::Friends);
        let _ = state.update(Event::Tab(Tab::Allies), &doc, None);
        assert_eq!(state.tab, Tab::Friends);
    }
}

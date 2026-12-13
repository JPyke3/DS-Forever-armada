use super::{controller::Face, *};
use crate::input_controls::interact::Action;
use crate::world::{
    Dialog,
    interact::{Space as SpaceWindow, Target, commerce::Item},
};
use iced::widget::{button, column, progress_bar, scrollable};

mod commerce;

const HOLD: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Edge {
    Press(Target),
    Release(Target),
    Cancel,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Game,
    Keyboard,
    Controller,
    Pointer,
}

#[derive(Clone, Copy)]
struct Charge {
    target: Target,
    source: Source,
    start: Instant,
    visit: Option<i64>,
    token: Option<i64>,
    rare: bool,
}

impl Charge {
    fn new(space: &SpaceWindow, target: Target, source: Source, start: Instant) -> Self {
        Self {
            target,
            source,
            start,
            visit: space.visit,
            token: space.token,
            rare: space.rare,
        }
    }

    fn still_offered(self, space: &SpaceWindow) -> bool {
        space.visit == self.visit
            && space.token == self.token
            && space.rare == self.rare
            && (space.quest_log || space.current == Some(self.target))
            && space.entry(self.target).is_some_and(|e| e.cell.is_some())
    }

    fn matches(self, cmd: &str) -> bool {
        match self.target {
            Target::Quest(id) => {
                cmd == format!("qfdel {id}")
                    || self
                        .visit
                        .is_some_and(|visit| cmd == format!("qfdel {id} {visit}"))
            }
            Target::Item { bag, slot, id } => {
                cmd == format!("lootdel {bag} {slot} {id}")
                    || self
                        .token
                        .is_some_and(|token| cmd == format!("msdel {token}"))
            }
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    revision: u64,
    modal_revision: u64,
    quantity: Option<(Item, u32)>,
    commerce_hidden: bool,
    receipt: Option<commerce::Receipt>,
    pub(super) down: Option<Named>,
    pub(super) controller_down: bool,
    charge: Option<Charge>,
    sent: Option<Charge>,
    acknowledged: bool,
}

impl State {
    pub(super) fn observe(&mut self, event: &LogObservation<'_>) {
        match event {
            LogObservation::Document(doc, _) => match doc.get("type").and_then(Value::as_str) {
                Some("dialogs") => self.interrupt(),
                Some("bye" | "hello" | "load") => {
                    self.commerce_hidden = false;
                    self.interrupt();
                }
                Some("interact") if !doc.contains_key("merchant") && !doc.contains_key("trade") => {
                    self.commerce_hidden = false;
                    self.receipt = None;
                }
                Some("interactack") => {
                    if let Some(receipt) = commerce::Receipt::parse(doc) {
                        self.receipt = Some(receipt);
                    }
                    if let Some(cmd) = doc.get("cmd").and_then(Value::as_str)
                        && let Some(ok) = doc.get("ok").and_then(Value::as_bool)
                    {
                        self.acknowledge(cmd, ok, Instant::now());
                    }
                }
                _ => {}
            },
            LogObservation::Restart | LogObservation::Invalidated => self.interrupt(),
        }
    }

    pub(super) fn quantity(&mut self, revision: u64, item: Item, count: u32) {
        if self.revision == revision && (1..=40).contains(&count) {
            self.quantity = Some((item, count));
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub(super) fn interrupt(&mut self) {
        self.quantity = None;
        self.receipt = None;
        self.revision = self.revision.wrapping_add(1);
        self.cancel_hold();
    }

    pub(super) fn cancel_hold(&mut self) {
        self.charge = None;
        self.sent = None;
        self.acknowledged = false;
    }

    fn acknowledge(&mut self, cmd: &str, ok: bool, now: Instant) {
        // A gamepad hold runs in Lua. Its acknowledgement starts the same
        // feedback as a local release, without dispatching a second action.
        let Some(c) = self
            .sent
            .or(self.charge.filter(|c| c.source == Source::Game))
        else {
            return;
        };
        if c.matches(cmd) {
            self.charge = None;
            self.acknowledged = ok;
            self.sent = ok.then_some(Charge {
                start: self.sent.map_or(now, |s| s.start),
                ..c
            });
        }
    }

    fn changed_window(&mut self, next: Option<&SpaceWindow>) {
        self.quantity = None;
        self.revision = self.revision.wrapping_add(1);
        self.charge = None;
        if self.sent.is_some_and(|c| {
            !self.acknowledged
                || next.is_some_and(|w| {
                    w.visit != c.visit
                        || w.token != c.token
                        || w.rare
                        || w.holding.is_some()
                        || w.entry(c.target).is_none()
                })
        }) {
            self.sent = None;
            self.acknowledged = false;
        }
    }

    pub(super) fn charging(&self) -> bool {
        self.charge.is_some()
            || self
                .sent
                .is_some_and(|c| c.start.elapsed().as_millis() < 800)
    }

    fn advance(
        &mut self,
        space: &SpaceWindow,
        source: Source,
        edge: Option<Edge>,
        now: Instant,
    ) -> Option<Action> {
        if self
            .sent
            .is_some_and(|c| now.duration_since(c.start) >= Duration::from_secs(3))
        {
            self.sent = None;
            self.acknowledged = false;
        }
        if space.blocked || self.sent.is_some() {
            self.charge = None;
            return None;
        }
        if let Some(target) = space.holding {
            if self
                .charge
                .is_none_or(|c| c.source != Source::Game || c.target != target)
            {
                self.charge = Some(Charge::new(space, target, Source::Game, now));
            }
            return None;
        }
        if let Some(Edge::Press(target)) = edge {
            if self.charge.is_none()
                && space
                    .entry(target)
                    .is_some_and(|entry| entry.cell.is_some())
                && (space.quest_log || space.current == Some(target))
            {
                self.charge = Some(Charge::new(space, target, source, now));
            }
            return None;
        }
        let c = self.charge?;
        if c.source != Source::Game && !c.still_offered(space) {
            self.charge = None;
            return None;
        }
        if edge.is_some() && c.source != source {
            return None;
        }
        if edge == Some(Edge::Cancel) || c.source == Source::Game {
            self.charge = None;
            return None;
        }
        if edge.is_some() {
            self.charge = None;
        }
        if (!space.rare && now.duration_since(c.start) < HOLD)
            || (edge.is_some() && edge != Some(Edge::Release(c.target)))
        {
            return None;
        }
        if matches!(c.target, Target::Item { .. }) && edge.is_none() {
            return None;
        }
        self.charge = None;
        self.acknowledged = false;
        self.sent = Some(Charge { start: now, ..c });
        Some(Action::Finish(c.target))
    }
}

enum Notice {
    Reopen(&'static str),
    Hold(Charge),
}

impl Companion {
    pub(super) fn covered(&self) -> bool {
        let docs = &self.log.world.docs;
        self.power == Power::Idle
            && self.log.world.in_world
            && (docs.dialog().is_some()
                || docs.space().is_some()
                || (!self.interact.commerce_hidden && docs.commerce().is_some()))
    }

    pub(super) fn toggle_commerce(&mut self, revision: u64) {
        if revision == self.interact.revision && self.log.world.docs.commerce().is_some() {
            self.interact.interrupt();
            self.interact.commerce_hidden = !self.interact.commerce_hidden;
            self.sync_local_pad();
        }
    }

    pub(super) fn space_accept(&mut self, down: bool) {
        self.interact.controller_down = down;
        if !self.covered() {
            return;
        }
        if down {
            self.press_space(Source::Controller);
        } else if let Some(c) = self.interact.charge {
            self.advance_hold(Source::Controller, Some(Edge::Release(c.target)));
        }
    }

    fn press_space(&mut self, source: Source) {
        let docs = &self.log.world.docs;
        if let Some(target) = docs.space().and_then(|s| s.current) {
            self.advance_hold(source, Some(Edge::Press(target)));
        } else if docs
            .interact
            .as_ref()
            .is_some_and(|i| i.current.as_deref() == Some("lootde"))
        {
            self.modal_action(self.interact.revision, Action::Disenchant);
        }
    }

    pub(super) fn space_move(&mut self, press: PadPress) {
        if let Some(target) = self.rooms.space_press(&self.log.world, press) {
            self.modal_action(self.interact.revision, Action::Look(target));
        }
    }

    pub(super) fn modal_key(&mut self, key: Named, pressed: bool) {
        if pressed {
            let move_key = match key {
                Named::ArrowUp => Some(PadPress::Navigate(PadButton::Up)),
                Named::ArrowDown => Some(PadPress::Navigate(PadButton::Down)),
                Named::ArrowLeft => Some(PadPress::Navigate(PadButton::Left)),
                Named::ArrowRight => Some(PadPress::Navigate(PadButton::Right)),
                Named::PageUp => Some(PadPress::TriggerLeft),
                Named::PageDown => Some(PadPress::TriggerRight),
                _ => None,
            };
            if let Some(press) = move_key {
                return self.space_move(press);
            }
        }
        let key_name = match key {
            Named::Enter | Named::Space => "PAD1",
            Named::Escape | Named::Backspace => "PAD2",
            _ => return,
        };
        if !pressed {
            if self.interact.down == Some(key) {
                self.interact.down = None;
                if let Some(c) = self.interact.charge {
                    self.advance_hold(Source::Keyboard, Some(Edge::Release(c.target)));
                }
            }
            return;
        }
        if self.interact.down.is_some() {
            return;
        }
        self.interact.down = Some(key);
        let docs = &self.log.world.docs;
        if let Some(slot) = docs.dialog().and_then(|d| d.answer(key_name)) {
            self.modal_action(self.interact.revision, Action::Answer(slot));
        } else if docs.space().is_some() {
            if key_name == "PAD2" {
                self.modal_action(self.interact.revision, Action::Back);
            } else {
                self.press_space(Source::Keyboard);
            }
        } else if key_name == "PAD2" && docs.commerce().is_some() {
            self.toggle_commerce(self.interact.revision);
        }
    }

    pub(super) fn modal_action(&mut self, revision: u64, action: Action) {
        if !self.covered() || self.interact.revision != revision {
            return;
        }
        self.interact.charge = None;
        if let Some((craft, disenchant)) = self.profession_space_action(action) {
            let intent = self
                .rooms
                .professions
                .space_intent(&self.log.world, craft, disenchant);
            if let (Some(intent), Some(controls)) = (intent, &mut self.controls) {
                controls.profession_action(&self.log.world, &intent);
            }
        } else if let Some(controls) = &mut self.controls {
            controls.interact(&self.log.world.docs, action);
        }
    }

    fn profession_space_action(&self, action: Action) -> Option<(&crate::world::CraftSpace, bool)> {
        let docs = &self.log.world.docs;
        let space = docs.space()?;
        if self.page != Page::Room(PROFESSIONS) || space.quest_log || space.rare {
            return None;
        }
        let disenchant = match action {
            Action::Back => false,
            Action::Disenchant => true,
            _ => return None,
        };
        Some((docs.interact.as_ref()?.craft.as_ref()?, disenchant))
    }

    pub(super) fn hold_edge(&mut self, revision: u64, edge: Edge) {
        if self.covered() && self.interact.revision == revision {
            self.advance_hold(Source::Pointer, Some(edge));
        }
    }

    fn advance_hold(&mut self, source: Source, edge: Option<Edge>) {
        if let Some(space) = self.log.world.docs.space()
            && let Some(action) = self.interact.advance(space, source, edge, Instant::now())
        {
            self.modal_action(self.interact.revision, action);
        }
    }

    pub(super) fn refresh_modal(&mut self) -> Task<Message> {
        let revision = self.log.world.docs.modal_revision;
        let changed = revision != self.interact.modal_revision;
        if changed {
            self.interact.modal_revision = revision;
            self.interact.changed_window(self.log.world.docs.space());
        }
        if self.combat_overlay.blocks_page() {
            return Task::none();
        }
        if !self.covered() {
            if !self.interact.charging() {
                self.interact.sent = None;
                self.interact.acknowledged = false;
            }
            return Task::none();
        }
        self.advance_hold(Source::Game, None);
        if changed
            && let Some(space) = self.log.world.docs.space()
            && space.quest_log
            && let Some(i) = space
                .entries
                .iter()
                .position(|e| Some(e.target) == space.current)
        {
            return scrollable::scroll_to(
                scrollable::Id::new("space-list"),
                scrollable::AbsoluteOffset {
                    x: 0.,
                    y: (i.saturating_sub(2) * 62) as f32,
                },
            );
        }
        Task::none()
    }

    fn modal_notice(&self) -> Option<Notice> {
        if self.covered() || self.power != Power::Idle || !self.log.world.in_world {
            return None;
        }
        if self.interact.commerce_hidden
            && self.page == Page::Home
            && self.wheel.is_none()
            && !self.keyboard.is_open()
            && !self.trackpad.is_open()
            && let Some(market) = self.log.world.docs.commerce()
        {
            return Some(Notice::Reopen(market.title()));
        }
        if self.interact.acknowledged && self.interact.charging() && self.wheel.is_none() {
            return self.interact.sent.map(Notice::Hold);
        }
        None
    }

    pub(super) fn notice_region(&self) -> Option<(iced::Rectangle, bool)> {
        let (width, height, interactive) = match self.modal_notice()? {
            Notice::Reopen(_) => (160_f32, 48., true),
            Notice::Hold(_) => (260., 80., false),
        };
        let width = width.min(self.viewport.width);
        Some((
            iced::Rectangle {
                x: (self.viewport.width - width) / 2.,
                y: 0.,
                width,
                height,
            },
            interactive,
        ))
    }

    pub(super) fn modal_view(&self) -> Option<Element<'_, Message>> {
        if !self.covered() {
            return Some(match self.modal_notice()? {
                Notice::Reopen(label) => {
                    let reopen = button(text(label))
                        .padding([8, 16])
                        .on_press(Message::ToggleCommerce(self.interact.revision));
                    container(reopen).center_x(Fill).padding(8).into()
                }
                Notice::Hold(sent) => {
                    let label = match sent.target {
                        Target::Quest(_) => "Abandoning quest…",
                        Target::Item { .. } => "Deleting item…",
                    };
                    let remaining = (1. - sent.start.elapsed().as_secs_f32() / 0.8).max(0.);
                    let notice = column![
                        skin::heading(label, 17),
                        progress_bar(0.0..=1., remaining).height(6)
                    ]
                    .spacing(6);
                    container(container(notice).width(260).padding(12).style(skin::panel))
                        .center_x(Fill)
                        .padding(12)
                        .into()
                }
            });
        }
        let docs = &self.log.world.docs;
        let card = if let Some(dialog) = docs.dialog() {
            self.dialog_card(dialog)
        } else if let Some(space) = docs.space() {
            self.space_card(space)
        } else {
            self.commerce_card(docs.commerce()?)
        };
        Some(
            opaque(container(card).center(Fill).padding(16).style(|_| {
                container::Style::default().background(Color::from_rgba8(0, 0, 0, 0.68))
            }))
            .into(),
        )
    }

    fn space_card<'a>(&'a self, space: &'a SpaceWindow) -> Element<'a, Message> {
        let rev = self.interact.revision;
        let display = self.controller.display();
        let command = |label: String, action, available| -> Element<'a, Message> {
            let face = button(text(label)).padding([9, 16]);
            if available
                && self.controls.as_ref().is_some_and(|controls| {
                    self.profession_space_action(action)
                        .is_none_or(|(craft, disenchant)| {
                            self.rooms
                                .professions
                                .space_intent(&self.log.world, craft, disenchant)
                                .is_some_and(|intent| {
                                    controls.can_profession(&self.log.world, &intent)
                                })
                        })
                })
            {
                focus::confirm_button(face, Message::Interact(rev, action))
            } else {
                face.into()
            }
        };
        let mut head = row![
            skin::heading(
                if space.quest_log {
                    "Quest Log Full"
                } else {
                    "Make Space"
                },
                25
            )
            .width(Fill)
        ]
        .spacing(10);
        if space.disenchant.is_some() {
            head = head.push(command("Disenchant".into(), Action::Disenchant, true));
        }
        head = head.push(command(
            if space.rare {
                "No".into()
            } else if self.profession_space_action(Action::Back).is_some() {
                "Back to recipe".into()
            } else {
                display.command_label(Face::B, "{button}   Back")
            },
            Action::Back,
            space.back.is_some(),
        ));
        let mut content = column![head, text(&space.context).size(16)].spacing(12);
        if space.rare {
            if let Some(target) = space.current
                && let Some(e) = space.entry(target).filter(|e| e.cell.is_some())
            {
                content = content
                    .push(skin::heading(format!("Permanently delete {}?", e.name), 20))
                    .push(text(&e.detail))
                    .push(command(
                        display.command_label(Face::A, "{button}   Yes, delete"),
                        Action::Finish(target),
                        e.cell.is_some() && !space.blocked,
                    ));
            } else {
                content = content.push(text("That item changed. Choose No to go back."));
            }
        } else {
            if space.quest_log {
                let mut list = column![].spacing(4);
                for entry in &space.entries {
                    let target = entry.target;
                    let selected = space.current == Some(target);
                    let pending = self.interact.acknowledged
                        && self.interact.sent.is_some_and(|c| c.target == target);
                    let detail = if pending {
                        "Abandon requested"
                    } else {
                        &entry.detail
                    };
                    let face = button(
                        column![
                            text(&entry.name).size(17),
                            text(detail).size(14).style(skin::muted_text)
                        ]
                        .spacing(3),
                    )
                    .padding([7, 12])
                    .width(Fill)
                    .height(58)
                    .style(|theme, status| skin::button_style(theme, skin::Button::Bronze, status));
                    let face = focus::highlight(face, selected);
                    let row: Element<_> = if !space.blocked && entry.cell.is_some() {
                        focus::guarded_press(
                            face,
                            Message::Hold(rev, Edge::Press(target)),
                            Message::Hold(rev, Edge::Release(target)),
                            Message::Hold(rev, Edge::Cancel),
                        )
                    } else {
                        face.into()
                    };
                    list = list.push(row);
                }
                if space.entries.is_empty() {
                    list = list.push(text("No quests can be abandoned."));
                }
                let items = scrollable(list)
                    .id(scrollable::Id::new("space-list"))
                    .width(Fill)
                    .height(Fill);
                content = content.push(items);
            } else {
                let bags = self
                    .rooms
                    .space_bags(
                        space,
                        &self.log.world.fields,
                        &self.assets,
                        display.glyphs,
                        !self.reduced_motion(),
                    )
                    .map(move |message| match message {
                        rooms::Message::SpaceLook(target) => {
                            Message::Interact(rev, Action::Look(target))
                        }
                        other => Message::Room(other),
                    });
                content = content.push(bags);
            }
            let fraction = self
                .interact
                .sent
                .map(|sent| (1. - sent.start.elapsed().as_secs_f32() / 0.8).max(0.))
                .unwrap_or_else(|| {
                    self.interact
                        .charge
                        .map_or(0., |c| c.start.elapsed().as_secs_f32().min(1.))
                });
            let target = space
                .current
                .filter(|&t| !space.blocked && space.entry(t).is_some_and(|e| e.cell.is_some()));
            let hint = if self.interact.sent.is_some()
                && !self.interact.acknowledged
                && self.controls.is_none()
            {
                "Hold complete · Preview only".into()
            } else if self.interact.sent.is_some() {
                if space.quest_log {
                    "Abandoning quest…".into()
                } else {
                    "Deleting item…".into()
                }
            } else if space.quest_log {
                display.command_label(Face::A, "Hold {button} to abandon")
            } else if fraction >= 1. {
                "Release to drop permanently".into()
            } else if target.is_none() && space.holding.is_none() {
                "Choose an item to drop".into()
            } else {
                display.command_label(Face::A, "Hold {button} to drop permanently")
            };
            let status = self
                .controls
                .as_ref()
                .and_then(InputControls::interact_error)
                .or(space.status.as_deref());
            if space.quest_log {
                content =
                    content.push(skin::heading(status.map(str::to_owned).unwrap_or(hint), 19));
            } else {
                content = content.push_maybe(status.map(|line| text(line).size(15)));
                let face = button(text(hint).size(18).center().width(Fill))
                    .width(Fill)
                    .padding([9, 12])
                    .style(|theme, status| skin::button_style(theme, skin::Button::Red, status));
                let hold: Element<_> =
                    if let Some(target) = target.filter(|_| self.interact.sent.is_none()) {
                        focus::guarded_press(
                            face,
                            Message::Hold(rev, Edge::Press(target)),
                            Message::Hold(rev, Edge::Release(target)),
                            Message::Hold(rev, Edge::Cancel),
                        )
                    } else {
                        face.into()
                    };
                content = content.push(hold);
            }
            content = content.push(progress_bar(0.0..=1., fraction).height(10));
        }
        if self.controls.is_none() {
            content = content.push(
                text("Preview only. Game actions are unavailable.")
                    .size(14)
                    .style(skin::muted_text),
            );
        }
        container(content)
            .width(Fill)
            .max_width(if space.quest_log { 620 } else { 760 })
            .max_height(if space.quest_log { 580 } else { 660 })
            .padding(16)
            .style(skin::panel)
            .into()
    }

    fn dialog_card<'a>(&'a self, d: &'a Dialog) -> Element<'a, Message> {
        let display = self.controller.display();
        let mut content = column![skin::heading(
            d.text.as_deref().unwrap_or("World of Warcraft"),
            23
        ),]
        .spacing(14);
        if let Some(sub) = &d.sub {
            content = content.push(text(sub.as_str()).size(17));
        }
        if let Some(seconds) = d.seconds_left {
            content = content.push(text(format!("{seconds} s")).style(skin::muted_text));
        }
        if !d.focused
            && !d.pad_ab
            && let Some(key) = &d.focus_key
        {
            let key =
                Face::for_key(key).map_or(key.as_str(), |face| display.command_badge(face).symbol);
            content = content.push(text(format!("{key}  Focus dialog")));
        }
        let mut choices = row![].spacing(10);
        for b in &d.buttons {
            let label = b.label.as_deref().unwrap_or("…");
            let primary = d.answer("PAD1") == Some(b.slot);
            let hint = if primary {
                Some(Face::A)
            } else if d.answer("PAD2") == Some(b.slot) {
                Some(Face::B)
            } else {
                None
            };
            let caption = row![]
                .push_maybe(hint.map(|face| {
                    controller::ButtonGlyph::Face(display.command_badge(face)).view(22.)
                }))
                .push(text(label).size(17))
                .spacing(8)
                .align_y(iced::Alignment::Center);
            let face = button(caption)
                .padding([10, 18])
                .style(move |theme, status| {
                    skin::button_style(
                        theme,
                        if primary {
                            skin::Button::Selected
                        } else {
                            skin::Button::Bronze
                        },
                        status,
                    )
                });
            let choice = if self.controls.is_some()
                && self
                    .log
                    .world
                    .docs
                    .dialogs
                    .as_ref()
                    .is_some_and(|d| d.touch)
                && d.cell(b.slot).is_some()
            {
                focus::confirm_button(
                    face,
                    Message::Interact(self.interact.revision, Action::Answer(b.slot)),
                )
            } else {
                face.into()
            };
            choices = choices.push(choice);
        }
        content = content.push(choices.wrap());
        if let Some(status) = self
            .controls
            .as_ref()
            .and_then(InputControls::interact_error)
        {
            content = content.push(text(status).style(skin::muted_text));
        }
        container(scrollable(content).height(iced::Shrink))
            .max_width(480)
            .max_height(self.viewport.height - 40.)
            .padding(24)
            .style(skin::panel)
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn example(quest: bool) -> SpaceWindow {
        let doc = if quest {
            json!({"qfull":{"k":1,"list":[{"id":12,"title":"A quest","slot":2}]},"nav":{"cur":"qfdel 12"}})
        } else {
            json!({"craft":{"k":1,"space":{"delete":true,"bags":[{"bag":0,"items":[{"bag":0,"slot":1,"id":101,"count":4,"quality":1}]}],
                "confirm":{"token":4,"cell":8,"key":"bag 0 1 101"}}},"nav":{"cur":"bag 0 1 101"}})
        };
        SpaceWindow::parse(doc.as_object().unwrap()).unwrap()
    }

    #[test]
    fn quest_fires_once_at_fill_but_an_item_waits_for_the_matching_release() {
        for quest in [true, false] {
            let space = example(quest);
            let t = space.current.unwrap();
            let mut state = State::default();
            let start = Instant::now();
            let mut step = |source, edge, ms| {
                state.advance(&space, source, edge, start + Duration::from_millis(ms))
            };
            assert_eq!(step(Source::Keyboard, Some(Edge::Press(t)), 0), None);
            assert_eq!(step(Source::Keyboard, Some(Edge::Release(t)), 900), None);
            assert_eq!(step(Source::Keyboard, Some(Edge::Press(t)), 1000), None);
            assert_eq!(step(Source::Game, None, 1999), None);
            assert_eq!(
                step(Source::Game, None, 2000),
                quest.then_some(Action::Finish(t))
            );
            assert_eq!(step(Source::Game, None, 2200), None);
            assert_eq!(step(Source::Pointer, Some(Edge::Release(t)), 2300), None);
            assert_eq!(
                step(Source::Keyboard, Some(Edge::Release(t)), 2400),
                (!quest).then_some(Action::Finish(t))
            );
            assert_eq!(step(Source::Keyboard, Some(Edge::Release(t)), 2500), None);
        }
    }

    #[test]
    fn confirmed_game_hold_finishes_once_and_cannot_follow_a_replacement() {
        let start = Instant::now();
        for quest in [true, false] {
            let mut space = example(quest);
            let target = space.current.unwrap();
            let mut state = State::default();
            space.holding = Some(target);
            state.advance(&space, Source::Game, None, start);
            state.acknowledge("lootdel 0 1 102", true, start + HOLD);
            assert!(state.sent.is_none());
            let cmd = if quest { "qfdel 12" } else { "lootdel 0 1 101" };
            state.acknowledge(cmd, true, start + HOLD);
            space.holding = None;
            state.changed_window(Some(&space));
            assert_eq!(state.sent.map(|c| c.target), Some(target));
            assert_eq!(
                state.advance(&space, Source::Game, None, start + HOLD),
                None
            );
            state.acknowledge(cmd, false, start + HOLD);
            assert!(state.sent.is_none());

            space.holding = Some(target);
            state.advance(&space, Source::Game, None, start);
            state.acknowledge(cmd, true, start + HOLD);
            space.holding = None;
            if quest {
                space.visit = Some(2);
            } else {
                space.token = Some(5);
            }
            state.changed_window(Some(&space));
            assert!(state.sent.is_none());
        }
    }

    #[test]
    fn rare_confirmation_needs_a_fresh_matching_key_up() {
        let mut space = example(false);
        space.rare = true;
        let t = space.current.unwrap();
        let mut state = State::default();
        let now = Instant::now();
        let press = Some(Edge::Press(t));
        let release = Some(Edge::Release(t));
        assert_eq!(state.advance(&space, Source::Keyboard, release, now), None);
        assert_eq!(state.advance(&space, Source::Keyboard, press, now), None);
        assert_eq!(state.advance(&space, Source::Game, None, now + HOLD), None);
        state.interrupt();
        assert_eq!(
            state.advance(&space, Source::Keyboard, release, now + HOLD),
            None
        );
        assert_eq!(state.advance(&space, Source::Keyboard, press, now), None);
        assert_eq!(
            state.advance(&space, Source::Keyboard, release, now),
            Some(Action::Finish(t))
        );
    }

    #[test]
    fn a_hold_cannot_finish_on_a_replacement_with_the_same_target() {
        for quest in [true, false] {
            let mut space = example(quest);
            let target = space.current.unwrap();
            let mut state = State::default();
            let start = Instant::now();
            state.advance(&space, Source::Keyboard, Some(Edge::Press(target)), start);
            if quest {
                space.visit = Some(2);
                assert_eq!(
                    state.advance(&space, Source::Game, None, start + HOLD),
                    None
                );
            } else {
                space.token = Some(5);
            }
            assert_eq!(
                state.advance(
                    &space,
                    Source::Keyboard,
                    Some(Edge::Release(target)),
                    start + HOLD
                ),
                None
            );
            assert!(state.sent.is_none());
        }
    }

    #[test]
    fn canceled_and_mirrored_holds_never_send_a_command() {
        let mut space = example(false);
        let t = space.current.unwrap();
        let start = Instant::now();
        let mut state = State::default();
        for edge in [Edge::Cancel, Edge::Release(Target::Quest(12))] {
            state.advance(&space, Source::Pointer, Some(Edge::Press(t)), start);
            assert_eq!(
                state.advance(&space, Source::Pointer, Some(edge), start + HOLD),
                None
            );
        }
        state.advance(&space, Source::Pointer, Some(Edge::Press(t)), start);
        state.interrupt();
        assert_eq!(
            state.advance(
                &space,
                Source::Pointer,
                Some(Edge::Release(t)),
                start + HOLD
            ),
            None
        );
        space.holding = Some(t);
        assert_eq!(state.advance(&space, Source::Game, None, start), None);
        assert_eq!(
            state.advance(&space, Source::Game, None, start + HOLD),
            None
        );
        space.holding = None;
        assert_eq!(
            state.advance(&space, Source::Game, None, start + HOLD),
            None
        );
    }
}

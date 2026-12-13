use iced::keyboard::key::Named;
use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Element, Fill, Task};
use serde_json::Value;
use std::f32::consts::TAU;

use super::{Kind, Open, Pick, Rules};
use crate::companion::{Companion, Message, Page, WheelControl, focus, settings};
use crate::{rooms, skin};

#[derive(Clone, Copy, Debug)]
pub(in crate::companion) enum Action {
    Close,
    Turn(i32),
    Inspect(usize),
}

pub(in crate::companion) struct Input {
    pub(in crate::companion) kind: Kind,
    pub(in crate::companion) rules: Rules,
    opener_down: bool,
    arrows: [bool; 4],
    pointed: bool,
}

pub(in crate::companion) enum Motion {
    Aim(f32),
    Clear,
    Confirm,
    Close,
    None,
}

impl Input {
    pub(in crate::companion) fn new(kind: Kind, rules: Rules, opener_down: bool) -> Self {
        Self {
            kind,
            rules,
            opener_down,
            arrows: [false; 4],
            pointed: false,
        }
    }

    pub(in crate::companion) fn release_opener(&mut self) -> Motion {
        self.opener_down = false;
        if self.rules.open != Open::Hold {
            Motion::None
        } else if self.kind.is_class() && self.rules.pick == Pick::Release && self.pointed {
            Motion::Confirm
        } else {
            Motion::Close
        }
    }

    pub(in crate::companion) fn clear_aim(&mut self) {
        self.pointed = false;
    }

    pub(in crate::companion) fn cancel_press(&mut self) {
        self.opener_down = false;
        self.arrows = [false; 4];
        self.clear_aim();
    }

    pub(in crate::companion) fn pointed(&mut self, pointed: bool) {
        self.pointed = pointed;
    }

    pub(in crate::companion) fn arrow(&mut self, key: Named, pressed: bool) -> Motion {
        let index = match key {
            Named::ArrowUp => 0,
            Named::ArrowRight => 1,
            Named::ArrowDown => 2,
            Named::ArrowLeft => 3,
            _ => return Motion::None,
        };
        if self.arrows[index] == pressed {
            return Motion::None;
        }
        self.arrows[index] = pressed;
        if pressed {
            let [up, right, down, left] = self.arrows.map(i32::from);
            let (x, y) = (right - left, up - down);
            return if (x, y) == (0, 0) {
                Motion::Clear
            } else {
                Motion::Aim((x as f32).atan2(y as f32).rem_euclid(TAU))
            };
        }
        if self.arrows.into_iter().any(|held| held) {
            return Motion::None;
        }
        if self.rules.pick == Pick::Release {
            if self.kind.is_class() && self.opener_down {
                if self.rules.open == Open::Hold {
                    return Motion::Clear;
                }
            } else if self.pointed {
                return Motion::Confirm;
            }
        }
        Motion::None
    }
}

pub(in crate::companion) struct Wheel {
    pages: Vec<PreviewPage>,
    page: usize,
    pub(in crate::companion) focus: Option<usize>,
    detail: Option<usize>,
}

struct PreviewPage {
    label: String,
    entries: Vec<Entry>,
}

struct Entry {
    name: String,
    note: String,
    icon: Option<u32>,
}

impl Entry {
    fn assignment(value: &Value) -> Option<Self> {
        let name = rooms::assignment_name(value);
        let icon = rooms::icon_id(&value["i"]);
        if name.is_empty() && icon.is_none() {
            return None;
        }
        Some(Self {
            name: rooms::or(name, || "Unknown assignment".into()),
            note: if value["k"].as_bool() == Some(false) {
                "Not learned".into()
            } else {
                String::new()
            },
            icon,
        })
    }

    fn item(value: &Value) -> Option<Self> {
        let name = rooms::word(&value["n"]);
        (!name.is_empty()).then_some(Self {
            name,
            note: rooms::count(&value["c"])
                .filter(|count| *count > 0)
                .map(|count| format!("Stack of {count}"))
                .unwrap_or_default(),
            icon: rooms::icon_id(&value["i"]),
        })
    }
}

impl Wheel {
    pub(in crate::companion) fn new(kind: Kind, fields: &Value) -> Self {
        let mut pages = Vec::new();
        let mut add = |label: String, mut entries: Vec<Entry>| {
            while !entries.is_empty() {
                let rest = entries.split_off(entries.len().min(8));
                pages.push(PreviewPage {
                    label: label.clone(),
                    entries,
                });
                entries = rest;
            }
        };
        match kind {
            Kind::Item => {
                let radial = &fields["radial"];
                let pins = (1..=8).filter_map(|i| {
                    let pin = &radial["pins"][i.to_string()];
                    (pin["have"].as_bool() == Some(true)).then_some(pin)
                });
                add(
                    String::new(),
                    pins.chain(rooms::rows(&radial["items"], 40))
                        .filter_map(Entry::item)
                        .collect(),
                );
            }
            Kind::Spell => {
                for radial in rooms::rows(&fields["sradial"]["list"], 12) {
                    if let Some(number) = rooms::number(&radial["u"], 1, 12) {
                        add(
                            format!("Radial {number}"),
                            rooms::rows(&radial["items"], 12)
                                .filter_map(Entry::assignment)
                                .collect(),
                        );
                    }
                }
            }
            Kind::Left | Kind::Right => {
                let side = if kind == Kind::Left { "l" } else { "r" };
                add(
                    String::new(),
                    rooms::rows(&fields["actionbar"]["hud"]["ca"][side]["e"], 8)
                        .filter_map(Entry::assignment)
                        .collect(),
                );
            }
            Kind::Pause => {}
        }
        Self {
            pages,
            page: 0,
            focus: None,
            detail: None,
        }
    }

    fn page(&self) -> Option<&PreviewPage> {
        self.pages.get(self.page)
    }

    fn entries(&self) -> &[Entry] {
        self.page().map_or(&[], |page| &page.entries)
    }

    pub(in crate::companion) fn showing_entries(&self) -> bool {
        self.detail.is_none() && !self.entries().is_empty()
    }

    pub(in crate::companion) fn inspect(&mut self, index: usize) {
        if self.showing_entries() && index < self.entries().len() {
            self.detail = Some(index);
            self.focus = None;
        }
    }

    pub(in crate::companion) fn turn(&mut self, direction: i32) {
        if self.showing_entries() {
            self.page = (self.page as i32 + direction).rem_euclid(self.pages.len() as i32) as usize;
            self.focus = None;
        }
    }

    pub(in crate::companion) fn aim(&mut self, angle: f32) -> bool {
        if !self.showing_entries() {
            return false;
        }
        let len = self.entries().len();
        self.focus = Some((angle * len as f32 / TAU).round() as usize % len);
        true
    }

    pub(in crate::companion) fn move_focus(&mut self, backwards: bool) {
        if self.showing_entries() {
            let length = self.entries().len();
            let index = self.focus.map_or(length, |index| index);
            self.focus = match (index, backwards) {
                (0, true) => None,
                (0, false) => (length > 1).then_some(1),
                (index, true) => Some(index - 1),
                (index, false) if index == length => Some(0),
                (index, false) => (index + 1 < length).then_some(index + 1),
            };
        }
    }

    pub(in crate::companion) fn view<'a>(
        &'a self,
        kind: Kind,
        width: f32,
        icon: impl Fn(u32) -> Option<iced::widget::image::Handle>,
    ) -> Element<'a, Message> {
        let close = control(
            if self.detail.is_some() {
                "Back"
            } else {
                "Close wheel"
            },
            Message::Wheel(Action::Close),
        );
        let body: Element<'_, Message> = if let Some(entry) =
            self.detail.and_then(|i| self.entries().get(i))
        {
            column![skin::heading(&entry.name, 26), text(&entry.note).size(16),]
                .push_maybe(
                    entry
                        .icon
                        .and_then(icon)
                        .map(|art| iced::widget::image(art).width(48).height(48)),
                )
                .spacing(10)
                .align_x(Alignment::Center)
                .into()
        } else if let Some(page) = self.page() {
            const POSITIONS: [(usize, usize); 8] = [
                (2, 0),
                (3, 1),
                (4, 2),
                (3, 3),
                (2, 4),
                (1, 3),
                (0, 2),
                (1, 1),
            ];
            let mut grid = [[None; 5]; 5];
            for index in 0..page.entries.len() {
                let (x, y) = POSITIONS[(index * 8 + page.entries.len() / 2) / page.entries.len()];
                grid[y][x] = Some(index);
            }
            let cell = (width / 5.6).clamp(48.0, 114.0);
            let rings = column(grid.into_iter().enumerate().map(|(y, cells)| {
                row(cells.into_iter().enumerate().map(|(x, index)| {
                    let face: Element<'_, Message> = if let Some(i) = index {
                        let entry = &page.entries[i];
                        let label = text(&entry.name).size(15).center().width(Fill).height(Fill);
                        focus::highlight(
                            button(label)
                                .on_press(Message::Wheel(Action::Inspect(i)))
                                .style(|theme, status| {
                                    skin::button_style(theme, skin::Button::Bronze, status)
                                }),
                            self.focus == Some(i),
                        )
                        .padding(4)
                        .width(Fill)
                        .height(Fill)
                        .into()
                    } else if (x, y) == (2, 2) {
                        skin::heading(&page.label, 19)
                            .center()
                            .width(Fill)
                            .height(Fill)
                            .into()
                    } else {
                        Space::new(Fill, Fill).into()
                    };
                    container(face).clip(true).width(cell).height(61).into()
                }))
                .spacing(4)
                .into()
            }))
            .spacing(4);
            let mut pane = column![].align_x(Alignment::Center).spacing(6);
            if self.pages.len() > 1 {
                pane = pane.push(
                    row![
                        control("Previous wheel page", Message::Wheel(Action::Turn(-1))),
                        control("Next wheel page", Message::Wheel(Action::Turn(1))),
                    ]
                    .spacing(8),
                );
            }
            pane.push(rings).into()
        } else {
            text("No entries from WoW.").size(16).into()
        };
        container(
            container(
                column![skin::heading(kind.label(), 28), body, close]
                    .align_x(Alignment::Center)
                    .spacing(12),
            )
            .padding(16)
            .style(skin::panel),
        )
        .center(Fill)
        .style(|_| container::Style::default().background(skin::INK))
        .into()
    }
}

fn control(label: &'static str, message: Message) -> Element<'static, Message> {
    button(text(label).size(15))
        .style(|theme, status| skin::button_style(theme, skin::Button::Bronze, status))
        .padding([6, 9])
        .on_press(message)
        .into()
}

pub(in crate::companion) struct Active {
    pub(in crate::companion) input: Input,
    pub(in crate::companion) preview: Option<Wheel>,
}

impl Companion {
    pub(in crate::companion) fn new_wheel(&self, kind: Kind, keyed: bool) -> Active {
        Active {
            input: Input::new(kind, self.controller.rules(kind), keyed),
            preview: (kind != Kind::Pause).then(|| Wheel::new(kind, &self.log.world.fields)),
        }
    }

    pub(in crate::companion) fn open_wheel(&mut self, kind: Kind, keyed: bool) -> Task<Message> {
        let can_open = self.log.world.in_world
            && !self.keyboard.is_open()
            && (self.page == Page::Home
                || kind == Kind::Pause && self.can_browse()
                || kind != Kind::Pause
                    && matches!(self.page, Page::Room(room) if room.key == "controller"));
        if !can_open || self.wheel.is_some() {
            return Task::none();
        }
        let focus = if kind == Kind::Pause {
            self.show(Page::HomeMenu)
        } else {
            Task::none()
        };
        self.wheel = Some(self.new_wheel(kind, keyed));
        focus
    }

    pub(in crate::companion) fn close_wheel(&mut self) -> Task<Message> {
        match self.wheel.take() {
            Some(active) if active.input.kind == Kind::Pause => {
                let previous = self.navigation.before_menu;
                if self.pad_focus.active() && previous != Page::Home {
                    return self.show(previous);
                }
                if self.pad_focus.active() {
                    self.release_controller();
                } else if let Some(controls) = &mut self.controls {
                    controls.close_armada_pad();
                }
                self.show(previous)
            }
            Some(_) => self.focus_page(),
            None => Task::none(),
        }
    }

    pub(in crate::companion) fn back_wheel(&mut self) -> Task<Message> {
        if self.page == Page::HomeMenu && self.pause.back_from_emotes() {
            Task::none()
        } else {
            self.close_wheel()
        }
    }

    pub(in crate::companion) fn key(
        &mut self,
        key: Named,
        modifiers: iced::keyboard::Modifiers,
        pressed: bool,
    ) -> Task<Message> {
        use crate::companion::{CHAT, MAP};

        if self.power != super::super::Power::Idle {
            use super::super::PowerAction;
            return match key {
                Named::Escape | Named::Backspace if pressed => {
                    self.update_power(PowerAction::Cancel)
                }
                Named::Enter | Named::Space if pressed && modifiers.is_empty() => {
                    self.update_power(PowerAction::Close)
                }
                _ => Task::none(),
            };
        }

        if let Some(kind) = Kind::from_key(key) {
            if pressed {
                if !modifiers.is_empty() || !self.wheel_keys.insert(kind) {
                    return Task::none();
                }
                return if self
                    .wheel
                    .as_ref()
                    .is_some_and(|wheel| wheel.input.kind == kind)
                {
                    self.close_wheel()
                } else {
                    self.open_wheel(kind, true)
                };
            }
            self.wheel_keys.remove(&kind);
            if let Some(wheel) = &mut self.wheel
                && wheel.input.kind == kind
                && wheel.input.opener_down
                && wheel
                    .preview
                    .as_ref()
                    .is_none_or(|preview| preview.detail.is_none())
            {
                let motion = wheel.input.release_opener();
                return self.wheel_motion(motion);
            }
            return Task::none();
        }

        if let Some(wheel) = &mut self.wheel {
            let motion = match key {
                Named::ArrowUp | Named::ArrowRight | Named::ArrowDown | Named::ArrowLeft
                    if !pressed || modifiers.is_empty() =>
                {
                    wheel.input.arrow(key, pressed)
                }
                Named::Escape | Named::Backspace if pressed => return self.back_wheel(),
                Named::Enter | Named::Space if pressed && modifiers.is_empty() => {
                    if wheel.input.rules.pick == Pick::Accept
                        || wheel
                            .preview
                            .as_ref()
                            .is_none_or(|preview| !preview.showing_entries())
                    {
                        Motion::Confirm
                    } else {
                        Motion::None
                    }
                }
                Named::PageUp | Named::PageDown if pressed => {
                    return self.update_wheel(Action::Turn(if key == Named::PageUp {
                        -1
                    } else {
                        1
                    }));
                }
                Named::Tab if pressed => {
                    self.move_wheel_focus(modifiers.shift());
                    return Task::none();
                }
                _ => Motion::None,
            };
            return self.wheel_motion(motion);
        }
        let spellbook = self.page == Page::Room(crate::companion::SPELLBOOK);
        if spellbook
            && matches!(
                key,
                Named::Enter | Named::Space | Named::Escape | Named::Backspace
            )
        {
            let revision = self.rooms.book.gesture(&self.log.world.fields);
            if pressed {
                self.spellbook_keys.entry(key).or_insert(revision);
                return Task::none();
            }
            if self.spellbook_keys.remove(&key) != Some(revision) {
                return Task::none();
            }
        } else if !pressed {
            return Task::none();
        }
        if modifiers.is_empty() && (self.rooms.chat.menu_open() || self.page == Page::Room(CHAT)) {
            use crate::input_controls::PadPress;
            use crate::platform::PadButton;
            let press = match key {
                Named::PageUp => Some(PadPress::PageLeft),
                Named::PageDown => Some(PadPress::PageRight),
                Named::ArrowUp if self.rooms.chat.menu_open() => {
                    Some(PadPress::Navigate(PadButton::Up))
                }
                Named::ArrowDown if self.rooms.chat.menu_open() => {
                    Some(PadPress::Navigate(PadButton::Down))
                }
                Named::Enter | Named::Space if self.rooms.chat.menu_open() => {
                    Some(PadPress::Navigate(PadButton::Accept))
                }
                _ => None,
            };
            if let Some(press) = press {
                return self.navigate_pad(press);
            }
        }
        let nearby = self.nearby_surface() && self.rooms.quests.nearby_open();
        let quest_room =
            matches!(self.page, Page::Room(room) if matches!(room.key, "map" | "quests"));
        let buffs = self.page == Page::Room(crate::companion::BUFFS);
        let collections = self.page == Page::Room(crate::companion::COLLECTIONS);
        let social = self.page == Page::Room(crate::companion::SOCIAL);
        let bags = self.page == Page::Room(crate::companion::BAGS);
        if spellbook && self.rooms.book.local_binding() {
            use crate::input_controls::PadPress;
            if key == Named::Tab {
                return self.navigate_pad(if modifiers.shift() {
                    PadPress::CancelAim
                } else {
                    PadPress::Start
                });
            }
            if matches!(key, Named::Escape | Named::Backspace) && modifiers.is_empty() {
                return self.back();
            }
        }
        if !nearby && key == Named::Tab && modifiers.is_empty() && self.can_browse() && !buffs {
            return self.navigate_pad(crate::input_controls::PadPress::Select);
        }
        if modifiers.is_empty()
            && matches!(key, Named::PageUp | Named::PageDown)
            && (self.page == Page::Settings
                || self.page == Page::Room(crate::companion::BAGS)
                || social
                || (spellbook && !self.binding())
                || self.page == Page::Room(crate::companion::QUESTS))
        {
            use crate::input_controls::PadPress;
            return self.navigate_pad(if key == Named::PageUp {
                PadPress::TriggerLeft
            } else {
                PadPress::TriggerRight
            });
        }
        if (buffs && (modifiers.is_empty() || key == Named::Tab))
            || ((nearby
                || quest_room
                || spellbook
                || self.page == Page::Settings
                || collections
                || social
                || bags
                || matches!(self.page, Page::EditHome(_)))
                && modifiers.is_empty())
        {
            use crate::input_controls::PadPress;
            use crate::platform::PadButton;
            if (nearby || quest_room || spellbook || buffs || collections || social || bags)
                && matches!(key, Named::PageUp | Named::PageDown)
            {
                return self.navigate_pad(if key == Named::PageUp {
                    PadPress::PageLeft
                } else {
                    PadPress::PageRight
                });
            }
            let button = match key {
                Named::ArrowLeft => Some(PadButton::Left),
                Named::ArrowRight => Some(PadButton::Right),
                Named::ArrowUp => Some(PadButton::Up),
                Named::ArrowDown => Some(PadButton::Down),
                Named::Enter | Named::Space => Some(PadButton::Accept),
                Named::Escape | Named::Backspace if !buffs => Some(PadButton::Back),
                Named::Tab if buffs => {
                    if !self.rooms.auras.back() {
                        self.rooms.auras.details();
                    }
                    return Task::none();
                }
                _ => None,
            };
            if let Some(button) = button {
                return self.navigate_pad(PadPress::Navigate(button));
            }
        }
        match key {
            Named::Escape | Named::Backspace => self.back(),
            Named::Tab => self.move_focus(modifiers.shift()),
            Named::Enter | Named::Space if modifiers.is_empty() => self.accept(),
            Named::PageUp | Named::PageDown if self.page == Page::Settings => {
                self.update_settings(settings::Event::Scroll(key == Named::PageDown))
            }
            Named::ArrowLeft if modifiers.alt() => self.update(Message::Pick(Page::Room(CHAT))),
            Named::ArrowRight if modifiers.alt() => self.update(Message::Pick(Page::Room(MAP))),
            Named::ArrowDown if modifiers.alt() => self.show(Page::Home),
            _ => Task::none(),
        }
    }

    fn wheel_motion(&mut self, motion: Motion) -> Task<Message> {
        match motion {
            Motion::Close => self.close_wheel(),
            Motion::Confirm => self.confirm_wheel(),
            Motion::Aim(angle) => {
                let active = self.wheel.as_mut().expect("aim requires an open wheel");
                let pointed = if let Some(preview) = &mut active.preview {
                    preview.aim(angle)
                } else {
                    self.pause.aim(angle)
                };
                active.input.pointed(pointed);
                Task::none()
            }
            Motion::Clear => {
                let active = self.wheel.as_mut().expect("aim requires an open wheel");
                active.input.clear_aim();
                if let Some(preview) = &mut active.preview {
                    preview.focus = None;
                } else {
                    self.pause.focus = WheelControl::Resume;
                }
                Task::none()
            }
            Motion::None => Task::none(),
        }
    }

    fn confirm_wheel(&mut self) -> Task<Message> {
        let Some(wheel) = &self.wheel else {
            return Task::none();
        };
        if let Some(preview) = &wheel.preview {
            self.update_wheel(preview.focus.map_or(Action::Close, Action::Inspect))
        } else {
            self.select_pause(self.pause.focus)
        }
    }

    pub(in crate::companion) fn update_wheel(&mut self, action: Action) -> Task<Message> {
        let Some(active) = &mut self.wheel else {
            return Task::none();
        };
        match action {
            Action::Close => return self.close_wheel(),
            Action::Turn(direction) => {
                active.input.clear_aim();
                if let Some(preview) = &mut active.preview {
                    preview.turn(direction);
                } else {
                    self.navigation.turn(direction > 0, !self.reduced_motion());
                    self.pause.turn(direction);
                }
            }
            Action::Inspect(index) => {
                if let Some(preview) = &mut active.preview {
                    active.input.clear_aim();
                    preview.inspect(index);
                }
            }
        }
        Task::none()
    }

    fn move_wheel_focus(&mut self, backwards: bool) {
        let active = self
            .wheel
            .as_mut()
            .expect("focus movement requires an open wheel");
        active.input.clear_aim();
        if let Some(preview) = &mut active.preview {
            preview.move_focus(backwards);
        } else {
            self.pause.move_focus(backwards);
        }
    }

    pub(in crate::companion) fn wheel_pad(
        &mut self,
        press: crate::input_controls::PadPress,
    ) -> Task<Message> {
        use crate::input_controls::PadPress::{
            CancelAim, FaceLeft, FaceTop, Navigate, PageLeft, PageRight, Select,
        };
        use crate::input_controls::WheelShortcut;
        use crate::platform::PadButton;

        let active = self
            .wheel
            .as_ref()
            .expect("wheel input requires an open wheel");
        match press {
            Navigate(PadButton::Back) => self.back_wheel(),
            Navigate(PadButton::Accept)
                if active.input.rules.pick == Pick::Accept
                    || active
                        .preview
                        .as_ref()
                        .is_some_and(|preview| !preview.showing_entries()) =>
            {
                if self.pad_focus.active()
                    && active.input.kind == Kind::Pause
                    && self.pause.focus == WheelControl::Resume
                {
                    Task::none()
                } else {
                    self.confirm_wheel()
                }
            }
            PageLeft => self.update_wheel(Action::Turn(-1)),
            PageRight => self.update_wheel(Action::Turn(1)),
            Select if active.input.kind == Kind::Pause => self.select_pause(WheelControl::Power),
            FaceLeft if active.input.kind == Kind::Pause => {
                self.select_pause(WheelControl::EditHome)
            }
            FaceTop if active.input.kind == Kind::Pause => self.select_pause(WheelControl::Screens),
            CancelAim if active.input.kind == Kind::Pause => {
                self.pause.cancel_stick();
                Task::none()
            }
            Navigate(
                button @ (PadButton::Up | PadButton::Down | PadButton::Left | PadButton::Right),
            ) => {
                if active.input.kind != Kind::Pause {
                    self.move_wheel_focus(matches!(button, PadButton::Up | PadButton::Left));
                } else if !self.pad_focus.active() {
                    return self.wheel_shortcut(match button {
                        PadButton::Up => WheelShortcut::Emotes,
                        PadButton::Down => WheelShortcut::SitStand,
                        PadButton::Left => WheelShortcut::Trackpad,
                        PadButton::Right => WheelShortcut::Keyboard,
                        _ => unreachable!("matched D-pad direction"),
                    });
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hold_release_class_wheel_picks_only_when_the_opener_is_released_while_aiming() {
        let rules = Rules {
            open: Open::Hold,
            pick: Pick::Release,
        };
        let mut input = Input::new(Kind::Left, rules, true);
        assert!(matches!(input.arrow(Named::ArrowUp, true), Motion::Aim(_)));
        input.pointed(true);
        assert!(matches!(input.release_opener(), Motion::Confirm));

        let mut input = Input::new(Kind::Right, rules, true);
        assert!(matches!(input.arrow(Named::ArrowUp, true), Motion::Aim(_)));
        input.pointed(true);
        assert!(matches!(input.arrow(Named::ArrowUp, false), Motion::Clear));
        input.clear_aim();
        assert!(matches!(input.release_opener(), Motion::Close));
    }

    #[test]
    fn release_mode_waits_for_all_aiming_keys_and_for_the_class_opener() {
        let rules = Rules {
            open: Open::Tap,
            pick: Pick::Release,
        };
        let mut input = Input::new(Kind::Item, rules, false);
        assert!(matches!(input.arrow(Named::ArrowUp, true), Motion::Aim(_)));
        assert!(matches!(
            input.arrow(Named::ArrowRight, true),
            Motion::Aim(_)
        ));
        input.pointed(true);
        assert!(matches!(input.arrow(Named::ArrowUp, false), Motion::None));
        assert!(matches!(
            input.arrow(Named::ArrowRight, false),
            Motion::Confirm
        ));

        let mut input = Input::new(Kind::Right, rules, true);
        input.arrow(Named::ArrowUp, true);
        input.pointed(true);
        assert!(matches!(input.arrow(Named::ArrowUp, false), Motion::None));
        assert!(matches!(input.release_opener(), Motion::None));
        input.arrow(Named::ArrowUp, true);
        assert!(matches!(
            input.arrow(Named::ArrowUp, false),
            Motion::Confirm
        ));
    }

    #[test]
    fn previews_read_published_pins_stacks_spell_pages_and_class_sides() {
        let fields = json!({
            "radial": {
                "pins": {"1": {"n": "Missing", "have": false}, "2": {"n": "Hearthstone", "have": true}},
                "items": [{"n": "Bandage", "c": 4}]
            },
            "sradial": {"list": [
                {"u": 4, "items": [{"n": "Heal"}]},
                {"u": 7, "items": [{"n": "Teleport", "k": false}]}
            ]},
            "actionbar": {"hud": {"ca": {
                "l": {"e": [{"n": "Charge"}]},
                "r": {"e": [{"n": "Taunt"}]}
            }}}
        });
        let items = Wheel::new(Kind::Item, &fields);
        assert_eq!(items.entries()[0].name, "Hearthstone");
        assert_eq!(items.entries()[1].note, "Stack of 4");
        let mut spells = Wheel::new(Kind::Spell, &fields);
        assert_eq!(spells.entries()[0].name, "Heal");
        spells.turn(1);
        assert_eq!(spells.page().unwrap().label, "Radial 7");
        assert_eq!(spells.entries()[0].note, "Not learned");
        assert_eq!(Wheel::new(Kind::Left, &fields).entries()[0].name, "Charge");
        assert_eq!(Wheel::new(Kind::Right, &fields).entries()[0].name, "Taunt");
    }
}

use super::{
    Companion, Message, PadButton, PadEvent, PadModifiers, PadPhase, PadPress, Page, Power,
    SPELLBOOK,
};
use crate::input_controls::{NativePad, bags::Intent};
use crate::platform::pad_link::Packet;
use evdev::{EventSummary, KeyCode};
use iced::{Task, keyboard::key::Named};
use std::time::Instant;

#[derive(Default)]
pub(super) enum PadFocus {
    #[default]
    Game,
    Addon,
    Direct {
        turn: u32,
        pad: NativePad,
        bag_press_intent: Option<Intent>,
    },
}

impl PadFocus {
    pub(super) fn active(&self) -> bool {
        !matches!(self, Self::Game)
    }

    pub(super) fn uses_bag_controls(&self) -> bool {
        !matches!(self, Self::Addon)
    }

    pub(super) fn direct(&self) -> bool {
        matches!(self, Self::Direct { .. })
    }
}

impl Companion {
    pub(super) fn clear_spellbook_input(&mut self) {
        self.spellbook_keys.clear();
        self.spellbook_pad.fill(None);
    }

    pub(super) fn spellbook_pad_input(&self) -> bool {
        self.page == Page::Room(SPELLBOOK)
            && self.wheel.is_none()
            && self.pause_tool().is_none()
            && !self.covered()
            && !self.combat_overlay.blocks_page()
            && self.power == Power::Idle
    }

    pub(super) fn spellbook_pad_edge(&mut self, button: PadButton, down: bool) -> Task<Message> {
        let index = match button {
            PadButton::Accept => 0,
            PadButton::Back => 1,
            _ => return Task::none(),
        };
        let stamp = self.rooms.book.gesture(&self.log.world.fields);
        let held = &mut self.spellbook_pad[index];
        if down {
            held.get_or_insert(stamp);
        } else if held.take() == Some(stamp) {
            return self.navigate_pad(PadPress::Navigate(button));
        }
        Task::none()
    }

    pub(super) fn controller_modifiers(&mut self, modifiers: Option<PadModifiers>) {
        self.rooms.book.trigger(modifiers.map(|pad| pad.triggers));
        self.dashboard
            .set_pad_modifiers(modifiers, &self.log.world.fields, &self.log.world.docs);
    }

    pub(super) fn release_controller(&mut self) {
        self.spellbook_pad.fill(None);
        if self.interact.controller_down {
            self.interact.controller_down = false;
            self.interact.cancel_hold();
        }
        match std::mem::take(&mut self.pad_focus) {
            PadFocus::Game => return,
            PadFocus::Addon => {
                if let Some(controls) = &mut self.controls {
                    controls.close_armada_pad();
                }
            }
            PadFocus::Direct { turn, .. } => {
                self.pause.direct = false;
                self.controller_modifiers(Some(PadModifiers::default()));
                if let Some(link) = &self.pad_link {
                    link.release(turn);
                }
            }
        }
        self.context = None;
        self.sync_local_pad();
    }

    fn return_to_game(&mut self) -> Task<Message> {
        if !self.pad_focus.direct() {
            return Task::none();
        }
        self.release_controller();
        self.power = Power::Idle;
        self.close_tools();
        self.show(Page::Home)
    }

    pub(super) fn poll_controller(&mut self) -> Task<Message> {
        if self
            .pad_link
            .as_ref()
            .is_some_and(|link| !link.keep_alive())
        {
            self.pad_link = None;
        }
        if !self.log.world.in_world || self.pad_link.is_none() {
            return self.return_to_game();
        }
        if let PadFocus::Direct { pad, .. } = &mut self.pad_focus
            && let Some(event) = pad.repeat(Instant::now())
        {
            return self.direct_event(event);
        }
        Task::none()
    }

    pub(super) fn routed_input(&mut self, packet: Packet) -> Task<Message> {
        let Some(link) = self.pad_link.as_ref() else {
            return Task::none();
        };
        if packet.turn == 0 {
            return self.return_to_game();
        }
        if !self.log.world.in_world || self.power == Power::Waiting {
            link.release(packet.turn);
            return Task::none();
        }
        let phase = if self.pause_tool().is_some() {
            PadPhase::Tool
        } else if self.page == Page::HomeMenu {
            PadPhase::Wheel
        } else {
            PadPhase::Room
        };
        let now = Instant::now();
        let spellbook = self.spellbook_pad_input();
        let accept_edge = match packet.event.destructure() {
            EventSummary::Key(_, KeyCode::BTN_SOUTH, edge @ (0 | 1)) => Some(edge == 1),
            _ => None,
        };
        let command = (accept_edge == Some(true)).then(|| self.bag_accept_command());
        if let PadFocus::Direct {
            turn,
            pad,
            bag_press_intent,
        } = &mut self.pad_focus
        {
            if *turn != packet.turn {
                return Task::none();
            }
            if let Some(command) = command {
                *bag_press_intent = command;
            }
            let previous = pad.modifiers();
            let event = pad.input(packet.event, Some(phase), now);
            let modifiers = pad.modifiers();
            if modifiers != previous {
                self.controller_modifiers(Some(modifiers));
            }
            if let Some(down) = accept_edge
                && (self.interact.controller_down
                    || (self.covered() && self.log.world.docs.space().is_some()))
            {
                self.space_accept(down);
                return Task::none();
            }
            if spellbook
                && self.rooms.book.local_binding()
                && matches!(
                    packet.event.destructure(),
                    EventSummary::Key(_, KeyCode::BTN_THUMBR, 1)
                )
            {
                return self.navigate_pad(PadPress::CancelAim);
            }
            if spellbook
                && let EventSummary::Key(
                    _,
                    key @ (KeyCode::BTN_SOUTH | KeyCode::BTN_EAST),
                    edge @ (0 | 1),
                ) = packet.event.destructure()
            {
                let button = if key == KeyCode::BTN_SOUTH {
                    PadButton::Accept
                } else {
                    PadButton::Back
                };
                let task = self.spellbook_pad_edge(button, edge == 1);
                return match event {
                    Some(PadEvent::Press(PadPress::Navigate(
                        PadButton::Accept | PadButton::Back,
                    )))
                    | None => task,
                    Some(event) => task.chain(self.direct_event(event)),
                };
            }
            return event.map_or_else(Task::none, |event| self.direct_event(event));
        }
        if self.last_turn == packet.turn {
            return Task::none();
        }
        let mut pad = NativePad::default();
        let Some(event @ (PadEvent::Acquired | PadEvent::Browse)) =
            pad.input(packet.event, None, now)
        else {
            return Task::none();
        };
        self.last_turn = packet.turn;
        self.release_controller();
        self.pad_focus = PadFocus::Direct {
            turn: packet.turn,
            pad,
            bag_press_intent: None,
        };
        self.pause.direct = true;
        self.controller_modifiers(Some(PadModifiers::default()));
        self.sync_combat_overlay();
        self.sync_local_pad();
        if self.covered() || self.power != Power::Idle {
            return Task::none();
        }
        if event == PadEvent::Acquired {
            self.show(Page::HomeMenu)
        } else if self.page == Page::Home && self.pause_tool().is_none() {
            self.show(self.navigation.last)
        } else {
            self.focus_page()
        }
    }

    pub(super) fn bag_accept_command(&self) -> Option<Intent> {
        if self.page != Page::Room(super::BAGS)
            || self.display == super::Display::Single
            || self.covered()
            || self.wheel.is_some()
            || self.pause_tool().is_some()
        {
            return None;
        }
        match self.rooms.bag_press(
            PadPress::Navigate(PadButton::Accept),
            &self.log.world,
            self.controls.as_ref(),
        ) {
            Some(crate::rooms::Message::BagCommand(intent)) => Some(intent),
            _ => None,
        }
    }

    fn direct_event(&mut self, event: PadEvent) -> Task<Message> {
        if event == PadEvent::Press(PadPress::Navigate(PadButton::Accept))
            && let PadFocus::Direct {
                bag_press_intent, ..
            } = &mut self.pad_focus
            && bag_press_intent.take() != self.bag_accept_command()
        {
            return Task::none();
        }
        match event {
            PadEvent::Released => self.return_to_game(),
            PadEvent::Press(press) if self.covered() => {
                let key = match press {
                    PadPress::Navigate(PadButton::Accept) => Named::Enter,
                    PadPress::Navigate(PadButton::Back) => Named::Escape,
                    _ => {
                        self.space_move(press);
                        return Task::none();
                    }
                };
                self.modal_key(key, true);
                self.modal_key(key, false);
                Task::none()
            }
            PadEvent::Repeat(direction) if self.covered() => {
                self.space_move(PadPress::Navigate(direction));
                Task::none()
            }
            PadEvent::Press(PadPress::Navigate(PadButton::Accept | PadButton::Back))
                if self.spellbook_pad_input() =>
            {
                Task::none()
            }
            event => self.handle_pad(event),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        companion::{BAGS, Display, REFERENCE_LAYOUT_SIZE, SOCIAL, settings},
        input_controls::InputControls,
        platform::pad_link::Link,
    };
    use evdev::{InputEvent, KeyCode as Key, KeyEvent};
    use std::os::unix::net::UnixDatagram;

    fn app() -> (Companion, UnixDatagram, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _) = Companion::new(
            dir.path().into(),
            Display::Windowed,
            Display::Windowed,
            dir.path().into(),
            false,
            None,
            REFERENCE_LAYOUT_SIZE,
            settings::State::new(None),
        );
        let (link, host) = Link::pair();
        app.pad_link = Some(link);
        app.log.world.in_world = true;
        (app, host, dir)
    }

    fn tap(app: &mut Companion, turn: u32, key: Key) {
        for value in [1, 0] {
            let _ = app.update(Message::Routed(Packet {
                turn,
                event: KeyEvent::new(key, value).into(),
            }));
        }
    }

    fn released(socket: &UnixDatagram, turn: u32) {
        let mut bytes = [0; 4];
        assert_eq!(socket.recv(&mut bytes).unwrap(), 4);
        assert_eq!(u32::from_ne_bytes(bytes), turn);
        assert_eq!(
            socket.recv(&mut bytes).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn idle_controller_tick_checks_the_gaming_mode_hud_window() {
        use iced::futures::{StreamExt, executor::block_on};
        use iced_runtime::{Action, task::into_stream, window::Action::RunWithHandle};

        let (mut app, _host, dir) = app();
        app.display = Display::GamingMode;
        let helper = dir.path().join("post.exe");
        std::fs::File::create(&helper).unwrap();
        app.controls = Some(InputControls::open(dir.path(), dir.path(), &helper).unwrap());

        let Some(mut actions) = into_stream(app.update(Message::Tick)) else {
            panic!("The idle controller tick dropped the HUD window check.");
        };
        block_on(async {
            while let Some(action) = actions.next().await {
                if matches!(action, Action::Window(RunWithHandle(id, _)) if id == app.window) {
                    return;
                }
            }
            panic!("The idle controller tick did not check the HUD window.");
        });
    }

    #[test]
    fn spellbook_save_requires_a_fresh_native_pad_and_keyboard_press() {
        use iced::keyboard::Modifiers;
        use serde_json::json;

        let (mut app, _host, _dir) = app();
        let wings = |fight| json!({"page":1,"form":0,"fight":fight,"sets":[[{}],[],[],[]]});
        app.log.world.fields = json!({
            "spellbook":{"lines":[{"k":1,"n":"General"}],
                "items":[{"t":1,"ln":1,"sl":1,"id":3,"n":"Nova","pv":4}],
                "binding":{"rev":8,"active":0,"forms":[],"cboff":false,
                    "normal":[wings(false)],"combat":[wings(true)]}}
        });
        let _ = app.show(Page::Room(SPELLBOOK));
        tap(&mut app, 1, Key::BTN_SELECT);
        tap(&mut app, 1, Key::BTN_NORTH);
        assert!(app.rooms.book.local_binding());
        tap(&mut app, 1, Key::BTN_THUMBR);
        tap(&mut app, 1, Key::BTN_DPAD_LEFT);
        assert!(!app.rooms.book.local_reviewing());
        tap(&mut app, 1, Key::BTN_THUMBR);
        let pad = |app: &mut Companion, value| {
            let _ = app.update(Message::Routed(Packet {
                turn: 1,
                event: KeyEvent::new(Key::BTN_SOUTH, value).into(),
            }));
        };
        let key = |app: &mut Companion, pressed| {
            let _ = app.update(Message::Key(Named::Enter, Modifiers::empty(), pressed));
        };
        pad(&mut app, 1);
        key(&mut app, true);
        tap(&mut app, 1, Key::BTN_DPAD_LEFT);
        assert!(app.rooms.book.local_reviewing());
        pad(&mut app, 0);
        key(&mut app, false);
        assert!(app.rooms.book.local_reviewing());

        tap(&mut app, 1, Key::BTN_SOUTH);
        assert!(app.rooms.book.local_binding());
        assert!(!app.rooms.book.local_reviewing());
        tap(&mut app, 1, Key::BTN_DPAD_LEFT);
        assert!(app.rooms.book.local_reviewing());
        key(&mut app, true);
        key(&mut app, false);
        assert!(!app.rooms.book.local_reviewing());

        let _ = app.show(Page::Room(BAGS));
        assert!(!app.rooms.book.local_binding());
    }

    #[test]
    fn bag_use_cannot_be_released_as_a_sale() {
        let (mut app, _host, _dir) = app();
        let (controls, fields) = InputControls::bag_test_session();
        app.controls = Some(controls);
        app.log.world.live_bags = true;
        app.log.world.fields = fields;
        let _ = app.show(Page::Room(BAGS));
        tap(&mut app, 1, Key::BTN_SELECT);
        tap(&mut app, 1, Key::BTN_SOUTH);
        let use_item = app.bag_accept_command().unwrap();
        let edge = |value| {
            Message::Routed(Packet {
                turn: 1,
                event: KeyEvent::new(Key::BTN_SOUTH, value).into(),
            })
        };
        let _ = app.update(edge(1));
        app.log.world.fields["bags"]["ctx"] = serde_json::json!("merchant");
        let sell = app.bag_accept_command().unwrap();
        assert_ne!(use_item, sell);
        let _ = app.update(edge(0));
        assert_eq!(
            app.bag_accept_command(),
            Some(sell),
            "release must not post a sale"
        );
        tap(&mut app, 1, Key::BTN_SOUTH);
        assert!(
            app.bag_accept_command().is_none(),
            "a fresh press posts the sale once"
        );
    }

    #[test]
    fn bag_options_and_make_space_keep_direct_input_until_return() {
        use serde_json::json;
        let (mut app, _host, _dir) = app();
        app.log.world.fields =
            json!({"bags":{"items":[{"bag":0,"slot":1,"id":101,"name":"Cloth"}]}});
        let _ = app.show(Page::Room(BAGS));
        tap(&mut app, 1, Key::BTN_SELECT);
        tap(&mut app, 1, Key::BTN_NORTH);
        assert!(app.pad_focus.direct() && app.rooms.bag_item_open());
        tap(&mut app, 1, Key::BTN_EAST);
        assert!(app.pad_focus.direct() && !app.rooms.bag_item_open());
        assert_eq!(app.page, Page::Room(BAGS));
        let doc = json!({"iv":"i195","nav":{"cur":"bag 0 1 101"},"loot":{"space":{
            "delete":true,"bags":[{"bag":0,"items":[{"bag":0,"slot":1,"id":101,"count":1,"quality":1}]}],
            "confirm":{"key":"bag 0 1 101","token":1,"cell":5}
        }}});
        app.log.world.docs.interact = crate::world::Interact::parse(doc.as_object().unwrap());
        let edge = |value| {
            Message::Routed(Packet {
                turn: 1,
                event: KeyEvent::new(Key::BTN_SOUTH, value).into(),
            })
        };
        let _ = app.update(edge(1));
        assert!(app.interact.charging());
        let _ = app.update(edge(0));
        assert!(!app.interact.charging());
        let _ = app.update(edge(1));
        app.log.world.docs.interact = None;
        let _ = app.update(edge(0));
        assert!(app.pad_focus.direct() && !app.rooms.bag_item_open());
    }

    #[test]
    fn select_owns_last_room_until_explicit_return_even_if_window_focus_changes() {
        let (mut app, host, _dir) = app();
        let _ = app.show(Page::Room(SOCIAL));
        let _ = app.show(Page::Home);
        tap(&mut app, 1, Key::BTN_SELECT);
        assert_eq!(app.page, Page::Room(SOCIAL));
        let _ = app.update(Message::Focused(true));
        let _ = app.update(Message::Focused(false));
        tap(&mut app, 1, Key::BTN_TL);
        assert_eq!(app.page, Page::Room(BAGS));
        tap(&mut app, 1, Key::BTN_START);
        assert_eq!(app.page, Page::HomeMenu);
        tap(&mut app, 1, Key::BTN_EAST);
        assert_eq!(app.page, Page::Room(BAGS));
        assert!(app.pad_focus.direct());
        tap(&mut app, 1, Key::BTN_SELECT);
        released(&host, 1);
        tap(&mut app, 1, Key::BTN_START);
        assert_eq!(app.page, Page::Home);
        assert!(!app.pad_focus.active());
        tap(&mut app, 2, Key::BTN_SELECT);
        assert_eq!(app.page, Page::Room(BAGS));
        tap(&mut app, 2, Key::BTN_EAST);
        assert_eq!(app.page, Page::Home);
        released(&host, 2);
    }

    #[test]
    fn start_works_in_combat_and_select_cancels_power_without_confirmation() {
        let (mut app, host, _dir) = app();
        let _ = app.show(Page::Room(SOCIAL));
        app.log.world.fields = serde_json::json!({"actionbar":{"hudS":{"c":true}}});
        app.sync_combat_overlay();
        assert!(app.combat_overlay.blocks_page());
        tap(&mut app, 5, Key::BTN_START);
        assert_eq!(app.page, Page::HomeMenu);
        assert!(!app.combat_overlay.blocks_page());
        tap(&mut app, 5, Key::BTN_THUMBL);
        assert_eq!(app.power, Power::Confirm);
        tap(&mut app, 5, Key::BTN_SELECT);
        assert_eq!(app.power, Power::Idle);
        assert_eq!(app.page, Page::Home);
        released(&host, 5);
    }

    #[test]
    fn timeout_and_launcher_loss_clear_ownership_and_the_ring() {
        let (mut app, host, _dir) = app();
        tap(&mut app, 7, Key::BTN_START);
        let _ = app.update(Message::Routed(Packet {
            turn: 0,
            event: InputEvent::new(0, 0, 0),
        }));
        assert!(!app.pad_focus.active());
        assert_eq!(app.page, Page::Home);
        tap(&mut app, 8, Key::BTN_START);
        assert!(app.pad_focus.active());
        drop(host);
        let _ = app.poll_controller();
        assert!(!app.pad_focus.active());
        assert_eq!(app.page, Page::Home);
    }
}

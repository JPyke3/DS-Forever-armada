use super::{
    Companion, Message, PadButton, PadEvent, PadPhase, PadPress, Page, Power, TriggerLayer,
};
use crate::input_controls::NativePad;
use crate::platform::pad_link::Packet;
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
    },
}

impl PadFocus {
    pub(super) fn active(&self) -> bool {
        !matches!(self, Self::Game)
    }

    pub(super) fn direct(&self) -> bool {
        matches!(self, Self::Direct { .. })
    }
}

impl Companion {
    pub(super) fn controller_layer(&mut self, layer: Option<TriggerLayer>) {
        self.rooms.book.trigger(layer);
        self.dashboard
            .set_trigger_layer(layer, &self.log.world.fields, &self.log.world.docs);
    }

    pub(super) fn release_controller(&mut self) {
        match std::mem::take(&mut self.pad_focus) {
            PadFocus::Game => return,
            PadFocus::Addon => {
                if let Some(controls) = &mut self.controls {
                    controls.close_armada_pad();
                }
            }
            PadFocus::Direct { turn, .. } => {
                self.pause.direct = false;
                self.controller_layer(Some(TriggerLayer::Base));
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
        if let PadFocus::Direct { turn, pad } = &mut self.pad_focus {
            if *turn != packet.turn {
                return Task::none();
            }
            let layer = pad.trigger_layer();
            let event = pad.input(packet.event, Some(phase), now);
            let next = pad.trigger_layer();
            if next != layer {
                self.controller_layer(Some(next));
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
        };
        self.pause.direct = true;
        self.controller_layer(Some(TriggerLayer::Base));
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

    fn direct_event(&mut self, event: PadEvent) -> Task<Message> {
        match event {
            PadEvent::Released => self.return_to_game(),
            PadEvent::Press(press) if self.covered() => {
                let key = match press {
                    PadPress::Navigate(PadButton::Accept) => Named::Enter,
                    PadPress::Navigate(PadButton::Back) => Named::Escape,
                    _ => return Task::none(),
                };
                self.modal_key(key, true);
                self.modal_key(key, false);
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
            settings::State::new(),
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

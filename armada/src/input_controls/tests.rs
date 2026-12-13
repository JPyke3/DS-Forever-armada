use std::fs::OpenOptions;
use std::io::Write;
use std::process::Command;

use serde_json::json;

use super::*;
use crate::world::{LogObservation, WorldLog};

const TIMEOUT: Duration = Duration::from_secs(3);

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn hub() -> Value {
    json!({
        "type": "hub",
        "hub": {
            "boot": 12, "typing": false, "combat": false,
            "sw": {
                "row": "uisw", "player": "hidden", "target": "shown",
                "cols": {"PLAYER_SHOW": 0, "PLAYER_HIDE": 1, "TARGET_SHOW": 2, "TARGET_HIDE": 3}
            },
            "pad": {
                "v": "pad28", "x": 360, "y": 12, "cw": 6, "ch": 2, "cols": 60,
                "pw": 960, "ph": 540, "popupTop": 94.9,
                "rows": {"uisw": 0}, "sizes": {"uisw": 40}
            }
        }
    })
}

fn armada_pad_hub() -> Value {
    let mut report = hub();
    report["hub"]["armadapad"] = json!({"v": "ap2", "row": "pause", "renew": 40, "release": 41, "room": 42, "tool": 43, "wheel": 44, "close": 45});
    report["hub"]["pad"]["rows"]["pause"] = json!(10);
    report["hub"]["pad"]["sizes"]["pause"] = json!(60);
    report
}

fn armada_pad_event(boot: u32, n: u32, event: &str, key: Option<&str>) -> Value {
    let mut report = json!({"type": "armadapad", "v": "ap2", "boot": boot, "n": n, "event": event});
    if let Some(key) = key {
        report["key"] = json!(key);
    }
    report
}

fn layout(hidden: bool) -> Value {
    let mut doc = hub();
    let hub = doc["hub"].as_object_mut().unwrap();
    hub.extend([
        ("row".into(), json!("ui")),
        ("pending".into(), json!(false)),
        ("want".into(), json!(if hidden { 6 } else { 4 })),
        ("hs".into(), json!({"v": "hs2", "ch": hidden})),
        (
            "els".into(),
            json!([
                {"bit": 1, "id": "hud", "hidden": hidden},
                {"bit": 2, "id": "tracker", "hidden": true}
            ]),
        ),
    ]);
    hub.get_mut("pad").unwrap()["rows"]["ui"] = json!(1);
    hub.get_mut("pad").unwrap()["sizes"]["ui"] = json!(40);
    doc
}

fn shared_layout(hidden: u32) -> Value {
    let mut doc = layout(hidden & 2 != 0);
    let ids = ["minimap", "hud", "tracker", "chat", "dialogs"];
    let elements: Vec<_> = ids
        .into_iter()
        .enumerate()
        .map(|(bit, id)| json!({"id": id, "bit": bit, "hidden": hidden & (1 << bit) != 0}))
        .collect();
    doc["hub"]["want"] = json!(hidden);
    doc["hub"]["els"] = json!(elements);
    doc
}

pub(super) fn prefix(at: SystemTime) -> String {
    let local = local_time(at).unwrap();
    format!(
        "{}/{} {:02}:{:02}:{:02}.{:03}  [N][Lua] ",
        local.tm_mon + 1,
        local.tm_mday,
        local.tm_hour,
        local.tm_min,
        local.tm_sec,
        at.duration_since(UNIX_EPOCH).unwrap().subsec_millis()
    )
}

fn wire(seq: u32, part: u32, total: u32, at: SystemTime, payload: &str) -> String {
    format!("{}WCB1|{seq}|{part}/{total}|{payload}\r\n", prefix(at))
}

fn coordinates(tap: &Tap) -> (f64, f64, f64, f64) {
    (tap.aim.left, tap.aim.top, tap.aim.right, tap.aim.bottom)
}

struct Fixture {
    controls: InputControls,
    taps: Receiver<Request>,
    now: Clock,
}

impl Fixture {
    fn new() -> Self {
        Self::starting(UNIX_EPOCH + seconds(1_796_472_000))
    }

    fn starting(start: SystemTime) -> Self {
        let (transport, taps) = mpsc::channel();
        let controls = InputControls::with_transport(start, move |tap| {
            transport.send(tap).unwrap();
            Ok(())
        })
        .unwrap();
        Self {
            controls,
            taps,
            now: Clock {
                wall: start + seconds(2),
                steady: Instant::now(),
            },
        }
    }

    fn observe(&mut self, doc: Value) {
        self.observe_at(doc, self.now.wall - seconds(1));
    }

    fn observe_at(&mut self, doc: Value, time: SystemTime) {
        self.observe_line(doc, &wire(1, 1, 1, time, "{}"));
    }

    fn observe_line(&mut self, doc: Value, line: &str) {
        self.controls
            .state
            .observe(doc.as_object().unwrap(), line.as_bytes(), self.now);
    }

    fn poll(&mut self, log: &mut WorldLog) {
        let now = self.now;
        log.poll_with(|event| match event {
            LogObservation::Restart => self.controls.reset_log(),
            LogObservation::Invalidated => self.controls.invalidate_log(),
            LogObservation::Document(doc, line) => self.controls.state.observe(doc, line, now),
        });
    }

    fn advance(&mut self, duration: Duration) {
        self.now.wall += duration;
        self.now.steady += duration;
    }

    fn choose(&mut self, label: &str, index: usize) -> io::Result<()> {
        let setting = SETTINGS
            .iter()
            .find(|setting| setting.label == label)
            .unwrap();
        self.controls.choose_at(Choice { setting, index }, self.now)
    }

    fn cast(&mut self, column: u32) -> io::Result<()> {
        self.controls.touch_cast_at(TouchCast(column), self.now)
    }

    fn reported(&self, label: &str) -> SettingView {
        let setting = SETTINGS
            .iter()
            .find(|setting| setting.label == label)
            .unwrap();
        self.controls.setting_at(setting, self.now).unwrap()
    }

    fn sync(&mut self, hide: bool) -> bool {
        let placement = if hide {
            HudPlacement::Companion {
                minimap: true,
                controller: true,
            }
        } else {
            HudPlacement::Game
        };
        self.controls.sync_hud_at(placement, self.now)
    }

    fn sync_companion(&mut self, minimap: bool, controller: bool) -> bool {
        self.controls.sync_hud_at(
            HudPlacement::Companion {
                minimap,
                controller,
            },
            self.now,
        )
    }

    fn expect_layout(&mut self, column: u32) {
        let x = 360.0 + f64::from(column) * 6.0;
        assert_eq!(coordinates(&self.receive()), (x, 14., x + 6., 16.));
    }

    fn receive(&mut self) -> Tap {
        match self.receive_request() {
            Request::Tap(tap) => tap,
            _ => panic!("expected a tap"),
        }
    }

    fn receive_request(&mut self) -> Request {
        let request = self.taps.recv_timeout(TIMEOUT).unwrap();
        let deadline = Instant::now() + TIMEOUT;
        while self.controls.pending.is_some() {
            assert!(Instant::now() < deadline, "worker did not reply");
            self.controls.collect_reply();
            thread::yield_now();
        }
        request
    }
}

#[test]
fn game_menu_opens_with_escape_and_leaves_an_open_menu_alone() {
    let mut fixture = Fixture::new();
    let mut report = hub();
    report["hub"]["gm"] = json!({"open": false, "quit": 1});
    fixture.observe(report.clone());
    fixture
        .controls
        .game_menu_at(GameMenuAction::Open, fixture.now)
        .unwrap();
    assert!(matches!(
        fixture.receive_request(),
        Request::GameMenuKey { pressed, expires }
            if pressed == fixture.now.wall && expires == pressed + POST_TIME
    ));
    assert!(matches!(
        fixture.controls.game_menu_feedback(),
        Some(Ok(GameMenuAction::Open))
    ));

    report["hub"]["gm"]["open"] = json!(true);
    fixture.observe(report);
    fixture
        .controls
        .game_menu_at(GameMenuAction::Open, fixture.now)
        .unwrap();
    assert!(fixture.taps.try_recv().is_err());
}

#[test]
fn exit_game_only_taps_the_live_quit_cell_once() {
    let mut fixture = Fixture::new();
    let mut report = hub();
    report["hub"]["gm"] = json!({"open": false});
    report["hub"]["pad"]["rows"]["gamemenu"] = json!(11);
    report["hub"]["pad"]["sizes"]["gamemenu"] = json!(40);
    fixture.observe(report.clone());
    assert!(
        fixture
            .controls
            .game_menu_at(GameMenuAction::Quit, fixture.now)
            .is_err()
    );

    report["hub"]["gm"]["quit"] = json!(1);
    for field in ["combat", "typing"] {
        report["hub"][field] = json!(true);
        fixture.observe(report.clone());
        assert!(
            fixture
                .controls
                .game_menu_at(GameMenuAction::Quit, fixture.now)
                .is_err()
        );
        report["hub"][field] = json!(false);
    }
    fixture.observe_at(report.clone(), fixture.now.wall - FRESH_TIME);
    assert!(
        fixture
            .controls
            .game_menu_at(GameMenuAction::Quit, fixture.now)
            .is_err()
    );
    assert!(fixture.taps.try_recv().is_err());

    fixture.observe(report);
    fixture
        .controls
        .game_menu_at(GameMenuAction::Quit, fixture.now)
        .unwrap();
    assert_eq!(coordinates(&fixture.receive()), (366., 34., 372., 36.));
    assert!(matches!(
        fixture.controls.game_menu_feedback(),
        Some(Ok(GameMenuAction::Quit))
    ));
    fixture.advance(seconds(1));
    fixture.controls.tick_at(true, fixture.now);
    assert!(fixture.taps.try_recv().is_err());
}

#[test]
fn armada_pad_only_requests_lease_cells_from_a_live_safe_layout() {
    let mut fixture = Fixture::new();
    let mut report = armada_pad_hub();
    report["hub"]["armadapad"]["renew"] = json!(29);
    fixture.observe(report);
    fixture.controls.tick_at(true, fixture.now);
    assert!(fixture.taps.try_recv().is_err());

    fixture.observe(armada_pad_hub());
    fixture.controls.tick_at(true, fixture.now);
    assert_eq!(coordinates(&fixture.receive()), (606., 32., 612., 34.));

    fixture.advance(COOLDOWN);
    fixture.controls.tick_at(true, fixture.now);
    assert_eq!(coordinates(&fixture.receive()), (600., 32., 606., 34.));
    fixture.advance(COOLDOWN);
    fixture.controls.tick_at(true, fixture.now);
    assert!(fixture.taps.try_recv().is_err());

    fixture.advance(seconds(2));
    fixture.controls.tick_at(true, fixture.now);
    assert_eq!(coordinates(&fixture.receive()), (600., 32., 606., 34.));

    fixture.advance(seconds(2));
    fixture.controls.tick_at(false, fixture.now);
    assert!(fixture.taps.try_recv().is_err());
}

#[test]
fn legacy_home_bags_can_still_release_the_controller() {
    let mut f = Fixture::new();
    f.observe(armada_pad_hub());
    for x in [606., 600.] {
        f.controls.tick_at(true, f.now);
        assert_eq!(coordinates(&f.receive()), (x, 32., x + 6., 34.));
        f.advance(COOLDOWN);
    }
    f.observe(armada_pad_event(12, 1, "homebags", None));
    assert_eq!(f.controls.take_armada_pad(), Some(PadEvent::HomeBags));
    f.controls.state.armada_pad.request_close(f.now.steady);
    f.controls.tick_at(true, f.now);
    assert_eq!(coordinates(&f.receive()), (630., 32., 636., 34.));
    assert_eq!(f.controls.take_armada_pad(), Some(PadEvent::Released));
    f.observe(armada_pad_event(12, 2, "press", Some("PAD4")));
    assert_eq!(f.controls.take_armada_pad(), None);
}

#[test]
fn armada_pad_replays_only_current_boot_navigation_between_take_and_release() {
    use crate::platform::PadButton;

    let mut fixture = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("General.log");
    let mut log = WorldLog::new(path.clone());
    let mut writer = OpenOptions::new()
        .create_new(true)
        .append(true)
        .open(path)
        .unwrap();
    let mut sequence = 0;
    let mut send = |fixture: &mut Fixture, report: Value, stamp: SystemTime| {
        sequence += 1;
        write!(
            writer,
            "{}",
            wire(sequence, 1, 1, stamp, &report.to_string())
        )
        .unwrap();
        fixture.poll(&mut log);
        fixture.controls.take_armada_pad()
    };
    let first = fixture.now.wall;
    assert_eq!(send(&mut fixture, armada_pad_hub(), first), None);
    fixture.advance(seconds(3));
    let live = fixture.now.wall;
    let press = |boot, n, key| armada_pad_event(boot, n, "press", Some(key));
    let acquire = |boot, n| armada_pad_event(boot, n, "acquired", None);
    assert_eq!(send(&mut fixture, press(12, 1, "PAD1"), live), None);
    assert_eq!(send(&mut fixture, acquire(12, 2), first), None);
    assert_eq!(send(&mut fixture, acquire(11, 8), live), None);
    assert_eq!(
        send(&mut fixture, acquire(12, 3), live),
        Some(PadEvent::Acquired)
    );
    assert_eq!(send(&mut fixture, press(12, 4, "SPACE"), live), None);
    assert_eq!(
        send(&mut fixture, press(12, 4, "PADRSHOULDER"), live),
        Some(PadEvent::Press(PadPress::PageRight))
    );
    assert_eq!(send(&mut fixture, press(12, 4, "PAD1"), live), None);
    assert_eq!(
        send(&mut fixture, press(12, 5, "PADDDOWN"), live),
        Some(PadEvent::Press(PadPress::Navigate(PadButton::Down)))
    );
    assert_eq!(
        send(
            &mut fixture,
            armada_pad_event(12, 6, "repeat", Some("PAD1")),
            live
        ),
        None
    );
    assert_eq!(
        send(
            &mut fixture,
            armada_pad_event(12, 6, "repeat", Some("PADDUP")),
            live
        ),
        Some(PadEvent::Repeat(PadButton::Up))
    );
    assert_eq!(
        send(
            &mut fixture,
            armada_pad_event(12, 7, "released", None),
            live
        ),
        Some(PadEvent::Released)
    );
    assert_eq!(send(&mut fixture, press(12, 7, "PAD1"), live), None);
    assert_eq!(
        send(&mut fixture, acquire(12, 8), live),
        Some(PadEvent::Acquired)
    );

    let mut new_boot = armada_pad_hub();
    new_boot["hub"]["boot"] = json!(13);
    assert_eq!(
        send(&mut fixture, new_boot.clone(), live),
        Some(PadEvent::Released)
    );
    assert_eq!(send(&mut fixture, acquire(12, 9), live), None);
    assert_eq!(
        send(&mut fixture, acquire(13, 1), live),
        Some(PadEvent::Acquired)
    );
    let mut combat = new_boot.clone();
    combat["hub"]["combat"] = json!(true);
    assert_eq!(send(&mut fixture, combat, live), Some(PadEvent::Released));
    assert_eq!(send(&mut fixture, acquire(13, 2), live), None);
    assert_eq!(send(&mut fixture, new_boot, live), None);
    assert_eq!(
        send(&mut fixture, acquire(13, 3), live),
        Some(PadEvent::Acquired)
    );
    assert_eq!(
        send(&mut fixture, json!({"type": "bye", "boot": 13}), live),
        Some(PadEvent::Released)
    );
    assert_eq!(send(&mut fixture, acquire(13, 4), live), None);
}

#[test]
fn armada_radial_only_relays_typed_sectors_and_distinguishes_dpad_navigation() {
    let mut fixture = Fixture::new();
    fixture.observe(armada_pad_hub());
    let sector = |n, event, value| {
        let mut report = armada_pad_event(12, n, event, None);
        report["sector"] = value;
        report
    };
    fixture.observe(sector(1, "aim", json!(5)));
    assert_eq!(fixture.controls.take_armada_pad(), None);

    fixture.observe(armada_pad_event(12, 2, "acquired", None));
    assert_eq!(fixture.controls.take_armada_pad(), Some(PadEvent::Acquired));

    fixture.observe(sector(3, "aim", json!(8)));
    fixture.observe(sector(3, "aim", json!(1.5)));
    fixture.observe(armada_pad_event(12, 3, "aim", Some("PAD1")));
    let mut mixed_payload = armada_pad_event(12, 3, "dpad", Some("PADDUP"));
    mixed_payload["sector"] = json!(3);
    fixture.observe(mixed_payload);
    assert_eq!(fixture.controls.take_armada_pad(), None);

    fixture.observe(sector(3, "aim", json!(5)));
    fixture.observe(sector(4, "center", json!(4)));
    fixture.observe(armada_pad_event(12, 5, "neutral", None));
    fixture.observe(armada_pad_event(12, 6, "dpad", Some("PADDUP")));
    fixture.observe(armada_pad_event(12, 7, "press", Some("PADDUP")));
    fixture.observe(armada_pad_event(12, 8, "press", Some("PADRTRIGGER")));
    let seen = std::iter::from_fn(|| fixture.controls.take_armada_pad()).collect::<Vec<_>>();
    assert_eq!(
        seen,
        [
            PadEvent::Aim(Sector::from_index(5).unwrap()),
            PadEvent::Center(Sector::from_index(4).unwrap()),
            PadEvent::StickNeutral,
            PadEvent::Shortcut(WheelShortcut::Emotes),
            PadEvent::Press(PadPress::Navigate(crate::platform::PadButton::Up)),
            PadEvent::Press(PadPress::TriggerRight),
        ]
    );
}

#[test]
fn armada_pause_actions_post_once_to_the_live_cell_before_releasing() {
    for (action, x) in [
        (PauseAction::SitStand, 360.),
        (PauseAction::Emote(Sector::from_index(7).unwrap()), 414.),
    ] {
        let mut fixture = Fixture::new();
        assert!(
            fixture
                .controls
                .queue_pause_action_and_release_at(action, fixture.now)
                .is_err()
        );

        fixture.observe(armada_pad_hub());
        fixture
            .controls
            .queue_pause_action_and_release_at(action, fixture.now)
            .unwrap();
        fixture.controls.tick_at(true, fixture.now);
        assert_eq!(coordinates(&fixture.receive()), (x, 32., x + 6., 34.));

        fixture.advance(COOLDOWN - Duration::from_millis(1));
        fixture.controls.tick_at(true, fixture.now);
        assert!(fixture.taps.try_recv().is_err());
        fixture.advance(Duration::from_millis(1));
        fixture.controls.tick_at(true, fixture.now);
        assert_eq!(coordinates(&fixture.receive()), (630., 32., 636., 34.));

        let mut combat = armada_pad_hub();
        combat["hub"]["combat"] = json!(true);
        fixture.observe(combat);
        assert!(
            fixture
                .controls
                .queue_pause_action_and_release_at(action, fixture.now)
                .is_err()
        );

        fixture.observe(armada_pad_hub());
        fixture.advance(FRESH_TIME);
        assert!(
            fixture
                .controls
                .queue_pause_action_and_release_at(action, fixture.now)
                .is_err()
        );
    }
}

fn cast_hub() -> Value {
    let mut report = hub();
    report["hub"]["combat"] = json!(true);
    report["hub"]["pad"]["rows"]["tcast"] = json!(34);
    report["hub"]["pad"]["sizes"]["tcast"] = json!(32);
    report
}

fn cast_hud() -> Value {
    json!({
        "type": "full",
        "actionbar": {"hud": {"ok": true, "L": {"rt": [{"p": 5, "c": 20}]}}}
    })
}

fn aim_on(count: u32) -> Value {
    json!({"type": "padaim", "v": "pad28", "on": 1, "n": count, "x": 480, "y": 214.5})
}

fn aim_off(count: u32) -> Value {
    json!({"type": "padaim", "v": "pad28", "n": count, "x": 480, "y": 214.5})
}

#[test]
fn touch_cast_posts_the_live_spell_cell_in_combat() {
    let mut fixture = Fixture::new();
    let mut report = cast_hub();
    let hud = cast_hud();
    fixture.observe_at(hud.clone(), fixture.now.wall - seconds(3));
    fixture.observe(report.clone());
    assert!(fixture.cast(20).is_err());
    assert!(fixture.taps.try_recv().is_err());

    fixture.observe(hud);
    fixture.cast(20).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (480., 80., 486., 82.));

    report["hub"]["pad"]["popupTop"] = json!(81);
    fixture.observe(report);
    assert!(fixture.cast(20).is_err());
    assert!(fixture.taps.try_recv().is_err());
}

#[test]
fn touch_cast_places_once_at_the_reported_park_point() {
    let mut fixture = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("General.log");
    let mut writer = OpenOptions::new()
        .create_new(true)
        .append(true)
        .open(&path)
        .unwrap();
    let mut log = WorldLog::new(path);
    for (seq, doc) in [(1, cast_hub()), (2, cast_hud())] {
        write!(
            writer,
            "{}",
            wire(seq, 1, 1, fixture.now.wall, &doc.to_string())
        )
        .unwrap();
    }
    fixture.poll(&mut log);

    fixture.cast(20).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (480., 80., 486., 82.));
    fixture.advance(COOLDOWN);
    let published = fixture.now.wall;
    write!(
        writer,
        "{}",
        wire(3, 1, 1, published, &aim_on(1).to_string())
    )
    .unwrap();
    fixture.poll(&mut log);
    assert!(fixture.taps.try_recv().is_err());

    fixture.advance(COOLDOWN);
    fixture.cast(20).unwrap();
    let placement = fixture.receive();
    assert_eq!((placement.aim.width, placement.aim.height), (960, 540));
    assert_eq!(coordinates(&placement), (478., 212.5, 482., 216.5));
    assert_eq!(placement.expires, published + POST_TIME);

    fixture.observe_at(aim_on(1), fixture.now.wall);
    assert!(fixture.cast(20).is_err());
    assert!(fixture.taps.try_recv().is_err());
}

#[test]
fn aim_off_cancels_placement_and_a_duplicate_cannot_reopen_it() {
    let mut fixture = armed_placement(aim_on(2));
    fixture.advance(COOLDOWN);
    fixture.observe_at(aim_off(2), fixture.now.wall);
    fixture.cast(20).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (480., 80., 486., 82.));

    fixture.advance(COOLDOWN);
    fixture.observe_at(aim_on(2), fixture.now.wall);
    fixture.cast(20).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (480., 80., 486., 82.));

    fixture.advance(COOLDOWN);
    fixture.observe_at(aim_on(3), fixture.now.wall);
    fixture.observe_at(aim_off(1), fixture.now.wall);
    fixture.cast(20).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (478., 212.5, 482., 216.5));
}

#[test]
fn a_different_slot_or_preexisting_aim_uses_the_normal_cast_cell() {
    let mut fixture = armed_placement(aim_on(1));
    fixture.cast(21).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (486., 80., 492., 82.));
    fixture.advance(COOLDOWN);
    fixture.observe_at(aim_on(2), fixture.now.wall - seconds(1));
    fixture.cast(21).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (486., 80., 492., 82.));
    fixture.advance(COOLDOWN);
    fixture.observe_at(aim_off(2), fixture.now.wall);
    fixture.observe_at(aim_on(3), fixture.now.wall);
    fixture.cast(21).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (478., 212.5, 482., 216.5));

    let mut fixture = Fixture::new();
    fixture.observe(cast_hub());
    fixture.observe(cast_hud());
    fixture.observe(aim_on(1));
    for _ in 0..2 {
        fixture.cast(21).unwrap();
        assert_eq!(coordinates(&fixture.receive()), (486., 80., 492., 82.));
        fixture.advance(COOLDOWN);
    }
}

#[test]
fn stale_placement_does_not_post_even_with_a_fresh_hub() {
    let mut fixture = armed_placement(aim_on(1));
    fixture.advance(POST_TIME);
    fixture.observe(cast_hub());
    fixture.observe_at(aim_on(1), fixture.now.wall);
    assert!(fixture.cast(20).is_err());
    assert!(fixture.taps.try_recv().is_err());
}

#[test]
fn placement_refuses_missing_or_out_of_bounds_points_and_changed_viewports() {
    for (x, y) in [
        (json!(null), json!(214.5)),
        (json!(960), json!(214.5)),
        (json!(480), json!(-1)),
        (json!(485), json!(214.5)),
        (json!(640), json!(286)),
    ] {
        let mut report = aim_on(1);
        report["x"] = x;
        report["y"] = y;
        let mut fixture = armed_placement(report);
        assert!(fixture.cast(20).is_err());
        assert!(fixture.taps.try_recv().is_err());
    }

    let mut fixture = armed_placement(aim_on(1));
    let mut resized = cast_hub();
    resized["hub"]["pad"]["pw"] = json!(1280);
    resized["hub"]["pad"]["ph"] = json!(720);
    fixture.observe_at(resized, fixture.now.wall);
    assert!(fixture.cast(20).is_err());
    assert!(fixture.taps.try_recv().is_err());
}

#[test]
fn placement_does_not_survive_session_or_log_changes() {
    for invalidate in [
        InputControls::invalidate_log,
        InputControls::reset_log,
        InputControls::clear_touch_placement,
    ] {
        let mut fixture = armed_placement(aim_on(1));
        invalidate(&mut fixture.controls);
        fixture.observe_at(cast_hub(), fixture.now.wall);
        fixture.observe_at(cast_hud(), fixture.now.wall);
        fixture.cast(20).unwrap();
        assert_eq!(coordinates(&fixture.receive()), (480., 80., 486., 82.));
    }

    let mut fixture = armed_placement(aim_on(1));
    let mut next_boot = cast_hub();
    next_boot["hub"]["boot"] = json!(13);
    fixture.observe_at(next_boot, fixture.now.wall);
    fixture.observe_at(cast_hud(), fixture.now.wall);
    fixture.cast(20).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (480., 80., 486., 82.));
}

fn armed_placement(report: Value) -> Fixture {
    let mut fixture = Fixture::new();
    fixture.observe(cast_hub());
    fixture.observe(cast_hud());
    fixture.cast(20).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (480., 80., 486., 82.));
    fixture.advance(COOLDOWN);
    fixture.observe_at(report, fixture.now.wall);
    fixture
}

#[test]
fn fragmented_log_arms_only_a_named_single_press_and_caps_its_lifetime() {
    let mut fixture = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("General.log");
    let mut writer = OpenOptions::new()
        .create_new(true)
        .append(true)
        .open(&path)
        .unwrap();
    let mut log = WorldLog::new(path);

    let payload = hub().to_string();
    let (first, second) = payload.split_at(payload.len() / 2);
    let published = fixture.now.wall - seconds(1);
    write!(writer, "{}", wire(1, 1, 2, published, first)).unwrap();
    fixture.poll(&mut log);
    assert!(fixture.choose("Player frame", 1).is_err());
    write!(writer, "{}", wire(2, 2, 2, published, second)).unwrap();
    fixture.poll(&mut log);
    assert!(fixture.taps.try_recv().is_err());

    fixture.choose("Target frame", 0).unwrap();
    let tap = fixture.receive();
    assert_eq!((tap.aim.width, tap.aim.height), (960, 540));
    assert_eq!(coordinates(&tap), (378., 12., 384., 14.));
    assert_eq!(tap.published, published);
    assert_eq!(tap.expires, fixture.now.wall + POST_TIME);
    assert_eq!(fixture.reported("Target frame").value, Some(1));
    assert_eq!(
        fixture.reported("Target frame").note,
        "Waiting for WoW to confirm…"
    );
    assert!(fixture.choose("Target frame", 1).is_err());

    fixture.advance(seconds(1));
    let mut reply = hub();
    reply["hub"]["sw"]["target"] = json!("hidden");
    fixture.observe_at(reply, fixture.now.wall);
    fixture.controls.tick_at(true, fixture.now);
    assert_eq!(fixture.reported("Target frame").value, Some(0));
    assert!(fixture.reported("Target frame").note.is_empty());

    fixture.advance(seconds(19));
    fixture.choose("Target frame", 1).unwrap();
    let tap = fixture.receive();
    assert_eq!(coordinates(&tap), (372., 12., 378., 14.));
    assert_eq!(tap.expires, published + seconds(2) + FRESH_TIME);

    write!(writer, "{}", wire(4, 1, 2, fixture.now.wall, "{\"type\":")).unwrap();
    fixture.poll(&mut log);
    fixture.advance(COOLDOWN);
    assert!(fixture.choose("Player frame", 1).is_err());
}

#[test]
fn an_invalid_replacement_hub_disarms_a_previously_valid_cell() {
    let mut fixture = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("General.log");
    let mut writer = OpenOptions::new()
        .create_new(true)
        .append(true)
        .open(&path)
        .unwrap();
    let mut log = WorldLog::new(path);
    let payload = hub().to_string();
    let stamp = fixture.now.wall - seconds(1);
    write!(writer, "{}", wire(1, 1, 1, stamp, &payload)).unwrap();
    fixture.poll(&mut log);
    fixture.choose("Player frame", 1).unwrap();
    fixture.receive();
    fixture.advance(COOLDOWN);

    let invalid = payload.replace("\"cw\":6", "\"cw\":NaN");
    assert_ne!(invalid, payload);
    write!(writer, "{}", wire(2, 1, 1, stamp, &invalid)).unwrap();
    fixture.poll(&mut log);
    assert!(fixture.choose("Player frame", 1).is_err());
}

#[test]
fn addon_encoder_and_sink_publish_the_tappad_offset() {
    const LUA: &str = r#"
C_Log = {LogMessage = function(line) print(prefix .. line) end}
dofile("Safety.lua")
dofile("Sink.lua")
local w = WowCompanion
w.send(w.encode({ type = "hub", hub = {
    boot = 12, typing = false, combat = false, padding = string.rep("x", 1000),
    sw = {row = "uisw", player = "shown", target = "hidden", cols = {PLAYER_SHOW = 0, PLAYER_HIDE = 1, TARGET_SHOW = 2, TARGET_HIDE = 3}},
    pad = {v = "pad28", x = 360, y = 12, cw = 6, ch = 2, cols = 60, pw = 960, ph = 540,
           popupTop = 94.9, rows = {uisw = 0}, sizes = {uisw = 40}, off = {uisw = 13.1}}
}}))
"#;
    let mut fixture = Fixture::new();
    let published = fixture.now.wall - seconds(1);
    let program = format!("local prefix = {:?}\n{LUA}", prefix(published));
    let output = match Command::new("luajit")
        .args(["-e", &program])
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/addons/WowCompanion"))
        .output()
    {
        Ok(output) => output,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            eprintln!("Skipping addon encoder fixture: luajit was unavailable");
            return;
        }
        Err(error) => panic!("could not run addon encoder: {error}"),
    };
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("WCB1|2|2/2|"));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("General.log");
    std::fs::write(&path, output.stdout).unwrap();
    fixture.poll(&mut WorldLog::new(path));
    fixture.choose("Player frame", 0).unwrap();
    let tap = fixture.receive();
    assert_eq!(coordinates(&tap), (366., 13.1, 372., 15.1));
    assert_eq!(tap.published, published);
}

#[test]
fn only_a_fresh_lua_stamp_can_arm_input() {
    let mut fixture = Fixture::new();
    for line in [
        hub().to_string(),
        wire(1, 1, 1, fixture.now.wall - seconds(1), "{}").replace("[N][Lua]", "[N][Chat]"),
        "2/30 12:00:00.000 [N][Lua] WCB1|1|1/1|{}".into(),
    ] {
        fixture.observe_line(hub(), &line);
        assert!(fixture.choose("Player frame", 1).is_err());
    }
    fixture.observe_at(hub(), fixture.now.wall - seconds(3));
    assert!(fixture.choose("Player frame", 1).is_err());
    fixture.observe_at(hub(), fixture.now.wall + seconds(1));
    assert!(fixture.choose("Player frame", 1).is_err());
    fixture.observe(hub());
    fixture.now.steady += FRESH_TIME;
    assert!(fixture.choose("Player frame", 1).is_err());
    fixture.observe(hub());
    fixture.now.wall += FRESH_TIME;
    assert!(fixture.choose("Player frame", 1).is_err());
    assert!(fixture.taps.try_recv().is_err());
}

#[test]
fn logout_reset_and_read_failure_invalidate_previous_geometry() {
    let mut fixture = Fixture::new();
    fixture.observe(hub());
    fixture.observe(json!({"type": "bye", "boot": 12}));
    fixture.observe(json!({"type": "load", "on": false}));
    fixture.observe(hub());
    assert!(fixture.choose("Player frame", 1).is_err());
    fixture.observe(json!({"type": "hello"}));
    fixture.observe(hub());
    fixture.controls.invalidate_log();
    assert!(fixture.choose("Player frame", 1).is_err());
    fixture.observe(hub());
    fixture.controls.reset_log();
    fixture.observe_at(hub(), fixture.now.wall - seconds(3));
    assert!(fixture.choose("Player frame", 1).is_err());
    fixture.observe(hub());
    fixture.choose("Player frame", 1).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (360., 12., 366., 14.));
}

#[test]
fn malformed_switch_advertisement_and_unsafe_pad_geometry_refuse_input() {
    let mut fixture = Fixture::new();
    for (path, value) in [
        ("/hub/sw/cols/PLAYER_SHOW", json!(false)),
        ("/hub/sw/cols/PLAYER_SHOW", json!(0.0)),
        ("/hub/sw/cols/PLAYER_SHOW", json!(12)),
        ("/hub/pad/sizes/uisw", json!(0)),
        ("/hub/pad/rows", json!({"uisw": 0, "ui": 0})),
        ("/hub/pad/cw", Value::Null),
        ("/hub/pad/off", json!({"uisw": 94.8})),
        ("/hub/pad/off", Value::Null),
        ("/hub/pad/x", json!(959)),
        ("/hub/pad/v", json!("pad-next")),
        ("/hub/typing", json!(true)),
        ("/hub/combat", json!(true)),
    ] {
        fixture.observe(hub());
        let mut doc = hub();
        if let Some(target) = doc.pointer_mut(path) {
            *target = value;
        } else {
            doc["hub"]["pad"]["off"] = value;
        }
        fixture.observe(doc);
        assert!(fixture.choose("Player frame", 1).is_err(), "{path}");
    }
    assert!(fixture.taps.try_recv().is_err());
}

#[test]
fn a_busy_worker_refuses_other_taps_and_reports_the_original_result() {
    let mut fixture = Fixture::new();
    let (started, started_rx) = mpsc::channel();
    let (release, released) = mpsc::channel();
    fixture.controls = InputControls::with_transport(fixture.now.wall - seconds(2), move |tap| {
        started.send(tap).unwrap();
        released.recv_timeout(TIMEOUT).unwrap();
        Err(io::ErrorKind::TimedOut.into())
    })
    .unwrap();
    fixture.observe(layout(false));
    fixture.choose("Player frame", 1).unwrap();
    started_rx.recv_timeout(TIMEOUT).unwrap();
    fixture.advance(seconds(1));
    assert!(fixture.choose("Player frame", 0).is_err());
    assert!(!fixture.sync(true));
    release.send(()).unwrap();
    let deadline = Instant::now() + TIMEOUT;
    loop {
        fixture.controls.tick_at(true, fixture.now);
        if fixture.controls.pending.is_none() {
            assert!(
                fixture
                    .reported("Player frame")
                    .note
                    .to_lowercase()
                    .contains("timed out")
            );
            break;
        }
        assert!(Instant::now() < deadline, "worker did not reply");
        thread::yield_now();
    }
    assert!(matches!(started_rx.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn hud_sync_preserves_layout_and_only_restores_a_hide_it_posted() {
    let mut fixture = Fixture::new();
    fixture.observe(layout(true));
    assert!(fixture.sync(false));
    assert!(fixture.taps.try_recv().is_err());

    fixture.observe(layout(false));
    assert!(!fixture.sync(true));
    assert_eq!(coordinates(&fixture.receive()), (396., 14., 402., 16.));
    fixture.advance(COOLDOWN);
    assert!(!fixture.sync(false));
    assert!(fixture.taps.try_recv().is_err());

    let mut hidden = layout(true);
    hidden["hub"]["typing"] = json!(true);
    hidden["hub"]["combat"] = json!(true);
    fixture.controls.reset_log();
    fixture.observe(hidden);
    assert!(fixture.sync(true));
    assert!(fixture.choose("Player frame", 1).is_err());
    assert!(!fixture.sync(false));
    assert_eq!(coordinates(&fixture.receive()), (384., 14., 390., 16.));
    fixture.observe(layout(false));
    assert!(fixture.sync(false));
}

#[test]
fn fullscreen_companion_hides_mirrored_ui_and_restores_its_changes() {
    let mut fixture = Fixture::new();
    let mut doc = layout(false);
    // The Linux cast editor extends this row. Its original mask cells stay put.
    doc["hub"]["pad"]["sizes"]["ui"] = json!(60);
    doc["hub"]["els"] = json!([
        {"bit": 0, "id": "minimap", "hidden": false},
        {"bit": 1, "id": "hud", "hidden": false},
        {"bit": 2, "id": "tracker", "hidden": true},
        {"bit": 3, "id": "chat", "hidden": false},
        {"bit": 4, "id": "dialogs", "hidden": false}
    ]);
    fixture.observe(doc.clone());
    assert!(!fixture.sync(true));
    assert_eq!(coordinates(&fixture.receive()), (450., 14., 456., 16.));

    let mut hidden = doc.clone();
    hidden["hub"]["want"] = json!(15);
    hidden["hub"]["hs"]["ch"] = json!(true);
    for bit in [0, 1, 3] {
        hidden["hub"]["els"][bit]["hidden"] = json!(true);
    }
    fixture.advance(COOLDOWN);
    fixture.observe(hidden);
    assert!(fixture.sync(true));
    assert!(!fixture.sync(false));
    assert_eq!(coordinates(&fixture.receive()), (384., 14., 390., 16.));
    fixture.observe(doc);
    assert!(fixture.sync(false));
}

#[test]
fn companion_resyncs_minimap_and_controller_independently_of_other_bits() {
    const DIALOGS: u32 = 16;
    let mut fixture = Fixture::new();
    fixture.observe(shared_layout(DIALOGS));
    assert!(!fixture.sync_companion(false, false));
    fixture.expect_layout(DIALOGS | TRACKER_BIT | CHAT_BIT);
    fixture.advance(COOLDOWN);
    fixture.observe(shared_layout(28));
    assert!(!fixture.sync_companion(false, true));
    fixture.expect_layout(30);
    fixture.advance(COOLDOWN);
    fixture.observe(shared_layout(30));
    assert!(!fixture.sync_companion(true, true));
    fixture.expect_layout(31);
    fixture.advance(COOLDOWN);
    fixture.observe(shared_layout(31));
    assert!(!fixture.sync_companion(false, false));
    fixture.expect_layout(28);
    fixture.advance(COOLDOWN);
    fixture.observe(shared_layout(28));
    assert!(fixture.sync_companion(false, false));

    fixture.observe(shared_layout(28 | MINIMAP_BIT));
    assert!(!fixture.sync(false));
    fixture.expect_layout(17);
}

#[test]
fn combat_deferral_is_left_alone_until_armada_owns_a_hide_then_cancelled_on_close() {
    const DIALOGS: u32 = 16;
    let mut fixture = Fixture::new();
    let mut other = shared_layout(0);
    other["hub"]["want"] = json!(8);
    other["hub"]["pending"] = json!(true);
    other["hub"]["combat"] = json!(true);
    fixture.observe(other);
    assert!(!fixture.sync(true));
    assert!(fixture.sync(false));
    assert!(fixture.taps.try_recv().is_err());

    let mut fresh = shared_layout(0);
    fresh["hub"].as_object_mut().unwrap().remove("want");
    fixture.observe(fresh);
    assert!(!fixture.sync(true));
    fixture.expect_layout(15);
    fixture.advance(COOLDOWN);
    let mut deferred = shared_layout(2);
    deferred["hub"]["want"] = json!(DIALOGS | 15);
    deferred["hub"]["pending"] = json!(true);
    deferred["hub"]["combat"] = json!(true);
    fixture.controls.reset_log();
    fixture.observe(deferred.clone());
    assert!(!fixture.sync(true));
    assert!(fixture.taps.try_recv().is_err());
    assert!(!fixture.sync(false));
    fixture.expect_layout(16);
    deferred["hub"]["want"] = json!(16);
    deferred["hub"]["els"][1]["hidden"] = json!(false);
    deferred["hub"]["hs"]["ch"] = json!(false);
    fixture.observe(deferred);
    assert!(fixture.sync(false));
}

#[test]
fn split_hud_uses_the_shared_bit_and_retains_unadvertised_bits() {
    const UNADVERTISED: u32 = 16;
    let mut fixture = Fixture::new();
    let mut doc = layout(false);
    doc["hub"]["hs"] = json!({"v": "hs2", "c": "on", "x": "off", "xh": true});
    doc["hub"]["want"] = json!(UNADVERTISED | TRACKER_BIT);
    fixture.observe(doc);
    assert!(!fixture.sync(true));
    fixture.expect_layout(22);
    fixture.advance(COOLDOWN);

    let mut split = layout(true);
    split["hub"]["hs"] = json!({"v": "hs2", "bit": true, "c": "on", "x": "off", "xh": true});
    split["hub"]["want"] = json!(22);
    fixture.observe(split);
    assert!(fixture.sync(true));
    assert!(!fixture.sync(false));
    fixture.expect_layout(20);
}

#[test]
fn hud_waits_for_loading_settle_and_other_layout_changes() {
    let mut fixture = Fixture::new();
    fixture.observe(json!({"type": "load", "on": true}));
    fixture.observe(layout(false));
    assert!(!fixture.sync(true));
    fixture.observe(json!({"type": "load", "on": false}));
    fixture.observe(layout(false));
    assert!(!fixture.sync(true));
    fixture.advance(HUD_SETTLE_TIME);
    let mut changing = layout(false);
    changing["hub"]["want"] = json!(8);
    fixture.observe(changing);
    assert!(!fixture.sync(true));
    assert!(fixture.taps.try_recv().is_err());

    fixture.observe(layout(false));
    assert!(!fixture.sync(true));
    assert_eq!(coordinates(&fixture.receive()), (396., 14., 402., 16.));
}

#[test]
fn hud_retries_once_and_releases_ownership_on_a_new_boot() {
    let mut fixture = Fixture::new();
    fixture.observe(layout(false));
    assert!(!fixture.sync(true));
    fixture.receive();
    fixture.advance(HUD_REPLY_TIME);
    fixture.observe(layout(false));
    assert!(!fixture.sync(true));
    fixture.receive();
    fixture.advance(HUD_REPLY_TIME);
    let mut unrelated_change = layout(false);
    unrelated_change["hub"]["want"] = json!(20);
    fixture.observe(unrelated_change);
    assert!(!fixture.sync(true));
    assert!(fixture.controls.pending.is_none());
    assert!(fixture.taps.try_recv().is_err());

    let mut new_boot = layout(true);
    new_boot["hub"]["boot"] = json!(13);
    fixture.observe(new_boot);
    assert!(fixture.sync(false));
    assert!(fixture.taps.try_recv().is_err());
}

#[test]
fn fresh_width_report_with_an_expired_selector_never_posts_a_nudge() {
    let mut fixture = Fixture::new();
    let mut doc = layout(false);
    doc["hub"]["sw"]["prd"] = json!(true);
    doc["hub"]["prd"] =
        json!({"w": 242, "wmin": 200, "wmax": 300, "wdef": 240, "wstep": 2, "sel": "w"});
    fixture.observe(doc.clone());
    fixture.advance(Duration::from_secs(5));
    fixture.observe_at(doc, fixture.now.wall);

    let state = fixture.reported("HUD width");
    assert_eq!(state.detail, "242 px · default 240 px");
    assert!(state.enabled.is_empty());
    assert!(fixture.choose("HUD width", 1).is_err());
    assert!(fixture.taps.try_recv().is_err());
}

#[test]
fn smart_graphics_requires_the_current_boot_and_a_matching_acknowledgement() {
    let mut fixture = Fixture::new();
    let mut live = hub();
    live["hub"]["hv"] = json!("hub98");
    live["hub"]["pad"]["rows"]["pause"] = json!(10);
    live["hub"]["pad"]["sizes"]["pause"] = json!(60);
    fixture.observe(live.clone());
    let mut report = json!({
        "type": "fsg", "v": "hub98", "boot": 11, "i": 1, "on": 0, "cal": 0,
        "touch": {"v": "fs1", "row": "pause", "off": 46, "on": 47}
    });
    fixture.observe(report.clone());
    assert!(fixture.choose("Smart mode", 1).is_err());

    report["boot"] = json!(12);
    fixture.observe(report.clone());
    fixture.choose("Smart mode", 1).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (642., 32., 648., 34.));

    fixture.advance(COOLDOWN);
    report["on"] = json!(1);
    report["a"] = json!({"n": 1, "op": "mode", "col": 46, "ok": true});
    fixture.observe_at(report.clone(), fixture.now.wall);
    fixture.controls.tick_at(true, fixture.now);
    assert_eq!(
        fixture.reported("Smart mode").note,
        "Waiting for WoW to confirm…"
    );

    fixture.advance(COOLDOWN);
    report["a"]["col"] = json!(47);
    fixture.observe_at(report.clone(), fixture.now.wall);
    fixture.controls.tick_at(true, fixture.now);
    assert_eq!(fixture.reported("Smart mode").value, Some(1));
    assert!(fixture.reported("Smart mode").note.is_empty());

    live["hub"]["typing"] = json!(true);
    fixture.observe_at(live, fixture.now.wall);
    assert!(fixture.choose("Smart mode", 0).is_err());
    assert!(fixture.taps.try_recv().is_err());
}

fn spell_fixture() -> (Fixture, spellbook::Spell) {
    let mut fixture = Fixture::new();
    let mut report = hub();
    let pad = &mut report["hub"]["pad"];
    pad["rows"]["spells"] = json!(3);
    pad["sizes"]["spells"] = json!(40);
    fixture.observe(report);
    let item = json!({"id":331,"a":332,"pv":168,"t":1,"ln":1});
    let spell = spellbook::Spell::from_entry(&item, false).unwrap();
    let mut win = json!({"guard":6,"bfon":12,"bfoff":13,"mapRev":6});
    for offset in 0..13 {
        win[format!("vb{offset}")] = json!(14 + offset);
        win[format!("vo{offset}")] = json!(27 + offset);
    }
    fixture.observe(json!({"type":"spells","s":{"lines":[{"k":1}], "items":[item], "win": win}}));
    fixture.observe(json!({"type":"castbar","n":8,"pp":[39,19],"e":[],"f":[],"fl":1,"show":1}));
    (fixture, spell)
}

fn guarded_request(fixture: &mut Fixture, action: spellbook::SpellAction, ctl: Value) {
    fixture
        .controls
        .spell_action_at(action, fixture.now)
        .unwrap();
    assert_eq!(coordinates(&fixture.receive()), (396., 18., 402., 20.));
    fixture.advance(Duration::from_millis(150));
    fixture.observe_at(json!({"type":"spellsctl","ctl":ctl}), fixture.now.wall);
    fixture.controls.tick_at(true, fixture.now);
}

fn spell_save_fixture() -> (Fixture, spellbook::SpellAction) {
    use spellbook::{SaveTarget, Side, SpellAction};
    let (mut fixture, spell) = spell_fixture();
    let mut report = hub();
    let pad = &mut report["hub"]["pad"];
    pad["rows"]["spells"] = json!(3);
    pad["sizes"]["spells"] = json!(60);
    fixture.observe(report);
    fixture.observe(json!({
        "type": "spells",
        "s": {
            "items": [{"id":331,"a":332,"pv":168,"t":1}],
            "win": {"save": "s1"},
            "binding": {
                "rev": 123,
                "normal": [{"sets": [[{"locked": false}]]}]
            }
        }
    }));

    let action = SpellAction::Save {
        spell,
        revision: 123,
        target: SaveTarget::Controller {
            combat: false,
            form: 0,
            set: 1,
            pos: 1,
            side: Side::Press,
        },
    };
    (fixture, action)
}

#[test]
fn spellbook_save_surfaces_log_interruption_once_even_across_loading() {
    let (mut fixture, action) = spell_save_fixture();
    fixture
        .controls
        .spell_action_at(action, fixture.now)
        .unwrap();
    assert!(matches!(fixture.receive_request(), Request::TapSequence(_)));
    fixture.controls.invalidate_log();
    fixture.observe(json!({"type":"load", "on":true}));
    assert!(!fixture.controls.spell_request_pending());
    let Some(Err(message)) = fixture.controls.take_spell_save_result() else {
        panic!("A lost log left the Spellbook saving forever");
    };
    assert!(message.contains("confirm"));
    assert!(fixture.controls.take_spell_save_result().is_none());
    assert!(fixture.taps.try_recv().is_err());
}

#[test]
fn spellbook_save_sends_one_sequence_and_accepts_only_the_matching_receipt() {
    use spellbook::SpellAction;
    let (mut fixture, action) = spell_save_fixture();
    let background_tap = {
        let hub = fixture.controls.state.fresh_hub(fixture.now).unwrap();
        let row = TapRow::parse(&hub.data["pad"], "uisw").unwrap();
        hub.tap(row.aim(0).unwrap(), fixture.now)
    };
    fixture
        .controls
        .post(background_tap, PostOrigin::Hud, fixture.now.steady)
        .unwrap();
    fixture
        .controls
        .spell_action_at(action, fixture.now)
        .unwrap();
    fixture.receive();
    assert!(fixture.controls.spell_request_pending());
    assert!(fixture.taps.try_recv().is_err());
    fixture.advance(COOLDOWN);
    fixture.controls.tick_at(true, fixture.now);
    let Request::TapSequence(taps) = fixture.receive_request() else {
        panic!("Save must post one tap sequence");
    };
    assert_eq!(taps.len(), 24);
    let columns: Vec<_> = taps
        .iter()
        .map(|tap| {
            let (left, top, right, bottom) = coordinates(tap);
            assert_eq!((top, right - left, bottom), (18., 6., 20.));
            assert_eq!(tap.expires, taps[0].expires);
            ((left - 360.) / 6.) as u32
        })
        .collect();
    assert_eq!((columns[0], columns[23]), (57, 58));
    let mut previous = 0;
    let payload: String = columns[1..23]
        .iter()
        .map(|col| {
            let raw = col - 40;
            let digit = (raw + 16 - previous) % 17;
            previous = raw;
            char::from_digit(digit, 16).unwrap()
        })
        .collect();
    assert_eq!(&payload[..7], "000007b");
    assert_eq!(&payload[13..18], "a8000");
    let nonce = u32::from_str_radix(&payload[7..13], 16).unwrap();
    let checksum = payload.as_bytes()[..18]
        .iter()
        .fold(0, |sum, byte| (sum * 257 + u32::from(*byte)) % 65521);
    assert_eq!(&payload[18..], format!("{checksum:04x}"));

    fixture.advance(Duration::from_millis(300));
    for receipt in [
        json!({"type":"spellsaveack"}),
        json!({"type":"spellsaveack","rev":123,"ok":true}),
        json!({"type":"spellsaveack","rev":123,"nonce":nonce}),
    ] {
        fixture.observe_at(receipt, fixture.now.wall);
        assert!(fixture.controls.spell_request_pending());
        assert!(fixture.controls.take_spell_save_result().is_none());
    }
    fixture.observe_at(
        json!({"type":"spellsaveack", "rev":123, "nonce":nonce + 1, "ok":true}),
        fixture.now.wall,
    );
    assert!(fixture.controls.take_spell_save_result().is_none());
    assert!(fixture.controls.spell_request_pending());
    fixture.controls.tick_at(true, fixture.now);
    assert!(fixture.taps.try_recv().is_err());

    fixture.observe_at(
        json!({"type":"spellsaveack", "rev":123, "nonce":nonce, "ok":true}),
        fixture.now.wall,
    );
    assert_eq!(fixture.controls.take_spell_save_result(), Some(Ok(())));
    assert!(fixture.controls.take_spell_save_result().is_none());
    assert!(fixture.controls.spell_status().is_empty());
    assert!(!fixture.controls.spell_request_pending());

    let SpellAction::Save { spell, target, .. } = action else {
        unreachable!();
    };
    fixture
        .controls
        .spell_action_at(
            SpellAction::Save {
                spell,
                revision: 122,
                target,
            },
            fixture.now,
        )
        .unwrap();
    assert!(matches!(
        fixture.controls.take_spell_save_result(),
        Some(Err(_))
    ));
    assert!(fixture.taps.try_recv().is_err());
}

#[test]
fn spellbook_routes_advertised_cells_and_all_eight_bar_slots() {
    use spellbook::{Destination::*, SpellAction::*};
    let bind = json!({"pg":"book","on":true,"via":"touch","sel":331,"bind":331,"mode":"bind","note":"armada-ready","guard":7,"mapRev":6});
    for (dest, expected) in [
        (Controller { combat: false }, 13),
        (Controller { combat: true }, 12),
        (Bar { combat: false }, 36),
        (Bar { combat: true }, 37),
    ] {
        let (mut f, spell) = spell_fixture();
        guarded_request(&mut f, Tab(spell, dest), bind.clone());
        let x = 360. + 6. * expected as f64;
        assert_eq!(coordinates(&f.receive()), (x, 18., x + 6., 20.));
    }
    for slot in 1..=8 {
        let (mut f, spell) = spell_fixture();
        let combat = slot % 2 == 0;
        let mut ctl = bind.clone();
        ctl["bcb"] = json!(1);
        if combat {
            ctl["bcf"] = json!(1);
        }
        guarded_request(
            &mut f,
            Slot(spell, combat, spellbook::BarSlot::new(slot).unwrap()),
            ctl,
        );
        let x = 360. + 6. * f64::from(27 + slot);
        assert_eq!(coordinates(&f.receive()), (x, 18., x + 6., 20.));
    }
}

#[test]
fn spellbook_wing_gestures_use_distinct_cells_and_only_confirm_the_reviewed_revision() {
    use spellbook::{BindingOp::*, Side::*, SpellAction::Binding};
    let choosing = json!({"pg":"book","on":true,"via":"touch","sel":331,"bind":331,
        "mode":"bind","note":"armada-ready","guard":7,"mapRev":6,
        "wings":{"rev":5,"forms":[{"id":987}],
                 "sets":[[],[{"locked":true},{"locked":false},{"press":{"id":332},"canHold":true}]]}});
    let mut review = choosing.clone();
    review["wings"]["review"] = json!({"set":2,"pos":3});
    review["wings"]["rev"] = json!(6);
    let pick = Pick {
        set: 2,
        pos: 3,
        side: Press,
    };
    for (ctl, rev, op, expected) in [
        (&choosing, 5, pick, Some([1, 4])),
        (
            &choosing,
            5,
            Pick {
                set: 2,
                pos: 3,
                side: Alternate,
            },
            Some([5, 8]),
        ),
        (&choosing, 5, Form(1), Some([9, 11])),
        (&choosing, 5, Replace, None),
        (
            &choosing,
            5,
            Pick {
                set: 2,
                pos: 1,
                side: Press,
            },
            None,
        ),
        (
            &choosing,
            5,
            Pick {
                set: 2,
                pos: 2,
                side: Alternate,
            },
            None,
        ),
        (&review, 6, Back, Some([8, 9])),
        (&review, 6, Replace, Some([8, 10])),
        (&review, 6, pick, None),
        (&review, 5, Replace, None),
    ] {
        let (mut f, spell) = spell_fixture();
        let action = Binding {
            spell,
            revision: rev,
            op,
        };
        guarded_request(&mut f, action, ctl.clone());
        if let Some(groups) = expected {
            assert!(f.controls.spell_action_at(action, f.now).is_err());
            for g in groups {
                let x = 360. + 6. * f64::from(14 + g);
                assert_eq!(coordinates(&f.receive()), (x, 18., x + 6., 20.), "{op:?}");
            }
        } else {
            assert!(f.controls.spell_status().contains("changed"), "{op:?}");
        }
        assert!(f.taps.try_recv().is_err(), "{op:?}");
    }
}

#[test]
fn spellbook_clears_the_request_only_after_its_acknowledgement() {
    let (mut f, spell) = spell_fixture();
    guarded_request(
        &mut f,
        spellbook::SpellAction::Tab(spell, spellbook::Destination::Controller { combat: true }),
        json!({"pg":"book","on":true,"via":"touch","sel":331,"bind":331,"mode":"bind","note":"armada-ready","guard":5,"mapRev":6}),
    );
    f.receive();
    f.observe_at(
        json!({"type":"spellsctl","ctl":{"note":"bind-select","armadaAck":4}}),
        f.now.wall,
    );
    f.controls.tick_at(true, f.now);
    assert!(f.controls.spell_status().contains("Waiting"));
    f.observe_at(
        json!({"type":"spellsctl","ctl":{"note":"armada-refused","armadaAck":5}}),
        f.now.wall,
    );
    f.observe_at(
        json!({"type":"spellsctl","ctl":{"note":"move"}}),
        f.now.wall,
    );
    f.controls.tick_at(true, f.now);
    assert!(f.controls.spell_status().contains("changed"));
}

#[test]
fn spellbook_release_uses_the_capture_even_after_the_cursor_moves() {
    let (mut f, _) = spell_fixture();
    guarded_request(
        &mut f,
        spellbook::SpellAction::Close(5),
        json!({"pg":"book","on":true,"via":"touch","mode":"book","sel":17,
               "note":"armada-ready","guard":6,"mapRev":6,"armadaCapture":5}),
    );
    assert_eq!(coordinates(&f.receive()), (522., 18., 528., 20.));
}

#[test]
fn spellbook_rejects_changed_dialog_maps_and_disabled_bars() {
    for (field, value) in [
        ("bind", json!(332)),
        ("sel", json!(332)),
        ("croom", json!(true)),
        ("ctrl", json!(true)),
        ("pg", json!("talents")),
        ("via", json!("bags")),
        ("bitem", json!({"id":331})),
        ("mapRev", json!(7)),
        ("bcb", Value::Null),
        ("bcf", json!(1)),
        ("cboff", json!(true)),
        ("mode", json!("confirm")),
    ] {
        let (mut f, spell) = spell_fixture();
        let mut ctl = json!({"pg":"book","via":"touch","on":true,"bind":331,"sel":331,"mode":"bind","bcb":1,"guard":2,"note":"armada-ready","mapRev":6});
        ctl[field] = value;
        guarded_request(
            &mut f,
            spellbook::SpellAction::Slot(spell, false, spellbook::BarSlot::new(1).unwrap()),
            ctl,
        );
        assert!(f.taps.try_recv().is_err(), "{field}");
        assert!(!f.controls.spell_status().is_empty(), "{field}");
    }
    for item in [
        json!({"id":1,"pv":0,"t":2}),
        json!({"id":1,"pv":0,"t":1,"pas":true}),
        json!({"id":1,"pv":169,"t":1}),
        json!({"id":1,"pc":4,"t":1}),
    ] {
        assert!(spellbook::Spell::from_entry(&item, false).is_none());
    }
}

#[test]
fn spellbook_ignores_old_receipts_and_requires_current_unique_rows() {
    let (mut f, spell) = spell_fixture();
    let ctl = json!({"type":"spellsctl","ctl":{"pg":"book","on":false,"mode":"book","note":"armada-ready","mapRev":6,"guard":1}});
    f.observe(ctl);
    let action = spellbook::SpellAction::Tab(spell, spellbook::Destination::Bar { combat: false });
    f.controls.spell_action_at(action, f.now).unwrap();
    f.receive();
    f.controls.tick_at(true, f.now);
    assert!(f.taps.try_recv().is_err());
    f.advance(seconds(2));
    f.controls.tick_at(true, f.now);
    assert!(f.controls.spell_status().contains("did not confirm"));
    let mut bad = hub();
    bad["hub"]["pad"]["rows"] = json!({"spells":3,"other":3});
    bad["hub"]["pad"]["sizes"]["spells"] = json!(40);
    f.observe(bad);
    assert!(f.controls.spell_action_at(action, f.now).is_err());
    f.controls.reset_log();
    f.observe(hub());
    assert!(f.controls.spell_action_at(action, f.now).is_err());
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn pause_quit_posts_only_the_verified_exit_cell_and_requires_its_receipt() {
    let mut fixture = Fixture::new();
    let mut report = hub();
    report["hub"]["pad"]["rows"]["gamemenu"] = json!(11);
    report["hub"]["pad"]["sizes"]["gamemenu"] = json!(40);
    fixture.observe(report.clone());
    assert!(fixture.controls.request_quit_at(fixture.now).is_err());

    report["hub"]["gm"] = json!({"quit": 1});
    report["hub"]["combat"] = json!(true);
    fixture.observe(report.clone());
    assert!(fixture.controls.request_quit_at(fixture.now).is_err());
    assert!(fixture.taps.try_recv().is_err());

    report["hub"]["combat"] = json!(false);
    fixture.observe(report);
    fixture.controls.request_quit_at(fixture.now).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (366., 34., 372., 36.));
    assert!(!fixture.controls.quit_acknowledged());

    let ack = json!({"type": "gmack", "v": "gm3", "col": 1, "cmd": "gm_quit", "ok": true});
    fixture.observe(ack.clone());
    assert!(
        !fixture.controls.quit_acknowledged(),
        "an old receipt cannot confirm the close"
    );
    fixture.observe_at(
        json!({"type": "gmack", "v": "gm3", "col": 0, "cmd": "gm_logout", "ok": true}),
        fixture.now.wall,
    );
    assert!(
        !fixture.controls.quit_acknowledged(),
        "Logout cannot confirm Exit Game"
    );
    fixture.observe_at(ack, fixture.now.wall);
    assert!(fixture.controls.quit_acknowledged());

    fixture.advance(seconds(2));
    fixture.observe_at(json!({"type": "gamemenu", "v": "gm3", "why": "count", "was": "quit", "ended": "cancelled"}), fixture.now.wall);
    assert!(fixture.controls.quit_error().is_some());
    assert!(!fixture.controls.quit_acknowledged());
    assert!(
        fixture.taps.try_recv().is_err(),
        "cancel should not retry /quit"
    );
}

#[test]
fn character_preview_only_posts_to_the_current_advertised_cell() {
    let mut fixture = Fixture::new();
    let mut report = hub();
    let pad = &mut report["hub"]["pad"];
    pad["popupTop"] = json!(120);
    pad["rows"]["auracancel"] = json!(43);
    pad["sizes"]["auracancel"] = json!(40);
    fixture.observe(report.clone());
    assert!(fixture.controls.capture_portrait_at(fixture.now).is_err());
    assert!(fixture.taps.try_recv().is_err());

    let character = json!({"type": "character", "c": {"grid": {"portrait": 7}}});
    fixture.observe(character);
    fixture.controls.capture_portrait_at(fixture.now).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (402., 98., 408., 100.));

    report["hub"]["combat"] = json!(true);
    fixture.observe(report);
    assert!(fixture.controls.capture_portrait_at(fixture.now).is_err());
    assert!(fixture.taps.try_recv().is_err());
}

fn bag_test_hub() -> Value {
    let mut doc = hub();
    let pad = &mut doc["hub"]["pad"];
    for (index, row) in ["bag0", "bag2", "bmvq", "bagsort", "bmv", "binv"]
        .into_iter()
        .enumerate()
    {
        pad["rows"][row] = json!(index + 1);
        pad["sizes"][row] = json!(40);
    }
    doc
}

fn bag_test_items() -> Value {
    json!({
        "bags": [{"bag": 2, "slots": 16}],
        "items": [{"bag": 2, "slot": 4, "id": 101, "name": "Healing Potion", "count": 3, "quality": 1, "use": true}]
    })
}

fn bag_ctl(seq: u32, mode: &str) -> Value {
    json!({
        "on": true, "sid": 5, "seq": seq, "mode": mode, "armada": true, "utilityCol": 16,
        "cur": {"bag": 2, "slot": 4}, "cursorItem": 101
    })
}

impl InputControls {
    pub(crate) fn bag_test_session() -> (Self, Value) {
        let now = SystemTime::now();
        let mut controls = Self::with_transport(now - seconds(2), |_| Ok(())).unwrap();
        let line = wire(1, 1, 1, now - seconds(1), "{}");
        let ctl = bag_ctl(1, "grid");
        for doc in [bag_test_hub(), json!({"type":"bagsctl","ctl":ctl})] {
            controls.observe(doc.as_object().unwrap(), line.as_bytes());
        }
        (controls, json!({"bags":bag_test_items(), "bagsctl":ctl}))
    }
}

#[test]
fn bag_inspect_accept_uses_the_displayed_action_and_rejects_replacements() {
    use crate::companion::icons::LiveIcons;
    use crate::platform::PadButton::Accept;
    use crate::rooms::{Message, RoomState};
    use crate::world::World;
    let (transport, fields) = InputControls::bag_test_session();
    let mut world = World::default();
    world.live_bags = true;
    world.fields = fields;
    let mut rooms = RoomState::new(
        std::rc::Rc::new(LiveIcons::new(false)),
        Default::default(),
        Default::default(),
    );
    let controls = Some(&transport);
    let inspect = rooms
        .bag_press(PadPress::Navigate(Accept), &world, controls)
        .unwrap();
    let _ = rooms.update(inspect, &world, None);
    let accept = |world: &World| match rooms.bag_press(PadPress::Navigate(Accept), world, controls)
    {
        Some(Message::BagCommand(intent)) => Some(intent),
        None => None,
        other => panic!("unexpected item action: {other:?}"),
    };
    assert_eq!(rooms.bag_commands(&world, controls).a, Some("Use"));
    let use_item = accept(&world).unwrap();
    assert!(transport.can_bag_action(use_item, &world.fields["bags"]));
    world.fields["bags"]["ctx"] = json!("merchant");
    assert_eq!(rooms.bag_commands(&world, controls).a, Some("Sell"));
    assert!(!transport.can_bag_action(use_item, &world.fields["bags"]));
    assert!(accept(&world).is_some());
    world.fields["bags"]["items"][0]["noValue"] = json!(true);
    assert!(accept(&world).is_none());
    world.fields["bags"]["ctx"] = Value::Null;
    world.fields["bags"]["items"][0]["id"] = json!(999);
    assert!(accept(&world).is_none());
    assert!(rooms.bag_commands(&world, controls).a.is_none());
}

#[test]
fn bag_options_wait_for_the_grid_and_sync_only_the_original_item() {
    use crate::companion::icons::LiveIcons;
    use crate::platform::PadButton::{Accept, Down, Right};
    use crate::rooms::{Message, RoomState};
    use crate::world::World;

    let mut fixture = Fixture::starting(SystemTime::now() - seconds(2));
    fixture.observe(bag_test_hub());
    let mut world = World::default();
    world.live_bags = true;
    world.fields = json!({"bags":bag_test_items()});
    let mut rooms = RoomState::new(
        std::rc::Rc::new(LiveIcons::new(false)),
        Default::default(),
        Default::default(),
    );
    for press in [PadPress::FaceLeft, PadPress::Navigate(Down)] {
        let event = rooms
            .bag_press(press, &world, Some(&fixture.controls))
            .unwrap();
        let _ = rooms.update(event, &world, Some(&mut fixture.controls));
    }
    assert!(rooms.bag_slot_sync(&world, &fixture.controls).is_none());
    let mut ctl = bag_ctl(1, "grid");
    ctl["cur"]["slot"] = json!(3);
    ctl["cursorItem"] = Value::Null;
    fixture.observe(json!({"type":"bagsctl","ctl":ctl}));
    world.fields["bagsctl"] = ctl;
    assert!(
        rooms
            .bag_press(PadPress::Navigate(Accept), &world, Some(&fixture.controls))
            .is_none()
    );
    let Some(Message::BagCommand(sync)) = rooms.bag_slot_sync(&world, &fixture.controls) else {
        panic!("the reported grid should let Options select the inspected stack");
    };
    let taps = fixture
        .controls
        .bag_taps(sync, &world.fields["bags"], fixture.now)
        .unwrap();
    assert_eq!(
        taps.iter().map(coordinates).collect::<Vec<_>>(),
        [(378., 20., 384., 22.), (378., 22., 384., 24.)]
    );
    world.fields["bags"]["items"][0]["id"] = json!(102);
    assert!(rooms.bag_slot_sync(&world, &fixture.controls).is_none());
    world.fields["bags"] = bag_test_items();
    let ctl = bag_ctl(2, "grid");
    fixture.observe(json!({"type":"bagsctl","ctl":ctl}));
    world.fields["bagsctl"] = ctl;
    assert!(rooms.bag_slot_sync(&world, &fixture.controls).is_none());
    assert_eq!(
        rooms.bag_commands(&world, Some(&fixture.controls)).a,
        Some("Move")
    );
    let next = rooms
        .bag_press(PadPress::Navigate(Right), &world, Some(&fixture.controls))
        .unwrap();
    let _ = rooms.update(next, &world, Some(&mut fixture.controls));
    assert_eq!(
        rooms.bag_commands(&world, Some(&fixture.controls)).a,
        Some("More")
    );
}

#[test]
fn bag_secure_action_targets_the_current_slot_and_checks_the_publish_state() {
    use bags::{Action, Intent, Item, RightClick, Slot};

    let mut fixture = Fixture::new();
    fixture.observe(bag_test_hub());
    let bags = bag_test_items();
    let item = Item::parse(&bags["items"][0]).unwrap();
    let ctl = bag_ctl(1, "grid");
    fixture.observe(json!({"type": "full", "bags": {"ctl": ctl}}));
    let intent = Intent::new(&ctl, Action::Use(item, RightClick::Use));
    let taps = fixture
        .controls
        .bag_taps(intent, &bags, fixture.now)
        .unwrap();
    assert_eq!(taps.len(), 1);
    assert_eq!(coordinates(&taps[0]), (378., 16., 384., 18.));

    let mut kit = bags.clone();
    kit["items"][0]["kit"] = json!(true);
    let taps = fixture
        .controls
        .bag_taps(intent, &kit, fixture.now)
        .unwrap();
    assert_eq!(taps.len(), 1);
    assert_eq!(coordinates(&taps[0]), (492., 18., 498., 20.));

    let select = Intent::new(&ctl, Action::Select(Slot { bag: 2, slot: 5 }));
    let taps = fixture
        .controls
        .bag_taps(select, &bags, fixture.now)
        .unwrap();
    assert_eq!(
        taps.iter().map(coordinates).collect::<Vec<_>>(),
        [(378., 20., 384., 22.), (384., 22., 390., 24.)],
        "cursor selection uses only the cursor name and slot"
    );

    let mut swapped = bags.clone();
    swapped["items"][0]["id"] = json!(102);
    assert!(
        fixture
            .controls
            .bag_taps(intent, &swapped, fixture.now)
            .is_err()
    );

    let mut merchant = bags.clone();
    merchant["ctx"] = json!("merchant");
    assert!(
        fixture
            .controls
            .bag_taps(intent, &merchant, fixture.now)
            .is_err()
    );
    let sell = Intent::new(&ctl, Action::Use(item, RightClick::Sell));
    assert_eq!(
        fixture
            .controls
            .bag_taps(sell, &merchant, fixture.now)
            .unwrap()
            .len(),
        1
    );

    fixture.observe(json!({"type": "bagsctl", "ctl": bag_ctl(2, "menu")}));
    assert!(
        fixture
            .controls
            .bag_taps(intent, &bags, fixture.now)
            .is_err()
    );
}

#[test]
fn bag_bind_can_be_chosen_while_split_is_highlighted() {
    use bags::{Action, Intent, Menu};

    let mut fixture = Fixture::new();
    fixture.observe(bag_test_hub());
    let bags = bag_test_items();
    let mut ctl = bag_ctl(1, "menu");
    ctl["menu"] = json!("split");
    ctl["menus"] = json!(["split", "bind", "compare", "destroy"]);
    ctl["usable"] = json!([true, true, false, true]);
    fixture.observe(json!({"type": "bagsctl", "ctl": ctl}));
    let taps = fixture
        .controls
        .bag_taps(
            Intent::new(&ctl, Action::Menu(Menu::Bind)),
            &bags,
            fixture.now,
        )
        .unwrap();
    assert_eq!(taps.len(), 1);
    assert_eq!(coordinates(&taps[0]), (402., 20., 408., 22.));
}

#[test]
fn bag_destroy_requires_the_named_live_confirmation_and_a_safe_item() {
    use bags::{Action, Intent, Item, Mode};

    let mut fixture = Fixture::new();
    fixture.observe(bag_test_hub());
    let bags = bag_test_items();
    let item = Item::parse(&bags["items"][0]).unwrap();
    let mut ctl = bag_ctl(1, "destroy");
    ctl["dest"] = json!({"bag": 2, "slot": 4});
    ctl["itemId"] = json!(101);
    ctl["itemCount"] = json!(3);
    ctl["confirmCol"] = json!(8);
    let intent = Intent::new(&ctl, Action::ConfirmDestroy(item));
    fixture.observe(json!({"type": "bagsctl", "ctl": ctl}));
    let taps = fixture
        .controls
        .bag_taps(intent, &bags, fixture.now)
        .unwrap();
    assert_eq!(taps.len(), 1);
    assert_eq!(coordinates(&taps[0]), (408., 20., 414., 22.));

    let generic = Intent::new(&ctl, Action::Accept(Mode::Destroy));
    assert!(
        fixture
            .controls
            .bag_taps(generic, &bags, fixture.now)
            .is_err()
    );
    let mut changed = bags.clone();
    changed["items"][0]["count"] = json!(2);
    assert!(
        fixture
            .controls
            .bag_taps(intent, &changed, fixture.now)
            .is_err()
    );
    changed = bags.clone();
    changed["items"][0]["quality"] = json!(3);
    assert!(
        fixture
            .controls
            .bag_taps(intent, &changed, fixture.now)
            .is_err()
    );

    let mut combat = bag_test_hub();
    combat["hub"]["combat"] = json!(true);
    fixture.observe(combat);
    assert!(
        fixture
            .controls
            .bag_taps(intent, &bags, fixture.now)
            .is_err()
    );
    fixture.observe(bag_test_hub());

    ctl["seq"] = json!(2);
    ctl["rare"] = json!(true);
    fixture.observe(json!({"type": "bagsctl", "ctl": ctl}));
    assert!(
        fixture
            .controls
            .bag_taps(
                Intent::new(&ctl, Action::ConfirmDestroy(item)),
                &bags,
                fixture.now
            )
            .is_err()
    );
    assert!(
        fixture
            .controls
            .bag_taps(
                Intent::new(&ctl, Action::Back(Mode::Destroy)),
                &bags,
                fixture.now
            )
            .is_ok()
    );
}

#[test]
fn bag_controller_uses_are_fresh_single_dispatches_scoped_to_the_room_and_item() {
    let mut fixture = Fixture::new();
    fixture.observe(bag_test_hub());
    let bags = bag_test_items();
    let report = |seq, id| {
        let mut ctl = bag_ctl(seq, "grid");
        ctl["use"] = json!({"seq": seq, "bag": 2, "slot": 4, "id": id});
        json!({"type": "bagsctl", "ctl": ctl})
    };
    fixture.observe_at(report(1, 101), fixture.now.wall);
    fixture.controls.advance_bags_at(fixture.now, &bags, true);
    assert!(
        fixture.taps.try_recv().is_err(),
        "first report is the replay baseline"
    );

    fixture.advance(Duration::from_millis(10));
    fixture.observe_at(report(2, 101), fixture.now.wall);
    fixture.controls.advance_bags_at(fixture.now, &bags, true);
    assert_eq!(coordinates(&fixture.receive()), (378., 16., 384., 18.));
    fixture.advance(seconds(1));
    fixture.controls.collect_reply();
    fixture.observe_at(report(2, 101), fixture.now.wall);
    fixture.controls.advance_bags_at(fixture.now, &bags, true);
    assert!(
        fixture.taps.try_recv().is_err(),
        "a repeated request cannot click twice"
    );

    fixture.observe_at(report(3, 999), fixture.now.wall);
    fixture.controls.advance_bags_at(fixture.now, &bags, true);
    assert!(
        fixture
            .controls
            .state
            .next
            .is_none_or(|next| next <= fixture.now.steady)
    );

    fixture.observe_at(report(4, 101), fixture.now.wall);
    fixture.controls.advance_bags_at(fixture.now, &bags, false);
    fixture.controls.advance_bags_at(fixture.now, &bags, true);
    assert!(
        fixture
            .controls
            .state
            .next
            .is_none_or(|next| next <= fixture.now.steady)
    );

    fixture.observe_at(report(5, 101), fixture.now.wall);
    fixture.advance(seconds(1));
    fixture.controls.advance_bags_at(fixture.now, &bags, true);
    assert!(
        fixture.taps.try_recv().is_err(),
        "expired requests never reach the secure cell"
    );
}

fn aura_fixture() -> (Fixture, Value, Value) {
    let mut f = Fixture::new();
    let mut live = hub();
    let pad = &mut live["hub"]["pad"];
    pad["popupTop"] = json!(120);
    pad["rows"]["aurapick"] = json!(42);
    pad["sizes"]["aurapick"] = json!(40);
    pad["rows"]["auracancel"] = json!(43);
    pad["sizes"]["auracancel"] = json!(40);
    let report = json!({"type":"auras","v":"a10","now":10,"pad":pad,
        "b":[{"id":71,"n":"Spirit","slot":13,"me":true,"exp":50},
             {"id":72,"n":"Gift","slot":14,"me":false}],
        "d":[{"id":73,"slot":15,"me":true,"n":"Rot"}],
        "e":[{"slot":16,"i":99}]});
    f.observe(live.clone());
    f.observe(report.clone());
    (f, live, report)
}

fn aura_ack() -> Value {
    json!({"type":"auraack","op":"pick","id":71,"n":"Spirit","ok":true,"secs":5})
}

#[test]
fn aura_removal_waits_for_the_matching_pick_then_posts_cancel_once() {
    let (mut f, _, report) = aura_fixture();
    let auras = crate::world::Auras::parse(report.as_object().unwrap());
    f.controls.remove_buff_at(&auras, 71, f.now);
    assert_eq!(coordinates(&f.receive()), (438., 96., 444., 98.));
    f.controls.remove_buff_at(&auras, 71, f.now);
    f.observe(aura_ack()); // published before the tap
    f.advance(seconds(1));
    f.controls.advance_aura_at(Some(&auras), f.now);
    assert!(f.taps.try_recv().is_err());
    f.observe_at(aura_ack(), f.now.wall);
    f.controls.advance_aura_at(Some(&auras), f.now);
    assert_eq!(coordinates(&f.receive()), (360., 98., 366., 100.));
    f.advance(seconds(1));
    f.observe_at(aura_ack(), f.now.wall);
    f.controls.advance_aura_at(Some(&auras), f.now);
    assert!(f.taps.try_recv().is_err());
    f.observe_at(
        json!({"type":"auraack","op":"cancel","id":71,"n":"Spirit","ok":false,"why":"still there"}),
        f.now.wall,
    );
    assert_eq!(f.controls.aura_status(), "still there");
}

#[test]
fn aura_rejects_foreign_missing_or_unsafe_cells_and_expired_buffs() {
    let (mut f, live, report) = aura_fixture();
    let auras = crate::world::Auras::parse(report.as_object().unwrap());
    for id in [72, 73, 16, 99] {
        f.controls.remove_buff_at(&auras, id, f.now);
    }
    for key in ["slot", "me", "n"] {
        let mut invalid = report.clone();
        invalid["b"][0][key] = Value::Null;
        f.observe(invalid.clone());
        let auras = crate::world::Auras::parse(invalid.as_object().unwrap());
        f.controls.remove_buff_at(&auras, 71, f.now);
    }
    for (path, value) in [
        ("/b/0/slot", json!(1)),
        ("/b/0/slot", json!(14)),
        ("/b/0/exp", json!(11)),
        ("/pad/rows/auracancel", Value::Null),
        ("/pad/x", json!(361)),
    ] {
        let mut invalid = report.clone();
        *invalid.pointer_mut(path).unwrap() = value;
        f.observe(invalid.clone());
        let auras = crate::world::Auras::parse(invalid.as_object().unwrap());
        f.controls.remove_buff_at(&auras, 71, f.now);
    }
    f.observe(report);
    f.advance(FRESH_TIME);
    f.observe(live);
    f.controls.remove_buff_at(&auras, 71, f.now);
    assert!(f.controls.pending.is_none());
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn aura_interruption_or_wrong_ack_never_sends_cancel() {
    for case in [
        "wrong id",
        "another pick",
        "wrong name",
        "refused",
        "late",
        "combat",
        "lock",
        "gone",
        "moved",
        "reboot",
        "gap",
        "back",
    ] {
        let (mut f, mut live, mut report) = aura_fixture();
        let auras = crate::world::Auras::parse(report.as_object().unwrap());
        f.controls.remove_buff_at(&auras, 71, f.now);
        f.receive();
        f.advance(seconds(1));
        let mut ack = aura_ack();
        match case {
            "wrong id" => ack["id"] = json!(72),
            "another pick" => {
                f.observe_at(aura_ack(), f.now.wall);
                ack["id"] = json!(72);
            }
            "wrong name" => ack["n"] = json!("Gift"),
            "refused" => ack["ok"] = json!(false),
            "late" => f.advance(seconds(5)),
            "combat" => live["hub"]["combat"] = json!(true),
            "lock" => report["lock"] = json!(true),
            "gone" => report["b"] = json!([]),
            "moved" => live["hub"]["pad"]["x"] = json!(362),
            "reboot" => live["hub"]["boot"] = json!(13),
            "gap" => f.controls.invalidate_log(),
            "back" => f.controls.leave_auras(),
            _ => unreachable!(),
        }
        f.observe_at(ack, f.now.wall);
        f.observe_at(live, f.now.wall);
        f.observe_at(report.clone(), f.now.wall);
        let auras = crate::world::Auras::parse(report.as_object().unwrap());
        f.controls.advance_aura_at(Some(&auras), f.now);
        assert!(f.controls.pending.is_none(), "{case}");
        assert!(f.taps.try_recv().is_err(), "{case}");
    }
}

fn controller_fixture() -> Fixture {
    let mut f = Fixture::new();
    let mut report = armada_pad_hub();
    let pad = &mut report["hub"]["pad"];
    pad["rows"]["spells"] = json!(3);
    pad["sizes"]["spells"] = json!(40);
    f.observe(report);
    let mut win = json!({"armada":"c1", "croom":9, "guard":6, "mapRev":6, "vo0":27});
    for g in 0..13 {
        win[format!("vb{g}")] = json!(14 + g);
    }
    f.observe(json!({"type":"spells","s":{"win":win}}));
    f.observe(armada_pad_event(12, 1, "acquired", None));
    f.observe(armada_pad_event(12, 2, "press", Some("PADDRIGHT")));
    f.controls.enter_controller_at(f.now);
    assert_eq!(coordinates(&f.receive()), (414., 18., 420., 20.));
    assert!(f.controls.take_armada_pad().is_none());
    assert!(f.controls.controller_capture().is_none());
    f.advance(COOLDOWN);
    f
}

fn controller_report() -> Value {
    json!({"pg":"book","ctrl":true,"croom":true,"mode":"book","on":true,"via":"touch",
        "note":"croom","armadaCapture":8,"armadaRev":9,"mapRev":6})
}

#[test]
fn controller_takes_first_tap_and_only_edits_the_confirmed_cursor() {
    use spellbook::{Edit, SpellAction};
    for (field, value) in [
        ("armadaRev", 10),
        ("armadaCapture", 11),
        ("mapRev", 7),
        ("armadaRev", 9),
    ] {
        let mut f = controller_fixture();
        let mut ctl = controller_report();
        f.observe_at(json!({"type":"spellsctl","ctl":ctl}), f.now.wall);
        assert_eq!(f.controls.controller_capture(), Some(8));
        ctl[field] = json!(value);
        ctl["note"] = json!("armada-ready");
        ctl["guard"] = json!(14);
        guarded_request(
            &mut f,
            SpellAction::EditButton {
                capture: 8,
                revision: 9,
                edit: Edit::Timing(13),
            },
            ctl,
        );
        if value != 9 {
            assert!(!f.controls.spell_request_pending());
            assert!(f.taps.try_recv().is_err());
            continue;
        }
        assert_eq!(coordinates(&f.receive()), (480., 18., 486., 20.));
        assert_eq!(coordinates(&f.receive()), (486., 18., 492., 20.));
        assert!(f.controls.spell_request_pending());
        let mut receipt = controller_report();
        receipt["armadaAck"] = json!(14);
        f.observe_at(json!({"type":"spellsctl","ctl":receipt}), f.now.wall);
        f.controls.tick_at(true, f.now);
        assert!(!f.controls.spell_request_pending());
        assert!(f.controls.spell_status().is_empty());
        f.observe_at(
            json!({"type":"spellsctl","ctl":{"on":false,"note":"left-B"}}),
            f.now.wall,
        );
        assert!(f.controls.controller_released());
    }
}

#[test]
fn controller_close_before_capture_still_releases_only_its_own_hold() {
    let mut f = controller_fixture();
    f.controls.leave_spellbook_at(f.now.wall);
    f.controls.enter_spellbook();
    let mut ctl = controller_report();
    f.observe_at(json!({"type":"spellsctl","ctl":ctl}), f.now.wall);
    f.controls.tick_at(true, f.now);
    assert_eq!(coordinates(&f.receive()), (396., 18., 402., 20.));
    ctl["note"] = json!("armada-ready");
    ctl["guard"] = json!(15);
    f.observe_at(json!({"type":"spellsctl","ctl":ctl}), f.now.wall);
    f.controls.tick_at(true, f.now);
    assert_eq!(coordinates(&f.receive()), (522., 18., 528., 20.));
}

#[test]
fn closing_controller_cannot_close_a_replacement_book_or_controller() {
    for replacement in [
        json!({"pg":"book","via":"touch","on":true,"armadaCapture":9}),
        {
            let mut other = controller_report();
            other["armadaCapture"] = json!(9);
            other
        },
    ] {
        let mut f = controller_fixture();
        f.observe_at(
            json!({"type":"spellsctl","ctl":controller_report()}),
            f.now.wall,
        );
        assert_eq!(f.controls.controller_capture(), Some(8));
        f.controls.leave_spellbook_at(f.now.wall);
        f.observe_at(json!({"type":"spellsctl","ctl":replacement}), f.now.wall);
        f.controls.advance_spell(f.now);
        assert!(!f.controls.spell_request_pending());
        assert!(f.taps.try_recv().is_err());
    }
}

#[test]
fn bag_trash_uses_the_reported_mode_and_never_treats_selection_as_confirmation() {
    use bags::{Action, Intent, Item, Mode, RightClick};
    let mut fixture = Fixture::new();
    fixture.observe(bag_test_hub());
    let bags = bag_test_items();
    let item = Item::parse(&bags["items"][0]).unwrap();
    let mut ctl = bag_ctl(1, "grid");
    let taps = |fixture: &Fixture, ctl: &Value, action| {
        fixture
            .controls
            .bag_taps(Intent::new(ctl, action), &bags, fixture.now)
            .map(|taps| taps.iter().map(coordinates).collect::<Vec<_>>())
    };
    fixture.observe(json!({"type":"bagsctl", "ctl":ctl}));
    assert!(taps(&fixture, &ctl, Action::EnterTrash).is_err());
    ctl["trash"] = json!(false);
    fixture.observe(json!({"type":"bagsctl", "ctl":ctl}));
    assert_eq!(
        taps(&fixture, &ctl, Action::EnterTrash).unwrap(),
        [(522., 18., 528., 20.), (426., 18., 432., 20.)]
    );
    assert!(taps(&fixture, &ctl, Action::RequestDestroy(item)).is_err());
    ctl["trash"] = json!(true);
    ctl["seq"] = json!(2);
    fixture.observe(json!({"type":"bagsctl", "ctl":ctl}));
    assert_eq!(
        taps(&fixture, &ctl, Action::RequestDestroy(item)).unwrap(),
        [(402., 20., 408., 22.)]
    );
    assert_eq!(
        taps(&fixture, &ctl, Action::Suggested).unwrap(),
        [(552., 18., 558., 20.)]
    );
    assert_eq!(
        taps(&fixture, &ctl, Action::Back(Mode::Trash)).unwrap(),
        [(558., 18., 564., 20.)]
    );
    assert_eq!(
        taps(&fixture, &ctl, Action::Select(item.slot))
            .unwrap()
            .len(),
        2
    );
    for action in [
        Action::EnterTrash,
        Action::More(item),
        Action::Use(item, RightClick::Use),
        Action::Sort,
        Action::Pick(item),
        Action::ConfirmDestroy(item),
        Action::Accept(Mode::Trash),
    ] {
        assert!(taps(&fixture, &ctl, action).is_err(), "{action:?}");
    }
    for (key, value) in [
        ("cursorItem", json!(102)),
        ("bar", json!({"k":"trash"})),
        ("covered", json!(true)),
        ("pick", ctl["cur"].clone()),
        ("sid", Value::Null),
    ] {
        let mut blocked = ctl.clone();
        blocked[key] = value;
        fixture.observe(json!({"type":"bagsctl", "ctl":blocked}));
        assert!(
            taps(&fixture, &blocked, Action::RequestDestroy(item)).is_err(),
            "{key}"
        );
    }
    fixture.observe(json!({"type":"bagsctl", "ctl":ctl}));
    let mut hub = bag_test_hub();
    hub["hub"]["combat"] = json!(true);
    fixture.observe(hub);
    assert!(taps(&fixture, &ctl, Action::Suggested).is_err());
    assert!(taps(&fixture, &ctl, Action::RequestDestroy(item)).is_err());
    assert!(taps(&fixture, &ctl, Action::Back(Mode::Trash)).is_ok());
}

#[test]
fn bag_suggestion_requires_the_current_selection_and_stack() {
    use bags::{Action, Intent, Item, Mode};
    let mut fixture = Fixture::new();
    fixture.observe(bag_test_hub());
    let mut bags = bag_test_items();
    let item = Item::parse(&bags["items"][0]).unwrap();
    let mut ctl = bag_ctl(1, "dpick");
    ctl["trash"] = json!(true);
    ctl["dpick"] = json!({"sel":1, "list":[{"sec":"s", "bag":2, "slot":4, "id":101}]});
    fixture.observe(json!({"type":"bagsctl", "ctl":ctl}));
    let request = Intent::new(&ctl, Action::RequestDestroy(item));
    let taps = |fixture: &Fixture, intent, bags: &Value| {
        fixture.controls.bag_taps(intent, bags, fixture.now)
    };
    assert_eq!(
        coordinates(&taps(&fixture, request, &bags).unwrap()[0]),
        (402., 20., 408., 22.)
    );
    assert!(
        taps(
            &fixture,
            Intent::new(&ctl, Action::Accept(Mode::DestroyPicker)),
            &bags
        )
        .is_err()
    );
    bags["items"][0]["count"] = json!(2);
    assert!(taps(&fixture, request, &bags).is_err());
    bags["items"][0]["count"] = json!(3);
    ctl["dpick"]["list"][0]["id"] = json!(999);
    fixture.observe(json!({"type":"bagsctl", "ctl":ctl}));
    assert!(taps(&fixture, request, &bags).is_err());
}

#[test]
fn bag_destroy_release_cannot_retarget_a_new_prompt_or_repeat_a_delete() {
    use bags::{Action, Intent, Item};
    let mut fixture = Fixture::new();
    fixture.observe(bag_test_hub());
    let bags = bag_test_items();
    let item = Item::parse(&bags["items"][0]).unwrap();
    let mut ctl = bag_ctl(1, "destroy");
    ctl["trash"] = json!(true);
    ctl["dest"] = ctl["cur"].clone();
    ctl["itemId"] = json!(101);
    ctl["itemCount"] = json!(3);
    ctl["confirmCol"] = json!(8);
    let held = Intent::new(&ctl, Action::ConfirmDestroy(item));
    fixture.observe(json!({"type":"bagsctl", "ctl":ctl}));
    for (key, value) in [
        ("confirmCol", json!(9)),
        ("covered", json!(true)),
        ("pick", ctl["cur"].clone()),
        ("itemCount", Value::Null),
        ("itemId", json!(102)),
        ("seq", json!(2)),
    ] {
        let mut changed = ctl.clone();
        changed[key] = value;
        fixture.observe(json!({"type":"bagsctl", "ctl":changed}));
        fixture.controls.bag_action_at(held, &bags, fixture.now);
        assert!(fixture.controls.pending.is_none(), "{key}");
    }
    ctl["seq"] = json!(2);
    ctl["confirmCol"] = json!(9);
    let current = Intent::new(&ctl, Action::ConfirmDestroy(item));
    fixture.observe(json!({"type":"bagsctl", "ctl":ctl}));
    let mut locked = bags.clone();
    locked["items"][0]["locked"] = json!(true);
    let mut duplicate = bags.clone();
    duplicate["items"]
        .as_array_mut()
        .unwrap()
        .push(bags["items"][0].clone());
    for changed in [locked, duplicate] {
        fixture
            .controls
            .bag_action_at(current, &changed, fixture.now);
        assert!(fixture.controls.pending.is_none());
    }
    fixture.controls.bag_action_at(current, &bags, fixture.now);
    assert_eq!(coordinates(&fixture.receive()), (414., 20., 420., 22.));
    fixture.advance(seconds(2));
    fixture.controls.bag_action_at(current, &bags, fixture.now);
    assert!(fixture.controls.pending.is_none());
    assert!(fixture.taps.try_recv().is_err());
}

#[test]
fn polestar_frames_use_the_live_pnav_row_and_checksum() {
    use polestar::Command;
    let mut fixture = Fixture::new();
    let mut report = hub();
    let command = Command::Continue { stamp: 893, tab: 2 };
    fixture.observe(report.clone());
    assert!(fixture.controls.polestar_at(command, fixture.now).is_err());
    report["hub"]["pad"]["rows"]["pnav"] = json!(21);
    report["hub"]["pad"]["sizes"]["pnav"] = json!(40);
    fixture.observe(report.clone());
    fixture.controls.polestar_at(command, fixture.now).unwrap();
    let Request::TapSequence(taps) = fixture.receive_request() else {
        panic!("Polestar split one command across multiple Proton starts");
    };
    let expected = [38, 12, 18, 24, 29, 2, 1];
    assert_eq!(taps.len(), expected.len());
    for (tap, col) in taps.iter().zip(expected) {
        let x = 360. + 6. * f64::from(col);
        assert_eq!(coordinates(tap), (x, 54., x + 6., 56.));
    }
    for invalid in [
        Command::Step { stamp: 10, step: 2 },
        Command::Choose {
            stamp: 500,
            option: 36,
        },
        Command::Load {
            stamp: 500,
            guide: 0,
        },
        Command::Navigate {
            map: 47,
            x: 1.1,
            y: 0.5,
        },
    ] {
        assert!(fixture.controls.polestar_at(invalid, fixture.now).is_err());
    }
    report["hub"]["combat"] = json!(true);
    fixture.observe(report);
    assert!(fixture.controls.polestar_at(command, fixture.now).is_err());
    assert!(fixture.taps.try_recv().is_err());
}

fn book_hub(combat: bool) -> Value {
    let mut report = hub();
    report["hub"]["combat"] = json!(combat);
    let pad = &mut report["hub"]["pad"];
    pad["popupTop"] = json!(125);
    for (row, index) in [("padtab", 2), ("idlg", 9), ("talents", 40), ("talentn", 41)] {
        pad["rows"][row] = json!(index);
        pad["sizes"][row] = json!(40);
    }
    report
}

impl Fixture {
    fn expect_cells(&mut self, row: u32, columns: &[u32]) {
        for &column in columns {
            let x = 360. + f64::from(column) * 6.;
            let y = 12. + f64::from(row) * 2.;
            assert_eq!(coordinates(&self.receive()), (x, y, x + 6., y + 2.));
        }
    }

    fn open_book_room(&mut self, page: book::Page, combat: bool, columns: &[u32]) -> SystemTime {
        self.observe(book_hub(combat));
        self.controls.book_page(Some(page));
        self.controls.advance_book(self.now);
        self.expect_cells(2, columns);
        let opened = self.now.wall;
        self.advance(seconds(1));
        opened
    }
}

fn room_docs(records: &[Value]) -> crate::world::Docs {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    for (seq, doc) in records.iter().enumerate() {
        writeln!(file, "[N][Lua] WCB1|{}|1/1|{doc}", seq + 1).unwrap();
    }
    let mut log = WorldLog::new(file.path().to_owned());
    log.poll();
    log.world.docs
}

#[test]
fn legacy_stages_in_combat_and_waits_for_both_apply_answers() {
    use book::LegacyAction::*;
    let mut f = Fixture::new();
    let opened = f.open_book_room(book::Page::Legacy, true, &[39, 38, 0, 6, 0]);
    let records = [
        json!({"type":"legacy","v":"l2","l":{"u":true,"sec":1,"tree":1,"cfg":14,"edit":true,"staged":true,"sel":9,
             "nodes":[{"id":9,"t":1,"c":1,"r":0,"rk":2,"a":2,"p":2,"cp":true,"cr":true},{"id":10,"t":1,"c":2,"r":1}]}}),
        json!({"type":"legacysel","sel":{"id":9,"t":1,"rk":2}}),
        json!({"type":"legacyctl","c":{"focus":"grid","sec":1,"tree":1}}),
        json!({"type":"spellsctl","ctl":{"on":true,"via":"touch","pg":"legacy"}}),
    ];
    let data = room_docs(&records).legacy;
    for doc in records {
        f.observe_at(doc, f.now.wall);
    }
    let send = |f: &mut Fixture, action| f.controls.legacy_at(&data, opened, action, f.now);
    send(&mut f, Add(9));
    assert!(f.controls.pending.is_none());
    f.observe_at(
        json!({"type":"interact","enter":{"for":"spells","row":"idlg","col":25}}),
        f.now.wall,
    );
    f.controls.advance_book(f.now);
    f.expect_cells(9, &[25]);
    f.advance(seconds(1));
    f.observe_at(
        json!({"type":"interact","holder":"spells","fightLeave":{"row":"idlg","col":24}}),
        f.now.wall,
    );
    for blocked in [Add(10), Apply, Remove(9)] {
        send(&mut f, blocked);
        assert!(f.controls.pending.is_none());
    }
    send(&mut f, Add(9));
    f.expect_cells(40, &[2]);
    f.advance(seconds(1));
    f.observe_at(
        json!({"type":"legacyack","op":"add","ok":true,"id":10}),
        f.now.wall,
    );
    send(&mut f, Undo);
    assert!(f.controls.pending.is_none());
    f.observe_at(
        json!({"type":"legacyack","op":"add","ok":false,"why":"locked","id":9}),
        f.now.wall,
    );
    assert_eq!(f.controls.book_status(), "locked");
    f.observe_at(book_hub(false), f.now.wall);
    f.observe_at(json!({"type":"interact","holder":"spells"}), f.now.wall);
    send(&mut f, Apply);
    f.expect_cells(40, &[5]);
    f.advance(seconds(1));
    f.observe_at(
        json!({"type":"legacyack","op":"apply","ok":true}),
        f.now.wall,
    );
    send(&mut f, Undo);
    assert!(f.controls.pending.is_none());
    f.observe_at(
        json!({"type":"legacyack","op":"applied","ok":true}),
        f.now.wall,
    );
    assert_eq!(f.controls.book_status(), "Changes applied.");
    send(&mut f, Node(10));
    f.expect_cells(41, &[6]);
    f.advance(seconds(1));
    send(&mut f, Add(9));
    assert!(f.controls.pending.is_none());
    f.controls.book_page_at(None, f.now.steady);
    f.controls.advance_book(f.now);
    f.expect_cells(2, &[39, 38, 0, 6, 1]);
    f.advance(seconds(1));
    send(&mut f, Undo);
    assert!(f.controls.pending.is_none());
}

#[test]
fn legacy_returns_on_controller_exit_and_never_closes_a_different_page() {
    let mut f = Fixture::new();
    f.open_book_room(book::Page::Legacy, false, &[39, 38, 0, 6, 0]);
    f.observe_at(
        json!({"type":"spellsctl","ctl":{"on":true,"via":"touch","pg":"legacy"}}),
        f.now.wall,
    );
    f.observe_at(
        json!({"type":"spellsctl","ctl":{"on":false,"note":"left-B"}}),
        f.now.wall,
    );
    assert!(f.controls.book_back());
    assert!(!f.controls.book_back());
    f.observe_at(
        json!({"type":"spellsctl","ctl":{"on":true,"via":"touch","pg":"book"}}),
        f.now.wall,
    );
    f.controls.book_page_at(None, f.now.steady);
    f.controls.advance_book(f.now);
    assert!(f.controls.pending.is_none());
}

use book::collections::{Action as CollectionAction, Target};

fn collection_session() -> (Fixture, SystemTime, Value) {
    let mut f = Fixture::new();
    let opened = f.open_book_room(book::Page::Collections, false, &[39, 38, 0, 7]);
    let mut pad = book_hub(false)["hub"]["pad"].take();
    pad["rows"]["coll"] = json!(46);
    pad["sizes"]["coll"] = json!(33);
    let report = json!({"type":"coll","v":"co3","full":true,"c":{
        "ctl":{"want":true,"held":true,"n":3},
        "door":{"p4":true,"open":7,"close":8,"pad":pad},
        "keys":{"row":"coll","on":true,"cols":{
            "sum":0,"fav":1,"rnd":2,"use":3,"km":4,"kp":5,"kt":6,"h0":7,"t0":12,"o0":22,"rp":32}},
        "m":[{"id":13,"n":"Raptor","f":true}],"ms":{"x":[[13,"indoors"]]},
        "p":[{"g":"cat","n":"Ash"},false,{"g":"bird","n":"Pippin","sn":"Silver Dragonhawk","f":true}],
        "ps":{"ul":true},"t":{"l":[{"id":44,"n":"Basket","h":true}]},"sel":false
    }});
    f.observe_at(report.clone(), f.now.wall);
    let data = room_docs(std::slice::from_ref(&report)).collections;
    assert!(
        !f.controls
            .collection_at(&data, opened, CollectionAction::RandomPet, f.now)
    );
    f.observe_at(
        json!({"type":"interact","holder":"collections"}),
        f.now.wall,
    );
    (f, opened, report)
}

impl Fixture {
    fn collection_send(
        &mut self,
        report: &Value,
        opened: SystemTime,
        action: CollectionAction,
    ) -> bool {
        let data = room_docs(std::slice::from_ref(report)).collections;
        self.controls.collection_at(&data, opened, action, self.now)
    }

    fn collection_ack(&mut self, op: &str, id: Value, ok: bool) {
        self.observe_at(
            json!({"type":"collack","v":"co3","op":op,"id":id,"ok":ok,"why":"refused"}),
            self.now.wall,
        );
    }
}

#[test]
fn collections_pick_uses_unfiltered_slot_and_needs_both_ack_and_echo() {
    use CollectionAction::*;
    let (mut f, opened, mut report) = collection_session();
    let bird = Target::Pet("bird".into());
    assert!(f.collection_send(&report, opened, Pick(bird.clone())));
    f.expect_cells(46, &[5, 7, 12, 24]);
    f.advance(seconds(1));
    f.collection_ack("pick", json!("cat"), true);
    assert!(!f.collection_send(&report, opened, RandomPet));
    f.collection_ack("pick", json!("bird"), true);
    assert!(!f.collection_send(&report, opened, Activate(bird.clone())));
    report["c"]["sel"] = json!({"k":"p","id":"bird"});
    f.observe_at(report.clone(), f.now.wall);
    assert!(!f.collection_send(&report, opened, Activate(Target::Pet("cat".into()))));
    assert!(f.collection_send(&report, opened, Favorite(bird.clone())));
    f.expect_cells(46, &[1]);
    f.advance(seconds(1));
    f.collection_ack("fav", json!("bird"), false);
    assert_eq!(f.controls.book_status(), "refused");
    assert!(f.collection_send(&report, opened, Activate(bird.clone())));
    f.expect_cells(46, &[0]);
    f.advance(seconds(1));
    f.collection_ack("sum", json!("bird"), true);
    let clear = json!({"type":"coll","v":"co3","c":{"sel":false,"p":false}});
    f.observe_at(clear.clone(), f.now.wall);
    let data = room_docs(&[report.clone(), clear]).collections;
    assert!(data.selection.is_none() && data.pets.is_none());
    assert!(!f.collection_send(&report, opened, Activate(bird)));
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn collections_checks_armed_toy_mount_refusal_and_missing_pick() {
    use CollectionAction::*;
    let (mut f, opened, mut report) = collection_session();
    assert!(f.collection_send(&report, opened, Pick(Target::Mount(13))));
    f.expect_cells(46, &[4, 7, 12, 22]);
    f.advance(seconds(1));
    f.collection_ack("pick", json!(13), true);
    report["c"]["sel"] = json!({"k":"m","id":13});
    f.observe_at(report.clone(), f.now.wall);
    assert!(!f.collection_send(&report, opened, Activate(Target::Mount(13))));
    assert!(f.collection_send(&report, opened, RandomMount));
    f.expect_cells(46, &[2]);
    f.advance(seconds(1));
    f.collection_ack("rnd", json!(0), true);
    for gone in [true, false] {
        assert!(f.collection_send(&report, opened, Pick(Target::Toy(44))));
        f.expect_cells(46, &[6, 7, 12, 22]);
        f.advance(seconds(1));
        if gone {
            f.collection_ack("pick", Value::Null, false);
            assert_eq!(f.controls.book_status(), "refused");
        }
    }
    report["c"]["sel"] = json!({"k":"t","id":44,"armed":45});
    f.observe_at(report.clone(), f.now.wall);
    f.collection_ack("pick", json!(44), true);
    assert!(!f.collection_send(&report, opened, Activate(Target::Toy(44))));
    report["c"]["sel"]["armed"] = json!(44);
    f.observe_at(report.clone(), f.now.wall);
    assert!(f.collection_send(&report, opened, Activate(Target::Toy(44))));
    f.expect_cells(46, &[3]);
    f.advance(seconds(1));
    f.collection_ack("use", json!(44), true);
    assert!(f.controls.book_status().is_empty());
}

#[test]
fn collections_random_pet_requires_a_live_lease_and_unlocked_favorite() {
    use CollectionAction::*;
    let (mut f, opened, report) = collection_session();
    for (path, value) in [
        ("/combat", json!(true)),
        ("/c/ps/ul", json!(false)),
        ("/c/p/2/f", json!(false)),
        ("/c/ctl/held", json!(false)),
        ("/c/keys/cols/rp", json!(2)),
        ("/c/keys/row", json!("cal")),
        ("/c/door/pad/rows/coll", json!(44)),
        ("/c/door/pad/x", json!(366)),
    ] {
        let mut bad = report.clone();
        bad["combat"] = json!(false);
        *bad.pointer_mut(path).unwrap() = value;
        f.observe_at(bad.clone(), f.now.wall);
        assert!(!f.collection_send(&bad, opened, RandomPet), "{path}");
    }
    f.observe_at(report.clone(), f.now.wall);
    assert!(!f.collection_send(&report, opened - seconds(1), RandomPet));
    assert!(f.collection_send(&report, opened, RandomPet));
    f.expect_cells(46, &[32]);
    f.advance(seconds(1));
    f.collection_ack("rp", json!(0), true);
    f.observe_at(book_hub(false), f.now.wall);
    assert!(
        !f.collection_send(&report, opened, RandomPet),
        "row returned to Calendar"
    );
    f.observe_at(report.clone(), f.now.wall);
    f.observe_at(json!({"type":"interact","holder":"npc"}), f.now.wall);
    assert!(!f.collection_send(&report, opened, RandomPet));
    f.observe_at(
        json!({"type":"interact","holder":"collections"}),
        f.now.wall,
    );
    f.advance(FRESH_TIME);
    assert!(!f.collection_send(&report, opened, RandomPet));
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn collections_relays_each_press_once_and_releases_the_room_on_back() {
    let (mut f, opened, report) = collection_session();
    for n in [3, 4, 4] {
        f.observe_at(
            json!({"type":"collpad","v":"co3","k":"PADRSHOULDER","n":n}),
            f.now.wall,
        );
    }
    let mut presses = f.controls.book_presses_at(f.now);
    assert!(presses.pop_front() == Some(PadPress::PageRight) && presses.is_empty());
    f.observe_at(
        json!({"type":"collpad","v":"co3","lost":"B","n":3}),
        f.now.wall,
    );
    assert!(
        !f.controls.book_back(),
        "late loss from before the last press"
    );
    f.observe_at(
        json!({"type":"collpad","v":"co3","lost":"B","n":4}),
        f.now.wall,
    );
    assert!(f.controls.book_back());
    assert!(!f.controls.book_back());
    assert!(!f.collection_send(&report, opened, CollectionAction::RandomPet));
    f.controls.book_page_at(None, f.now.steady);
    f.controls.advance_book(f.now);
    f.expect_cells(2, &[39, 38, 0, 8]);
    f.advance(seconds(1));
    f.observe_at(report.clone(), f.now.wall);
    assert!(!f.collection_send(&report, opened, CollectionAction::RandomPet));
}

#[test]
fn collections_game_window_requires_current_info_and_only_closes_our_open() {
    for showing in [true, false] {
        let (mut f, opened, report) = collection_session();
        let mut hub = book_hub(false);
        for (row, index, width) in [("pause", 10, 60), ("radial", 32, 30)] {
            hub["hub"]["pad"]["rows"][row] = json!(index);
            hub["hub"]["pad"]["sizes"][row] = json!(width);
        }
        f.observe_at(hub, f.now.wall);
        assert!(f.collection_send(&report, opened, CollectionAction::Window));
        f.expect_cells(10, &[11]);
        let mut window = json!({"type":"gwin","v":"w2","row":"radial","why":"info",
            "cols":{"collections":24},"x":{"collections":26},"has":{"collections":true},"shown":{"collections":showing}});
        f.observe(window.clone());
        f.advance(seconds(1));
        f.controls.advance_book(f.now);
        assert!(f.controls.pending.is_none());
        f.observe_at(window.clone(), f.now.wall);
        if !showing {
            f.controls.advance_book(f.now);
            f.expect_cells(32, &[24]);
            assert!(!f.controls.book_back());
            f.advance(seconds(1));
            window["shown"]["collections"] = json!(true);
            f.observe_at(window, f.now.wall);
        }
        assert!(f.controls.book_back());
        f.controls.book_page_at(None, f.now.steady);
        f.controls.advance_book(f.now);
        f.expect_cells(2, &[39, 38, 0, 8]);
        f.advance(seconds(1));
        f.controls.close_collection_at(f.now);
        if !showing {
            f.expect_cells(32, &[26]);
        }
        assert!(f.controls.pending.is_none());
    }
}

#[test]
fn collections_in_combat_takes_and_returns_the_pad_without_firing_actions() {
    let mut f = Fixture::new();
    let opened = f.open_book_room(book::Page::Collections, true, &[39, 38, 0, 7]);
    let report = json!({"type":"coll","v":"co3","full":true,"combat":true,"c":{
        "ctl":{"want":true,"why":"pending"},"door":{"p4":true,"open":7,"close":8}}});
    f.observe_at(report.clone(), f.now.wall);
    f.observe_at(
        json!({"type":"interact","enter":{"for":"collections","row":"idlg","col":25}}),
        f.now.wall,
    );
    f.controls.advance_book(f.now);
    f.expect_cells(9, &[25]);
    f.advance(seconds(1));
    f.observe_at(
        json!({"type":"interact","holder":"collections","fightLeave":{"row":"idlg","col":24}}),
        f.now.wall,
    );
    f.observe_at(
        json!({"type":"collpad","v":"co3","k":"PAD1","n":1}),
        f.now.wall,
    );
    assert_eq!(f.controls.book_presses_at(f.now).len(), 1);
    assert!(!f.collection_send(&report, opened, CollectionAction::Window));
    f.controls.book_page_at(None, f.now.steady);
    f.controls.advance_book(f.now);
    f.expect_cells(2, &[39, 38, 0, 8]);
    f.expect_cells(9, &[24]);
}

fn disenchant_fixture() -> (Fixture, Value, Value) {
    let mut fixture = Fixture::new();
    let mut hub = bag_test_hub();
    hub["hub"]["pad"]["sizes"]["bmvq"] = json!(60);
    fixture.observe(hub);
    let mut bags = bag_test_items();
    bags["items"] = json!([{"bag":2, "slot":4, "id":101, "quality":2, "count":1}]);
    let mut ctl = bag_ctl(1, "bulk");
    ctl["trash"] = json!(false);
    ctl["covered"] = json!(false);
    ctl["bulk"] = json!({"list":[{"b":2,"s":4,"id":101,"q":2}], "sel":1, "col":42});
    fixture.observe(json!({"type":"bagsctl", "ctl":ctl}));
    (fixture, bags, ctl)
}

#[test]
fn disenchant_press_is_for_one_confirmed_target_or_one_loot_window() {
    use bags::{Action, DisenchantTarget, Intent, Mode};
    let (mut fixture, bags, ctl) = disenchant_fixture();
    let target = DisenchantTarget::selected(&ctl).unwrap();
    let intent = Intent::new(&ctl, Action::Disenchant(target));
    let can = |f: &Fixture, i| f.controls.bag_taps(i, &bags, f.now).is_ok();
    assert!(can(&fixture, intent));
    assert!(!can(
        &fixture,
        Intent::new(&ctl, Action::Accept(Mode::Disenchant))
    ));
    assert!(!can(&fixture, Intent::new(&ctl, Action::LootAll)));
    for (path, value) in [
        ("/bulk/sel", json!(0)),
        ("/bulk/col", json!(43)),
        ("/cursorItem", json!(99)),
        ("/cur/slot", json!(3)),
        ("/bulk/list/0/id", json!(99)),
        ("/trash", json!(true)),
        ("/bulk/list/0/q", json!(3)),
        ("/covered", json!(true)),
    ] {
        let mut changed = ctl.clone();
        *changed.pointer_mut(path).unwrap() = value;
        fixture.observe(json!({"type":"bagsctl","ctl":changed}));
        assert!(!can(&fixture, intent), "{path}");
    }
    for key in ["loot", "nxt", "busy", "fight", "xh", "pending"] {
        let mut changed = ctl.clone();
        changed["bulk"][key] = json!(true);
        fixture.observe(json!({"type":"bagsctl", "ctl":changed}));
        assert!(!can(&fixture, intent), "{key}");
    }
    fixture.observe(json!({"type":"bagsctl", "ctl":ctl}));
    fixture.controls.bag_action_at(intent, &bags, fixture.now);
    assert_eq!(coordinates(&fixture.receive()), (612., 18., 618., 20.));
    fixture.advance(seconds(2));
    assert!(!can(&fixture, intent), "the same offer cannot be repeated");
    let mut loot = ctl.clone();
    loot["seq"] = json!(2);
    loot["bulk"] = json!({"list":[], "sel":0, "loot":true, "lw":{"col":44, "own":true, "items":[{"s":1,"i":123,"n":"Dust"}]}});
    fixture.observe_at(json!({"type":"bagsctl","ctl":loot}), fixture.now.wall);
    let take = Intent::new(&loot, Action::LootAll);
    for (key, value) in [
        ("taking", json!(true)),
        ("own", json!(false)),
        ("items", json!([])),
        ("items", json!([{"s":1,"i":123,"lk":true}])),
    ] {
        let mut changed = loot.clone();
        changed["bulk"]["lw"][key] = value;
        fixture.observe_at(json!({"type":"bagsctl","ctl":changed}), fixture.now.wall);
        assert!(!can(&fixture, take));
    }
    fixture.observe_at(json!({"type":"bagsctl","ctl":loot}), fixture.now.wall);
    assert!(
        can(&fixture, take),
        "loot remains available when the grid is empty"
    );
    assert!(!can(&fixture, intent));
    fixture.controls.bag_action_at(take, &bags, fixture.now);
    assert_eq!(coordinates(&fixture.receive()), (624., 18., 630., 20.));
    fixture.advance(COOLDOWN);
    let mut next = ctl.clone();
    next["seq"] = json!(3);
    fixture.observe_at(json!({"type":"bagsctl","ctl":next}), fixture.now.wall);
    fixture.controls.advance_bags_at(fixture.now, &bags, true);
    assert!(fixture.taps.try_recv().is_err());
    assert!(!can(&fixture, take));
    assert!(can(
        &fixture,
        Intent::new(&next, Action::Disenchant(target))
    ));
}

#[test]
fn disenchant_rare_prompt_and_secure_cell_require_the_same_live_item() {
    use bags::{Action, DisenchantTarget, Intent};
    let (mut fixture, mut bags, mut ctl) = disenchant_fixture();
    bags["items"][0]["quality"] = json!(3);
    ctl["bulk"]["list"][0]["q"] = json!(3);
    ctl["bulk"]["ask"] = ctl["bulk"]["list"][0].clone();
    fixture.observe(json!({"type":"bagsctl","ctl":ctl}));
    let target = DisenchantTarget::selected(&ctl).unwrap();
    let yes = Intent::new(&ctl, Action::ConfirmDisenchant(target));
    assert!(fixture.controls.bag_taps(yes, &bags, fixture.now).is_ok());
    assert!(
        fixture
            .controls
            .bag_taps(
                Intent::new(&ctl, Action::Disenchant(target)),
                &bags,
                fixture.now
            )
            .is_err()
    );
    ctl["bulk"]["ask"]["id"] = json!(99);
    fixture.observe(json!({"type":"bagsctl","ctl":ctl}));
    assert!(fixture.controls.bag_taps(yes, &bags, fixture.now).is_err());

    ctl["bulk"]["ask"] = Value::Null;
    ctl["bulk"]["col"] = Value::Null;
    ctl["bulk"]["pending"] = json!(true);
    ctl["note"] = json!("de-go-asked");
    ctl["use"] = json!({"bag":2,"slot":4,"id":101,"cell":23});
    for seq in 2..=9 {
        let mut report = ctl.clone();
        let mut inventory = bags.clone();
        report["seq"] = json!(seq);
        report["use"]["seq"] = json!(seq);
        match seq {
            2 => report["use"]["cell"] = json!(39),
            3 => report["use"]["id"] = json!(102),
            4 => report["note"] = json!("de-go"),
            5 => inventory["items"][0]["locked"] = json!(true),
            6 => report["bulk"]["list"][0]["lk"] = json!(true),
            7 => report["bulk"]["loot"] = json!(true),
            8 => inventory["items"][0]["id"] = json!(102),
            _ => {}
        }
        fixture.observe_at(json!({"type":"bagsctl","ctl":report}), fixture.now.wall);
        fixture
            .controls
            .advance_bags_at(fixture.now, &inventory, true);
        if seq == 9 {
            assert_eq!(coordinates(&fixture.receive()), (498., 24., 504., 26.));
            fixture.advance(COOLDOWN);
            fixture.observe_at(json!({"type":"bagsctl","ctl":report}), fixture.now.wall);
            fixture
                .controls
                .advance_bags_at(fixture.now, &inventory, true);
        }
        assert!(
            fixture.controls.pending.is_none() && fixture.taps.try_recv().is_err(),
            "seq {seq}"
        );
    }
}

#[test]
fn journal_watch_requires_the_current_slot_and_confirms_the_quest() {
    let mut fixture = Fixture::new();
    let mut report = hub();
    for (row, n) in [("qpick", 5), ("qact", 6)] {
        report["hub"]["pad"]["rows"][row] = json!(n);
        report["hub"]["pad"]["sizes"][row] = json!(40);
    }
    fixture.observe(report.clone());
    let watch = |f: &mut Fixture, on| f.controls.watch_quest_at(101, on, f.now);
    assert!(watch(&mut fixture, true).is_err());
    fixture.observe(json!({"type":"quests","q":{"list":[{"id":101,"slot":7}]}}));
    watch(&mut fixture, true).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (402., 22., 408., 24.));
    assert_eq!(coordinates(&fixture.receive()), (360., 24., 366., 26.));
    fixture.observe(json!({"type":"questack","op":"watch","id":101,"ok":false,"why":"full"}));
    assert_eq!(fixture.controls.quest_status(), "full");
    fixture.advance(seconds(1));
    fixture.observe(json!({"type":"quests","q":{"list":[{"id":101,"slot":7,"watch":0}]}}));
    assert!(watch(&mut fixture, true).is_err());
    watch(&mut fixture, false).unwrap();
    assert_eq!(coordinates(&fixture.receive()), (402., 22., 408., 24.));
    assert_eq!(coordinates(&fixture.receive()), (366., 24., 372., 26.));
    fixture.observe(json!({"type":"questack","op":"unwatch","id":101,"ok":true}));
    fixture.advance(seconds(1));
    report["hub"]["combat"] = json!(true);
    fixture.observe(report);
    assert!(watch(&mut fixture, false).is_err());
    assert!(fixture.taps.try_recv().is_err());
}

fn bar_report() -> Value {
    json!({"type":"castbar","n":8,"pp":[39,19],"armadaRev":27,"any":1,
        "e":[{"s":1,"id":331,"c":0}],"fl":1,"show":1,"f":[{"s":1,"id":332,"c":9}],
        "pl":1,"ps":1,"p":[{"s":1,"id":333,"c":17}]})
}

#[test]
fn cast_bar_posts_only_a_current_built_cell_on_its_own_layer() {
    use spellbook::{BarLayer::*, BarSlot, BarTarget};
    let target = BarTarget {
        slot: BarSlot::new(1).unwrap(),
        revision: 27,
    };
    for (layer, x) in [(Base, 360.), (Combat, 414.), (Party, 462.)] {
        let mut f = Fixture::new();
        let mut live = hub();
        live["hub"]["combat"] = json!(true);
        live["hub"]["pad"]["rows"]["castbar"] = json!(31);
        live["hub"]["pad"]["sizes"]["castbar"] = json!(25);
        f.observe(live.clone());
        f.observe(bar_report());
        f.controls.cast_bar_at(target, layer, f.now).unwrap();
        assert_eq!(coordinates(&f.receive()), (x, 74., x + 6., 76.));
        for (field, value) in [("q", 1), ("miss", 1), ("c", 8)] {
            let mut bad = bar_report();
            bad[layer.key()][0][field] = json!(value);
            f.observe(bad);
            assert!(f.controls.cast_bar_at(target, layer, f.now).is_err());
        }
        let mut duplicate = bar_report();
        duplicate[layer.key()]
            .as_array_mut()
            .unwrap()
            .push(json!({"s":1,"id":459,"c":8}));
        f.observe(duplicate);
        assert!(f.controls.cast_bar_at(target, layer, f.now).is_err());
        let mut changed = bar_report();
        changed["armadaRev"] = json!(28);
        f.observe(changed);
        assert!(f.controls.cast_bar_at(target, layer, f.now).is_err());
        f.observe(bar_report());
        f.advance(FRESH_TIME);
        f.observe(live);
        assert!(f.controls.cast_bar_at(target, layer, f.now).is_err());
        assert!(f.taps.try_recv().is_err());
    }
}

#[test]
fn cast_bar_places_only_on_the_same_slot_revision_and_layer() {
    use spellbook::{BarLayer::*, BarSlot, BarTarget};
    let target = BarTarget {
        slot: BarSlot::new(1).unwrap(),
        revision: 27,
    };
    let mut f = Fixture::new();
    let mut live = cast_hub();
    live["hub"]["pad"]["rows"]["castbar"] = json!(31);
    live["hub"]["pad"]["sizes"]["castbar"] = json!(25);
    f.observe(live);
    f.observe(cast_hud());
    f.observe(bar_report());

    f.controls.cast_bar_at(target, Base, f.now).unwrap();
    assert_eq!(coordinates(&f.receive()), (360., 74., 366., 76.));
    f.advance(COOLDOWN);
    f.observe_at(aim_on(1), f.now.wall);
    f.controls.cast_bar_at(target, Base, f.now).unwrap();
    assert_eq!(coordinates(&f.receive()), (478., 212.5, 482., 216.5));
    assert!(f.controls.cast_bar_at(target, Base, f.now).is_err());

    f.advance(COOLDOWN);
    f.observe_at(aim_off(1), f.now.wall);
    f.cast(20).unwrap();
    assert_eq!(coordinates(&f.receive()), (480., 80., 486., 82.));
    f.advance(COOLDOWN);
    f.observe_at(aim_on(2), f.now.wall);
    f.controls.cast_bar_at(target, Base, f.now).unwrap();
    assert_eq!(coordinates(&f.receive()), (360., 74., 366., 76.));
    f.advance(COOLDOWN);
    f.observe_at(aim_on(3), f.now.wall);
    f.controls.cast_bar_at(target, Combat, f.now).unwrap();
    assert_eq!(coordinates(&f.receive()), (414., 74., 420., 76.));
    f.advance(COOLDOWN);
    f.observe_at(aim_on(4), f.now.wall);
    let mut changed = bar_report();
    changed["armadaRev"] = json!(28);
    f.observe_at(changed, f.now.wall);
    let updated = BarTarget {
        revision: 28,
        ..target
    };
    f.controls.cast_bar_at(updated, Combat, f.now).unwrap();
    assert_eq!(coordinates(&f.receive()), (414., 74., 420., 76.));
}

#[test]
fn home_plus_waits_for_capture_and_the_exact_base_slot_receipt() {
    use spellbook::{BarSlot, BarTarget};
    let mut f = controller_fixture();
    let target = BarTarget {
        slot: BarSlot::new(5).unwrap(),
        revision: 27,
    };
    f.controls.add_to_bar(target);
    f.observe(bar_report());
    f.controls.tick_at(true, f.now);
    // The initial lease reset may run while the room is still opening.
    assert_eq!(coordinates(&f.receive()), (606., 32., 612., 34.));
    assert!(!f.controls.spell_request_pending());
    f.advance(COOLDOWN);
    let mut ctl = controller_report();
    ctl["armadaBar"] = json!(27);
    f.observe_at(json!({"type":"spellsctl","ctl":ctl}), f.now.wall);
    f.controls.tick_at(true, f.now);
    assert_eq!(coordinates(&f.receive()), (396., 18., 402., 20.));
    f.advance(Duration::from_millis(100));
    ctl["guard"] = json!(12);
    ctl["note"] = json!("armada-ready");
    f.observe_at(json!({"type":"spellsctl","ctl":ctl}), f.now.wall);
    f.controls.tick_at(true, f.now);
    assert_eq!(coordinates(&f.receive()), (516., 18., 522., 20.));
    assert_eq!(coordinates(&f.receive()), (468., 18., 474., 20.));
    let ack = json!({"type":"castbarack","op":"put","ok":true,"s":5});
    f.observe_at(ack.clone(), f.now.wall);
    assert!(!f.controls.bar_added());
    f.observe_at(json!({"type":"padtabctl","c":{"on":true,"pos":5,"view":"castbar","chooser":{"list":"spells"}}}),f.now.wall);
    f.observe(ack.clone());
    assert!(!f.controls.bar_added());
    for (field, bad) in [
        ("op", json!("move")),
        ("ok", json!(false)),
        ("s", json!(4)),
        ("f", json!(1)),
        ("p", json!(1)),
        ("q", json!(1)),
    ] {
        let mut wrong = ack.clone();
        wrong[field] = bad;
        f.observe_at(wrong, f.now.wall);
        assert!(!f.controls.bar_added());
    }
    f.observe_at(ack, f.now.wall);
    assert!(f.controls.bar_added());
    f.controls.leave_spellbook_at(f.now.wall);
    assert!(!f.controls.bar_added());
}

#[test]
fn bar_drop_checks_revision_and_keeps_order_until_the_game_replies() {
    use spellbook::{BarSlot, BarTarget, SpellAction};
    for (to, revision) in [(Some(8), 27), (None, 27), (None, 28)] {
        let (mut f, _) = spell_fixture();
        let mut win = json!({"armada":"c1", "guard":6, "mapRev":6});
        for g in 0..13 {
            win[format!("vb{g}")] = json!(14 + g);
        }
        f.observe(json!({"type":"spells","s":{"win":win}}));
        f.observe(bar_report());
        let action = SpellAction::Arrange {
            from: BarTarget {
                slot: BarSlot::new(1).unwrap(),
                revision: 27,
            },
            to: to.and_then(BarSlot::new),
        };
        let ctl = json!({"pg":"book","mode":"book","on":false,"note":"armada-ready","guard":9,"mapRev":6,"armadaBar":revision});
        guarded_request(&mut f, action, ctl);
        if revision != 27 {
            assert!(!f.controls.spell_request_pending());
            assert!(f.taps.try_recv().is_err());
            continue;
        }
        assert_eq!(coordinates(&f.receive()), (444., 18., 450., 20.));
        let x = if to.is_some() { 492. } else { 498. };
        assert_eq!(coordinates(&f.receive()), (x, 18., x + 6., 20.));
        assert!(f.controls.spell_action_at(action, f.now).is_err());
        f.observe_at(
            json!({"type":"spellsctl","ctl":{"armadaAck":9}}),
            f.now.wall,
        );
        f.controls.tick_at(true, f.now);
        assert!(!f.controls.spell_request_pending());
        assert!(f.controls.spell_action_at(action, f.now).is_err());
        assert!(f.taps.try_recv().is_err());
    }
}

fn profession_fixture() -> (Fixture, crate::world::World) {
    // Bag handoffs consult the running clock. Use whole log ticks for the
    // simulated requests and leave room for the delayed acknowledgements.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut f = Fixture::starting(UNIX_EPOCH + seconds(now - 7));
    f.now.steady -= seconds(5);
    let mut report = armada_pad_hub();
    let pad = &mut report["hub"]["pad"];
    pad["popupTop"] = json!(126);
    pad["rows"] = json!({"prof":47,"profsel":48,"profopen":49,"iact":8,"pause":10,"bagsort":4});
    pad["sizes"] = json!({"prof":40,"profsel":40,"profopen":4,"iact":40,"pause":60,"bagsort":40});
    let mut w = crate::world::World::default();
    w.in_world = true;
    w.fields = json!({
        "professions":{"v":"p30","cb":false,"held":true,"who":"Test-Realm","open":165,"list":[{"id":165,"craft":true,"oslot":2}],
            "ctl":{"make:1":0,"make:2":1,"all":26,"page":30,"free":31,"space":38,"fav":39},"pad":pad},
        "recipes":{"v":"p30","who":"Test-Realm","id":165,"r":[{"id":10,"n":3,"slot":2}]}
    });
    f.observe(report);
    f.observe(json!({"type":"prof","p":w.fields["professions"]}));
    f.observe(json!({"type":"profrec","p":w.fields["recipes"]}));
    (f, w)
}

#[test]
fn professions_select_then_create_only_the_confirmed_recipe_on_a_new_press() {
    use professions::{Action, Intent};
    let (mut f, mut w) = profession_fixture();
    let select = Intent::new(&w, 165, 10, Action::Select).unwrap();
    f.controls.profession_action_at(&w, &select, f.now).unwrap();
    assert_eq!(coordinates(&f.receive()), (372., 108., 378., 110.));
    f.advance(seconds(1));
    f.observe(json!({"type":"profack","v":"p30","op":"select","id":10,"ok":true}));
    assert!(Intent::new(&w, 165, 10, Action::Create(1)).is_none());
    w.fields["professions"]["sel"] = json!(10);
    f.observe(json!({"type":"prof","p":w.fields["professions"]}));
    assert!(f.taps.try_recv().is_err());
    let create = Intent::new(&w, 165, 10, Action::Create(2)).unwrap();
    assert!(Intent::new(&w, 165, 10, Action::Create(4)).is_none());
    for (key, bad) in [
        ("sel", json!(11)),
        ("busy", json!({"id":10})),
        ("foreign", json!(true)),
        ("cb", json!(true)),
        ("held", json!(false)),
        ("who", json!("Other-Realm")),
    ] {
        let p = &mut w.fields["professions"];
        let old = p[key].take();
        p[key] = bad;
        assert!(f.controls.profession_action_at(&w, &create, f.now).is_err());
        w.fields["professions"][key] = old;
    }
    f.controls.profession_action_at(&w, &create, f.now).unwrap();
    assert_eq!(coordinates(&f.receive()), (366., 106., 372., 108.));
    f.advance(seconds(1));
    assert!(f.controls.profession_action_at(&w, &create, f.now).is_err());
    f.observe(json!({"type":"profack","v":"p30","op":"make","id":10,"ok":false,"why":"bags full"}));
    assert_eq!(f.controls.profession_status(), "bags full");
    assert!(f.taps.try_recv().is_err());
    f.controls.invalidate_log();
    assert!(f.controls.profession_action_at(&w, &create, f.now).is_err());
}

#[test]
fn professions_full_bag_return_only_checks_space_for_the_original_recipe() {
    use professions::{Action, Intent};
    let (mut f, mut w) = profession_fixture();
    w.fields["professions"]["sel"] = json!(10);
    w.fields["professions"]["list"][0]["name"] = json!("Leatherworking");
    let make = Intent::new(&w, 165, 10, Action::All).unwrap();
    f.controls.profession_action_at(&w, &make, f.now).unwrap();
    assert_eq!(coordinates(&f.receive()), (516., 106., 522., 108.));
    f.advance(seconds(1));
    f.observe(json!({"type":"profack","v":"p30","op":"all","id":10,"ok":false,"space":true,"why":"bags full"}));
    let dialog = json!({"type":"interact","iv":"i193","holder":"npc","under":"professions","pad":w.fields["professions"]["pad"],"craft":{"k":5,"prof":"Leatherworking","de":true,"space":{"bags":[],"act":{"back":7,"de":9}}}});
    f.observe(dialog.clone());
    w.docs.interact = crate::world::Interact::parse(dialog.as_object().unwrap());
    assert!(f.controls.profession_action_at(&w, &make, f.now).is_err());
    assert!(Intent::new(&w, 165, 10, Action::Disenchant(5)).is_none());
    w.live_bags = true;
    w.fields["bags"] = json!({"de":{}});
    let de = Intent::new(&w, 165, 10, Action::Disenchant(5)).unwrap();
    assert!(Intent::new(&w, 165, 10, Action::Disenchant(6)).is_none());
    f.controls.profession_action_at(&w, &de, f.now).unwrap();
    assert_eq!(coordinates(&f.receive()), (414., 28., 420., 30.));
    f.advance(seconds(1));
    f.observe(json!({"type":"profack","v":"p30","op":"space","id":10,"ok":false,"res":"de"}));
    w.docs.interact = None;
    let request = f.controls.take_profession_disenchant().unwrap();
    assert!(f.controls.take_profession_disenchant().is_none());
    let check = request.recheck_space(&w).unwrap();
    let mut room = crate::rooms::professions::State::default();
    room.enter(&w);
    assert!(room.start_disenchant(&w, request));
    w.fields["bagsctl"] = bag_ctl(1, "grid");
    w.fields["bagsctl"]["covered"] = json!(true);
    f.observe(json!({"type":"bagsctl","ctl":w.fields["bagsctl"]}));
    assert!(!room.advance_trip(&w, &mut f.controls));
    assert!(f.controls.pending.is_none());
    w.fields["bagsctl"] = bag_ctl(2, "grid");
    f.observe(json!({"type":"bagsctl","ctl":w.fields["bagsctl"]}));
    assert!(!room.advance_trip(&w, &mut f.controls));
    assert_eq!(coordinates(&f.receive()), (456., 20., 462., 22.));
    w.fields["bagsctl"] = bag_ctl(3, "bulk");
    assert!(!room.advance_trip(&w, &mut f.controls));
    w.fields["bagsctl"] = bag_ctl(4, "grid");
    assert!(room.advance_trip(&w, &mut f.controls));
    room.resume();
    w.fields["professions"]["mode"] = json!("page");
    f.controls.state.next = None; // The tap cooldown elapsed during the bag visit.
    assert!(!room.advance_trip(&w, &mut f.controls));
    assert!(f.controls.pending.is_none());
    w.fields["bagsctl"]["on"] = json!(false);
    w.fields["professions"]["sel"] = json!(11);
    assert!(f.controls.profession_action_at(&w, &check, f.now).is_err());
    w.fields["professions"]["sel"] = json!(10);
    assert!(!room.advance_trip(&w, &mut f.controls));
    assert!(!room.from_craft());
    assert_eq!(coordinates(&f.receive()), (588., 106., 594., 108.));
    f.now = Clock::now();
    f.advance(seconds(2));
    f.observe(json!({"type":"profack","v":"p30","op":"space","id":10,"ok":true,"res":"room"}));
    assert!(f.controls.profession_status().contains("Press Create"));
    assert!(!room.advance_trip(&w, &mut f.controls));
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn professions_favorite_never_toggles_a_changed_recipe_or_an_already_marked_one() {
    use professions::{Action, Intent};
    let (mut f, mut w) = profession_fixture();
    assert!(Intent::new(&w, 165, 10, Action::Favorite(true)).is_none());
    w.fields["professions"]["sel"] = json!(10);
    let mark = Intent::new(&w, 165, 10, Action::Favorite(true)).unwrap();
    w.fields["recipes"]["fav"] = json!([10]);
    assert!(f.controls.profession_action_at(&w, &mark, f.now).is_err());
    let unmark = Intent::new(&w, 165, 10, Action::Favorite(false)).unwrap();
    f.controls.profession_action_at(&w, &unmark, f.now).unwrap();
    assert_eq!(coordinates(&f.receive()), (594., 106., 600., 108.));
}

#[test]
fn professions_skills_reset_is_bound_to_the_confirmed_character_and_receipt() {
    use professions::{Action, Intent};
    let (mut f, mut w) = profession_fixture();
    let request = Intent::new(&w, 0, 0, Action::ResetSkills).unwrap();
    w.fields["professions"]["who"] = json!("Other-Realm");
    assert!(
        f.controls
            .profession_action_at(&w, &request, f.now)
            .is_err()
    );
    w.fields["professions"]["who"] = json!("Test-Realm");
    f.controls
        .profession_action_at(&w, &request, f.now)
        .unwrap();
    assert_eq!(coordinates(&f.receive()), (492., 32., 498., 34.));
    f.advance(seconds(1));
    f.observe(json!({"type":"dsfreset","col":26,"ok":true}));
    assert_eq!(f.controls.skill_reset_reply(), None);
    f.observe(json!({"type":"dsfreset","col":22,"ok":true}));
    assert_eq!(
        f.controls.skill_reset_reply(),
        Some(Ok("Test-Realm".into()))
    );
    assert_eq!(f.controls.skill_reset_reply(), None);
}

#[test]
fn button_glyphs_follow_the_setting_and_automatic_clears_them() {
    let mut f = Fixture::new();
    f.observe(book_hub(false));
    f.controls.sync_bars_at(false, None, Some(1), f.now);
    assert!(f.controls.pending.is_none());
    f.observe(json!({"type":"padmap","m":{"dpad":{"gs":-1}}}));
    f.controls.sync_bars_at(false, None, Some(1), f.now);
    f.expect_cells(2, &[39, 38, 0, 33, 11]);
    f.advance(seconds(1));
    f.observe(json!({"type":"padmap","m":{"dpad":{"gs":1}}}));
    f.controls.sync_bars_at(false, None, Some(1), f.now);
    assert!(f.controls.pending.is_none());
    f.controls.sync_bars_at(false, None, None, f.now);
    f.expect_cells(2, &[39, 38, 0, 33, 13]);
    f.advance(seconds(1));
    f.observe(json!({"type":"padmap","m":{"dpad":{"gs":-1}}}));
    f.controls.sync_bars_at(false, None, None, f.now);
    assert!(f.controls.pending.is_none());
}

#[test]
fn cooldown_numbers_mirror_only_a_live_padmap_mismatch() {
    let mut f = Fixture::new();
    f.observe(book_hub(false));
    f.controls.sync_bars_at(true, None, None, f.now);
    assert!(f.controls.pending.is_none());
    f.observe(json!({"type":"padmap","m":{"dpad":{"cn":0}}}));
    f.controls.sync_bars_at(true, None, None, f.now);
    f.expect_cells(2, &[39, 38, 0, 36]);
    f.advance(seconds(1));
    f.controls.sync_bars_at(true, None, None, f.now);
    assert!(f.controls.pending.is_none());
    f.observe(json!({"type":"padmap","m":{"dpad":{"cn":1}}}));
    f.advance(seconds(3));
    f.controls.sync_bars_at(true, None, None, f.now);
    assert!(f.controls.pending.is_none());
    f.controls.sync_bars_at(false, None, None, f.now);
    f.expect_cells(2, &[39, 38, 0, 35]);
    f.advance(seconds(21));
    f.controls.sync_bars_at(false, None, None, f.now);
    assert!(f.controls.pending.is_none());
}

#[test]
fn top_cast_uses_the_reported_character_out_of_combat_and_only_the_layout_cells() {
    let mut f = Fixture::new();
    let mut report = book_hub(false);
    report["hub"]["castLayout"] = json!("cb1");
    report["hub"]["pad"]["rows"]["ui"] = json!(1);
    report["hub"]["pad"]["sizes"]["ui"] = json!(60);
    f.observe(report.clone());
    f.observe(json!({"type":"padmap","m":{"dpad":{"ct":0,"cc":0,"cs":0}}}));
    let top = Some(CombatBars {
        top: true,
        cast: true,
        swing: false,
        app: false,
    });
    f.controls.sync_bars_at(false, None, None, f.now);
    assert!(f.controls.pending.is_none());
    f.controls.sync_bars_at(false, top, None, f.now);
    f.expect_cells(2, &[39, 38, 37, 23]);
    f.advance(seconds(1));
    f.observe(json!({"type":"padmap","m":{"dpad":{"ct":1,"cc":0,"cs":0}}}));
    f.controls.sync_bars_at(false, top, None, f.now);
    f.expect_cells(2, &[39, 38, 37, 25]);
    f.advance(seconds(1));
    assert!(f.controls.save_cast_at(None, f.now).is_err());
    f.observe(json!({"type":"padmap","m":{"dpad":{"ct":1,"cc":1,"cs":0}}}));
    f.controls.save_cast_at(Some([0.5, 0.25]), f.now).unwrap();
    f.expect_cells(1, &[41, 46, 55, 46, 53, 44, 53]);
    f.advance(seconds(2));
    f.controls.save_cast_at(None, f.now).unwrap();
    f.expect_cells(1, &[40]);
    f.advance(seconds(1));
    report["hub"]["combat"] = json!(true);
    f.observe(report.clone());
    assert!(f.controls.save_cast_at(None, f.now).is_err());
    report["hub"]["combat"] = json!(false);
    report["hub"]["pad"]["sizes"]["ui"] = json!(40);
    f.observe(report);
    assert!(f.controls.save_cast_at(None, f.now).is_err());
}

#[test]
fn wings_wait_for_the_character_renew_the_lease_and_release_in_combat() {
    let mut f = Fixture::new();
    let mut hub = book_hub(false);
    hub["hub"]["combat"] = json!(true);
    let mut bars = CombatBars {
        top: true,
        cast: true,
        swing: true,
        app: true,
    };
    f.observe(hub.clone());
    for dpad in [json!({"ct":1}), json!({"ct":0,"aw":0})] {
        f.observe(json!({"type":"padmap","m":{"dpad":dpad}}));
        f.controls.sync_bars_at(false, Some(bars), None, f.now);
        assert!(f.controls.pending.is_none());
    }
    f.observe(json!({"type":"padmap","m":{"dpad":{"ct":1,"aw":0}}}));
    f.controls.sync_bars_at(false, Some(bars), None, f.now);
    f.expect_cells(2, &[39, 38, 0, 33, 1]);
    f.advance(seconds(1));
    f.observe(json!({"type":"padmap","m":{"dpad":{"ct":1,"aw":1}}}));
    f.controls.sync_bars_at(false, Some(bars), None, f.now);
    assert!(f.controls.pending.is_none());
    f.advance(seconds(600));
    f.observe(hub);
    f.controls.sync_bars_at(false, Some(bars), None, f.now);
    f.expect_cells(2, &[39, 38, 0, 33, 1]);
    f.advance(seconds(1));
    bars.app = false;
    f.controls.sync_bars_at(false, Some(bars), None, f.now);
    f.expect_cells(2, &[39, 38, 0, 33, 0]);
}

fn menu_hub() -> Value {
    let mut report = armada_pad_hub();
    let pad = &mut report["hub"]["pad"];
    for (row, index, size) in [("qact", 6, 40), ("party", 12, 40), ("pfocus", 13, 33)] {
        pad["rows"][row] = json!(index);
        pad["sizes"][row] = json!(size);
    }
    report
}

fn menu_doc(entry: Value) -> Value {
    json!({"type":"pmenu","src":"radial","unit":"party2","nm":"Scout","fnm":"Scout-Hills",
        "focus":1,"boot":12,"armada":40,"items":[entry]})
}

#[test]
fn dashboard_reads_the_player_party_or_pet_menu_without_an_action() {
    use super::context::Unit;
    for (unit, point) in [
        (Unit::Player, (564., 24.)),
        (Unit::Party(1), (468., 36.)),
        (Unit::Party(4), (486., 36.)),
        (Unit::Pet, (402., 36.)),
    ] {
        let mut f = Fixture::new();
        f.observe(menu_hub());
        f.controls.read_menu_at(unit, f.now).unwrap();
        let tap = f.receive();
        assert_eq!((tap.aim.left, tap.aim.top), point);
        assert!(f.taps.try_recv().is_err());
    }
}

#[test]
fn context_picks_use_the_advertised_secure_row_or_two_quest_digits() {
    for (menu, expected) in [
        (
            menu_doc(json!({"t":"Promote","cf":"Promote?","sc":32})),
            vec![(552., 38.)],
        ),
        (
            menu_doc(json!({"t":"Uninvite","cf":"Uninvite?","sc":31})),
            vec![(546., 38.)],
        ),
        (menu_doc(json!({"t":"Inspect","sc":2})), vec![(372., 38.)]),
        (
            menu_doc(json!({"t":"Follow","i":9})),
            vec![(552., 24.), (552., 24.)],
        ),
        (
            menu_doc(json!({"t":"Invite","i":10})),
            vec![(552., 24.), (546., 24.)],
        ),
        (
            {
                let mut menu = menu_doc(json!({"t":"Focus","sc":14,"scr":"party"}));
                menu["src"] = json!("party");
                menu
            },
            vec![(444., 36.)],
        ),
    ] {
        let mut f = Fixture::new();
        f.observe(menu_hub());
        f.observe(menu.clone());
        assert_eq!(f.controls.take_armada_pad(), Some(PadEvent::Context));
        let menu = crate::world::PlayerMenu::parse(menu.as_object().unwrap()).unwrap();
        f.controls
            .run_menu_at(&menu, &menu.entries[0], f.now)
            .unwrap();
        for point in expected {
            let tap = f.receive();
            assert_eq!((tap.aim.left, tap.aim.top), point);
        }
        assert!(f.taps.try_recv().is_err());
    }
}

#[test]
fn context_confirmation_expires_with_the_unit_action_capture_or_layout() {
    let menu = menu_doc(json!({"t":"Uninvite","cf":"Uninvite?","sc":31}));
    let pick = crate::world::PlayerMenu::parse(menu.as_object().unwrap()).unwrap();
    for change in [
        "unit", "name", "action", "disabled", "again", "release", "typing", "combat", "layout",
        "boot", "expired",
    ] {
        let mut f = Fixture::new();
        f.observe(menu_hub());
        f.observe(menu.clone());
        assert_eq!(f.controls.take_armada_pad(), Some(PadEvent::Context));
        let mut newer = menu.clone();
        let mut hub = menu_hub();
        match change {
            "unit" => newer["unit"] = json!("party3"),
            "name" => newer["fnm"] = json!("Scout-Lakes"),
            "action" => newer["items"][0]["sc"] = json!(32),
            "disabled" => newer["items"][0]["en"] = json!(0),
            "again" => newer["again"] = json!(1),
            "release" => newer = armada_pad_event(12, 1, "released", None),
            "typing" | "combat" => {
                hub["hub"][change] = json!(true);
                newer = hub;
            }
            "boot" => {
                hub["hub"]["boot"] = json!(13);
                newer = hub;
            }
            "layout" => {
                hub["hub"]["pad"]["rows"]["pfocus"] = json!(14);
                newer = hub;
            }
            "expired" => f.advance(FRESH_TIME),
            _ => unreachable!(),
        }
        if change != "expired" {
            f.observe(newer);
        }
        assert!(
            f.controls
                .run_menu_at(&pick, &pick.entries[0], f.now)
                .is_err(),
            "{change}"
        );
        assert!(f.taps.try_recv().is_err());
    }
}

#[test]
fn context_rejects_unadvertised_conflicting_or_reserved_actions() {
    for entry in [
        json!({"t":"Uninvite","sc":31}),
        json!({"t":"Quest item","sc":30}),
        json!({"t":"Autocast","sc":21}),
        json!({"t":"Dismiss","sc":6,"en":0}),
        json!({"t":"Trade","sc":4,"i":1}),
        json!({"t":"Reset","i":62}),
        json!({"t":"Mixed","ap":"whisper","sc":2}),
        json!({"t":"No question","i":63}),
        json!({"t":"Wrong row","scr":"pause","sc":1}),
        json!({"t":"Malformed","en":"1","sc":4}),
    ] {
        let mut f = Fixture::new();
        f.observe(menu_hub());
        let doc = menu_doc(entry);
        f.observe(doc.clone());
        let menu = crate::world::PlayerMenu::parse(doc.as_object().unwrap()).unwrap();
        assert!(
            f.controls
                .run_menu_at(&menu, &menu.entries[0], f.now)
                .is_err()
        );
        assert!(f.taps.try_recv().is_err());
    }
}

mod macros {
    use super::*;
    use book::macros::Action::*;

    fn report(f: &mut Fixture, m: &mut Value) {
        m["n"] = json!(m["n"].as_u64().unwrap_or(0) + 1);
        f.observe_at(json!({"type":"macros","v":"s22","m":m}), f.now.wall);
    }

    fn session() -> (Fixture, Value) {
        let mut f = Fixture::new();
        f.open_book_room(book::Page::Macros, false, &[39, 34]);
        let mut pad = book_hub(false)["hub"]["pad"].take();
        for (name, row, size) in [
            ("mac", 46, 38),
            ("chq", 23, 40),
            ("chr", 24, 40),
            ("chs", 25, 40),
            ("chcmd", 26, 8),
        ] {
            pad["rows"][name] = json!(row);
            pad["sizes"][name] = json!(size);
        }
        let mut m = json!({"v":"s22","armada":"mac1","ack":0,"mode":"grid","ready":true,"tab":"g",
            "keys":{"h":0,"f":1,"fb":2,"a":3,"x":4,"b":5,"tg":6,"tc":7,"pp":8,"pn":9,"kx":10,"wx":11,"y":12,"ok":13,"s0":14,"n":24},
            "pad":pad,"ctl":{"want":false},"cells":[{"n":"Heal"}],"mac":{"n":"Heal","lines":["#showtooltip","/cast Heal"]}});
        report(&mut f, &mut m);
        f.controls.advance_book(f.now);
        f.expect_cells(46, &[0]);
        f.advance(seconds(1));
        let mut h = book_hub(false);
        h["hub"]["pad"] = m["pad"].clone();
        f.observe_at(h, f.now.wall);
        m["ctl"] = json!({"want":true,"held":true});
        report(&mut f, &mut m);
        assert!(f.controls.macro_capture_at(&m, f.now).is_none());
        f.observe_at(json!({"type":"interact","holder":"macros"}), f.now.wall);
        (f, m)
    }

    fn capture(f: &Fixture, m: &Value) -> book::macros::Capture {
        f.controls.macro_capture_at(m, f.now).unwrap()
    }

    #[test]
    fn release_macro_lease_before_opening_controller() {
        let (mut f, m) = session();
        let mut hub = armada_pad_hub();
        hub["hub"]["pad"] = m["pad"].clone();
        hub["hub"]["pad"]["rows"]["pause"] = json!(10);
        hub["hub"]["pad"]["sizes"]["pause"] = json!(60);
        hub["hub"]["pad"]["rows"]["spells"] = json!(3);
        hub["hub"]["pad"]["sizes"]["spells"] = json!(40);
        f.observe_at(hub, f.now.wall);
        f.observe_at(
            json!({"type":"spells","s":{"win":{"armada":"c1","croom":9}}}),
            f.now.wall,
        );
        f.controls.book_page_at(None, f.now.steady);
        f.controls.enter_controller_at(f.now);
        f.controls.tick_at(true, f.now);
        f.expect_cells(46, &[1]);
        f.advance(COOLDOWN);
        f.controls.tick_at(true, f.now);
        f.expect_cells(3, &[9]);
        f.observe_at(
            json!({"type":"spellsctl","ctl":controller_report()}),
            f.now.wall,
        );
        assert_eq!(f.controls.controller_capture(), Some(8));
        assert!(f.taps.try_recv().is_err());
    }

    #[test]
    fn first_open_during_combat_waits_for_the_row_to_be_available() {
        let mut f = Fixture::new();
        f.observe(book_hub(true));
        f.controls.book_page(Some(book::Page::Macros));
        f.controls.advance_book(f.now);
        assert!(f.taps.try_recv().is_err());
        f.advance(seconds(1));
        f.observe(book_hub(false));
        f.controls.advance_book(f.now);
        f.expect_cells(2, &[39, 34]);
    }

    #[test]
    fn row_lease_and_revision_gate_taps_and_release() {
        let (mut f, mut m) = session();
        let old = capture(&f, &m);
        assert!(f.controls.macro_at(&m, old, Pick(0), f.now));
        f.expect_cells(46, &[14, 3]);
        assert!(f.controls.macro_capture_at(&m, f.now).is_none());
        f.advance(seconds(1));
        report(&mut f, &mut m);
        assert!(f.controls.macro_capture_at(&m, f.now).is_none());
        m["mode"] = json!("edit");
        report(&mut f, &mut m);
        assert!(!f.controls.macro_at(&m, old, Pick(2), f.now));
        let current = capture(&f, &m);
        assert!(!f.controls.macro_at(&m, current, Pick(4), f.now));
        assert!(!f.controls.macro_at(&m, current, Move(2), f.now));
        assert!(f.controls.macro_at(&m, current, Move(3), f.now));
        f.expect_cells(46, &[17, 12]);
        f.advance(seconds(1));
        report(&mut f, &mut m);
        m["mode"] = json!("move");
        report(&mut f, &mut m);
        assert!(!f.controls.macro_at(&m, capture(&f, &m), Pick(2), f.now));
        f.controls.book_page_at(None, f.now.steady);
        f.controls.advance_book(f.now);
        f.expect_cells(46, &[1]);
        assert!(f.controls.book_capture(book::Page::Macros).is_none());
        assert!(f.taps.try_recv().is_err());
    }

    #[test]
    fn refuse_stale_keys_wrong_holder_and_reassigned_row() {
        let (mut f, mut m) = session();
        let c = capture(&f, &m);
        f.observe_at(json!({"type":"interact","holder":"spells"}), f.now.wall);
        assert!(!f.controls.macro_at(&m, c, Pick(0), f.now));
        f.observe_at(json!({"type":"interact","holder":"macros"}), f.now.wall);
        m["keys"]["a"] = json!(11);
        report(&mut f, &mut m);
        assert!(f.controls.macro_capture_at(&m, f.now).is_none());
        m["keys"]["a"] = json!(3);
        report(&mut f, &mut m);
        let c = capture(&f, &m);
        f.advance(seconds(1));
        let mut h = book_hub(false);
        h["hub"]["pad"]["rows"]["coll"] = json!(46);
        h["hub"]["pad"]["sizes"]["coll"] = json!(33);
        f.observe_at(h, f.now.wall);
        assert!(!f.controls.macro_at(&m, c, Pick(0), f.now));
        f.controls.book_page_at(None, f.now.steady);
        f.controls.advance_book(f.now);
        assert!(f.taps.try_recv().is_err());
    }

    #[test]
    fn back_waits_for_the_game_write_and_matching_body_report() {
        let (mut f, mut m) = session();
        m["mode"] = json!("build");
        m["b"] = json!({"ln":2,"dr":true,"t":"/cast Light"});
        report(&mut f, &mut m);
        let c = capture(&f, &m);
        assert!(f.controls.macro_at(&m, c, Back, f.now));
        f.expect_cells(46, &[5]);
        assert!(!f.controls.macro_at(&m, c, Done, f.now));
        let msg = json!({"type":"macack","v":"s22","op":"back","ok":true,"n":1,"w":{"tab":"g","i":1,"len":24,"r":2,"f":3,"s":1,"t":1}});
        f.observe_at(msg.clone(), f.now.wall - seconds(1));
        f.observe_at(
            json!({"type":"collack","v":"co3","op":"back","ok":true}),
            f.now.wall,
        );
        assert!(f.controls.macro_capture_at(&m, f.now).is_none());
        f.observe_at(msg, f.now.wall);
        assert!(f.controls.macro_copies(&m).is_none());
        assert!(f.controls.macro_capture_at(&m, f.now).is_none());
        m["mode"] = json!("edit");
        m["mac"]["len"] = json!(24);
        m["mac"]["lines"][1] = json!("/cast Light");
        m["b"] = Value::Null;
        m["sv"] = json!(true);
        m["ack"] = json!(1);
        report(&mut f, &mut m);
        assert_eq!(f.controls.macro_copies(&m), Some((2, 3, 1)));
        assert!(f.controls.macro_capture_at(&m, f.now).is_some());
        f.observe_at(
            json!({"type":"macpad","v":"s22","k":"BACK","n":1}),
            f.now.wall,
        );
        assert!(f.controls.book_back());
        assert!(!f.controls.book_back());
        assert!(f.taps.try_recv().is_err());
    }

    #[test]
    fn combat_keeps_a_draft_and_only_an_active_game_prompt_can_confirm() {
        let (mut f, mut m) = session();
        m["mode"] = json!("build");
        m["cb"] = json!(true);
        m["b"] = json!({"ln":2,"dr":true,"t":"/cast Light"});
        report(&mut f, &mut m);
        let c = capture(&f, &m);
        assert!(!f.controls.macro_at(&m, c, Done, f.now));
        assert!(f.controls.macro_at(&m, c, Back, f.now));
        f.expect_cells(46, &[5]);
        f.observe_at(json!({"type":"macack","v":"s22","op":"keep","ok":true,"n":1,"ws":{"l":2,"why":"combat"}}),f.now.wall);
        m["ack"] = json!(1);
        m["mode"] = json!("edit");
        m["cb"] = json!(false);
        report(&mut f, &mut m);
        f.advance(seconds(1));
        assert!(!f.controls.macro_at(&m, capture(&f, &m), Confirm, f.now));
        m["rem"] = json!(2);
        report(&mut f, &mut m);
        let prompt = capture(&f, &m);
        assert!(!f.controls.macro_at(&m, prompt, Pick(2), f.now));
        assert!(f.controls.macro_at(&m, prompt, Confirm, f.now));
        f.expect_cells(46, &[3]);
        assert!(f.taps.try_recv().is_err());
    }

    fn open_field() -> (Fixture, Value) {
        let (mut f, mut m) = session();
        m["mode"] = json!("kbd");
        m["kid"] = json!(3);
        m["kbd"] = json!({"name":"macline","max":12,"line":2,"text":"/cast Heal"});
        report(&mut f, &mut m);
        let c = capture(&f, &m);
        assert!(!f.controls.start_field(&m, c, "/go".into(), f.now));
        f.observe_at(json!({"type":"chatt","v":"chat43","ty":"FIELD","field":"macline","ok":true,"op":"field"}),f.now.wall);
        (f, m)
    }

    #[test]
    fn borrowed_field_checks_echo_before_done_and_keeps_a_rejected_line() {
        for (hash, accepted) in [(0, false), (48471, true)] {
            let (mut f, mut m) = open_field();
            let c = capture(&f, &m);
            assert!(!f.controls.start_field(&m, c, "/a|b".into(), f.now));
            assert!(!f.controls.start_field(&m, c, "".into(), f.now));
            assert!(f.controls.start_field(&m, c, "/go".into(), f.now));
            f.expect_cells(23, &[13, 39]);
            f.expect_cells(25, &[15, 23]);
            f.expect_cells(23, &[15]);
            f.advance(seconds(1));
            f.observe_at(json!({"type":"chatt","v":"chat43","ty":"FIELD","field":"macline","ok":true,"op":"body","into":"body","len":3,"h":hash}),f.now.wall);
            f.controls.advance_book(f.now);
            if accepted {
                f.expect_cells(23, &[23]);
                f.observe_at(json!({"type":"macack","v":"s22","op":"macline","ok":false,"why":"changed","n":1}),f.now.wall);
            }
            assert!(f.controls.book_status().contains("Not saved"));
            assert!(f.taps.try_recv().is_err());
            m["ack"] = json!(1);
            m["note"] = json!("changed");
            report(&mut f, &mut m);
            assert!(f.controls.macro_capture_at(&m, f.now).is_some());
            assert!(f.controls.macro_copies(&m).is_none());
        }
    }

    #[test]
    fn field_replacement_or_loss_of_focus_cancels_a_verified_transfer() {
        for interruption in [
            json!({"type":"chatt","v":"chat43","ty":"SAY","op":"unfield"}),
            json!({"type":"chatt","v":"chat43","ty":"FIELD","field":"macline","ok":true,"op":"key"}),
            json!({"type":"interact","holder":"spells"}),
            json!({"type":"macpad","v":"s22","lost":"taken"}),
        ] {
            let (mut f, m) = open_field();
            assert!(
                f.controls
                    .start_field(&m, capture(&f, &m), "/aa".into(), f.now)
            );
            f.expect_cells(23, &[13, 39]);
            f.expect_cells(25, &[9]);
            f.expect_cells(23, &[15]);
            f.advance(seconds(1));
            f.observe_at(json!({"type":"chatt","v":"chat43","ty":"FIELD","field":"macline","ok":true,"op":"body","into":"body","len":2,"h":1554}),f.now.wall);
            f.controls.advance_book(f.now);
            f.expect_cells(25, &[9]);
            f.expect_cells(23, &[15]);
            f.advance(seconds(1));
            f.observe_at(json!({"type":"chatt","v":"chat43","ty":"FIELD","field":"macline","ok":true,"op":"body","into":"body","len":3,"h":48271}),f.now.wall);
            f.observe_at(interruption, f.now.wall);
            f.observe_at(json!({"type":"interact","holder":"macros"}), f.now.wall);
            f.controls.advance_book(f.now);
            assert!(f.controls.book_status().contains("Not saved"));
            assert!(f.taps.try_recv().is_err());
        }
    }
}

fn chat_fixture(party: bool) -> (Fixture, SystemTime) {
    chat_visit(Fixture::new(), party)
}

fn chat_visit(mut f: Fixture, party: bool) -> (Fixture, SystemTime) {
    let mut report = book_hub(false);
    let pad = &mut report["hub"]["pad"];
    for (row, index) in [
        ("qact", 6),
        ("chq", 23),
        ("chr", 24),
        ("chs", 25),
        ("chcmd", 26),
    ] {
        pad["rows"][row] = json!(index);
        pad["sizes"][row] = json!(if row == "chcmd" { 12 } else { 40 });
    }
    f.observe(report);
    f.observe(
        json!({"type":"chat","chat":{"s":1,"v":"chat43","can":{"party":party,"raid":false}}}),
    );
    f.controls.book_page(Some(book::Page::Chat));
    f.controls.advance_book(f.now);
    f.expect_cells(6, &[14]);
    let capture = f.now.wall;
    f.advance(seconds(1));
    f.observe(json!({"type":"guestack","id":"chat","op":"hold","ok":true}));
    f.observe(json!({"type":"interact","holder":"pad:chat"}));
    (f, capture)
}

impl Fixture {
    fn chat_ack(&mut self, ty: &str, op: &str, n: u32, len: u32, h: u32, body: &str) {
        let (row, col) = match op {
            "clear" => ("chq", 13),
            "body" => ("chcmd", 4),
            "send" => (
                "chcmd",
                match ty {
                    "SAY" => 5,
                    "PARTY" => 6,
                    "RAID" => 7,
                    "GUILD" => 8,
                    "YELL" => 9,
                    _ => unreachable!(),
                },
            ),
            _ => unreachable!(),
        };
        let mut doc = json!({"type":"chatt","v":"chat43","ty":ty,"into":"body","row":row,
            "op":op,"col":col,"n":n,"ok":true,"len":len,"h":h});
        if op == "body" {
            doc["checked"] = json!({"body":body,"target":"","group":ty});
        }
        self.advance(seconds(1));
        self.observe(doc);
        self.controls.tick_at(true, self.now);
    }
}

#[test]
fn chat_sends_only_after_checking_the_addon_buffer_and_waits_for_confirmation() {
    use book::chat::Channel::*;
    for (channel, ty, column) in [(Say, "SAY", 16), (Party, "PARTY", 17)] {
        let (mut f, capture) = chat_fixture(channel == Party);
        assert!(f.taps.try_recv().is_err());
        f.controls
            .submit_chat_at(capture, channel.clone(), "Hi!".into(), f.now)
            .unwrap();
        f.expect_cells(23, &[column, 15, 13]);
        f.chat_ack(ty, "clear", 2, 0, 0, "");
        f.expect_cells(24, &[24]);
        f.expect_cells(25, &[17]);
        f.expect_cells(23, &[25]);
        f.expect_cells(26, &[4]);
        assert!(f.taps.try_recv().is_err());
        f.chat_ack(ty, "body", 6, 3, 72480, "Hi!");
        f.expect_cells(26, &[if channel == Say { 5 } else { 6 }]);
        assert!(f.controls.take_chat_result().is_none());
        assert!(
            f.controls
                .submit_chat_at(capture, channel.clone(), "Hi!".into(), f.now)
                .is_err()
        );
        f.chat_ack(ty, "send", 7, 0, 0, "");
        assert_eq!(
            f.controls.take_chat_result(),
            Some(Ok((channel, "Hi!".into())))
        );
        f.controls.book_page_at(None, f.now.steady);
        f.controls.tick_at(true, f.now);
        f.expect_cells(6, &[15]);
        assert!(f.taps.try_recv().is_err());
    }
}

#[test]
fn chat_rejects_stale_capture_and_unsafe_text_and_never_retargets_a_send() {
    use book::chat::Channel::*;
    let (mut f, capture) = chat_fixture(true);
    for body in ["", " /dance", "x\nhi", "x|y", &"é".repeat(128)] {
        assert!(
            f.controls
                .submit_chat_at(capture, Party, body.into(), f.now)
                .is_err()
        );
    }
    assert!(
        f.controls
            .submit_chat_at(capture - seconds(1), Party, "Hi".into(), f.now)
            .is_err()
    );
    assert!(
        f.controls
            .submit_chat_at(capture, Raid, "Hi".into(), f.now)
            .is_err()
    );
    assert!(f.taps.try_recv().is_err());
    f.controls
        .submit_chat_at(capture, Party, "é".into(), f.now)
        .unwrap();
    f.expect_cells(23, &[17, 15, 13]);
    f.chat_ack("PARTY", "clear", 2, 0, 0, "");
    f.expect_cells(26, &[3]);
    f.expect_cells(23, &[27]);
    f.expect_cells(26, &[2]);
    f.expect_cells(24, &[25]);
    f.expect_cells(26, &[4]);
    f.observe(
        json!({"type":"chat","chat":{"s":1,"v":"chat43","can":{"party":false,"raid":false}}}),
    );
    f.chat_ack("PARTY", "body", 7, 2, 6214, "é");
    assert!(f.taps.try_recv().is_err());
    assert!(f.controls.take_chat_result().unwrap().is_err());
}

#[test]
fn chat_never_commits_a_dropped_letter_wrong_destination_or_lost_visit() {
    use book::chat::Channel::Party;
    for (ty, hash, lost, body) in [
        ("PARTY", 1, false, "g"),
        ("SAY", 3296, false, "gg"),
        ("FIELD", 3296, false, "gg"),
        ("PARTY", 3296, true, "gg"),
        ("PARTY", 3296, false, "hH"),
    ] {
        let (mut f, capture) = chat_fixture(true);
        f.controls
            .submit_chat_at(capture, Party, "gg".into(), f.now)
            .unwrap();
        f.expect_cells(23, &[17, 15, 13]);
        f.chat_ack("PARTY", "clear", 2, 0, 0, "");
        f.expect_cells(25, &[15]);
        f.advance(COOLDOWN);
        f.controls.tick_at(true, f.now);
        f.expect_cells(25, &[15]);
        f.expect_cells(26, &[4]);
        if lost {
            f.observe(json!({"type":"interact","holder":"npc"}));
        }
        f.chat_ack(ty, "body", 5, 2, hash, body);
        assert!(f.controls.take_chat_result().unwrap().is_err());
        assert!(f.taps.try_recv().is_err());
    }
}

#[test]
fn chat_reports_interrupted_sends_and_rejects_a_channel_change_after_verification() {
    use book::chat::Channel::Party;
    for interruption in [
        "log reset",
        "channel change",
        "focus loss",
        "expired",
        "borrowed field",
    ] {
        let (mut f, capture) = chat_fixture(true);
        f.controls
            .submit_chat_at(capture, Party, "Hi!".into(), f.now)
            .unwrap();
        f.expect_cells(23, &[17, 15, 13]);
        let channel = |ty| json!({"type":"chatq","v":"chat43","ty":ty,"op":"type","ok":true});
        f.observe_at(channel("PARTY"), f.now.wall);
        f.chat_ack("PARTY", "clear", 2, 0, 0, "");
        f.expect_cells(24, &[24]);
        f.expect_cells(25, &[17]);
        f.expect_cells(23, &[25]);
        f.expect_cells(26, &[4]);
        f.advance(seconds(1));
        f.observe(
            json!({"type":"chatt","v":"chat43","ty":"PARTY","into":"body","row":"chcmd",
            "op":"body","col":4,"n":6,"ok":true,"len":3,"h":72480,
            "checked":{"body":"Hi!","target":"","group":"PARTY"}}),
        );
        match interruption {
            "log reset" => {
                f.controls.invalidate_log();
                f.controls.reset_log();
            }
            "channel change" => f.observe(channel("SAY")),
            "focus loss" => f.controls.cancel_chat(),
            "expired" => f.advance(POST_TIME),
            "borrowed field" => f.observe_at(
                json!({"type":"chatt","v":"chat43","ty":"FIELD","field":"macline","ok":true,
                "op":"field","n":7}),
                f.now.wall,
            ),
            _ => unreachable!(),
        }
        f.controls.tick_at(true, f.now);
        assert!(f.controls.take_chat_result().unwrap().is_err());
        assert!(f.controls.take_chat_result().is_none());
        assert!(f.taps.try_recv().is_err());
    }
}

#[test]
fn chat_checks_the_exact_whisper_name_and_joined_channel_before_send() {
    use book::chat::Channel::{Named, Whisper};
    let channels = |id, name| {
        json!({"type":"chat","chat":{"s":1,"v":"chat43",
            "can":{"party":false,"raid":false,"chans":[{"i":id,"n":name}]}}})
    };
    for (channel, ty, type_col, send_col, keys, target, hash, name) in [
        (
            Whisper("Bo".into()),
            "WHISPER",
            22,
            10,
            vec![(24, 18), (25, 23)],
            "Bo",
            2157,
            None,
        ),
        (
            Named("Trade".into()),
            "CHANNEL",
            11,
            11,
            vec![(24, 5)],
            "5",
            53,
            Some("Trade - City"),
        ),
    ] {
        for failure in ["target buffer", "exact recipient", "late", "legacy", "none"] {
            let (mut f, capture) = chat_fixture(false);
            f.observe(channels(2, "Trade - City"));
            f.observe(channels(5, "Trade - City"));
            f.controls
                .submit_chat_at(capture, channel.clone(), "Hi!".into(), f.now)
                .unwrap();
            f.expect_cells(23, &[type_col, 15, 13]);
            f.chat_ack(ty, "clear", 2, 0, 0, "");
            f.expect_cells(23, &[14, 13]);
            for &(row, col) in &keys {
                f.expect_cells(row, &[col]);
            }
            f.expect_cells(23, &[15]);
            let ack = |row, col, n, op, len, h, th| {
                json!({"type":"chatt","v":"chat43","ty":ty,"into":"body","row":row,
                    "op":op,"col":col,"n":n,"ok":true,"len":len,"h":h,"tlen":keys.len(),"th":th})
            };
            f.advance(seconds(1));
            f.observe(ack(
                "chq",
                15,
                7,
                "body",
                0,
                0,
                if failure == "target buffer" { 0 } else { hash },
            ));
            f.controls.tick_at(true, f.now);
            if failure != "target buffer" {
                f.expect_cells(24, &[24]);
                f.expect_cells(25, &[17]);
                f.expect_cells(23, &[25]);
                f.expect_cells(26, &[4]);
                let mut proof = ack("chcmd", 4, 11, "body", 3, 72480, hash);
                if failure != "legacy" {
                    proof["checked"] = json!({"body":"Hi!","group":"SAY","target":target});
                    if let Some(name) = name {
                        proof["checked"]["channelName"] = json!(name);
                    }
                }
                if failure == "exact recipient" {
                    if name.is_some() {
                        proof["checked"]["channelName"] = json!("Trade - Other City");
                    } else {
                        proof["checked"]["target"] = json!("CP");
                    }
                }
                f.advance(seconds(1));
                f.observe(proof);
                if failure == "late" {
                    if name.is_some() {
                        f.observe(channels(3, "Trade - City"));
                    } else {
                        f.observe(ack("chq", 14, 12, "tgt", 3, 72480, 0));
                    }
                }
                f.controls.tick_at(true, f.now);
            }
            if failure == "none" {
                f.expect_cells(26, &[send_col]);
                f.advance(seconds(1));
                f.observe(ack("chcmd", send_col, 12, "send", 0, 0, hash));
                assert_eq!(
                    f.controls.take_chat_result(),
                    Some(Ok((channel.clone(), "Hi!".into())))
                );
            } else {
                assert!(
                    f.controls.take_chat_result().unwrap().is_err(),
                    "{channel:?} {failure}"
                );
            }
            assert!(f.taps.try_recv().is_err());
        }
    }
}

#[test]
fn chat_menu_whispers_require_explicit_target_selection_and_a_fresh_send() {
    use crate::rooms::chat::{Menu, Message, State};
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let mut fixture = Fixture::starting(UNIX_EPOCH + seconds(now.as_secs() - 4));
    fixture.now.steady -= seconds(2);
    let (mut f, capture) = chat_visit(fixture, false);
    assert_eq!(f.controls.chat_capture(), Some(capture));
    let mut state = State::default();
    let channel = book::chat::Channel::Whisper("Scout-Hills".into());
    let body = "Ready".to_owned();
    state.whisper("Scout-Hills");
    let mut update = |message| {
        let _ = state.update(message, Some(&mut f.controls), Default::default());
    };
    update(Message::Phrase("Ready"));
    update(Message::Send(capture, channel.clone(), body.clone()));
    update(Message::Menu(Menu::Send));
    update(Message::Target(Menu::Send, channel.clone()));
    update(Message::Send(
        capture,
        channel.clone(),
        "Stale draft".into(),
    ));
    update(Message::Clear);
    update(Message::Phrase("thankyou"));
    update(Message::Send(capture, channel.clone(), "thankyou".into()));
    assert!(f.taps.try_recv().is_err());
    let _ = state.update(
        Message::Send(capture, channel, "thank you".into()),
        Some(&mut f.controls),
        Default::default(),
    );
    f.expect_cells(23, &[22, 15, 13]);
}

mod social {
    use super::*;
    use crate::world::social::{Action, Id, Selection, Tab};

    fn session(tab: Tab, part: Value) -> (Fixture, Value) {
        let mut f = Fixture::starting(SystemTime::now() - seconds(4));
        f.now.steady -= seconds(2);
        let mut report = hub();
        let pad = &mut report["hub"]["pad"];
        pad["popupTop"] = json!(120);
        pad["rows"] = json!({"spick":44,"sact":45});
        pad["sizes"] = json!({"spick":40,"sact":40});
        let mut doc = json!({"me":{"view":tab.part(),"rows":true,"n":"Me","pad":pad,"sys":{"recentAllies":true,"titleFriends":true},
            "codes":{"invite":0,"addfriend":5,"ignore":7,"gremove":10,"vreq":24,"vallies":25,"accept":26,"decline":31,"swdn":34,"swup":35}}});
        doc[tab.part()] = part;
        f.observe(report);
        for key in ["me", tab.part()] {
            f.observe(json!({"type":"social","v":"so17","k":key,"s":doc[key]}));
        }
        (f, doc)
    }

    impl Fixture {
        fn select(&mut self, doc: &Value, sel: &Selection) {
            self.controls.select_social();
            self.controls
                .advance_social_at(doc, sel.tab, Some(sel), self.now);
        }

        fn expect_cell_and_advance(&mut self, row: u32, col: u32) {
            self.expect_cell(row, col);
            self.advance(COOLDOWN);
        }

        fn ack(&mut self, mut ack: Value) {
            ack["type"] = json!("socialack");
            ack["v"] = json!("so17");
            ack["ok"] = json!(true);
            self.observe_at(ack, self.now.wall);
        }
    }

    #[test]
    fn request_actions_need_the_current_anonymous_pick_and_consume_it_once() {
        for (action, col) in [(Action::Accept, 26), (Action::Decline, 31)] {
            let (mut f, doc) = session(
                Tab::Requests,
                json!({"list":[{"slot":0,"rk":7},{"slot":1,"rk":8}]}),
            );
            let sel = Selection {
                tab: Tab::Requests,
                id: Id::Request(8),
            };
            for ack in [
                json!({"op":"pick","k":"requests","col":1,"rk":7}),
                json!({"op":"pick","k":"allies","col":1,"rk":8}),
                json!({"op":"pick","k":"requests","col":0,"rk":8}),
            ] {
                f.select(&doc, &sel);
                f.expect_cell_and_advance(44, 1);
                f.ack(ack);
                assert!(f.controls.social_pick().is_none());
            }
            f.select(&doc, &sel);
            f.expect_cell_and_advance(44, 1);
            f.ack(json!({"op":"pick","k":"requests","col":1,"rk":8}));
            let pick = f.controls.social_pick().unwrap().clone();
            assert!(f.taps.try_recv().is_err());
            f.controls
                .social_action_at(&doc, &pick, Action::Invite, f.now);
            f.controls.social_action_at(&doc, &pick, action, f.now);
            f.expect_cell_and_advance(45, col);
            f.controls.social_action_at(&doc, &pick, action, f.now);
            assert!(f.controls.pending.is_none());
        }
    }

    #[test]
    fn a_slide_waits_for_the_new_window_and_never_sends_a_game_action() {
        let members = |base: usize| {
            let list: Vec<_> = (0..71)
                .map(|i| {
                    let mut x = json!({"n":format!("Scout{i}")});
                    if (base..base + 40).contains(&i) {
                        x["slot"] = json!(i - base);
                    }
                    x
                })
                .collect();
            json!({"inGuild":true,"list":list,"sn":71,"sb":base,"can":{"remove":true}})
        };
        let (mut f, mut doc) = session(Tab::Guild, members(0));
        let sel = Selection {
            tab: Tab::Guild,
            id: Id::Player("Scout70".into()),
        };
        f.select(&doc, &sel);
        for base in [20, 40] {
            f.expect_cell_and_advance(45, 34);
            doc["guild"] = members(base);
            f.observe_at(
                json!({"type":"social","v":"so17","k":"guild","s":doc["guild"]}),
                f.now.wall,
            );
            f.controls
                .advance_social_at(&doc, sel.tab, Some(&sel), f.now);
            assert!(f.controls.pending.is_none());
            f.ack(json!({"op":"slots","k":"guild","sb":base,"was":base-20}));
            f.controls
                .advance_social_at(&doc, sel.tab, Some(&sel), f.now);
        }
        f.expect_cell_and_advance(44, 30);
        f.ack(json!({"op":"pick","k":"guild","n":"Scout70","col":30}));
        let pick = f.controls.social_pick().unwrap().clone();
        f.ack(json!({"op":"slots","k":"guild","sb":20,"was":40}));
        f.controls
            .social_action_at(&doc, &pick, Action::Remove, f.now);
        assert!(f.controls.pending.is_none());
        f.select(
            &doc,
            &Selection {
                tab: Tab::Guild,
                id: Id::Player("Scout0".into()),
            },
        );
        f.expect_cell_and_advance(45, 35);
    }

    #[test]
    fn ally_actions_recheck_the_live_view_identity_geometry_and_session() {
        for (action, col) in [
            (Action::Invite, 0),
            (Action::AddFriend, 5),
            (Action::Ignore, 7),
        ] {
            let (mut f, mut doc) = session(
                Tab::Allies,
                json!({"ready":true,"on":true,"list":[{"n":"Scout-Field","slot":5,"on":true}]}),
            );
            let sel = Selection {
                tab: Tab::Allies,
                id: Id::Player("Scout-Field".into()),
            };
            f.select(&doc, &sel);
            f.expect_cell_and_advance(44, 5);
            f.ack(json!({"op":"pick","k":"allies","col":5,"n":"Scout-Field"}));
            let pick = f.controls.social_pick().unwrap().clone();
            for path in [
                "/me/view",
                "/me/rows",
                "/me/pad/pw",
                "/me/sys/recentAllies",
                "/allies/list/0/n",
                "/allies/list/0/slot",
                "/allies/ready",
            ] {
                let value = doc.pointer_mut(path).unwrap().take();
                f.controls.social_action_at(&doc, &pick, action, f.now);
                assert!(f.controls.pending.is_none(), "{path}");
                *doc.pointer_mut(path).unwrap() = value;
            }
            f.controls.social_action_at(&doc, &pick, action, f.now);
            f.expect_cell_and_advance(45, col);
            f.select(&doc, &sel);
            f.expect_cell_and_advance(44, 5);
            f.ack(json!({"op":"pick","k":"allies","col":5,"n":"Scout-Field"}));
            f.controls.social_action_at(&doc, &pick, action, f.now);
            assert!(
                f.controls.pending.is_none(),
                "a previous press must not reuse a later pick"
            );
            f.controls.invalidate_log();
            assert!(f.controls.social_pick().is_none());
        }
    }

    #[test]
    fn decline_requires_a_second_press_on_the_same_current_request() {
        use crate::rooms::social::{Event, State};
        let (mut f, doc) = session(
            Tab::Requests,
            json!({"list":[{"slot":0,"rk":7},{"slot":1,"rk":8}]}),
        );
        let sel = Selection {
            tab: Tab::Requests,
            id: Id::Request(7),
        };
        let mut state = State::default();
        let _ = state.update(Event::Tab(sel.tab), &doc, Some(&mut f.controls));
        let _ = state.update(Event::Select(sel.clone()), &doc, Some(&mut f.controls));
        f.controls
            .advance_social_at(&doc, sel.tab, Some(&sel), f.now);
        f.expect_cell_and_advance(44, 0);
        f.ack(json!({"op":"pick","k":"requests","col":0,"rk":7}));
        let pick = f.controls.social_pick().unwrap().clone();
        let decline = Event::Act(pick.clone(), Action::Decline);
        let yes = Event::Confirm(pick.clone(), Action::Decline);
        let _ = state.update(yes.clone(), &doc, Some(&mut f.controls));
        let _ = state.update(decline.clone(), &doc, Some(&mut f.controls));
        assert!(f.controls.pending.is_none());
        assert!(state.back(Some(&mut f.controls)));
        let _ = state.update(yes.clone(), &doc, Some(&mut f.controls));
        assert!(f.controls.pending.is_none());
        let _ = state.update(decline, &doc, Some(&mut f.controls));
        // Renewing Respec's controller lease pauses delivery without changing the pick.
        f.controls.state.next = Some(Instant::now() + COOLDOWN);
        state.sync(&doc, Some(&mut f.controls));
        f.controls.state.next = None;
        let _ = state.update(yes.clone(), &doc, Some(&mut f.controls));
        f.expect_cell_and_advance(45, 31);
        let _ = state.update(yes, &doc, Some(&mut f.controls));
        assert!(f.controls.pending.is_none());
    }

    #[test]
    fn view_before_pick_and_no_replay_from_an_old_or_replaced_list() {
        let (mut f, mut doc) = session(Tab::Friends, json!({"list":[]}));
        let sel = Selection {
            tab: Tab::Requests,
            id: Id::Request(33),
        };
        f.select(&doc, &sel);
        f.expect_cell_and_advance(45, 24);
        f.ack(json!({"op":"view","k":"requests"}));
        doc["me"]["view"] = json!("requests");
        doc["requests"] = json!({"list":[{"slot":0,"rk":33}]});
        for key in ["me", "requests"] {
            f.observe_at(
                json!({"type":"social","v":"so17","k":key,"s":doc[key]}),
                f.now.wall,
            );
        }
        f.controls
            .advance_social_at(&doc, sel.tab, Some(&sel), f.now);
        f.expect_cell_and_advance(44, 0);
        let ack = json!({"type":"socialack","op":"pick","v":"so17","ok":true,"k":"requests","rk":33,"col":0});
        f.observe(ack.clone());
        assert!(f.controls.social_pick().is_none());
        f.select(&doc, &sel);
        f.expect_cell_and_advance(44, 0);
        f.observe_at(ack, f.now.wall);
        let pick = f.controls.social_pick().unwrap().clone();
        f.observe_at(
            json!({"type":"social","v":"so17","k":"requests","s":{"list":[{"slot":0,"rk":34}]}}),
            f.now.wall,
        );
        f.controls
            .social_action_at(&doc, &pick, Action::Accept, f.now);
        assert!(f.controls.pending.is_none());
    }

    #[test]
    fn battle_net_needs_both_tag_and_current_character() {
        let (mut f, doc) = session(
            Tab::Friends,
            json!({"bn":[{"tag":"Beacon","on":true,"char":"Mage","realm":"Field","slot":0}]}),
        );
        let sel = Selection {
            tab: Tab::Friends,
            id: Id::BattleNet {
                tag: "Beacon".into(),
                character: Some("Mage-Field".into()),
            },
        };
        for (tag, n) in [
            ("Wrong", "Mage-Field"),
            ("Beacon", "Other-Field"),
            ("Beacon", "Mage-Field"),
        ] {
            f.select(&doc, &sel);
            f.expect_cell_and_advance(44, 0);
            f.ack(json!({"op":"pick","k":"friends","col":0,"n":n,"tag":tag}));
            assert_eq!(
                f.controls.social_pick().is_some(),
                tag == "Beacon" && n == "Mage-Field"
            );
        }
        let pick = f.controls.social_pick().unwrap().clone();
        f.advance(seconds(116));
        f.controls
            .social_action_at(&doc, &pick, Action::Invite, f.now);
        assert!(f.controls.pending.is_none());
    }

    #[test]
    fn a_character_switch_invalidates_the_request_even_when_the_row_number_repeats() {
        let (mut f, mut doc) = session(Tab::Requests, json!({"list":[{"slot":0,"rk":7}]}));
        let sel = Selection {
            tab: Tab::Requests,
            id: Id::Request(7),
        };
        f.select(&doc, &sel);
        f.expect_cell_and_advance(44, 0);
        f.ack(json!({"op":"pick","k":"requests","col":0,"rk":7}));
        let pick = f.controls.social_pick().unwrap().clone();
        doc["me"]["n"] = json!("Other");
        f.observe_at(
            json!({"type":"social","v":"so17","k":"me","s":doc["me"]}),
            f.now.wall,
        );
        f.controls
            .social_action_at(&doc, &pick, Action::Accept, f.now);
        assert!(f.controls.pending.is_none());
        assert!(f.controls.social_pick().is_none());
    }
}

#[test]
fn interact_first_a_follows_the_overlay_and_never_disables_an_addon() {
    use interact::Action::Answer;
    let mut f = Fixture::new();
    let hub = book_hub(false);
    f.observe(hub.clone());
    let mut dialogs = json!({"type":"dialogs","dv":"d37","mode":true,"touch":true,"pad":hub["hub"]["pad"],
        "list":[{"i":1,"which":"INVITE","text":"Invite","fkey":"PADBACK","buttons":[{"k":1,"label":"Join"}]},
        {"i":2,"which":"RECOVER_CORPSE","text":"Resurrect now?","padAB":true,"focus":true,
        "cells":{"b1":6},"buttons":[{"k":1,"label":"Accept","key":"PAD1","on":true}]}]});
    f.observe(dialogs.clone());
    let docs = room_docs(&[dialogs.clone()]);
    let active = docs.dialog().unwrap();
    assert_eq!(active.text.as_deref(), Some("Resurrect now?"));
    assert_eq!(active.answer("PAD1"), Some(1));
    assert!(f.taps.try_recv().is_err());
    f.controls.interact_at(&docs, Answer(1), f.now).unwrap();
    f.expect_cells(9, &[6]);
    dialogs["list"][1] = json!({"i":2,"which":"ADDON_ACTION_BLOCKED","focus":true,"guard":true,"safe":2,"never":1,
        "cells":{"b1":6,"b2":7},"buttons":[{"k":1,"label":"Disable"},{"k":2,"label":"Ignore","key":"PAD1"}]});
    f.observe(dialogs.clone());
    let docs = room_docs(&[dialogs.clone()]);
    assert_eq!(docs.dialog().unwrap().answer("PAD1"), Some(2));
    assert_eq!(docs.dialog().unwrap().answer("PAD2"), Some(2));
    assert!(f.controls.interact_at(&docs, Answer(1), f.now).is_err());
    f.controls.interact_at(&docs, Answer(2), f.now).unwrap();
    f.expect_cells(9, &[7]);
    dialogs["list"][1]["top"] = json!("text");
    let docs = room_docs(&[dialogs.clone()]);
    assert_eq!(docs.dialog().unwrap().answer("PAD1"), None);
    dialogs["list"][0]["roll"] = json!(87);
    assert!(room_docs(&[dialogs]).dialog().is_none());
}

#[test]
fn interact_blocks_delays_wrong_cells_and_interrupted_geometry() {
    use interact::Action::Answer;
    let mut f = Fixture::new();
    let hub = book_hub(false);
    f.observe(hub.clone());
    let mut doc = json!({"type":"dialogs","dv":"d37","mode":true,"touch":true,"pad":hub["hub"]["pad"],
        "list":[{"i":1,"which":"DEATH","focus":true,"delay":2,"cells":{"b1":0},"buttons":[{"k":1,"key":"PAD1","label":"Release Spirit"}]}]});
    f.observe(doc.clone());
    let docs = room_docs(&[doc.clone()]);
    assert_eq!(docs.dialog().unwrap().answer("PAD1"), None);
    assert!(f.controls.interact_at(&docs, Answer(1), f.now).is_err());
    doc["list"][0]["delay"] = json!(0);
    doc["list"][0]["cells"]["b1"] = json!(24);
    f.observe(doc.clone());
    assert!(
        f.controls
            .interact_at(&room_docs(&[doc.clone()]), Answer(1), f.now)
            .is_err()
    );
    doc["list"][0]["cells"]["b1"] = json!(0);
    doc["pad"]["x"] = json!(100);
    f.observe(doc.clone());
    let docs = room_docs(&[doc.clone()]);
    assert!(f.controls.interact_at(&docs, Answer(1), f.now).is_err());
    f.controls.invalidate_log();
    f.observe(hub);
    assert!(f.controls.interact_at(&docs, Answer(1), f.now).is_err());
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn interact_only_posts_the_current_advertised_stack_or_quest() {
    use crate::world::interact::Target;
    use interact::Action::{Finish, Look};
    let mut f = Fixture::new();
    let mut hub = book_hub(false);
    for (name, idx) in [("isell", 28), ("iqty", 29), ("ipick", 7), ("iact", 8)] {
        hub["hub"]["pad"]["rows"][name] = json!(idx);
        hub["hub"]["pad"]["sizes"][name] = json!(40);
    }
    f.observe(hub.clone());
    let mut doc = json!({"type":"interact","iv":"i193","mode":true,"holder":"npc","nav":{"on":true,"cur":"bag 0 3 101"},"pad":hub["hub"]["pad"],
     "craft":{"k":1,"space":{"delete":true,"bags":[{"bag":0,"items":[{"bag":0,"slot":3,"id":101,"count":4,"quality":1}]}],
     "cells":{"0":{"look":5,"del":9}},"confirm":{"key":"bag 0 3 101","token":4,"cell":11},"act":{"back":3}}}});
    let target = Target::Item {
        bag: 0,
        slot: 3,
        id: 101,
    };
    f.observe(doc.clone());
    let docs = room_docs(&[doc.clone()]);
    f.controls.interact_at(&docs, Look(target), f.now).unwrap();
    f.expect_cells(29, &[2]);
    f.expect_cells(7, &[5]);
    f.controls
        .interact_at(&docs, Finish(target), f.now)
        .unwrap();
    f.expect_cells(28, &[11]);
    doc["craft"]["space"]["bags"][0]["items"][0]["id"] = json!(102);
    f.observe(doc.clone());
    assert!(
        f.controls
            .interact_at(&room_docs(&[doc]), Finish(target), f.now)
            .is_err()
    );
    let mut quest = json!({"type":"interact","iv":"i194","mode":true,"holder":"npc","nav":{"on":true,"cur":"qfdel 12"},"pad":hub["hub"]["pad"],
        "qfull":{"k":7,"quest":{"title":"The Offer"},"list":[{"id":12,"title":"Old quest","slot":6}]}});
    f.observe(quest.clone());
    f.controls
        .interact_at(
            &room_docs(&[quest.clone()]),
            Finish(Target::Quest(12)),
            f.now,
        )
        .unwrap();
    f.expect_cells(7, &[6]);
    quest["qfull"]["wait"] = json!({"id":12});
    f.observe(quest.clone());
    assert!(
        f.controls
            .interact_at(&room_docs(&[quest]), Finish(Target::Quest(12)), f.now)
            .is_err()
    );
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn clipped_tip_renews_then_releases_and_ignores_stale_axes() {
    let mut f = Fixture::new();
    f.observe(book_hub(false));
    f.controls.tip_stick_at(false, f.now);
    assert!(f.taps.try_recv().is_err());
    f.controls.tip_stick_at(true, f.now);
    f.expect_cells(2, &[39, 38, 0, 39, 1]);
    f.observe(json!({"type":"tipstick", "y":99}));
    assert_eq!(f.controls.tip_axis(f.now.steady), 0.);
    f.observe_at(json!({"type":"tipstick", "y":70}), f.now.wall);
    assert_eq!(f.controls.tip_axis(f.now.steady), 0.7);
    f.advance(seconds(3));
    f.controls.tip_stick_at(true, f.now);
    assert!(f.taps.try_recv().is_err());
    f.advance(seconds(1));
    f.controls.tip_stick_at(true, f.now);
    f.expect_cells(2, &[39, 38, 0, 39, 1]);
    f.advance(seconds(1));
    f.controls.tip_stick_at(false, f.now);
    f.expect_cells(2, &[39, 38, 0, 39, 0]);
    f.observe_at(json!({"type":"tipstick", "y":99}), f.now.wall);
    assert_eq!(f.controls.tip_axis(f.now.steady), 0.);
    f.advance(seconds(2));
    f.controls.tip_stick_at(false, f.now);
    f.controls.invalidate_log();
    f.controls.tip_stick_at(true, f.now);
    assert!(f.taps.try_recv().is_err());
}

fn window_hub() -> Value {
    let mut h = hub();
    for (name, row, size) in [
        ("iact", 8, 40),
        ("iqty", 29, 40),
        ("ibuy", 27, 40),
        ("ipick", 7, 40),
        ("chq", 23, 40),
        ("chr", 24, 40),
        ("chs", 25, 40),
        ("chcmd", 26, 8),
        ("idlg", 9, 40),
        ("itrain", 30, 3),
    ] {
        h["hub"]["pad"]["rows"][name] = json!(row);
        h["hub"]["pad"]["sizes"][name] = json!(size);
    }
    h
}

fn auction_doc() -> Value {
    json!({"type":"interact","iv":"i194","holder":"npc","nav":{"on":true,"cur":"ahrow 3"},"pad":window_hub()["hub"]["pad"],
        "auction":{"tab":"browse","ready":true,"money":80000,"qty":1,"act":{"list":7,"review":19,"back":4,"search":24,"buy":9},
        "item":{"name":"Pauldrons","id":20,"commodity":false,"rows":[{"i":3,"auction":80001,"price":14500,"count":1,"mine":false}]}}})
}

fn npc_window(doc: &Value) -> std::sync::Arc<crate::world::npc::Window> {
    crate::world::npc::Window::parse(doc.as_object().unwrap()).unwrap()
}

impl Fixture {
    fn expect_cell(&mut self, row: u32, col: u32) {
        let x = 360. + f64::from(col) * 6.;
        let y = 12. + f64::from(row) * 2.;
        assert_eq!(coordinates(&self.receive()), (x, y, x + 6., y + 2.));
    }
}

#[test]
fn auction_review_and_confirmation_are_separate_current_user_presses() {
    use npc::Action::*;
    let mut f = Fixture::new();
    let mut doc = auction_doc();
    f.observe(window_hub());
    f.observe(doc.clone());
    let before = npc_window(&doc);
    assert!(f.controls.npc_at(&before, Confirm, f.now).is_err());
    f.controls.npc_at(&before, Review(Some(3)), f.now).unwrap();
    f.expect_cell(29, 2);
    f.expect_cell(8, 19);
    f.advance(seconds(1));
    assert!(f.controls.npc_at(&before, Review(Some(3)), f.now).is_err());
    doc["auction"]["buy"] =
        json!({"kind":"item","auction":80001,"row":3,"qty":1,"armed":true,"total":14500});
    let armed = npc_window(&doc);
    f.observe(doc.clone());
    assert!(f.controls.npc_at(&before, Review(Some(3)), f.now).is_err());
    assert!(f.taps.try_recv().is_err());
    f.controls.npc_at(&armed, Confirm, f.now).unwrap();
    f.expect_cell(29, 2);
    f.expect_cell(8, 7);
    f.advance(seconds(1));
    f.observe(doc.clone());
    assert!(f.controls.npc_at(&armed, Confirm, f.now).is_err());
    doc["auction"]["placing"] = json!(3);
    f.observe(doc.clone());
    assert!(
        f.controls
            .npc_at(&npc_window(&doc), Confirm, f.now)
            .is_err()
    );
    doc["auction"]["buy"] = Value::Null;
    doc["auction"]["placing"] = Value::Null;
    doc["auction"]["buyMsg"] = json!({"ok":false,"words":"Already sold"});
    doc["auction"]["item"]["rows"] = json!([]);
    f.observe(doc);
    assert!(f.controls.npc_at(&armed, Confirm, f.now).is_err());
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn auction_rejects_changed_identity_price_combat_pad_and_session() {
    use npc::Action::*;
    let mut doc = auction_doc();
    doc["auction"]["buy"] =
        json!({"kind":"item","auction":80001,"row":3,"qty":1,"armed":true,"total":14500});
    let armed = npc_window(&doc);
    let mut f = Fixture::new();
    f.observe(window_hub());
    for (field, v) in [
        ("price", json!(5000)),
        ("auction", json!(80002)),
        ("mine", json!(true)),
        ("count", json!(2)),
    ] {
        let mut changed = doc.clone();
        changed["auction"]["item"]["rows"][0][field] = v;
        f.observe(changed.clone());
        assert!(f.controls.npc_at(&armed, Confirm, f.now).is_err());
        assert!(
            f.controls
                .npc_at(&npc_window(&changed), Confirm, f.now)
                .is_err()
        );
    }
    let mut bad = doc.clone();
    bad["pad"]["x"] = json!(16);
    f.observe(bad);
    assert!(f.controls.npc_at(&armed, Confirm, f.now).is_err());
    f.observe(doc.clone());
    let mut h = window_hub();
    h["hub"]["combat"] = json!(true);
    f.observe(h);
    assert!(f.controls.npc_at(&armed, Confirm, f.now).is_err());
    f.advance(FRESH_TIME);
    f.observe(window_hub());
    assert!(f.controls.npc_at(&armed, Confirm, f.now).is_err());
    f.observe(doc);
    f.observe(json!({"type":"bye"}));
    f.observe(window_hub());
    assert!(f.controls.npc_at(&armed, Confirm, f.now).is_err());
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn auction_search_checks_the_borrowed_field_and_never_taps_chat_send() {
    let mut f = Fixture::new();
    let mut doc = auction_doc();
    doc["auction"]["item"] = Value::Null;
    doc["kbd"] = json!({"name":"ahtext","text":"","max":64,"off":6});
    f.observe(window_hub());
    f.observe(doc.clone());
    f.controls
        .npc_at(&npc_window(&doc), npc::Action::Search("aa".into()), f.now)
        .unwrap();
    f.expect_cell(23, 13);
    f.expect_cell(25, 9);
    f.advance(COOLDOWN);
    f.controls.advance_search(f.now);
    f.expect_cell(25, 9);
    f.advance(COOLDOWN);
    f.observe_at(
        json!({"type":"chatt","ok":true,"field":"ahtext","len":2,"h":0}),
        f.now.wall,
    );
    f.controls.advance_search(f.now);
    assert!(f.taps.try_recv().is_err());
    f.observe_at(
        json!({"type":"chatt","ok":true,"field":"ahtext","len":2,"h":3104}),
        f.now.wall,
    );
    f.controls.advance_search(f.now);
    f.expect_cell(8, 24);
    f.advance(seconds(1));
    f.controls.advance_search(f.now);
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn auction_search_accepts_both_chat_row_sizes_and_stops_for_a_dialog() {
    for size in [8, 12] {
        let mut f = Fixture::new();
        let mut doc = auction_doc();
        doc["auction"]["item"] = Value::Null;
        doc["kbd"] = json!({"name":"ahtext","text":"","max":64,"off":6});
        let mut hub = window_hub();
        hub["hub"]["pad"]["sizes"]["chcmd"] = json!(size);
        doc["pad"]["sizes"]["chcmd"] = json!(size);
        f.observe(hub);
        f.observe(doc.clone());
        f.controls
            .npc_at(&npc_window(&doc), npc::Action::Search("é".into()), f.now)
            .unwrap();
        for (row, column) in [(23, 13), (26, 3), (23, 27), (26, 2), (24, 25)] {
            f.expect_cell(row, column);
        }
        f.advance(COOLDOWN);
        f.observe_at(
            json!({"type":"chatt","ok":true,"field":"ahtext","len":2,"h":6214}),
            f.now.wall,
        );
        f.observe(bank_dialog());
        f.controls.advance_search(f.now);
        assert!(f.taps.try_recv().is_err());
    }
}

fn bank_doc() -> Value {
    json!({"type":"interact","iv":"i193","pad":window_hub()["hub"]["pad"],
    "bank":{"money":90000,"cost":50000,"buy":true,"tabs":[{"id":6,"name":"Tab 1"}],"maxTabs":6,"page":1,"bag":6,
    "act":{"buy":8,"box":4},"slots":[{"id":107,"bag":6,"slot":3,"count":1}],"cells":{"6":{"go":36}}}})
}

fn bank_dialog() -> Value {
    json!({"type":"dialogs","dv":"d37","touch":true,"pad":window_hub()["hub"]["pad"],
        "list":[{"i":2,"which":"CONFIRM_BUY_BANK_TAB","text":"Buy a bank tab for 5 gold?",
        "buttons":[{"k":1,"on":true,"label":"Yes"},{"k":2,"on":true,"label":"No"}],"cells":{"b1":6,"b2":7}}]})
}

fn bank_answer(doc: &Value, k: i64) -> npc::Action {
    let d = crate::world::Dialogs::parse(doc.as_object().unwrap()).unwrap();
    npc::Action::Answer(Box::new(d.list.into_iter().next().unwrap()), k)
}

#[test]
fn bank_purchase_and_native_yes_require_separate_current_presses() {
    use npc::Action::*;
    let mut f = Fixture::new();
    f.observe(window_hub());
    f.observe(bank_doc());
    let w = npc_window(&bank_doc());
    let d = bank_dialog();
    f.controls.npc_at(&w, PurchaseTab, f.now).unwrap();
    f.expect_cell(30, 2);
    f.advance(seconds(1));
    f.observe(bank_doc());
    assert!(f.controls.npc_at(&w, PurchaseTab, f.now).is_err());
    assert!(f.controls.npc_at(&w, bank_answer(&d, 1), f.now).is_err());
    f.observe_at(d.clone(), f.now.wall);
    f.controls.tick_at(true, f.now);
    assert!(f.taps.try_recv().is_err());
    f.controls.npc_at(&w, bank_answer(&d, 1), f.now).unwrap();
    f.expect_cell(9, 6);
    f.advance(seconds(1));
    f.observe(d.clone());
    assert!(f.controls.npc_at(&w, bank_answer(&d, 1), f.now).is_err());
    assert!(f.controls.npc_at(&w, PurchaseTab, f.now).is_err());
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn focused_bank_dialog_requires_the_same_armed_purchase_as_the_bank_room() {
    let mut f = Fixture::new();
    let bank = bank_doc();
    let mut dialog = bank_dialog();
    dialog["mode"] = json!(true);
    dialog["list"][0]["focus"] = json!(true);
    let docs = room_docs(&[bank.clone(), dialog.clone()]);
    let answer = interact::Action::Answer(1);
    f.observe(window_hub());
    f.observe(bank.clone());
    f.observe(dialog.clone());
    assert!(f.controls.interact_at(&docs, answer, f.now).is_err());
    assert!(f.taps.try_recv().is_err());

    f.advance(seconds(1));
    f.observe(json!({"type":"dialogs","list":[]}));
    f.observe(bank.clone());
    f.controls
        .npc_at(&npc_window(&bank), npc::Action::PurchaseTab, f.now)
        .unwrap();
    f.expect_cell(30, 2);
    f.advance(seconds(1));
    f.observe(dialog);
    f.controls.interact_at(&docs, answer, f.now).unwrap();
    f.expect_cell(9, 6);
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn bank_blocks_unarmed_unaffordable_stale_or_replaced_dialogs_and_allows_cancel() {
    use npc::Action::*;
    let mut f = Fixture::new();
    f.observe(window_hub());
    for (key, bad) in [
        ("buy", json!(false)),
        ("money", json!(49999)),
        ("acct", json!(true)),
        ("bag", json!(9)),
    ] {
        let mut doc = bank_doc();
        doc["bank"][key] = bad;
        f.observe(doc.clone());
        assert!(
            f.controls
                .npc_at(&npc_window(&doc), PurchaseTab, f.now)
                .is_err()
        );
    }
    let w = npc_window(&bank_doc());
    f.observe(bank_doc());
    f.controls.npc_at(&w, Withdraw(0), f.now).unwrap();
    f.expect_cell(29, 2);
    f.expect_cell(27, 36);
    f.advance(seconds(1));
    f.controls.npc_at(&w, PurchaseTab, f.now).unwrap();
    f.expect_cell(30, 2);
    let original = bank_dialog();
    f.advance(seconds(1));
    f.observe_at(original.clone(), f.now.wall - seconds(2));
    assert!(
        f.controls
            .npc_at(&w, bank_answer(&original, 1), f.now)
            .is_err()
    );
    for (key, bad) in [
        ("which", json!("QUIT")),
        ("guard", json!(true)),
        ("cells", json!({"b1":2})),
        ("delay", json!(1)),
    ] {
        let mut d = original.clone();
        d["list"][0][key] = bad;
        f.observe_at(d.clone(), f.now.wall);
        assert!(
            f.controls
                .npc_at(&w, bank_answer(&original, 1), f.now)
                .is_err()
        );
        assert!(f.controls.npc_at(&w, bank_answer(&d, 1), f.now).is_err());
    }
    f.observe_at(original.clone(), f.now.wall);
    f.controls
        .npc_at(&w, bank_answer(&original, 2), f.now)
        .unwrap();
    f.expect_cell(9, 7);
    assert!(f.taps.try_recv().is_err());
}

fn shop_hub() -> Value {
    let mut h = armada_pad_hub();
    h["hub"]["pad"]["rows"]["radial"] = json!(32);
    h["hub"]["pad"]["sizes"]["radial"] = json!(30);
    h
}

fn shop_doc(shown: bool) -> Value {
    json!({"type":"gwin","v":"w2","row":"radial","has":{"store":true},
        "cols":{"store":28},"shown":{"store":shown},"x":{"store":29}})
}

#[test]
fn shop_requests_current_controls_and_closes_only_its_own_visit() {
    let mut f = Fixture::new();
    f.observe(shop_hub());
    f.controls.refresh_shop_at(true, f.now);
    f.expect_cell(10, 11);
    f.advance(seconds(1));
    f.observe(shop_doc(true));
    assert!(f.controls.shop_at(true, f.now));
    assert!(!f.controls.shop_at(false, f.now));
    assert!(f.taps.try_recv().is_err());
    f.observe(shop_doc(false));
    assert!(f.controls.shop_at(true, f.now));
    f.expect_cell(32, 28);
    f.advance(seconds(1));
    f.observe(shop_doc(false));
    assert!(!f.controls.shop_at(true, f.now));
    f.observe_at(shop_doc(true), f.now.wall);
    assert!(f.controls.shop_owned());
    assert!(f.controls.shop_at(false, f.now));
    f.expect_cell(32, 29);
    f.advance(seconds(1));
    f.observe(shop_doc(true));
    assert!(!f.controls.shop_at(false, f.now));
    f.observe_at(shop_doc(false), f.now.wall);
    assert!(!f.controls.shop_owned());
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn shop_honors_refusal_combat_old_versions_wrong_cells_and_stale_reports() {
    let mut f = Fixture::new();
    f.observe(shop_hub());
    let mut off = shop_doc(false);
    off["off"] = json!({"store":"hidden"});
    off["offt"] = json!({"store":"Shop closed for maintenance"});
    assert_eq!(
        crate::world::Shop::parse(off.as_object().unwrap()),
        crate::world::Shop::Off("Shop closed for maintenance".into())
    );
    f.observe(off);
    assert!(!f.controls.shop_at(true, f.now));
    for (k, v) in [
        ("fight", json!(true)),
        ("v", json!("w1")),
        ("row", json!("pause")),
        ("cols", json!({"store":29})),
    ] {
        let mut doc = shop_doc(false);
        doc[k] = v;
        f.observe(doc);
        assert!(!f.controls.shop_at(true, f.now));
    }
    f.observe(shop_doc(false));
    let mut h = shop_hub();
    h["hub"]["combat"] = json!(true);
    f.observe(h);
    assert!(!f.controls.shop_at(true, f.now));
    f.advance(FRESH_TIME);
    f.observe(shop_hub());
    assert!(!f.controls.shop_at(true, f.now));
    f.observe(shop_doc(false));
    let mut h = shop_hub();
    h["hub"]["boot"] = json!(13);
    f.observe(h);
    assert!(!f.controls.shop_at(true, f.now));
    assert!(f.taps.try_recv().is_err());
}

fn finder_hub() -> Value {
    let mut h = window_hub();
    h["hub"]["pad"]["popupTop"] = json!(145);
    h["hub"]["pad"]["rows"]["gfl"] = json!(51);
    h["hub"]["pad"]["sizes"]["gfl"] = json!(40);
    h
}

fn finder_cat() -> Value {
    json!({"type":"gfcat","c":{"v":"g11","cats":[{"id":2,"n":"Dungeons","grp":[{"id":285,"n":"Classic"}],
        "acts":[{"id":796,"n":"Stockade","g":285},{"id":799,"n":"Deadmines","g":285}]}]}})
}

fn finder_doc() -> Value {
    json!({"type":"gf","g":{"v":"g11","pad":finder_hub()["hub"]["pad"],"on":true,"prem":true,"can":true,
        "draft":{"cat":2,"acts":[],"ticks":[{"id":796,"slot":25,"ix":0},{"id":799,"ix":23}],
        "gticks":[{"g":285,"ix":32}],"keys":{"c2":0,"lp":9,"q2":12,"q3":13,"x2":17,"x3":18}}}})
}

impl Fixture {
    fn finder(&self, g: &Value, target: finder::Target) -> Option<finder::Intent> {
        self.controls.finder_intent_at(
            &finder_cat()["c"]["cats"][0],
            &g["g"]["draft"],
            target,
            self.now,
        )
    }
}

#[test]
fn finder_starts_a_draft_and_ticks_direct_paged_and_group_rows() {
    use finder::Target::*;
    let mut f = Fixture::new();
    f.observe(finder_hub());
    f.observe(finder_cat());
    let mut doc = finder_doc();
    doc["g"]["draft"]["cat"] = Value::Null;
    f.observe(doc.clone());
    assert!(f.finder(&doc, Activity(799)).is_none());
    f.controls
        .finder_at(f.finder(&doc, Dungeons).unwrap(), f.now);
    f.expect_cell(51, 0);
    f.advance(seconds(1));
    doc["g"]["draft"]["cat"] = json!(2);
    f.observe_at(doc.clone(), f.now.wall);
    assert!(f.finder(&doc, Dungeons).is_none());
    for (target, cols, acts) in [
        (Activity(796), vec![25], json!([796])),
        (Activity(799), vec![12, 18], json!([796, 799])),
        (Group(285), vec![13, 17], json!([])),
    ] {
        let intent = f.finder(&doc, target).unwrap();
        f.controls.finder_at(intent.clone(), f.now);
        for col in cols {
            f.expect_cell(51, col);
        }
        f.advance(seconds(1));
        f.controls.finder_at(intent.clone(), f.now);
        assert!(f.finder(&doc, target).is_none());
        doc["g"]["draft"]["acts"] = acts;
        f.observe_at(doc.clone(), f.now.wall);
        f.controls.finder_at(intent, f.now);
        assert!(f.taps.try_recv().is_err());
    }
}

#[test]
fn finder_refuses_stale_changed_unavailable_or_malformed_ticks_and_reports_refusals() {
    use finder::Target::*;
    let mut f = Fixture::new();
    f.observe(finder_hub());
    f.observe(finder_cat());
    let doc = finder_doc();
    f.observe(doc.clone());
    let old = f.finder(&doc, Activity(799)).unwrap();
    for (path, bad) in [
        ("/g/draft/keys/q2", Value::Null),
        ("/g/draft/keys/x3", json!(9)),
        ("/g/draft/ticks/1/ix", json!(50)),
        ("/g/draft/ticks/1/ix", json!(-1)),
        ("/g/can", json!(false)),
        ("/g/pad/rows/gfl", json!(50)),
        ("/g/v", json!("g10")),
    ] {
        let mut changed = doc.clone();
        *changed.pointer_mut(path).unwrap() = bad;
        f.observe(changed.clone());
        assert!(f.finder(&changed, Activity(799)).is_none(), "{path}");
        f.controls.finder_at(old.clone(), f.now);
    }
    let mut changed = doc.clone();
    changed["g"]["draft"]["ticks"][0]["slot"] = json!(9);
    f.observe(changed.clone());
    assert!(f.finder(&changed, Activity(796)).is_none());
    changed["g"]["grp"] = json!(true);
    f.observe(changed.clone());
    assert!(f.finder(&changed, Group(285)).is_none());
    f.observe(doc.clone());
    let mut h = finder_hub();
    h["hub"]["combat"] = json!(true);
    f.observe(h);
    assert!(f.finder(&doc, Activity(799)).is_none());
    f.observe(finder_hub());
    let intent = f.finder(&doc, Activity(799)).unwrap();
    f.controls.finder_at(intent.clone(), f.now);
    f.expect_cell(51, 12);
    f.expect_cell(51, 18);
    f.advance(seconds(1));
    f.observe_at(json!({"type":"gfack","v":"g11","op":"lpick","key":"x3","ok":false,"why":"tap the tick again"}),f.now.wall);
    assert_eq!(f.controls.finder_status(), "tap the tick again");
    f.advance(FRESH_TIME);
    f.observe(finder_hub());
    f.controls.finder_at(intent, f.now);
    assert!(f.finder(&doc, Activity(799)).is_none());
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn interact_pays_the_displayed_quantity_only_when_all_costs_and_cells_are_valid() {
    use crate::world::interact::commerce::{Item, Refusal};
    use interact::Action::Submit;
    let mut f = Fixture::new();
    let mut hub = book_hub(false);
    for (name, index) in [("ibuy", 27), ("iqty", 29)] {
        hub["hub"]["pad"]["rows"][name] = json!(index);
        hub["hub"]["pad"]["sizes"][name] = json!(40);
    }
    f.observe(hub.clone());
    let mut doc = json!({"type":"interact","iv":"i194","pad":hub["hub"]["pad"],
        "merchant":{"money":40000,"qtyMax":40,"items":[{"i":2,"id":7002,"slot":11,
            "price":20000,"stack":5,"max":20,"avail":3,"ext":true,"costs":[
            {"n":10,"cur":3149,"name":"Undermine Real","have":20},
            {"n":2,"id":8888,"name":"Gold Token","have":4}]}]}});
    let item = Item::Buy { index: 2, id: 7002 };
    let action = Submit(item, 2);
    f.observe(doc.clone());
    let docs = room_docs(&[doc.clone()]);
    f.controls.interact_at(&docs, action, f.now).unwrap();
    f.expect_cells(29, &[1]);
    f.expect_cells(27, &[11]);
    for invalid in [0, 4, 41] {
        assert!(
            f.controls
                .interact_at(&docs, Submit(item, invalid), f.now)
                .is_err()
        );
    }
    let mut dialog = json!({"type":"dialogs","dv":"d37","mode":true,"touch":true,"pad":hub["hub"]["pad"],
        "list":[{"i":1,"which":"CONFIRM_PURCHASE_TOKEN_ITEM","focus":true,"buttons":[{"k":1,"label":"Yes","key":"PAD1"}]}]});
    f.observe(dialog.clone());
    let covered = room_docs(&[doc.clone(), dialog.clone()]);
    assert!(covered.dialog().is_some());
    assert!(f.controls.interact_at(&covered, action, f.now).is_err());
    dialog["list"] = json!([]);
    f.observe(dialog);
    let row = &mut doc["merchant"]["items"][0];
    row["costs"][1]["have"] = json!(3);
    let short = room_docs(&[doc.clone()]);
    let merchant = short.commerce().unwrap();
    assert_eq!(
        merchant.rows[0].refusal(2, merchant.money),
        Some(Refusal::Currency("Gold Token"))
    );
    assert!(f.controls.interact_at(&short, action, f.now).is_err());
    doc["merchant"]["items"][0]["costs"][1]["have"] = Value::Null;
    let unknown = room_docs(&[doc.clone()]);
    assert_eq!(unknown.commerce().unwrap().cell(item, 2), Some(11));
    for (pointer, replacement) in [
        ("/merchant/money", json!(39999)),
        ("/merchant/items/0/costs/0/have", json!(19)),
        ("/merchant/items/0/costs/0/n", json!(0)),
        ("/merchant/items/0/costs", json!([])),
        ("/merchant/items/0/price", Value::Null),
        ("/merchant/items/0/id", json!(7003)),
        ("/merchant/items/0/avail", json!(1)),
        ("/merchant/items/0/max", json!(9)),
        ("/merchant/items/0/slot", json!(40)),
        ("/merchant/qtyMax", json!(1)),
        ("/pad/rows/ibuy", json!(28)),
        ("/pad/sizes/iqty", json!(41)),
        ("/iv", json!("i193")),
    ] {
        let mut changed = doc.clone();
        *changed.pointer_mut(pointer).unwrap() = replacement;
        f.observe(changed.clone());
        assert!(
            f.controls
                .interact_at(&room_docs(&[changed]), action, f.now)
                .is_err(),
            "{pointer}"
        );
    }
    f.observe(doc.clone());
    f.advance(FRESH_TIME);
    f.observe(hub);
    assert!(f.controls.interact_at(&unknown, action, f.now).is_err());
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn interact_can_offer_timed_loot_but_never_confirms_a_trade() {
    use crate::world::interact::commerce::{Item, Terms};
    use interact::Action::Submit;
    let mut f = Fixture::new();
    let mut hub = book_hub(false);
    hub["hub"]["pad"]["rows"]["ibuy"] = json!(27);
    hub["hub"]["pad"]["sizes"]["ibuy"] = json!(40);
    f.observe(hub.clone());
    let mut doc = json!({"type":"interact","iv":"i194","pad":hub["hub"]["pad"],
        "trade":{"who":"Trailkeeper","bags":[{"bag":0,"s":2,"id":102,"slot":7,"lt":"12 min"},
            {"bag":0,"s":3,"id":103,"slot":8,"bound":true}]}});
    let action = Submit(
        Item::Trade {
            bag: 0,
            slot: 2,
            id: 102,
        },
        1,
    );
    f.observe(doc.clone());
    let docs = room_docs(&[doc.clone()]);
    let trade = docs.commerce().unwrap();
    assert_eq!(trade.rows.len(), 1);
    assert!(matches!(&trade.rows[0].terms, Terms::Trade {remaining: Some(t), ..} if t == "12 min"));
    f.controls.interact_at(&docs, action, f.now).unwrap();
    f.expect_cells(27, &[7]);
    for change in [
        json!({"locked":true}),
        json!({"id":104}),
        json!({"s":4}),
        json!({"bound":true}),
    ] {
        let mut updated = doc.clone();
        updated["trade"]["bags"][0]
            .as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        f.observe(updated.clone());
        assert!(
            f.controls
                .interact_at(&room_docs(&[updated]), action, f.now)
                .is_err()
        );
    }
    doc["trade"]["bags"][1] = json!({"bag":1,"s":2,"id":102,"slot":7});
    f.observe(doc.clone());
    assert!(
        f.controls
            .interact_at(&room_docs(&[doc]), action, f.now)
            .is_err()
    );
    assert!(f.taps.try_recv().is_err());
}

#[test]
fn single_screen_waits_for_support_and_renews_only_out_of_combat() {
    let mut f = Fixture::new();
    f.observe(book_hub(false));
    let report = |ss| json!({"type":"padmap","m":{"dpad":{"ss":ss}}});
    f.controls.sync_single_at(true, f.now);
    f.observe(report(0));
    f.observe(book_hub(true));
    f.controls.sync_single_at(true, f.now);
    assert!(f.controls.pending.is_none());
    f.observe(book_hub(false));
    f.controls.sync_single_at(true, f.now);
    f.expect_cells(2, &[39, 38, 0, 1]);
    f.observe(report(1));
    f.advance(seconds(599));
    f.observe(book_hub(false));
    assert!(f.controls.sync_single_at(true, f.now));
    f.advance(seconds(1));
    f.controls.sync_single_at(true, f.now);
    f.expect_cells(2, &[39, 38, 0, 1]);
    f.advance(seconds(2));
    f.controls.sync_single_at(false, f.now);
    f.expect_cells(2, &[39, 38, 0, 0]);
    f.observe(report(0));
    assert!(f.controls.sync_single_at(false, f.now));
}

#[test]
fn single_party_uses_the_shown_unit_and_advertised_pad() {
    let mut f = Fixture::new();
    let mut hub = book_hub(false);
    hub["hub"]["pad"]["rows"]["party"] = json!(12);
    hub["hub"]["pad"]["sizes"]["party"] = json!(40);
    f.observe(hub);
    f.observe(json!({"type":"padmap","m":{"dpad":{"ss":1}}}));
    let mut fields = json!({"partycfg":{"pad":{"row":"party","pick":0,"focus":12}},
        "party":{"on":true,"m":[{"u":"player"},{"u":"party4"}]}});
    let pick = |f: &mut Fixture, fields: &Value, unit, action| {
        f.controls.party_action_at(fields, unit, action, f.now)
    };
    assert!(pick(&mut f, &fields, 2, PartyAction::Pick).is_err());
    pick(&mut f, &fields, 4, PartyAction::Pick).unwrap();
    f.expect_cells(12, &[4]);
    f.advance(seconds(1));
    pick(&mut f, &fields, 4, PartyAction::Focus).unwrap();
    f.expect_cells(12, &[16]);
    f.advance(seconds(1));
    fields["partycfg"]["pad"]["focus"] = json!(13);
    assert!(pick(&mut f, &fields, 4, PartyAction::Focus).is_err());
}

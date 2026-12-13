use super::*;
use std::{path::PathBuf, thread, time::Duration};

fn key(code: Key, value: i32) -> InputEvent {
    KeyEvent::new(code, value).into()
}

fn axis(code: Axis, value: i32) -> InputEvent {
    AbsoluteAxisEvent::new(code, value).into()
}

fn stick() -> AbsInfo {
    AbsInfo::new(0, -32768, 32767, 0, 128, 0)
}

fn test_routing() -> Routing {
    Routing {
        destination: Destination::Game,
        down: AttributeSet::new(),
        blocked: AttributeSet::new(),
        axes: [(Axis::ABS_X, AxisState::new(Axis::ABS_X, stick()).unwrap())].into(),
    }
}

fn sent(route: &mut Routing, frame: &[InputEvent]) -> (Vec<InputEvent>, Vec<InputEvent>) {
    let mut game = Vec::new();
    let mut companion = Vec::new();
    route.dispatch(frame, &mut game, &mut companion);
    (game, companion)
}

#[test]
fn an_opening_frame_goes_to_the_companion_after_game_neutralizes() {
    for (first, second) in [
        (Key::BTN_START, Key::BTN_SELECT),
        (Key::BTN_SELECT, Key::BTN_START),
    ] {
        let mut route = test_routing();
        let a = key(Key::BTN_SOUTH, 1);
        let held_stick = axis(Axis::ABS_X, 20_000);
        assert_eq!(
            sent(&mut route, &[a, held_stick]),
            (vec![a, held_stick], vec![])
        );

        let b = key(Key::BTN_EAST, 1);
        let open = key(first, 1);
        assert_eq!(
            sent(&mut route, &[b, open, key(second, 1), held_stick]),
            (
                vec![key(Key::BTN_SOUTH, 0), axis(Axis::ABS_X, 0)],
                vec![open, b]
            ),
        );
        let opener_up = key(first, 0);
        assert_eq!(
            sent(
                &mut route,
                &[
                    key(first, 2),
                    key(first, 1),
                    key(second, 2),
                    key(second, 0),
                    key(Key::BTN_SOUTH, 0),
                    axis(Axis::ABS_X, 64),
                    opener_up,
                ]
            ),
            (vec![], vec![opener_up]),
        );
        assert_eq!(
            sent(&mut route, &[a, held_stick]),
            (vec![], vec![a, held_stick])
        );
        let second_press = key(second, 1);
        assert_eq!(
            sent(&mut route, &[second_press]),
            (vec![], vec![second_press])
        );
    }
}

#[test]
fn a_held_opener_needs_a_new_press() {
    let mut route = test_routing();
    route.down.insert(Key::BTN_START);
    route.block_held();
    assert_eq!(
        sent(
            &mut route,
            &[key(Key::BTN_START, 2), key(Key::BTN_START, 1)]
        ),
        (vec![], vec![])
    );
    let a = key(Key::BTN_SOUTH, 1);
    assert_eq!(
        sent(&mut route, &[key(Key::BTN_START, 0), a]),
        (vec![a], vec![])
    );
    let start = key(Key::BTN_START, 1);
    assert_eq!(
        sent(&mut route, &[start]),
        (
            vec![key(Key::BTN_SOUTH, 0), axis(Axis::ABS_X, 0)],
            vec![start]
        ),
    );
}

#[test]
fn requires_a_single_steam_pad_even_if_steam_changed_its_slot() {
    let sysfs = tempfile::tempdir().unwrap();
    let input = |number: u8, name: &str, vendor: &str, product: &str| {
        let path = sysfs.path().join(format!("input{number}"));
        fs::create_dir_all(path.join("id")).unwrap();
        fs::write(path.join("name"), format!("{name}\n")).unwrap();
        fs::write(path.join("id/vendor"), format!("{vendor}\n")).unwrap();
        fs::write(path.join("id/product"), format!("{product}\n")).unwrap();
        fs::create_dir(path.join(format!("event{number}"))).unwrap();
    };
    input(1, "Microsoft X-Box 360 pad 1 spare", "28de", "11ff");
    input(2, "Microsoft X-Box 360 pad 0", "045e", "028e");
    input(3, "Steam Keyboard", "28de", "11ff");
    input(4, "Microsoft X-Box 360 pad 0", "28de", "11fe");
    assert_eq!(
        steam_event_node(sysfs.path()).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    input(5, "Microsoft X-Box 360 pad 1", "28de", "11ff");
    assert_eq!(steam_event_node(sysfs.path()).unwrap().1, "event5");
    input(7, MIRROR_NAME, "28de", "11ff");
    assert_eq!(steam_event_node(sysfs.path()).unwrap().1, "event5");
    input(6, "Microsoft X-Box 360 pad 0", "28de", "11ff");
    assert!(steam_event_node(sysfs.path()).is_err());
}

#[test]
fn rejects_controller_with_keyboard_keys() {
    let mut source = AttributeSet::new();
    for key in [
        Key::BTN_SOUTH,
        Key::BTN_EAST,
        Key::BTN_START,
        Key::BTN_SELECT,
        Key::KEY_A,
    ] {
        source.insert(key);
    }
    assert_eq!(
        mirror_keys(Some(&source)).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}

fn own_event_node(device: &mut VirtualDevice) -> PathBuf {
    device
        .enumerate_dev_nodes_blocking()
        .unwrap()
        .map(Result::unwrap)
        .find(|node| {
            node.file_name()
                .is_some_and(|name| numbered_node(name, b"event"))
        })
        .unwrap()
}

fn open_test_device(path: &Path) -> RawDevice {
    for _ in 0..100 {
        match open_input(path) {
            Ok(device) => return device,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::PermissionDenied | io::ErrorKind::NotFound
                ) =>
            {
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("{path:?}: {error}"),
        }
    }
    open_input(path).unwrap()
}

fn controls(device: &mut RawDevice) -> Vec<(u16, u16, i32)> {
    let mut controls = Vec::new();
    loop {
        match device.fetch_events() {
            Ok(events) => controls.extend(
                events
                    .filter(|event| {
                        matches!(event.event_type(), EventType::KEY | EventType::ABSOLUTE)
                    })
                    .map(values),
            ),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return controls,
            Err(error) => panic!("{error}"),
        }
    }
}

fn values(event: InputEvent) -> (u16, u16, i32) {
    (event.event_type().0, event.code(), event.value())
}

#[test]
#[ignore = "requires access to /dev/uinput and its new evdev nodes"]
fn uinput_routes_only_the_selected_synthetic_pad() {
    let mut keys = AttributeSet::new();
    for code in [
        Key::BTN_SOUTH,
        Key::BTN_EAST,
        Key::BTN_TL,
        Key::BTN_TR,
        Key::BTN_START,
        Key::BTN_SELECT,
    ] {
        keys.insert(code);
    }
    let mut builder = VirtualDevice::builder()
        .unwrap()
        .name("Armada routing synthetic source")
        .input_id(InputId::new(BusType::BUS_USB, 0xdead, 0xa4db, 1))
        .with_keys(&keys)
        .unwrap();
    for code in [Axis::ABS_X, Axis::ABS_Y, Axis::ABS_RX, Axis::ABS_RY] {
        builder = builder
            .with_absolute_axis(&UinputAbsSetup::new(code, stick()))
            .unwrap();
    }
    for code in [Axis::ABS_Z, Axis::ABS_RZ] {
        builder = builder
            .with_absolute_axis(&UinputAbsSetup::new(code, AbsInfo::new(0, 0, 255, 0, 0, 0)))
            .unwrap();
    }
    for code in [Axis::ABS_HAT0X, Axis::ABS_HAT0Y] {
        builder = builder
            .with_absolute_axis(&UinputAbsSetup::new(code, AbsInfo::new(0, -1, 1, 0, 0, 0)))
            .unwrap();
    }
    let mut source = builder.build().unwrap();
    let source_node = own_event_node(&mut source);
    let mut witness = open_test_device(&source_node);
    let mut route = Route::from_source(open_test_device(&source_node)).unwrap();
    let mirror_node = own_event_node(&mut route.active.as_mut().unwrap().mirror);
    let mut mirror = open_test_device(&mirror_node);
    mirror.grab().unwrap();
    let mirror_id = mirror.input_id();
    assert_eq!((mirror_id.vendor(), mirror_id.product()), STEAM_ID);
    assert_eq!(mirror.name(), Some(MIRROR_NAME));
    let mirror_keys = mirror.supported_keys().unwrap();
    assert!(mirror_keys.contains(Key::BTN_START));
    assert!(mirror_keys.contains(Key::BTN_SELECT));
    assert!(mirror.supported_ff().is_none());

    let mut app = Vec::new();
    let mut dispatch = |event| app.push(values(event));
    let gameplay = [
        key(Key::BTN_SOUTH, 1),
        key(Key::BTN_TL, 1),
        key(Key::BTN_TR, 1),
        axis(Axis::ABS_X, 20_000),
        axis(Axis::ABS_Y, -21_000),
        axis(Axis::ABS_RX, -22_000),
        axis(Axis::ABS_RY, 23_000),
        axis(Axis::ABS_Z, 100),
        axis(Axis::ABS_RZ, 200),
        axis(Axis::ABS_HAT0X, 1),
        axis(Axis::ABS_HAT0Y, -1),
    ];
    source.emit(&gameplay).unwrap();
    route.poll(&mut dispatch).unwrap();
    assert_eq!(controls(&mut mirror), gameplay.map(values));
    assert!(controls(&mut witness).is_empty());
    assert!(!route.captured());

    let start = key(Key::BTN_START, 1);
    let east = key(Key::BTN_EAST, 1);
    source
        .emit(&[east, start, key(Key::BTN_SELECT, 1)])
        .unwrap();
    route.poll(&mut dispatch).unwrap();
    assert!(route.captured());
    let mut neutral = controls(&mut mirror);
    neutral.sort_unstable();
    let mut expected_neutral = gameplay.map(|event| (event.event_type().0, event.code(), 0));
    expected_neutral.sort_unstable();
    assert_eq!(neutral, expected_neutral);

    source
        .emit(&[
            key(Key::BTN_TR, 0),
            key(Key::BTN_TR, 1),
            axis(Axis::ABS_X, 22_000),
        ])
        .unwrap();
    route.release();
    route.release();
    assert!(!route.captured());
    source
        .emit(&[
            axis(Axis::ABS_X, 23_000),
            key(Key::BTN_TL, 0),
            axis(Axis::ABS_RZ, 190),
        ])
        .unwrap();
    route.poll(&mut dispatch).unwrap();
    assert!(controls(&mut mirror).is_empty());

    source
        .emit(&[
            key(Key::BTN_START, 0),
            key(Key::BTN_SELECT, 0),
            axis(Axis::ABS_X, 64),
            axis(Axis::ABS_RZ, 0),
            key(Key::BTN_EAST, 0),
        ])
        .unwrap();
    route.poll(&mut dispatch).unwrap();
    assert!(controls(&mut mirror).is_empty());
    let resumed = [
        key(Key::BTN_TL, 1),
        axis(Axis::ABS_X, 18_000),
        axis(Axis::ABS_RZ, 50),
    ];
    source.emit(&resumed).unwrap();
    route.poll(&mut dispatch).unwrap();
    assert_eq!(controls(&mut mirror), resumed.map(values));
    assert_eq!(app, [values(start), values(east), (0, 0, 0)]);

    let select = key(Key::BTN_SELECT, 1);
    source.emit(&[select]).unwrap();
    let mut reopened = Vec::new();
    route.poll(|event| reopened.push(values(event))).unwrap();
    assert_eq!(reopened, [values(select), (0, 0, 0)]);

    drop(route);
    witness.grab().unwrap();
    let source_only = key(Key::BTN_SOUTH, 0);
    source.emit(&[source_only]).unwrap();
    assert_eq!(controls(&mut witness), [values(source_only)]);
    assert!(!mirror_node.exists());

    witness.ungrab().unwrap();
    let mut route = Route::from_source(open_test_device(&source_node)).unwrap();
    drop(source);
    assert!(
        route
            .poll(|_| panic!("disconnected route emits input"))
            .is_err()
    );
    assert!(route.active.is_none());
}

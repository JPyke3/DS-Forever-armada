use super::*;
use crate::companion::icons::LiveIcons;
use PadButton::*;
use PadPress::*;
use serde_json::json;
use std::rc::Rc;

fn fixture() -> (RoomState, World) {
    let rooms = RoomState::new(
        Rc::new(LiveIcons::new(false)),
        Default::default(),
        Default::default(),
    );
    let mut world = World::default();
    let items = (1..=27)
        .rev()
        .map(|id| {
            let (bag, slot) = if id <= 16 { (0, id) } else { (2, id - 16) };
            json!({"bag":bag, "slot":slot, "id":id, "name":format!("Stack {id}"),
            "cls": if id % 2 == 0 { 4 } else { 0 }})
        })
        .collect::<Vec<_>>();
    world.fields = json!({"bags":{
        "bags":[{"bag":2,"slots":16},{"bag":0,"slots":16}],
        "items":items
    }});
    (rooms, world)
}

fn send(rooms: &mut RoomState, world: &World, presses: &[PadPress]) {
    for &key in presses {
        let message = rooms
            .bag_press(key, world, None)
            .expect("handled bag input");
        let _ = rooms.update(message, world, None);
    }
}

fn inspect_target(rooms: &mut RoomState, world: &World) -> Key {
    match rooms.bag_press(Navigate(Accept), world, None) {
        Some(Message::BagBrowse(Event::Show(Sheet::Inspect(key)))) => key,
        other => panic!("expected inspection, got {other:?}"),
    }
}

#[test]
fn bag_overview_uses_slot_order_and_stops_at_row_and_page_edges() {
    let (mut rooms, world) = fixture();
    send(
        &mut rooms,
        &world,
        &[TriggerLeft, Navigate(Up), Navigate(Left)],
    );
    assert_eq!(inspect_target(&mut rooms, &world), (0, 1));
    send(&mut rooms, &world, &[Navigate(Right); 5]);
    assert_eq!(inspect_target(&mut rooms, &world), (0, 5));
    send(&mut rooms, &world, &[Navigate(Down); 5]);
    assert_eq!(inspect_target(&mut rooms, &world), (2, 9));
    send(
        &mut rooms,
        &world,
        &[TriggerRight, TriggerRight, Navigate(Right)],
    );
    assert_eq!(inspect_target(&mut rooms, &world), (2, 11));
    send(&mut rooms, &world, &[TriggerLeft]);
    assert_eq!(inspect_target(&mut rooms, &world), (0, 2));
}

#[test]
fn bag_layout_and_filter_keep_the_slot_then_back_unwinds_each_sheet() {
    let (mut rooms, world) = fixture();
    send(&mut rooms, &world, &[TriggerRight, FaceTop, FaceTop]);
    assert_eq!(inspect_target(&mut rooms, &world), (2, 10));
    send(&mut rooms, &world, &[TriggerLeft, Navigate(Down)]);
    assert_eq!(inspect_target(&mut rooms, &world), (2, 2));
    send(
        &mut rooms,
        &world,
        &[FaceTop, Navigate(Down), Navigate(Accept)],
    );
    assert_eq!(inspect_target(&mut rooms, &world), (2, 2));
    send(
        &mut rooms,
        &world,
        &[Navigate(Right), Navigate(Accept), Navigate(Back)],
    );
    assert_eq!(inspect_target(&mut rooms, &world), (2, 4));
    send(&mut rooms, &world, &[Navigate(Back), Navigate(Down)]);
    assert_eq!(inspect_target(&mut rooms, &world), (2, 4));
    send(&mut rooms, &world, &[TriggerRight]);
    assert_eq!(inspect_target(&mut rooms, &world), (2, 11));
    for press in [Navigate(Back), PageLeft, PageRight] {
        assert!(rooms.bag_press(press, &world, None).is_none());
    }
}

#[test]
fn bag_touch_and_pad_use_the_same_slot_across_refresh_search_and_closed_bags() {
    let (mut rooms, mut world) = fixture();
    let _ = rooms.update(Event::Select((2, 2)).into(), &world, None);
    world.fields["bags"]["items"].as_array_mut().unwrap().pop();
    assert_eq!(inspect_target(&mut rooms, &world), (2, 2));
    let _ = rooms.update(Message::BagToggle(2), &world, None);
    assert_eq!(inspect_target(&mut rooms, &world), (0, 2));
    rooms.bags.search.set_query("Stack 10");
    assert_eq!(inspect_target(&mut rooms, &world), (0, 10));
    send(&mut rooms, &world, &[FaceLeft]);
    assert!(rooms.bag_detail(&world));
    send(&mut rooms, &world, &[Navigate(Back)]);
    assert!(!rooms.bag_detail(&world));
    rooms.bag_search_mode(&world.fields, true);
    assert!(rooms.bag_press(FaceTop, &world, None).is_none());
}

#[test]
fn bag_navigation_yields_to_live_actions_and_confirmation() {
    let (mut rooms, mut world) = fixture();
    world.fields["bagsctl"] = json!({"on":true,"mode":"grid","cur":{"bag":2,"slot":9}});
    assert_eq!(inspect_target(&mut rooms, &world), (2, 9));
    for ctl in [
        json!({"on":true,"mode":"destroy"}),
        json!({"on":true,"mode":"grid","trash":true}),
        json!({"on":true,"mode":"grid","pick":{"bag":0,"slot":1}}),
        json!({"on":true,"mode":"bulk"}),
        json!({"on":true,"mode":"menu"}),
    ] {
        world.fields["bagsctl"] = ctl;
        for key in [Navigate(Accept), Navigate(Back), FaceTop, TriggerRight] {
            assert!(rooms.bag_press(key, &world, None).is_none());
        }
    }
}

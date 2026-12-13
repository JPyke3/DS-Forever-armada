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
        Some(Message::BagBrowse(Event::Show(Sheet::Inspect(item)))) => item.key,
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
    assert!(rooms.bag_item_open());
    send(&mut rooms, &world, &[Navigate(Back)]);
    assert!(!rooms.bag_item_open());
    rooms.bag_search_mode(&world.fields, true);
    assert!(rooms.bag_press(FaceTop, &world, None).is_none());
}

#[test]
fn bag_options_navigate_locally_and_back_returns_to_the_same_inspection() {
    let (mut rooms, mut world) = fixture();
    send(
        &mut rooms,
        &world,
        &[TriggerRight, Navigate(Accept), FaceLeft],
    );
    assert_eq!(rooms.bag_commands(&world, None).a, Some("Inspect"));
    send(&mut rooms, &world, &[Navigate(Right)]);
    assert_eq!(rooms.bag_commands(&world, None).a, Some("Filter"));
    world.fields["bagsctl"] = json!({"on":true, "mode":"grid", "cur":{"bag":0,"slot":4}});
    send(&mut rooms, &world, &[Navigate(Back)]);
    assert_eq!(rooms.bag_commands(&world, None).x, Some("Options"));
    send(&mut rooms, &world, &[Navigate(Back)]);
    assert_eq!(inspect_target(&mut rooms, &world), (2, 10));
    send(
        &mut rooms,
        &world,
        &[
            FaceLeft,
            Navigate(Down),
            Navigate(Down),
            Navigate(Down),
            Navigate(Accept),
        ],
    );
    assert_eq!(inspect_target(&mut rooms, &world), (2, 10));
    send(&mut rooms, &world, &[TriggerLeft]);
    assert_eq!(inspect_target(&mut rooms, &world), (0, 16));
}

#[test]
fn make_space_pages_only_through_offered_bag_stacks_and_waits_for_the_live_cursor() {
    let (rooms, mut world) = fixture();
    let rows = (1..=28)
        .map(|slot| {
            json!({
                "bag":1, "slot":slot, "id":100 + slot, "count":1, "quality":2
            })
        })
        .collect::<Vec<_>>();
    let mut doc = json!({"iv":"i195", "nav":{"cur":"bag 1 1 101"}, "loot":{"space":{
        "delete":true, "bags":[{"bag":1, "items":rows}], "cells":{"1":{"look":5}},
        "confirm":{"key":"bag 1 1 101","cell":12,"token":9}
    }}});
    let receive = |world: &mut World, doc: &Value| {
        world.docs.interact = crate::world::Interact::parse(doc.as_object().unwrap());
    };
    let target = |slot| Target::Item {
        bag: 1,
        slot,
        id: 100 + i64::from(slot),
    };
    receive(&mut world, &doc);
    assert_eq!(rooms.space_press(&world, Navigate(Down)), Some(target(6)));
    assert_eq!(rooms.space_press(&world, TriggerRight), Some(target(26)));
    assert_eq!(rooms.space_press(&world, Navigate(Left)), None);
    assert_eq!(world.docs.space().unwrap().current, Some(target(1)));
    doc["nav"]["cur"] = json!("bag 1 26 126");
    receive(&mut world, &doc);
    assert_eq!(rooms.space_press(&world, TriggerLeft), Some(target(1)));
    assert_eq!(rooms.space_press(&world, Navigate(Right)), Some(target(27)));
    assert!(
        world
            .docs
            .space()
            .unwrap()
            .entry(target(26))
            .unwrap()
            .cell
            .is_none()
    );
    doc["loot"]["space"]["rare"] = json!({"bag":1,"slot":26,"id":126});
    receive(&mut world, &doc);
    assert_eq!(rooms.space_press(&world, TriggerLeft), None);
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

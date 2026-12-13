use super::*;
use crate::terrain_view::{self, Navigation};
use iced::widget::column;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Focus {
    #[default]
    Map,
    List,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Cursor {
    focus: Focus,
    pub(super) detail: bool,
}

impl Cursor {
    pub(super) fn open(&mut self) {
        self.focus = Focus::List;
        self.detail = true;
    }
}

fn destination(place: &Value, id: u64) -> Option<(f64, f64)> {
    let marker = rows(&place["quests"], 120).find(|m| count(&m["questID"]) == Some(id));
    if let Some(m) = marker {
        return terrain_view::quest_position(m);
    }
    (count(&place["superTracked"]) == Some(id))
        .then(|| point(&place["stWay"]))
        .flatten()
}

fn route_action(world: &World, target: Option<(f64, f64)>) -> Option<Action> {
    if world.docs.corpse_run() {
        return None;
    }
    let map = u32::try_from(count(&world.fields["map"]["mapID"])?).ok()?;
    let (x, y) = target?;
    Some(Action::Command(Command::Navigate { map, x, y }))
}

fn route_label(docs: &Docs) -> Option<String> {
    if let Some(d) = &docs.death {
        let (label, yards) = match d.choice.as_str() {
            "healer" => ("Spirit Healer", d.healer_yards),
            "inside" => ("Corpse inside dungeon", None),
            _ if d.via => ("Dungeon entrance", d.corpse_yards),
            _ => ("Return to corpse", d.corpse_yards),
        };
        return Some(joined([
            tr(label).into(),
            yards.map(|y| format!("{y} yd")).unwrap_or_default(),
            d.sickness
                .filter(|s| *s > 0)
                .map(|s| format!("{} {s}s", tr("Resurrection sickness")))
                .unwrap_or_default(),
        ]));
    }
    if docs.corpse_run() {
        return Some(tr("Return to corpse").into());
    }
    if let Some(route) = docs.polestar.active_route() {
        let destination = route
            .destination
            .title
            .as_deref()
            .unwrap_or(tr("Destination"));
        return Some(match &route.next {
            Some(stop) => format!(
                "{}  ·  {}  ·  {destination}",
                tr("Next stop"),
                stop.title.as_deref().unwrap_or(tr("Travel stop"))
            ),
            None => destination.to_owned(),
        });
    }
    if let Some(nav) = docs.polestar.nav.as_ref().filter(|n| !n.ok) {
        return nav.why.clone();
    }
    docs.polestar
        .path
        .as_ref()
        .filter(|p| !p.death)
        .map(|_| tr("Polestar route").into())
}

pub(super) const RENEW: Duration = Duration::from_secs(20);

fn navigating(docs: &Docs) -> bool {
    docs.polestar
        .nav
        .as_ref()
        .is_some_and(|answer| answer.ok && answer.op.as_deref() == Some("go"))
}

pub(crate) fn trip_end(docs: &Docs) -> Option<(i64, &'static str)> {
    if docs.corpse_run() {
        return None;
    }
    let route = docs.polestar.active_route()?;
    let crate::world::RouteSource::Trip { id, back, .. } = route.source else {
        return None;
    };
    let guide = docs
        .polestar
        .guide
        .as_ref()
        .is_some_and(|g| !g.none && !g.complete);
    Some((
        id,
        if back {
            "Back to previous route"
        } else if guide {
            "Back to guide"
        } else {
            "End trip"
        },
    ))
}

impl State {
    // The Lua route expires after 60 seconds without a keep. Only renew a destination
    // requested here, acknowledged by Polestar, while the player still has Map open.
    pub(crate) fn keep_route(&mut self, docs: &Docs, controls: &mut InputControls) {
        let now = Instant::now();
        if !self.options.enabled || self.renew_route.is_none_or(|at| now < at) {
            return;
        }
        if !navigating(docs) {
            self.renew_route = None;
        } else if !docs.corpse_run() {
            self.renew_route = Some(
                now + if controls.polestar(Command::Keep).is_ok() {
                    RENEW
                } else {
                    Duration::from_secs(2)
                },
            );
        }
    }

    pub(super) fn map_press(&self, world: &World, press: PadPress) -> Option<Message> {
        use PadButton::*;
        use PadPress::*;
        let list = log(&world.fields["quests"], self.selected.as_ref());
        let selected = list.quests.get(list.index);
        let trip = self
            .options
            .enabled
            .then(|| trip_end(&world.docs))
            .flatten();
        let action = match press {
            Navigate(Up) if self.map.focus == Focus::Map && trip.is_some() => {
                let (id, _) = trip?;
                Action::Nearby(NearbyEvent::EndTrip(id))
            }
            FaceTop
                if self.options.enabled
                    && !world.docs.corpse_run()
                    && world
                        .docs
                        .polestar
                        .guide
                        .as_ref()
                        .is_some_and(|g| g.have && !g.none) =>
            {
                Action::GuideMap(MapAction::Open(Origin::Map, false))
            }
            PageLeft => return Some(Message::Map(terrain_view::Message::ZoomOut)),
            PageRight => return Some(Message::Map(terrain_view::Message::ZoomIn)),
            Navigate(Back) => return self.back_action("map"),
            Navigate(Right) if selected.is_some() => Action::Map(Cursor {
                focus: Focus::List,
                ..self.map
            }),
            Navigate(Left) => Action::Map(Cursor {
                focus: Focus::Map,
                ..self.map
            }),
            Navigate(Up)
                if self.map.focus == Focus::Map
                    && self.options.enabled
                    && navigating(&world.docs)
                    && !world.docs.corpse_run() =>
            {
                Action::Command(Command::Cancel)
            }
            Navigate(Down) if self.map.focus == Focus::Map => {
                return Some(Message::Journal(journal::Message::Open));
            }
            Navigate(Up | Down) if self.map.focus == Focus::List => {
                Action::Move(if press == Navigate(Up) { -1 } else { 1 })
            }
            Navigate(Accept) if selected.is_some() && !self.map.detail => Action::Map(Cursor {
                detail: true,
                ..self.map
            }),
            Navigate(Accept) if self.map.detail && self.options.enabled => {
                let target = selected.and_then(|q| destination(&world.fields["map"], q.key.id?));
                route_action(world, target).unwrap_or(Action::Idle)
            }
            _ => Action::Idle,
        };
        Some(msg(action))
    }

    pub(crate) fn sheet<'a>(&self, world: &'a World, map: &'a TerrainView) -> Pane<'a> {
        let quests = log(&world.fields["quests"], self.selected.as_ref());
        let id = quests.quests.get(quests.index).and_then(|q| q.key.id);
        self.terrain(
            world,
            map,
            id,
            id.and_then(|id| destination(&world.fields["map"], id)),
        )
    }

    fn terrain<'a>(
        &self,
        world: &'a World,
        map: &'a TerrainView,
        quest_id: Option<u64>,
        target: Option<(f64, f64)>,
    ) -> Pane<'a> {
        let trip = self.options.enabled && trip_end(&world.docs).is_some();
        let navigation = Navigation::Room {
            expanded: false,
            docs: &world.docs,
            quest_id,
            target: target.filter(|_| !trip),
        };
        map.room_view(navigation).map(move |message| match message {
            terrain_view::Message::QuestMarker(id) => msg(Action::Select(QuestKey {
                id: Some(id),
                title: String::new(),
            })),
            _ => Message::Map(message),
        })
    }

    pub(in crate::rooms) fn map_view<'a>(
        &self,
        world: &'a World,
        art: &Art,
        map: &'a TerrainView,
        badge: controller::Badge,
    ) -> Pane<'a> {
        if self.full_map() {
            return self.guide.map_view(
                world,
                map,
                self.options,
                self.nearby_available(&world.docs),
            );
        }
        let place = &world.fields["map"];
        let doc = &world.fields["quests"];
        let log = log(doc, self.selected.as_ref());
        let selected = log.quests.get(log.index);
        let quest_id = selected.and_then(|q| q.key.id);
        let target = quest_id.and_then(|id| destination(place, id));
        let mut header =
            row![heading(or(word(&place["subzone"]), || word(&place["zone"]))).size(21)]
                .push(iced::widget::horizontal_space())
                .spacing(9)
                .align_y(iced::Alignment::Center);
        if self.nearby_available(&world.docs) {
            header = header.push(press(
                action(text(tr("Nearby")).size(16), false),
                msg(Action::Nearby(NearbyEvent::Open)),
            ));
        }
        let trip = self
            .options
            .enabled
            .then(|| trip_end(&world.docs))
            .flatten();
        if let Some((id, label)) = trip {
            header = header.push(press(
                action(text(tr(label)).size(16), false),
                msg(Action::Nearby(NearbyEvent::EndTrip(id))),
            ));
        } else if self.options.enabled && navigating(&world.docs) && !world.docs.corpse_run() {
            let caption = if self.map.focus == Focus::Map {
                format!("▲  {}", tr("Stop route"))
            } else {
                tr("Stop route").into()
            };
            header = header.push(press(
                action(
                    text(caption).size(16).shaping(text::Shaping::Advanced),
                    false,
                ),
                msg(Action::Command(Command::Cancel)),
            ));
        }
        if self.options.enabled
            && world
                .docs
                .polestar
                .guide
                .as_ref()
                .is_some_and(|g| g.have && !g.none && !g.complete && g.companion != Some(false))
        {
            header = header.push(press(
                action(text("Polestar").size(16), false),
                msg(Action::GuideMap(MapAction::Open(Origin::Map, false))),
            ));
        }
        header = header.push(journal::door("Dungeons"));
        let mut left = column![
            panel(self.terrain(world, map, quest_id, target))
                .padding(0)
                .height(Fill)
        ]
        .push_maybe(
            self.options
                .enabled
                .then(|| route_label(&world.docs))
                .flatten()
                .map(|s| text(s).size(16).color(GOLD)),
        )
        .spacing(4)
        .width(Length::FillPortion(3));
        if self.map.detail
            && let Some(q) = selected
        {
            let mut detail = quest_detail(q, doc, art);
            if self.options.enabled
                && let Some(command) = route_action(world, target)
            {
                detail = column![confirm(badge, "Route here", msg(command)), detail].spacing(6);
            }
            left =
                left.push(surface(details(detail), Surface::Detail).height(Length::FillPortion(1)));
        }
        let in_list = self.map.focus == Focus::List;
        let mut body = row![left].height(Fill).spacing(7);
        if selected.is_some() {
            let mut list = column![].spacing(4);
            let mut zone = "";
            for (i, q) in log.quests.iter().enumerate() {
                if !q.zone.is_empty() && zone != q.zone {
                    list = list.push(note(q.zone.clone()));
                }
                zone = &q.zone;
                let mut face = column![text(q.title().to_owned()).size(16)].spacing(2);
                let status = joined([tr(q.status).into(), q.tag.into()]);
                if !status.is_empty() {
                    face = face.push(note(status));
                }
                list = list.push(press(
                    cursor_action(face, i == log.index && in_list).width(Fill),
                    msg(Action::Select(q.key.clone())),
                ));
            }
            let label = if in_list { "◀  Map" } else { "Quests  ▶" };
            let focus = if in_list { Focus::Map } else { Focus::List };
            let side = column![
                press(
                    action(text(tr(label)).shaping(text::Shaping::Advanced), in_list),
                    msg(Action::Map(Cursor { focus, ..self.map }))
                ),
                list_scroll(list),
            ]
            .spacing(5);
            body = body.push(surface(side, Surface::List).width(Length::FillPortion(2)));
        }
        let legend = if in_list {
            if self.map.detail {
                tr("▲ ▼  Quests     ◀  Map").into()
            } else {
                format!(
                    "{}     {}  {}",
                    tr("▲ ▼  Quests"),
                    badge.symbol,
                    tr("Details")
                )
            }
        } else if selected.is_some() {
            tr("▶  Quests     ▼  Dungeons").into()
        } else {
            tr("▼  Dungeons").into()
        };
        column![header]
            .push_maybe(auras::widget(world, art, 6))
            .push(body)
            .push(row![
                note(location(place)),
                iced::widget::horizontal_space(),
                note(legend).shaping(text::Shaping::Advanced)
            ])
            .push_maybe(
                self.nearby_error()
                    .filter(|_| !self.nearby_open())
                    .map(note),
            )
            .push_maybe(self.error.clone().map(note))
            .spacing(5)
            .height(Fill)
            .into()
    }
}

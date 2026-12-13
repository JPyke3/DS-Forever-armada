use super::*;
use crate::terrain_view::{self, GuideLayer, GuideOptions, Navigation};
use iced::widget::column;
use iced::{Alignment::Center, Border};

impl State {
    pub(crate) fn inline_map(&self) -> bool {
        self.options.enabled
            && self.options.inline
            && self.tab == Tab::Polestar
            && self.guide.mode == Mode::Current
            && self.guide.shown.is_some()
    }

    pub(crate) fn full_map(&self) -> bool {
        matches!(self.guide.mode, Mode::Map { .. })
    }

    pub(crate) fn expand(&mut self, origin: Origin, layers: bool) {
        self.guide = self.guide.at(Mode::Map { origin, layers });
    }

    pub(crate) fn collapse(&mut self) {
        self.guide = self.guide.at(Mode::Current);
    }
}

fn sheet<'a>(content: impl Into<Pane<'a>>) -> iced::widget::Container<'a, Message> {
    container(content).padding(10).style(|_| {
        container::Style::default()
            .background(Color::from_rgba(0.045, 0.067, 0.067, 0.94))
            .border(
                Border::default()
                    .rounded(7)
                    .color(color("#937442"))
                    .width(1.),
            )
    })
}

fn button_row<'a>(icon: &'static str, label: &'static str, action: Action) -> Pane<'a> {
    press(
        button(
            row![mark(icon, color("#ffe4a3"), 17.), text(tr(label)).size(15)]
                .spacing(7)
                .align_y(Center),
        )
        .padding([7, 10])
        .style(|_, status| button::Style {
            background: Some(
                if status == button::Status::Hovered {
                    color("#373225")
                } else {
                    color("#19100a").scale_alpha(0.86)
                }
                .into(),
            ),
            text_color: color("#ffe4a3"),
            border: Border::default()
                .rounded(5)
                .color(color("#c9a765"))
                .width(1.),
            shadow: iced::Shadow {
                color: Color::BLACK.scale_alpha(0.5),
                offset: iced::Vector::new(0., 2.),
                blur_radius: 4.,
            },
            ..Default::default()
        }),
        msg(action),
    )
}

impl Cursor {
    pub(in crate::rooms::quests) fn leave(&mut self) {
        if matches!(self.mode, Mode::Map { .. } | Mode::Confirm(_)) {
            *self = self.at(Mode::Current);
        }
    }

    pub(in crate::rooms::quests) fn close_map(&self) -> Option<Action> {
        match self.mode {
            Mode::Map {
                origin,
                layers: true,
            } => Some(self.open(Mode::Map {
                origin,
                layers: false,
            })),
            Mode::Map {
                origin,
                layers: false,
            } => Some(Action::GuideMap(MapAction::Return(origin))),
            _ => None,
        }
    }

    pub(in crate::rooms::quests) fn map_press(&self, key: PadPress) -> Option<Message> {
        use PadButton::*;
        use PadPress::*;
        let Mode::Map { origin, layers } = self.mode else {
            return None;
        };
        let action = match key {
            Navigate(Back) => self.close_map()?,
            Navigate(Up | Down) if layers => Action::Guide(Self {
                selected: moved(
                    self.selected,
                    if key == Navigate(Up) { -1 } else { 1 },
                    GuideLayer::ALL.len(),
                ),
                ..self.clone()
            }),
            Navigate(Accept | Left | Right) if layers => {
                Action::GuideMap(MapAction::Layer(GuideLayer::ALL[self.selected].0))
            }
            Navigate(Accept) => self.open(Mode::Map {
                origin,
                layers: true,
            }),
            FaceTop => Action::GuideMap(MapAction::Return(Origin::Guide)),
            FaceLeft => return Some(Message::Map(terrain_view::Message::Center)),
            PageLeft | TriggerLeft => return Some(Message::Map(terrain_view::Message::ZoomOut)),
            PageRight | TriggerRight => return Some(Message::Map(terrain_view::Message::ZoomIn)),
            _ => Action::Idle,
        };
        Some(msg(action))
    }

    pub(in crate::rooms::quests) fn reveal_map(&self) -> Task<Message> {
        reveal(self.selected, GuideLayer::ALL.len())
    }

    pub(super) fn inline<'a>(&self, map: &'a TerrainView) -> Pane<'a> {
        let open = || msg(Action::GuideMap(MapAction::Open(Origin::Guide, false)));
        let terrain = map.view(1., None).map(move |event| match event {
            terrain_view::Message::ExpandGuide => open(),
            e => Message::Map(e),
        });
        let terrain = press(
            button(terrain)
                .padding(0)
                .width(Fill)
                .height(Fill)
                .style(|_, _| button::Style {
                    text_color: INK,
                    ..Default::default()
                }),
            open(),
        );
        let layers = button_row(
            "layers",
            "Layers",
            Action::GuideMap(MapAction::Open(Origin::Guide, true)),
        );
        let shade = container(iced::widget::Space::new(Fill, Fill)).style(|_| {
            container::Style::default().background(
                iced::gradient::Linear::new(iced::Radians(std::f32::consts::PI))
                    .add_stop(0., color("#201501").scale_alpha(0.13))
                    .add_stop(0.35, Color::TRANSPARENT)
                    .add_stop(1., color("#1d1102").scale_alpha(0.2)),
            )
        });
        container(stack![terrain, shade, container(layers).padding(10)])
            .width(Fill)
            .height(Fill)
            .style(|_| container::Style::default().background(color("#211a17")))
            .clip(true)
            .into()
    }

    pub(in crate::rooms::quests) fn map_view<'a>(
        &self,
        world: &'a World,
        map: &'a TerrainView,
        options: GuideOptions,
        nearby: bool,
    ) -> Pane<'a> {
        let Mode::Map { origin, layers } = self.mode else {
            unreachable!()
        };
        let place = &world.fields["map"];
        let terrain = map
            .room_view(Navigation::Room {
                expanded: true,
                docs: &world.docs,
                quest_id: None,
                target: None,
            })
            .map(Message::Map);
        let back = match origin {
            Origin::Guide => "Guide",
            Origin::Home => "Home",
            Origin::Map => "Map",
        };
        let next = self.open(Mode::Map {
            origin,
            layers: !layers,
        });
        let header = row![
            button_row("back", back, Action::GuideMap(MapAction::Return(origin))),
            text(or(word(&place["zone"]), || word(&place["subzone"])))
                .size(25)
                .font(SERIF)
                .color(color("#fff1cc"))
                .width(Fill)
                .wrapping(text::Wrapping::None),
            button_row("layers", "Layers", next)
        ]
        .push_maybe(nearby.then(|| button_row("goal", "Nearby", Action::Nearby(NearbyEvent::Open))))
        .align_y(Center)
        .spacing(10);
        let mut body = stack![terrain, container(header).padding(10).width(Fill)];
        if layers {
            let mut rows = column![
                text(tr("Polestar layers").to_uppercase())
                    .color(GOLD)
                    .size(13)
            ]
            .spacing(2);
            for (index, (layer, label)) in GuideLayer::ALL.into_iter().enumerate() {
                let visible = options.shows(layer);
                let line = row![
                    mark(
                        if visible { "check" } else { "goal" },
                        if visible { GOLD } else { MUTED },
                        16.
                    ),
                    text(tr(label)).size(15).width(Fill),
                    text(tr(if visible { "On" } else { "Off" }))
                        .size(14)
                        .color(if visible { GOLD } else { MUTED })
                ]
                .spacing(7)
                .align_y(Center);
                rows = rows.push(press(
                    cursor_action(line, index == self.selected)
                        .width(Fill)
                        .padding([6, 7]),
                    msg(Action::GuideMap(MapAction::Layer(layer))),
                ));
            }
            body = body.push(
                container(sheet(list_scroll(rows)).width(240))
                    .align_right(Fill)
                    .height(Fill)
                    .padding(iced::Padding::default().top(53).right(10).bottom(82)),
            );
        }
        let mut info = map.guide_coords();
        if let Some(i) = self.shown {
            info = format!("{} {i}    {info}", tr("Step"));
        }
        let title = if world.docs.corpse_run() {
            tr("Return to corpse")
        } else {
            map.guide_objective()
                .unwrap_or(tr("No current destination"))
        };
        let summary =
            row![
                mark("star", GOLD, 29.),
                column![
                    text(title)
                        .font(SERIF)
                        .size(21)
                        .color(color("#9eeaf2"))
                        .width(Fill)
                        .wrapping(text::Wrapping::None),
                    text(info).size(14).color(color("#e3d1b7"))
                ]
                .width(Fill),
                text(map.guide_distance().unwrap_or_default())
                    .color(GOLD)
                    .size(19),
                button_row(
                    "book",
                    "Guide",
                    Action::GuideMap(MapAction::Return(Origin::Guide))
                )
            ]
            .push_maybe(trip_end(&world.docs).map(|(id, label)| {
                button_row("back", label, Action::Nearby(NearbyEvent::EndTrip(id)))
            }))
            .spacing(9)
            .align_y(Center);
        body.push(
            container(sheet(summary).width(Fill))
                .align_bottom(Fill)
                .padding(10),
        )
        .height(Fill)
        .width(Fill)
        .into()
    }
}

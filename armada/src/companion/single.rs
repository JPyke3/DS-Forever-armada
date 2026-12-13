use super::*;
use crate::input_controls::PartyAction;
use crate::platform::overlay::Regions;
use iced::widget::{button, column, mouse_area};
use iced::{Padding, Rectangle};

mod layout;
mod map;
mod party;

pub(super) use layout::combat;
use layout::{Dock, Plan, rect};
pub(super) use map::Sheet;

pub(super) const SIZE: Size = Size::new(1920., 1080.);
const CARD_SCALE: f32 = 0.86;
const PODS: [Room; 4] = [CHAT, QUESTS, MAP, BAGS];

pub(super) fn pod(page: Page) -> bool {
    matches!(page, Page::Room(CHAT | QUESTS | MAP | BAGS))
}

pub(super) fn allowed(page: Page, fight: bool) -> bool {
    !fight
        || matches!(
            page,
            Page::Home
                | Page::Room(Room {
                    key: "bags" | "spellbook" | "character",
                    ..
                })
        )
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Event {
    Sheet(Sheet),
    Party(u8, PartyAction),
    Inspect(Option<u8>),
}

impl From<Event> for Message {
    fn from(event: Event) -> Self {
        Message::Single(event)
    }
}

struct Fade {
    dock: Dock,
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
}

impl Fade {
    fn value(&self, now: Instant) -> f32 {
        let t =
            (now.duration_since(self.start).as_secs_f32() / self.duration.as_secs_f32()).min(1.);
        self.from + (self.to - self.from) * (t * t * (3. - 2. * t))
    }
}

#[derive(Default)]
pub(super) struct State {
    plan: Plan,
    fades: Vec<Fade>,
    regions: Option<Regions>,
    pub ready: bool,
    pub shaping: bool,
    pub sheet: Sheet,
    inspect: Option<u8>,
    notice: Option<(&'static str, Instant)>,
}

impl State {
    pub fn resized(&mut self) {
        self.regions = None;
    }

    pub fn animating(&self) -> bool {
        !self.fades.is_empty()
    }

    pub fn finish_fades(&mut self, now: Instant) -> bool {
        let count = self.fades.len();
        self.fades.retain(|fade| now - fade.start < fade.duration);
        self.fades.len() != count
    }

    fn opacity(&self, dock: Dock, covered: bool) -> f32 {
        self.fades
            .iter()
            .find(|f| f.dock.same(dock))
            .map_or(if covered { 0. } else { 1. }, |f| f.value(Instant::now()))
    }

    pub fn hint(&mut self, text: &'static str) {
        self.notice = Some((text, Instant::now() + Duration::from_secs(3)));
    }

    pub fn leave(&mut self) {
        self.sheet = Sheet::Closed;
        self.inspect = None;
        self.notice = None;
    }

    fn change(&mut self, plan: Plan) {
        let now = Instant::now();
        let duration = Duration::from_millis(match (self.plan.frame, plan.frame) {
            (None, Some(_)) => 240,
            (Some(_), None) => 200,
            _ => 220,
        });
        self.fades.retain(|f| {
            now.duration_since(f.start) < f.duration
                && plan.layers.iter().any(|l| l.dock.same(f.dock))
        });
        for l in &plan.layers {
            if let Some(old) = self.plan.layers.iter().find(|old| old.dock.same(l.dock))
                && old.covered != l.covered
            {
                let from = self.opacity(l.dock, old.covered);
                self.fades.retain(|f| !f.dock.same(l.dock));
                self.fades.push(Fade {
                    dock: l.dock,
                    from,
                    to: if l.covered { 0. } else { 1. },
                    start: now,
                    duration,
                });
            }
        }
        if self.inspect.is_some_and(|unit| !plan.visible_party(unit)) {
            self.inspect = None;
        }
        self.notice = self.notice.filter(|(_, until)| *until > now);
        self.plan = plan;
    }

    fn popup(&self, viewport: Size) -> Option<Rectangle> {
        (self.inspect.is_some() || self.notice.is_some()).then(|| {
            rect(
                (viewport.width - 540.) / 2.,
                viewport.height / 2. - 65.,
                540.,
                130.,
            )
        })
    }

    fn regions(&self, viewport: Size, full: bool) -> Regions {
        let mut regions = Regions {
            viewport,
            input: vec![],
            paint: vec![],
            bars: vec![],
        };
        if full {
            let screen = rect(0., 0., viewport.width, viewport.height);
            regions.input.push(screen);
            regions.paint.push(screen);
            return regions;
        }
        let plan = &self.plan;
        for layer in &plan.layers {
            if !layer.covered {
                regions.input.push(layer.bounds);
            }
            if !layer.covered || self.fades.iter().any(|f| f.dock.same(layer.dock)) {
                if let Dock::Party(party) = layer.dock {
                    // Without a compositor leave the game's name and both bars visible.
                    let bars = party.bars();
                    let top = (bars.y - 7.).max(layer.bounds.y);
                    regions.paint.push(rect(
                        layer.bounds.x,
                        top,
                        bars.x + bars.width + 26. - layer.bounds.x,
                        bars.y + bars.height + 7. - top,
                    ));
                    if !layer.covered {
                        regions.bars.push(bars);
                    }
                } else {
                    regions.paint.push(layer.bounds);
                }
            }
        }
        for bounds in [plan.frame, plan.side, plan.menu, self.popup(viewport)]
            .into_iter()
            .flatten()
        {
            regions.input.push(bounds);
            regions.paint.push(bounds);
        }
        regions
    }
}

impl Companion {
    fn play_overlay(&self) -> bool {
        self.context.is_none()
            && self.wheel.is_none()
            && self.pause_tool().is_none()
            && self.power == Power::Idle
            && (self.page == Page::Home || pod(self.page))
    }

    fn single_docks(&self) -> bottom::Docks {
        let mut docks = self.settings.bottom.layout().docks(self.dashboard.scene());
        if combat(&self.log.world) {
            docks.card_size = bottom::CardSize::Small;
            docks.card_look = bottom::CardLook::Name;
        }
        docks
    }

    pub(super) fn sync_overlay(&mut self) -> Task<Message> {
        if self.viewport.width < 1. || self.viewport.height < 1. {
            return Task::none();
        }
        let full = self.log.world.in_world
            && (self.covered() || self.rooms.chat.menu_open() || !self.play_overlay());
        let docks = self.single_docks();
        let height = if docks.shows_quest() {
            self.dashboard.quest_height(docks, CARD_SCALE)
        } else {
            None
        };
        let plan = Plan::new(
            &self.log.world,
            self.viewport,
            self.page,
            self.single.sheet != Sheet::Closed,
            height,
            self.page == Page::Room(BAGS) && self.rooms.bag_detail(&self.log.world),
            self.controller.display(),
        );
        self.single.change(plan);
        // Several input events can arrive before the window task runs. Its reply
        // will resync the newest plan without racing another shape request.
        if self.single.shaping {
            return Task::none();
        }
        let mut regions = self.single.regions(self.viewport, full);
        if !full && let Some((bounds, interactive)) = self.notice_region() {
            regions.paint.push(bounds);
            if interactive {
                regions.input.push(bounds);
            }
        }
        if self.single.regions.as_ref() == Some(&regions) {
            return Task::none();
        }
        self.single.shaping = true;
        self.single.regions = Some(regions.clone());
        regions.apply(self.window).map(Message::Shaped)
    }

    pub(super) fn single_event(&mut self, event: Event) -> Task<Message> {
        if self.display != Display::Single || !self.log.world.in_world {
            return Task::none();
        }
        match event {
            Event::Sheet(sheet) => self.map_sheet(sheet),
            Event::Inspect(unit) => {
                self.single.inspect = unit;
                if unit.is_some() {
                    focus::set("party-focus")
                } else {
                    self.focus_page()
                }
            }
            Event::Party(unit, action) => {
                self.single.inspect = None;
                if !self.single.plan.visible_party(unit) {
                    return Task::none();
                }
                if let Some(controls) = &mut self.controls {
                    if let Err(reason) = controls.party_action(&self.log.world.fields, unit, action)
                    {
                        eprintln!("Party: {reason}");
                        self.single.hint("Party controls are unavailable.");
                    }
                } else {
                    self.single
                        .hint("Start WoW with Respec to select a party member.");
                }
                self.focus_page()
            }
        }
    }

    pub(super) fn single_back(&mut self) -> Option<Task<Message>> {
        if self.single.inspect.take().is_some() {
            return Some(self.focus_page());
        }
        if self.single.sheet != Sheet::Closed && self.single.sheet != Sheet::Map {
            return self.sheet_press(PadPress::Navigate(PadButton::Back));
        }
        None
    }

    pub(super) fn pod_press(&mut self, press: PadPress) -> Option<Task<Message>> {
        use PadPress::*;
        if press == Navigate(PadButton::Back) {
            return Some(self.back());
        }
        if self.single.inspect.is_some() {
            return Some(match press {
                Navigate(PadButton::Accept) => self.accept(),
                Navigate(PadButton::Left | PadButton::Up) => focus::set("party-focus"),
                Navigate(PadButton::Right | PadButton::Down) => focus::set("party-close"),
                _ => Task::none(),
            });
        }
        if matches!(press, TriggerLeft | TriggerRight) {
            let current = PODS.iter().position(|&r| Page::Room(r) == self.page)?;
            let next = current.checked_add_signed(if press == TriggerLeft { -1 } else { 1 });
            return Some(
                next.and_then(|i| PODS.get(i))
                    .map_or_else(Task::none, |&room| self.show(Page::Room(room))),
            );
        }
        if self.page == Page::Room(MAP) && self.rooms.quest_room("map") {
            return self.sheet_press(press);
        }
        None
    }

    pub(super) fn single_view(&self) -> Option<Element<'_, Message>> {
        if !self.log.world.in_world {
            return Some(Space::new(Fill, Fill).into());
        }
        if !self.play_overlay() {
            return None;
        }
        let plan = &self.single.plan;
        let mut game = stack![Space::new(Fill, Fill)];
        for layer in &plan.layers {
            let alpha = self.single.opacity(layer.dock, layer.covered);
            if alpha <= 0. {
                continue;
            }
            let bounds = layer.bounds;
            let widget: Element<'_, Message> = match layer.dock {
                Dock::Chat => {
                    let chat = &self.rooms.chat;
                    let links = row![
                        self.dock_link("Chat", CHAT, alpha),
                        self.dock_link("Quests", QUESTS, alpha)
                    ];
                    glass(
                        column![links]
                            .push_maybe(
                                (self.page == Page::Home)
                                    .then(|| Dashboard::chat_band(chat, 0.88, alpha)),
                            )
                            .push(Dashboard::chat_lines(chat, 0.88, alpha))
                            .padding(6),
                        alpha,
                    )
                }
                Dock::Map => {
                    let title = if self.dashboard.zone.is_empty() {
                        tr("Map")
                    } else {
                        &self.dashboard.zone
                    };
                    let button = button(
                        text(title)
                            .size(22)
                            .font(skin::SERIF)
                            .color(skin::GOLD.scale_alpha(alpha))
                            .center()
                            .width(Fill),
                    )
                    .width(Fill)
                    .height(44)
                    .style(button::text)
                    .on_press(Event::Sheet(Sheet::Map).into());
                    let map = mouse_area(
                        self.dashboard_map
                            .view(0.85, None)
                            .map(Message::DashboardMap),
                    )
                    .on_press(Event::Sheet(Sheet::Map).into());
                    let header = row![button].push_maybe(
                        (self.page == Page::Home && self.dashboard.nearby_available).then(|| {
                            chip(
                                "Nearby",
                                false,
                                super::nearby_message(rooms::quests::NearbyEvent::Open),
                            )
                        }),
                    );
                    glass(column![header, map], alpha)
                }
                Dock::Quest => {
                    self.dashboard
                        .quest_card(self.single_docks(), CARD_SCALE, bounds.height, alpha)
                }
                Dock::Bags => glass(self.dock_link("Bags", BAGS, alpha), alpha),
                Dock::Party(party) => {
                    let unit = party.unit;
                    let row = party::Row {
                        party,
                        bounds,
                        alpha,
                    };
                    focus::hold_button(
                        button(canvas(row).width(Fill).height(Fill))
                            .width(Fill)
                            .height(Fill)
                            .padding(0)
                            .style(button::text),
                        Event::Party(unit, PartyAction::Pick).into(),
                        Event::Inspect(Some(unit)).into(),
                        Duration::from_millis(500),
                    )
                }
            };
            let widget = if layer.covered {
                stack![widget, opaque(Space::new(Fill, Fill))].into()
            } else {
                widget
            };
            game = game.push(place(bounds, widget));
        }
        // Fading docks may leave the tree. Keep the focused controls at stable indices.
        let mut game = stack![game];
        if let Some(bounds) = plan.menu {
            game = game.push(place(
                bounds,
                self.navigation
                    .hub(combat(&self.log.world) || self.page != Page::Home),
            ));
        }
        if let (Some(frame), Page::Room(room)) = (plan.frame, self.page) {
            let (body, side) = if room == CHAT {
                (
                    container(
                        self.rooms
                            .chat
                            .view(
                                frame.width - 32.,
                                self.ui_scale.max(1.),
                                self.controls.as_ref(),
                                self.settings.prefs.typing,
                                rooms::chat::Layout::Pod,
                            )
                            .map(Message::Room),
                    )
                    .padding([0, 4])
                    .width(Fill)
                    .height(Fill)
                    .into(),
                    None,
                )
            } else if room == BAGS {
                let (grid, card) = self.rooms.bag_pod(
                    &self.log.world,
                    &self.assets,
                    self.controls.as_ref(),
                    self.settings.prefs.typing,
                    self.controller.display(),
                );
                (grid.map(Message::Room), card.map(|c| c.map(Message::Room)))
            } else if room == MAP && self.single.sheet != Sheet::Closed {
                (
                    self.rooms
                        .quests
                        .sheet(&self.log.world, &self.room_map)
                        .map(Message::Room),
                    Some(self.map_column()),
                )
            } else {
                let body = rooms::view(
                    room.key,
                    &self.log.world,
                    &self.assets,
                    &self.rooms,
                    &self.room_map,
                    self.controller.display(),
                    self.ui_scale.max(1.),
                    frame.size(),
                    true,
                    self.controls.as_ref(),
                    self.settings.prefs.typing,
                    !self.reduced_motion(),
                )
                .map(Message::Room);
                (body, None)
            };
            game = game.push(place(frame, self.pod_frame(room, body)));
            if let (Some(bounds), Some(side)) = (plan.side, side) {
                game = game.push(place(bounds, side));
            }
        }
        if let Some(bounds) = self.single.popup(self.viewport) {
            let body: Element<'_, Message> = if let Some(unit) = self.single.inspect {
                let name = rooms::rows(&self.log.world.fields["party"]["m"], 6)
                    .find(|m| m["u"] == format!("party{unit}"))
                    .map(|m| rooms::word(&m["n"]))
                    .unwrap_or_default();
                column![
                    text(name).font(skin::SERIF).size(26).color(skin::GOLD),
                    row![
                        focus::button_with_id(
                            button(text(tr("Set focus")).size(18)).padding([8, 14]),
                            Event::Party(unit, PartyAction::Focus).into(),
                            Some("party-focus")
                        ),
                        focus::button_with_id(
                            button(text(tr("Close")).size(18)).padding([8, 14]),
                            Event::Inspect(None).into(),
                            Some("party-close")
                        ),
                    ]
                    .spacing(10)
                ]
                .spacing(10)
                .padding(14)
                .into()
            } else {
                container(text(tr(self.single.notice.unwrap().0)).size(21))
                    .center(Fill)
                    .into()
            };
            game = game.push(place(bounds, glass(body, 1.)));
        }
        Some(game.into())
    }

    fn dock_link(&self, label: &'static str, room: Room, alpha: f32) -> Element<'static, Message> {
        button(
            text(tr(label))
                .font(skin::SERIF)
                .size(25)
                .color(skin::GOLD.scale_alpha(alpha))
                .center()
                .width(Fill),
        )
        .width(Fill)
        .height(if room == BAGS { 88. } else { 44. })
        .style(button::text)
        .on_press(Message::Pick(Page::Room(room)))
        .into()
    }

    fn pod_frame<'a>(&self, room: Room, body: Element<'a, Message>) -> Element<'a, Message> {
        let mut header = row![
            text(if room == BAGS { "" } else { tr(room.title) })
                .font(skin::SERIF)
                .size(28)
                .color(skin::GOLD),
            Space::with_width(Fill)
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center);
        if room == CHAT {
            let chat = &self.rooms.chat;
            header = header
                .push(
                    chat.keyboard_button(rooms::chat::Layout::Pod)
                        .map(Message::Room),
                )
                .push_maybe(chat.voice_controls().map(|voice| voice.map(Message::Room)));
        } else if room == MAP {
            if self.dashboard.nearby_available && self.rooms.quest_room("map") {
                header = header.push(chip(
                    "Nearby",
                    false,
                    super::nearby_message(rooms::quests::NearbyEvent::Open),
                ));
            }
            if self.settings.prefs.polestar.enabled
                && let Some((id, label)) = rooms::quests::trip_end(&self.log.world.docs)
            {
                header = header.push(chip(
                    label,
                    false,
                    super::nearby_message(rooms::quests::NearbyEvent::EndTrip(id)),
                ));
            }
            let sheet = self.single.sheet != Sheet::Closed;
            let y = self.controller.display().command_badge(controller::Face::Y);
            let label = if sheet { "Compact map" } else { "Map details" };
            if self.rooms.quest_room("map") {
                header = header
                    .push(
                        text(y.symbol)
                            .shaping(iced::widget::text::Shaping::Advanced)
                            .color(y.ink),
                    )
                    .push(chip(
                        label,
                        false,
                        Event::Sheet(if sheet { Sheet::Closed } else { Sheet::Map }).into(),
                    ));
            }
        }
        let back = focus::button_with_id(
            button(text(tr("Back")).size(19)),
            Message::Back,
            Some("room-back"),
        );
        let contents = column![header.push(back), body]
            .spacing(8)
            .padding(12)
            .height(Fill);
        let mut nav = row![].spacing(8).align_y(iced::Alignment::Center);
        if !combat(&self.log.world) {
            if room != BAGS {
                nav = nav.push(self.controller.display().glyphs.triggers()[0].view(24.));
            }
            for target in PODS {
                nav = nav.push(chip(
                    target.title,
                    target == room,
                    Message::Pick(Page::Room(target)),
                ));
            }
            if room != BAGS {
                nav = nav.push(self.controller.display().glyphs.triggers()[1].view(24.));
            }
        }
        glass(contents.push(nav), 1.)
    }
}

fn chip(label: &'static str, selected: bool, msg: Message) -> Element<'static, Message> {
    focus::button(
        button(text(tr(label)).size(18))
            .padding([8, 14])
            .style(move |theme, status| {
                skin::button_style(
                    theme,
                    if selected {
                        skin::Button::Selected
                    } else {
                        skin::Button::Bronze
                    },
                    status,
                )
            }),
        msg,
    )
}

fn place<'a>(bounds: Rectangle, element: Element<'a, Message>) -> Element<'a, Message> {
    container(
        container(element)
            .width(bounds.width)
            .height(bounds.height)
            .clip(true),
    )
    .padding(Padding {
        top: bounds.y,
        left: bounds.x,
        ..Default::default()
    })
    .into()
}

fn glass<'a>(contents: impl Into<Element<'a, Message>>, alpha: f32) -> Element<'a, Message> {
    container(contents)
        .width(Fill)
        .height(Fill)
        .clip(true)
        .style(move |theme| {
            let colors = skin::colors(theme);
            container::Style::default()
                .background(colors.ink.scale_alpha(0.89 * alpha))
                .border(Border {
                    color: colors.edge.scale_alpha(alpha),
                    width: 2.,
                    radius: 9.into(),
                })
        })
        .into()
}

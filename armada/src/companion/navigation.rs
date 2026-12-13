use std::f32::consts::FRAC_PI_4;
use std::path::{Path, PathBuf};

use iced::widget::{Space, button, canvas, column, container, image, row, stack, text};
use iced::{
    Border, Color, Element, Fill, Font, Point, Rectangle, Renderer, Size, Theme, Vector, mouse,
};

use super::{
    BAGS, CHARACTER, CHAT, Companion, Display, Message, NPC, Page, QUESTS, SOCIAL, SPELLBOOK,
    controller::Face, focus, paint,
};
use crate::input_controls::PadPress;
use crate::localization::tr;
use crate::platform::PadButton;
use crate::rooms::{
    self,
    quests::{Action, Tab},
};
use crate::skin::{self, BOOK};
use iced::{Alignment, Task};
use std::sync::LazyLock;
use std::time::Instant;

mod grid;
pub(super) mod motion;
use motion::Motion;
pub(super) mod surface;
mod wheel;

pub(super) use wheel::{PauseWheel, Screens, WheelControl, context};

/// Commands displayed between the wings. Each label is dispatched through the
/// same PadPress handler as its corresponding physical button.
#[derive(Clone, Copy)]
pub(crate) struct Commands {
    pub a: Option<&'static str>,
    pub b: &'static str,
    pub x: Option<&'static str>,
    pub y: Option<&'static str>,
}

impl Commands {
    pub(crate) fn new(a: &'static str, b: &'static str, x: &'static str, y: &'static str) -> Self {
        let label = |s: &'static str| (!s.is_empty()).then_some(s);
        Self {
            a: label(a),
            b,
            x: label(x),
            y: label(y),
        }
    }
}

pub(super) struct Navigation {
    icons: Vec<NavigationIcon>,
    home_art: HomeArt,
    hall: image::Handle,
    pub(super) last: Page,
    pub(super) before_menu: Page,
    pub(super) compact: Motion,
    pub(super) reveal: Motion,
    pub(super) panel: Motion,
    direction: f32,
}

impl Navigation {
    pub(super) const BAR: f32 = 126.0;
    const HEADING: f32 = 142.;
    pub(super) const TRACK: f32 = 16.0;

    pub(super) fn height(show_track: bool) -> f32 {
        Self::BAR + if show_track { Self::TRACK } else { 0.0 }
    }

    pub(super) fn new(assets: &Path, pack: Option<PathBuf>) -> Self {
        let art = Art { assets, pack };
        let icons = super::LEFT_ROOMS
            .iter()
            .chain(super::RIGHT_ROOMS)
            .map(|room| room.key)
            .chain([
                "settings",
                "calendar",
                "chat",
                "buffs",
                "legacy",
                "collections",
            ])
            .map(|key| NavigationIcon {
                key,
                art: art.icon(key),
            })
            .collect();
        Self {
            icons,
            home_art: HomeArt::new(),
            hall: HALL.clone(),
            last: Page::Room(CHARACTER),
            before_menu: Page::Home,
            compact: Motion::new(410, 0.),
            reveal: Motion::new(265, 1.),
            panel: Motion::new(215, 1.),
            direction: 1.,
        }
    }

    pub(super) fn backdrop<'a>(&self, content: Element<'a, Message>) -> Element<'a, Message> {
        let art = image(self.hall.clone())
            .width(Fill)
            .height(Fill)
            .content_fit(iced::ContentFit::Cover)
            .opacity(0.17_f32);
        container(stack![art, content])
            .width(Fill)
            .height(Fill)
            .style(|theme| {
                container::Style::default().background(if skin::is_classic(theme) {
                    Color::from_rgb8(16, 12, 16)
                } else {
                    skin::colors(theme).ink
                })
            })
            .into()
    }

    pub(super) fn set_pack(&mut self, assets: &Path, pack: PathBuf) {
        let art = Art {
            assets,
            pack: Some(pack),
        };
        for icon in &mut self.icons {
            icon.art = art.icon(icon.key);
        }
    }

    pub(super) fn hub(&self, red: bool) -> Element<'static, Message> {
        focus::button_with_id(
            button(self.home_art.swirl(red, 96.))
                .padding(0)
                .style(button::text),
            Message::Pick(Page::Home),
            Some("single-home"),
        )
    }

    pub(super) fn enter(&mut self, old: Page, next: Page, motion: bool) {
        if next == Page::HomeMenu {
            self.before_menu = old;
        }
        if matches!(
            next,
            Page::Settings | Page::Room(CHARACTER | QUESTS | SPELLBOOK | BAGS | SOCIAL)
        ) {
            self.last = next;
        }
        self.compact.travel(
            if next == Page::Home { 0. } else { 1. },
            Instant::now(),
            motion,
        );
        self.panel.replay(false);
        self.reveal.replay(motion);
    }

    pub(super) fn turn(&mut self, forward: bool, motion: bool) {
        self.direction = if forward { 1. } else { -1. };
        self.reveal.replay(motion);
    }
}

struct NavigationIcon {
    key: &'static str,
    art: Option<image::Handle>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Destination {
    Page(Page),
    Quests(Tab),
}

impl Destination {
    fn title(self) -> &'static str {
        match self {
            Self::Quests(Tab::Polestar) => "Polestar",
            Self::Quests(Tab::Questie) => "Questie",
            Self::Quests(Tab::Log) => "Quests",
            Self::Page(Page::Room(SOCIAL)) => "Friends",
            Self::Page(Page::Room(room)) => room.title,
            Self::Page(Page::Settings) => "Settings",
            _ => "Home",
        }
    }

    fn adjacent(self, forward: bool, guide: bool) -> Self {
        use Destination::{Page as RoomPage, Quests};
        use Page::{Room, Settings};
        let rooms = [
            RoomPage(Room(CHARACTER)),
            Quests(Tab::Polestar),
            Quests(Tab::Log),
            RoomPage(Room(SPELLBOOK)),
            RoomPage(Room(BAGS)),
            RoomPage(Room(SOCIAL)),
            RoomPage(Settings),
        ];
        let current = if self == Quests(Tab::Questie) {
            Quests(Tab::Log)
        } else {
            self
        };
        let mut index = rooms
            .iter()
            .position(|r| *r == current)
            .unwrap_or(if forward { rooms.len() - 1 } else { 0 });
        loop {
            index = (index + if forward { 1 } else { rooms.len() - 1 }) % rooms.len();
            if guide || rooms[index] != Quests(Tab::Polestar) {
                return rooms[index];
            }
        }
    }
}

impl Companion {
    pub(super) fn destination(&self) -> Destination {
        if self.page == Page::Room(QUESTS) {
            Destination::Quests(self.rooms.quests.active_tab())
        } else {
            Destination::Page(self.page)
        }
    }

    pub(super) fn visit(&mut self, dest: Destination) -> Task<Message> {
        match dest {
            Destination::Page(page) => self.show(page),
            Destination::Quests(tab) => {
                self.rooms.close_journal();
                let open = self.show(Page::Room(QUESTS));
                if self.page != Page::Room(QUESTS) {
                    return open;
                }
                open.chain(self.update(Message::Room(rooms::Message::Quest(Action::OpenTab(tab)))))
            }
        }
    }

    pub(super) fn binding(&self) -> bool {
        self.page == Page::Room(SPELLBOOK) && self.rooms.book.binding(&self.log.world.fields)
    }

    pub(super) fn can_browse(&self) -> bool {
        self.display != Display::Single
            && self.log.world.in_world
            && !self.binding()
            && !self.rooms.chat.menu_open()
            && !matches!(
                self.page,
                Page::Room(NPC) | Page::EditHome(_) | Page::HomeMenu
            )
            && !(self.page == Page::Room(SPELLBOOK)
                && self
                    .controls
                    .as_ref()
                    .is_some_and(crate::input_controls::InputControls::spell_request_pending))
    }

    pub(super) fn change_room(&mut self, forward: bool) -> Task<Message> {
        if !self.can_browse() {
            return Task::none();
        }
        let dest = self.destination().adjacent(forward, self.pause.polestar);
        self.navigation.direction = if forward { 1. } else { -1. };
        self.visit(dest)
    }

    pub(super) fn start(&self, scale: f32) -> Element<'_, Message> {
        let open = Message::Command(PadPress::Start);
        let title = || text(tr("Start")).font(BOOK).size(36. * scale);
        let caption = row![
            stack![
                container(title().color(Color::BLACK.scale_alpha(0.9)))
                    .padding(iced::padding::top(2. * scale)),
                title().color(Color::from_rgb8(255, 240, 203)),
            ],
            room_glyph("down", 28. * scale, true)
        ]
        .align_y(Alignment::Center)
        .spacing(10. * scale);
        let label = container(caption).style(move |_| {
            container::Style::default()
                .border(iced::border::rounded(20. * scale))
                .shadow(iced::Shadow {
                    color: Color::BLACK.scale_alpha(0.92),
                    offset: Vector::new(0., 2. * scale),
                    blur_radius: 34. * scale,
                })
        });
        let hit = container(
            row![self.navigation.home_art.swirl(false, 86. * scale), label]
                .align_y(Alignment::Center)
                .spacing(10. * scale),
        )
        .padding([6. * scale, 9. * scale]);
        focus::control(
            iced::widget::mouse_area(hit)
                .on_press(open.clone())
                .interaction(mouse::Interaction::Pointer),
            open,
            Some("home-start"),
        )
    }

    pub(super) fn home_strip(&self, scale: f32) -> Element<'_, Message> {
        let fields = &self.log.world.fields;
        let player = &fields["player"];
        let target = &fields["actionbar"]["hudS"]["target"];
        let bar = |unit: &serde_json::Value, enemy: bool| {
            let name = unit["name"].as_str().unwrap_or(tr("Character")).to_owned();
            let level = unit["level"]
                .as_u64()
                .map(|n| format!("  ·  {n}"))
                .unwrap_or_default();
            let hp = unit["hp"].as_u64();
            let max = unit["hpMax"].as_u64().filter(|n| *n > 0);
            let power = unit["mpMax"]
                .as_u64()
                .or_else(|| unit["powerMax"].as_u64())
                .filter(|n| *n > 0);
            // Some game builds only disclose maxima. An unknown current value must
            // never look like an empty or full bar.
            let stats = match (hp, max) {
                (Some(h), Some(m)) => format!("{h} / {m} HP"),
                (_, Some(m)) => format!("{} {m} HP", tr("Max")),
                _ => unit["class"].as_str().unwrap_or_default().to_owned(),
            };
            let gauge = |value: u64, max: u64, color: Color| {
                let light = |v: f32| v + (1. - v) * 0.44;
                let sheen = Color::from_rgb(light(color.r), light(color.g), light(color.b));
                let fill = iced::gradient::Linear::new(iced::Degrees(180.))
                    .add_stop(0., sheen)
                    .add_stop(0.28, color)
                    .add_stop(1., color.scale_alpha(0.67));
                iced::widget::progress_bar(0.0..=1.0, (value.min(max) as f32) / (max as f32))
                    .height(15. * scale)
                    .style(move |theme| iced::widget::progress_bar::Style {
                        background: skin::colors(theme).ink.into(),
                        bar: fill.into(),
                        border: Border {
                            color: skin::colors(theme).edge,
                            width: 0.7,
                            radius: 2.0.into(),
                        },
                    })
            };
            let color = if enemy {
                Color::from_rgb8(194, 76, 53)
            } else {
                Color::from_rgb8(78, 158, 83)
            };
            column![
                row![
                    text(format!("{name}{level}"))
                        .font(BOOK)
                        .style(book_title)
                        .size(35. * scale)
                        .width(Fill)
                        .wrapping(text::Wrapping::None),
                    text(stats).size(20. * scale).wrapping(text::Wrapping::None)
                ]
                .align_y(Alignment::Center)
            ]
            .push_maybe(hp.zip(max).map(|(h, m)| gauge(h, m, color)))
            .push_maybe(
                unit["mp"]
                    .as_u64()
                    .zip(power)
                    .map(|(n, m)| gauge(n, m, Color::from_rgb8(59, 119, 210))),
            )
            .spacing(4. * scale)
            .width(Fill)
        };
        let left = button(bar(player, false))
            .width(Fill)
            .padding(10. * scale)
            .style(button::text)
            .on_press(Message::Show(Page::Room(CHARACTER)));
        let browse = button(
            column![
                text(tr("Home").to_uppercase())
                    .size(23. * scale)
                    .style(book_title),
                text(format!("{} · {}", tr("Select"), tr("Browse"))).size(19. * scale),
            ]
            .align_x(Alignment::Center)
            .spacing(6. * scale),
        )
        .padding(12. * scale)
        .style(button::text)
        .on_press(Message::Command(PadPress::Select));
        let right: Element<Message> = if !self.settings.prefs.hide_target
            && target["name"].as_str().is_some_and(|n| !n.is_empty())
        {
            container(bar(target, true))
                .padding(10. * scale)
                .width(Fill)
                .into()
        } else {
            button(
                row![
                    room_glyph("chat", 35. * scale, true),
                    text(tr("Chat")).size(26. * scale)
                ]
                .spacing(12. * scale)
                .align_y(Alignment::Center),
            )
            .padding(14. * scale)
            .style(button::text)
            .on_press(Message::Show(Page::Room(CHAT)))
            .into()
        };
        let right = container(right).align_right(Fill);
        container(
            row![
                surface::surface(
                    left.into(),
                    Vector::new(-135. * scale * self.navigation.compact.eased(), 0.),
                    false
                ),
                browse,
                surface::surface(
                    right.into(),
                    Vector::new(135. * scale * self.navigation.compact.eased(), 0.),
                    false
                )
            ]
            .spacing(20. * scale)
            .align_y(Alignment::Center),
        )
        .padding([0., 15. * scale])
        .center_y(Navigation::BAR * scale)
        .width(Fill)
        .style(shell)
        .into()
    }

    pub(super) fn reveal_room<'a>(
        &self,
        main: Element<'a, Message>,
        scale: f32,
    ) -> Element<'a, Message> {
        if self.page == Page::Home {
            return main;
        }
        let t = self.reveal_progress();
        let offset = (1. - t) * self.navigation.direction * 124. * scale;
        let swipe = self.can_browse() && matches!(self.page, Page::Room(BAGS | SOCIAL | SPELLBOOK));
        let panel = if self.reduced_motion() {
            1.
        } else {
            self.navigation.panel.eased()
        };
        surface::reveal(
            main,
            Vector::new(offset, (1. - panel) * 42. * scale),
            swipe,
            t.min(panel),
        )
    }

    pub(super) fn panel(&self) -> impl PartialEq + use<> {
        (
            (self.page == Page::Room(QUESTS)).then(|| self.rooms.quests.panel()),
            (self.page == Page::Room(SPELLBOOK)).then(|| (self.rooms.book.panel(), self.binding())),
            (self.page == Page::Room(SOCIAL)).then(|| self.rooms.social.panel()),
            (self.page == Page::Room(BAGS)).then(|| self.rooms.bag_panel()),
        )
    }

    pub(super) fn reveal_progress(&self) -> f32 {
        if self.reduced_motion() {
            1.
        } else {
            self.navigation.reveal.eased()
        }
    }

    pub(super) fn masthead(&self, scale: f32) -> Element<'_, Message> {
        let home = self.page == Page::Home;
        let t = if self.reduced_motion() || !self.navigation.compact.moving() {
            return if home {
                self.home_strip(scale)
            } else {
                self.heading(scale)
            };
        } else {
            self.navigation.compact.eased()
        };
        let height = (Navigation::BAR + (Navigation::HEADING - Navigation::BAR) * t) * scale;
        let outgoing = surface::surface(
            self.home_strip(scale),
            Vector::new(0., -Navigation::BAR * scale * t),
            false,
        );
        let incoming = surface::surface(
            self.heading(scale),
            Vector::new(0., Navigation::HEADING * scale * (1. - t)),
            false,
        );
        container(stack![outgoing, incoming])
            .clip(true)
            .height(height)
            .width(Fill)
            .into()
    }

    pub(super) fn heading(&self, scale: f32) -> Element<'_, Message> {
        let current = if self.page == Page::Home {
            // Slide the previous title out while Home's vitals move into place.
            if self.navigation.last == Page::Room(QUESTS) {
                Destination::Quests(self.rooms.quests.active_tab())
            } else {
                Destination::Page(self.navigation.last)
            }
        } else {
            self.destination()
        };
        let quest = matches!(current, Destination::Quests(_)) && self.rooms.quest_room("quests");
        let groups = if quest {
            self.rooms.quests.groups()
        } else {
            None
        };
        let (shoulders, _) = self.controller.display().glyphs.shoulders();
        let neighbor = |forward: bool| {
            let next = current.adjacent(forward, self.pause.polestar);
            let badge = container(
                text(shoulders[forward as usize])
                    .size(22. * scale)
                    .font(BOLD)
                    .style(book_title),
            )
            .padding([6. * scale, 10. * scale])
            .style(move |theme| {
                container::Style::default()
                    .background(Color::BLACK.scale_alpha(0.50))
                    .border(
                        Border::default()
                            .color(skin::colors(theme).edge)
                            .rounded(10. * scale)
                            .width(1.),
                    )
            });
            let name = text(groups.map_or_else(
                || tr(next.title()),
                |names| names[if forward { 2 } else { 0 }],
            ))
            .size(29. * scale)
            .wrapping(text::Wrapping::None);
            let body = if forward {
                row![Space::with_width(Fill), name, badge]
            } else {
                row![badge, name, Space::with_width(Fill)]
            };
            button(body.align_y(Alignment::Center).spacing(12. * scale))
                .width(Fill)
                .padding([12. * scale, 26. * scale])
                .style(button::text)
                .on_press(if groups.is_some() {
                    Message::Command(if forward {
                        PadPress::PageRight
                    } else {
                        PadPress::PageLeft
                    })
                } else {
                    Message::ChangeRoom(forward)
                })
        };
        let key = match current {
            Destination::Page(Page::Room(room)) => room.key,
            Destination::Quests(_) => "quests",
            _ => "settings",
        };
        let size = 75. * scale;
        let icon: Element<Message> = self
            .navigation
            .icons
            .iter()
            .find(|i| i.key == key)
            .and_then(|i| i.art.clone())
            .map_or_else(
                || room_glyph(key, size * 0.8, true).into(),
                |art| {
                    image(skin::icon::framed(art))
                        .width(size)
                        .height(size)
                        .into()
                },
            );
        let icon = if current == Destination::Quests(Tab::Polestar) {
            guide_icon(size).into()
        } else {
            icon
        };
        let title = || {
            text(groups.map_or_else(|| tr(current.title()), |names| names[1]))
                .size(52. * scale)
                .font(BOOK)
        };
        let title = button(
            row![
                icon,
                stack![
                    container(title().color(Color::BLACK.scale_alpha(0.87)))
                        .padding(iced::padding::top(2. * scale)),
                    title().style(book_title)
                ],
                room_glyph("focus", 26. * scale, true)
            ]
            .spacing(12. * scale)
            .align_y(Alignment::Center),
        )
        .on_press_maybe(
            self.can_browse()
                .then_some(Message::Command(PadPress::Start)),
        )
        .padding([10. * scale, 18. * scale])
        .style(button::text);
        let browse = self.can_browse()
            && match current {
                Destination::Quests(_) => {
                    quest && (!self.rooms.quests.owns_bumpers() || groups.is_some())
                }
                Destination::Page(
                    Page::Room(CHARACTER | SOCIAL | SPELLBOOK | BAGS) | Page::Settings,
                ) => true,
                _ => false,
            };
        let side = |right| {
            if browse {
                Element::from(neighbor(right))
            } else {
                Space::with_width(Fill).into()
            }
        };
        let t = self.reveal_progress();
        let lockup = surface::reveal(
            title.into(),
            Vector::new(self.navigation.direction * (1. - t) * 76. * scale, 0.),
            false,
            t,
        );
        let height = Navigation::HEADING * scale;
        let body = container(row![side(false), lockup, side(true)].align_y(Alignment::Center))
            .width(Fill)
            .center_y(height);
        let guide = current == Destination::Quests(Tab::Polestar);
        let ground = container(Space::new(Fill, height)).style(move |theme| {
            if guide && skin::is_classic(theme) {
                container::Style::default().background(Color::from_rgb8(9, 19, 25))
            } else {
                shell(theme)
            }
        });
        let edge = container(Space::new(Fill, (2. * scale).max(1.))).style(|theme| {
            container::Style::default().background(skin::colors(theme).edge.scale_alpha(0.8))
        });
        stack![ground]
            .push_maybe(guide.then(|| {
                image(SKY.clone())
                    .width(Fill)
                    .height(height)
                    .content_fit(iced::ContentFit::Cover)
                    .opacity(0.52_f32)
            }))
            .push(body)
            .push(container(edge).align_bottom(Fill))
            .into()
    }

    pub(super) fn commands(&self, scale: f32, back: bool) -> Element<'_, Message> {
        use Face::{A, B, X, Y};
        let keys = match self.destination() {
            Destination::Page(Page::Room(BAGS)) => self
                .rooms
                .bag_commands(&self.log.world, self.controls.as_ref()),
            Destination::Page(Page::Room(SPELLBOOK)) => {
                self.rooms.book.commands(&self.log.world.fields)
            }
            Destination::Page(Page::Room(SOCIAL)) => self.rooms.social.commands(),
            Destination::Quests(_) if self.rooms.quest_room("quests") => {
                self.rooms.quests.commands(&self.log.world)
            }
            Destination::Page(Page::Settings) => Commands::new("Select", "Back", "", ""),
            _ => Commands::new("Select", if back { "Back" } else { "Home" }, "", ""),
        };
        let command = |face, label: &'static str, press| {
            let badge = self.controller.display().glyphs.badge(face);
            let ink = match face {
                A => Color::from_rgb8(148, 224, 116),
                B => Color::from_rgb8(255, 138, 115),
                X => Color::from_rgb8(134, 199, 255),
                Y => Color::from_rgb8(255, 210, 85),
            };
            let mark = container(
                text(badge.symbol)
                    .size(25. * scale)
                    .font(BOLD)
                    .color(ink)
                    .shaping(text::Shaping::Advanced),
            )
            .center_x(45. * scale)
            .center_y(45. * scale)
            .style(move |_| {
                container::Style::default().border(Border {
                    radius: 34.0.into(),
                    color: ink.scale_alpha(0.83),
                    width: 1.,
                })
            });
            button(
                row![
                    mark,
                    text(tr(label))
                        .size(26. * scale)
                        .font(Font {
                            weight: iced::font::Weight::Semibold,
                            ..Font::DEFAULT
                        })
                        .wrapping(text::Wrapping::None)
                ]
                .align_y(Alignment::Center)
                .spacing(10. * scale),
            )
            .padding([10. * scale, 9. * scale])
            .width(Fill)
            .style(button::text)
            .on_press(Message::Command(press))
        };
        let primary = row![]
            .push_maybe(
                keys.a
                    .map(|name| command(A, name, PadPress::Navigate(PadButton::Accept))),
            )
            .push(command(B, keys.b, PadPress::Navigate(PadButton::Back)));
        let others = (keys.x.is_some() || keys.y.is_some()).then(|| {
            row![]
                .push_maybe(keys.x.map(|name| command(X, name, PadPress::FaceLeft)))
                .push_maybe(keys.y.map(|name| command(Y, name, PadPress::FaceTop)))
        });
        column![primary]
            .push_maybe(others)
            .width(506. * scale)
            .into()
    }

    pub(super) fn room_bar(&self, scale: f32, back: bool, wheel: bool) -> Element<'_, Message> {
        let layout = self.settings.bottom.layout();
        let mut compact = if self.reduced_motion() {
            1.
        } else {
            self.navigation.compact.eased()
        };
        if self.full_wings() {
            compact = 0.;
        }
        let casting = !wheel
            && self.can_browse()
            && self
                .controls
                .as_ref()
                .is_some_and(crate::input_controls::InputControls::can_touch_cast);
        let band = self.dashboard.room_wings(
            scale,
            self.controller.display(),
            layout.rest,
            self.settings.bottom.preferences(),
            compact,
            casting,
        );
        let controls = if wheel {
            self.pause.shortcuts(scale)
        } else {
            self.commands(scale, back)
        };
        let progress = if self.full_wings() {
            self.reveal_progress()
        } else {
            ((compact - 0.30) / 0.70)
                .clamp(0., 1.)
                .min(self.reveal_progress())
        };
        let progress = if self.reduced_motion() {
            1.
        } else {
            progress.min(self.navigation.panel.eased())
        };
        let controls = surface::reveal(
            controls,
            Vector::new(0., (1. - progress) * 84. * scale),
            false,
            progress,
        );
        if self.full_wings() {
            Element::from(column![container(controls).center_x(Fill), band])
        } else {
            Element::from(stack![
                band,
                container(controls).center_x(Fill).center_y(Fill)
            ])
        }
    }
}

fn book_title(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(if skin::is_classic(theme) {
            Color::from_rgb8(255, 225, 166)
        } else {
            skin::colors(theme).accent
        }),
    }
}

const BOLD: Font = Font {
    weight: iced::font::Weight::Bold,
    ..Font::DEFAULT
};
const SKY_BYTES: &[u8] = include_bytes!("../../art/polestar-sky.jpg");
static HALL: LazyLock<image::Handle> = LazyLock::new(|| {
    let image =
        ::image::load_from_memory(include_bytes!("../../thirdparty/sreyes/hall-of-thanes.jpg"))
            .expect("bundled hall")
            .thumbnail(960, 640)
            .into_rgba8();
    image::Handle::from_rgba(image.width(), image.height(), image.into_raw())
});
pub(super) static SKY: LazyLock<image::Handle> = LazyLock::new(|| bundled_image(SKY_BYTES));

pub(super) fn guide_icon(size: f32) -> iced::widget::Image {
    static ICON: LazyLock<image::Handle> = LazyLock::new(|| {
        let art = ::image::load_from_memory(SKY_BYTES)
            .expect("bundled Polestar sky")
            .crop_imm(608, 0, 192, 192)
            .into_rgba8();
        skin::icon::framed(image::Handle::from_rgba(192, 192, art.into_raw()))
    });
    image(ICON.clone()).width(size).height(size)
}

fn shell(theme: &Theme) -> container::Style {
    let colors = skin::colors(theme);
    let [top, bottom] = if skin::is_classic(theme) {
        [Color::from_rgb8(33, 26, 23), Color::from_rgb8(16, 12, 14)]
    } else {
        [colors.panel, colors.ink]
    };
    container::Style::default().background(
        iced::gradient::Linear::new(iced::Radians(std::f32::consts::PI))
            .add_stop(0., top.scale_alpha(0.73))
            .add_stop(1., bottom.scale_alpha(0.88)),
    )
}

pub(in crate::companion) fn art_handle(assets: &Path, relative: &str) -> Option<image::Handle> {
    Art::from_env(assets).handle(relative)
}

pub(in crate::companion) fn kit_art(assets: &Path, key: &str) -> Option<image::Handle> {
    Art::from_env(assets).kit(key)
}

pub(in crate::companion) fn icon_art(assets: &Path, key: &str) -> Option<image::Handle> {
    Art::from_env(assets).icon(key)
}

struct Art<'a> {
    assets: &'a Path,
    pack: Option<PathBuf>,
}

impl<'a> Art<'a> {
    fn from_env(assets: &'a Path) -> Self {
        Self {
            assets,
            pack: std::env::var_os("DSF_ART_DIR").map(PathBuf::from),
        }
    }

    fn handle(&self, relative: &str) -> Option<image::Handle> {
        self.pack
            .as_deref()
            .into_iter()
            .chain([self.assets])
            .map(|root| root.join(relative))
            .find(|file| file.is_file())
            .map(image::Handle::from_path)
    }

    fn kit(&self, key: &str) -> Option<image::Handle> {
        self.handle(&format!("ui/kit/{key}.png"))
    }

    fn icon(&self, key: &str) -> Option<image::Handle> {
        self.kit(&format!("ricon_{key}"))
            .or_else(|| self.kit(&format!("icon_{key}")))
            .or_else(|| {
                (key == "home").then(|| bundled_image(include_bytes!("../../art/home_swirl.png")))
            })
    }
}

fn bundled_image(bytes: &'static [u8]) -> image::Handle {
    image::Handle::from_bytes(bytes)
}

struct HomeArt {
    blue: image::Handle,
    red: image::Handle,
}

impl HomeArt {
    fn new() -> Self {
        Self {
            blue: lit_swirl(
                include_bytes!("../../art/home_live_base.png"),
                include_bytes!("../../art/home_live_flare.png"),
            ),
            red: lit_swirl(
                include_bytes!("../../art/home_live_red_base.png"),
                include_bytes!("../../art/home_live_red_flare.png"),
            ),
        }
    }

    fn swirl(&self, red: bool, size: f32) -> iced::widget::Image {
        let art = if red { &self.red } else { &self.blue };
        image(art.clone()).width(size).height(size)
    }
}

fn lit_swirl(stone: &'static [u8], light: &[u8]) -> image::Handle {
    let (Ok(base), Ok(flare)) = (
        ::image::load_from_memory(stone),
        ::image::load_from_memory(light),
    ) else {
        return bundled_image(stone);
    };
    let mut base = base.to_rgba8();
    let flare = flare.to_rgb8();
    if base.dimensions() != flare.dimensions() {
        return bundled_image(stone);
    }
    // Screen the flare into the stone while preserving the stone's alpha.
    for (pixel, light) in base.pixels_mut().zip(flare.pixels()) {
        for index in 0..3 {
            let dark = 255 - u16::from(pixel[index]);
            let glow = 255 - u16::from(light[index]);
            pixel[index] = (255 - dark * glow / 255) as u8;
        }
    }
    image::Handle::from_rgba(base.width(), base.height(), base.into_raw())
}

pub(in crate::companion) struct RoomGlyph {
    key: &'static str,
    active: bool,
}

impl canvas::Program<Message> for RoomGlyph {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = paint::frame(renderer, bounds);
        let center = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let colors = skin::colors(theme);
        let color = if self.active {
            colors.accent
        } else {
            colors.muted
        };
        draw_glyph(&mut frame, self.key, center, bounds.width, color);
        vec![frame.into_geometry()]
    }
}

pub(in crate::companion) fn room_glyph(
    key: &'static str,
    size: f32,
    active: bool,
) -> canvas::Canvas<RoomGlyph, Message> {
    canvas(RoomGlyph { key, active }).width(size).height(size)
}

fn draw_glyph(frame: &mut canvas::Frame, key: &str, center: Point, size: f32, color: Color) {
    fn trace(path: &mut canvas::path::Builder, points: &[(f32, f32)], closed: bool) {
        let (first, rest) = points.split_first().expect("glyph contains points");
        path.move_to(Point::new(first.0, first.1));
        for &(x, y) in rest {
            path.line_to(Point::new(x, y));
        }
        if closed {
            path.close();
        }
    }

    if matches!(key, "quests" | "macros" | "settings-menu" | "shop") {
        let mark = match key {
            "quests" => "!",
            "shop" => "$",
            _ => "?",
        };
        paint::label(
            frame,
            mark,
            center,
            size,
            color,
            Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            },
        );
        return;
    }

    frame.with_save(|frame| {
        frame.translate(Vector::new(center.x, center.y));
        frame.scale(size / 24.0);
        let glyph = canvas::Path::new(|path| match key {
            "down" => trace(path, &[(-7., -3.), (0., 4.), (7., -3.)], false),
            "more" => {
                for x in [-7.0, 0.0, 7.0] {
                    path.circle(Point::new(x, 0.0), 1.5);
                }
            }
            "check" => trace(path, &[(-8.0, 0.0), (-2.0, 6.0), (9.0, -7.0)], false),
            "leader" => trace(
                path,
                &[
                    (-9.0, -6.0),
                    (-4.0, -1.0),
                    (0.0, -8.0),
                    (4.0, -1.0),
                    (9.0, -6.0),
                    (7.0, 6.0),
                    (-7.0, 6.0),
                ],
                true,
            ),
            "remove" => {
                path.circle(Point::ORIGIN, 9.0);
                trace(path, &[(-5.0, 0.0), (5.0, 0.0)], false);
            }
            "focus" | "clear-focus" => {
                path.circle(Point::ORIGIN, 8.0);
                path.circle(Point::ORIGIN, 2.0);
                if key == "clear-focus" {
                    trace(path, &[(-9.0, 9.0), (9.0, -9.0)], false);
                } else {
                    for i in [-1.0, 1.0] {
                        trace(path, &[(0.0, 6.0 * i), (0.0, 10.0 * i)], false);
                        trace(path, &[(6.0 * i, 0.0), (10.0 * i, 0.0)], false);
                    }
                }
            }
            "map" | "tracking" => {
                path.circle(Point::ORIGIN, 10.8);
                trace(
                    path,
                    &[(4.0, -4.0), (1.4, 1.4), (-4.0, 4.0), (-1.4, -1.4)],
                    true,
                );
            }
            "bags" => {
                trace(
                    path,
                    &[(-7.0, -4.0), (7.0, -4.0), (5.5, 8.0), (-5.5, 8.0)],
                    true,
                );
                path.move_to(Point::new(-3.8, -4.0));
                path.bezier_curve_to(
                    Point::new(-3.8, -10.0),
                    Point::new(3.8, -10.0),
                    Point::new(3.8, -4.0),
                );
            }
            "talents" => {
                trace(path, &[(0.0, 9.0), (0.0, 2.8), (-5.0, -3.8)], false);
                trace(path, &[(0.0, 2.8), (5.0, -3.8)], false);
                for (x, y) in [(-6.0, -6.0), (6.0, -6.0), (0.0, 1.0)] {
                    path.circle(Point::new(x, y), 2.0);
                }
            }
            "settings" => {
                for i in 0..8 {
                    let angle = i as f32 * FRAC_PI_4;
                    let tooth =
                        [(7.2, -0.2), (10.0, -0.2), (10.0, 0.2), (7.2, 0.2)].map(|(r, offset)| {
                            (r * (angle + offset).cos(), r * (angle + offset).sin())
                        });
                    trace(path, &tooth, false);
                }
                path.circle(Point::ORIGIN, 7.2);
                path.circle(Point::ORIGIN, 3.0);
            }
            "character" | "groupfinder" | "guild" => {
                path.circle(Point::new(0.0, -5.7), 3.5);
                path.move_to(Point::new(-2.8, -3.0));
                path.bezier_curve_to(
                    Point::new(-6.0, -1.8),
                    Point::new(-8.0, 3.0),
                    Point::new(-6.8, 8.0),
                );
                path.line_to(Point::new(6.8, 8.0));
                path.bezier_curve_to(
                    Point::new(8.0, 3.0),
                    Point::new(6.0, -1.8),
                    Point::new(2.8, -3.0),
                );
            }
            "professions" | "pvp" => {
                trace(
                    path,
                    &[
                        (-7.0, 8.0),
                        (5.0, -5.0),
                        (2.7, -7.3),
                        (5.0, -9.5),
                        (10.0, -4.5),
                        (7.7, -2.2),
                        (5.0, -5.0),
                    ],
                    false,
                );
                trace(
                    path,
                    &[
                        (7.0, 8.0),
                        (-5.0, -5.0),
                        (-2.7, -7.3),
                        (-5.0, -9.5),
                        (-10.0, -4.5),
                        (-7.7, -2.2),
                        (-5.0, -5.0),
                    ],
                    false,
                );
            }
            "chat" => {
                trace(
                    path,
                    &[
                        (-9.0, -6.0),
                        (9.0, -6.0),
                        (9.0, 4.0),
                        (-2.0, 4.0),
                        (-7.0, 8.0),
                        (-7.0, 4.0),
                        (-9.0, 4.0),
                    ],
                    true,
                );
                trace(path, &[(-5.0, -1.0), (5.0, -1.0)], false);
            }
            "social" | "calendar" | "collections" => {
                for x in [-5.0, 0.0, 5.0] {
                    for y in [-4.0, 1.0, 6.0] {
                        path.circle(Point::new(x, y), 0.72);
                    }
                }
                if key != "social" {
                    path.rectangle(Point::new(-9.0, -8.0), Size::new(18.0, 18.0));
                }
            }
            "controller" | "dpad" => {
                trace(
                    path,
                    &[
                        (-3.0, -9.0),
                        (3.0, -9.0),
                        (3.0, -3.0),
                        (9.0, -3.0),
                        (9.0, 3.0),
                        (3.0, 3.0),
                        (3.0, 9.0),
                        (-3.0, 9.0),
                        (-3.0, 3.0),
                        (-9.0, 3.0),
                        (-9.0, -3.0),
                        (-3.0, -3.0),
                    ],
                    true,
                );
            }
            "clock" => {
                path.circle(Point::ORIGIN, 9.0);
                trace(path, &[(0.0, -6.0), (0.0, 0.0), (4.0, 0.0)], false);
            }
            "power" => {
                path.arc(canvas::path::Arc {
                    center: Point::ORIGIN,
                    radius: 7.0,
                    start_angle: (-0.85_f32).into(),
                    end_angle: 4.0.into(),
                });
                trace(path, &[(0.0, -9.0), (0.0, 0.0)], false);
            }
            "edit" => trace(
                path,
                &[
                    (-8.0, -4.0),
                    (-4.0, -8.0),
                    (7.0, 3.0),
                    (9.0, 9.0),
                    (3.0, 7.0),
                ],
                true,
            ),
            "screens" => trace(
                path,
                &[
                    (0.0, -8.0),
                    (8.0, 0.0),
                    (4.0, 0.0),
                    (4.0, 8.0),
                    (-4.0, 8.0),
                    (-4.0, 0.0),
                    (-8.0, 0.0),
                ],
                true,
            ),
            _ => trace(
                path,
                &[
                    (0.0, -7.5),
                    (2.0, -2.0),
                    (7.5, 0.0),
                    (2.0, 2.0),
                    (0.0, 7.5),
                    (-2.0, 2.0),
                    (-7.5, 0.0),
                    (-2.0, -2.0),
                ],
                true,
            ),
        });
        if matches!(key, "spellbook" | "buffs" | "legacy") {
            frame.fill(&glyph, color);
        } else {
            frame.stroke(
                &glyph,
                canvas::Stroke::default()
                    .with_color(color)
                    .with_width(1.8)
                    .with_line_cap(canvas::LineCap::Round)
                    .with_line_join(canvas::LineJoin::Round),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::companion::settings;

    #[test]
    fn neighbors_are_reversible_and_skip_the_disabled_guide() {
        use Destination::{Page as Direct, Quests};
        for enabled in [false, true] {
            let character = Direct(Page::Room(CHARACTER));
            let mut visit = character;
            for expected in [
                enabled.then_some(Quests(Tab::Polestar)),
                Some(Quests(Tab::Log)),
                Some(Direct(Page::Room(SPELLBOOK))),
                Some(Direct(Page::Room(BAGS))),
                Some(Direct(Page::Room(SOCIAL))),
                Some(Direct(Page::Settings)),
                Some(character),
            ]
            .into_iter()
            .flatten()
            {
                assert_eq!(visit.adjacent(true, enabled), expected);
                assert_eq!(expected.adjacent(false, enabled), visit);
                visit = expected;
            }
        }
    }

    #[test]
    fn start_returns_to_the_room_and_select_recalls_it() {
        let temp = tempfile::tempdir().unwrap();
        let (mut app, _) = Companion::new(
            temp.path().into(),
            Display::Windowed,
            Display::Windowed,
            temp.path().into(),
            false,
            None,
            super::super::REFERENCE_LAYOUT_SIZE,
            settings::State::new(),
        );
        app.log.world.in_world = true;
        let _ = app.show(Page::Room(SOCIAL));
        let _ = app.navigate_pad(PadPress::Start);
        assert_eq!(app.page, Page::HomeMenu);
        let _ = app.navigate_pad(PadPress::Navigate(PadButton::Back));
        assert_eq!(app.page, Page::Room(SOCIAL));
        let _ = app.navigate_pad(PadPress::Select);
        assert_eq!(app.page, Page::Home);
        let _ = app.navigate_pad(PadPress::Select);
        assert_eq!(app.page, Page::Room(SOCIAL));
        let _ = app.navigate_pad(PadPress::PageLeft);
        assert_eq!(app.page, Page::Room(BAGS));
        let _ = app.navigate_pad(PadPress::PageLeft);
        assert_eq!(app.page, Page::Room(SPELLBOOK));
        let _ = app.navigate_pad(PadPress::PageRight);
        assert_eq!(app.page, Page::Room(BAGS));
    }
    #[test]
    fn select_captures_the_last_room_and_bags_hands_off_only_for_options() {
        use crate::input_controls::PadEvent;
        let temp = tempfile::tempdir().unwrap();
        let (mut app, _) = Companion::new(
            temp.path().into(),
            Display::Windowed,
            Display::Windowed,
            temp.path().into(),
            false,
            None,
            super::super::REFERENCE_LAYOUT_SIZE,
            settings::State::new(),
        );
        app.log.world.in_world = true;
        let _ = app.show(Page::Room(SOCIAL));
        let _ = app.show(Page::Home);
        let _ = app.handle_relayed_pad(PadEvent::Browse);
        assert_eq!(app.page, Page::Room(SOCIAL));
        let _ = app.handle_relayed_pad(PadEvent::Press(PadPress::PageLeft));
        assert_eq!(app.page, Page::Room(BAGS));
        assert!(app.relayed_pad);
        let _ = app.handle_relayed_pad(PadEvent::Press(PadPress::Navigate(PadButton::Back)));
        assert_eq!(app.page, Page::Home);
        assert!(!app.relayed_pad);
        let _ = app.handle_relayed_pad(PadEvent::Browse);
        assert_eq!(app.page, Page::Room(BAGS));
        let _ = app.handle_relayed_pad(PadEvent::Press(PadPress::FaceLeft));
        assert!(app.rooms.bag_options_open());
        assert!(!app.relayed_pad);
    }
}

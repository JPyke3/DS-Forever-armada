use std::sync::LazyLock;

use crate::companion::{
    Message,
    bottom::{Docks, Pane, Part, Quest},
    controller::Kind,
};
use crate::skin;
use iced::widget::{Column, Space, column, container, image, row, stack, text};
use iced::{Color, Element, Fill, Length};

macro_rules! preview {
    ($file:literal) => {{
        static HANDLE: LazyLock<image::Handle> = LazyLock::new(|| {
            image::Handle::from_bytes(
                include_bytes!(concat!("../../../../art/settings/", $file, ".png")).as_slice(),
            )
        });
        &*HANDLE
    }};
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::companion) enum Picture {
    Theme,
    Display,
    Home,
    Rest,
    Swing,
    Clock,
    Xp,
    ResetHome,
    Bags,
    Quest(Docks),
    Map,
    Hud,
    Target,
    Party,
    Navigation,
    Windows,
    Buttons,
    Glyphs,
    SmartY,
    Hold,
    Wheel(Kind),
    Pet,
    Combat,
    Polestar,
    Spoken,
    Manners,
    Sparkles,
    AddonGraphics,
    Graphics,
    QuestTrail,
    LevelSmith,
    Frames,
    Memory,
    VideoMemory,
}

impl Picture {
    pub(super) fn key(self) -> Self {
        match self {
            Self::Quest(_) => Self::Quest(Docks::default()),
            _ => self,
        }
    }

    pub(super) fn view(self, width: Length, height: Length) -> Element<'static, Message> {
        let handle = match self {
            Self::Theme => preview!("theme"),
            Self::Display => preview!("display"),
            Self::Home | Self::ResetHome => preview!("home"),
            Self::Bags => {
                return container(crate::companion::navigation::room_glyph("bags", 74., true))
                    .center_x(width)
                    .center_y(height)
                    .into();
            }
            Self::Rest => preview!("rest"),
            Self::Swing => preview!("swing"),
            Self::Clock => preview!("clock"),
            Self::Xp => preview!("xp"),
            Self::Quest(docks) => {
                return container(quest_picture(docks))
                    .width(width)
                    .height(height)
                    .into();
            }
            Self::Map => preview!("minimap"),
            Self::Hud => preview!("hud"),
            Self::Target => preview!("target"),
            Self::Party => preview!("party"),
            Self::Navigation => preview!("navigation"),
            Self::Windows => preview!("windows"),
            Self::Buttons => preview!("buttons"),
            Self::Glyphs => preview!("glyphs"),
            Self::SmartY => preview!("smart-y"),
            Self::Hold => preview!("hold"),
            Self::Wheel(Kind::Pause) => preview!("pause-wheel"),
            Self::Wheel(Kind::Item) => preview!("item-wheel"),
            Self::Wheel(Kind::Spell) => preview!("spell-wheel"),
            Self::Wheel(Kind::Left) => preview!("left-wheel"),
            Self::Wheel(Kind::Right) => preview!("right-wheel"),
            Self::Pet => preview!("pet"),
            Self::Combat => preview!("combat"),
            Self::Polestar => preview!("polestar"),
            Self::Spoken => preview!("spoken"),
            Self::Manners => preview!("manners"),
            Self::Sparkles => preview!("sparkles"),
            Self::AddonGraphics => preview!("addon-graphics"),
            Self::Graphics => preview!("graphics"),
            Self::QuestTrail => preview!("quest-trail"),
            Self::LevelSmith => preview!("levelsmith"),
            Self::Frames => preview!("frames"),
            Self::Memory | Self::VideoMemory => preview!("memory"),
        };
        image(handle.clone()).width(width).height(height).into()
    }
}

fn quest_picture(docks: Docks) -> Element<'static, Message> {
    let block = |color: Color, height: Length| {
        container(Space::new(Fill, height))
            .style(move |_| container::Style::default().background(color))
    };
    let card = || {
        container(
            row![
                text("!").size(16).style(skin::accent_text),
                block(Color::from_rgb8(146, 202, 242), 3.into()),
            ]
            .align_y(iced::Alignment::Center)
            .spacing(5),
        )
        .padding([0, 6])
        .width(Fill)
        .style(skin::panel)
    };
    let pane = |pane| {
        let mut parts = Column::new().spacing(3).width(Fill).height(Fill);
        for part in docks.column(pane, docks.quest.needs_party()) {
            parts = match part {
                Part::Body(Pane::Chat) => parts.push(
                    container(
                        column![
                            Space::with_height(Fill),
                            block(Color::from_rgb8(163, 157, 207), 2.into()),
                            block(Color::from_rgb8(152, 139, 109), 2.into()).max_width(44),
                        ]
                        .spacing(4),
                    )
                    .padding(6)
                    .height(Fill)
                    .style(skin::panel),
                ),
                Part::Body(Pane::Map) => parts.push(stack![
                    image(preview!("minimap").clone())
                        .content_fit(iced::ContentFit::Fill)
                        .width(Fill)
                        .height(Fill),
                    column![block(Color::from_rgb8(73, 95, 121), 10.into())]
                        .push_maybe((docks.quest == Quest::Map).then(card))
                        .spacing(3)
                        .padding(4),
                ]),
                Part::Quest => parts.push(card()),
                Part::Party => parts.push(block(Color::from_rgb8(58, 149, 159), 12.into())),
            };
        }
        parts
    };
    let [left, right] = docks.panes();
    row![pane(left), pane(right)]
        .spacing(4)
        .padding(4)
        .height(Fill)
        .into()
}

use std::sync::LazyLock;

use crate::companion::{Message, controller::Kind};
use iced::widget::image;
use iced::{Element, Length};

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
    Quest,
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
    pub(super) fn view(self, width: Length, height: Length) -> Element<'static, Message> {
        let handle = match self {
            Self::Theme => preview!("theme"),
            Self::Display => preview!("display"),
            Self::Home | Self::ResetHome | Self::Map => preview!("minimap"),
            Self::Rest => preview!("rest"),
            Self::Swing => preview!("swing"),
            Self::Clock => preview!("clock"),
            Self::Xp => preview!("xp"),
            Self::Quest => preview!("quest-trail"),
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

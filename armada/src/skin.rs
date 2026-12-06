//! Shared Iced styles for the DS Forever launcher and companion.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};

use iced::font::Family;
use iced::gradient::Linear;
use iced::widget::{button, container, text};
use iced::{Background, Border, Color, Font, Radians, Task, Theme, font};

pub const INK: Color = rgb(14, 11, 8);
pub const PANEL: Color = rgb(23, 18, 12);
pub const RAISED: Color = rgb(33, 26, 17);
pub const GOLD: Color = rgb(255, 209, 0);
pub const EDGE: Color = rgb(140, 112, 64);
pub const TEXT: Color = rgb(232, 220, 192);
pub const MUTED: Color = rgb(179, 164, 138);
pub const SERIF: Font = Font {
    family: Family::Serif,
    ..Font::DEFAULT
};
const TITLE_FONT: u8 = 1;
const BODY_FONT: u8 = 2;
static LOADED_FONTS: AtomicU8 = AtomicU8::new(0);

const fn rgb(red: u8, green: u8, blue: u8) -> Color {
    Color::from_rgb(
        red as f32 / 255.0,
        green as f32 / 255.0,
        blue as f32 / 255.0,
    )
}

pub fn theme() -> Theme {
    Theme::custom(
        "DS Forever".into(),
        iced::theme::Palette {
            background: INK,
            text: TEXT,
            primary: EDGE,
            success: Color::from_rgb8(101, 166, 75),
            danger: Color::from_rgb8(186, 54, 42),
        },
    )
}

pub fn heading<'a>(value: impl text::IntoFragment<'a>, size: u16) -> text::Text<'a> {
    text(value)
        .font(title_font())
        .shaping(text::Shaping::Advanced)
        .size(size)
        .color(GOLD)
}

pub fn title_font() -> Font {
    game_font(TITLE_FONT, "Morpheus", SERIF)
}

pub fn body_font() -> Font {
    game_font(BODY_FONT, "Friz Quadrata TT", Font::DEFAULT)
}

fn game_font(kind: u8, name: &'static str, fallback: Font) -> Font {
    if LOADED_FONTS.load(Ordering::Relaxed) & kind != 0 {
        Font::with_name(name)
    } else {
        fallback
    }
}

pub fn load_fonts<M: Send + 'static>(pack: Option<&Path>) -> Task<M> {
    let Some(pack) = pack else {
        return Task::none();
    };
    let folder = pack.join("fonts");
    Task::batch(
        [(TITLE_FONT, "morpheus.ttf"), (BODY_FONT, "frizqt__.ttf")]
            .into_iter()
            .filter(|(kind, _)| LOADED_FONTS.load(Ordering::Relaxed) & kind == 0)
            .filter_map(|(kind, name)| {
                let bytes = fs::read(folder.join(name)).ok()?;
                Some(
                    font::load(bytes)
                        .map(move |result| {
                            if result.is_ok() {
                                LOADED_FONTS.fetch_or(kind, Ordering::Relaxed);
                            }
                        })
                        .discard(),
                )
            }),
    )
}

pub fn panel(_: &Theme) -> container::Style {
    container::Style::default()
        .background(vertical(&[(0.0, RAISED), (0.34, PANEL), (1.0, INK)]))
        .border(Border {
            color: EDGE,
            width: 1.0,
            radius: 4.0.into(),
        })
        .color(TEXT)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Bronze,
    Red,
    Selected,
}

pub fn button_style(kind: Button, status: button::Status) -> button::Style {
    let active = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let (top, bottom, label) = match (kind, status) {
        (_, button::Status::Disabled) => (RAISED, PANEL, MUTED),
        (Button::Red, button::Status::Pressed) => (
            Color::from_rgb8(72, 13, 9),
            Color::from_rgb8(143, 37, 24),
            GOLD,
        ),
        (Button::Red, _) => (
            Color::from_rgb8(if active { 191 } else { 166 }, 48, 33),
            Color::from_rgb8(55, 9, 5),
            GOLD,
        ),
        (Button::Selected, _) => (
            Color::from_rgb8(112, 80, 31),
            Color::from_rgb8(36, 27, 14),
            TEXT,
        ),
        (Button::Bronze, _) if active => (Color::from_rgb8(67, 47, 24), PANEL, GOLD),
        (Button::Bronze, _) => (RAISED, INK, TEXT),
    };
    button::Style {
        background: Some(vertical(&[(0.0, top), (1.0, bottom)])),
        text_color: label,
        border: Border {
            color: if active || kind == Button::Selected {
                GOLD
            } else {
                EDGE
            },
            width: 1.0,
            radius: 4.0.into(),
        },
        ..button::Style::default()
    }
}

fn vertical(stops: &[(f32, Color)]) -> Background {
    Linear::new(Radians(std::f32::consts::PI))
        .add_stops(
            stops
                .iter()
                .map(|&(offset, color)| iced::gradient::ColorStop { offset, color }),
        )
        .into()
}

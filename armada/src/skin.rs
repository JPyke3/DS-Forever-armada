//! Shared Iced styles for the Respec launcher and companion.

mod button_art;
pub(crate) mod icon;

pub(crate) use button_art::ButtonArt;

use std::fs;
use std::path::Path;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU8, Ordering};

use iced::font::Family;
use iced::gradient::Linear;
use iced::theme::{
    Palette,
    palette::{Extended, Pair},
};
use iced::widget::{button, container, text};
use iced::{Background, Border, Color, Font, Radians, Task, Theme, font};

pub(crate) const APP_TITLE: &str = "Respec: Forever";
pub(crate) const APP_ID: &str = "io.github.JPyke3.Respec";
pub(crate) const LOGO: &[u8] = include_bytes!("../io.github.JPyke3.Respec.png");

pub(crate) fn idle_logo<Message: 'static>() -> iced::Element<'static, Message> {
    use iced::widget::{Space, column, image};
    use iced::{Fill, Length::FillPortion};

    static MARK: LazyLock<image::Handle> = LazyLock::new(|| image::Handle::from_bytes(LOGO));
    let padding = || Space::with_height(FillPortion(3));
    let mark = image(MARK.clone())
        .width(Fill)
        .height(FillPortion(2))
        .content_fit(iced::ContentFit::Contain)
        .opacity(0.32_f32);
    container(column![padding(), mark, padding()])
        .center(Fill)
        .style(|_| container::Style::default().background(Color::BLACK))
        .into()
}

pub(crate) static WINDOW_ICON: LazyLock<iced::window::Icon> = LazyLock::new(|| {
    let icon = image::load_from_memory(LOGO)
        .expect("bundled Respec logo")
        .thumbnail(96, 96)
        .into_rgba8();
    let (width, height) = icon.dimensions();
    iced::window::icon::from_rgba(icon.into_raw(), width, height).expect("RGBA window icon")
});

pub const INK: Color = rgb(14, 11, 8);
pub const PANEL: Color = rgb(23, 18, 12);
pub const RAISED: Color = rgb(33, 26, 17);
pub const GOLD: Color = rgb(255, 209, 0);
pub const EDGE: Color = rgb(140, 112, 64);
pub const TEXT: Color = rgb(232, 220, 192);
pub const MUTED: Color = rgb(179, 164, 138);
pub(crate) const BOOK: Font = Font {
    family: Family::Name("EB Garamond"),
    weight: iced::font::Weight::Bold,
    ..Font::DEFAULT
};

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

const CLASSIC: Palette = Palette {
    background: INK,
    text: TEXT,
    primary: EDGE,
    success: rgb(101, 166, 75),
    danger: rgb(186, 54, 42),
};

static CLASSIC_THEME: LazyLock<Theme> = LazyLock::new(|| Theme::custom("Respec".into(), CLASSIC));

pub fn classic_theme() -> Theme {
    CLASSIC_THEME.clone()
}

pub fn is_classic(theme: &Theme) -> bool {
    theme == &*CLASSIC_THEME
}

#[derive(Clone, Copy)]
pub(crate) struct Colors {
    pub ink: Color,
    pub field: Color,
    pub panel: Color,
    pub raised: Color,
    pub selected: Color,
    pub accent: Color,
    pub edge: Color,
    pub edge_dim: Color,
    pub text: Color,
    pub muted: Color,
    pub focus: Color,
    pub action: Color,
}

impl Colors {
    pub fn theme(self, name: &str) -> Theme {
        let palette = Palette {
            background: self.ink,
            text: self.text,
            primary: self.accent,
            ..CLASSIC
        };
        Theme::custom_with_fn(name.to_owned(), palette, |palette| {
            let mut extended = Extended::generate(palette);
            // Keep the Respec colors in Iced's matching widget roles.
            extended.background.base = Pair::new(self.ink, self.text);
            extended.background.weak = Pair::new(self.panel, self.text);
            extended.background.strong = Pair::new(self.raised, self.text);
            extended.primary.weak = Pair::new(self.selected, self.action);
            extended.primary.strong = Pair::new(self.focus, self.ink);
            extended.secondary.base = Pair::new(self.edge, self.ink);
            extended.secondary.weak = Pair::new(self.field, self.muted);
            extended.secondary.strong = Pair::new(self.edge_dim, self.text);
            extended
        })
    }
}

pub fn colors(theme: &Theme) -> Colors {
    if is_classic(theme) {
        return Colors {
            ink: INK,
            field: INK,
            panel: PANEL,
            raised: RAISED,
            selected: rgb(112, 80, 31),
            accent: GOLD,
            edge: EDGE,
            edge_dim: rgb(74, 58, 28),
            text: TEXT,
            muted: MUTED,
            focus: GOLD,
            action: GOLD,
        };
    }
    let palette = theme.palette();
    let extended = theme.extended_palette();
    Colors {
        ink: palette.background,
        field: extended.secondary.weak.color,
        panel: extended.background.weak.color,
        raised: extended.background.strong.color,
        selected: extended.primary.weak.color,
        accent: palette.primary,
        edge: extended.secondary.base.color,
        edge_dim: extended.secondary.strong.color,
        text: palette.text,
        muted: extended.secondary.weak.text,
        focus: extended.primary.strong.color,
        action: extended.primary.weak.text,
    }
}

pub fn heading<'a>(value: impl text::IntoFragment<'a>, size: u16) -> text::Text<'a> {
    text(value)
        .font(title_font())
        .shaping(text::Shaping::Advanced)
        .size(size)
        .style(accent_text)
}

pub fn accent_text(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(colors(theme).accent),
    }
}

pub fn muted_text(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(colors(theme).muted),
    }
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

pub fn panel(theme: &Theme) -> container::Style {
    let colors = colors(theme);
    container::Style::default()
        .background(vertical(&[
            (0.0, colors.raised),
            (0.34, colors.panel),
            (1.0, colors.ink),
        ]))
        .border(Border {
            color: colors.edge,
            width: 1.0,
            radius: 4.0.into(),
        })
        .color(colors.text)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Bronze,
    Red,
    Selected,
}

pub fn button_style(theme: &Theme, kind: Button, status: button::Status) -> button::Style {
    let colors = colors(theme);
    let active = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let (top, bottom, label) = match (kind, status) {
        (_, button::Status::Disabled) => (colors.raised, colors.panel, colors.muted),
        (Button::Selected, _) if !is_classic(theme) => {
            (colors.selected, colors.raised, colors.accent)
        }
        (Button::Bronze, _) if active && !is_classic(theme) => {
            (colors.selected, colors.panel, colors.accent)
        }
        (Button::Red, button::Status::Pressed) => (
            Color::from_rgb8(72, 13, 9),
            Color::from_rgb8(143, 37, 24),
            colors.action,
        ),
        (Button::Red, _) => (
            Color::from_rgb8(if active { 191 } else { 166 }, 48, 33),
            Color::from_rgb8(55, 9, 5),
            colors.action,
        ),
        (Button::Selected, _) => (
            Color::from_rgb8(112, 80, 31),
            Color::from_rgb8(36, 27, 14),
            TEXT,
        ),
        (Button::Bronze, _) if active => (Color::from_rgb8(67, 47, 24), PANEL, GOLD),
        (Button::Bronze, _) => (colors.raised, colors.ink, colors.text),
    };
    button::Style {
        background: Some(vertical(&[(0.0, top), (1.0, bottom)])),
        text_color: label,
        border: Border {
            color: if active || kind == Button::Selected {
                colors.focus
            } else {
                colors.edge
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

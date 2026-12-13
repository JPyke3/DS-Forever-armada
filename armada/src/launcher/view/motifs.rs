use iced::{Color, ContentFit, widget::svg};

use crate::launcher::Section;

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Game,
    Graphics,
    Addons,
    Gear,
    Play,
    User,
    Globe,
    Shield,
    Check,
    Menu,
    Plus,
    Star,
    Folder,
    Down,
    Clock,
    Chip,
    Screen,
    Exit,
    Update,
}

impl Icon {
    pub(super) fn section(section: Section) -> Self {
        match section {
            Section::Game => Self::Game,
            Section::Graphics => Self::Graphics,
            Section::Addons => Self::Addons,
            Section::System => Self::Gear,
        }
    }

    pub(super) fn draw(self, size: f32, ink: Color) -> svg::Svg<'static> {
        let path = match self {
            Self::Game => {
                "M3 3l4 1 12 13-2 2L4 7z M14 20l6-6 M18 18l4 4 M21 3l-4 1-4 4 3 3 4-4z M8 13l-3 4 2 2 4-4 M4 14l6 6 M6 18l-4 4"
            }
            Self::Graphics => {
                "M2 18 9 6l7 12H2z M13 12l3-5 6 11h-6 M6 11l3 2 2-3 M18 3h.01 M17 3a1 1 0 1 0 2 0 1 1 0 1 0-2 0"
            }
            Self::Addons => "M2 7l10-5 10 5-10 5z M2 12l10 5 10-5 M2 17l10 5 10-5",
            Self::Gear => {
                "M9.5 2h5l.6 2.8 2 .9 2.6-1.1 2.4 4.2-2.2 1.9v2.6l2.2 1.9-2.4 4.2-2.6-1.1-2 .9-.6 2.8h-5l-.6-2.8-2-.9-2.6 1.1-2.4-4.2 2.2-1.9v-2.6L1.9 8.8l2.4-4.2 2.6 1.1 2-.9z M8 12a4 4 0 1 0 8 0 4 4 0 1 0-8 0"
            }
            Self::Play => "M5 3.7q0-1.5 1.5-.7L21 11.2q1.3.8 0 1.6L6.5 21Q5 21.8 5 20.3z",
            Self::User => "M7.5 7a4.5 4.5 0 1 0 9 0 4.5 4.5 0 1 0-9 0M3.5 21c.5-10 16.5-10 17 0z",
            Self::Globe => {
                "M2 12a10 10 0 1 0 20 0 10 10 0 1 0-20 0M2 12h20M12 2c-6 5-6 15 0 20 6-5 6-15 0-20"
            }
            Self::Shield => "M12 2 4 5v6c0 6 5 9 8 11 3-2 8-5 8-11V5z M8 11l3 3 5-5",
            Self::Check => "M4 12l5 5L20 6",
            Self::Menu => "M3 6h18M3 12h18M3 18h18",
            Self::Plus => {
                "M8 2h8v6h6v8h-6v6H8v-6H2V8h6z M11 6l1-1 1 1M11 18l1 1 1-1M6 11l-1 1 1 1M18 11l1 1-1 1"
            }
            Self::Star => "M12 1l3 8 8 3-8 3-3 8-3-8-8-3 8-3z",
            Self::Folder => "M2 6V4h7l3 3h10v13H2zM2 10h20",
            Self::Down => "M4 15v5h16v-5M12 2v13l-5-5m5 5 5-5",
            Self::Clock => "M2 12a10 10 0 1 0 20 0 10 10 0 1 0-20 0M12 5v7l5 3",
            Self::Chip => {
                "M5 5h14v14H5z M9 9h6v6H9z M9 2v3m6-3v3m-6 14v3m6-3v3M2 9h3m-3 6h3m14-6h3m-3 6h3"
            }
            Self::Screen => "M2 4h20v13H2zM8 21h8m-4-4v4",
            Self::Exit => "M13 3H4v18h9M10 12h12l-4-4m4 4-4 4",
            Self::Update => {
                "M20 10a8.5 8.5 0 0 0-15-4L3 9M3 4v5h5M4 14a8.5 8.5 0 0 0 15 4l2-3m0 5v-5h-5"
            }
        };
        let fill = if matches!(self, Self::Play) {
            "black"
        } else {
            "none"
        };
        svg(svg::Handle::from_memory(format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="{path}" fill="{fill}" stroke="black" stroke-linejoin="round" stroke-linecap="round" stroke-width="1.7"/></svg>"#
        ).into_bytes())).width(size).height(size).style(move |_, _| svg::Style { color: Some(ink) })
    }
}

pub(super) fn seal(selected: bool) -> svg::Svg<'static> {
    let markup = if selected {
        r##"
        <defs>
            <radialGradient id="lit">
                <stop stop-color="#215676"/><stop offset=".88" stop-color="#0a263e"/><stop offset="1" stop-color="#665944"/>
            </radialGradient>
            <radialGradient id="glow">
                <stop offset=".35" stop-color="#ffbe57" stop-opacity=".6"/><stop offset="1" stop-color="#eb9e43" stop-opacity="0"/>
            </radialGradient>
        </defs>
        <circle cx="60" cy="60" r="60" fill="url(#glow)"/>
        <circle cx="60" cy="60" r="44" fill="#342616" stroke="#dda950" stroke-width="1.6"/>
        <circle cx="60" cy="60" r="40" fill="url(#lit)" stroke="#fff0b8"/>
        <path d="M10 60l6-6 6 6-6 6z M98 60l6-6 6 6-6 6z" fill="#fff3bc"/>
    "##
    } else {
        r##"
        <defs>
            <radialGradient id="dark">
                <stop stop-color="#17273c"/><stop offset="1" stop-color="#07101d"/>
            </radialGradient>
        </defs>
        <circle cx="60" cy="60" r="35" fill="url(#dark)" stroke="#786f55"/>
    "##
    };
    square(120, markup)
}

pub(super) fn wheel() -> svg::Svg<'static> {
    square(
        504,
        r##"
        <defs>
            <radialGradient id="face">
                <stop offset=".36" stop-color="#091a2c"/><stop offset=".95" stop-color="#19354b"/><stop offset="1" stop-color="#0a1322"/>
            </radialGradient>
        </defs>
        <circle cx="252" cy="252" r="250" fill="#08121e" stroke="#b18742" stroke-width="2"/>
        <circle cx="252" cy="252" r="242" fill="url(#face)" stroke="#eec77e" stroke-width="2"/>
        <circle cx="252" cy="252" r="104" fill="#101b2b" stroke="#d2a45d" stroke-width="1.8"/>
    "##,
    )
}

fn square(side: u32, contents: &str) -> svg::Svg<'static> {
    svg(svg::Handle::from_memory(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {side} {side}">{contents}</svg>"#
    ).into_bytes()))
}

pub(super) fn bezel(width: f32, height: f32, ruby: bool) -> svg::Svg<'static> {
    let (top, mid, base, shadow) = if ruby {
        ("#c03927", "#852119", "#400e13", "#471517")
    } else {
        ("#346786", "#1c405c", "#0b2136", "#17171a")
    };
    let w = 600;
    let h = (w as f32 * height / width).round() as i32;
    let cut = |d: i32| {
        let (x, y) = (w - d, h - d);
        let corner = 13 - d / 2;
        let (l, r, b) = (d + corner, x - corner, y - corner);
        format!("M{d} {l}L{l} {d}H{r}L{x} {l}V{b}L{r} {y}H{l}L{d} {b}Z")
    };
    let edge = cut(0);
    let inside = cut(2);
    let face = cut(5);
    svg(svg::Handle::from_memory(format!(r##"
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}">
            <defs>
                <linearGradient id="metal" x2="1" y2=".19">
                    <stop stop-color="#ae6b2b"/><stop offset=".14" stop-color="#ffeab0"/>
                    <stop offset=".55" stop-color="#e49d37"/><stop offset=".88" stop-color="#fff3b9"/><stop offset="1" stop-color="#c38333"/>
                </linearGradient>
                <radialGradient id="face" cx=".35" cy="0" r="1.12">
                    <stop stop-color="{top}"/><stop offset=".65" stop-color="{mid}"/><stop offset="1" stop-color="{base}"/>
                </radialGradient>
            </defs>
            <path fill="url(#metal)" d="{edge}"/>
            <path fill="{shadow}" d="{inside}"/>
            <path fill="url(#face)" stroke="#ffc566" stroke-opacity=".65" d="{face}"/>
        </svg>
    "##).into_bytes())).width(width).height(height).content_fit(ContentFit::Fill)
}

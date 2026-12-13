mod art;
pub(in crate::companion) mod context;

use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
use std::path::Path;

use iced::widget::{canvas, image};
use iced::{Color, Font, Point, Rectangle, Renderer, Size, Theme, Vector, font, mouse, touch};

use super::{Destination, SKY, Tab, bundled_image, draw_glyph, icon_art, kit_art};
use crate::companion::controller::{Badge, ButtonGlyph, Display, Face};
use crate::companion::{
    BUFFS, CALENDAR, CHAT, COLLECTIONS, LEFT_ROOMS, LEGACY, Message, Page, RIGHT_ROOMS, focus,
    paint,
};
use crate::input_controls::{PauseAction, Sector};
use crate::localization::tr;
use crate::skin::{self, SERIF};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::companion) enum WheelControl {
    Resume,
    Previous,
    Next,
    Slice(usize),
    Emotes,
    SitStand,
    Trackpad,
    Keyboard,
    Power,
    EditHome,
    Screens,
}

const CORNERS: [WheelControl; 3] = [
    WheelControl::Power,
    WheelControl::EditHome,
    WheelControl::Screens,
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(in crate::companion) enum Screens {
    #[default]
    Unavailable,
    ToUpper,
    ToLower,
}

#[derive(Clone, Copy)]
struct WheelEntry {
    key: &'static str,
    title: &'static str,
}

impl WheelEntry {
    const fn new(key: &'static str, title: &'static str) -> Option<Self> {
        Some(Self { key, title })
    }

    fn destination(self) -> Option<Destination> {
        match self.key {
            "settings" => return Some(Destination::Page(Page::Settings)),
            "polestar" => return Some(Destination::Quests(Tab::Polestar)),
            "questie" => return Some(Destination::Quests(Tab::Questie)),
            "quests" => return Some(Destination::Quests(Tab::Log)),
            _ => {}
        }
        LEFT_ROOMS
            .iter()
            .chain(RIGHT_ROOMS)
            .chain([&CHAT, &CALENDAR, &BUFFS, &LEGACY, &COLLECTIONS])
            .find(|room| room.key == self.key)
            .map(|room| Destination::Page(Page::Room(*room)))
    }
}

const WHEEL_PAGES: [[Option<WheelEntry>; 8]; 3] = [
    [
        WheelEntry::new("shop", "Shop"),
        WheelEntry::new("legacy", "Legacy"),
        WheelEntry::new("groupfinder", "Group Finder"),
        WheelEntry::new("collections", "Collections"),
        WheelEntry::new("tracking", "Minimap Settings"),
        WheelEntry::new("buffs", "View Buffs"),
        WheelEntry::new("social", "Social"),
        WheelEntry::new("guild", "Communities"),
    ],
    [
        WheelEntry::new("character", "Character"),
        WheelEntry::new("professions", "Professions"),
        WheelEntry::new("bags", "Bags"),
        WheelEntry::new("spellbook", "Spellbook"),
        WheelEntry::new("settings", "Game Menu"),
        WheelEntry::new("chat", "Chat"),
        WheelEntry::new("map", "Quest & Maps"),
        WheelEntry::new("talents", "Talents"),
    ],
    [
        WheelEntry::new("quests", "Quests"),
        WheelEntry::new("macros", "Macros"),
        WheelEntry::new("clock", "Clock"),
        WheelEntry::new("calendar", "Calendar"),
        WheelEntry::new("controller", "Controller"),
        WheelEntry::new("polestar", "Polestar"),
        WheelEntry::new("pvp", "PvP"),
        WheelEntry::new("questie", "Questie"),
    ],
];

const EMOTES: [Option<WheelEntry>; 8] = [
    WheelEntry::new("wave", "Wave"),
    WheelEntry::new("point", "Point"),
    WheelEntry::new("dance", "Dance"),
    WheelEntry::new("cheer", "Cheer"),
    WheelEntry::new("angry", "Angry"),
    WheelEntry::new("chicken", "Chicken"),
    WheelEntry::new("train", "Train"),
    WheelEntry::new("kneel", "Kneel"),
];

const FOOTER: [(WheelControl, usize, &str); 4] = [
    (WheelControl::Emotes, 1, "Emotes"),
    (WheelControl::SitStand, 3, "Sit / Stand"),
    (WheelControl::Trackpad, 0, "Trackpad"),
    (WheelControl::Keyboard, 2, "Keyboard"),
];
const PAGE_NAMES: [&str; 3] = ["World", "Essentials", "Tools"];

const DEFAULT_PAGE: usize = 1;

#[derive(Clone, Copy)]
enum WheelPage {
    Main(usize),
    Emotes,
}

#[derive(Default)]
enum StickAim {
    #[default]
    Idle,
    Aiming,
    WaitForCenter,
}

pub(in crate::companion) struct PauseWheel {
    pub(in crate::companion) direct: bool,
    pub(in crate::companion) polestar: bool,
    pub(in crate::companion) questie: bool,
    pub(in crate::companion) legacy_lock: Option<String>,
    pub(in crate::companion) shop_lock: Option<String>,
    pub(in crate::companion) lift: super::Motion,
    page: WheelPage,
    stick: StickAim,
    pub(in crate::companion) focus: WheelControl,
    screens: Screens,
    art: HashMap<&'static str, image::Handle>,
    stone: image::Handle,
    swirl: image::Handle,
    display: Display,
    back: Option<image::Handle>,
    badge: Badge,
}

impl PauseWheel {
    pub(in crate::companion) fn new(assets: &Path, display: Display) -> Self {
        art::prepare();
        let badge = display.command_badge(Face::B);
        Self {
            direct: false,
            polestar: false,
            questie: false,
            legacy_lock: None,
            shop_lock: Some("Waiting for WoW.".into()),
            page: WheelPage::Main(DEFAULT_PAGE),
            stick: StickAim::Idle,
            focus: WheelControl::Resume,
            screens: Screens::Unavailable,
            lift: super::Motion::new(155, 1.),
            art: WHEEL_PAGES
                .iter()
                .flatten()
                .chain(EMOTES.iter())
                .flatten()
                .filter_map(|entry| {
                    let key = if entry.key == "settings" {
                        "gamemenu"
                    } else {
                        entry.key
                    };
                    let disabled = entry.key != "shop"
                        && entry.destination().is_none()
                        && !EMOTES.iter().flatten().any(|emote| emote.key == entry.key);
                    let handle = disabled
                        .then(|| kit_art(assets, &format!("ricon_{key}_off")))
                        .flatten()
                        .or_else(|| icon_art(assets, key))
                        .or_else(|| icon_art(assets, entry.key))?;
                    Some((entry.key, handle))
                })
                .collect(),
            stone: bundled_image(include_bytes!("../../../art/home_stone_rough_b.png")),
            swirl: super::lit_swirl(
                include_bytes!("../../../art/home_live_base.png"),
                include_bytes!("../../../art/home_live_flare.png"),
            ),
            display,
            back: kit_art(assets, badge.art),
            badge,
        }
    }

    pub(in crate::companion) fn set_display(&mut self, assets: &Path, display: Display) {
        self.display = display;
        self.badge = display.command_badge(Face::B);
        self.back = kit_art(assets, self.badge.art);
    }

    pub(in crate::companion) fn back_badge(&self) -> (Badge, Option<image::Handle>) {
        (self.badge, self.back.clone())
    }

    pub(in crate::companion) fn aim(&mut self, angle: f32) -> bool {
        self.focus_slice((angle / FRAC_PI_4).round() as usize % 8)
    }

    fn focus_slice(&mut self, index: usize) -> bool {
        let selectable = self.selectable(index);
        self.focus = if selectable {
            WheelControl::Slice(index)
        } else {
            WheelControl::Resume
        };
        selectable
    }

    pub(in crate::companion) fn aim_stick(&mut self, sector: Sector) {
        if !matches!(self.stick, StickAim::WaitForCenter) {
            self.stick = StickAim::Aiming;
            self.focus_slice(sector.index());
        }
    }

    pub(in crate::companion) fn center_stick(
        &mut self,
        sector: Sector,
        picks: bool,
    ) -> Option<WheelControl> {
        let was_aiming = matches!(std::mem::take(&mut self.stick), StickAim::Aiming);
        if !was_aiming {
            return None;
        }
        let selected = self.focus_slice(sector.index());
        if picks {
            let control = self.focus;
            self.focus = WheelControl::Resume;
            selected.then_some(control)
        } else {
            None
        }
    }

    pub(in crate::companion) fn open(&mut self) {
        self.page = WheelPage::Main(DEFAULT_PAGE);
        self.stick = StickAim::Idle;
        self.focus = WheelControl::Resume;
    }

    pub(in crate::companion) fn emotes(&mut self) {
        self.page = WheelPage::Emotes;
        self.cancel_stick();
    }

    pub(in crate::companion) fn back_from_emotes(&mut self) -> bool {
        if !matches!(self.page, WheelPage::Emotes) {
            return false;
        }
        self.page = WheelPage::Main(DEFAULT_PAGE);
        self.cancel_stick();
        true
    }

    pub(in crate::companion) fn action(&self, index: usize) -> Option<PauseAction> {
        // The game numbers its emotes counter-clockwise from east, while the wheel starts at north.
        if matches!(self.page, WheelPage::Emotes) && index < 8 {
            Sector::from_index((10 - index) % 8).map(PauseAction::Emote)
        } else {
            None
        }
    }

    pub(in crate::companion) fn destination(&self, index: usize) -> Option<Destination> {
        self.entries()
            .get(index)
            .copied()
            .flatten()
            .filter(|entry| match entry.key {
                "legacy" => self.legacy_lock.is_none(),
                "polestar" => self.polestar,
                "questie" => self.questie,
                _ => true,
            })
            .and_then(WheelEntry::destination)
    }

    pub(in crate::companion) fn shop_page(&self) -> bool {
        matches!(self.page, WheelPage::Main(0))
    }
    pub(in crate::companion) fn shop(&self, index: usize) -> bool {
        self.shop_lock.is_none()
            && self
                .entries()
                .get(index)
                .copied()
                .flatten()
                .is_some_and(|entry| entry.key == "shop")
    }

    fn selectable(&self, index: usize) -> bool {
        self.shop(index) || self.action(index).is_some() || self.destination(index).is_some()
    }

    fn entries(&self) -> &[Option<WheelEntry>; 8] {
        match self.page {
            WheelPage::Main(index) => &WHEEL_PAGES[index],
            WheelPage::Emotes => &EMOTES,
        }
    }

    pub(in crate::companion) fn cancel_stick(&mut self) {
        self.focus = WheelControl::Resume;
        if matches!(self.stick, StickAim::Aiming) {
            self.stick = StickAim::WaitForCenter;
        }
    }

    pub(in crate::companion) fn turn(&mut self, direction: i32) {
        if let WheelPage::Main(page) = self.page {
            self.page = WheelPage::Main(
                (page as i32 + direction).rem_euclid(WHEEL_PAGES.len() as i32) as usize,
            );
            self.cancel_stick();
        }
    }

    pub(in crate::companion) fn set_screens(&mut self, screens: Screens) {
        self.screens = screens;
        if !self.enabled(self.focus) {
            self.focus = WheelControl::Resume;
        }
    }

    pub(in crate::companion) fn screens(&self) -> Screens {
        self.screens
    }

    fn enabled(&self, control: WheelControl) -> bool {
        control != WheelControl::Screens || self.screens != Screens::Unavailable
    }

    pub(in crate::companion) fn move_focus(&mut self, backwards: bool) {
        let mut controls = vec![WheelControl::Resume];
        if matches!(self.page, WheelPage::Main(_)) {
            controls.extend([WheelControl::Previous, WheelControl::Next]);
        }
        controls.extend(
            (0..8)
                .filter(|index| self.selectable(*index))
                .map(WheelControl::Slice),
        );
        controls.extend(FOOTER.map(|(control, _, _)| control));
        controls.extend(CORNERS.into_iter().filter(|control| self.enabled(*control)));
        let current = controls
            .iter()
            .position(|control| *control == self.focus)
            .unwrap_or_default();
        let step = if backwards { controls.len() - 1 } else { 1 };
        self.focus = controls[(current + step) % controls.len()];
    }

    fn at(&self, size: Size, cursor: Point) -> Option<WheelControl> {
        let wheel = WheelLayout::pause(size);
        if matches!(self.page, WheelPage::Main(_)) {
            for control in [WheelControl::Previous, WheelControl::Next] {
                if paint::at(wheel.page_control(control), 150. * wheel.scale).contains(cursor) {
                    return Some(control);
                }
            }
        }
        for control in CORNERS {
            if wheel.corner(control).contains(cursor) {
                return self.enabled(control).then_some(control);
            }
        }
        wheel.hit(cursor).filter(|control| match control {
            WheelControl::Slice(index) => self.selectable(*index),
            _ => true,
        })
    }
}

const PAUSE_REFERENCE_SIZE: Size = Size::new(1000., 616.);
const OUTER: f32 = 294.;
const INNER: f32 = 126.;
const HUB: f32 = 121.2;

struct WheelLayout {
    center: Point,
    scale: f32,
    radius: f32,
    hub: f32,
    footer: f32,
    width: f32,
}

impl WheelLayout {
    fn new(size: Size) -> Self {
        let scale = (size.width / 1280.0).min(size.height / 960.0);
        let footer = size.height - 147.0 * scale;
        Self {
            center: Point::new(size.width / 2.0, (95.0 * scale + footer) / 2.0),
            scale,
            radius: 352.0 * scale,
            hub: 120. * scale,
            footer,
            width: size.width,
        }
    }

    fn pause(size: Size) -> Self {
        let scale = (size.width / PAUSE_REFERENCE_SIZE.width)
            .min(size.height / PAUSE_REFERENCE_SIZE.height);
        Self {
            center: Point::new(size.width / 2., size.height / 2.),
            scale,
            radius: OUTER * scale,
            hub: HUB * scale,
            width: size.width,
            footer: size.height,
        }
    }

    fn page_control(&self, control: WheelControl) -> Point {
        let side = if control == WheelControl::Previous {
            -1.
        } else {
            1.
        };
        self.center
            + Vector::new(
                side * (self.width * 0.5 - 95. * self.scale),
                -9. * self.scale,
            )
    }

    fn corner(&self, control: WheelControl) -> Rectangle {
        let inset = 95. * self.scale;
        let x = match control {
            WheelControl::Power => inset,
            WheelControl::EditHome | WheelControl::Screens => self.width - inset,
            _ => unreachable!("corner control"),
        };
        let y = if control == WheelControl::Screens {
            self.center.y * 2. - 60. * self.scale
        } else {
            60. * self.scale
        };
        paint::at(Point::new(x, y), 124. * self.scale)
    }

    fn hit(&self, cursor: Point) -> Option<WheelControl> {
        let offset = cursor - self.center;
        let distance = offset.x.hypot(offset.y);
        if distance <= self.hub {
            return Some(WheelControl::Resume);
        }
        (distance <= self.radius).then(|| {
            let index = (offset.x.atan2(-offset.y) / FRAC_PI_4)
                .round()
                .rem_euclid(8.0) as usize;
            WheelControl::Slice(index)
        })
    }

    fn wedge(&self, angle: f32, compact: bool) -> impl Iterator<Item = Point> {
        let (inner, outer, half) = if compact {
            (
                112. * self.scale,
                self.radius - 12. * self.scale,
                FRAC_PI_4 / 2. - 0.018,
            )
        } else {
            (INNER * self.scale, self.radius, FRAC_PI_4 * 0.488)
        };
        let angles = (0..=24).map(move |step| angle + half * (step as f32 / 12. - 1.));
        let radial = move |angle: f32, radius: f32| {
            self.center + Vector::new(angle.cos(), angle.sin()) * radius
        };
        angles
            .clone()
            .map(move |a| radial(a, outer))
            .chain(angles.rev().map(move |a| radial(a, inner)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::companion) enum WheelContact {
    Mouse,
    Finger(touch::Finger),
}

fn contact<T: Copy + Eq>(
    pressed: &mut Option<(WheelContact, T)>,
    event: canvas::Event,
    bounds: Rectangle,
    cursor: mouse::Cursor,
    hit: impl Fn(Point) -> Option<T>,
) -> (canvas::event::Status, Option<T>) {
    use canvas::Event::{Mouse, Touch};
    use canvas::event::Status::{Captured, Ignored};
    use mouse::{Button::Left, Event::*};
    use touch::Event::*;

    let mouse_point = || cursor.position_in(bounds);
    let local = |position: Point| {
        bounds
            .contains(position)
            .then(|| position - Vector::new(bounds.x, bounds.y))
    };
    let (contact, point, down) = match event {
        Mouse(ButtonPressed(Left)) => (WheelContact::Mouse, mouse_point(), true),
        Mouse(ButtonReleased(Left)) => (WheelContact::Mouse, mouse_point(), false),
        Mouse(CursorLeft) => (WheelContact::Mouse, None, false),
        Touch(FingerPressed { id, position }) => (WheelContact::Finger(id), local(position), true),
        Touch(FingerLifted { id, position }) => (WheelContact::Finger(id), local(position), false),
        Touch(FingerLost { id, .. }) => (WheelContact::Finger(id), None, false),
        _ => return (Ignored, None),
    };
    let target = point.and_then(hit);
    if down && pressed.is_none() {
        *pressed = target.map(|control| (contact, control));
        return (Captured, None);
    }
    if !down && pressed.is_some_and(|(active, _)| active == contact) {
        let chosen = pressed.take().map(|(_, target)| target);
        return (Captured, target.filter(|_| chosen == target));
    }
    (Ignored, None)
}

struct Highlight {
    focus: Option<WheelControl>,
    hover: Option<WheelControl>,
}

struct RingEntry {
    key: &'static str,
    title: std::borrow::Cow<'static, str>,
    art: Option<image::Handle>,
    enabled: bool,
}

const SEMIBOLD: Font = Font {
    weight: font::Weight::Semibold,
    ..Font::DEFAULT
};

fn label(
    frame: &mut canvas::Frame,
    text: &str,
    center: Point,
    size: f32,
    color: Color,
    font: Font,
) {
    paint::label(
        frame,
        text,
        center + Vector::new(0., size * 0.12),
        size,
        Color::BLACK.scale_alpha(0.8 * color.a),
        font,
    );
    paint::label(frame, text, center, size, color, font);
}

fn prompt(
    frame: &mut canvas::Frame,
    badge: Badge,
    caption: &str,
    center: Point,
    size: f32,
    ink: Color,
) {
    use iced::advanced::text::{self, Paragraph};

    let words = <Renderer as text::Renderer>::Paragraph::with_text(text::Text {
        content: caption,
        size: size.into(),
        bounds: Size::INFINITY,
        font: Font::DEFAULT,
        line_height: Default::default(),
        horizontal_alignment: iced::alignment::Horizontal::Center,
        vertical_alignment: iced::alignment::Vertical::Center,
        shaping: text::Shaping::Basic,
        wrapping: text::Wrapping::None,
    });
    let radius = size * 0.67;
    let gap = size * 0.36;
    let icon = center - Vector::new((words.min_width() + gap) * 0.5, 0.);
    ButtonGlyph::Face(badge).draw_badge(frame, icon, radius);
    let position = center + Vector::new(radius + gap * 0.5, 0.);
    label(frame, caption, position, size, ink, Font::DEFAULT);
}

fn icon_shadow(frame: &mut canvas::Frame, center: Point, size: f32, selected: bool) {
    let (color, offset, spread) = if selected {
        (Color::from_rgb8(255, 189, 57), 0., 0.28)
    } else {
        (Color::BLACK, 0.04, 0.14)
    };
    for step in 1..=6 {
        let blur = size * spread * step as f32 / 6.;
        let rect = paint::at(center + Vector::new(0., size * offset), size + 2. * blur);
        frame.fill(
            &canvas::Path::rounded_rectangle(
                rect.position(),
                rect.size(),
                (size * 0.14 + blur).into(),
            ),
            color.scale_alpha(0.15 - 0.02 * step as f32),
        );
    }
}

impl PauseWheel {
    fn draw_ring(
        &self,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        highlight: Highlight,
        slices: [Option<RingEntry>; 8],
        compact: bool,
    ) -> (canvas::Frame, canvas::Frame) {
        use paint::{at, outline};
        let colors = skin::colors(theme);
        let chrome = |classic, themed| {
            if skin::is_classic(theme) {
                classic
            } else {
                themed
            }
        };
        let layout = if compact {
            WheelLayout::new(bounds.size())
        } else {
            WheelLayout::pause(bounds.size())
        };
        let scale = layout.scale;
        let center = layout.center;
        let mut frame = paint::frame(renderer, bounds);
        if compact {
            frame.fill_rectangle(Point::ORIGIN, bounds.size(), colors.ink);
            let wheel = canvas::Path::circle(center, layout.radius);
            frame.fill(&wheel, chrome(Color::from_rgb8(21, 16, 12), colors.panel));
            outline(
                &mut frame,
                &wheel,
                chrome(Color::from_rgb8(100, 87, 65), colors.edge),
                3.0 * scale,
            );
        }
        let mut caption = None;
        for (index, entry) in slices.iter().enumerate() {
            let angle = index as f32 * FRAC_PI_4 - FRAC_PI_2;
            let direction = Vector::new(angle.cos(), angle.sin());
            let slice = Some(WheelControl::Slice(index));
            let selected = highlight.focus == slice;
            let hovered = highlight.hover == slice;
            let enabled = entry.as_ref().is_some_and(|e| e.enabled);
            let wedge = paint::polygon(layout.wedge(angle, compact));
            if selected || compact || !skin::is_classic(theme) {
                let tint = if selected {
                    focus::GROUND
                } else if hovered {
                    chrome(Color::from_rgb8(151, 87, 32), colors.selected)
                } else if enabled {
                    chrome(Color::from_rgb8(74, 51, 38), colors.field)
                } else {
                    chrome(Color::from_rgb8(32, 27, 24), colors.panel)
                };
                frame.fill(
                    &wedge,
                    canvas::Gradient::Linear(
                        canvas::gradient::Linear::new(center, center + direction * layout.radius)
                            .add_stop(0., colors.ink)
                            .add_stop(0.69, tint)
                            .add_stop(1., colors.ink),
                    ),
                );
            } else if hovered {
                frame.fill(&wedge, Color::from_rgb8(115, 53, 31));
            }
            let (edge, width) = if selected {
                (focus::CYAN, 6.)
            } else if hovered {
                (colors.accent, 2.5)
            } else if compact {
                (chrome(Color::from_rgb8(153, 119, 74), colors.edge_dim), 2.)
            } else {
                (
                    chrome(Color::from_rgb8(177, 138, 80), colors.edge_dim),
                    1.68,
                )
            };
            outline(
                &mut frame,
                &wedge,
                if enabled || compact {
                    edge
                } else {
                    edge.scale_alpha(0.35)
                },
                width * scale,
            );
            let Some(entry) = entry else { continue };
            if selected || (hovered && !matches!(highlight.focus, Some(WheelControl::Slice(_)))) {
                caption = Some(entry.title.as_ref());
            }
            let (radius, lift, icon, font, text_y) = if compact {
                (233., 29., 58., 23., 45.)
            } else {
                (211.2, 14.6, 65.5, 22.8, 50.55)
            };
            let slot = center + direction * (radius * scale);
            let position = slot - Vector::new(0., lift * scale);
            let color = if !enabled {
                colors.muted
            } else if selected {
                Color::WHITE
            } else if compact {
                chrome(Color::from_rgb8(255, 226, 169), colors.accent)
            } else {
                chrome(Color::from_rgb8(255, 235, 169), colors.accent)
            };
            let lift = if selected && !compact {
                self.lift.eased()
            } else {
                0.
            };
            let icon_center = position - Vector::new(0., 4. * scale * lift);
            let side = icon * (1. + 0.13 * lift) * scale;
            if let Some(art) = entry.art.as_ref().or_else(|| self.art.get(entry.key)) {
                if !compact {
                    icon_shadow(&mut frame, icon_center, side, selected);
                }
                let handle = if compact {
                    art.clone()
                } else {
                    skin::icon::framed(art.clone())
                };
                frame.draw_image(
                    at(icon_center, side),
                    iced::advanced::image::Image::new(handle).opacity(if enabled {
                        1.0_f32
                    } else {
                        0.54_f32
                    }),
                );
            } else if enabled || compact {
                let key = if entry.key == "settings" {
                    "settings-menu"
                } else {
                    entry.key
                };
                draw_glyph(&mut frame, key, icon_center, side - 15. * scale, color);
            }
            let baseline = if !compact && !enabled && !self.art.contains_key(entry.key) {
                slot
            } else {
                position + Vector::new(0., text_y * scale)
            };
            let draw_label = if compact { paint::label } else { label };
            for (line, word) in entry.title.lines().enumerate() {
                draw_label(
                    &mut frame,
                    word,
                    baseline + Vector::new(0., line as f32 * 25. * scale),
                    font * scale,
                    color,
                    skin::BOOK,
                );
            }
        }

        if !compact {
            let circle = canvas::Path::circle(center, layout.hub);
            let resume = highlight.focus == Some(WheelControl::Resume);
            if resume {
                frame.fill(&circle, focus::GROUND.scale_alpha(0.65));
            } else if !skin::is_classic(theme) {
                frame.fill(&circle, colors.panel);
            }
            outline(
                &mut frame,
                &circle,
                if resume {
                    focus::CYAN
                } else {
                    chrome(Color::from_rgb8(195, 153, 84), colors.edge)
                },
                if resume { 5. * scale } else { 1.4 * scale },
            );
            let crest = center - Vector::new(0., 33. * scale);
            frame.fill(&canvas::Path::circle(crest, 48. * scale), Color::BLACK);
            frame.draw_image(at(crest, 96. * scale), &self.swirl);
            let page = match self.page {
                WheelPage::Main(index) => PAGE_NAMES[index],
                WheelPage::Emotes => "Emotes",
            };
            let title = caption.unwrap_or_else(|| tr(page));
            label(
                &mut frame,
                title,
                center + Vector::new(0., 34. * scale),
                29.7 * scale,
                chrome(Color::from_rgb8(255, 218, 131), colors.accent),
                skin::BOOK,
            );
            prompt(
                &mut frame,
                self.badge,
                tr("Back"),
                center + Vector::new(0., 68. * scale),
                18.2 * scale,
                colors.text,
            );
            return (frame, paint::frame(renderer, bounds));
        }
        frame.draw_image(at(center, 240.0 * scale), &self.stone);
        if let Some(back) = &self.back {
            frame.draw_image(at(center, 84.0 * scale), back);
        }
        let mut front = paint::frame(renderer, bounds);
        let ring = canvas::Path::circle(center, 36.0 * scale);
        if self.back.is_none() {
            front.fill(&ring, chrome(Color::from_rgb8(30, 28, 25), colors.raised));
            outline(&mut front, &ring, colors.text, 2.0 * scale);
            ButtonGlyph::Face(self.badge).draw_mark(&mut front, center, 35. * scale);
        }
        if highlight.hover == Some(WheelControl::Resume) {
            let rim = canvas::Path::circle(center, 41.0 * scale);
            outline(&mut front, &rim, colors.accent, 2.0 * scale);
        }

        (frame, front)
    }
}

impl PauseWheel {
    pub(in crate::companion) fn ring(&self) -> iced::Element<'_, Message> {
        use iced::Fill;
        use iced::widget::{canvas, image, stack};
        stack![
            image(SKY.clone())
                .width(Fill)
                .height(Fill)
                .content_fit(iced::ContentFit::Cover),
            canvas(art::Backdrop(self)).width(Fill).height(Fill),
            canvas(self).width(Fill).height(Fill)
        ]
        .into()
    }

    pub(in crate::companion) fn shortcuts(&self, scale: f32) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, row, text};
        use iced::{Alignment, Fill};
        let shortcut = |(control, direction, name): (WheelControl, usize, &'static str)| {
            let mark = ButtonGlyph::Direction(direction).view(45. * scale);
            let prompt = row![mark, text(tr(name)).size(25. * scale).font(SEMIBOLD)]
                .spacing(10. * scale)
                .align_y(Alignment::Center);
            let button = button(container(prompt).center_x(Fill))
                .padding([15. * scale, 17. * scale])
                .width(Fill)
                .style(button::text)
                .on_press(Message::Pause(control));
            focus::highlight(button, self.focus == control)
        };
        let [up, down, left, right] = FOOTER.map(shortcut);
        column![row![up, down], row![left, right]]
            .width(490. * scale)
            .into()
    }
}

impl canvas::Program<Message> for PauseWheel {
    type State = Option<(WheelContact, WheelControl)>;

    fn update(
        &self,
        pressed: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<Message>) {
        let (status, pick) = contact(pressed, event, bounds, cursor, |point| {
            self.at(bounds.size(), point)
        });
        (status, pick.map(Message::Pause))
    }

    fn mouse_interaction(
        &self,
        _: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor
            .position_in(bounds)
            .and_then(|point| self.at(bounds.size(), point))
            .is_some()
        {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        pressed: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        use paint::outline;

        let colors = skin::colors(theme);
        let chrome = |classic, themed| {
            if skin::is_classic(theme) {
                classic
            } else {
                themed
            }
        };
        let layout = WheelLayout::pause(bounds.size());
        let scale = layout.scale;
        let center = layout.center;
        let hovered = cursor
            .position_in(bounds)
            .and_then(|point| self.at(bounds.size(), point));
        let hover = pressed.map(|(_, control)| control).or(hovered);
        let highlight = Highlight {
            focus: Some(self.focus),
            hover,
        };
        let slices = std::array::from_fn(|index| {
            self.entries()[index].map(|entry| RingEntry {
                key: entry.key,
                title: tr(entry.title).into(),
                art: None,
                enabled: self.selectable(index),
            })
        });
        let (mut frame, front) = self.draw_ring(renderer, theme, bounds, highlight, slices, false);
        let highlight_key = |frame: &mut canvas::Frame, control, center| {
            if self.focus == control {
                let plate = canvas::Path::rounded_rectangle(
                    center - Vector::new(68., 49.) * scale,
                    Size::new(136., 98.) * scale,
                    (11. * scale).into(),
                );
                frame.fill(&plate, focus::GROUND);
                outline(frame, &plate, focus::CYAN, 4. * scale);
            }
        };

        for control in CORNERS {
            let position = layout.corner(control).center();
            highlight_key(&mut frame, control, position);
            let cap = position - Vector::new(0., 15. * scale);
            let ink = if !self.enabled(control) {
                colors.muted
            } else if self.focus == control {
                Color::WHITE
            } else if hover == Some(control) {
                colors.accent
            } else {
                chrome(Color::from_rgb8(225, 212, 188), colors.text)
            };
            let name = match control {
                WheelControl::Power => {
                    let key = if self.direct { "L3" } else { tr("Select") };
                    let width = (key.chars().count() as f32 * 10. + 15.).max(42.);
                    let plate = canvas::Path::rounded_rectangle(
                        cap - Vector::new(width * 0.5, 18.) * scale,
                        Size::new(width, 36.) * scale,
                        (8. * scale).into(),
                    );
                    frame.fill(&plate, colors.ink);
                    outline(&mut frame, &plate, colors.edge, 1.4 * scale);
                    label(&mut frame, key, cap, 18.3 * scale, ink, SEMIBOLD);
                    "Power"
                }
                WheelControl::EditHome | WheelControl::Screens => {
                    let (face, name) = if control == WheelControl::EditHome {
                        (Face::X, "Edit Home")
                    } else {
                        (Face::Y, "Screen")
                    };
                    let mut badge = self.display.command_badge(face);
                    if !self.enabled(control) {
                        badge.ink = colors.muted;
                    }
                    ButtonGlyph::Face(badge).draw_badge(&mut frame, cap, 18. * scale);
                    name
                }
                _ => unreachable!(),
            };
            label(
                &mut frame,
                tr(name),
                position + Vector::new(0., 24. * scale),
                19.4 * scale,
                ink,
                SEMIBOLD,
            );
        }
        if let WheelPage::Main(page) = self.page {
            for (i, control) in [WheelControl::Previous, WheelControl::Next]
                .into_iter()
                .enumerate()
            {
                let title = tr(PAGE_NAMES[(page + 2 - i) % 3]);
                let caption = if i == 0 {
                    format!("‹ {title}")
                } else {
                    format!("{title} ›")
                };
                let position = layout.page_control(control);
                highlight_key(&mut frame, control, position);
                let offset = Vector::new(0., 22. * scale);
                self.display.glyphs.bumpers()[i].paint(&mut frame, position - offset, 36. * scale);
                label(
                    &mut frame,
                    &caption,
                    position + offset,
                    28.5 * scale,
                    if self.focus == control {
                        Color::WHITE
                    } else if hover == Some(control) {
                        colors.accent
                    } else {
                        chrome(Color::from_rgb8(255, 224, 159), colors.text)
                    },
                    skin::BOOK,
                );
            }
        }
        let pager = match self.page {
            WheelPage::Main(page) => format!("{} / 3", page + 1),
            WheelPage::Emotes => tr("Emotes").to_owned(),
        };
        label(
            &mut frame,
            &pager,
            Point::new(95. * scale, bounds.height - 60. * scale),
            21.5 * scale,
            chrome(Color::from_rgb8(217, 193, 151), colors.text),
            SEMIBOLD,
        );
        if self.shop_page() {
            for (index, line) in [self.legacy_lock.as_ref(), self.shop_lock.as_ref()]
                .into_iter()
                .flatten()
                .enumerate()
            {
                label(
                    &mut frame,
                    line,
                    Point::new(center.x, (24. + index as f32 * 22.) * scale),
                    19. * scale,
                    colors.text,
                    SERIF,
                );
            }
        }
        vec![frame.into_geometry(), front.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wheel() -> PauseWheel {
        let controller = crate::companion::controller::State::new();
        PauseWheel::new(Path::new(""), controller.display())
    }

    #[test]
    fn tools_only_opens_guides_reported_by_the_client() {
        let mut wheel = wheel();
        wheel.turn(1);
        assert_eq!(wheel.destination(0), Some(Destination::Quests(Tab::Log)));
        assert!(!wheel.selectable(5));
        assert!(!wheel.selectable(7));
        wheel.polestar = true;
        assert_eq!(
            wheel.destination(5),
            Some(Destination::Quests(Tab::Polestar))
        );
        assert!(!wheel.selectable(7));
        wheel.questie = true;
        assert_eq!(
            wheel.destination(7),
            Some(Destination::Quests(Tab::Questie))
        );
    }

    #[test]
    fn shop_wheel_follows_the_game_lock() {
        let mut wheel = wheel();
        wheel.turn(-1);
        assert!(!wheel.selectable(0));
        wheel.shop_lock = None;
        assert!(wheel.selectable(0));
        wheel.turn(1);
        assert!(!wheel.shop(0));
    }

    #[test]
    fn legacy_wheel_follows_the_game_lock() {
        let mut wheel = wheel();
        wheel.turn(-1);
        assert_eq!(
            wheel.destination(1),
            Some(Destination::Page(Page::Room(LEGACY)))
        );
        assert_eq!(
            wheel.destination(3),
            Some(Destination::Page(Page::Room(COLLECTIONS)))
        );
        wheel.legacy_lock = Some("Locked".into());
        assert_eq!(wheel.destination(1), None);
    }

    #[test]
    fn view_buffs_opens_the_aura_sheet() {
        let mut wheel = wheel();
        wheel.turn(-1);
        assert_eq!(
            wheel.destination(5),
            Some(Destination::Page(Page::Room(BUFFS)))
        );
    }

    #[test]
    fn emotes_are_clockwise_from_up_and_back_restores_the_center_page() {
        let mut wheel = wheel();
        wheel.turn(-1);
        wheel.emotes();
        wheel.turn(1);
        assert_eq!(
            wheel.entries().map(|entry| entry.unwrap().title),
            [
                "Wave", "Point", "Dance", "Cheer", "Angry", "Chicken", "Train", "Kneel",
            ]
        );
        assert_eq!(
            wheel.action(0),
            Sector::from_index(2).map(PauseAction::Emote)
        );
        assert_eq!(
            wheel.action(2),
            Sector::from_index(0).map(PauseAction::Emote)
        );
        assert!(wheel.back_from_emotes());
        assert!(!wheel.back_from_emotes());
        assert!(
            matches!(wheel.destination(0), Some(Destination::Page(Page::Room(room))) if room.key == "character")
        );
    }

    #[test]
    fn page_changes_discard_a_held_aim_and_accept_preserves_the_latched_highlight() {
        let mut wheel = wheel();
        let up = Sector::from_index(0).unwrap();
        let east = Sector::from_index(2).unwrap();
        wheel.aim_stick(up);
        assert_eq!(wheel.focus, WheelControl::Slice(0));
        wheel.emotes();
        wheel.aim_stick(east);
        assert_eq!(wheel.center_stick(east, true), None);

        wheel.aim_stick(east);
        assert_eq!(wheel.center_stick(up, false), None);
        assert_eq!(wheel.focus, WheelControl::Slice(0));

        wheel.aim_stick(east);
        assert_eq!(wheel.center_stick(up, true), Some(WheelControl::Slice(0)));
        assert_eq!(wheel.focus, WheelControl::Resume);
        assert_eq!(wheel.center_stick(up, true), None);
    }

    #[test]
    fn start_hit_targets_follow_the_ring_on_tall_and_wide_displays() {
        let wheel = wheel();
        for (size, radius) in [
            (Size::new(712., 443.), 150.),
            (Size::new(1920., 890.), 305.),
        ] {
            let center = Point::new(size.width / 2., size.height / 2.);
            assert_eq!(wheel.at(size, center), Some(WheelControl::Resume));
            for (index, (x, y)) in [(0, (0., -1.)), (2, (1., 0.)), (4, (0., 1.)), (6, (-1., 0.))] {
                let icon = center + Vector::new(x, y) * radius;
                assert_eq!(wheel.at(size, icon), Some(WheelControl::Slice(index)));
            }
        }
        let size = Size::new(712., 443.);
        assert_eq!(
            wheel.at(size, Point::new(68., 198.)),
            Some(WheelControl::Previous)
        );
        assert_eq!(
            wheel.at(size, Point::new(644., 228.)),
            Some(WheelControl::Next)
        );
    }

    #[test]
    fn pause_corners_dispatch_pointer_and_touch_only_on_matching_release() {
        let mut wheel = wheel();
        wheel.set_screens(Screens::ToUpper);
        let bounds = Rectangle::new(Point::new(10.0, 20.0), Size::new(640.0, 480.0));
        let power = Point::new(60.0, 70.0);
        let pencil = Point::new(600.0, 70.0);
        let arrow = Point::new(600.0, 450.0);
        let mouse = |down| {
            canvas::Event::Mouse(if down {
                mouse::Event::ButtonPressed(mouse::Button::Left)
            } else {
                mouse::Event::ButtonReleased(mouse::Button::Left)
            })
        };
        let mut pressed = None;
        let mut click = |start, end| {
            canvas::Program::update(
                &wheel,
                &mut pressed,
                mouse(true),
                bounds,
                mouse::Cursor::Available(start),
            );
            canvas::Program::update(
                &wheel,
                &mut pressed,
                mouse(false),
                bounds,
                mouse::Cursor::Available(end),
            )
            .1
        };
        assert!(matches!(
            click(power, power),
            Some(Message::Pause(WheelControl::Power))
        ));
        assert!(matches!(
            click(arrow, arrow),
            Some(Message::Pause(WheelControl::Screens))
        ));
        assert!(click(pencil, arrow).is_none());

        let finger = touch::Finger(1);
        for id in [finger, touch::Finger(2), finger] {
            let event = if pressed.is_none() {
                touch::Event::FingerPressed {
                    id,
                    position: pencil,
                }
            } else {
                touch::Event::FingerLifted {
                    id,
                    position: pencil,
                }
            };
            let result = canvas::Program::update(
                &wheel,
                &mut pressed,
                canvas::Event::Touch(event),
                bounds,
                mouse::Cursor::Unavailable,
            )
            .1;
            if id == finger && pressed.is_none() {
                assert!(matches!(
                    result,
                    Some(Message::Pause(WheelControl::EditHome))
                ));
            } else {
                assert!(result.is_none());
            }
        }

        wheel.set_screens(Screens::Unavailable);
        let (_, result) = canvas::Program::update(
            &wheel,
            &mut pressed,
            mouse(true),
            bounds,
            mouse::Cursor::Available(arrow),
        );
        assert!(result.is_none() && pressed.is_none());
        wheel.move_focus(true);
        assert_eq!(wheel.focus, WheelControl::EditHome);
        wheel.move_focus(true);
        assert_eq!(wheel.focus, WheelControl::Power);
        wheel.open();
        wheel.set_screens(Screens::ToLower);
        wheel.move_focus(true);
        assert_eq!(wheel.focus, WheelControl::Screens);
    }
}

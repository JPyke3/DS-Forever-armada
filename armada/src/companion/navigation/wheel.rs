pub(in crate::companion) mod context;

use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
use std::path::Path;

use iced::widget::{canvas, image};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, Vector, mouse, touch};

use super::{bundled_image, draw_glyph, icon_art, kit_art};
use crate::companion::controller::{Badge, Face, Glyphs};
use crate::companion::{
    BUFFS, CALENDAR, CHAT, COLLECTIONS, LEFT_ROOMS, LEGACY, Message, Page, RIGHT_ROOMS, paint,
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

    fn destination(self) -> Option<Page> {
        if self.key == "settings" {
            return Some(Page::Settings);
        }
        LEFT_ROOMS
            .iter()
            .chain(RIGHT_ROOMS)
            .chain([&CHAT, &CALENDAR, &BUFFS, &LEGACY, &COLLECTIONS])
            .find(|room| room.key == self.key)
            .map(|room| Page::Room(*room))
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
        WheelEntry::new("map", "Quest &\nMaps"),
        WheelEntry::new("talents", "Talents"),
    ],
    [
        WheelEntry::new("quests", "Quests"),
        WheelEntry::new("macros", "Macros"),
        WheelEntry::new("clock", "Clock"),
        WheelEntry::new("calendar", "Calendar"),
        WheelEntry::new("controller", "Controller"),
        None,
        WheelEntry::new("pvp", "PvP"),
        None,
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

const FOOTER: [(WheelControl, &str, f32, f32); 4] = [
    (WheelControl::Emotes, "Emotes", 0.0, -41.0),
    (WheelControl::Trackpad, "Track Pad", -105.0, 0.0),
    (WheelControl::Keyboard, "Keyboard", 105.0, 0.0),
    (WheelControl::SitStand, "Sit / Stand", 0.0, 41.0),
];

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
    pub(in crate::companion) legacy_lock: Option<String>,
    pub(in crate::companion) shop_lock: Option<String>,
    page: WheelPage,
    stick: StickAim,
    pub(in crate::companion) focus: WheelControl,
    screens: Screens,
    art: HashMap<&'static str, image::Handle>,
    stone: image::Handle,
    back: Option<image::Handle>,
    badge: Badge,
}

impl PauseWheel {
    pub(in crate::companion) fn new(assets: &Path, glyphs: Glyphs) -> Self {
        let badge = glyphs.badge(Face::B);
        Self {
            legacy_lock: None,
            shop_lock: Some("Waiting for WoW.".into()),
            page: WheelPage::Main(DEFAULT_PAGE),
            stick: StickAim::Idle,
            focus: WheelControl::Resume,
            screens: Screens::Unavailable,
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
                        .or_else(|| icon_art(assets, key))?;
                    Some((entry.key, handle))
                })
                .collect(),
            stone: bundled_image(include_bytes!("../../../art/home_stone_rough_b.png")),
            back: kit_art(assets, badge.art),
            badge,
        }
    }

    pub(in crate::companion) fn set_glyphs(&mut self, assets: &Path, glyphs: Glyphs) {
        self.badge = glyphs.badge(Face::B);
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

    pub(in crate::companion) fn destination(&self, index: usize) -> Option<Page> {
        self.entries()
            .get(index)
            .copied()
            .flatten()
            .filter(|entry| entry.key != "legacy" || self.legacy_lock.is_none())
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
        controls.extend(FOOTER.map(|(control, _, _, _)| control));
        controls.extend(CORNERS.into_iter().filter(|control| self.enabled(*control)));
        let current = controls
            .iter()
            .position(|control| *control == self.focus)
            .unwrap_or_default();
        let step = if backwards { controls.len() - 1 } else { 1 };
        self.focus = controls[(current + step) % controls.len()];
    }

    fn at(&self, size: Size, cursor: Point) -> Option<WheelControl> {
        let wheel = WheelLayout::new(size);
        if matches!(self.page, WheelPage::Main(_)) {
            for control in [WheelControl::Previous, WheelControl::Next] {
                if paint::at(wheel.page_control(control), 62.0 * wheel.scale).contains(cursor) {
                    return Some(control);
                }
            }
        }
        for (control, _, x, y) in FOOTER {
            let position = wheel.footer_control(size, x, y);
            let region = Rectangle::new(
                position - Vector::new(66.0, 18.0) * wheel.scale,
                Size::new(132.0, 36.0) * wheel.scale,
            );
            if region.contains(cursor) {
                return Some(control);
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

struct WheelLayout {
    center: Point,
    scale: f32,
    radius: f32,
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
            footer,
            width: size.width,
        }
    }

    fn footer_control(&self, size: Size, x: f32, y: f32) -> Point {
        Point::new(self.center.x, (self.footer + size.height) / 2.0)
            + Vector::new(x, y) * self.scale
    }

    fn page_control(&self, control: WheelControl) -> Point {
        let offset = if control == WheelControl::Previous {
            -134.0
        } else {
            134.0
        };
        Point::new(self.center.x + offset * self.scale, 35.0 * self.scale)
    }

    fn corner(&self, control: WheelControl) -> Rectangle {
        let inset = 66.0 * self.scale;
        let x = match control {
            WheelControl::Power => inset,
            WheelControl::EditHome | WheelControl::Screens => self.width - inset,
            _ => unreachable!("corner control"),
        };
        let y = if control == WheelControl::Screens {
            184.0 * self.scale
        } else {
            inset
        };
        paint::at(Point::new(x, y), 88.0 * self.scale)
    }

    fn hit(&self, cursor: Point) -> Option<WheelControl> {
        let offset = cursor - self.center;
        let distance = offset.x.hypot(offset.y);
        if distance <= 120.0 * self.scale {
            return Some(WheelControl::Resume);
        }
        (distance <= self.radius).then(|| {
            let index = (offset.x.atan2(-offset.y) / FRAC_PI_4)
                .round()
                .rem_euclid(8.0) as usize;
            WheelControl::Slice(index)
        })
    }

    fn wedge(&self, angle: f32) -> canvas::Path {
        let start = angle - FRAC_PI_4 / 2.0 + 0.018;
        let angles = (0..=20).map(|step| start + step as f32 * (FRAC_PI_4 - 0.036) / 20.0);
        let radial =
            |angle: f32, radius: f32| self.center + Vector::new(angle.cos(), angle.sin()) * radius;
        paint::polygon(
            angles
                .clone()
                .map(|angle| radial(angle, self.radius - 12.0 * self.scale))
                .chain(angles.rev().map(|angle| radial(angle, 112.0 * self.scale))),
        )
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

struct RingEntry {
    key: &'static str,
    title: std::borrow::Cow<'static, str>,
    art: Option<image::Handle>,
    enabled: bool,
}

impl PauseWheel {
    fn draw_ring(
        &self,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        focused: impl Fn(WheelControl) -> bool,
        slices: [Option<RingEntry>; 8],
        compact: bool,
    ) -> (canvas::Frame, canvas::Frame) {
        use paint::{at, label, outline};
        let colors = skin::colors(theme);
        let chrome = |classic, themed| {
            if skin::is_classic(theme) {
                classic
            } else {
                themed
            }
        };
        let layout = WheelLayout::new(bounds.size());
        let scale = layout.scale;
        let center = layout.center;
        let mut frame = paint::frame(renderer, bounds);
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), colors.ink);
        let wheel = canvas::Path::circle(center, layout.radius);
        frame.fill(&wheel, chrome(Color::from_rgb8(21, 16, 12), colors.panel));
        outline(
            &mut frame,
            &wheel,
            chrome(Color::from_rgb8(100, 87, 65), colors.edge),
            3.0 * scale,
        );
        for (index, entry) in slices.iter().enumerate() {
            let angle = index as f32 * FRAC_PI_4 - FRAC_PI_2;
            let selected = focused(WheelControl::Slice(index));
            let enabled = entry.as_ref().is_some_and(|e| e.enabled);
            let wedge = layout.wedge(angle);
            frame.fill(
                &wedge,
                if selected {
                    chrome(Color::from_rgb8(58, 43, 20), colors.selected)
                } else if enabled {
                    chrome(Color::from_rgb8(10, 8, 6), colors.field)
                } else {
                    chrome(Color::from_rgb8(21, 18, 14), colors.panel)
                },
            );
            outline(
                &mut frame,
                &wedge,
                if selected {
                    colors.accent
                } else {
                    chrome(Color::from_rgb8(80, 69, 53), colors.edge_dim)
                },
                4.0 * scale,
            );
            if let Some(entry) = entry {
                let (radius, lift, icon, font, text_y) = if compact {
                    (233.0, 29.0, 58.0, 23.0, 45.0)
                } else {
                    (208.0, 0.0, 77.0, 27.0, 58.0)
                };
                let position = center + Vector::new(angle.cos(), angle.sin()) * (radius * scale)
                    - Vector::new(0.0, lift * scale);
                let color = if enabled { colors.accent } else { colors.muted };
                if let Some(art) = entry.art.as_ref().or_else(|| self.art.get(entry.key)) {
                    frame.draw_image(
                        at(position, icon * scale),
                        iced::advanced::image::Image::new(art.clone()).opacity(if enabled {
                            1.0_f32
                        } else {
                            0.54_f32
                        }),
                    );
                } else {
                    let key = if entry.key == "settings" {
                        "settings-menu"
                    } else {
                        entry.key
                    };
                    draw_glyph(&mut frame, key, position, (icon - 15.0) * scale, color);
                }
                for (line, word) in entry.title.lines().enumerate() {
                    label(
                        &mut frame,
                        word,
                        position + Vector::new(0.0, (text_y + line as f32 * 25.0) * scale),
                        font * scale,
                        color,
                        SERIF,
                    );
                }
            }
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
            label(
                &mut front,
                self.badge.symbol,
                center,
                50.0 * scale,
                self.badge.ink,
                SERIF,
            );
        }
        if focused(WheelControl::Resume) {
            let rim = canvas::Path::circle(center, 41.0 * scale);
            outline(&mut front, &rim, colors.accent, 2.0 * scale);
        }

        (frame, front)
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
        _: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        use paint::{bevel, label, outline};

        let colors = skin::colors(theme);
        let chrome = |classic, themed| {
            if skin::is_classic(theme) {
                classic
            } else {
                themed
            }
        };
        let layout = WheelLayout::new(bounds.size());
        let scale = layout.scale;
        let center = layout.center;
        let hovered = cursor
            .position_in(bounds)
            .and_then(|point| self.at(bounds.size(), point));
        let focused = |control| self.focus == control || hovered == Some(control);
        let slices = std::array::from_fn(|index| {
            self.entries()[index].map(|entry| RingEntry {
                key: entry.key,
                title: tr(entry.title).into(),
                art: None,
                enabled: self.selectable(index),
            })
        });
        let (mut frame, front) = self.draw_ring(renderer, theme, bounds, focused, slices, false);

        for control in CORNERS {
            let button = layout.corner(control);
            let position = button.center();
            let plate = bevel(button, 11.0 * scale);
            let active = focused(control) && self.enabled(control);
            frame.fill(&plate, chrome(Color::from_rgb8(34, 21, 17), colors.raised));
            outline(
                &mut frame,
                &plate,
                if active {
                    colors.accent
                } else {
                    chrome(Color::from_rgb8(74, 64, 52), colors.edge)
                },
                4.0 * scale,
            );
            let icon = match control {
                WheelControl::Power => "power",
                WheelControl::EditHome => "edit",
                WheelControl::Screens => "screens",
                _ => unreachable!("corner control"),
            };
            let color = if active { colors.accent } else { colors.muted };
            if control == WheelControl::Screens && self.screens == Screens::ToLower {
                frame.with_save(|frame| {
                    frame.translate(Vector::new(position.x, position.y));
                    frame.rotate(std::f32::consts::PI);
                    draw_glyph(frame, icon, Point::ORIGIN, 32.0 * scale, color);
                });
            } else {
                draw_glyph(&mut frame, icon, position, 32.0 * scale, color);
            }
            if control == WheelControl::Screens && !self.enabled(control) {
                label(
                    &mut frame,
                    tr("Display switch\nunavailable"),
                    position + Vector::new(-15.0, 70.0) * scale,
                    19.0 * scale,
                    colors.muted,
                    SERIF,
                );
            }
        }

        let start = Point::new(0.0, layout.footer);
        let height = bounds.height - layout.footer;
        frame.fill_rectangle(
            start,
            Size::new(bounds.width, height),
            canvas::Gradient::Linear(
                canvas::gradient::Linear::new(start, Point::new(0.0, bounds.height))
                    .add_stop(0.0, Color::from_rgb8(32, 25, 18))
                    .add_stop(1.0, Color::from_rgb8(11, 9, 7)),
            ),
        );
        frame.fill_rectangle(
            start,
            Size::new(bounds.width, 2.0 * scale),
            Color::from_rgb8(200, 170, 110),
        );
        for (control, word, x, y) in FOOTER {
            label(
                &mut frame,
                tr(word),
                layout.footer_control(bounds.size(), x, y),
                26.0 * scale,
                if focused(control) {
                    colors.accent
                } else {
                    colors.text
                },
                SERIF,
            );
        }
        draw_glyph(
            &mut frame,
            "dpad",
            layout.footer_control(bounds.size(), 0.0, 0.0),
            38.0 * scale,
            colors.muted,
        );
        let title = match self.page {
            WheelPage::Main(_) => "Main Menu",
            WheelPage::Emotes => "Emotes",
        };
        label(
            &mut frame,
            tr(title),
            Point::new(center.x, 30.0 * scale),
            29.0 * scale,
            colors.text,
            SERIF,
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
                    Point::new(center.x, (89.0 + index as f32 * 23.0) * scale),
                    22.0 * scale,
                    colors.muted,
                    SERIF,
                );
            }
        }
        if let WheelPage::Main(page) = self.page {
            for (control, arrow) in [(WheelControl::Previous, "‹"), (WheelControl::Next, "›")] {
                let position = layout.page_control(control);
                let circle = canvas::Path::circle(position, 13.0 * scale);
                frame.fill(&circle, Color::from_rgb8(33, 26, 17));
                outline(
                    &mut frame,
                    &circle,
                    if focused(control) {
                        colors.accent
                    } else {
                        colors.muted
                    },
                    1.5 * scale,
                );
                label(
                    &mut frame,
                    arrow,
                    position,
                    23.0 * scale,
                    colors.text,
                    SERIF,
                );
            }
            for index in 0..WHEEL_PAGES.len() {
                let position =
                    Point::new(center.x + (index as f32 - 1.0) * 16.0 * scale, 54.0 * scale);
                let dot = canvas::Path::circle(position, 4.0 * scale);
                frame.fill(
                    &dot,
                    if index == page {
                        colors.accent
                    } else {
                        colors.ink
                    },
                );
                outline(&mut frame, &dot, colors.muted, scale);
            }
        }
        vec![frame.into_geometry(), front.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shop_wheel_follows_the_game_lock() {
        let mut wheel = PauseWheel::new(Path::new(""), Glyphs::Auto);
        wheel.turn(-1);
        assert!(!wheel.selectable(0));
        wheel.shop_lock = None;
        assert!(wheel.selectable(0));
        wheel.turn(1);
        assert!(!wheel.shop(0));
    }

    #[test]
    fn legacy_wheel_follows_the_game_lock() {
        let mut wheel = PauseWheel::new(Path::new(""), Glyphs::Auto);
        wheel.turn(-1);
        assert_eq!(wheel.destination(1), Some(Page::Room(LEGACY)));
        assert_eq!(wheel.destination(3), Some(Page::Room(COLLECTIONS)));
        wheel.legacy_lock = Some("Locked".into());
        assert_eq!(wheel.destination(1), None);
    }

    #[test]
    fn view_buffs_opens_the_aura_sheet() {
        let mut wheel = PauseWheel::new(Path::new(""), Glyphs::Auto);
        wheel.turn(-1);
        assert_eq!(wheel.destination(5), Some(Page::Room(BUFFS)));
    }

    #[test]
    fn emotes_are_clockwise_from_up_and_back_restores_the_center_page() {
        let mut wheel = PauseWheel::new(Path::new(""), Glyphs::Auto);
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
        assert!(matches!(wheel.destination(0), Some(Page::Room(room)) if room.key == "character"));
    }

    #[test]
    fn page_changes_discard_a_held_aim_and_accept_preserves_the_latched_highlight() {
        let mut wheel = PauseWheel::new(Path::new(""), Glyphs::Auto);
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
    fn pause_corners_dispatch_pointer_and_touch_only_on_matching_release() {
        let mut wheel = PauseWheel::new(Path::new(""), Glyphs::default());
        wheel.set_screens(Screens::ToUpper);
        let bounds = Rectangle::new(Point::new(10.0, 20.0), Size::new(640.0, 480.0));
        let power = Point::new(43.0, 53.0);
        let pencil = Point::new(617.0, 53.0);
        let arrow = Point::new(617.0, 112.0);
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

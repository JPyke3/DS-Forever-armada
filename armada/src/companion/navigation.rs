use std::f32::consts::FRAC_PI_4;
use std::path::{Path, PathBuf};

use iced::widget::{
    Row, Space, button, canvas, column, container, image, row, stack, text, tooltip,
};
use iced::{
    Border, Color, Element, Fill, Font, Point, Rectangle, Renderer, Size, Theme, Vector, mouse,
};

use super::{
    LEFT_ROOMS, Message, Page, RIGHT_ROOMS, Room, controller::Badge, dashboard::Dashboard, focus,
    paint,
};
use crate::localization::tr;
use crate::skin;

mod wheel;

pub(super) use wheel::{PauseWheel, Screens, WheelControl, context};

pub(super) struct Navigation {
    icons: Vec<NavigationIcon>,
    home_art: HomeArt,
}

impl Navigation {
    pub(super) const BAR: f32 = 111.0;
    pub(super) const TRACK: f32 = 34.0;

    pub(super) fn height(show_track: bool) -> f32 {
        Self::BAR + if show_track { Self::TRACK } else { 0.0 }
    }

    pub(super) fn new(assets: &Path, pack: Option<PathBuf>) -> Self {
        let art = Art { assets, pack };
        let icons = LEFT_ROOMS
            .iter()
            .map(room_icon)
            .chain(RIGHT_ROOMS.iter().map(room_icon))
            .chain([(Page::Settings, "Settings", "settings")])
            .map(|(page, title, key)| NavigationIcon {
                page,
                title,
                key,
                art: art.icon(key),
            })
            .collect();
        Self {
            icons,
            home_art: HomeArt::new(),
        }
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

    pub(super) fn view<'a>(
        &self,
        dashboard: &'a Dashboard,
        page: Page,
        scale: f32,
        back: Option<(Badge, Option<image::Handle>)>,
        show_home_xp: bool,
    ) -> Element<'a, Message> {
        let show_track = page != Page::Home || show_home_xp;
        let track = if show_track { Self::TRACK * scale } else { 0.0 };
        let height = Self::height(show_track) * scale;
        let swirl = height.min(140.0 * scale);
        let home_width = 148.0 * scale;
        let (left, right) = self.icons.split_at(LEFT_ROOMS.len());
        let side = |icons: &[NavigationIcon]| {
            Row::with_children(
                icons
                    .iter()
                    .map(|icon| dock_button(icon, page == icon.page, scale)),
            )
            .spacing(3.0 * scale)
            .width(Fill)
        };
        let mut home_face = stack![self.home_art.swirl(page != Page::Home, swirl)];
        if page != Page::Home
            && let Some((badge, badge_art)) = back
        {
            let glyph: Element<'_, Message> = match badge_art {
                Some(art) => image(art).width(32.0 * scale).height(32.0 * scale).into(),
                None => container(
                    text(badge.symbol)
                        .size(27.0 * scale)
                        .color(badge.ink)
                        .shaping(text::Shaping::Advanced),
                )
                .padding([1, 5])
                .style(skin::panel)
                .into(),
            };
            home_face = home_face.push(
                container(glyph)
                    .width(Fill)
                    .height(Fill)
                    .align_x(iced::alignment::Horizontal::Left)
                    .align_y(iced::alignment::Vertical::Bottom)
                    .padding(iced::Padding {
                        top: 0.0,
                        right: 12.0 * scale,
                        bottom: 20.0 * scale,
                        left: 13.0 * scale,
                    }),
            );
        }
        let home = focus::button(
            button(container(home_face).center_x(Fill))
                .padding(0)
                .width(home_width)
                .height(swirl)
                .style(|_, _| button::Style::default()),
            Message::Pick(Page::Home),
        );
        let home = tooltip(home, tr("Home"), tooltip::Position::Top);
        let side = |icons| {
            column![
                Space::with_height(track),
                container(side(icons)).center_y(height - track),
            ]
            .width(Fill)
        };
        let buttons = row![side(left), home, side(right)].padding([0.0, 7.0 * scale]);
        stack![
            container(column![].push_maybe(show_track.then(|| {
                dashboard.dock_track(track, matches!(page, Page::Room(_) | Page::Settings))
            })))
            .width(Fill)
            .height(height)
            .style(|theme| container::Style::default().background(skin::colors(theme).panel)),
            buttons,
        ]
        .width(Fill)
        .height(height)
        .into()
    }
}

struct NavigationIcon {
    page: Page,
    title: &'static str,
    key: &'static str,
    art: Option<image::Handle>,
}

fn room_icon(room: &Room) -> (Page, &'static str, &'static str) {
    (Page::Room(*room), room.title, room.key)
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

fn dock_button(icon: &NavigationIcon, active: bool, scale: f32) -> Element<'static, Message> {
    let icon_view: Element<'_, Message> = match &icon.art {
        Some(handle) => image(handle.clone())
            .width(62.0 * scale)
            .height(62.0 * scale)
            .opacity(0.8_f32)
            .into(),
        None if icon.key == "macros" => {
            container(text("?").style(skin::accent_text).size(39.0 * scale))
                .center_x(69.0 * scale)
                .center_y(69.0 * scale)
                .style(|theme| {
                    container::Style::default().border(Border {
                        color: skin::colors(theme).edge,
                        width: 2.0,
                        radius: 50.0.into(),
                    })
                })
                .into()
        }
        None => room_glyph(icon.key, 25.0 * scale, active).into(),
    };
    let control = button(container(icon_view).center_x(Fill).center_y(90.0 * scale))
        .padding(0)
        .width(Fill)
        .style(move |theme, status| {
            let colors = skin::colors(theme);
            let highlighted =
                active || matches!(status, button::Status::Pressed | button::Status::Hovered);
            button::Style {
                background: highlighted.then_some(colors.ink.into()),
                border: Border {
                    color: if highlighted {
                        colors.edge
                    } else {
                        Color::TRANSPARENT
                    },
                    width: 1.5,
                    radius: 12.0.into(),
                },
                text_color: colors.text,
                ..button::Style::default()
            }
        });
    tooltip(
        focus::button(control, Message::Pick(icon.page)),
        text(tr(icon.title)).size(13),
        tooltip::Position::Top,
    )
    .into()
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

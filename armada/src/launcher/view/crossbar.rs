use super::motifs::{self, Icon};
use super::*;
use crate::launcher::{Addon, LauncherInput, PadButton, Section, Sheet};
use iced::widget::{Space, column, opaque, svg};
use iced::{Padding, color, gradient::Linear};
use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::LazyLock;

const BACK: Message = Message::Input(LauncherInput::Navigate(PadButton::Back));
pub(super) const GOLD: Color = Color::from_rgb(1., 0.835, 0.502);
const CREAM: Color = Color::from_rgb(1., 0.937, 0.82);
const MINT: Color = Color::from_rgb(0.565, 0.965, 0.812);

const CANVAS: Size = Size::new(1280., 720.);
const MIN_MENU_WIDTH: f32 = 800.;

fn scale(size: Size) -> f32 {
    (size.height / CANVAS.height)
        .min(size.width / MIN_MENU_WIDTH)
        .max(0.01)
}

fn at<'a>(x: f32, y: f32, content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .padding(Padding::ZERO.left(x).top(y))
        .into()
}

pub(super) fn book(label: &str, size: f32, color: Color) -> iced::widget::Text<'_> {
    text(tr(label))
        .font(skin::BOOK)
        .size(size)
        .color(color)
        .shaping(text::Shaping::Advanced)
}

fn sans(label: &str, size: f32, color: Color) -> iced::widget::Text<'_> {
    text(tr(label))
        .size(size)
        .color(color)
        .shaping(text::Shaping::Advanced)
        .font(Font {
            weight: iced::font::Weight::Medium,
            ..Font::DEFAULT
        })
}

fn clear(_: &iced::Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Hovered | button::Status::Pressed => button::Style {
            border: iced::border::rounded(8),
            ..button::Style::default().with_background(color!(0x396c92, 0.3))
        },
        _ => button::Style::default(),
    }
}

fn line<'a>() -> Element<'a, Message> {
    container(Space::new(Fill, 1))
        .style(|_| {
            container::background(
                Linear::new(FRAC_PI_2)
                    .add_stop(0., color!(0xdbb670, 0.))
                    .add_stop(0.14, color!(0xdbb670, 0.64))
                    .add_stop(0.60, color!(0xedd19c, 0.5))
                    .add_stop(1., color!(0xedd19c, 0.)),
            )
        })
        .into()
}

fn menu_shade(size: Size) -> Element<'static, Message> {
    let ratio = (scale(size) * CANVAS.width / size.width.max(1.)).max(1.);
    let side = Linear::new(FRAC_PI_2)
        .add_stop(0., color!(0x000000, 0.81))
        .add_stop(0.31 * ratio, color!(0x000000, 0.79))
        .add_stop(0.49 * ratio, color!(0x000000, 0.68))
        .add_stop((0.67 * ratio).min(1.), Color::TRANSPARENT);
    let bottom = Linear::new(0.)
        .add_stop(0., color!(0x000000, 0.98))
        .add_stop(0.1, color!(0x000000, 0.59))
        .add_stop(0.23, Color::TRANSPARENT);
    stack![
        container(Space::new(Fill, Fill)).style(move |_| container::background(bottom)),
        container(Space::new(Fill, Fill)).style(move |_| container::background(side)),
    ]
    .into()
}

pub(super) fn brand(size: Size) -> Element<'static, Message> {
    static MARK: LazyLock<svg::Handle> = LazyLock::new(|| {
        let logo = include_str!("../../../art/respec.svg")
            .lines()
            .filter(|line| !line.contains("<rect "))
            .collect::<String>();
        svg::Handle::from_memory(logo.into_bytes())
    });
    let s = scale(size);
    let initial = |letter, ink| book(letter, 38.4 * s, ink);
    let caps =
        |letters, ink| container(book(letters, 28. * s, ink)).padding(Padding::ZERO.top(10.5 * s));
    let name = row![
        initial("R", CREAM),
        caps("ESPEC", CREAM),
        initial(": F", GOLD),
        caps("OREVER", GOLD)
    ]
    .spacing(3. * s);
    at(
        0.05 * size.width,
        0.05 * size.height,
        row![
            svg(MARK.clone()).width(58. * s).height(58. * s),
            column![name, line()].width(287. * s),
        ]
        .align_y(Alignment::Center)
        .spacing(13. * s),
    )
}

fn section_button(
    section: Section,
    current: Section,
    s: f32,
    ring: bool,
) -> Element<'static, Message> {
    let selected = current == section;
    let ink = if selected {
        GOLD
    } else if ring {
        CREAM
    } else {
        color!(0xd7e0e6)
    };
    let side = if ring { 136. } else { 120. } * s;
    let icon = if selected { 0.37 } else { 0.33 } * side;
    let label_size = if !ring && tr(section.label()).chars().count() > 8 {
        22.
    } else {
        25.
    };
    let seal = stack![
        Space::new(side, side * 0.865 + 31. * s),
        motifs::seal(selected).width(side).height(side),
        container(Icon::section(section).draw(icon, ink)).center(side),
        at(
            0.,
            side * 0.865,
            book(section.label(), label_size * s, ink)
                .width(side)
                .align_x(Alignment::Center)
        ),
    ];
    button(seal)
        .on_press(Message::Section(section))
        .style(clear)
        .padding(0)
        .into()
}

fn bumper(next: bool, s: f32) -> Element<'static, Message> {
    let label = if next { "RB" } else { "LB" };
    let input = if next {
        LauncherInput::Next
    } else {
        LauncherInput::Previous
    };
    button(
        text(label)
            .font(Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            })
            .size(16. * s)
            .center()
            .width(Fill)
            .height(Fill),
    )
    .width(43. * s)
    .height(29. * s)
    .padding(0)
    .style(move |_, status| button::Style {
        text_color: CREAM,
        background: Some(
            Linear::new(PI)
                .add_stop(0., color!(0x293342))
                .add_stop(1., color!(0x0b111c))
                .into(),
        ),
        shadow: Shadow {
            offset: Vector::new(0., 2. * s),
            color: color!(0x8a7654),
            ..Shadow::default()
        },
        border: Border {
            radius: iced::border::Radius::new(3. * s).top(9. * s),
            color: if status == button::Status::Active {
                color!(0xd8c299)
            } else {
                GOLD
            },
            width: s.max(1.),
        },
    })
    .on_press(Message::Input(input))
    .into()
}

fn bar(launcher: &Launcher, s: f32) -> Element<'static, Message> {
    let sections =
        row(Section::ALL
            .map(|section| section_button(section, launcher.crossbar.section, s, false)))
        .spacing(8.5 * s);
    stack![
        Space::new(614. * s, 136. * s),
        at(0., 60. * s, line()),
        at(0., 46. * s, bumper(false, s)),
        at(54. * s, 0., sections),
        at(571. * s, 46. * s, bumper(true, s)),
    ]
    .into()
}

pub(super) fn cap(launcher: &Launcher, face: Option<Face>, s: f32) -> Element<'static, Message> {
    let (light, dark, ink) = match face {
        Some(Face::A) => (color!(0x377348), color!(0x132722), color!(0xbaf2bd)),
        Some(_) => (color!(0x9f3935), color!(0x371516), color!(0xffb8a9)),
        None => (color!(0x212936), color!(0x0e1119), color!(0xffe4af)),
    };
    let glyph: Element<_> = match face {
        Some(face) => text(launcher.pad_display.command_badge(face).symbol)
            .font(Font {
                weight: iced::font::Weight::Bold,
                ..Font::DEFAULT
            })
            .shaping(text::Shaping::Advanced)
            .size(20. * s)
            .color(ink)
            .into(),
        None => Icon::Menu.draw(22. * s, ink).into(),
    };
    container(glyph)
        .center(32. * s)
        .style(move |_| {
            container::Style::default()
                .background(Linear::new(PI).add_stop(0., light).add_stop(0.86, dark))
                .border(Border {
                    width: (1.3 * s).max(1.),
                    radius: 99.into(),
                    color: ink,
                })
                .shadow(Shadow {
                    offset: Vector::new(0., 2. * s),
                    color: Color::BLACK,
                    blur_radius: 4. * s,
                })
        })
        .into()
}

fn hint(
    icon: Element<'static, Message>,
    label: &'static str,
    message: Message,
    s: f32,
) -> Element<'static, Message> {
    button(
        row![icon, sans(label, 20.9 * s, color!(0xf2ede4))]
            .align_y(Alignment::Center)
            .spacing(8.5 * s),
    )
    .on_press(message)
    .padding([8. * s, 0.])
    .style(clear)
    .into()
}

fn back_hint(launcher: &Launcher, s: f32) -> Element<'static, Message> {
    hint(cap(launcher, Some(Face::B), s), "Back", BACK, s)
}

fn footer(launcher: &Launcher, current: Action, s: f32) -> Element<'static, Message> {
    let size = launcher.main_size;
    let width = size.width * 0.904;
    let select = match current {
        Action::Play => "Play",
        Action::Options(Sheet::Install | Sheet::Quit | Sheet::Recommended) => "Select",
        Action::Options(_) | Action::ConfigureLogin | Action::ProtonVersion => "Change",
        _ => "Select",
    };
    let back = if launcher.home_focused() {
        "Quit"
    } else {
        "Home"
    };
    let gap = if width < 900. * s { 18. } else { 33. } * s;
    let keys = row![
        hint(
            Icon::Plus.draw(31. * s, color!(0xffdf9c)).into(),
            "Navigate",
            Message::Input(LauncherInput::Navigate(PadButton::Down)),
            s
        ),
        hint(
            cap(launcher, None, s),
            "Quick ring",
            Message::Input(LauncherInput::Start),
            s
        ),
        Space::with_width(Fill),
        hint(cap(launcher, Some(Face::B), s), back, BACK, s),
        hint(
            cap(launcher, Some(Face::A), s),
            select,
            Message::Action(current),
            s
        ),
    ]
    .align_y(Alignment::Center)
    .spacing(gap);
    at(
        0.048 * size.width,
        0.895 * size.height,
        column![line(), container(keys).center_y(Fill)]
            .width(width)
            .height(Fill),
    )
}

struct Entry {
    icon: Icon,
    title: &'static str,
    value: String,
    detail: &'static str,
}

fn entry(launcher: &Launcher, action: Action) -> Entry {
    let (icon, title, value, detail) = match action {
        Action::Options(sheet) => {
            let icon = match sheet {
                Sheet::Region => Icon::Globe,
                Sheet::Install => Icon::Down,
                Sheet::Vela | Sheet::Addon(Addon::SmartGraphics) => Icon::Graphics,
                Sheet::Scale => Icon::Screen,
                Sheet::Frame => Icon::Clock,
                Sheet::VideoMemory => Icon::Chip,
                Sheet::LowMemory => Icon::Gear,
                Sheet::Recommended | Sheet::Addon(Addon::Polestar) => Icon::Star,
                Sheet::Addon(Addon::Enhancements) => Icon::Addons,
                Sheet::Quit => Icon::Exit,
            };
            let value = sheet
                .choices(launcher)
                .into_iter()
                .find(|item| item.selected)
                .map_or("", |item| tr(item.label));
            (icon, sheet.title(), value.to_owned(), sheet.hint(launcher))
        }
        Action::Play => (
            Icon::Play,
            "Play WoW Forever",
            String::new(),
            match launcher.sign_in() {
                SignIn::InGame => "Sign in when the game opens.",
                SignIn::Saved => "Use the saved Battle.net login for this client.",
                SignIn::Once => "Use the entered Battle.net login for this launch.",
            },
        ),
        Action::ConfigureLogin => (
            Icon::User,
            "Battle.net login",
            tr(match launcher.sign_in() {
                SignIn::InGame => "In game",
                SignIn::Saved => "Saved",
                SignIn::Once => "Use once",
            })
            .to_owned(),
            "Choose how to sign in to WoW Forever.",
        ),
        Action::Checks => (
            Icon::Shield,
            "Launch checks",
            tr(&launcher.checks.status).to_owned(),
            "Review game files, add-ons and Proton before launch.",
        ),
        Action::Choose => (
            Icon::Folder,
            "Choose folder",
            String::new(),
            "Use an existing copy of WoW Forever on this device.",
        ),
        Action::Update => (
            Icon::Update,
            "Check for updates",
            String::new(),
            "Check the installed game for updates.",
        ),
        Action::ProtonVersion => (
            Icon::Chip,
            PROTON_VERSION,
            launcher.proton.as_deref().map_or_else(
                || tr("Automatic").to_owned(),
                |p| proton_name(p).into_owned(),
            ),
            "Automatic prefers Proton from the Armada Store.",
        ),
        _ => unreachable!("not a crossbar row"),
    };
    Entry {
        icon,
        title,
        value,
        detail,
    }
}

fn plate(
    content: Element<'static, Message>,
    action: Action,
    focused: bool,
    enabled: bool,
    width: f32,
    height: f32,
    s: f32,
) -> Element<'static, Message> {
    let ruby = matches!(
        action,
        Action::Play | Action::Options(Sheet::Install) | Action::Install
    );
    let arrow = 22. * s;
    let base: Element<_> = if focused {
        container(motifs::bezel(width, height, ruby))
            .style(move |_| {
                container::Style::default()
                    .border(iced::border::rounded(12. * s))
                    .shadow(Shadow {
                        color: color!(0xe89b43, 0.34),
                        blur_radius: 13. * s,
                        ..Shadow::default()
                    })
            })
            .into()
    } else {
        container(line())
            .width(width)
            .align_bottom(height)
            .style(|_| {
                container::background(
                    Linear::new(FRAC_PI_2)
                        .add_stop(0., color!(0x0a162c, 0.))
                        .add_stop(0.14, color!(0x0a162c, 0.38))
                        .add_stop(0.70, color!(0x09192b, 0.56))
                        .add_stop(1., color!(0x09192b, 0.)),
                )
            })
            .into()
    };
    let highlight = focused.then(|| container(Icon::Play.draw(16. * s, GOLD)).center_y(height));
    let caption = container(content)
        .width(width)
        .center_y(height)
        .padding([0., 31. * s]);
    let surface = stack![
        Space::new(width + arrow, height),
        at(arrow, 0., base),
        at(arrow, 0., caption),
    ]
    .push_maybe(highlight);
    button(surface)
        .padding(0)
        .style(clear)
        .on_press_maybe(enabled.then_some(Message::Action(action)))
        .into()
}

fn menu(launcher: &Launcher, s: f32) -> Element<'_, Message> {
    let size = launcher.main_size;
    let rows = launcher.rows();
    let focused = launcher.crossbar.current(&rows);
    let dense = rows.len() > 4;
    let top = if dense { 0.36 } else { 0.38 } * size.height;
    let left = 0.064 * size.width;
    let width = 589. * s;
    let mut list = Column::new().spacing(if dense { s } else { 3.5 * s });
    let mut detail = "";
    for action in rows {
        let active = action == focused;
        let Entry {
            icon,
            title,
            mut value,
            detail: help,
        } = entry(launcher, action);
        if active {
            detail = help;
        }
        let primary = active && matches!(action, Action::Play | Action::Options(Sheet::Install));
        let height = match (dense, active) {
            (false, false) => 66.,
            (false, true) => 84.7,
            (true, false) => 47.,
            (true, true) => 58.,
        } * s;
        let size = if primary {
            37.6
        } else if dense {
            25.4
        } else {
            28.8
        } * s;
        let ink = if active {
            color!(0xfff4c5)
        } else {
            color!(0xf7efdd)
        };
        let accent = if active {
            color!(0xffe69e)
        } else {
            color!(0xdbc69b)
        };
        let good = action == Action::Checks;
        let value_color = if active {
            accent
        } else if good {
            MINT
        } else {
            color!(0xe1e8f0)
        };
        if value.chars().count() > 22 {
            value = value.chars().take(21).chain(['…']).collect();
        }
        let mut content = row![
            icon.draw(30. * s, accent),
            book(title, size, ink).width(Fill)
        ]
        .spacing(19. * s)
        .align_y(Alignment::Center);
        if !value.is_empty() {
            let mut value_row = row![].align_y(Alignment::Center).spacing(6. * s);
            if good {
                value_row = value_row.push(Icon::Check.draw(26. * s, value_color));
            }
            let font_size = if value.chars().count() > 16 {
                17.
            } else {
                20.9
            };
            content = content.push(
                value_row.push(
                    text(value)
                        .size(font_size * s)
                        .color(value_color)
                        .shaping(text::Shaping::Advanced),
                ),
            );
        }
        list = list.push(plate(
            content.into(),
            action,
            active,
            launcher.crossbar_active(),
            width,
            height,
            s,
        ));
    }
    if let Page::Folder(reason) = &launcher.page
        && !reason.is_empty()
        && focused == Action::Options(Sheet::Region)
    {
        detail = reason;
    }
    let note = row![
        svg(svg::Handle::from_memory(
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14"><path d="M7 1L13 7 7 13 1 7Z" stroke="#d7b46d" fill="#b17935"/></svg>"##.as_slice()
        )).width(14. * s).height(14. * s),
        sans(detail, 19.5 * s, color!(0xd2deea)).width(Fill)
    ]
    .spacing(7. * s)
    .align_y(Alignment::Center)
    .width((680. * s).min(0.89 * size.width));
    stack![
        menu_shade(size),
        brand(size),
        at(
            0.056 * size.width,
            size.height * 0.23 - 60. * s,
            bar(launcher, s)
        ),
        at(left - 22. * s, top, list),
        at(
            0.07 * size.width,
            0.788 * size.height,
            container(note).center_y(0.115 * size.height)
        ),
        footer(launcher, focused, s),
    ]
    .into()
}

fn ring(launcher: &Launcher, target: Section, s: f32) -> Element<'static, Message> {
    let side = 504. * s;
    let mut wheel = stack![
        motifs::wheel().width(side).height(side),
        container(
            column![
                book(target.label(), 38. * s, GOLD),
                sans("Aim and release", 19. * s, CREAM),
                text(
                    launcher
                        .pad_display
                        .command_label(Face::A, "or press {button}")
                )
                .size(19. * s)
                .color(CREAM)
                .shaping(text::Shaping::Advanced),
            ]
            .align_x(Alignment::Center)
        )
        .center(side)
    ];
    for (section, x, y) in [
        (Section::Game, 252., 68.),
        (Section::Graphics, 421., 234.),
        (Section::Addons, 252., 403.),
        (Section::System, 83., 234.),
    ] {
        wheel = wheel.push(at(
            (x - 68.) * s,
            (y - 68.) * s,
            section_button(section, target, s, true),
        ));
    }
    stack![
        container(wheel).center(Fill),
        container(back_hint(launcher, s))
            .center_x(Fill)
            .align_bottom(Fill)
            .padding(Padding::ZERO.bottom(30. * s))
    ]
    .into()
}

fn options(launcher: &Launcher, sheet: Sheet, layout: Layout, s: f32) -> Element<'_, Message> {
    let title = match sheet {
        Sheet::Quit => "Quit Respec?",
        Sheet::Install => "Install WoW Forever",
        _ => sheet.title(),
    };
    let hint = match sheet {
        Sheet::Scale => {
            "At 1080p, 67% renders the world at 720p and 50% at 540p. The UI stays at full resolution. Applies at launch. Smart Graphics may adjust the scale in-game."
        }
        _ => sheet.hint(launcher),
    };
    let mut body = column![
        book(title, 38. * s, GOLD)
            .width(Fill)
            .align_x(Alignment::Center),
        Space::with_height(10. * s),
        sans(hint, 20.5 * s, color!(0xcfdae2))
            .width(Fill)
            .align_x(Alignment::Center),
    ]
    .align_x(Alignment::Center);
    if sheet == Sheet::Install
        && let Some(region) = launcher.region
    {
        body = body.push(book(region.label(), 24. * s, GOLD));
    }
    if sheet == Sheet::Vela {
        body = body.push(vela_detail(launcher, layout));
    }
    if let Some(error) = launcher
        .graphics_error
        .as_ref()
        .or(launcher.enhancements_error.as_ref())
    {
        body = body.push(sans(error, 20. * s, color!(0xffb8a9)));
    }
    body = body.push(Space::with_height(22. * s));
    let current = launcher.focused_action();
    for choice in sheet.choices(launcher) {
        let active = current == Some(choice.action);
        let ink = if !choice.enabled {
            color!(0x84949e)
        } else if active {
            color!(0xfff4c5)
        } else {
            CREAM
        };
        let mut label = row![book(choice.label, 26. * s, ink).width(Fill)]
            .align_y(Alignment::Center)
            .spacing(10. * s);
        if choice.selected {
            label = label.push(Icon::Check.draw(29. * s, MINT));
        }
        if active {
            label = label.push(cap(launcher, Some(Face::A), s));
        }
        let control = plate(
            label.into(),
            choice.action,
            active,
            choice.enabled,
            510. * s,
            63. * s,
            s,
        );
        let row = container(control).padding(Padding::ZERO.right(22. * s));
        body = body.push(focus_bounds(row, Shrink, active));
    }
    body = body
        .push(Space::with_height(12. * s))
        .push(back_hint(launcher, s));
    dialog_frame(body, s, [28. * s, 17. * s])
}

pub(super) fn dialog_frame<'a>(
    body: Column<'a, Message>,
    s: f32,
    padding: [f32; 2],
) -> Element<'a, Message> {
    let panel = container(body.width(Fill))
        .width(Fill)
        .padding(padding)
        .style(move |_| {
            container::Style::default()
                .background(
                    Linear::new(PI)
                        .add_stop(0., color!(0x142e47))
                        .add_stop(1., color!(0x070f1e)),
                )
                .border(Border {
                    color: color!(0xcda362),
                    width: s.max(1.),
                    radius: (13. * s).into(),
                })
        });
    container(panel)
        .padding(4. * s)
        .style(move |_| {
            container::Style::default()
                .background(color!(0x080b10))
                .border(Border {
                    color: color!(0x785933),
                    width: s.max(1.),
                    radius: (16. * s).into(),
                })
        })
        .into()
}

pub(super) fn render(launcher: &Launcher, layout: Layout) -> Element<'_, Message> {
    let s = scale(launcher.main_size);
    let base = menu(launcher, s);
    let Some(overlay) = launcher.overlay.as_ref() else {
        return base;
    };
    let dialog = match overlay {
        Overlay::Ring(r) => ring(launcher, r.target, s),
        _ => {
            let (content, width) = match overlay {
                Overlay::Options(sheet) => (options(launcher, *sheet, layout, s), 600. * s),
                Overlay::Folder { path, error } => (
                    folder_picker(launcher, path, *error, layout),
                    layout.width(560),
                ),
                Overlay::Login(form) => (login_form(launcher, form, layout), layout.width(640)),
                Overlay::Proton(picker) => {
                    (proton_options(launcher, picker, layout), layout.width(560))
                }
                Overlay::Checks => (
                    dialog_frame(
                        column![
                            book("Launch checks", 36. * s, GOLD),
                            checks(
                                &launcher.checks,
                                launcher.status(),
                                &launcher.appearance.theme,
                                layout,
                                launcher.enhancements
                            ),
                            back_hint(launcher, s),
                        ]
                        .align_x(Alignment::Center)
                        .spacing(12. * s),
                        s,
                        [26. * s, 32. * s],
                    ),
                    layout.width(520),
                ),
                Overlay::Ring(_) => unreachable!(),
            };
            container(opaque(
                scrollable(content)
                    .width(width)
                    .id(scrollable::Id::new(PANEL_SCROLL)),
            ))
            .padding(12. * s)
            .center(Fill)
            .into()
        }
    };
    let shade = button(Space::new(Fill, Fill))
        .padding(0)
        .style(|_, _| button::Style::default().with_background(color!(0x000000, 0.80)))
        .on_press(BACK);
    stack![base, shade, dialog].into()
}

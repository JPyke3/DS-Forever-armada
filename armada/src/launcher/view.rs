use iced::alignment::Horizontal;
use iced::widget::{
    Button, Column, Space, button, checkbox, column, container, progress_bar, row, scrollable,
    stack, text, text_input,
};
use iced::{Alignment, Border, Color, Element, Fill, Font, Length, Shadow, Shrink, Vector, window};

use crate::launch::{LaunchChoice, LaunchPreferences};
use crate::loading::Screen;
use crate::localization::tr;
use crate::skin::{self, PANEL, SERIF};

use super::{
    Action, CheckState, Edit, Field, Launcher, Login, Message, Overlay, Page, Region, Step, chooser,
};

pub(super) fn render(launcher: &Launcher, id: window::Id) -> Element<'_, Message> {
    if let Page::ChooseMode { lower, .. } = &launcher.page {
        let upper = launcher.checks_window == Some(id) || lower.is_some();
        let screen = if upper {
            Screen::Top
        } else if launcher.split {
            Screen::Bottom
        } else {
            Screen::Single
        };
        return chooser::render(&launcher.scene, launcher.appearance.art_light, screen);
    }

    if launcher.checks_window == Some(id) {
        let size = launcher.checks_size;
        let width = (size.width * 0.72).min(size.height * 0.93);
        return stack![
            launcher
                .scene
                .view(Screen::Top, launcher.appearance.art_light),
            container(scrollable(
                container(checks(launcher, size.height >= 800.0)).width(width)
            ))
            .padding(20)
            .center(Fill),
        ]
        .into();
    }

    let size = launcher.main_size;
    let compact = size.width < 1000.0;
    let margin = if compact { 20 } else { 36 };
    let split = launcher.split;
    let opening = matches!(launcher.page, Page::Opening);
    let main = match &launcher.overlay {
        Some(Overlay::Folder { path, error }) => folder_picker(launcher, path, *error, compact),
        Some(Overlay::Login(form)) => login_form(launcher, form, compact),
        None => page(launcher, compact, size.width),
    };
    let body: Element<'_, _> = if split || opening {
        main
    } else if size.width >= 820.0 {
        row![checks(launcher, false), main]
            .spacing(24)
            .align_y(Alignment::Center)
            .into()
    } else if launcher.overlay.is_some() {
        main
    } else {
        column![checks(launcher, false), main].spacing(24).into()
    };

    let menu_page = matches!(launcher.page, Page::Menu | Page::Graphics);
    let scroller = scrollable(body).width(Fill);
    let body = if split && menu_page && launcher.overlay.is_none() {
        container(scroller).align_top(Fill)
    } else {
        container(scroller).center_y(Fill)
    };
    stack![
        launcher.scene.view(
            if split {
                Screen::Bottom
            } else {
                Screen::Single
            },
            launcher.appearance.art_light,
        ),
        container(column![body, footer(launcher, compact)].spacing(24))
            .padding(margin)
            .width(Fill)
            .height(Fill),
    ]
    .into()
}

fn footer(launcher: &Launcher, compact: bool) -> Element<'_, Message> {
    let nav = match (&launcher.overlay, &launcher.page) {
        (None, Page::Ready) => Some((Action::Menu, "Menu")),
        (None, Page::Menu | Page::Graphics) => Some((Action::Back, "Back")),
        _ => None,
    };
    let height = if compact { 54 } else { 88 };
    let mut footer = row![].spacing(18);
    if let Some((action, label)) = nav {
        let width = if launcher.main_size.width < 480.0 {
            95
        } else {
            178
        };
        footer =
            footer.push(control(launcher, action, label, width.into(), true, compact).height(Fill));
    }
    footer
        .push(
            framed(
                container(
                    text(tr(&launcher.checks.status))
                        .font(SERIF)
                        .size(if compact { 19 } else { 25 })
                        .center(),
                )
                .padding([5, 14])
                .center(Fill),
                PANEL,
            )
            .height(Fill),
        )
        .height(height)
        .into()
}

pub(super) fn actions(launcher: &Launcher) -> Vec<Action> {
    if let Some(overlay) = &launcher.overlay {
        return match overlay {
            Overlay::Folder { .. } => {
                let mut actions = vec![Action::Edit(Field::Folder), Action::UseFolder];
                if launcher.folder_dialog.is_none() {
                    actions.push(Action::Browse);
                }
                actions.push(Action::Back);
                actions
            }
            Overlay::Login(form) if form.busy => Vec::new(),
            Overlay::Login(_) => {
                let mut actions = vec![
                    Action::Edit(Field::Email),
                    Action::Edit(Field::Password),
                    Action::SaveLogin,
                    Action::UseOnce,
                    Action::ManualLogin,
                ];
                if can_forget_login(launcher) {
                    actions.push(Action::ForgetLogin);
                }
                actions
            }
        };
    }
    if matches!(launcher.page, Page::Graphics) {
        let mut actions = vec![Action::SmartGraphics];
        if launcher.launch_preferences.is_some() {
            actions.extend(
                LaunchChoice::FRAME
                    .into_iter()
                    .chain(LaunchChoice::VIDEO_MEMORY)
                    .chain(LaunchChoice::LOW_MEMORY)
                    .map(|(_, choice)| Action::LaunchChoice(choice)),
            );
        }
        actions.push(Action::Back);
        return actions;
    }
    let mut actions = page_actions(launcher);
    if matches!(launcher.page, Page::Folder(_) | Page::Menu) {
        actions.extend(Region::ALL.map(Action::Region));
        actions.push(Action::Polestar);
    }
    if matches!(launcher.page, Page::Folder(_)) {
        actions.push(Action::SmartGraphics);
    }
    actions
}

fn page_actions(launcher: &Launcher) -> Vec<Action> {
    match &launcher.page {
        Page::ChooseMode { .. } => vec![Action::Local],
        Page::Folder(_) => vec![Action::Install, Action::Choose],
        Page::Working if !launcher.cancelled() => vec![Action::CancelSetup],
        Page::Working | Page::Opening => Vec::new(),
        Page::Ready if matches!(launcher.login, Login::Ask) => {
            vec![Action::ConfigureLogin, Action::ManualLogin, Action::Menu]
        }
        Page::Ready => vec![Action::Play, Action::Menu],
        Page::Menu => {
            let mut actions = vec![Action::Choose, Action::ConfigureLogin];
            if launcher
                .ready_game
                .as_ref()
                .is_some_and(|game| game.root.join(".ds-streamed").is_file())
            {
                actions.push(Action::Update);
            }
            actions.extend([Action::Graphics, Action::Back]);
            actions
        }
        Page::Graphics => vec![Action::Back],
        Page::Failed(_) => vec![Action::Retry, Action::Choose],
        Page::UpdateRequired(_) => vec![Action::Update, Action::Choose],
    }
}

fn can_forget_login(launcher: &Launcher) -> bool {
    launcher.saved_for.is_some() || launcher.paths.config.join("use-saved-login").is_file()
}

fn page(launcher: &Launcher, compact: bool, width: f32) -> Element<'_, Message> {
    let (title, detail) = match &launcher.page {
        Page::Folder(detail) => (
            "Where is WoW Forever?",
            if detail.is_empty() {
                "Install it directly, or choose the folder with .build.info, Data, and the Windows ARM64 client."
            } else {
                detail
            },
        ),
        Page::Working => (
            launcher
                .active
                .as_ref()
                .map_or("Checking WoW Forever", |active| {
                    active.request.operation.title()
                }),
            "",
        ),
        Page::ChooseMode { .. } | Page::Opening => return Space::new(Fill, 0).into(),
        Page::Ready if matches!(launcher.login, Login::Ask) => (
            "Your Battle.net login",
            "Save your login for this client, use it once, or sign in directly in the game.",
        ),
        Page::Ready => {
            let card_width = if launcher.split {
                (width * 0.53).min(700.0)
            } else {
                700.0
            };
            return prompt(
                "Play WoW Forever",
                container(play_card(launcher, compact))
                    .width(Fill)
                    .max_width(card_width),
                compact,
            );
        }
        Page::Menu => ("Setup options", ""),
        Page::Graphics => ("Graphics", "These settings apply the next time you play."),
        Page::Failed(error) => ("WoW Forever couldn’t start", error.as_str()),
        Page::UpdateRequired(error) => ("The game needs an update", error.as_str()),
    };

    let mut content = column![].spacing(18).align_x(Horizontal::Center);
    if !detail.is_empty() {
        content = content.push(body_text(detail, compact));
    }

    let options = matches!(launcher.page, Page::Menu);
    if options {
        content = content.push(page_buttons(launcher, compact));
    }
    if matches!(launcher.page, Page::Folder(_) | Page::Menu) {
        content = content
            .push(
                row![
                    text(tr("Game region")).font(SERIF).size(17),
                    row(Region::ALL.into_iter().map(|region| {
                        control(
                            launcher,
                            Action::Region(region),
                            region.label(),
                            Shrink,
                            true,
                            true,
                        )
                        .padding([5, 9])
                        .height(32)
                        .into()
                    }))
                    .spacing(5)
                    .wrap(),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .wrap(),
            )
            .push(toggle(
                launcher,
                "Install the Polestar quest guide",
                launcher.polestar,
                Action::Polestar,
            ));
    }
    if matches!(launcher.page, Page::Folder(_) | Page::Graphics) {
        content = content.push(toggle(
            launcher,
            "Install Forever Smart Graphics",
            launcher.smart_graphics,
            Action::SmartGraphics,
        ));
    }
    if matches!(launcher.page, Page::Graphics) {
        if let Some(preferences) = launcher.launch_preferences {
            content = content.push(graphics_options(launcher, preferences));
        }
        if let Some(error) = &launcher.graphics_error {
            content = content.push(body_text(error, compact).style(skin::accent_text));
        }
    }
    if options {
        content = content.push(control(
            launcher,
            Action::Graphics,
            "Graphics",
            Fill,
            true,
            compact,
        ));
    } else if !matches!(launcher.page, Page::Graphics) {
        content = content.push(page_buttons(launcher, compact));
    }
    prompt(title, panel(content, compact), compact)
}

fn graphics_options(
    launcher: &Launcher,
    preferences: LaunchPreferences,
) -> Element<'static, Message> {
    let group = |title, choices: &[(&'static str, LaunchChoice)]| {
        column![
            skin::heading(tr(title), 18),
            row(choices.iter().map(|&(label, choice)| {
                let focused = launcher.focus == Some(Action::LaunchChoice(choice));
                control(
                    launcher,
                    Action::LaunchChoice(choice),
                    label,
                    Shrink,
                    true,
                    true,
                )
                .style(move |theme, status| {
                    let kind = if preferences.selected(choice) {
                        skin::Button::Selected
                    } else {
                        skin::Button::Bronze
                    };
                    let mut style = skin::button_style(theme, kind, status);
                    if focused {
                        style.border.color = skin::colors(theme).focus;
                        style.border.width = 2.0;
                    }
                    style
                })
                .height(34)
                .padding([5, 9])
                .into()
            }))
            .spacing(6)
            .wrap(),
        ]
        .spacing(5)
        .width(Fill)
    };
    column![
        group("Frame limit", &LaunchChoice::FRAME),
        group("Video memory cap", &LaunchChoice::VIDEO_MEMORY),
        group("Low-memory graphics", &LaunchChoice::LOW_MEMORY),
    ]
    .spacing(10)
    .into()
}

fn page_buttons(launcher: &Launcher, compact: bool) -> Element<'static, Message> {
    let controls = page_actions(launcher).into_iter().filter_map(|action| {
        let label = match action {
            Action::Install => "Install directly",
            Action::Choose => "Choose folder",
            Action::ConfigureLogin if matches!(launcher.page, Page::Menu) => "Battle.net login",
            Action::ConfigureLogin => "Enter login",
            Action::ManualLogin => "Use game sign-in",
            Action::Update => "Update",
            Action::Retry => "Try again",
            Action::CancelSetup => "Cancel",
            _ => return None,
        };
        Some(control(launcher, action, label, Fill, true, compact).into())
    });
    if launcher.split && launcher.main_size.width >= 600.0 {
        row(controls).spacing(14).width(Fill).into()
    } else {
        column(controls).spacing(14).width(Fill).into()
    }
}

fn folder_picker<'a>(
    launcher: &Launcher,
    path: &'a str,
    error: Option<&'static str>,
    compact: bool,
) -> Element<'a, Message> {
    let browsing = launcher.folder_dialog.is_some();
    let mut content = column![
        body_text(
            "Enter the folder path or open the desktop file picker.",
            compact
        ),
        field(
            Field::Folder,
            "/path/to/WoW Forever",
            path,
            Some(Action::UseFolder),
            true
        ),
    ]
    .spacing(16);
    if let Some(error) = error {
        content = content.push(body_text(error, compact).style(skin::accent_text));
    }
    content = content.push(
        row![
            control(
                launcher,
                Action::UseFolder,
                "Use folder",
                Shrink,
                true,
                compact
            ),
            control(
                launcher,
                Action::Browse,
                if browsing {
                    "Waiting for picker…"
                } else {
                    "Browse…"
                },
                Shrink,
                !browsing,
                compact,
            ),
            control(launcher, Action::Back, "Cancel", Shrink, true, compact)
        ]
        .spacing(10)
        .wrap(),
    );
    prompt(
        "Select WoW Forever folder",
        panel(content, compact),
        compact,
    )
}

fn login_form<'a>(
    launcher: &Launcher,
    form: &'a super::LoginForm,
    compact: bool,
) -> Element<'a, Message> {
    let enabled = !form.busy;
    let mut buttons = row![
        control(
            launcher,
            Action::SaveLogin,
            "Save login",
            Shrink,
            enabled,
            compact
        ),
        control(
            launcher,
            Action::UseOnce,
            "Use once",
            Shrink,
            enabled,
            compact
        ),
        control(
            launcher,
            Action::ManualLogin,
            "Use game sign-in",
            Shrink,
            enabled,
            compact
        ),
    ];
    if can_forget_login(launcher) {
        buttons = buttons.push(control(
            launcher,
            Action::ForgetLogin,
            "Forget saved login",
            Shrink,
            enabled,
            compact,
        ));
    }
    let notice = form.notice.as_deref().unwrap_or(
        "Save your login in system password storage for this client, or use it once. Armada writes a temporary login.txt beside the client when you play.",
    );
    let content = column![
        body_text(notice, compact).style(move |theme| {
            let colors = skin::colors(theme);
            text::Style {
                color: Some(if form.notice.is_some() {
                    colors.accent
                } else {
                    colors.text
                }),
            }
        }),
        field(
            Field::Email,
            "Battle.net email",
            &form.email,
            Some(Action::Edit(Field::Password)),
            enabled
        ),
        field(
            Field::Password,
            "Password",
            &form.password,
            Some(Action::UseOnce),
            enabled
        ),
        buttons.spacing(10).wrap(),
    ]
    .spacing(16);
    prompt("Configure Login", panel(content, compact), compact)
}

fn field<'a>(
    field: Field,
    placeholder: &'static str,
    value: &'a str,
    submit: Option<Action>,
    enabled: bool,
) -> text_input::TextInput<'a, Message> {
    let input = text_input(tr(placeholder), value)
        .id(field.id())
        .secure(field == Field::Password)
        .font(SERIF)
        .size(19)
        .padding(12)
        .style(|theme, status| {
            let colors = skin::colors(theme);
            text_input::Style {
                background: colors.field.into(),
                border: Border {
                    color: if status == text_input::Status::Focused {
                        colors.focus
                    } else {
                        colors.edge
                    },
                    width: if status == text_input::Status::Focused {
                        2.0
                    } else {
                        1.0
                    },
                    radius: 4.0.into(),
                },
                icon: colors.muted,
                placeholder: colors.muted,
                value: if status == text_input::Status::Disabled {
                    colors.muted
                } else {
                    colors.text
                },
                selection: colors.edge,
            }
        });
    if enabled {
        input
            .on_input(move |value| Message::Edit(Edit { field, value }))
            .on_submit_maybe(submit.map(Message::Action))
    } else {
        input
    }
}

fn toggle(
    launcher: &Launcher,
    label: &'static str,
    checked: bool,
    action: Action,
) -> Element<'static, Message> {
    let focused = launcher.focus == Some(action);
    let toggle = checkbox(tr(label), checked)
        .font(SERIF)
        .size(20)
        .text_size(20)
        .spacing(9)
        .on_toggle(move |_| Message::Action(action))
        .style(move |theme, status| {
            let colors = skin::colors(theme);
            checkbox::Style {
                background: if matches!(status, checkbox::Status::Hovered { .. }) {
                    colors.raised
                } else {
                    colors.ink
                }
                .into(),
                icon_color: colors.accent,
                border: Border {
                    color: if checked { colors.accent } else { colors.edge },
                    width: 1.0,
                    radius: 3.0.into(),
                },
                text_color: Some(if checked { colors.accent } else { colors.text }),
            }
        });
    container(toggle)
        .padding([4, 8])
        .style(move |theme| {
            container::Style::default().border(Border {
                color: if focused {
                    skin::colors(theme).focus
                } else {
                    Color::TRANSPARENT
                },
                width: 2.0,
                radius: 4.0.into(),
            })
        })
        .into()
}

fn control<'a>(
    launcher: &Launcher,
    action: Action,
    label: &'static str,
    width: Length,
    enabled: bool,
    compact: bool,
) -> Button<'a, Message> {
    let focused = focused(launcher, action);
    let kind = match action {
        Action::Region(region) if launcher.region == region => skin::Button::Selected,
        Action::Region(_) | Action::LaunchChoice(_) => skin::Button::Bronze,
        _ => skin::Button::Red,
    };
    let style = move |theme: &iced::Theme, status| {
        let mut style = skin::button_style(theme, kind, status);
        if focused {
            style.border.color = skin::colors(theme).focus;
            style.border.width = 2.0;
            style.shadow = focus_glow(theme);
        } else if kind == skin::Button::Red
            && status == button::Status::Active
            && skin::is_classic(theme)
        {
            style.border.color = Color::from_rgb8(114, 119, 109);
            style.border.width = 2.0;
        }
        style
    };
    let content = text(tr(label))
        .font(SERIF)
        .size(if compact { 19 } else { 24 })
        .width(if width == Shrink { Shrink } else { Fill })
        .height(Fill)
        .center();
    let button = if kind == skin::Button::Red {
        launcher.button_art.button(content, [5, 12], style)
    } else {
        button(content).padding([5, 12]).style(style)
    };
    button
        .width(width)
        .height(if compact { 50 } else { 72 })
        .on_press_maybe(enabled.then_some(Message::Action(action)))
}

fn focused(launcher: &Launcher, action: Action) -> bool {
    let default = match launcher.page {
        Page::Folder(_) => Some(Action::Install),
        Page::Ready if matches!(launcher.login, Login::Ask) => Some(Action::ConfigureLogin),
        Page::Ready => Some(Action::Play),
        Page::Menu => Some(Action::Choose),
        Page::Graphics => Some(Action::Back),
        Page::Failed(_) => Some(Action::Retry),
        Page::UpdateRequired(_) => Some(Action::Update),
        Page::ChooseMode { .. } | Page::Working | Page::Opening => None,
    };
    launcher
        .focus
        .or(default.filter(|_| launcher.overlay.is_none()))
        == Some(action)
}

fn focus_glow(theme: &iced::Theme) -> Shadow {
    Shadow {
        color: if skin::is_classic(theme) {
            Color::from_rgba8(202, 132, 39, 0.9)
        } else {
            Color {
                a: 0.9,
                ..skin::colors(theme).focus
            }
        },
        blur_radius: 10.0,
        ..Shadow::default()
    }
}

fn panel<'a>(content: Column<'a, Message>, compact: bool) -> container::Container<'a, Message> {
    framed(
        container(content.width(Fill)).padding(if compact { 16 } else { 30 }),
        Color::from_rgba8(24, 18, 12, 0.96),
    )
}

fn framed<'a>(
    content: container::Container<'a, Message>,
    background: Color,
) -> container::Container<'a, Message> {
    container(content.width(Fill).style(move |theme| {
        let mut style = skin::panel(theme);
        if skin::is_classic(theme) {
            style.background = Some(background.into());
            style.border.color = Color::from_rgb8(84, 66, 48);
        } else {
            let colors = skin::colors(theme);
            style.background = Some(colors.panel.into());
            style.border.color = colors.edge_dim;
        }
        style
    }))
    .padding(1)
    .width(Fill)
    .style(|theme| {
        container::Style::default()
            .border(Border {
                color: skin::colors(theme).edge,
                width: 1.0,
                radius: 5.0.into(),
            })
            .shadow(Shadow {
                color: Color::BLACK,
                offset: Vector::new(0.0, 3.0),
                blur_radius: 12.0,
            })
    })
}

fn prompt<'a>(
    title: &'a str,
    content: container::Container<'a, Message>,
    compact: bool,
) -> Element<'a, Message> {
    column![title_text(title, if compact { 33 } else { 46 }), content]
        .spacing(24)
        .width(Fill)
        .align_x(Horizontal::Center)
        .into()
}

fn title_text(title: &str, size: u16) -> iced::widget::Text<'_> {
    skin::heading(tr(title), size)
        .font(Font {
            weight: iced::font::Weight::Bold,
            ..skin::title_font()
        })
        .width(Fill)
        .center()
}

fn body_text(value: &str, compact: bool) -> iced::widget::Text<'_> {
    text(tr(value))
        .font(SERIF)
        .size(if compact { 19 } else { 24 })
        .width(Fill)
        .center()
        .shaping(text::Shaping::Advanced)
}

fn checks(launcher: &Launcher, large: bool) -> Element<'_, Message> {
    let model = &launcher.checks;
    let colors = skin::colors(&launcher.appearance.theme);
    let mut rows = column![
        title_text("World of Warcraft: Forever", if large { 46 } else { 32 }),
        container(Space::new(Fill, 1)).style(move |_| {
            container::Style::default().background(
                iced::gradient::Linear::new(iced::Radians(std::f32::consts::FRAC_PI_2))
                    .add_stop(0.0, Color::TRANSPARENT)
                    .add_stop(0.5, colors.edge)
                    .add_stop(1.0, Color::TRANSPARENT),
            )
        }),
    ]
    .spacing(if large { 12 } else { 8 });
    let size = if large { 29 } else { 21 };
    if !matches!(launcher.page, Page::Opening) {
        for (step, title) in [
            (Step::Folder, "Game folder"),
            (Step::Art, "Game art"),
            (Step::Addons, "Add-ons"),
            (Step::Build, "Client build"),
            (Step::Runtime, "ARM64 Proton"),
            (Step::Game, "Start World of Warcraft"),
        ] {
            let (mark, color, title) = if step < model.step {
                if step == Step::Art && !model.art_ready {
                    ("◆", colors.muted, "Game art (waiting for local files)")
                } else {
                    ("✓", colors.accent, title)
                }
            } else if step == model.step {
                match model.state {
                    CheckState::Idle if step == Step::Addons => {
                        ("◆", colors.muted, "Add-ons (installed when you play)")
                    }
                    CheckState::Idle => ("◆", colors.muted, title),
                    CheckState::Running => ("›", colors.accent, title),
                    CheckState::Failed => ("!", Color::from_rgb8(255, 99, 68), title),
                }
            } else {
                ("◆", colors.muted, title)
            };
            rows = rows.push(check_row(mark, color, title, size, colors.text));
            if step == model.step
                && let Some(fraction) = model.progress
            {
                rows = rows.push(
                    container(
                        progress_bar(0.0..=1.0, fraction)
                            .height(12)
                            .style(move |_| progress_bar::Style {
                                background: colors.ink.into(),
                                bar: colors.accent.into(),
                                border: Border {
                                    color: colors.edge,
                                    width: 1.0,
                                    radius: 2.0.into(),
                                },
                            }),
                    )
                    .padding([0, 26]),
                );
            }
            if step == Step::Folder {
                let (mark, color, title) = match launcher.login {
                    Login::Ask => ("◆", colors.muted, "Battle.net login"),
                    Login::Manual => ("✓", colors.accent, "Battle.net login (in game)"),
                    Login::Saved(_) => ("✓", colors.accent, "Battle.net login (saved)"),
                    Login::Once(..) => ("✓", colors.accent, "Battle.net login (use once)"),
                };
                rows = rows.push(check_row(mark, color, title, size, colors.text));
            }
        }
    }
    if launcher.split && !model.status.is_empty() {
        rows = rows.push(body_text(model.status.as_str(), !large).style(skin::accent_text));
    }
    framed(
        container(rows).padding(if large { [42, 58] } else { [22, 26] }),
        Color::from_rgba8(14, 11, 8, 0.91),
    )
    .into()
}

fn check_row(
    mark: &'static str,
    color: Color,
    title: &'static str,
    size: u16,
    normal: Color,
) -> Element<'static, Message> {
    container(
        row![
            text(mark)
                .shaping(text::Shaping::Advanced)
                .size(size - 4)
                .width(28)
                .center()
                .color(color),
            text(tr(title))
                .font(SERIF)
                .size(size)
                .color(if mark == "✓" { normal } else { color }),
        ]
        .align_y(Alignment::Center)
        .spacing(10),
    )
    .padding(if size >= 29 { [6, 0] } else { [1, 0] })
    .into()
}

fn play_card<'a>(launcher: &Launcher, compact: bool) -> Button<'a, Message> {
    let focused = focused(launcher, Action::Play);
    let card = column![
        title_text("Local", if compact { 33 } else { 50 }),
        handheld(compact),
        body_text("WoW Forever runs on this device.", compact),
        title_text("Play", if compact { 23 } else { 29 }),
    ]
    .spacing(12)
    .align_x(Horizontal::Center);
    let accept = container(text("A").font(SERIF).size(24).style(|theme| text::Style {
        color: Some(skin::colors(theme).text),
    }))
    .center(36)
    .style(|theme| {
        let colors = skin::colors(theme);
        container::Style::default()
            .background(colors.ink)
            .border(Border {
                width: 2.0,
                color: colors.muted,
                radius: 18.0.into(),
            })
    });
    let contents: Element<'_, _> = if focused {
        stack![card, accept].into()
    } else {
        card.into()
    };
    button(contents)
        .width(Fill)
        .padding([18, 24])
        .style(move |theme, status| {
            let mut style = skin::button_style(theme, skin::Button::Bronze, status);
            if status == button::Status::Active && skin::is_classic(theme) {
                style.background = Some(Color::from_rgba8(20, 15, 9, 0.89).into());
            }
            style.border.width = if focused { 3.0 } else { 2.0 };
            if focused {
                style.border.color = skin::colors(theme).focus;
                style.shadow = focus_glow(theme);
            }
            style
        })
        .on_press(Message::Action(Action::Play))
}

fn handheld(compact: bool) -> Element<'static, Message> {
    let scale = if compact { 1.0 } else { 1.5 };
    let gold = |width: f32, height: f32| {
        container(Space::new(width * scale, height * scale)).style(|theme| {
            container::Style::default()
                .background(skin::colors(theme).accent)
                .border(Border {
                    radius: 5.0.into(),
                    ..Border::default()
                })
        })
    };
    let dpad = stack![
        container(gold(26., 4.)).center(26.0 * scale),
        container(gold(4., 26.)).center(26.0 * scale),
    ];
    let buttons = column![
        container(gold(8., 8.)).align_right(21.0 * scale),
        container(gold(8., 8.)).align_left(21.0 * scale),
    ]
    .spacing(3.0 * scale);
    let face = |contents: Element<'static, Message>| {
        container(contents)
            .center_x(102.0 * scale)
            .center_y(72.0 * scale)
            .style(move |theme| {
                let accent = skin::colors(theme).accent;
                container::Style::default()
                    .background(Color { a: 0.26, ..accent })
                    .border(Border {
                        width: 4.0 * scale,
                        color: accent,
                        radius: (9.0 * scale).into(),
                    })
            })
    };
    column![
        face(Space::new(0, 0).into()),
        face(
            row![dpad, buttons]
                .align_y(Alignment::Center)
                .spacing(22.0 * scale)
                .into()
        ),
    ]
    .spacing(9.0 * scale)
    .into()
}

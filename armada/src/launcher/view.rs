use iced::alignment::Horizontal;
use iced::widget::{
    Button, Column, Space, button, checkbox, column, container, progress_bar, row, scrollable,
    stack, text, text_input,
};
use iced::{Alignment, Border, Color, Element, Fill, Font, Length, Shadow, Shrink, Vector, window};

use crate::appearance::Presentation;
use crate::launch::{LaunchChoice, LaunchPreferences};
use crate::loading::{LoadingScene, Screen};
use crate::localization::tr;
use crate::skin::{self, PANEL, SERIF};

use super::lower::{Context, Press, Shortcut, SignIn, Status};
use super::{
    Action, CheckState, Checks, Edit, Field, Launcher, Message, Overlay, Page, Region, Step,
};

pub(super) fn render(launcher: &Launcher, id: window::Id) -> Element<'_, Message> {
    if launcher.checks_window == Some(id) {
        return lower(
            &launcher.scene,
            &launcher.appearance,
            launcher.checks_size,
            &launcher.checks,
            launcher.status(),
        );
    }

    let size = launcher.main_size;
    let compact = size.width < 1000.0;
    let margin = if compact { 20 } else { 36 };
    let split = launcher.split();
    let status = launcher.status();
    let opening = matches!(launcher.page, Page::Opening { .. });
    let main = match &launcher.overlay {
        Some(Overlay::Folder { path, error }) => folder_picker(launcher, path, *error, compact),
        Some(Overlay::Login(form)) => login_form(launcher, form, compact),
        None => page(launcher, compact),
    };
    let body: Element<'_, _> = if split || opening || (compact && launcher.overlay.is_some()) {
        main
    } else {
        let checks = checks(
            &launcher.checks,
            status,
            &launcher.appearance.theme,
            false,
            false,
        );
        if size.width >= 820.0 {
            row![checks, main]
                .spacing(24)
                .align_y(Alignment::Center)
                .into()
        } else {
            column![main, checks].spacing(24).into()
        }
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
            if split { Screen::Top } else { Screen::Single },
            launcher.appearance.art_light,
        ),
        container(column![body, footer(launcher, compact)].spacing(24))
            .padding(margin)
            .width(Fill)
            .height(Fill),
    ]
    .into()
}

pub(super) fn lower<'a>(
    scene: &'a LoadingScene,
    appearance: &Presentation,
    size: iced::Size,
    model: &Checks,
    status: Status,
) -> Element<'a, Message> {
    let large = size.height >= 800.0;
    let width = (size.width - 40.0).clamp(1.0, 700.0);
    let content = checks(model, status, &appearance.theme, large, true);
    stack![
        scene.view(Screen::Bottom, appearance.art_light),
        container(scrollable(content).width(width))
            .padding(20)
            .center(Fill),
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
                actions.push(Action::Back);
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
        Page::Folder(_) => vec![Action::Install, Action::Choose],
        Page::Working if !launcher.cancelled() => vec![Action::CancelSetup],
        Page::Working | Page::Opening { .. } => Vec::new(),
        Page::Ready => vec![Action::Play, Action::ConfigureLogin, Action::Menu],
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

fn page(launcher: &Launcher, compact: bool) -> Element<'_, Message> {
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
        Page::Opening {
            show_startup_hint: true,
        } => {
            let hint = body_text(
                "The first launch can take several minutes while World of Warcraft downloads game data.",
                compact,
            );
            return container(panel(column![hint], compact).max_width(620))
                .center_x(Fill)
                .into();
        }
        Page::Opening {
            show_startup_hint: false,
        } => return Space::new(Fill, 0).into(),
        Page::Ready => {
            let sign_in = match launcher.sign_in() {
                SignIn::InGame => "Sign in when the game opens.",
                SignIn::Saved => "Use the saved Battle.net login for this client.",
                SignIn::Once => "Use the entered Battle.net login for this launch.",
            };
            let content =
                column![
                    control(launcher, Action::Play, "Play", Fill, true, compact)
                        .height(if compact { 64 } else { 88 }),
                    body_text(sign_in, compact),
                    control(
                        launcher,
                        Action::ConfigureLogin,
                        "Battle.net login",
                        Fill,
                        true,
                        compact
                    ),
                ]
                .spacing(14);
            return prompt(
                "Play WoW Forever",
                panel(content, compact).max_width(620),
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
    let mut frame = group("Frame limit", &LaunchChoice::FRAME);
    if preferences.frame_limit_aside {
        frame = frame.push(
            text(tr("Frame limit: set aside while smart mode is on"))
                .size(14)
                .style(skin::muted_text),
        );
    }
    column![
        frame,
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
            Action::ConfigureLogin => "Battle.net login",
            Action::Update => "Update",
            Action::Retry => "Try again",
            Action::CancelSetup => "Cancel",
            _ => return None,
        };
        Some(control(launcher, action, label, Fill, true, compact).into())
    });
    if launcher.split() && launcher.main_size.width >= 600.0 {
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
    buttons = buttons.push(control(
        launcher,
        Action::Back,
        "Cancel",
        Shrink,
        enabled,
        compact,
    ));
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
    let focused = launcher.focused_action() == Some(action);
    let kind = match action {
        Action::Region(region) if launcher.region == region => skin::Button::Selected,
        Action::Region(_) | Action::LaunchChoice(_) | Action::ConfigureLogin => {
            skin::Button::Bronze
        }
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
    container(
        column![title_text(title, if compact { 33 } else { 46 }), content]
            .spacing(24)
            .width(Fill)
            .max_width(860)
            .align_x(Horizontal::Center),
    )
    .center_x(Fill)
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

fn checks(
    model: &Checks,
    status: Status,
    theme: &iced::Theme,
    large: bool,
    lower: bool,
) -> Element<'static, Message> {
    let colors = skin::colors(theme);
    let mut rows = column![
        title_text("World of Warcraft: Forever", if large { 39 } else { 32 }),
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
    if status.context != Context::Opening {
        for (step, title) in [
            (Step::Folder, "Game folder"),
            (Step::Build, "Client build"),
            (Step::Art, "Game art"),
            (Step::Runtime, "ARM64 Proton"),
            (Step::Addons, "Add-ons"),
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
        }
        if let Some(sign_in) = status.sign_in {
            let title = match sign_in {
                SignIn::InGame => "Battle.net login (in game)",
                SignIn::Saved => "Battle.net login (saved)",
                SignIn::Once => "Battle.net login (use once)",
            };
            rows = rows.push(check_row("✓", colors.accent, title, size, colors.text));
        }
    }
    if lower {
        let detail = match status.context {
            Context::FolderEntry => Some("Choose the game folder on the upper screen."),
            Context::BattleNet { busy: false } => {
                Some("Enter your Battle.net login on the upper screen.")
            }
            Context::BattleNet { busy: true } => Some("Opening Armada’s password storage…"),
            Context::Failed => Some("See the upper screen for error details."),
            Context::UpdateRequired => Some("Update WoW Forever on the upper screen."),
            _ => None,
        };
        let summary = detail.unwrap_or(&model.status);
        if !summary.is_empty() {
            rows = rows.push(
                text(tr(summary).to_owned())
                    .font(SERIF)
                    .size(if large { 23 } else { 19 })
                    .width(Fill)
                    .center()
                    .style(skin::accent_text),
            );
        }
        let buttons = status.context.shortcuts();
        if !buttons.is_empty() {
            rows = rows.push(
                row(buttons.iter().copied().map(|shortcut| {
                    let (label, kind) = match shortcut {
                        Shortcut::Play => ("Play", skin::Button::Red),
                        Shortcut::BattleNet => ("Battle.net login", skin::Button::Bronze),
                        Shortcut::ChooseFolder => ("Choose folder", skin::Button::Bronze),
                        Shortcut::Retry => ("Try again", skin::Button::Red),
                    };
                    button(text(tr(label)).font(SERIF).size(20).width(Fill).center())
                        .style(move |theme, state| skin::button_style(theme, kind, state))
                        .padding([10, 16])
                        .width(Fill)
                        .on_press(Message::Shortcut(Press {
                            epoch: status.epoch,
                            shortcut,
                        }))
                        .into()
                }))
                .width(Fill)
                .spacing(12),
            );
        }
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

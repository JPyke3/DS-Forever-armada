use iced::widget::canvas::{self, Canvas};
use iced::widget::{
    Button, Column, button, checkbox, column, container, progress_bar, row, rule, scrollable,
    stack, text, text_input,
};
use iced::{Alignment, Border, Color, Element, Fill, Font, Point, Rectangle, Size, Theme, window};

use crate::loading::Screen;

use super::{
    Action, CheckState, Edit, Field, Launcher, Login, Message, Overlay, Page, Region, Step,
};

const GOLD: Color = Color::from_rgb(1.0, 0.81, 0.36);
const TEXT: Color = Color::from_rgb(0.96, 0.91, 0.81);
const MUTED: Color = Color::from_rgb(0.77, 0.72, 0.64);
const BORDER: Color = Color::from_rgb(0.46, 0.35, 0.21);

pub(super) fn render(launcher: &Launcher, id: window::Id) -> Element<'_, Message> {
    let checks_only = launcher.checks_window == Some(id);
    let screen = if checks_only {
        Screen::Top
    } else if launcher.split {
        Screen::Bottom
    } else {
        Screen::Single
    };
    let content = if checks_only {
        checks(launcher)
    } else {
        let main = match &launcher.overlay {
            Some(Overlay::Folder { path, error }) => folder_picker(launcher, path, *error),
            Some(Overlay::Login(form)) => login_form(launcher, form),
            None => page(launcher),
        };
        let mut body = column![main].spacing(16);
        if !launcher.split && launcher.overlay.is_none() && !matches!(launcher.page, Page::Opening)
        {
            body = body.push(checks(launcher));
        }
        body.into()
    };

    stack![
        launcher.scene.view(screen),
        container(
            scrollable(
                container(container(content).width(Fill).max_width(576))
                    .center_x(Fill)
                    .padding(20),
            )
            .width(Fill),
        )
        .center(Fill),
    ]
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
            Overlay::Login(form) if form.forgetting => Vec::new(),
            Overlay::Login(_) => {
                let mut actions = vec![
                    Action::Edit(Field::Email),
                    Action::Edit(Field::Password),
                    Action::UseOnce,
                    Action::ManualLogin,
                ];
                if legacy_login(launcher) {
                    actions.push(Action::ForgetLogin);
                }
                actions
            }
        };
    }
    let mut actions = page_actions(launcher);
    if matches!(launcher.page, Page::Folder(_) | Page::Menu) {
        actions.extend(Region::ALL.map(Action::Region));
        actions.push(Action::Polestar);
    }
    if matches!(launcher.page, Page::Folder(_) | Page::Graphics) {
        actions.push(Action::SmartGraphics);
    }
    actions
}

fn page_actions(launcher: &Launcher) -> Vec<Action> {
    match &launcher.page {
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
                .ready_root
                .as_ref()
                .is_some_and(|root| root.join(".ds-streamed").is_file())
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

fn legacy_login(launcher: &Launcher) -> bool {
    launcher.paths.config.join("use-saved-login").is_file()
}

fn page(launcher: &Launcher) -> Element<'_, Message> {
    let start_actions = page_actions(launcher);
    let (title, detail) = match &launcher.page {
        Page::Folder(detail) => (
            "Where is WoW Forever?",
            if detail.is_empty() {
                "Install it directly, or select the folder containing .build.info, Data, and the Windows ARM64 client."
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
            launcher.checks.status.as_str(),
        ),
        Page::Opening => ("Opening the game…", ""),
        Page::Ready if matches!(launcher.login, Login::Ask) => (
            "Your Battle.net login",
            "Use your login once, or sign in directly in the game.",
        ),
        Page::Ready => ("Play WoW Forever", ""),
        Page::Menu => ("Setup options", ""),
        Page::Graphics => (
            "Graphics",
            "Armada applies this add-on option the next time you play.",
        ),
        Page::Failed(error) => ("WoW Forever couldn’t start", error.as_str()),
        Page::UpdateRequired(error) => ("The game needs an update", error.as_str()),
    };
    let mut content = column![heading(title)].spacing(14).width(Fill);
    if !detail.is_empty() {
        content = content.push(text(detail).size(16).color(MUTED));
    }
    if matches!(launcher.page, Page::Ready) && !matches!(launcher.login, Login::Ask) {
        content = content.push(play_card(launcher));
    }
    if matches!(launcher.page, Page::Folder(_) | Page::Menu) {
        content = content.push(
            column![
                text("Game region").size(15).color(TEXT),
                row(Region::ALL.into_iter().map(|region| {
                    control(
                        launcher,
                        Action::Region(region),
                        region.label(),
                        launcher.region == region,
                        true,
                    )
                    .into()
                }))
                .spacing(6)
                .wrap(),
                toggle(
                    launcher,
                    "Install the Polestar quest guide",
                    launcher.polestar,
                    Action::Polestar
                ),
            ]
            .spacing(7),
        );
    }
    if matches!(launcher.page, Page::Folder(_) | Page::Graphics) {
        content = content.push(toggle(
            launcher,
            "Install Forever Smart Graphics",
            launcher.smart_graphics,
            Action::SmartGraphics,
        ));
    }
    let buttons = row(start_actions.into_iter().filter_map(|action| {
        let (label, primary) = match action {
            Action::Install => ("Install directly", true),
            Action::Choose => ("Choose folder", false),
            Action::ConfigureLogin if matches!(launcher.page, Page::Menu) => {
                ("Change login", false)
            }
            Action::ConfigureLogin => ("Enter login", true),
            Action::ManualLogin => ("Play without", false),
            Action::Update => ("Update", true),
            Action::Retry => ("Try again", true),
            Action::CancelSetup => ("Cancel", false),
            Action::Menu => ("Menu", false),
            Action::Back => ("Back", false),
            Action::Graphics => ("Graphics", false),
            _ => return None,
        };
        Some(control(launcher, action, label, primary, true).into())
    }))
    .spacing(8)
    .wrap();
    panel(content.push(buttons)).into()
}

fn folder_picker<'a>(
    launcher: &Launcher,
    path: &'a str,
    error: Option<&'static str>,
) -> Element<'a, Message> {
    let browsing = launcher.folder_dialog.is_some();
    let mut content = column![
        heading("Select WoW Forever folder"),
        text("Enter the folder path or open the desktop file picker.").color(MUTED),
        field(
            Field::Folder,
            "/path/to/WoW Forever",
            path,
            Some(Action::UseFolder),
            true
        ),
    ]
    .spacing(14);
    if let Some(error) = error {
        content = content.push(text(error).color(GOLD));
    }
    panel(
        content.push(
            row![
                control(launcher, Action::UseFolder, "Use folder", true, true),
                control(
                    launcher,
                    Action::Browse,
                    if browsing {
                        "Waiting for picker…"
                    } else {
                        "Browse…"
                    },
                    false,
                    !browsing,
                ),
                control(launcher, Action::Back, "Cancel", false, true),
            ]
            .spacing(8)
            .wrap(),
        ),
    )
    .into()
}

fn login_form<'a>(launcher: &Launcher, form: &'a super::LoginForm) -> Element<'a, Message> {
    let enabled = !form.forgetting;
    let mut buttons = row![
        control(launcher, Action::UseOnce, "Use once", true, enabled),
        control(
            launcher,
            Action::ManualLogin,
            "Use game sign-in",
            false,
            enabled
        ),
    ];
    if legacy_login(launcher) {
        buttons = buttons.push(control(
            launcher,
            Action::ForgetLogin,
            "Forget saved login",
            false,
            enabled,
        ));
    }
    panel(
        column![
            heading("Configure Login"),
            text(form.notice.as_deref().unwrap_or(
                "Use this login once. Armada writes a temporary login.txt beside the chosen client.",
            ))
            .color(if form.notice.is_some() { GOLD } else { MUTED }),
            field(Field::Email, "Battle.net email", &form.email, Some(Action::Edit(Field::Password)), enabled),
            field(Field::Password, "Password", &form.password, Some(Action::UseOnce), enabled),
            buttons.spacing(8).wrap(),
        ]
        .spacing(14),
    )
    .into()
}

fn field<'a>(
    field: Field,
    placeholder: &'static str,
    value: &'a str,
    submit: Option<Action>,
    enabled: bool,
) -> text_input::TextInput<'a, Message> {
    let input = text_input(placeholder, value)
        .id(field.id())
        .secure(field == Field::Password)
        .padding(11);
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
    checkbox(label, checked)
        .on_toggle(move |_| Message::Action(action))
        .style(move |theme, status| {
            let mut style = checkbox::primary(theme, status);
            style.text_color = Some(if focused || checked { GOLD } else { TEXT });
            style
        })
        .into()
}

fn control(
    launcher: &Launcher,
    action: Action,
    label: &'static str,
    primary: bool,
    enabled: bool,
) -> Button<'static, Message> {
    let focus = launcher.focus == Some(action);
    button(text(label).size(16))
        .padding([11, 15])
        .style(move |_, status| button_style(status, primary, focus))
        .on_press_maybe(enabled.then_some(Message::Action(action)))
}

fn button_style(status: button::Status, primary: bool, focus: bool) -> button::Style {
    let background = match (status, primary) {
        (button::Status::Disabled, _) => Color::from_rgb(0.19, 0.16, 0.13),
        (button::Status::Hovered | button::Status::Pressed, true) => {
            Color::from_rgb(0.53, 0.20, 0.13)
        }
        (button::Status::Hovered | button::Status::Pressed, false) => {
            Color::from_rgb(0.27, 0.22, 0.15)
        }
        (_, true) => Color::from_rgb(0.39, 0.12, 0.09),
        (_, false) => Color::from_rgb(0.16, 0.13, 0.10),
    };
    button::Style {
        background: Some(background.into()),
        text_color: if status == button::Status::Disabled {
            MUTED
        } else {
            TEXT
        },
        border: Border {
            radius: 5.0.into(),
            width: if focus { 2.0 } else { 1.0 },
            color: if focus { GOLD } else { BORDER },
        },
        ..button::Style::default()
    }
}

fn panel<'a>(body: Column<'a, Message>) -> container::Container<'a, Message> {
    container(body)
        .width(Fill)
        .padding([18, 22])
        .style(|_| container::Style {
            background: Some(Color::from_rgba(0.09, 0.07, 0.05, 0.96).into()),
            border: Border {
                radius: 8.0.into(),
                width: 1.0,
                color: BORDER,
            },
            text_color: Some(TEXT),
            ..container::Style::default()
        })
}

fn heading(title: &str) -> iced::widget::Text<'_> {
    text(title)
        .size(30)
        .font(Font {
            family: iced::font::Family::Serif,
            ..Font::DEFAULT
        })
        .color(GOLD)
}

fn checks(launcher: &Launcher) -> Element<'_, Message> {
    let model = &launcher.checks;
    let mut rows = column![
        text("World of Warcraft: Forever").size(20).color(GOLD),
        rule::Rule::horizontal(1).style(|_| rule::Style {
            color: BORDER,
            width: 1,
            radius: 0.0.into(),
            fill_mode: rule::FillMode::Full,
        }),
    ]
    .spacing(7);
    if !matches!(launcher.page, Page::Opening) {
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
                    ("·", MUTED, "Game art (waiting for local files)")
                } else {
                    ("OK", GOLD, title)
                }
            } else if step == model.step {
                match model.state {
                    CheckState::Idle if step == Step::Addons => {
                        ("·", MUTED, "Add-ons (installed when you play)")
                    }
                    CheckState::Idle => ("·", MUTED, title),
                    CheckState::Running => (">", GOLD, title),
                    CheckState::Failed => ("!", Color::from_rgb(1.0, 0.57, 0.45), title),
                }
            } else {
                ("·", MUTED, title)
            };
            rows = rows.push(check_row(mark, color, title));
            if step == model.step
                && let Some(fraction) = model.progress
            {
                rows = rows.push(progress_bar(0.0..=1.0, fraction).height(5).style(|_| {
                    progress_bar::Style {
                        background: BORDER.into(),
                        bar: GOLD.into(),
                        border: Border::default(),
                    }
                }));
            }
        }
        let (mark, color, title) = match launcher.login {
            Login::Ask => ("·", MUTED, "Battle.net login"),
            Login::Manual => ("OK", GOLD, "Battle.net login (in game)"),
            Login::Once(_) => ("OK", GOLD, "Battle.net login (use once)"),
        };
        rows = rows.push(check_row(mark, color, title));
    }
    if launcher.split && !model.status.is_empty() {
        rows = rows.push(text(model.status.as_str()).size(15).color(MUTED));
    }
    panel(rows).into()
}

fn check_row(mark: &'static str, color: Color, title: &'static str) -> Element<'static, Message> {
    row![
        text(mark).size(14).width(26).color(color),
        text(title).size(15).color(TEXT),
    ]
    .align_y(Alignment::Center)
    .into()
}

fn play_card(launcher: &Launcher) -> Element<'static, Message> {
    let focus = launcher.focus == Some(Action::Play);
    button(
        row![
            Canvas::new(Handheld).width(84).height(110),
            column![
                text("Play").size(26).color(GOLD),
                text("WoW Forever runs on this device.")
                    .size(15)
                    .color(TEXT),
            ]
            .spacing(5),
        ]
        .spacing(18)
        .align_y(Alignment::Center),
    )
    .width(Fill)
    .padding([14, 20])
    .style(move |_, status| button_style(status, false, focus))
    .on_press(Message::Action(Action::Play))
    .into()
}

struct Handheld;

impl canvas::Program<Message> for Handheld {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let stroke = canvas::Stroke::default().with_color(GOLD).with_width(2.5);
        for y in [6.0, 57.0] {
            let shell = canvas::Path::rounded_rectangle(
                Point::new(4.0, y),
                Size::new(76.0, 45.0),
                6.0.into(),
            );
            frame.fill(&shell, Color::from_rgba(0.56, 0.37, 0.12, 0.23));
            frame.stroke(&shell, stroke);
        }
        frame.stroke(
            &canvas::Path::line(Point::new(14.0, 79.0), Point::new(32.0, 79.0)),
            stroke,
        );
        frame.stroke(
            &canvas::Path::line(Point::new(23.0, 70.0), Point::new(23.0, 88.0)),
            stroke,
        );
        for (x, y) in [(56.0, 83.0), (67.0, 74.0)] {
            frame.fill(&canvas::Path::circle(Point::new(x, y), 3.0), GOLD);
        }
        vec![frame.into_geometry()]
    }
}

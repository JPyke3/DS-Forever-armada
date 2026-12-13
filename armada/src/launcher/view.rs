mod crossbar;
mod motifs;

use std::borrow::Cow;
use std::path::Path;

use iced::advanced::widget::{Id, Operation, operate, operation};
use iced::widget::{
    Column, button, column, container, horizontal_rule, progress_bar, row, rule, scrollable, stack,
    text, text_input,
};
use iced::{
    Alignment, Border, Color, Element, Fill, Font, Length, Rectangle, Shadow, Shrink, Size, Task,
    Vector, window,
};

use crate::appearance::Presentation;
use crate::companion::controller::Face;
use crate::launch::vela::{Blocker, Launch, Mode, Npu};
use crate::loading::{LoadingScene, Screen};
use crate::localization::{tr, tr_format};
use crate::skin::{self, SERIF};

use super::lower::{Context, Press, Shortcut, SignIn, Status};
use super::{
    Action, AppUpdate, CheckState, Checks, Edit, Field, Launcher, Message, Overlay, Page,
    ProtonPicker, Step,
};

const UPDATE_CHECK_WARNING: &str = "The installed version may be too old to connect.";
const PROTON_VERSION: &str = "Proton version";
const PANEL_SCROLL: &str = "launcher-panel";
const FOCUSED_CONTROL: &str = "launcher-focused-control";

#[derive(Clone, Copy)]
struct Layout {
    scale: f32,
    margin: [f32; 2],
    available_width: f32,
}

impl Layout {
    fn new(size: Size) -> Self {
        let scale = (size.width / 640.0)
            .min(size.height / 415.0)
            .clamp(0.85, 1.4);
        let horizontal = (size.width * 0.05).clamp(14.0, 94.0);
        let vertical = (size.height * 0.052).clamp(12.0, 72.0);
        Self {
            scale,
            margin: [vertical, horizontal],
            available_width: size.width - horizontal * 2.0,
        }
    }

    fn px(self, base: u16) -> u16 {
        (f32::from(base) * self.scale).round() as u16
    }

    fn width(self, base: u16) -> f32 {
        f32::from(self.px(base)).min(self.available_width).max(1.0)
    }
}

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
    let layout = Layout::new(size);
    let screen = if launcher.split() || size.width / size.height > 1.4 {
        Screen::Top
    } else {
        Screen::Single
    };
    let backdrop = container(launcher.scene.view(screen, launcher.appearance.art_light))
        .style(|_| container::background(Color::BLACK));
    if matches!(launcher.page, Page::Ready | Page::Folder(_)) {
        return stack![backdrop, crossbar::render(launcher, layout)].into();
    }

    let content = match &launcher.overlay {
        Some(Overlay::Folder { path, error }) => folder_picker(launcher, path, *error, layout),
        Some(Overlay::Proton(picker)) => proton_options(launcher, picker, layout),
        _ => page(launcher, layout),
    };
    let panel = container(
        scrollable(content)
            .id(scrollable::Id::new(PANEL_SCROLL))
            .width(layout.width(560)),
    )
    .width(Fill)
    .align_bottom(Fill)
    .padding(layout.margin);
    stack![backdrop, crossbar::brand(size), panel].into()
}

pub(super) fn reveal_focus() -> Task<Message> {
    #[derive(Default)]
    struct Reveal {
        viewport: Option<(Rectangle, f32)>,
        focused: Option<Rectangle>,
    }

    impl Operation<Message> for Reveal {
        fn container(
            &mut self,
            id: Option<&Id>,
            bounds: Rectangle,
            children: &mut dyn FnMut(&mut dyn Operation<Message>),
        ) {
            if id == Some(&Id::new(FOCUSED_CONTROL)) {
                self.focused = Some(bounds);
            } else {
                children(self);
            }
        }

        fn scrollable(
            &mut self,
            _: &mut dyn operation::Scrollable,
            id: Option<&Id>,
            bounds: Rectangle,
            _: Rectangle,
            translation: Vector,
        ) {
            if id == Some(&Id::new(PANEL_SCROLL)) {
                self.viewport = Some((bounds, translation.y));
            }
        }

        fn finish(&self) -> operation::Outcome<Message> {
            let (Some((viewport, offset)), Some(focused)) = (self.viewport, self.focused) else {
                return operation::Outcome::None;
            };
            let top = focused.y - viewport.y;
            let bottom = top + focused.height - viewport.height;
            if top >= offset && bottom <= offset {
                return operation::Outcome::None;
            }
            let y = if top < offset { top } else { bottom };
            operation::Outcome::Chain(Box::new(operation::scrollable::scroll_to(
                Id::new(PANEL_SCROLL),
                scrollable::AbsoluteOffset { x: 0.0, y },
            )))
        }
    }

    operate(Reveal::default())
}

pub(super) fn lower<'a>(
    scene: &'a LoadingScene,
    appearance: &Presentation,
    size: Size,
    model: &Checks,
    status: Status,
) -> Element<'a, Message> {
    let layout = Layout::new(size);
    let content = framed(
        column![
            title_text("World of Warcraft: Forever", layout.px(27)),
            checks(model, status, &appearance.theme, layout, true)
        ]
        .spacing(layout.px(7)),
        layout,
    );
    stack![
        scene.view(Screen::Bottom, appearance.art_light),
        container(scrollable(content).width(layout.width(480)))
            .padding(layout.margin)
            .center(Fill),
    ]
    .into()
}

pub(super) fn back_shortcut(
    page: &Page,
    overlay: bool,
    actions: &[Action],
) -> Option<(Action, &'static str)> {
    actions
        .iter()
        .copied()
        .find_map(|action| back_label(page, overlay, action).map(|label| (action, label)))
}

fn back_label(page: &Page, overlay: bool, action: Action) -> Option<&'static str> {
    match action {
        Action::Back if overlay => Some("Cancel"),
        Action::Back => Some("Back"),
        Action::CancelSetup => Some("Cancel"),
        Action::SkipAppUpdate => match page {
            Page::AppUpdate {
                state: AppUpdate::Failed(_),
                ..
            } => Some("Continue"),
            _ => Some("Skip for this launch"),
        },
        _ => None,
    }
}

fn page(launcher: &Launcher, layout: Layout) -> Element<'_, Message> {
    let (title, content) = match &launcher.page {
        Page::AppUpdate { state, .. } => match state {
            AppUpdate::Checking(_) => (
                "Checking for a Respec update",
                status_line(&launcher.checks, true, layout).push(buttons(
                    launcher,
                    &[Action::SkipAppUpdate],
                    layout,
                )),
            ),
            AppUpdate::Available(update) => (
                "Respec update available",
                column![
                    styled_body_text(
                        tr_format(
                            "Respec: Forever {version} is ready to install. You have {current}. Respec restarts after it verifies the download.",
                            &[
                                ("version", update.version()),
                                ("current", update.current_version())
                            ],
                        ),
                        layout,
                    ),
                    buttons(
                        launcher,
                        &[Action::UpdateApp, Action::SkipAppUpdate],
                        layout
                    ),
                ],
            ),
            AppUpdate::Installing(_) => (
                "Updating Respec: Forever",
                column![body_text(
                    "Downloading, verifying, and restarting Respec…",
                    layout
                )],
            ),
            AppUpdate::Failed(error) => (
                "Respec update failed",
                column![
                    body_text(error, layout),
                    control(launcher, Action::SkipAppUpdate, Shrink, true, layout),
                ],
            ),
        },
        Page::Folder(_) | Page::Ready => unreachable!("rendered by the crossbar"),
        Page::Working => {
            let title = launcher
                .active
                .as_ref()
                .map_or("Checking WoW Forever", |active| {
                    active.request.operation.title()
                });
            let mut content = status_line(&launcher.checks, true, layout);
            if !launcher.cancelled() {
                content =
                    content.push(control(launcher, Action::CancelSetup, Shrink, true, layout));
            }
            (title, content)
        }
        Page::Opening { show_startup_hint } => {
            let mut content = status_line(
                &launcher.checks,
                launcher.checks.status != "Opening the game…",
                layout,
            );
            if *show_startup_hint {
                content = content.push(body_text(
                    "The first launch can take several minutes while World of Warcraft downloads game data.",
                    layout,
                ).style(skin::muted_text));
            }
            ("Opening the game", content)
        }
        Page::Failed(error) => (
            "WoW Forever couldn’t start",
            column![
                body_text(error, layout),
                buttons(launcher, &[Action::Retry, Action::Choose], layout),
            ],
        ),
        Page::RuntimeFailed(error) => (
            "ARM64 Proton is unavailable",
            column![
                body_text(error, layout),
                buttons(
                    launcher,
                    &[Action::Retry, Action::ProtonVersion, Action::Choose],
                    layout
                ),
            ],
        ),
        Page::UpdateRequired(error) => (
            "The game needs an update",
            column![
                body_text(error, layout),
                buttons(launcher, &[Action::Update, Action::Choose], layout),
            ],
        ),
        Page::UpdateCheckFailed => (
            "Update check failed",
            column![
                body_text(UPDATE_CHECK_WARNING, layout),
                buttons(launcher, &[Action::Retry, Action::PlayAnyway], layout),
            ],
        ),
    };
    panel(launcher, title, content, layout)
}

fn proton_options<'a>(
    launcher: &Launcher,
    picker: &'a ProtonPicker,
    layout: Layout,
) -> Element<'a, Message> {
    let mut content = column![];
    let effective = picker
        .installed
        .as_ref()
        .map_err(String::clone)
        .and_then(|installed| installed.effective_directory(picker.saved.as_deref()));
    content = match effective {
        Ok(directory) => content.push(
            styled_body_text(
                tr_format(
                    "The next launch uses {version}.",
                    &[("version", &proton_name(directory))],
                ),
                layout,
            )
            .style(skin::muted_text),
        ),
        Err(error) => content.push(styled_body_text(error, layout).style(skin::accent_text)),
    };
    if picker
        .installed
        .as_ref()
        .is_ok_and(|installed| installed.has_override())
    {
        content = content.push(
            body_text("DSF_PROTON takes precedence over this setting.", layout)
                .style(skin::muted_text),
        );
    }

    let mut choices = column![control(
        launcher,
        Action::ProtonChoice(None),
        Fill,
        true,
        layout
    )]
    .spacing(layout.px(5));
    for (index, directory) in picker.directories().iter().enumerate() {
        choices = choices.push(control_with_label(
            launcher,
            Action::ProtonChoice(Some(index)),
            proton_name(directory),
            Fill,
            true,
            layout,
        ));
    }
    content = content.push(choices);
    if let Some(error) = &picker.error {
        content = content.push(body_text(error, layout).style(skin::accent_text));
    }
    panel(
        launcher,
        PROTON_VERSION,
        content.push(control(launcher, Action::Back, Shrink, true, layout)),
        layout,
    )
}

fn proton_name(directory: &Path) -> Cow<'_, str> {
    directory
        .file_name()
        .unwrap_or(directory.as_os_str())
        .to_string_lossy()
}

fn graphics_divider<'a>() -> rule::Rule<'a, iced::Theme> {
    horizontal_rule(1).style(|theme| rule::Style {
        color: skin::colors(theme).edge_dim,
        ..rule::default(theme)
    })
}

fn vela_detail(launcher: &Launcher, layout: Layout) -> Column<'_, Message> {
    let mode = launcher.launch_preferences.unwrap_or_default().vela;
    let mut content = Column::new();
    if let Some(vela) = &launcher.vela {
        let installed = match (vela.version.as_deref(), vela.npu) {
            (_, Npu::LayerMissing) => tr("Vela Vulkan layer unavailable").to_owned(),
            (Some(version), _) => tr_format(
                "Vela {version} installed · Top screen only",
                &[("version", &version)],
            ),
            (None, _) => tr("Vela installed · Top screen only").to_owned(),
        };
        content = content.push(
            text(installed)
                .font(skin::body_font())
                .size(layout.px(16))
                .style(skin::muted_text),
        );
    } else {
        content =
            content.push(body_text("Checking Vela availability…", layout).style(skin::muted_text));
    }
    content = content
        .push(
            body_text(
                "Experimental. Enhance smooths edges without the NPU. It can reduce FPS.",
                layout,
            )
            .style(skin::muted_text),
        )
        .push(graphics_divider());
    if let Some(vela) = &launcher.vela {
        let reason = match vela.npu {
            Npu::LayerMissing => "Install the Vela plugin to use Enhance or CuNNy.",
            Npu::UnsupportedChip => {
                "Vela does not support this chip for NPU processing. CuNNy and frame generation are unavailable."
            }
            Npu::ServiceFailed => {
                "The NPU service failed to start. Check the service in Vela. CuNNy and frame generation are unavailable."
            }
            Npu::CuNNyUnavailable => {
                "The CuNNy model is unavailable. Check the NPU service in Vela."
            }
            Npu::Ready => {
                "CuNNy uses the NPU. It can change how WoW renders. Frame generation is controlled in Vela."
            }
        };
        let heading = if vela.npu == Npu::Ready {
            "NPU ready"
        } else {
            "NPU unavailable"
        };
        content = content
            .push(skin::heading(tr(heading), layout.px(21)))
            .push(body_text(reason, layout).style(skin::muted_text))
            .push(graphics_divider());
        if matches!(
            vela.next_launch(Mode::Enhance),
            Launch::Unavailable(Blocker::LoaderOverride)
        ) {
            content = content.push(
                body_text(
                    "Custom Vulkan paths prevent Respec from adding the Vela layer.",
                    layout,
                )
                .style(skin::muted_text),
            );
        }
    }
    let next = match launcher.vela.as_ref().map(|vela| vela.next_launch(mode)) {
        Some(Launch::Off) => "Vela off",
        Some(Launch::Request(Mode::Enhance, _)) => "Try Enhance · Experimental",
        Some(Launch::Request(Mode::Cunny, _)) => "Try CuNNy · Experimental",
        Some(Launch::Request(Mode::Off, _)) => unreachable!(),
        Some(Launch::Unavailable(Blocker::External)) => "Use external Vela settings",
        Some(Launch::Unavailable(Blocker::LoaderOverride)) => "Keep custom Vulkan layer paths",
        Some(Launch::Unavailable(Blocker::LayerMissing | Blocker::NpuUnavailable)) => {
            "Vela off · Saved mode unavailable"
        }
        None => "Checking availability…",
    };
    content = content.push(
        row![
            body_text("Next launch", layout).width(layout.px(150)),
            body_text(next, layout).style(skin::accent_text),
        ]
        .align_y(Alignment::Center)
        .spacing(layout.px(6)),
    );
    if let Some(device) = launcher.vela.as_ref().and_then(|v| v.device.as_deref()) {
        content = content.push(body_text(device, layout).style(skin::muted_text));
    }
    content.spacing(layout.px(6))
}

fn buttons(launcher: &Launcher, actions: &[Action], layout: Layout) -> Element<'static, Message> {
    row(actions
        .iter()
        .map(|&action| control(launcher, action, Shrink, true, layout)))
    .spacing(layout.px(7))
    .wrap()
    .into()
}

fn folder_picker<'a>(
    launcher: &Launcher,
    path: &'a str,
    error: Option<&'static str>,
    layout: Layout,
) -> Element<'a, Message> {
    let browsing = launcher.folder_dialog.is_some();
    let mut content = column![
        body_text(
            "Enter the folder path or open the desktop file picker.",
            layout
        )
        .style(skin::muted_text),
        field(
            launcher,
            Field::Folder,
            "/path/to/WoW Forever",
            path,
            Action::UseFolder,
            true,
            layout,
        ),
    ];
    if let Some(error) = error {
        content = content.push(body_text(error, layout).style(skin::accent_text));
    }
    content = content.push(
        row![
            control(launcher, Action::UseFolder, Shrink, true, layout),
            control(launcher, Action::Browse, Shrink, !browsing, layout),
            control(launcher, Action::Back, Shrink, true, layout),
        ]
        .spacing(layout.px(7))
        .wrap(),
    );
    panel(launcher, "Select WoW Forever folder", content, layout)
}

fn login_form<'a>(
    launcher: &Launcher,
    form: &'a super::LoginForm,
    layout: Layout,
) -> Element<'a, Message> {
    let enabled = !form.busy;
    let mut buttons = row![
        control(launcher, Action::SaveLogin, Shrink, enabled, layout),
        control(launcher, Action::UseOnce, Shrink, enabled, layout),
        control(launcher, Action::ManualLogin, Shrink, enabled, layout),
    ];
    if launcher.can_forget_login() {
        buttons = buttons.push(control(
            launcher,
            Action::ForgetLogin,
            Shrink,
            enabled,
            layout,
        ));
    }
    buttons = buttons.push(control(launcher, Action::Back, Shrink, enabled, layout));
    let notice = form.notice.as_deref().unwrap_or(
        "Save your login in system password storage for this client, or use it once. Respec writes a temporary login.txt beside the client when you play.",
    );
    let content = column![
        body_text(notice, layout).style(move |theme| {
            if form.notice.is_some() {
                skin::accent_text(theme)
            } else {
                skin::muted_text(theme)
            }
        }),
        field(
            launcher,
            Field::Email,
            "Battle.net email",
            &form.email,
            Action::Edit(Field::Password),
            enabled,
            layout,
        ),
        field(
            launcher,
            Field::Password,
            "Password",
            &form.password,
            Action::UseOnce,
            enabled,
            layout,
        ),
        buttons.spacing(layout.px(7)).wrap(),
    ];
    panel(launcher, "Configure Login", content, layout)
}

fn field<'a>(
    launcher: &Launcher,
    field: Field,
    placeholder: &'static str,
    value: &'a str,
    submit: Action,
    enabled: bool,
    layout: Layout,
) -> Element<'a, Message> {
    let input = text_input(tr(placeholder), value)
        .id(field.id())
        .secure(field == Field::Password)
        .font(skin::body_font())
        .size(layout.px(17))
        .padding([layout.px(9), layout.px(11)])
        .style(|theme, status| {
            let colors = skin::colors(theme);
            let focused = status == text_input::Status::Focused;
            text_input::Style {
                background: colors.field.into(),
                border: Border {
                    color: if focused {
                        colors.focus
                    } else {
                        colors.edge_dim
                    },
                    width: if focused { 2.0 } else { 1.0 },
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
    let input = if enabled {
        input
            .on_input(move |value| Message::Edit(Edit { field, value }))
            .on_submit(Message::Action(submit))
    } else {
        input
    };
    focus_bounds(
        input,
        Fill,
        enabled && launcher.focused_action() == Some(Action::Edit(field)),
    )
}

fn control<'a>(
    launcher: &Launcher,
    action: Action,
    width: Length,
    enabled: bool,
    layout: Layout,
) -> Element<'a, Message> {
    let label = match action {
        Action::Choose => "Choose folder",
        Action::ManualLogin => "Use game sign-in",
        Action::Update => "Update",
        Action::UpdateApp => "Update and restart",
        Action::SkipAppUpdate | Action::CancelSetup | Action::Back => {
            back_label(&launcher.page, launcher.overlay.is_some(), action).unwrap()
        }
        Action::Retry => "Try again",
        Action::PlayAnyway => "Play anyway",
        Action::ProtonVersion => PROTON_VERSION,
        Action::ProtonChoice(None) => "Automatic (Armada default)",
        Action::Browse if !enabled => "Waiting for picker…",
        Action::Browse => "Browse…",
        Action::UseFolder => "Use folder",
        Action::UseOnce => "Use once",
        Action::SaveLogin => "Save login",
        Action::ForgetLogin => "Forget saved login",
        _ => unreachable!("custom launcher control"),
    };
    control_with_label(launcher, action, tr(label), width, enabled, layout)
}

fn control_with_label<'a>(
    launcher: &Launcher,
    action: Action,
    label: impl text::IntoFragment<'a>,
    width: Length,
    enabled: bool,
    layout: Layout,
) -> Element<'a, Message> {
    let focused = enabled && launcher.focused_action() == Some(action);
    let kind = match action {
        Action::ProtonChoice(index) if matches!(&launcher.overlay, Some(Overlay::Proton(picker)) if picker.selected(index)) => {
            skin::Button::Selected
        }
        Action::Update
        | Action::UpdateApp
        | Action::Retry
        | Action::UseFolder
        | Action::SaveLogin => skin::Button::Red,
        _ => skin::Button::Bronze,
    };
    let (size, height, horizontal_padding) = match action {
        Action::ProtonChoice(_) => (15, 33, 8),
        Action::SaveLogin
        | Action::UseOnce
        | Action::ManualLogin
        | Action::ForgetLogin
        | Action::Back => (16, 42, 10),
        _ => (17, 42, 12),
    };
    let style = move |theme: &iced::Theme, status| {
        let mut style = skin::button_style(theme, kind, status);
        if focused {
            let color = skin::colors(theme).focus;
            style.border.color = color;
            style.border.width = 2.0;
            style.shadow = Shadow {
                color: Color { a: 0.7, ..color },
                blur_radius: 8.0,
                ..Shadow::default()
            };
        } else if kind == skin::Button::Bronze && status == button::Status::Active {
            style.border.color = skin::colors(theme).edge_dim;
        }
        style
    };

    let padding = [layout.px(4), layout.px(horizontal_padding)];
    let button = {
        let caption = text(label)
            .font(skin::BOOK)
            .shaping(text::Shaping::Advanced)
            .size(layout.px(size))
            .width(if width == Shrink { Shrink } else { Fill })
            .height(Fill)
            .center();
        if kind == skin::Button::Red {
            launcher.button_art.button(caption, padding, style)
        } else {
            button(caption).padding(padding).style(style)
        }
    };
    let button = button
        .width(width)
        .height(layout.px(height))
        .on_press_maybe(enabled.then_some(Message::Action(action)));
    focus_bounds(button, width, focused)
}

fn focus_bounds<'a>(
    content: impl Into<Element<'a, Message>>,
    width: Length,
    focused: bool,
) -> Element<'a, Message> {
    let bounds = container(content).width(width);
    if focused {
        bounds.id(container::Id::new(FOCUSED_CONTROL)).into()
    } else {
        bounds.into()
    }
}

fn panel<'a>(
    launcher: &Launcher,
    title: &'a str,
    content: Column<'a, Message>,
    layout: Layout,
) -> Element<'a, Message> {
    let heading = crossbar::book(title, 33. * layout.scale, crossbar::GOLD);
    let mut body =
        column![heading, content.width(Fill).spacing(layout.px(10)),].spacing(layout.px(9));
    let actions = launcher.actions();
    if !actions.is_empty() {
        body = body.push(controller_legend(launcher, &actions, layout));
    }
    crossbar::dialog_frame(body, layout.scale, [16. * layout.scale, 20. * layout.scale])
}

fn controller_legend(
    launcher: &Launcher,
    actions: &[Action],
    layout: Layout,
) -> Element<'static, Message> {
    let hint = |face, label| {
        row![
            crossbar::cap(launcher, Some(face), layout.scale * 0.68),
            body_text(label, layout).size(layout.px(14)).width(Shrink)
        ]
        .align_y(Alignment::Center)
        .spacing(layout.px(6))
    };
    let mut legend = row![].spacing(layout.px(15)).align_y(Alignment::Center);
    if actions.len() > 1 {
        legend = legend.push(
            row![
                motifs::Icon::Plus.draw(22. * layout.scale, crossbar::GOLD),
                body_text("Navigate", layout)
                    .size(layout.px(14))
                    .width(Shrink)
            ]
            .align_y(Alignment::Center)
            .spacing(layout.px(6)),
        );
    }
    legend = legend.push(hint(Face::A, "Select"));
    if let Some((_, label)) = back_shortcut(&launcher.page, launcher.overlay.is_some(), actions) {
        legend = legend.push(hint(Face::B, label));
    }
    legend.wrap().into()
}

fn framed<'a>(content: Column<'a, Message>, layout: Layout) -> Element<'a, Message> {
    container(content.width(Fill))
        .padding([layout.px(14), layout.px(18)])
        .width(Fill)
        .style(|theme| {
            let colors = skin::colors(theme);
            let mut style = skin::panel(theme);
            if skin::is_classic(theme) {
                style.background = Some(
                    iced::gradient::Linear::new(iced::Radians(std::f32::consts::PI))
                        .add_stop(0.0, Color::from_rgba8(36, 28, 18, 0.97))
                        .add_stop(0.4, Color::from_rgba8(24, 18, 13, 0.97))
                        .add_stop(1.0, Color::from_rgba8(12, 10, 9, 0.98))
                        .into(),
                );
            }
            style.border.color = colors.edge;
            style.border.radius = 6.0.into();
            style.shadow = Shadow {
                color: Color::from_rgba8(0, 0, 0, 0.8),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 16.0,
            };
            style
        })
        .into()
}

fn title_text(title: &str, size: u16) -> iced::widget::Text<'_> {
    skin::heading(tr(title), size)
        .font(Font {
            weight: iced::font::Weight::Bold,
            ..skin::title_font()
        })
        .width(Fill)
}

fn body_text(value: &str, layout: Layout) -> iced::widget::Text<'_> {
    styled_body_text(tr(value), layout)
}

fn styled_body_text<'a>(
    value: impl text::IntoFragment<'a>,
    layout: Layout,
) -> iced::widget::Text<'a> {
    text(value)
        .font(skin::body_font())
        .size(layout.px(16))
        .width(Fill)
        .shaping(text::Shaping::Advanced)
}

fn status_line(model: &Checks, show_message: bool, layout: Layout) -> Column<'_, Message> {
    let mut content = column![].spacing(layout.px(7));
    if show_message && !model.status.is_empty() {
        content = content.push(body_text(&model.status, layout).style(skin::muted_text));
    }
    if let Some(fraction) = model.progress {
        content = content.push(progress(fraction, layout));
    }
    content
}

fn progress(fraction: f32, layout: Layout) -> Element<'static, Message> {
    progress_bar(0.0..=1.0, fraction)
        .height(layout.px(6))
        .style(|theme| {
            let colors = skin::colors(theme);
            progress_bar::Style {
                background: colors.raised.into(),
                bar: colors.accent.into(),
                border: Border {
                    color: colors.edge_dim,
                    width: 1.0,
                    radius: 2.0.into(),
                },
            }
        })
        .into()
}

fn checks(
    model: &Checks,
    status: Status,
    theme: &iced::Theme,
    layout: Layout,
    enhancements: bool,
) -> Column<'static, Message> {
    let colors = skin::colors(theme);
    let mut rows = Column::new().spacing(layout.px(7));
    if status.context != Context::Opening {
        for (step, title) in [
            (Step::Folder, "Game folder"),
            (Step::Build, "Client build"),
            (Step::Art, "Game art"),
            (Step::Runtime, "ARM64 Proton"),
            (Step::Addons, "Add-ons"),
            (Step::Game, "Start World of Warcraft"),
        ] {
            let (mark, color, label) = if step == Step::Addons && !enhancements {
                ("◆", colors.muted, "Respec add-ons are off.")
            } else if step < model.step {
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
                    CheckState::Failed if status.context == Context::UpdateCheckFailed => (
                        "!",
                        Color::from_rgb8(255, 99, 68),
                        "Client build (update check failed)",
                    ),
                    CheckState::Failed => ("!", Color::from_rgb8(255, 99, 68), title),
                }
            } else {
                ("◆", colors.muted, title)
            };
            rows = rows.push(check_row(mark, color, label, layout));
            if step == model.step
                && let Some(fraction) = model.progress
            {
                rows = rows.push(progress(fraction, layout));
            }
        }
        if let Some(sign_in) = status.sign_in {
            let title = match sign_in {
                SignIn::InGame => "Battle.net login (in game)",
                SignIn::Saved => "Battle.net login (saved)",
                SignIn::Once => "Battle.net login (use once)",
            };
            rows = rows.push(check_row("✓", colors.accent, title, layout));
        }
    }
    let summary = match status.context {
        Context::FolderEntry => "Choose the game folder on the upper screen.",
        Context::BattleNet { busy: false } => "Enter your Battle.net login on the upper screen.",
        Context::BattleNet { busy: true } => "Opening Respec’s password storage…",
        Context::Failed => "See the upper screen for error details.",
        Context::UpdateCheckFailed => UPDATE_CHECK_WARNING,
        Context::UpdateRequired => "Update WoW Forever on the upper screen.",
        _ => &model.status,
    };
    if !summary.is_empty() {
        rows = rows.push(
            text(tr(summary).to_owned())
                .font(skin::body_font())
                .shaping(text::Shaping::Advanced)
                .size(layout.px(17))
                .width(Fill)
                .style(skin::accent_text),
        );
    }
    let shortcuts = status.context.shortcuts();
    if !shortcuts.is_empty() {
        rows = rows.push(
            row(shortcuts.iter().copied().map(|shortcut| {
                let (label, kind) = match shortcut {
                    Shortcut::Play => ("Play", skin::Button::Red),
                    Shortcut::PlayAnyway => ("Play anyway", skin::Button::Bronze),
                    Shortcut::BattleNet => ("Battle.net login", skin::Button::Bronze),
                    Shortcut::ChooseFolder => ("Choose folder", skin::Button::Bronze),
                    Shortcut::Retry => ("Try again", skin::Button::Red),
                };
                button(
                    text(tr(label))
                        .font(SERIF)
                        .shaping(text::Shaping::Advanced)
                        .size(layout.px(17))
                        .width(Fill)
                        .height(Fill)
                        .center(),
                )
                .style(move |theme, state| skin::button_style(theme, kind, state))
                .padding([layout.px(4), layout.px(10)])
                .width(Fill)
                .height(layout.px(44))
                .on_press(Message::Shortcut(Press {
                    epoch: status.epoch,
                    shortcut,
                }))
                .into()
            }))
            .width(Fill)
            .spacing(layout.px(8)),
        );
    }
    rows
}

fn check_row(
    mark: &'static str,
    color: Color,
    title: &'static str,
    layout: Layout,
) -> Element<'static, Message> {
    row![
        text(mark)
            .shaping(text::Shaping::Advanced)
            .size(layout.px(15))
            .width(layout.px(19))
            .center()
            .color(color),
        body_text(title, layout).style(if mark == "✓" {
            text::default
        } else {
            skin::muted_text
        }),
    ]
    .align_y(Alignment::Center)
    .spacing(layout.px(6))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::{Operation, Request};

    #[test]
    fn back_only_offers_the_available_exit_action() {
        assert_eq!(
            back_shortcut(&Page::Ready, false, &[Action::Play, Action::ConfigureLogin]),
            None
        );
        assert_eq!(back_shortcut(&Page::Ready, true, &[]), None);
        assert_eq!(
            back_shortcut(&Page::Ready, true, &[Action::UseOnce, Action::Back]),
            Some((Action::Back, "Cancel"))
        );
        assert_eq!(
            back_shortcut(&Page::Working, false, &[Action::CancelSetup]),
            Some((Action::CancelSetup, "Cancel"))
        );

        let (tx, rx) = std::sync::mpsc::channel();
        let checking = Page::AppUpdate {
            request: Request::new("game".into(), Operation::Check),
            state: AppUpdate::Checking(rx),
        };
        assert_eq!(
            back_shortcut(&checking, false, &[Action::SkipAppUpdate]),
            Some((Action::SkipAppUpdate, "Skip for this launch"))
        );
        drop(tx);
        let failed = Page::AppUpdate {
            request: Request::new("game".into(), Operation::Check),
            state: AppUpdate::Failed("Update failed".into()),
        };
        assert_eq!(
            back_shortcut(&failed, false, &[Action::SkipAppUpdate]),
            Some((Action::SkipAppUpdate, "Continue"))
        );
    }
}

mod crossbar;
mod menu;
pub(super) mod settings;

use std::sync::LazyLock;
use std::time::Instant;

use iced::advanced::widget::{Id, Operation, operate, operation};
use iced::widget::{
    Column, Space, button, column, container, image, progress_bar, row, scrollable, stack, text,
    text_input,
};
use iced::{
    Alignment, Border, Color, Element, Fill, Font, Length, Rectangle, Shrink, Size, Task, Vector,
    window,
};

use crate::companion::controller::Face;
use crate::launch::EnhancementSlot;
use crate::loading::Screen;
use crate::localization::{tr, tr_format};
use crate::skin::{self, SERIF};

use super::SignIn;
use super::addons::{self, Command, Manager, Phase};
use super::{
    Action, AppUpdate, Category, Checks, Edit, Field, Launcher, Message, Overlay, Page, Region,
    SettingsPage, Shortcut,
};

const UPDATE_CHECK_WARNING: &str = "The installed version may be too old to connect.";
const PROTON_VERSION: &str = "Proton version";
const PANEL_SCROLL: &str = "launcher-panel";
const FOCUSED_CONTROL: &str = "launcher-focused-control";

#[derive(Clone, Copy)]
struct Layout {
    scale: f32,
    available_width: f32,
}

impl Layout {
    fn new(size: Size) -> Self {
        let scale = (size.width / 640.0)
            .min(size.height / 415.0)
            .clamp(0.85, 1.4);
        let horizontal = (size.width * 0.05).clamp(14.0, 94.0);
        Self {
            scale,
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
    if launcher.logo_window == Some(id) {
        return skin::idle_logo();
    }

    crossbar::render(launcher)
}

pub(super) fn reveal_focus() -> Task<Message> {
    #[derive(Default)]
    struct Reveal {
        viewport: Option<(Rectangle, f32)>,
        focused: Option<Rectangle>,
        lead: Option<f32>,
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
            } else if id == Some(&Id::new(menu::LEAD)) {
                self.lead = Some(bounds.height);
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
            let y = if let Some(lead) = self.lead {
                (top - lead).max(0.0)
            } else if top < offset {
                top
            } else if bottom > offset {
                bottom
            } else {
                return operation::Outcome::None;
            };
            operation::Outcome::Chain(Box::new(operation::scrollable::scroll_to(
                Id::new(PANEL_SCROLL),
                scrollable::AbsoluteOffset { x: 0.0, y },
            )))
        }
    }

    operate(Reveal::default())
}

pub(super) fn actions(launcher: &Launcher) -> Vec<Action> {
    let fields: &[_] = match &launcher.overlay {
        Some(Overlay::Folder { .. }) => &[Field::Folder],
        Some(Overlay::Login(form)) if form.password_form && !form.busy => {
            &[Field::Email, Field::Password]
        }
        _ => &[],
    };
    fields
        .iter()
        .copied()
        .map(Action::Edit)
        .chain(
            menu::entries(launcher)
                .into_iter()
                .filter(|entry| entry.enabled)
                .map(|entry| entry.action),
        )
        .collect()
}

fn page(launcher: &Launcher, layout: Layout) -> Element<'_, Message> {
    let (title, content) = match &launcher.page {
        Page::AppUpdate { state, .. } => match state {
            AppUpdate::Checking(_) => (
                "Checking for a Respec update",
                status_line(&launcher.checks, layout),
            ),
            AppUpdate::Available(update) => (
                "Respec update available",
                column![styled_body_text(
                    tr_format(
                        "Respec: Forever {version} is ready to install. You have {current}. Respec restarts after it verifies the download.",
                        &[
                            ("version", update.version()),
                            ("current", update.current_version())
                        ],
                    ),
                    layout,
                )],
            ),
            AppUpdate::Installing(_) => (
                "Updating Respec: Forever",
                column![body_text(
                    "Downloading, verifying, and restarting Respec…",
                    layout
                )],
            ),
            AppUpdate::Failed(error) => ("Respec update failed", column![body_text(error, layout)]),
        },
        Page::Folder(detail) if launcher.region.is_none() => (
            "Choose a game region",
            column![body_text(detail, layout), body_text("Game region", layout)],
        ),
        Page::Folder(detail) => {
            let detail = if detail.is_empty() {
                "Install it directly, or choose the folder with .build.info, Data, and the Windows ARM64 client."
            } else {
                detail
            };
            (
                "Where is WoW Forever?",
                column![
                    body_text(detail, layout).color(crossbar::IVORY.scale_alpha(0.84)),
                    body_text("Game region", layout),
                ],
            )
        }
        Page::Working => {
            let title = launcher
                .active
                .as_ref()
                .map_or("Checking WoW Forever", |active| {
                    active.request.operation.title()
                });
            let progress = launcher.checks.progress.filter(|_| !launcher.cancelled());
            (
                title,
                launch_status(&launcher.checks.status, progress, layout),
            )
        }
        Page::Opening { show_startup_hint } => {
            let status = match launcher.checks.status.as_str() {
                "" | "Opening the game…" if *show_startup_hint => {
                    "The first launch can take several minutes while World of Warcraft downloads game data."
                }
                "" | "Opening the game…" => "Waiting for WoW to finish loading",
                status => status,
            };
            (
                "Opening the game",
                launch_status(status, launcher.checks.progress, layout),
            )
        }
        Page::Ready | Page::Settings(_) => unreachable!("rendered by the category bar"),
        Page::Addons(manager) => {
            let (title, content) = addon_page(launcher, manager, layout);
            return detail(title, content, layout);
        }
        Page::Failed(error) => (
            "WoW Forever couldn’t start",
            column![body_text(error, layout)],
        ),
        Page::RuntimeFailed(error) => (
            "ARM64 Proton is unavailable",
            column![body_text(error, layout)],
        ),
        Page::UpdateRequired(error) => (
            "The game needs an update",
            column![body_text(error, layout)],
        ),
        Page::UpdateCheckFailed => (
            "Update check failed",
            column![body_text(UPDATE_CHECK_WARNING, layout)],
        ),
    };
    detail(title, content.push(menu::list(launcher, layout)), layout)
}

fn addon_page<'a>(
    launcher: &'a Launcher,
    manager: &'a Manager,
    layout: Layout,
) -> (&'static str, Column<'a, Message>) {
    let mut body = column![].push_maybe(
        manager
            .feedback
            .as_ref()
            .map(|feedback| body_text(feedback, layout).color(crossbar::GOLD)),
    );
    let muted =
        |value: String| styled_body_text(value, layout).color(crossbar::IVORY.scale_alpha(0.84));
    let title = match &manager.phase {
        Phase::Browse | Phase::Detail(_) => unreachable!("rendered by the category bar"),
        Phase::Picking => {
            body = body.push(body_text("Choose one or more add-on ZIPs.", layout));
            "Import add-ons"
        }
        Phase::Inspecting => {
            body = body.push(body_text("Reading add-on ZIPs…", layout));
            "Import add-ons"
        }
        Phase::Review(_) => {
            body = body.push(body_text(
                "WoW runs the code in add-ons. Install ZIPs from sources you trust.",
                layout,
            ));
            "Review add-ons"
        }
        Phase::ConfirmRemoval(item) => {
            body = body
                .push(styled_body_text(
                    tr_format(
                        "Move {name} to a backup in the game’s AddOns folder?",
                        &[("name", &manager.item_name(*item))],
                    ),
                    layout,
                ))
                .push(
                    body_text(
                        "Character and account SavedVariables stay in place.",
                        layout,
                    )
                    .color(crossbar::IVORY.scale_alpha(0.84)),
                );
            if manager.includes_audio_packs(*item) {
                body = body.push(
                    body_text(
                        "Respec-installed Spoken audio packs will also move to the backup.",
                        layout,
                    )
                    .color(crossbar::IVORY.scale_alpha(0.84)),
                );
            }
            "Remove add-on"
        }
        Phase::Working { label, .. } => {
            body = body.push(body_text(label, layout));
            "Add-ons"
        }
    };
    body = body.push(menu::list(launcher, layout));
    if let Phase::Review(review) = &manager.phase {
        for candidate in &review.candidates {
            let mut details = Vec::new();
            if !candidate.manifest.version.is_empty() {
                details.push(candidate.manifest.version.clone());
            }
            details.push(addons::size(candidate.size));
            if !candidate.manifest.compatible {
                details.push(tr("Check game compatibility").to_owned());
            }
            if let Some(reason) = candidate.blocked {
                details.push(tr(reason).to_owned());
            }
            body = body.push(
                column![
                    styled_body_text(
                        addons::display_name(&candidate.name, &candidate.manifest.title),
                        layout
                    )
                    .wrapping(text::Wrapping::WordOrGlyph),
                    muted(details.join("  ·  ")),
                ]
                .spacing(layout.px(3)),
            );
        }
        for error in &review.errors {
            body = body.push(body_text(error, layout).color(crossbar::GOLD));
        }
    }
    (title, body)
}

fn folder_picker<'a>(
    launcher: &'a Launcher,
    path: &'a str,
    error: Option<&'static str>,
    layout: Layout,
) -> Element<'a, Message> {
    let mut content = column![
        body_text(
            "Enter the folder path or open the desktop file picker.",
            layout
        )
        .color(crossbar::IVORY.scale_alpha(0.84)),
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
        content = content.push(body_text(error, layout).color(crossbar::GOLD));
    }
    detail(
        "Select WoW Forever folder",
        content.push(menu::list(launcher, layout)),
        layout,
    )
}

fn login_form<'a>(
    launcher: &'a Launcher,
    form: &'a super::LoginForm,
    layout: Layout,
) -> Element<'a, Message> {
    if !form.password_form {
        let mut content = Column::new();
        if actions(launcher).contains(&Action::BrowserLogin) {
            content = content.push(body_text(
                "Play opens Blizzard’s sign-in page in a private window. This option is experimental and requires WebKitGTK.",
                layout,
            ));
        }
        return detail(
            "Battle.net login",
            content.push(menu::list(launcher, layout)),
            layout,
        );
    }
    let enabled = !form.busy;
    let notice = form.notice.as_deref().unwrap_or(
        "Save your login in system password storage for this client, or use it once. Respec writes a temporary login.txt beside the client when you play.",
    );
    let content = column![
        body_text(notice, layout).color(if form.notice.is_some() {
            crossbar::GOLD
        } else {
            crossbar::IVORY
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
        menu::list(launcher, layout),
    ];
    detail("Email and password", content, layout)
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
        .style(|_, status| {
            let focused = status == text_input::Status::Focused;
            text_input::Style {
                background: Color::from_rgba8(5, 14, 32, 0.62).into(),
                border: Border {
                    color: if focused {
                        crossbar::GOLD
                    } else {
                        crossbar::IVORY.scale_alpha(0.25)
                    },
                    width: 1.0,
                    radius: 2.0.into(),
                },
                icon: crossbar::IVORY,
                placeholder: crossbar::IVORY.scale_alpha(0.7),
                value: if status == text_input::Status::Disabled {
                    crossbar::IVORY.scale_alpha(0.48)
                } else {
                    crossbar::IVORY
                },
                selection: Color::from_rgb8(58, 94, 142),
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

fn detail<'a>(
    title: &'a str,
    content: Column<'a, Message>,
    layout: Layout,
) -> Element<'a, Message> {
    let heading = title_text(title, layout.px(26)).color(crossbar::GOLD);
    container(column![heading, content.width(Fill).spacing(layout.px(7))].spacing(layout.px(8)))
        .padding(iced::Padding::ZERO.right(layout.px(10)))
        .width(Fill)
        .into()
}

fn controller_legend(
    launcher: &Launcher,
    actions: &[Action],
    shortcut: Option<(Shortcut, &'static str)>,
    layout: Layout,
) -> Element<'static, Message> {
    let hint = |symbol, ink, label| {
        let glyph = container(
            text(symbol)
                .size(layout.px(13))
                .shaping(text::Shaping::Advanced)
                .color(ink),
        )
        .center(layout.px(19))
        .style(|theme| {
            let colors = skin::colors(theme);
            container::Style::default()
                .background(colors.raised)
                .border(Border {
                    color: colors.edge,
                    width: 1.0,
                    radius: 99.0.into(),
                })
        });
        container(
            row![
                glyph,
                body_text(label, layout)
                    .size(layout.px(13))
                    .width(Shrink)
                    .color(crossbar::IVORY.scale_alpha(0.84))
            ]
            .align_y(Alignment::Center)
            .spacing(layout.px(5)),
        )
        .padding([layout.px(5), 0])
    };
    let mut legend = row![].spacing(layout.px(12)).align_y(Alignment::Center);
    let root = launcher.category().is_some();
    if root {
        legend = legend.push(hint("↔", skin::TEXT, "Categories"));
    }
    if actions.len() > 1 {
        legend = legend.push(hint("↕", skin::TEXT, "Navigate"));
    }
    if !actions.is_empty() {
        let select = launcher.pad_display.command_badge(Face::A);
        legend = legend.push(hint(select.symbol, select.ink, "Select"));
    }
    if let Some((shortcut, label)) = shortcut {
        let back = launcher.pad_display.command_badge(Face::B);
        legend = legend.push(
            button(hint(back.symbol, back.ink, label))
                .style(crossbar::hover)
                .padding([0, layout.px(6)])
                .on_press(Message::Shortcut(launcher.page_epoch, shortcut)),
        );
    }
    legend.wrap().into()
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

fn launch_status(status: &str, fraction: Option<f32>, layout: Layout) -> Column<'_, Message> {
    let gold = crossbar::GOLD;
    let track = gold.scale_alpha(0.24);
    let height = layout.px(4);
    let border = Border::default().rounded(2);
    let indicator = if let Some(fraction) = fraction {
        row![
            progress_bar(0.0..=1.0, fraction)
                .height(height)
                .style(move |_| progress_bar::Style {
                    background: track.into(),
                    bar: gold.into(),
                    border,
                }),
            styled_body_text(format!("{:.0}%", fraction * 100.0), layout)
                .size(layout.px(14))
                .width(Shrink)
                .color(crossbar::IVORY),
        ]
        .spacing(layout.px(9))
        .align_y(Alignment::Center)
    } else {
        static START: LazyLock<Instant> = LazyLock::new(Instant::now);
        let phase = START.elapsed().as_secs_f32() * std::f32::consts::TAU / 2.8;
        let center = 0.5 - 0.39 * phase.cos();
        let glint = iced::gradient::Linear::new(iced::Radians(std::f32::consts::FRAC_PI_2))
            .add_stop(0.0, track)
            .add_stop(center - 0.10, track)
            .add_stop(center, gold)
            .add_stop(center + 0.10, track)
            .add_stop(1.0, track);
        row![
            container(Space::new(Fill, height))
                .style(move |_| { container::Style::default().background(glint).border(border) })
        ]
    };
    column![]
        .push_maybe((!status.is_empty()).then(|| body_text(status, layout).color(crossbar::IVORY)))
        .push(indicator.width(layout.width(275)))
}

fn status_line(model: &Checks, layout: Layout) -> Column<'_, Message> {
    let mut content = column![].spacing(layout.px(7));
    if !model.status.is_empty() {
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

use std::borrow::Cow;

use iced::widget::{Column, Space, button, canvas, column, container, scrollable, text};
use iced::{Alignment, Color, Element, Fill, Font, Rectangle};

use super::crossbar::{GOLD, IVORY};
use super::{
    Action, AppUpdate, Launcher, Layout, Message, Overlay, PANEL_SCROLL, PROTON_VERSION, Page,
    Region, focus_bounds, settings, styled_body_text,
};
use crate::companion::paint;
use crate::localization::tr;
use crate::skin::{self, SERIF};

pub(super) const LEAD: &str = "command-lead";
pub(super) const POINTER_COLUMN: u16 = 66;

const ROW_HEIGHT: u16 = 43;
const FOCUS_HEIGHT: u16 = 60;

pub(super) struct Entry<'a> {
    pub(super) label: Cow<'a, str>,
    pub(super) action: Action,
    pub(super) value: Value<'a>,
    pub(super) enabled: bool,
}

pub(super) enum Value<'a> {
    None,
    Current,
    Text(Cow<'a, str>),
}

impl<'a> Entry<'a> {
    pub(super) fn new(label: &'static str, action: Action) -> Self {
        Self {
            label: tr(label).into(),
            action,
            value: Value::None,
            enabled: true,
        }
    }

    fn with_value(mut self, value: impl Into<Cow<'a, str>>) -> Self {
        self.value = Value::Text(value.into());
        self
    }

    pub(super) fn current(mut self, current: bool) -> Self {
        if current {
            self.value = Value::Current;
        }
        self
    }
}

fn row<'a>(entry: Entry<'a>, focus: Option<Action>, layout: Layout) -> Element<'a, Message> {
    let focused = entry.enabled && focus == Some(entry.action);
    let pointer: Element<_> = if focused {
        canvas(Pointer)
            .width(layout.px(20))
            .height(layout.px(25))
            .into()
    } else {
        Space::with_width(0).into()
    };
    let size = match (focused, entry.action) {
        (true, Action::ProtonChoice(Some(_))) => 21,
        (false, Action::ProtonChoice(Some(_))) => 17,
        (true, _) => 23,
        (false, _) => 19,
    };
    let label = if matches!(entry.value, Value::Current) {
        format!("{}  ({})", entry.label, tr("Current")).into()
    } else {
        entry.label
    };
    let caption = text(label)
        .font(Font {
            weight: if focused {
                iced::font::Weight::Bold
            } else {
                iced::font::Weight::Normal
            },
            ..SERIF
        })
        .size(layout.px(size))
        .line_height(1.12)
        .wrapping(text::Wrapping::WordOrGlyph)
        .shaping(text::Shaping::Advanced)
        .color(if focused {
            GOLD
        } else if entry.enabled {
            IVORY.scale_alpha(0.88)
        } else {
            IVORY.scale_alpha(0.46)
        })
        .width(Fill);
    let note = match entry.value {
        Value::Text(value) => Some(value),
        Value::None if !entry.enabled => Some(tr("Unavailable").into()),
        Value::Current | Value::None => None,
    };
    let content = iced::widget::row![
        container(pointer)
            .center_x(layout.px(POINTER_COLUMN))
            .height(layout.px(if focused { FOCUS_HEIGHT } else { ROW_HEIGHT }))
            .align_y(Alignment::Center),
        caption,
    ]
    .push_maybe(note.map(|value| {
        // A right-aligned text anchor can be culled on partial TinySkia redraws.
        container(
            text(value)
                .font(skin::body_font())
                .size(layout.px(15))
                .wrapping(text::Wrapping::WordOrGlyph)
                .shaping(text::Shaping::Advanced)
                .color(IVORY.scale_alpha(0.72)),
        )
        .max_width(layout.px(160))
        .padding(iced::Padding::ZERO.left(layout.px(8)).right(layout.px(6)))
    }))
    .width(Fill)
    .align_y(Alignment::Center);
    let item = button(content)
        .width(Fill)
        .padding(0)
        .style(move |_, _| button::Style {
            background: focused.then(|| {
                iced::gradient::Linear::new(iced::Radians(std::f32::consts::FRAC_PI_2))
                    .add_stop(0.0, GOLD.scale_alpha(0.0))
                    .add_stop(0.16, GOLD.scale_alpha(0.22))
                    .add_stop(0.57, GOLD.scale_alpha(0.10))
                    .add_stop(1.0, GOLD.scale_alpha(0.0))
                    .into()
            }),
            ..Default::default()
        })
        .on_press_maybe(entry.enabled.then_some(Message::Action(entry.action)));
    focus_bounds(item, Fill, focused)
}

struct Pointer;

impl canvas::Program<Message> for Pointer {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        _: &iced::Theme,
        bounds: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = paint::frame(renderer, bounds);
        let shape = paint::polygon([
            iced::Point::ORIGIN,
            iced::Point::new(bounds.width, bounds.height * 0.5),
            iced::Point::new(0., bounds.height),
            iced::Point::new(bounds.width * 0.25, bounds.height * 0.5),
        ]);
        frame.fill(&shape, GOLD);
        vec![frame.into_geometry()]
    }
}

pub(super) fn scrollable_list(launcher: &Launcher, layout: Layout) -> Element<'_, Message> {
    let size = launcher.main_size;
    let entries = column![
        container(Space::with_height(layout.px(ROW_HEIGHT))).id(container::Id::new(LEAD)),
        list(launcher, layout),
    ];
    let list = scrollable(entries.push(Space::with_height(size.height * 0.57)))
        .id(scrollable::Id::new(PANEL_SCROLL))
        .width(Fill)
        .height(Fill)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().width(2).scroller_width(2),
        ))
        .style(|theme, status| {
            let mut style = scrollable::default(theme, status);
            style.vertical_rail.background = None;
            style.vertical_rail.scroller.color = Color::TRANSPARENT;
            style
        });
    if launcher.category().is_none() {
        // Reserve one row above the cursor and room for three choices below it.
        let height = layout.px(FOCUS_HEIGHT) + 4 * layout.px(ROW_HEIGHT);
        container(list).max_height(height).into()
    } else {
        list.into()
    }
}

pub(super) fn entries(launcher: &Launcher) -> Vec<Entry<'_>> {
    let entry = |action| command(launcher, action, true);
    match &launcher.overlay {
        Some(Overlay::Folder { .. }) => {
            return vec![
                entry(Action::UseFolder),
                command(launcher, Action::Browse, launcher.folder_dialog.is_none()),
            ];
        }
        Some(Overlay::Login(form)) if form.password_form => {
            let mut commands = vec![Action::SaveLogin, Action::UseOnce];
            if can_forget_login(launcher) {
                commands.push(Action::ForgetLogin);
            }
            return commands
                .into_iter()
                .map(|action| command(launcher, action, !form.busy))
                .collect();
        }
        Some(Overlay::Login(form)) if form.busy => return Vec::new(),
        Some(Overlay::Login(_)) => {
            let mut entries = Vec::new();
            if launcher
                .ready_game
                .as_ref()
                .is_some_and(|game| game.product == "wowf")
            {
                entries.push(entry(Action::BrowserLogin));
            }
            entries.extend([entry(Action::ManualLogin), entry(Action::PasswordLogin)]);
            return entries;
        }
        None => {}
    }

    let actions: &[Action] = match &launcher.page {
        Page::Settings(page) => return settings::rows(launcher, page),
        Page::Addons(manager) => {
            return manager
                .controls()
                .into_iter()
                .map(|control| Entry {
                    label: control.label.into(),
                    action: Action::Addon(control.input),
                    value: control
                        .value
                        .map_or(Value::None, |value| Value::Text(value.into())),
                    enabled: true,
                })
                .collect();
        }
        Page::Ready => {
            let mut entries = vec![entry(Action::Play)];
            if launcher
                .ready_game
                .as_ref()
                .is_some_and(|game| game.root.join(".ds-streamed").is_file())
            {
                entries.push(entry(Action::Update));
            }
            entries.extend([entry(Action::Choose), entry(Action::ExitLauncher)]);
            return entries;
        }
        Page::Folder(_) => {
            let mut entries: Vec<_> = Region::ALL
                .into_iter()
                .map(|region| {
                    entry(Action::Region(region)).current(launcher.region == Some(region))
                })
                .collect();
            if launcher.region.is_some() {
                if launcher.enhancements {
                    entries.extend([
                        toggle(
                            "Install the Polestar quest guide",
                            Action::Polestar,
                            launcher.polestar,
                        ),
                        toggle(
                            "Install Forever Smart Graphics",
                            Action::SmartGraphics,
                            launcher.smart_graphics,
                        ),
                    ]);
                }
                entries.extend([entry(Action::Install), entry(Action::Choose)]);
            }
            entries.push(entry(Action::ExitLauncher));
            return entries;
        }
        Page::AppUpdate { state, .. } => match state {
            AppUpdate::Available(_) => &[Action::UpdateApp, Action::SkipAppUpdate],
            AppUpdate::Checking(_) | AppUpdate::Failed(_) => &[Action::SkipAppUpdate],
            _ => &[],
        },
        Page::Working if !launcher.cancelled() => &[Action::CancelSetup],
        Page::Working | Page::Opening { .. } => &[],
        Page::Failed(_)
            if matches!(launcher.login, super::super::Login::Browser(_))
                && launcher.ready_game.is_some() =>
        {
            &[
                Action::Retry,
                Action::ConfigureLogin,
                Action::Choose,
                Action::ExitLauncher,
            ]
        }
        Page::Failed(_) => &[Action::Retry, Action::Choose, Action::ExitLauncher],
        Page::RuntimeFailed(_) => &[
            Action::Retry,
            Action::ProtonVersion,
            Action::Choose,
            Action::ExitLauncher,
        ],
        Page::UpdateRequired(_) => &[Action::Update, Action::Choose, Action::ExitLauncher],
        Page::UpdateCheckFailed => &[Action::Retry, Action::PlayAnyway, Action::ExitLauncher],
    };
    actions.iter().copied().map(entry).collect()
}

fn toggle(label: &'static str, action: Action, checked: bool) -> Entry<'static> {
    Entry::new(label, action).with_value(tr(if checked { "On" } else { "Off" }))
}

fn command(launcher: &Launcher, action: Action, enabled: bool) -> Entry<'static> {
    let label = match action {
        Action::Install => "Install directly",
        Action::Choose => "Choose folder",
        Action::ConfigureLogin => "Battle.net login",
        Action::BrowserLogin => "Sign in with Battle.net",
        Action::PasswordLogin => "Email and password",
        Action::ManualLogin => "Use game sign-in",
        Action::Update => "Update",
        Action::UpdateApp => "Update and restart",
        Action::SkipAppUpdate => match &launcher.page {
            Page::AppUpdate { state, .. } => state.skip_label(),
            _ => unreachable!(),
        },
        Action::CancelSetup => "Cancel",
        Action::Retry => "Try again",
        Action::Play => "Play",
        Action::ExitLauncher => "Exit launcher",
        Action::PlayAnyway => "Play anyway",
        Action::ProtonVersion => PROTON_VERSION,
        Action::Region(region) => region.label(),
        Action::Browse if !enabled => "Waiting for picker…",
        Action::Browse => "Browse…",
        Action::UseFolder => "Use folder",
        Action::UseOnce => "Use once",
        Action::SaveLogin => "Save login",
        Action::ForgetLogin => "Forget saved login",
        Action::Edit(_)
        | Action::Graphics
        | Action::Experimental
        | Action::Pick(_)
        | Action::Enhancements(_)
        | Action::Polestar
        | Action::SmartGraphics
        | Action::Addon(_)
        | Action::ProtonChoice(_)
        | Action::LaunchChoice(_) => {
            unreachable!()
        }
    };
    Entry {
        enabled,
        ..Entry::new(label, action)
    }
}

fn can_forget_login(launcher: &Launcher) -> bool {
    launcher.saved_for.is_some() || launcher.paths.config.join("use-saved-login").is_file()
}

pub(super) fn list(launcher: &Launcher, layout: Layout) -> Column<'_, Message> {
    let focus = launcher.focused_action();
    column(
        entries(launcher)
            .into_iter()
            .map(|entry| row(entry, focus, layout)),
    )
}

pub(super) fn help(content: Cow<'_, str>, warning: bool, layout: Layout) -> Element<'_, Message> {
    let text = styled_body_text(content, layout)
        .color(if warning {
            Color::from_rgb8(255, 176, 149)
        } else {
            IVORY.scale_alpha(0.88)
        })
        .size(layout.px(15));
    container(scrollable(text).width(Fill))
        .max_height(layout.px(122))
        .into()
}

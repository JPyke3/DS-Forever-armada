use std::borrow::Cow;

use super::super::addons::Item;
use super::super::artwork::Asset;
use super::*;
use iced::widget::column;

pub(super) const IVORY: Color = Color::from_rgb(1.0, 0.95, 0.84);
pub(super) const GOLD: Color = Color::from_rgb(1.0, 0.82, 0.45);

fn shade() -> Element<'static, Message> {
    container(Space::new(Fill, Fill))
        .style(|_| {
            container::Style::default().background(
                iced::gradient::Linear::new(iced::Radians(std::f32::consts::FRAC_PI_2))
                    .add_stop(0.0, Color::TRANSPARENT)
                    .add_stop(0.26, Color::from_rgba8(2, 7, 20, 0.47))
                    .add_stop(0.57, Color::from_rgba8(2, 8, 23, 0.72))
                    .add_stop(1.0, Color::from_rgba8(3, 10, 29, 0.53)),
            )
        })
        .into()
}

pub(super) fn backdrop(art: Option<&image::Handle>) -> Element<'static, Message> {
    if let Some(art) = art {
        stack![
            image(art.clone())
                .content_fit(iced::ContentFit::Cover)
                .width(Fill)
                .height(Fill),
            shade()
        ]
        .into()
    } else {
        container(shade())
            .style(|_| {
                container::Style::default().background(
                    iced::gradient::Linear::new(iced::Radians(2.5))
                        .add_stop(0.0, Color::from_rgb8(34, 56, 87))
                        .add_stop(1.0, Color::from_rgb8(6, 17, 35)),
                )
            })
            .into()
    }
}

fn categories(
    launcher: &Launcher,
    active: Category,
    layout: Layout,
    step: f32,
) -> Element<'static, Message> {
    let interactive = launcher.category().is_some();
    let left = active.adjacent(false);
    let mut tabs = row![];
    for category in [left.adjacent(false), left, active, active.adjacent(true)] {
        let (label, asset, monogram) = match category {
            Category::Game => ("Game", Asset::Forever, "W"),
            Category::Addons => ("Add-ons", Asset::Addons, "+"),
            Category::BattleNet => ("Battle.net", Asset::BattleNet, "B"),
            Category::Settings => ("Settings", Asset::Settings, "S"),
        };
        let selected = category == active;
        let size = layout.px(if selected { 68 } else { 48 });
        let icon: Element<_> = match &launcher.artwork[asset as usize] {
            Some(handle) => image(handle.clone())
                .width(size)
                .height(size)
                .opacity(if selected {
                    1.0
                } else if interactive {
                    0.90_f32
                } else {
                    0.46_f32
                })
                .into(),
            None => {
                let ink = if selected {
                    GOLD
                } else {
                    IVORY.scale_alpha(0.78)
                };
                let diameter = layout.px(if selected { 56 } else { 40 });
                container(text(monogram).font(SERIF).size(diameter / 2).color(ink))
                    .center(diameter)
                    .style(move |_| container::Style {
                        background: Some(Color::from_rgb8(18, 43, 71).into()),
                        border: Border {
                            color: ink,
                            width: f32::from(diameter) / 32.0,
                            radius: f32::from(diameter).into(),
                        },
                        ..Default::default()
                    })
                    .into()
            }
        };
        let arrow = |glyph, right| {
            button(text(glyph).size(layout.px(30)).color(GOLD))
                .padding([layout.px(8), layout.px(10)])
                .style(hover)
                .on_press(Message::Category(active.adjacent(right)))
        };
        let symbol = if selected && interactive {
            row![
                arrow("‹", false),
                Space::with_width(Fill),
                icon,
                Space::with_width(Fill),
                arrow("›", true)
            ]
        } else {
            row![Space::with_width(Fill), icon, Space::with_width(Fill)]
        }
        .width(Fill)
        .height(layout.px(70))
        .align_y(Alignment::Center);
        let tab = column![
            symbol,
            text(tr(label))
                .font(SERIF)
                .size(layout.px(if selected { 20 } else { 16 }))
                .shaping(text::Shaping::Advanced)
                .color(if selected {
                    GOLD
                } else if interactive {
                    IVORY
                } else {
                    IVORY.scale_alpha(0.56)
                }),
        ]
        .align_x(Alignment::Center)
        .width(Fill);
        tabs = if selected || !interactive {
            tabs.push(container(tab).width(step))
        } else {
            tabs.push(
                button(tab)
                    .width(step)
                    .padding(0)
                    .on_press(Message::Category(category))
                    .style(hover),
            )
        };
    }
    tabs.into()
}

pub(super) fn hover(_: &iced::Theme, status: button::Status) -> button::Style {
    button::Style {
        background: matches!(status, button::Status::Hovered | button::Status::Pressed)
            .then_some(Color::from_rgba8(244, 200, 116, 0.09).into()),
        ..button::Style::default()
    }
}

fn hint(launcher: &Launcher) -> &str {
    match (&launcher.page, launcher.focused_action()) {
        (Page::Addons(manager), action) => {
            if let Some(note) = manager.issue.as_deref().or(manager.feedback.as_deref()) {
                return note;
            }
            if !manager.enhancements {
                return launcher.displays.enhancement_slot().addon_hint();
            }
            match action {
                Some(Action::Addon(input)) if input.command == Command::PickZip => {
                    "Select trusted ZIP files to review before importing."
                }
                _ => "Select an add-on to view its options.",
            }
        }
        (_, Some(Action::Play)) => match launcher.sign_in() {
            SignIn::Browser => "Play opens Blizzard’s sign-in page.",
            SignIn::InGame => "Sign in when the game opens.",
            SignIn::Saved => "Use the saved Battle.net login for this client.",
            SignIn::Once => "Use the entered Battle.net login for this launch.",
        },
        (_, Some(Action::Choose)) => "Choose an existing WoW installation.",
        (_, Some(Action::ExitLauncher)) => "Close Respec: Forever.",
        (_, Some(Action::Update)) => "Check for updates to this installation.",
        (_, Some(Action::BrowserLogin)) => {
            "Play opens Blizzard’s sign-in page in a private window. Experimental. Requires WebKitGTK."
        }
        (_, Some(Action::PasswordLogin)) => "Use a login once or save it in your system wallet.",
        (_, Some(Action::ManualLogin)) => "Sign in when the game opens.",
        _ => "",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScreenMode {
    Root(Category),
    Detail(Category),
    Status,
}

impl ScreenMode {
    fn for_page(page: &Page, overlay: Option<&Overlay>) -> Self {
        if let Some(category) = page.category(overlay) {
            return Self::Root(category);
        }
        match (page, overlay) {
            (_, Some(Overlay::Login(_))) => Self::Detail(Category::BattleNet),
            (Page::Ready, Some(Overlay::Folder { .. })) => Self::Detail(Category::Game),
            (
                Page::Working
                | Page::Opening { .. }
                | Page::UpdateRequired(_)
                | Page::UpdateCheckFailed,
                _,
            ) => Self::Detail(Category::Game),
            (Page::Addons(_), _) => Self::Detail(Category::Addons),
            (Page::Settings(_), _) => Self::Detail(Category::Settings),
            _ => Self::Status,
        }
    }
}

struct Menu<'a> {
    title: Option<Cow<'a, str>>,
    help: Cow<'a, str>,
    warning: bool,
}

fn menu_for(launcher: &Launcher, mode: ScreenMode) -> Option<Menu<'_>> {
    match &launcher.page {
        Page::Settings(page) => Some(Menu {
            title: settings::title(page).map(|title| Cow::Borrowed(tr(title))),
            help: Cow::Owned(settings::help(launcher, page)),
            warning: launcher.settings_error.is_some(),
        }),
        Page::Addons(
            manager @ Manager {
                phase: Phase::Detail(item),
                ..
            },
        ) => {
            let (title, selected) = if let Some(Action::Addon(input)) = launcher.focused_action()
                && let Command::Open(pack @ Item::Module(_)) = input.command
            {
                (Cow::Borrowed(tr("Spoken audio packs")), pack)
            } else {
                (Cow::Owned(manager.item_name(*item)), *item)
            };
            let mut notes = manager.details(selected, launcher.displays.enhancement_slot());
            if let Some(feedback) = &manager.feedback {
                notes.insert(0, feedback.clone());
            }
            Some(Menu {
                title: Some(title),
                help: Cow::Owned(notes.join("\n")),
                warning: false,
            })
        }
        _ if matches!(mode, ScreenMode::Root(_)) => Some(Menu {
            title: None,
            help: Cow::Borrowed(tr(hint(launcher))),
            warning: false,
        }),
        _ => None,
    }
}

pub(super) fn render(launcher: &Launcher) -> Element<'_, Message> {
    let size = launcher.main_size;
    let mode = ScreenMode::for_page(&launcher.page, launcher.overlay.as_ref());
    let mut layout = Layout::new(size);
    layout.scale = (size.width / 955.0)
        .min(size.height / 625.0)
        .clamp(0.69, 1.85);
    let active = match mode {
        ScreenMode::Root(category) | ScreenMode::Detail(category) => Some(category),
        ScreenMode::Status => None,
    };
    let masthead = launcher.artwork[Asset::Masthead as usize].as_ref();
    let background = if masthead.is_none() && launcher.scene.has_art() {
        let screen = if launcher.split() || size.width / size.height > 1.4 {
            Screen::Top
        } else {
            Screen::Single
        };
        stack![
            launcher.scene.view(screen, launcher.appearance.art_light),
            shade()
        ]
        .into()
    } else {
        backdrop(masthead)
    };
    let actions = actions(launcher);
    let step = f32::from(layout.px(141)).min(size.width * 0.155);
    let anchor = size.width * 0.575;
    let left = anchor - 2.5 * step;
    let compact = size.height < 500.0;
    let top = size.height * if compact { 0.035 } else { 0.055 };
    let mut list = menu_for(launcher, mode);
    let start = if list.is_some() {
        anchor - f32::from(layout.px(menu::POINTER_COLUMN / 2))
    } else {
        (size.width * 0.965 - layout.width(495)).max(size.width * 0.38)
    };
    static LOGO: LazyLock<image::Handle> = LazyLock::new(|| {
        let (rgba, size) = skin::WINDOW_ICON.clone().into_raw();
        image::Handle::from_rgba(size.width, size.height, rgba)
    });
    let header = row![
        image(LOGO.clone())
            .width(layout.px(32))
            .height(layout.px(32)),
        Space::with_width(layout.px(9)),
        text(skin::APP_TITLE)
            .font(skin::title_font())
            .size(layout.px(26))
            .color(IVORY),
        Space::with_width(layout.px(12)),
        container(Space::new(layout.px(4), layout.px(4)))
            .style(|_| container::Style::default().background(GOLD)),
        Space::with_width(layout.px(12)),
        text(launcher.region.unwrap_or_default().code().to_uppercase())
            .font(SERIF)
            .size(layout.px(15))
            .color(IVORY),
    ]
    .align_y(Alignment::Center);
    let mut body = column![container(header).align_right(Fill)];
    if let Some(category) = active {
        let slide = launcher.slide.map_or(0.0, |(time, direction)| {
            let fraction = (1.0 - time.elapsed().as_secs_f32() / 0.16).max(0.0);
            step * direction * fraction.powi(3)
        });
        body = body.push(Space::with_height(top)).push(row![
            Space::with_width((left + slide).max(0.0)),
            categories(launcher, category, layout, step)
        ]);
    }
    if let Some(title) = list.as_mut().and_then(|menu| menu.title.take()) {
        let device = if matches!(
            launcher.page,
            Page::Settings(
                SettingsPage::Graphics | SettingsPage::Picker(crate::launcher::Setting::Vela)
            )
        ) {
            launcher
                .vela
                .as_ref()
                .and_then(|vela| vela.device.as_deref())
        } else {
            None
        };
        body = body
            .push(Space::with_height(layout.px(10)))
            .push(
                row![
                    Space::with_width(start + f32::from(layout.px(menu::POINTER_COLUMN))),
                    container(
                        text(title)
                            .wrapping(text::Wrapping::WordOrGlyph)
                            .size(layout.px(21))
                            .font(Font {
                                weight: iced::font::Weight::Bold,
                                ..skin::body_font()
                            })
                            .color(IVORY)
                    )
                    .max_height(layout.px(54))
                    .clip(true)
                ]
                .push_maybe(device.map(|device| {
                    container(
                        body_text(device, layout)
                            .size(layout.px(14))
                            .color(IVORY.scale_alpha(0.7)),
                    )
                    .padding(iced::Padding::ZERO.left(layout.px(8)))
                }))
                .align_y(Alignment::Center),
            )
            .push(Space::with_height(layout.px(6)));
    }
    let content = if list.is_some() {
        menu::scrollable_list(launcher, layout)
    } else {
        let content = match &launcher.overlay {
            Some(Overlay::Folder { path, error }) => folder_picker(launcher, path, *error, layout),
            Some(Overlay::Login(form)) => login_form(launcher, form, layout),
            None => page(launcher, layout),
        };
        let pane = scrollable(content)
            .id(scrollable::Id::new(PANEL_SCROLL))
            .width(Fill)
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::new().width(3).scroller_width(3),
            ))
            .style(|theme, status| {
                let mut style = scrollable::default(theme, status);
                style.vertical_rail.background = Some(GOLD.scale_alpha(0.12).into());
                style.vertical_rail.scroller.color = GOLD;
                style
            });
        body = body.push(Space::with_height(layout.px(if compact { 10 } else { 20 })));
        if active.is_some() {
            pane.height(Fill).into()
        } else {
            container(pane)
                .center_y(Fill)
                .width(Fill)
                .style(|_| container::Style::default().color(IVORY))
                .into()
        }
    };
    body = body.push(row![Space::with_width(start), content].height(Fill));
    if let Some(menu) = list {
        body = body.push(Space::with_height(layout.px(10))).push(row![
            Space::with_width(start),
            menu::help(menu.help, menu.warning, layout),
        ]);
    }
    let shortcut = launcher.back_shortcut();
    if !actions.is_empty() || shortcut.is_some() {
        body = body.push(Space::with_height(layout.px(15))).push(row![
            Space::with_width(start),
            controller_legend(launcher, &actions, shortcut, layout)
        ]);
    }
    let foreground = container(body)
        .padding(
            iced::Padding::ZERO
                .top(top)
                .right(size.width * 0.035)
                .bottom(size.height * 0.04),
        )
        .width(Fill)
        .height(Fill)
        .style(|_| container::Style::default().color(IVORY));
    stack![background, foreground].into()
}

#[cfg(test)]
mod tests {
    use super::super::super::LoginForm;
    use super::*;

    #[test]
    fn nested_screens_keep_context_without_enabling_category_input() {
        let login = Overlay::Login(LoginForm {
            password_form: true,
            ..Default::default()
        });
        let folder = Overlay::Folder {
            path: String::new(),
            error: None,
        };
        for (page, overlay, parent) in [
            (Page::Ready, Some(&login), Category::BattleNet),
            (Page::Ready, Some(&folder), Category::Game),
            (Page::Working, None, Category::Game),
            (
                Page::Opening {
                    show_startup_hint: true,
                },
                None,
                Category::Game,
            ),
            (Page::UpdateRequired(String::new()), None, Category::Game),
            (Page::UpdateCheckFailed, None, Category::Game),
            (
                Page::Settings(SettingsPage::Picker(crate::launcher::Setting::Vela)),
                None,
                Category::Settings,
            ),
            (
                Page::Settings(SettingsPage::Graphics),
                None,
                Category::Settings,
            ),
            (
                Page::Settings(SettingsPage::Experimental),
                None,
                Category::Settings,
            ),
            (
                Page::Settings(SettingsPage::Picker(crate::launcher::Setting::Region)),
                None,
                Category::Settings,
            ),
        ] {
            assert_eq!(
                ScreenMode::for_page(&page, overlay),
                ScreenMode::Detail(parent)
            );
            assert_eq!(page.category(overlay), None);
        }
        assert_eq!(
            ScreenMode::for_page(&Page::Folder(String::new()), Some(&folder)),
            ScreenMode::Status
        );
    }
}

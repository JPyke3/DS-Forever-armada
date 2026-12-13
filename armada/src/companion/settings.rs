mod addons;
mod cards;
mod navigation;
mod theme;

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use iced::widget::{Column, Row, button, column, container, image, row, scrollable, text, tooltip};
use iced::{Alignment, Element, Fill, Length, Task};
use serde::{Deserialize, Serialize};

use super::{Companion, Display, Message, Page, Power, bottom, controller, focus};
use crate::input_controls::professions::{Action, Intent};
use crate::input_controls::{Choice, GameMenuAction, Group, PadPress};
use crate::launch::{LaunchChoice, LaunchPreferences, Settings, vela};
use crate::localization::{Choice as LanguageChoice, tr, tr_format};
use crate::platform::PadButton;
use crate::skin::{self, ButtonArt};

pub(super) use cards::{Card, Picture, card_row, section};

const SCROLL: &str = "settings-scroll";
mod game_settings;
mod top;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Tab {
    #[default]
    General,
    Bottom,
    Top,
    Controller,
    Addons,
    Performance,
}

impl Tab {
    const ALL: [Self; 6] = [
        Self::General,
        Self::Bottom,
        Self::Top,
        Self::Controller,
        Self::Addons,
        Self::Performance,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Bottom => "Bottom screen",
            Self::Top => "Top screen",
            Self::Controller => "Controller",
            Self::Addons => "Add-ons",
            Self::Performance => "Performance",
        }
    }

    fn picture(self) -> Picture {
        match self {
            Self::General => Picture::Theme,
            Self::Bottom => Picture::Rest,
            Self::Top => Picture::Hud,
            Self::Controller => Picture::Buttons,
            Self::Addons => Picture::Polestar,
            Self::Performance => Picture::Frames,
        }
    }

    fn step(self, forward: bool) -> Self {
        let offset = if forward { 1 } else { Self::ALL.len() - 1 };
        Self::ALL[(self as usize + offset) % Self::ALL.len()]
    }

    fn id(self) -> &'static str {
        match self {
            Self::General => "settings-general",
            Self::Bottom => "settings-bottom",
            Self::Top => "settings-top",
            Self::Controller => "settings-controller",
            Self::Addons => "settings-addons",
            Self::Performance => "settings-performance",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Preference {
    Display(Display),
    ReducedMotion(bool),
    FullWings(bool),
    HideTarget(bool),
    Lighter(bool),
    Polestar(bool),
    InlineMap(bool),
    MapLayer(crate::terrain_view::GuideLayer, bool),
    Suggestions(bool),
    Autocorrect(bool),
    Reset(Reset),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reset {
    Settings,
    Layouts,
    Skills,
    Everything,
}

impl Reset {
    const ALL: [Self; 4] = [
        Self::Settings,
        Self::Layouts,
        Self::Skills,
        Self::Everything,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Settings => "Reset settings",
            Self::Layouts => "Reset layouts",
            Self::Skills => "Reset skills",
            Self::Everything => "Reset everything",
        }
    }

    fn prompt(self) -> &'static str {
        match self {
            Self::Settings => {
                "Reset display, language, theme, controller, and companion preferences to their defaults?"
            }
            Self::Layouts => {
                "Reset the Bottom screen layouts of every character to their defaults?"
            }
            Self::Skills => {
                "Reset this character’s skill bindings, cast bars, radial pins, and recipe favorites?"
            }
            Self::Everything => {
                "Reset every companion setting and layout, plus this character’s skills and recipe favorites when connected?"
            }
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Settings => "settings-reset-settings",
            Self::Layouts => "settings-reset-layouts",
            Self::Skills => "settings-reset-skills",
            Self::Everything => "settings-reset-everything",
        }
    }

    fn cancel_id(self) -> &'static str {
        match self {
            Self::Settings => "settings-cancel-reset-settings",
            Self::Layouts => "settings-cancel-reset-layouts",
            Self::Skills => "settings-cancel-reset-skills",
            Self::Everything => "settings-cancel-reset-everything",
        }
    }

    fn settings(self) -> bool {
        matches!(self, Self::Settings | Self::Everything)
    }

    fn bottom(self) -> Option<bottom::Defaults> {
        match self {
            Self::Settings => Some(bottom::Defaults::Settings),
            Self::Layouts => Some(bottom::Defaults::Layouts),
            Self::Skills => None,
            Self::Everything => Some(bottom::Defaults::Everything),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) enum Event {
    Tab(Tab),
    Cast(top::Edit),
    ToggleCard(Picture),
    Theme(crate::appearance::Choice),
    Scroll(bool),
    Preference(Preference),
    Language(LanguageChoice),
    Controller(controller::Change),
    Launch(LaunchChoice),
    Game(Choice),
    OpenGameMenu,
    ConfirmGameExit(bool),
    ExitGame,
    ConfirmReset(Option<Reset>),
    SaveReport,
    Support,
    Feedback(String),
    Addons(addons::Event),
}

impl Event {
    pub(super) fn is_background_result(&self) -> bool {
        matches!(
            self,
            Self::Feedback(_)
                | Self::Addons(
                    addons::Event::Picked(_)
                        | addons::Event::Reviewed(_)
                        | addons::Event::Notices(_)
                        | addons::Event::Finished(_)
                )
        )
    }
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub(super) display: Option<Display>,
    reduced_motion: bool,
    full_wings: bool,
    pub(super) hide_target: bool,
    pub(super) lighter: bool,
    pub(super) polestar: crate::terrain_view::GuideOptions,
    pub(super) typing: crate::rooms::typing::Options,
    #[serde(rename = "thin_controller", skip_serializing_if = "Option::is_none")]
    legacy_thin_controller: Option<bool>,
    #[serde(rename = "dock_quest", skip_serializing_if = "Option::is_none")]
    legacy_dock_quest: Option<bool>,
}

impl Preferences {
    fn read(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(Into::into),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    fn update(path: &Path, change: Preference) -> io::Result<Self> {
        let directory = path.parent().expect("settings path has a directory");
        fs::create_dir_all(directory)?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut prefs = if matches!(
            change,
            Preference::Reset(Reset::Settings | Reset::Everything)
        ) {
            Self::default()
        } else {
            Self::read(path)?
        };
        match change {
            Preference::Display(display) => prefs.display = Some(display),
            Preference::ReducedMotion(value) => prefs.reduced_motion = value,
            Preference::FullWings(value) => prefs.full_wings = value,
            Preference::HideTarget(value) => prefs.hide_target = value,
            Preference::Lighter(lighter) => prefs.lighter = lighter,
            Preference::Polestar(value) => prefs.polestar.enabled = value,
            Preference::InlineMap(value) => prefs.polestar.inline = value,
            Preference::MapLayer(layer, on) => prefs.polestar.set(layer, on),
            Preference::Suggestions(value) => prefs.typing.suggestions = value,
            Preference::Autocorrect(value) => prefs.typing.autocorrect = value,
            Preference::Reset(_) => {}
        }
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(&mut file, &prefs)?;
        file.write_all(b"\n")?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(prefs)
    }
}

struct VelaStatus {
    file: vela::StatusFile,
    dimensions: Option<vela::Dimensions>,
}

pub(super) struct State {
    tab: Tab,
    pub(super) cast: Option<top::Draft>,
    pub(super) open_card: Option<Picture>,
    ground: Option<image::Handle>,
    pub(super) theme: theme::Picker,
    language: LanguageChoice,
    pub(super) prefs: Preferences,
    pub(super) bottom: bottom::State,
    path: PathBuf,
    addons: addons::State,
    launch_preferences: Option<LaunchPreferences>,
    vela: Option<VelaStatus>,
    reset_confirmation: Option<(Reset, Option<Intent>)>,
    pub(super) game_exit_confirmation: bool,
    pub(super) feedback: String,
}

impl State {
    pub(super) fn new(vela_status: Option<vela::StatusFile>) -> Self {
        let path = storage("XDG_CONFIG_HOME", ".config").join("companion-settings.json");
        let (prefs, feedback) = match Preferences::read(&path) {
            Ok(prefs) => (prefs, String::new()),
            Err(error) => (
                Preferences::default(),
                tr_format(
                    "Could not read companion settings. {error}",
                    &[("error", &error)],
                ),
            ),
        };
        let bottom = bottom::State::new(&path);
        Self {
            tab: Tab::default(),
            cast: None,
            open_card: None,
            ground: None,
            theme: theme::Picker::new(),
            language: LanguageChoice::saved(),
            bottom,
            prefs,
            path,
            addons: addons::State::new(),
            launch_preferences: None,
            vela: vela_status.map(|file| VelaStatus {
                file,
                dimensions: None,
            }),
            reset_confirmation: None,
            game_exit_confirmation: false,
            feedback,
        }
    }

    pub(super) fn refresh_vela_status(&mut self) {
        if let Some(vela) = &mut self.vela {
            vela.dimensions = vela.file.active_dimensions(SystemTime::now());
        }
    }

    fn save_language(&mut self, language: LanguageChoice) {
        match language.save() {
            Ok(()) => {
                self.language = language;
                self.feedback.clear();
            }
            Err(_) => self.feedback = tr("Could not save the language choice.").into(),
        }
    }

    fn language_picker(&self) -> Column<'static, Message> {
        let option = |language: LanguageChoice| {
            (
                language.label(),
                self.language == language,
                Message::Settings(Event::Language(language)),
            )
        };
        column![
            choices_with_widths(
                [
                    option(LanguageChoice::System),
                    option(LanguageChoice::OVERRIDES[0]),
                    option(LanguageChoice::OVERRIDES[1]),
                    option(LanguageChoice::OVERRIDES[2]),
                ],
                [7, 4, 4, 4]
            ),
            note(tr("Reopen Respec to apply language changes.")),
        ]
        .spacing(5)
    }

    fn select(&mut self, tab: Tab, log_path: &Path) -> Task<Message> {
        self.tab = tab;
        self.cast = None;
        self.open_card = None;
        self.reset_confirmation = None;
        self.game_exit_confirmation = false;
        self.bottom.dismiss_confirmation();
        if tab == Tab::Addons {
            self.addons.refresh(log_path);
        } else {
            self.addons.cancel_prompt();
        }
        if matches!(tab, Tab::General | Tab::Controller | Tab::Performance) {
            self.launch_preferences = game_root(log_path)
                .and_then(|root| LaunchPreferences::read(&Settings::path(), &root));
        }
        let mut tasks = vec![
            scrollable::snap_to(
                scrollable::Id::new(SCROLL),
                scrollable::RelativeOffset::START,
            ),
            focus::set(tab.id()),
        ];
        if tab == Tab::Addons {
            tasks.push(self.addons.check_updates());
        }
        Task::batch(tasks)
    }

    pub(super) fn enter(&mut self, log_path: &Path) -> Task<Message> {
        self.select(self.tab, log_path)
    }

    pub(super) fn load_ground(&mut self, pack: Option<&Path>) {
        self.ground = pack
            .map(|path| path.join("ui/kit/ground_rock.png"))
            .filter(|path| path.is_file())
            .map(image::Handle::from_path);
    }

    pub(super) fn focus(&self) -> Task<Message> {
        focus::set(self.tab.id())
    }

    pub(super) fn cancel_prompt(&mut self) -> Option<Task<Message>> {
        if self.tab == Tab::Addons && self.addons.cancel_prompt() {
            Some(self.focus())
        } else if std::mem::take(&mut self.game_exit_confirmation) {
            Some(focus::set("settings-game-exit"))
        } else if let Some((scope, _)) = self.reset_confirmation.take() {
            Some(focus::set(scope.id()))
        } else if self.bottom.dismiss_confirmation() {
            Some(focus::set("home-reset"))
        } else if self.open_card.take().is_some() {
            Some(Task::none())
        } else {
            None
        }
    }
}

impl Companion {
    pub(super) fn reduced_motion(&self) -> bool {
        self.settings.prefs.reduced_motion
    }

    pub(super) fn full_wings(&self) -> bool {
        self.settings.prefs.full_wings
    }

    pub(super) fn settings_press(&mut self, press: PadPress) -> Option<Task<Message>> {
        if self.page != Page::Settings {
            return None;
        }
        let tab = self.settings.tab;
        match press {
            PadPress::TriggerLeft | PadPress::TriggerRight => {
                let next = tab.step(press == PadPress::TriggerRight);
                self.navigation
                    .turn(press == PadPress::TriggerRight, !self.reduced_motion());
                Some(self.settings.select(next, &self.log_path))
            }
            PadPress::Navigate(PadButton::Back) => self.settings.cancel_prompt(),
            PadPress::Navigate(button) => Some(navigation::navigate(tab, button)),
            _ => None,
        }
    }

    pub(super) fn vela_status_visible(&self) -> bool {
        self.page == Page::Settings
            && self.settings.tab == Tab::Performance
            && self.settings.vela.is_some()
            && self.closing_at.is_none()
            && self.power == Power::Idle
            && self.context.is_none()
            && self.wheel.is_none()
            && self.pause_tool().is_none()
            && !self.combat_overlay.blocks_page()
            && (self.display != Display::Single || self.log.world.in_world)
            && !self.covered()
    }

    pub(super) fn update_settings(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Theme(choice) => self.settings.theme.choose(choice),
            Event::Controller(change) => return self.update_controller(change),
            Event::Cast(edit) => self.edit_cast(edit),
            Event::Tab(tab) => {
                if tab != self.settings.tab {
                    self.navigation.turn(
                        tab as usize > self.settings.tab as usize,
                        !self.reduced_motion(),
                    );
                }
                return self.settings.select(tab, &self.log_path);
            }
            Event::ToggleCard(picture) => {
                self.settings.bottom.dismiss_confirmation();
                self.settings.open_card =
                    (self.settings.open_card != Some(picture)).then_some(picture);
                if self.settings.open_card.is_some() {
                    return navigation::focus_control(cards::OPEN_CARD);
                }
            }
            Event::Scroll(down) if self.page == Page::Settings => {
                return scrollable::scroll_by(
                    scrollable::Id::new(SCROLL),
                    scrollable::AbsoluteOffset {
                        x: 0.0,
                        y: if down { 320.0 } else { -320.0 },
                    },
                );
            }
            Event::Scroll(_) => {}
            Event::Language(language) => self.settings.save_language(language),
            Event::Preference(Preference::Display(_))
                if matches!(self.display, Display::GamingMode | Display::Single)
                    || self.monitor_count < 2 =>
            {
                return Task::none();
            }
            Event::Preference(change) => {
                let reset = match change {
                    Preference::Reset(scope) => Some(scope),
                    _ => None,
                };
                if let Some(scope) = reset
                    && !self
                        .settings
                        .reset_confirmation
                        .as_ref()
                        .is_some_and(|(pending, _)| *pending == scope)
                {
                    return Task::none();
                }
                let prefs = if reset.is_some_and(|scope| !scope.settings()) {
                    self.settings.prefs
                } else {
                    match Preferences::update(&self.settings.path, change) {
                        Ok(prefs) => prefs,
                        Err(error) => {
                            self.settings.feedback = tr_format(
                                "Could not save companion settings. {error}",
                                &[("error", &error)],
                            );
                            return Task::none();
                        }
                    }
                };
                self.settings.feedback.clear();
                let skills = self
                    .settings
                    .reset_confirmation
                    .take()
                    .and_then(|(_, intent)| intent);
                self.settings.prefs = prefs;
                self.sync_polestar();
                if let Some(scope) = reset {
                    if scope.settings() {
                        self.settings.save_language(LanguageChoice::System);
                        self.settings
                            .theme
                            .choose(crate::appearance::Choice::Preset(
                                crate::appearance::Preset::Classic,
                            ));
                        // resetting the controller's own preferences never asks for work
                        let _ = self.update_controller(controller::Change::Defaults);
                    }
                    if scope == Reset::Skills
                        || (scope == Reset::Everything
                            && self.controls.is_some()
                            && self.log.world.in_world)
                    {
                        let posted = self
                            .controls
                            .as_mut()
                            .zip(skills.as_ref())
                            .ok_or(
                                "Start WoW with Respec and wait for this character’s skill data.",
                            )
                            .and_then(|(c, intent)| c.reset_skills(&self.log.world, intent));
                        self.settings.feedback = match posted {
                            Ok(()) => "Waiting for WoW to confirm the skill reset.".into(),
                            Err(reason) => format!("Skills unchanged. {reason}"),
                        };
                    }
                    if let Some(defaults) = scope.bottom()
                        && let Err(error) = self.settings.bottom.reset(defaults)
                    {
                        self.settings.feedback =
                            format!("Could not reset Bottom screen settings. {error}");
                    }
                }
                let display = match change {
                    Preference::Display(display) => display,
                    Preference::Reset(scope)
                        if scope.settings() && self.display != Display::GamingMode =>
                    {
                        self.initial_display
                    }
                    _ => self.display,
                };
                let placement = if self.display != display {
                    self.display = display;
                    crate::platform::place(self.window, display.name()).discard()
                } else {
                    Task::none()
                };
                return match reset {
                    Some(scope) => Task::batch([placement, focus::set(scope.id())]),
                    None => placement,
                };
            }
            Event::Launch(choice) => {
                let result = game_root(&self.log_path)
                    .ok_or_else(|| tr("Set up this game in the Respec launcher first.").to_owned())
                    .and_then(|root| LaunchPreferences::update(&Settings::path(), &root, choice));
                match result {
                    Ok(preferences) => {
                        self.settings.launch_preferences = Some(preferences);
                        self.settings.feedback.clear();
                    }
                    Err(error) => self.settings.feedback = error,
                }
            }
            Event::Game(choice) => self.choose_game_setting(choice),
            Event::OpenGameMenu => {
                if self.log.world.in_world
                    && let Some(controls) = &mut self.controls
                {
                    controls.game_menu(GameMenuAction::Open);
                }
            }
            Event::ConfirmGameExit(confirm) => {
                self.settings.game_exit_confirmation = confirm && self.log.world.in_world;
                return navigation::focus_control(if self.settings.game_exit_confirmation {
                    "settings-cancel-game-exit"
                } else {
                    "settings-game-exit"
                });
            }
            Event::ExitGame => {
                if std::mem::take(&mut self.settings.game_exit_confirmation)
                    && self.log.world.in_world
                    && let Some(controls) = &mut self.controls
                {
                    controls.game_menu(GameMenuAction::Quit);
                }
                return focus::set("settings-game-exit");
            }
            Event::ConfirmReset(scope) => {
                self.settings.reset_confirmation = scope.map(|scope| {
                    (
                        scope,
                        Intent::new(&self.log.world, 0, 0, Action::ResetSkills),
                    )
                });
                return navigation::focus_control(match scope {
                    Some(scope) => scope.cancel_id(),
                    None => Reset::Settings.id(),
                });
            }
            Event::SaveReport => {
                let connection = if self.log.world.in_world {
                    "Receiving game data"
                } else {
                    "Waiting for game data"
                };
                let report = format!(
                    "Respec: Forever problem report\nCompanion: {connection}\nDisplay: {}\nTheme: {}\n\nWhat happened?\n",
                    self.display,
                    self.settings.theme.preset()
                );
                return Task::perform(async move { save_report(&report) }, |result| {
                    let feedback = match result {
                        Ok(path) => tr_format(
                            "Problem report saved to {path}",
                            &[("path", &path.display())],
                        ),
                        Err(error) => tr_format(
                            "Could not save the problem report. {error}",
                            &[("error", &error)],
                        ),
                    };
                    Message::Settings(Event::Feedback(feedback))
                });
            }
            Event::Support => {
                if let Err(error) = gio::AppInfo::launch_default_for_uri(
                    "https://ko-fi.com/yeslander",
                    gio::AppLaunchContext::NONE,
                ) {
                    self.settings.feedback = tr_format(
                        "Could not open the project page. {error}",
                        &[("error", &error)],
                    );
                }
            }
            Event::Feedback(feedback) => self.settings.feedback = feedback,
            Event::Addons(event) => return self.settings.addons.update(event, &self.log_path),
        }
        Task::none()
    }

    pub(super) fn settings_view(&self) -> Element<'_, Message> {
        let active = self.settings.tab;
        let triggers = self.controller.display().glyphs.triggers();
        let page = |forward: bool| {
            let cap = triggers[forward as usize].view(24.);
            let label = if forward {
                row![cap, text("›")]
            } else {
                row![text("‹"), cap]
            };

            focus::button(
                self.button_art
                    .tab(
                        container(label.spacing(4).align_y(Alignment::Center)).center(Fill),
                        false,
                        |theme, status| skin::button_style(theme, skin::Button::Bronze, status),
                    )
                    .width(54)
                    .height(36),
                Message::Settings(Event::Tab(active.step(forward))),
            )
        };
        let tabs =
            Column::with_children(Tab::ALL.map(|tab| cards::tab(tab, tab == active))).spacing(3);
        let categories = column![
            tabs,
            row![
                page(false),
                note(format!("{} / {}", active as usize + 1, Tab::ALL.len()))
                    .center()
                    .width(Fill),
                page(true),
            ]
            .align_y(Alignment::Center),
        ]
        .width(198)
        .height(Fill)
        .padding([8, 5])
        .spacing(7);
        let open = self.settings.open_card;
        let content = match active {
            Tab::General => self.general_settings(),
            Tab::Bottom => {
                let rest = self.settings.bottom.layout().rest;
                column![
                    section("Wings"),
                    cards::line(
                        "Idle wings",
                        column![choices(bottom::Rest::OPTIONS.map(|(label, mode)| (
                            label,
                            rest == mode,
                            bottom::Event::Layout(bottom::LayoutChange::Rest(mode))
                        )))]
                    ),
                    cards::line(
                        "Wing size",
                        column![choices([
                            ("Compact", !self.full_wings(), Preference::FullWings(false)),
                            ("Full", self.full_wings(), Preference::FullWings(true)),
                        ])]
                    ),
                    cards::line(
                        "Home target",
                        column![choices([
                            (
                                "Visible",
                                !self.settings.prefs.hide_target,
                                Preference::HideTarget(false)
                            ),
                            (
                                "Hidden",
                                self.settings.prefs.hide_target,
                                Preference::HideTarget(true)
                            ),
                        ])]
                    ),
                    self.bottom_settings().spacing(8),
                ]
            }
            Tab::Top => self.top_settings(),
            Tab::Controller => column![self.reticle_tooltip_setting()]
                .push(self.controller.view(&self.button_art, open).spacing(8))
                .push(section("Combat helpers"))
                .push(card_row(
                    open,
                    3,
                    [
                        Card::new(
                            Picture::Pet,
                            "Pet",
                            "Unavailable",
                            column![note(tr("Pet recall requires the game controller router."))],
                        ),
                        self.game_group(Picture::Combat, "Combat helpers", Group::Combat),
                    ],
                )),
            Tab::Addons => {
                let enabled = self.settings.prefs.polestar.enabled;
                column![
                    tile("Polestar companion", column![
                        note(tr("Use Polestar for Nearby, Quests, maps and guide sync. Turning this off ends routes started by Respec and keeps Polestar installed.")),
                        choices([
                            ("Off", !enabled, Preference::Polestar(false)),
                            ("On", enabled, Preference::Polestar(true)),
                        ]),
                    ].spacing(8)),
                    self.settings.addons.view(&self.button_art, open).spacing(8),
                ]
            }
            Tab::Performance => self.performance_settings(),
        };
        let content = scrollable(content.spacing(8).padding([8, 14]).width(Fill))
            .id(scrollable::Id::new(SCROLL))
            .height(Fill);

        container(
            Column::new()
                .push_maybe((!self.log.world.in_world).then(|| {
                    row![
                        skin::heading(tr("Settings"), 28).width(Fill),
                        control(&self.button_art, "Back to Home", Message::Show(Page::Home)),
                    ]
                    .align_y(Alignment::Center)
                    .padding([8, 14])
                }))
                .push(
                    row![
                        categories,
                        cards::ground(content, self.settings.ground.clone())
                    ]
                    .height(Fill),
                )
                .push_maybe((!self.settings.feedback.is_empty()).then(|| {
                    container(note(&self.settings.feedback))
                        .width(Fill)
                        .padding([7, 16])
                }))
                .height(Fill),
        )
        .style(|theme| {
            let colors = skin::colors(theme);
            container::Style::default()
                .background(colors.ink)
                .color(colors.text)
        })
        .into()
    }

    fn general_settings(&self) -> Column<'_, Message> {
        let art = &self.button_art;
        let open = self.settings.open_card;
        let display = if self.display == Display::Single {
            column![note(tr("The companion shares the game display."))]
        } else if self.display == Display::GamingMode {
            column![
                text(tr("Gaming Mode")).size(15),
                note(tr("Uses the Gaming Mode bottom display."))
            ]
        } else if self.monitor_count > 1 {
            column![choices_with_widths(
                [
                    (
                        "Upper",
                        self.display == Display::Upper,
                        Preference::Display(Display::Upper)
                    ),
                    (
                        "Lower",
                        self.display == Display::Lower,
                        Preference::Display(Display::Lower)
                    ),
                    (
                        "Windowed",
                        self.display == Display::Windowed,
                        Preference::Display(Display::Windowed)
                    ),
                ],
                [4, 4, 5]
            )]
        } else {
            column![note(tr("Connect a second display to change placement."))]
        };

        let connection = tooltip(
            note(tr(&self.log.status)),
            container(note(self.log_path.to_string_lossy().into_owned()))
                .style(skin::panel)
                .padding(8),
            tooltip::Position::Bottom,
        );
        let reset = match &self.settings.reset_confirmation {
            Some((scope, _)) => column![
                note(tr(scope.prompt())),
                row![
                    named_control(
                        art,
                        "Cancel",
                        Message::Settings(Event::ConfirmReset(None)),
                        Some(scope.cancel_id()),
                    ),
                    control(art, scope.label(), Preference::Reset(*scope).into()),
                ]
                .spacing(8),
            ],
            None => column![
                Row::with_children(Reset::ALL.into_iter().map(|scope| {
                    named_control(
                        art,
                        scope.label(),
                        Message::Settings(Event::ConfirmReset(Some(scope))),
                        Some(scope.id()),
                    )
                }))
                .spacing(8)
                .wrap()
            ],
        };
        let account = match self.settings.launch_preferences {
            Some(launch) => column![
                choices([
                    (
                        "Remembered",
                        !launch.ask_game_account,
                        LaunchChoice::AskGameAccount(false)
                    ),
                    (
                        "Ask each time",
                        launch.ask_game_account,
                        LaunchChoice::AskGameAccount(true)
                    ),
                ]),
                note(tr("Applies on the next game start.")),
            ],
            None => column![note(tr(
                "Choose this game in the Respec launcher to change account preferences."
            ))],
        };
        column![
            section("Look"),
            card_row(
                open,
                5,
                [
                    Card::new(
                        Picture::Theme,
                        "Theme",
                        self.settings.theme.preset().to_string(),
                        self.settings.theme.view(),
                    )
                    .wide(),
                    Card::new(
                        Picture::Display,
                        "Companion display",
                        self.display.to_string(),
                        display,
                    ),
                ]
            ),
            cards::line("Language", self.settings.language_picker()),
            cards::line(
                "Motion",
                column![choices([
                    (
                        "Full",
                        !self.reduced_motion(),
                        Preference::ReducedMotion(false)
                    ),
                    (
                        "Reduced",
                        self.reduced_motion(),
                        Preference::ReducedMotion(true)
                    ),
                ])],
            ),
            section("Typing"),
            cards::line(
                "Suggestions",
                column![choices([
                    (
                        "Off",
                        !self.settings.prefs.typing.suggestions,
                        Preference::Suggestions(false)
                    ),
                    (
                        "On",
                        self.settings.prefs.typing.suggestions,
                        Preference::Suggestions(true)
                    ),
                ])]
            ),
            cards::line(
                "Autocorrect",
                column![choices([
                    (
                        "Off",
                        !self.settings.prefs.typing.autocorrect,
                        Preference::Autocorrect(false)
                    ),
                    (
                        "On",
                        self.settings.prefs.typing.autocorrect,
                        Preference::Autocorrect(true)
                    ),
                ])]
            ),
            section("Account"),
            cards::line("Game account", account),
            section("Help"),
            Column::new()
                .push_maybe(self.game_menu_controls())
                .push(cards::line("Game connection", column![connection]))
                .spacing(8),
            cards::line("Reload game UI", column![note(tr("Use /reload in WoW."))]),
            cards::line(
                "Problem report",
                column![control(
                    art,
                    "Save problem report",
                    Message::Settings(Event::SaveReport)
                )]
            ),
            section("Reset"),
            cards::line("Companion settings", reset),
            section("Support"),
            row![
                control(
                    art,
                    "Support the Project",
                    Message::Settings(Event::Support)
                ),
                control(art, "Close companion", Message::Close),
            ]
            .spacing(10)
            .wrap(),
        ]
    }

    fn top_settings(&self) -> Column<'_, Message> {
        let open = self.settings.open_card;
        column![
            self.combat_layout(),
            card_row(
                open,
                5,
                [
                    self.game_group(Picture::Hud, "Your HUD", Group::Hud),
                    self.game_group(Picture::Target, "Target", Group::Target),
                    self.game_group(Picture::Party, "Party", Group::Party),
                    self.game_group(Picture::Navigation, "Navigation", Group::Navigation),
                    self.game_group(Picture::Windows, "Game windows", Group::Windows),
                ]
            ),
        ]
    }

    fn reticle_tooltip_setting(&self) -> Element<'static, Message> {
        let content = match self.settings.launch_preferences {
            Some(launch) => column![
                choices([false, true].map(|on| {
                    let choice = LaunchChoice::ReticleTooltip(on);
                    (
                        if on { "On" } else { "Off" },
                        launch.selected(choice),
                        choice,
                    )
                })),
                note(tr("Applies on the next game start.")),
            ],
            None => column![note(tr("Set up this game in the Respec launcher first."))],
        };
        cards::line("Tooltip at the reticle", content)
    }

    fn performance_settings(&self) -> Column<'_, Message> {
        let launch = self.settings.launch_preferences;
        let open = self.settings.open_card;
        let (frame, memory) = if let Some(performance) = launch {
            let frame = Card::new(
                Picture::Frames,
                "Frame limit",
                LaunchChoice::FRAME
                    .iter()
                    .find(|(_, choice)| performance.selected(*choice))
                    .map_or("", |(label, _)| *label),
                column![
                    control(
                        &self.button_art,
                        LaunchChoice::RECOMMENDED_LABEL,
                        LaunchChoice::RecommendedGraphics.into(),
                    ),
                    note(tr(LaunchChoice::RECOMMENDED_SUMMARY)),
                    choices(LaunchChoice::FRAME.map(|(label, choice)| (
                        label,
                        performance.selected(choice),
                        choice,
                    ))),
                    note(tr(performance
                        .frame_limit_note()
                        .unwrap_or("Applies on the next game start."))),
                ],
            );
            let memory = Card::new(
                Picture::VideoMemory,
                "Video memory cap",
                LaunchChoice::VIDEO_MEMORY
                    .iter()
                    .find(|(_, choice)| performance.selected(*choice))
                    .map_or("", |(label, _)| *label),
                column![
                    choices(LaunchChoice::VIDEO_MEMORY.map(|(label, choice)| (
                        label,
                        performance.selected(choice),
                        choice,
                    ))),
                    note(tr(
                        "Sets the memory WoW sees through DXVK on the next game start."
                    )),
                ],
            );
            (frame, Some(memory))
        } else {
            (
                Card::new(
                    Picture::Frames,
                    "Game launch options",
                    "Unavailable",
                    column![note(tr(
                        "Choose this game in the Respec launcher to set its frame limit and video memory cap."
                    ))],
                ),
                None,
            )
        };
        let lighter = self.settings.prefs.lighter;
        let resources = Card::new(
            Picture::Memory,
            "Companion resources",
            if lighter {
                "Lighter mode"
            } else {
                "Full detail"
            },
            column![
                text(tr("Lighter mode")).size(15),
                choices([
                    ("Off", !lighter, Preference::Lighter(false)),
                    ("On", lighter, Preference::Lighter(true)),
                ]),
                note(tr(
                    "Lighter mode pauses terrain rendering on Home. The full Map remains available."
                )),
            ]
            .push_maybe(launch.map(|launch| {
                column![
                    text(tr("Low-memory graphics")).size(15),
                    choices(LaunchChoice::LOW_MEMORY.map(|(label, choice)| (
                        label,
                        launch.selected(choice),
                        choice,
                    ))),
                    note(tr("Reduces the game's texture settings on the next start.")),
                ]
                .spacing(7)
            })),
        );
        Column::new()
            .push_maybe(self.settings.vela.as_ref().map(|vela| {
                let status = match &vela.dimensions {
                    Some(dimensions) => tr_format(
                        "Vela {mode} · {in_w}×{in_h} → {out_w}×{out_h}",
                        &[
                            ("mode", &tr(vela.file.mode.label())),
                            ("in_w", &dimensions.in_w),
                            ("in_h", &dimensions.in_h),
                            ("out_w", &dimensions.out_w),
                            ("out_h", &dimensions.out_h),
                        ],
                    ),
                    None => tr("Vela requested · Activity unconfirmed").to_owned(),
                };
                note(status)
                    .shaping(text::Shaping::Advanced)
                    .wrapping(text::Wrapping::None)
            }))
            .push(card_row(
                open,
                5,
                [
                    frame,
                    resources,
                    self.game_group(Picture::Graphics, "Smart Graphics", Group::Graphics),
                ]
                .into_iter()
                .chain(memory),
            ))
    }
}
fn game_root(log_path: &Path) -> Option<PathBuf> {
    log_path.ancestors().nth(3)?.canonicalize().ok()
}

impl State {
    pub(super) fn note_smart_mode(&mut self, log_path: &Path, on: bool) {
        let Some(root) = game_root(log_path) else {
            return;
        };
        let path = Settings::path();
        match LaunchPreferences::note_smart_mode(&path, &root, on) {
            Ok(true) => {
                self.launch_preferences = LaunchPreferences::read(&path, &root);
            }
            Ok(false) => {}
            Err(error) => {
                eprintln!("Could not remember Smart Graphics mode: {error}");
            }
        }
    }
}

fn storage(variable: &str, fallback: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| glib::home_dir().join(fallback))
        .join("ds-forever-armada")
}

fn save_report(report: &str) -> io::Result<PathBuf> {
    let directory = storage("XDG_STATE_HOME", ".local/state");
    fs::create_dir_all(&directory)?;
    let mut file = tempfile::Builder::new()
        .prefix("respec-report-")
        .suffix(".txt")
        .tempfile_in(directory)?;
    file.write_all(report.as_bytes())?;
    file.as_file().sync_all()?;
    file.keep().map(|(_, path)| path).map_err(Into::into)
}

pub(super) fn note<'a>(value: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(value).size(14).style(skin::muted_text)
}

pub(super) fn tile<'a>(title: &'static str, content: Column<'a, Message>) -> Element<'a, Message> {
    container(column![skin::heading(tr(title), 18), content.spacing(7)].spacing(8))
        .padding(10)
        .width(Fill)
        .style(skin::panel)
        .into()
}

pub(super) fn control(
    art: &ButtonArt,
    label: &'static str,
    message: Message,
) -> Element<'static, Message> {
    named_control(art, label, message, None)
}

pub(super) fn named_control(
    art: &ButtonArt,
    label: &'static str,
    message: Message,
    id: Option<&'static str>,
) -> Element<'static, Message> {
    focus::button_with_id(
        art.button(text(tr(label)).size(15), [6, 9], |theme, status| {
            skin::button_style(theme, skin::Button::Bronze, status)
        }),
        message,
        id,
    )
}

impl From<Preference> for Message {
    fn from(change: Preference) -> Self {
        Self::Settings(Event::Preference(change))
    }
}

impl From<LaunchChoice> for Message {
    fn from(choice: LaunchChoice) -> Self {
        Self::Settings(Event::Launch(choice))
    }
}

pub(super) fn choices<const N: usize>(
    options: [(&'static str, bool, impl Into<Message>); N],
) -> Row<'static, Message> {
    choices_with_widths(options, [1; N])
}

fn choices_with_widths<const N: usize>(
    options: [(&'static str, bool, impl Into<Message>); N],
    widths: [u16; N],
) -> Row<'static, Message> {
    Row::with_children(
        options
            .into_iter()
            .zip(widths)
            .map(|((label, selected, change), width)| {
                let style = if selected {
                    skin::Button::Selected
                } else {
                    skin::Button::Bronze
                };
                focus::button(
                    button(text(tr(label)).size(14).center().width(Fill))
                        .style(move |theme, status| skin::button_style(theme, style, status))
                        .width(Length::FillPortion(width))
                        .padding([9, 3]),
                    change.into(),
                )
            }),
    )
    .spacing(4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triggers_wrap_settings_categories_and_leave_room_bumpers_to_the_app() {
        let profile = tempfile::tempdir().unwrap();
        let (mut app, _) = Companion::new(
            profile.path().join("_retail_"),
            Display::Windowed,
            Display::Windowed,
            profile.path().join("assets"),
            false,
            None,
            iced::Size::new(740., 470.),
            State::new(None),
        );
        assert!(app.settings_press(PadPress::TriggerRight).is_none());
        app.page = Page::Settings;
        for press in [PadPress::PageLeft, PadPress::PageRight, PadPress::Start] {
            assert!(app.settings_press(press).is_none());
        }
        let _ = app.update_settings(Event::ConfirmReset(Some(Reset::Everything)));
        let _ = app.settings_press(PadPress::TriggerLeft).unwrap();
        assert_eq!(app.settings.tab, Tab::Performance);
        assert!(app.settings.reset_confirmation.is_none());
        for tab in Tab::ALL {
            let _ = app.settings_press(PadPress::TriggerRight).unwrap();
            assert_eq!(app.settings.tab, tab);
        }
    }

    #[test]
    fn room_preferences_default_to_full_motion_and_compact_wings_and_reset_together() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        fs::write(&path, br#"{"lighter":true,"thin_controller":true}"#).unwrap();
        let read = || Preferences::read(&path).unwrap();
        assert!(!read().reduced_motion && !read().full_wings && !read().hide_target);
        Preferences::update(&path, Preference::ReducedMotion(true)).unwrap();
        assert!(read().reduced_motion && !read().full_wings);
        Preferences::update(&path, Preference::FullWings(true)).unwrap();
        Preferences::update(&path, Preference::Suggestions(false)).unwrap();
        assert!(read().reduced_motion && read().full_wings && read().lighter);
        Preferences::update(&path, Preference::HideTarget(true)).unwrap();
        assert!(read().hide_target);
        assert_eq!(read().legacy_thin_controller, Some(true));
        Preferences::update(&path, Preference::Reset(Reset::Settings)).unwrap();
        assert!(!read().reduced_motion && !read().full_wings && !read().hide_target);
    }

    #[test]
    fn polestar_opt_out_survives_an_unrelated_update_and_can_be_reenabled() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        fs::write(&path, br#"{"lighter":true}"#).unwrap();
        let read = || Preferences::read(&path).unwrap().polestar;
        assert!(read().enabled && read().inline);
        let layer = crate::terrain_view::GuideLayer::Spawns;
        Preferences::update(&path, Preference::InlineMap(false)).unwrap();
        Preferences::update(&path, Preference::MapLayer(layer, false)).unwrap();
        Preferences::update(&path, Preference::Polestar(false)).unwrap();
        Preferences::update(&path, Preference::Suggestions(false)).unwrap();
        assert!(!read().enabled);
        Preferences::update(&path, Preference::Polestar(true)).unwrap();
        assert!(read().enabled && Preferences::read(&path).unwrap().lighter);
        assert!(!read().inline && !read().shows(layer));
        assert!(read().shows(crate::terrain_view::GuideLayer::Route));
    }

    #[test]
    fn typing_preferences_default_on_persist_independently_and_reset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        fs::write(&path, br#"{"lighter":true}"#).unwrap();
        let read = || Preferences::read(&path).unwrap().typing;
        assert!(read().suggestions && read().autocorrect);
        Preferences::update(&path, Preference::Suggestions(false)).unwrap();
        assert!(!read().suggestions && read().autocorrect);
        Preferences::update(&path, Preference::Autocorrect(false)).unwrap();
        assert!(!read().suggestions && !read().autocorrect);
        assert!(Preferences::read(&path).unwrap().lighter);
        Preferences::update(&path, Preference::Reset(Reset::Settings)).unwrap();
        assert!(read().suggestions && read().autocorrect);
    }
}

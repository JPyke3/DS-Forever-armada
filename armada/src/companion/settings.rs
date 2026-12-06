mod theme;

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use iced::widget::{Column, Row, Space, button, column, container, row, scrollable, text, tooltip};
use iced::{Alignment, Element, Fill, Length, Task};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Companion, Display, FrameRequest, Message, Page, focus};
use crate::input_controls::Action;
use crate::launch::{LaunchChoice, LaunchPreferences, Settings};
use crate::localization::{Choice as LanguageChoice, tr, tr_format};
use crate::skin;

const SCROLL: &str = "settings-scroll";
const GAME_OPTIONS: &str = "These options require the game settings bridge.";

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
    ThinController(bool),
    DockQuest(bool),
    Lighter(bool),
    Defaults,
}

#[derive(Debug, Clone)]
pub(super) enum Event {
    Tab(Tab),
    Theme(theme::Action),
    Scroll(bool),
    Preference(Preference),
    Language(LanguageChoice),
    Launch(LaunchChoice),
    ConfirmReset(bool),
    SaveReport,
    Support,
    Feedback(String),
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub(super) display: Option<Display>,
    pub(super) thin_controller: bool,
    pub(super) dock_quest: bool,
    pub(super) lighter: bool,
}

impl Preferences {
    fn from_gtk(path: &Path) -> Self {
        let old = fs::read(path.with_file_name("bottom-screen.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .unwrap_or_default();
        let layout = &old["default_home"];
        Self {
            thin_controller: layout["rest"].as_str() == Some("Thin row"),
            dock_quest: layout["quest"].as_str() == Some("Above chat"),
            ..Self::default()
        }
    }

    fn read(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(Into::into),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::from_gtk(path)),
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
        let mut prefs = if matches!(change, Preference::Defaults) {
            Self::default()
        } else {
            Self::read(path)?
        };
        match change {
            Preference::Display(display) => prefs.display = Some(display),
            Preference::ThinController(thin) => prefs.thin_controller = thin,
            Preference::DockQuest(docked) => prefs.dock_quest = docked,
            Preference::Lighter(lighter) => prefs.lighter = lighter,
            Preference::Defaults => {}
        }
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(&mut file, &prefs)?;
        file.write_all(b"\n")?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(prefs)
    }
}

#[derive(Clone, Copy)]
struct Addon {
    title: &'static str,
    folder: &'static str,
    summary: &'static str,
}

const ADDONS: [Addon; 5] = [
    Addon {
        title: "Polestar",
        folder: "Polestar",
        summary: "Quest guide and walking routes.",
    },
    Addon {
        title: "Spoken",
        folder: "Spoken",
        summary: "Reads quests, NPC dialogue, and books aloud.",
    },
    Addon {
        title: "Manners",
        folder: "Manners",
        summary: "Buffs other players and works with Smart Y.",
    },
    Addon {
        title: "Loot Sparkles",
        folder: "ForeverLootSparkles",
        summary: "Marks lootable objects in the game.",
    },
    Addon {
        title: "Smart Graphics",
        folder: "ForeverSmartGraphics",
        summary: "Adjusts game graphics based on where you play.",
    },
];

pub(super) struct State {
    tab: Tab,
    pub(super) theme: theme::Picker,
    language: LanguageChoice,
    pub(super) prefs: Preferences,
    path: PathBuf,
    addons: [bool; ADDONS.len()],
    launch_preferences: Option<LaunchPreferences>,
    reset_confirmation: bool,
    feedback: String,
}

impl State {
    pub(super) fn new() -> Self {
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
        Self {
            tab: Tab::default(),
            theme: theme::Picker::new(),
            language: LanguageChoice::saved(),
            prefs,
            path,
            addons: [false; ADDONS.len()],
            launch_preferences: None,
            reset_confirmation: false,
            feedback,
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
            choices([option(LanguageChoice::System)]),
            choices(LanguageChoice::OVERRIDES.map(option)),
            note(tr("Reopen DS Forever to apply language changes.")),
        ]
        .spacing(5)
    }

    fn select(&mut self, tab: Tab, log_path: &Path) -> Task<Message> {
        self.tab = tab;
        self.reset_confirmation = false;
        if tab == Tab::Addons
            && let Some(flavor) = log_path.parent().and_then(Path::parent)
        {
            let addons = flavor.join("Interface/AddOns");
            self.addons = ADDONS.map(|addon| {
                let folder = addons.join(addon.folder);
                folder.join(format!("{}.toc", addon.folder)).is_file()
            });
        }
        if matches!(tab, Tab::General | Tab::Performance) {
            self.launch_preferences = game_root(log_path)
                .and_then(|root| LaunchPreferences::read(&Settings::path(), &root));
        }
        Task::batch([
            scrollable::snap_to(
                scrollable::Id::new(SCROLL),
                scrollable::RelativeOffset::START,
            ),
            focus::set(tab.id()),
        ])
    }

    pub(super) fn enter(&mut self, log_path: &Path) -> Task<Message> {
        self.select(self.tab, log_path)
    }

    pub(super) fn focus(&self) -> Task<Message> {
        focus::set(self.tab.id())
    }

    pub(super) fn cancel_reset(&mut self) -> bool {
        std::mem::take(&mut self.reset_confirmation)
    }
}

impl Companion {
    pub(super) fn update_settings(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Theme(action) => return self.settings.theme.update(action),
            Event::Tab(tab) => return self.settings.select(tab, &self.log_path),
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
                if self.display == Display::GamingMode || self.monitor_count < 2 =>
            {
                return Task::none();
            }
            Event::Preference(change) => {
                let prefs = match Preferences::update(&self.settings.path, change) {
                    Ok(prefs) => prefs,
                    Err(error) => {
                        self.settings.feedback = tr_format(
                            "Could not save companion settings. {error}",
                            &[("error", &error)],
                        );
                        return Task::none();
                    }
                };
                self.settings.feedback.clear();
                self.settings.reset_confirmation = false;
                self.settings.prefs = prefs;
                self.dashboard.compact = prefs.thin_controller;
                self.dashboard.quest_docked = prefs.dock_quest;
                let display = match change {
                    Preference::Display(display) => display,
                    Preference::Defaults if self.display != Display::GamingMode => {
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
                return if matches!(change, Preference::Defaults) {
                    self.settings.save_language(LanguageChoice::System);
                    Task::batch([placement, focus::set("settings-restore")])
                } else {
                    placement
                };
            }
            Event::Launch(choice) => {
                let result = game_root(&self.log_path)
                    .ok_or_else(|| tr("Set up this game in the Armada launcher first.").to_owned())
                    .and_then(|root| LaunchPreferences::update(&Settings::path(), &root, choice));
                match result {
                    Ok(preferences) => {
                        self.settings.launch_preferences = Some(preferences);
                        self.settings.feedback.clear();
                    }
                    Err(error) => self.settings.feedback = error,
                }
            }
            Event::ConfirmReset(confirm) => {
                self.settings.reset_confirmation = confirm;
                return focus::set(if confirm {
                    "settings-cancel-reset"
                } else {
                    "settings-restore"
                });
            }
            Event::SaveReport => {
                let connection = if self.log.world.in_world {
                    "Receiving game data"
                } else {
                    "Waiting for game data"
                };
                let report = format!(
                    "DS Forever Armada problem report\nCompanion: {connection}\nDisplay: {}\nTheme: {}\n\nWhat happened?\n",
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
        }
        Task::none()
    }

    pub(super) fn settings_view(&self) -> Element<'_, Message> {
        let tabs = Row::with_children(Tab::ALL.into_iter().zip([7, 10, 8, 8, 7, 10]).map(
            |(tab, width)| {
                let style = if tab == self.settings.tab {
                    skin::Button::Selected
                } else {
                    skin::Button::Bronze
                };
                focus::button_with_id(
                    button(
                        text(tr(tab.label()))
                            .size(16)
                            .center()
                            .width(Fill)
                            .height(Fill),
                    )
                    .style(move |theme, status| skin::button_style(theme, style, status))
                    .width(Length::FillPortion(width))
                    .height(42)
                    .padding([4, 3]),
                    Message::Settings(Event::Tab(tab)),
                    Some(tab.id()),
                )
            },
        ))
        .spacing(5)
        .padding([0, 16]);

        let content = match self.settings.tab {
            Tab::General => self.general_settings(),
            Tab::Bottom => self.bottom_settings(),
            Tab::Top => self.top_settings(),
            Tab::Controller => controller_settings(),
            Tab::Addons => self.addon_settings(),
            Tab::Performance => self.performance_settings(),
        };
        let content = scrollable(content.spacing(14).padding(16).width(Fill))
            .id(scrollable::Id::new(SCROLL))
            .height(Fill);

        container(
            column![
                row![
                    skin::heading(tr("Settings"), 28).width(Fill),
                    control("Back to Home", Message::Show(Page::Home)),
                ]
                .align_y(Alignment::Center)
                .padding([12, 16]),
                tabs,
                container(content).style(
                    |theme| container::Style::default().background(skin::colors(theme).panel)
                ),
            ]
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
        let display = if self.display == Display::GamingMode {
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
        let reset = if self.settings.reset_confirmation {
            column![
                note(tr(
                    "Restore display, Home layout, language, and resource preferences to their defaults?"
                )),
                row![
                    named_control(
                        "Cancel",
                        Message::Settings(Event::ConfirmReset(false)),
                        Some("settings-cancel-reset"),
                    ),
                    control("Reset settings", Preference::Defaults.into()),
                ]
                .spacing(8),
            ]
        } else {
            column![named_control(
                "Restore defaults",
                Message::Settings(Event::ConfirmReset(true)),
                Some("settings-restore"),
            )]
        };
        let look = column![
            section("Look"),
            tiles([
                tile("Theme", self.settings.theme.toggle()),
                tile("Companion display", display),
                tile("Language", self.settings.language_picker()),
            ]),
        ]
        .push_maybe(self.settings.theme.view())
        .spacing(14);
        column![
            look,
            section("Account"),
            tiles([
                if let Some(launch) = self.settings.launch_preferences {
                    tile(
                        "Game account",
                        column![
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
                    )
                } else {
                    unavailable(
                        "Game account",
                        "Choose this game in the Armada launcher to change account preferences.",
                    )
                },
                Space::with_width(Fill).into(),
                Space::with_width(Fill).into(),
            ]),
            section("Help"),
            tiles([
                tile("Game connection", column![connection]),
                unavailable("Reload game UI", "Use /reload in WoW."),
                tile(
                    "Problem report",
                    column![control(
                        "Save problem report",
                        Message::Settings(Event::SaveReport)
                    )]
                ),
            ]),
            section("Reset"),
            tiles([
                tile("Companion settings", reset),
                Space::with_width(Fill).into()
            ]),
            section("Support"),
            tiles([
                control("Support the Project", Message::Settings(Event::Support)),
                control("Close companion", Message::Close),
                Space::with_width(Fill).into(),
            ]),
        ]
    }

    fn bottom_settings(&self) -> Column<'_, Message> {
        let prefs = self.settings.prefs;
        column![
            tiles([
                tile(
                    "Home",
                    column![
                        text(tr("Rest controller")).size(15),
                        choices([
                            (
                                "Thin row",
                                prefs.thin_controller,
                                Preference::ThinController(true)
                            ),
                            (
                                "Diamonds",
                                !prefs.thin_controller,
                                Preference::ThinController(false)
                            ),
                        ]),
                        text(tr("Focused quest")).size(15),
                        choices([
                            ("On map", !prefs.dock_quest, Preference::DockQuest(false)),
                            ("Above chat", prefs.dock_quest, Preference::DockQuest(true)),
                        ]),
                        note(
                            "Combat layout, swing timer, spell rank badges, and XP bar options are unavailable."
                        ),
                    ],
                ),
                unavailable(
                    "Clock band",
                    "Hearthstone, class teleport, gold, free bag slots, ammo, and pet happiness options are unavailable."
                ),
                unavailable(
                    "Party list",
                    "Party growth and combat size options are unavailable."
                ),
            ]),
            tiles([
                unavailable(
                    "Cast belt",
                    "Cast belt placement, edge, and combat options are unavailable."
                ),
                unavailable(
                    "Map",
                    "Indoor and outdoor minimap zoom presets are unavailable."
                ),
                unavailable(
                    "Reset Home",
                    "Per-character layouts are unavailable. Use Restore defaults in General."
                ),
            ]),
        ]
    }

    fn top_settings(&self) -> Column<'_, Message> {
        let frames = self.log.world.in_world && self.controls.is_some();
        let status = if self.controls.is_none() {
            if self.controls_status.is_empty() {
                "Game frame actions require Armada’s WoW touch transport."
            } else {
                self.controls_status.as_str()
            }
        } else if !self.log.world.in_world {
            "Enter the world to change game frames."
        } else {
            self.controls_status.as_str()
        };
        column![
            tiles([
                unavailable(
                    "Room visibility",
                    "Minimap, quest tracker, and chat window options are unavailable."
                ),
                unavailable(
                    "Your HUD",
                    "Resource bar, pet bar, and HUD width options are unavailable."
                ),
                unavailable(
                    "Target",
                    "Target bar, health text, target of target, nameplates, and aggro tint options are unavailable."
                ),
            ]),
            tiles([
                unavailable("Party", "Party frame options are unavailable."),
                unavailable(
                    "Navigation",
                    "Compass, world marker, and Polestar options are unavailable."
                ),
                tile(
                    "Game windows",
                    column![note(
                        "Loot window, tooltips, cast bar, and other window options are unavailable."
                    )]
                ),
            ]),
            tile(
                "Game frames",
                column![
                    tiles([
                        frame_control("Show player frame", Action::ShowPlayer, frames),
                        frame_control("Hide player frame", Action::HidePlayer, frames),
                    ]),
                    tiles([
                        frame_control("Show target frame", Action::ShowTarget, frames),
                        frame_control("Hide target frame", Action::HideTarget, frames),
                    ]),
                ]
                .push_maybe((!status.is_empty()).then(|| note(tr(status)))),
            ),
        ]
    }

    fn addon_settings(&self) -> Column<'_, Message> {
        let mut list = column![unavailable(
            "Import add-ons",
            "Use the game’s AddOns folder to install add-ons. Import and removal are unavailable here.",
        )];
        for (addon, installed) in ADDONS.into_iter().zip(self.settings.addons) {
            list = list.push(tile(
                addon.title,
                column![
                    note(tr(addon.summary)),
                    text(if installed {
                        tr("Present in AddOns")
                    } else {
                        tr("Not found in AddOns")
                    })
                    .size(15)
                ],
            ));
        }
        list.push(unavailable(
            "Imported",
            "Imported add-on management is unavailable.",
        ))
    }

    fn performance_settings(&self) -> Column<'_, Message> {
        let game = if let Some(performance) = self.settings.launch_preferences {
            tiles([
                tile(
                    "Frame limit",
                    column![
                        choices(LaunchChoice::FRAME.map(|(label, choice)| (
                            label,
                            performance.selected(choice),
                            choice,
                        ))),
                        note(tr("Applies on the next game start.")),
                    ],
                ),
                tile(
                    "Video memory cap",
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
                ),
            ])
            .into()
        } else {
            unavailable(
                "Game launch options",
                "Choose this game in the Armada launcher to set its frame limit and video memory cap.",
            )
        };
        column![
            section("Game graphics"),
            game,
            unavailable("Smart Graphics", GAME_OPTIONS),
            section("Memory"),
            tiles([
                tile(
                    "Companion resources",
                    column![
                        text(tr("Lighter mode")).size(15),
                        choices([
                            (
                                "Off",
                                !self.settings.prefs.lighter,
                                Preference::Lighter(false)
                            ),
                            ("On", self.settings.prefs.lighter, Preference::Lighter(true)),
                        ]),
                        note(
                            tr("Lighter mode pauses terrain rendering on Home. The full Map remains available.")
                        ),
                        ].push_maybe(self.settings.launch_preferences.map(|launch| {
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
                ),
                Space::with_width(Fill).into(),
            ]),
        ]
    }
}

fn controller_settings() -> Column<'static, Message> {
    column![
        tiles([
            unavailable(
                "Buttons",
                "ABXY location, button glyphs, and hold time options are unavailable."
            ),
            unavailable("Pause menu · F6", "Open and pick bindings are unavailable."),
            unavailable("Item wheel · F7", "Open and pick bindings are unavailable."),
        ]),
        tiles([
            unavailable(
                "Spell wheel · F8",
                "Open and pick bindings are unavailable."
            ),
            unavailable(
                "Left class radial · F9",
                "Open and pick bindings are unavailable."
            ),
            unavailable(
                "Right class radial · F10",
                "Open and pick bindings are unavailable."
            ),
        ]),
        tiles([
            unavailable("Pet", "Pet recall requires the game controller router."),
            unavailable(
                "Smart Y",
                "Smart Y requires the game’s priority list and controller router."
            ),
            unavailable("Combat helpers", GAME_OPTIONS),
        ]),
    ]
}

fn game_root(log_path: &Path) -> Option<PathBuf> {
    log_path.ancestors().nth(3)?.canonicalize().ok()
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
        .prefix("ds-forever-report-")
        .suffix(".txt")
        .tempfile_in(directory)?;
    file.write_all(report.as_bytes())?;
    file.as_file().sync_all()?;
    file.keep().map(|(_, path)| path).map_err(Into::into)
}

fn note<'a>(value: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(value).size(14).style(skin::muted_text)
}

fn section(title: &'static str) -> text::Text<'static> {
    skin::heading(tr(title), 20)
}

fn tiles<'a, const N: usize>(children: [Element<'a, Message>; N]) -> Row<'a, Message> {
    Row::with_children(children).spacing(10).width(Fill)
}

fn tile<'a>(title: &'static str, content: Column<'a, Message>) -> Element<'a, Message> {
    container(column![skin::heading(tr(title), 18), content.spacing(7)].spacing(8))
        .padding(10)
        .width(Fill)
        .style(skin::panel)
        .into()
}

fn unavailable(title: &'static str, detail: &'static str) -> Element<'static, Message> {
    tile(title, column![note(tr(detail))])
}

fn control(label: &'static str, message: Message) -> Element<'static, Message> {
    named_control(label, message, None)
}

fn named_control(
    label: &'static str,
    message: Message,
    id: Option<&'static str>,
) -> Element<'static, Message> {
    focus::button_with_id(
        button(text(tr(label)).size(15))
            .style(|theme, status| skin::button_style(theme, skin::Button::Bronze, status))
            .padding([6, 9]),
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

fn choices<const N: usize>(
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
                    button(text(tr(label)).size(13).center().width(Fill))
                        .style(move |theme, status| skin::button_style(theme, style, status))
                        .width(Length::FillPortion(width))
                        .padding([6, 4]),
                    change.into(),
                )
            }),
    )
    .spacing(4)
}

fn frame_control(
    label: &'static str,
    action: Action,
    available: bool,
) -> Element<'static, Message> {
    let button = button(text(tr(label)).size(15))
        .style(|theme, status| skin::button_style(theme, skin::Button::Bronze, status))
        .padding(7)
        .width(Fill);
    if available {
        focus::button(button, Message::Frame(FrameRequest(label, action)))
    } else {
        button.into()
    }
}

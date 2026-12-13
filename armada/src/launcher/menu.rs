use super::*;
use crate::launch::vela::{Launch, Mode};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Section {
    #[default]
    Game,
    Graphics,
    Addons,
    System,
}

impl Section {
    pub(super) const ALL: [Self; 4] = [Self::Game, Self::Graphics, Self::Addons, Self::System];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Game => "Game",
            Self::Graphics => "Graphics",
            Self::Addons => "Add-ons",
            Self::System => "System",
        }
    }

    fn step(self, next: bool) -> Self {
        Self::ALL[step(self as usize, Self::ALL.len(), next)]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Addon {
    Enhancements,
    Polestar,
    SmartGraphics,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sheet {
    Region,
    Install,
    Vela,
    Scale,
    Frame,
    VideoMemory,
    LowMemory,
    Recommended,
    Addon(Addon),
    Quit,
}

impl Sheet {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Region => "Game region",
            Self::Install => "Install directly",
            Self::Vela => "Vela",
            Self::Scale => "3D render scale",
            Self::Frame => "Frame limit",
            Self::VideoMemory => "Video memory cap",
            Self::LowMemory => "Low-memory graphics",
            Self::Recommended => LaunchChoice::RECOMMENDED_LABEL,
            Self::Addon(Addon::Enhancements) => "Respec enhancements",
            Self::Addon(Addon::Polestar) => "Polestar",
            Self::Addon(Addon::SmartGraphics) => "Smart Graphics",
            Self::Quit => "Quit launcher",
        }
    }

    pub(super) fn hint(self, launcher: &Launcher) -> &'static str {
        match self {
            Self::Region => "Choose the region for this copy of WoW Forever.",
            Self::Install => "Download WoW Forever for your selected region.",
            Self::Vela if launcher.launch_preferences.is_none() => {
                "Choose or install WoW Forever to change graphics settings."
            }
            Self::Vela => "Experimental graphics processing on the top screen.",
            Self::Scale => "At 1080p, 67% renders the world at 720p. Menus stay at 1080p.",
            Self::Frame => launcher
                .launch_preferences
                .and_then(LaunchPreferences::frame_limit_note)
                .unwrap_or("Limit frame rate to save battery power."),
            Self::VideoMemory => "Limit how much memory the game uses for graphics.",
            Self::LowMemory => "Reduce graphics quality to use less memory.",
            Self::Recommended => LaunchChoice::RECOMMENDED_SUMMARY,
            Self::Addon(Addon::Enhancements) => {
                "Use the companion and bundled add-ons when you play."
            }
            Self::Addon(Addon::Polestar) => "Install the Polestar quest guide",
            Self::Addon(Addon::SmartGraphics) => "Install Forever Smart Graphics",
            Self::Quit => "Close Respec and return to your library.",
        }
    }

    pub(super) fn choices(self, launcher: &Launcher) -> Vec<Choice> {
        let prefs = launcher.launch_preferences;
        let graphics = |entries: &[(&'static str, LaunchChoice)]| {
            entries
                .iter()
                .map(|&(label, choice)| Choice {
                    action: Action::LaunchChoice(choice),
                    label,
                    selected: prefs.is_some_and(|p| p.selected(choice)),
                    enabled: prefs.is_some(),
                })
                .collect()
        };
        match self {
            Self::Region => Region::ALL
                .into_iter()
                .map(|region| Choice {
                    action: Action::Region(region),
                    label: region.label(),
                    selected: launcher.region == Some(region),
                    enabled: true,
                })
                .collect(),
            Self::Vela => Mode::ALL
                .into_iter()
                .filter_map(|mode| {
                    let enabled = prefs.is_some()
                        && (mode == Mode::Off
                            || launcher.vela.as_ref().is_some_and(|vela| {
                                matches!(vela.next_launch(mode), Launch::Request(..))
                            }));
                    let selected = prefs.is_some_and(|p| p.vela == mode);
                    (mode != Mode::Cunny || enabled || selected).then_some(Choice {
                        action: Action::LaunchChoice(LaunchChoice::Vela(mode)),
                        label: mode.label(),
                        selected,
                        enabled,
                    })
                })
                .collect(),
            Self::Scale => graphics(&LaunchChoice::GAME_RESOLUTION),
            Self::Frame => graphics(&LaunchChoice::FRAME),
            Self::VideoMemory => graphics(&LaunchChoice::VIDEO_MEMORY),
            Self::LowMemory => graphics(&LaunchChoice::LOW_MEMORY),
            Self::Addon(addon) => {
                let value = match addon {
                    Addon::Enhancements => launcher.enhancements,
                    Addon::Polestar => launcher.polestar,
                    Addon::SmartGraphics => launcher.smart_graphics,
                };
                [false, true]
                    .into_iter()
                    .map(|on| Choice {
                        action: Action::Addon(addon, on),
                        label: if on { "On" } else { "Off" },
                        selected: value == on,
                        enabled: true,
                    })
                    .collect()
            }
            Self::Install => vec![
                Choice::command(Action::Install, "Install directly"),
                Choice::command(Action::Back, "Cancel"),
            ],
            Self::Recommended => vec![
                Choice::command(
                    Action::LaunchChoice(LaunchChoice::RecommendedGraphics),
                    LaunchChoice::RECOMMENDED_LABEL,
                ),
                Choice::command(Action::Back, "Cancel"),
            ],
            Self::Quit => vec![
                Choice::command(Action::Back, "Stay in launcher"),
                Choice::command(Action::Quit, "Quit launcher"),
            ],
        }
    }
}

pub(super) struct Choice {
    pub(super) action: Action,
    pub(super) label: &'static str,
    pub(super) selected: bool,
    pub(super) enabled: bool,
}

impl Choice {
    fn command(action: Action, label: &'static str) -> Self {
        Self {
            action,
            label,
            selected: false,
            enabled: true,
        }
    }
}

#[derive(Default)]
pub(super) struct Crossbar {
    pub(super) section: Section,
    remembered: [Option<Action>; Section::ALL.len()],
}

impl Crossbar {
    pub(super) fn remember(&mut self, action: Action) {
        self.remembered[self.section as usize] = Some(action);
    }

    pub(super) fn current(&self, rows: &[Action]) -> Action {
        self.remembered[self.section as usize]
            .filter(|row| rows.contains(row))
            .unwrap_or(rows[0])
    }

    pub(super) fn home(&mut self) {
        self.section = Section::Game;
        self.remembered[Section::Game as usize] = None;
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Ring {
    pub(super) target: Section,
    aimed: bool,
}

impl Ring {
    fn select(&mut self, input: LauncherInput) -> Option<Section> {
        use LauncherInput::*;
        self.target = match input {
            Navigate(PadButton::Up) => Section::Game,
            Navigate(PadButton::Right) => Section::Graphics,
            Navigate(PadButton::Down) => Section::Addons,
            Navigate(PadButton::Left) => Section::System,
            Previous | Next => self.target.step(input == Next),
            Navigate(PadButton::Accept) => return Some(self.target),
            StickReleased => return self.aimed.then_some(self.target),
            Navigate(PadButton::Back) | Start => return None,
        };
        self.aimed = matches!(input, Navigate(_));
        None
    }
}

fn step(current: usize, len: usize, next: bool) -> usize {
    (current + if next { 1 } else { len - 1 }) % len
}

impl Launcher {
    pub(super) fn rows(&self) -> Vec<Action> {
        use Action::Options;
        use Sheet::{
            Frame, Install, LowMemory, Quit, Recommended, Region, Scale, Vela, VideoMemory,
        };
        match self.crossbar.section {
            Section::Game if matches!(self.page, Page::Ready) => vec![
                Action::Play,
                Action::ConfigureLogin,
                Options(Region),
                Action::Checks,
            ],
            Section::Game if self.region.is_none() => vec![Options(Region)],
            Section::Game => vec![Options(Region), Options(Install), Action::Choose],
            Section::Graphics if self.launch_preferences.is_some() => {
                [Vela, Scale, Frame, VideoMemory, LowMemory, Recommended]
                    .map(Options)
                    .to_vec()
            }
            Section::Graphics => vec![Options(Vela)],
            Section::Addons => {
                let mut rows = vec![Options(Sheet::Addon(Addon::Enhancements))];
                if self.enhancements {
                    rows.extend([
                        Options(Sheet::Addon(Addon::Polestar)),
                        Options(Sheet::Addon(Addon::SmartGraphics)),
                    ]);
                }
                rows
            }
            Section::System => {
                let mut rows = vec![Action::ProtonVersion];
                if self.region.is_some() {
                    rows.push(Action::Choose);
                }
                if self.managed && matches!(self.page, Page::Ready) {
                    rows.push(Action::Update);
                }
                rows.push(Options(Quit));
                rows
            }
        }
    }

    pub(super) fn crossbar_active(&self) -> bool {
        self.overlay.is_none() && matches!(self.page, Page::Ready | Page::Folder(_))
    }

    pub(super) fn can_forget_login(&self) -> bool {
        self.saved_for.is_some() || self.paths.config.join("use-saved-login").is_file()
    }

    pub(super) fn actions(&self) -> Vec<Action> {
        if let Some(overlay) = &self.overlay {
            return match overlay {
                Overlay::Ring(_) => Vec::new(),
                Overlay::Checks => vec![Action::Back],
                Overlay::Options(sheet) => sheet
                    .choices(self)
                    .into_iter()
                    .filter(|choice| choice.enabled)
                    .map(|choice| choice.action)
                    .collect(),
                Overlay::Proton(picker) => std::iter::once(Action::ProtonChoice(None))
                    .chain(
                        (0..picker.directories().len())
                            .map(|index| Action::ProtonChoice(Some(index))),
                    )
                    .chain([Action::Back])
                    .collect(),
                Overlay::Folder { .. } => {
                    let mut actions = vec![Action::Edit(Field::Folder), Action::UseFolder];
                    if self.folder_dialog.is_none() {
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
                    if self.can_forget_login() {
                        actions.push(Action::ForgetLogin);
                    }
                    actions.push(Action::Back);
                    actions
                }
            };
        }
        match self.page {
            Page::Ready | Page::Folder(_) => self.rows(),
            Page::AppUpdate { ref state, .. } => match state {
                AppUpdate::Available(_) => vec![Action::UpdateApp, Action::SkipAppUpdate],
                AppUpdate::Checking(_) | AppUpdate::Failed(_) => vec![Action::SkipAppUpdate],
                _ => Vec::new(),
            },
            Page::Working if !self.cancelled() => vec![Action::CancelSetup],
            Page::Working | Page::Opening { .. } => Vec::new(),
            Page::Failed(_) => vec![Action::Retry, Action::Choose],
            Page::RuntimeFailed(_) => vec![Action::Retry, Action::ProtonVersion, Action::Choose],
            Page::UpdateRequired(_) => vec![Action::Update, Action::Choose],
            Page::UpdateCheckFailed => vec![Action::Retry, Action::PlayAnyway],
        }
    }

    pub(super) fn focused_action(&self) -> Option<Action> {
        let actions = self.actions();
        if self.crossbar_active() {
            return Some(self.crossbar.current(&actions));
        }
        self.focus
            .filter(|a| actions.contains(a))
            .or_else(|| actions.first().copied())
    }

    pub(super) fn home_focused(&self) -> bool {
        let rows = self.rows();
        self.crossbar.section == Section::Game && self.crossbar.current(&rows) == rows[0]
    }

    pub(super) fn select_section(&mut self, section: Section) -> Task<Message> {
        if !self.crossbar_active() && !matches!(self.overlay, Some(Overlay::Ring(_))) {
            return Task::none();
        }
        if section == Section::Game && self.overlay.is_some() {
            self.crossbar.home();
        }
        self.overlay = None;
        self.focus = None;
        self.shortcut_epoch += 1;
        self.crossbar.section = section;
        if section == Section::System {
            self.proton = Settings::proton_directory(&self.paths.settings());
        }
        if section != Section::Graphics {
            return Task::none();
        }
        self.launch_preferences = self
            .ready_game
            .as_ref()
            .and_then(|game| LaunchPreferences::read(&self.paths.settings(), &game.root));
        self.vela_probe = self.shortcut_epoch;
        let probe = self.vela_probe;
        self.vela = None;
        Task::perform(
            async {
                tokio::task::spawn_blocking(vela::Capabilities::detect)
                    .await
                    .ok()
            },
            move |capabilities| Message::VelaDetected(probe, capabilities),
        )
    }

    pub(super) fn open_sheet(&mut self, sheet: Sheet) {
        self.graphics_error = None;
        self.enhancements_error = None;
        self.open_overlay(Overlay::Options(sheet));
        self.focus = sheet
            .choices(self)
            .into_iter()
            .find(|choice| choice.selected && choice.enabled)
            .map(|choice| choice.action);
    }

    pub(super) fn navigate(&mut self, input: LauncherInput) -> Task<Message> {
        use LauncherInput::*;
        use PadButton::*;
        if matches!(input, Navigate(Back) | Start) && self.overlay.is_some() {
            return self.back();
        }
        if let Some(Overlay::Ring(ring)) = &mut self.overlay {
            return match ring.select(input) {
                Some(section) => self.select_section(section),
                None => Task::none(),
            };
        }
        if self.crossbar_active() {
            match input {
                Start => {
                    self.open_overlay(Overlay::Ring(Ring {
                        target: self.crossbar.section,
                        aimed: false,
                    }));
                    return Task::none();
                }
                Navigate(Back) => {
                    if self.home_focused() {
                        self.open_sheet(Sheet::Quit);
                        return Task::none();
                    }
                    self.crossbar.home();
                    return self.select_section(Section::Game);
                }
                Previous | Next | Navigate(Left | Right) => {
                    return self.select_section(
                        self.crossbar
                            .section
                            .step(matches!(input, Next | Navigate(Right))),
                    );
                }
                _ => {}
            }
        }
        let actions = self.actions();
        if actions.is_empty() || matches!(input, Start | StickReleased) {
            return Task::none();
        }
        let current = self
            .focused_action()
            .and_then(|a| actions.iter().position(|&row| a == row))
            .unwrap_or(0);
        let next = match input {
            Navigate(Back) => {
                return view::back_shortcut(&self.page, false, &actions)
                    .map_or_else(Task::none, |(action, _)| self.activate(action));
            }
            Navigate(Accept) => return self.activate(actions[current]),
            Navigate(Up | Left) | Previous => false,
            Navigate(Down | Right) | Next => true,
            Start | StickReleased => unreachable!(),
        };
        let action = actions[step(current, actions.len(), next)];
        if self.crossbar_active() {
            self.crossbar.remember(action);
            return Task::none();
        }
        self.focus = Some(action);
        let field = match action {
            Action::Edit(field) => field.id(),
            _ => text_input::Id::new("launcher-no-text-field"),
        };
        Task::batch([text_input::focus(field), view::reveal_focus()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use LauncherInput::*;
    use PadButton::*;
    use std::fs;

    fn launcher(root: &Path) -> Launcher {
        let mut paths = Paths::new(PathBuf::from(env!("CARGO_MANIFEST_DIR")));
        paths.config = root.join("config");
        paths.home = root.to_owned();
        fs::create_dir(&paths.config).unwrap();
        let options = LauncherOptions {
            game_root: Some(root.to_owned()),
            region: None,
            choose: true,
            download: false,
            update: false,
        };
        let (mut launcher, _) = Launcher::load(&options, paths, mpsc::channel().0);
        launcher.ask_folder("");
        launcher
    }

    fn press(launcher: &mut Launcher, inputs: &[LauncherInput]) {
        for &input in inputs {
            let _ = launcher.update(Message::Input(input));
        }
    }

    #[test]
    fn setup_gates_install_and_folder_on_a_supported_region() {
        let root = tempfile::tempdir().unwrap();
        let mut app = launcher(root.path());
        app.region = None;
        app.ask_folder(launch::CHINA_SIGN_IN);
        assert_eq!(app.actions(), [Action::Options(Sheet::Region)]);
        press(&mut app, &[Previous]);
        assert!(!app.actions().contains(&Action::Choose));
        press(
            &mut app,
            &[
                Navigate(Back),
                Navigate(Accept),
                Navigate(Down),
                Navigate(Accept),
            ],
        );
        assert_eq!(app.region, Some(Region::Eu));
        assert!(app.region_selected);
        assert_eq!(app.focused_action(), Some(Action::Options(Sheet::Install)));
        press(&mut app, &[Navigate(Accept)]);
        assert_eq!(app.focused_action(), Some(Action::Install));
        press(
            &mut app,
            &[Navigate(Back), Navigate(Down), Navigate(Accept)],
        );
        assert_eq!(app.focused_action(), Some(Action::Edit(Field::Folder)));
        press(&mut app, &[Navigate(Back)]);
        assert_eq!(app.focused_action(), Some(Action::Choose));
        assert!(!app.paths.settings().exists());
    }

    #[test]
    fn ring_commits_on_aimed_release_or_confirm_and_back_returns_home() {
        let root = tempfile::tempdir().unwrap();
        let mut app = launcher(root.path());
        app.show(Page::Ready);
        press(
            &mut app,
            &[Navigate(Down), Start, StickReleased, Navigate(Down)],
        );
        assert!(app.actions().is_empty());
        press(&mut app, &[StickReleased]);
        assert_eq!(
            app.focused_action(),
            Some(Action::Options(Sheet::Addon(Addon::Enhancements)))
        );
        press(&mut app, &[Navigate(Up), Next, Navigate(Left)]);
        assert_eq!(
            app.focused_action(),
            Some(Action::Options(Sheet::Addon(Addon::SmartGraphics)))
        );
        press(&mut app, &[Start, Navigate(Left), Navigate(Back)]);
        assert_eq!(app.crossbar.section, Section::Addons);
        press(&mut app, &[Start, Navigate(Left), Navigate(Accept)]);
        assert_eq!(app.focused_action(), Some(Action::ProtonVersion));
        press(&mut app, &[Next]);
        assert_eq!(app.focused_action(), Some(Action::ConfigureLogin));
        press(&mut app, &[Navigate(Back)]);
        assert_eq!(app.focused_action(), Some(Action::Play));
        press(&mut app, &[Navigate(Back)]);
        assert_eq!(app.focused_action(), Some(Action::Back));
        press(&mut app, &[Navigate(Accept)]);
        assert_eq!(app.focused_action(), Some(Action::Play));
    }

    #[test]
    fn options_commit_only_on_accept_and_remember_the_saved_scale() {
        let root = tempfile::tempdir().unwrap();
        let mut app = launcher(root.path());
        let path = root.path();
        fs::create_dir(path.join("Data")).unwrap();
        fs::create_dir(path.join("_forever_")).unwrap();
        fs::write(path.join(".build.info"), "Product!STRING:0\nwowf\n").unwrap();
        fs::write(path.join("_forever_/Wow-arm64.exe"), "").unwrap();
        let game = launch::game_at(path).unwrap().unwrap();
        Settings {
            root: game.root.clone(),
            region: "us".into(),
            region_selected: true,
            enhancements: true,
            polestar: false,
            smart_graphics: false,
        }
        .write(&app.paths.settings())
        .unwrap();
        app.ready_game = Some(game);
        app.show(Page::Ready);
        press(&mut app, &[Next, Navigate(Accept)]);
        assert_eq!(
            app.actions(),
            [Action::LaunchChoice(LaunchChoice::Vela(Mode::Off))]
        );
        press(
            &mut app,
            &[
                Navigate(Back),
                Navigate(Down),
                Navigate(Accept),
                Navigate(Down),
                Navigate(Back),
            ],
        );
        let preferences =
            || LaunchPreferences::read(&path.join("config/settings.json"), path).unwrap();
        assert_eq!(preferences().game_resolution, None);
        press(
            &mut app,
            &[Navigate(Accept), Navigate(Down), Navigate(Accept)],
        );
        assert_eq!(
            preferences().game_resolution,
            Some(launch::GameResolution::P720)
        );
        press(&mut app, &[Previous, Next, Navigate(Accept)]);
        assert_eq!(
            app.focused_action(),
            Some(Action::LaunchChoice(LaunchChoice::GameResolution(
                launch::GameResolution::P720
            )))
        );
    }
}

mod session;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::thread;
use std::time::Duration;

use gtk::glib::{self, ControlFlow};
use gtk::prelude::*;
use gtk::{gdk, gio};
use regex::Regex;

use crate::launch::{self, LoginCredentials, Settings};
use crate::loading::{LoadingScene, Screen};
use crate::platform::{self, PadButton};
use crate::theme::ArtTheme;

use session::{Event, Operation, Outcome, Paths, Request, SetupError, Step};

const REGIONS: [&str; 4] = ["us", "eu", "kr", "tw"];

pub struct LauncherOptions {
    pub game_root: Option<PathBuf>,
    pub region: Option<String>,
    pub choose: bool,
    pub download: bool,
    pub update: bool,
}

pub fn run(options: LauncherOptions, assets: PathBuf) -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id("io.github.JPyke3.DSForeverArmada")
        .build();
    let current = Rc::new(RefCell::new(None::<Rc<Launcher>>));
    let active = current.clone();
    app.connect_activate(move |app| {
        if let Some(launcher) = active.borrow().as_ref() {
            if launcher.window.is_visible() {
                launcher.present();
            }
            return;
        }
        let launcher = Launcher::new(app, &options, assets.clone());
        launcher.startup(&options);
        active.replace(Some(launcher));
    });
    let result = app.run_with_args::<&str>(&[]);
    current.take();
    result
}

#[derive(Clone, Copy)]
enum CheckState {
    Idle,
    Active,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Install,
    Choose,
    Login,
    SkipLogin,
    Update,
    Retry,
    Cancel,
}

impl Action {
    const ALL: [Self; 7] = [
        Self::Install,
        Self::Choose,
        Self::Login,
        Self::SkipLogin,
        Self::Update,
        Self::Retry,
        Self::Cancel,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Install => "Install directly",
            Self::Choose => "Choose folder",
            Self::Login => "Enter login",
            Self::SkipLogin => "Play without",
            Self::Update => "Update",
            Self::Retry => "Try again",
            Self::Cancel => "Cancel",
        }
    }
}

enum Page {
    Folder(String),
    Working,
    Opening,
    Ready,
    Menu,
    Graphics,
    Failed(String),
    UpdateRequired(String),
}

enum Login {
    Ask,
    Manual,
    Once(Arc<LoginCredentials>),
}

struct Active {
    request: Request,
    cancel: Arc<AtomicBool>,
}

struct Model {
    ready_root: Option<PathBuf>,
    last_request: Option<Request>,
    active: Option<Active>,
    login: Login,
    page: Page,
    step: Step,
    check_state: CheckState,
    art_ready: bool,
    status: String,
    progress: Option<f64>,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            ready_root: None,
            last_request: None,
            active: None,
            login: Login::Ask,
            page: Page::Working,
            step: Step::Folder,
            check_state: CheckState::Idle,
            art_ready: false,
            status: String::new(),
            progress: None,
        }
    }
}

struct CheckRow {
    step: Option<Step>,
    title: &'static str,
    row: gtk::Box,
    mark: gtk::Label,
    label: gtk::Label,
}

impl CheckRow {
    fn new(step: Option<Step>, title: &'static str) -> Self {
        let row = column(0);
        let entry = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        let mark = label("◆", &["launcher-mark"]);
        mark.set_width_chars(2);
        let text = label(title, &["ds-check", "ds-body"]);
        text.set_xalign(0.0);
        entry.append(&mark);
        entry.append(&text);
        row.append(&entry);
        Self {
            step,
            title,
            row,
            mark,
            label: text,
        }
    }

    fn render(&self, title: &str, state: &str, glyph: &str) {
        self.label.set_css_classes(&["ds-check", "ds-body", state]);
        self.label.set_label(title);
        self.mark.set_css_classes(&["launcher-mark", state]);
        self.mark.set_label(glyph);
    }
}

struct Checks {
    panel: gtk::Box,
    rows: gtk::Box,
    entries: Vec<CheckRow>,
    progress: gtk::ProgressBar,
    status: Option<gtk::Label>,
}

impl Checks {
    fn new(upper: Option<&gdk::Monitor>) -> Self {
        let panel = column(10);
        panel.set_valign(gtk::Align::Center);
        panel.set_css_classes(&["ds-panel", "ds-setup-checks", "launcher-checks"]);
        if let Some(upper) = upper {
            let geometry = upper.geometry();
            let width = (f64::from(geometry.width()) * 0.72)
                .min(f64::from(geometry.height()) * 0.93)
                .round() as i32;
            panel.set_halign(gtk::Align::Center);
            panel.set_size_request(width, -1);
        }
        panel.append(&label("World of Warcraft: Forever", &["ds-title"]));
        let divider = gtk::Separator::new(gtk::Orientation::Horizontal);
        divider.add_css_class("ds-divider");
        panel.append(&divider);
        let rows = column(6);
        panel.append(&rows);
        let entries: Vec<_> = [
            (Some(Step::Folder), "Game folder"),
            (None, "Battle.net login"),
            (Some(Step::Art), "Game art"),
            (Some(Step::Addons), "Add-ons"),
            (Some(Step::Build), "Client build"),
            (Some(Step::Runtime), "ARM64 Proton"),
            (Some(Step::Game), "Start World of Warcraft"),
        ]
        .into_iter()
        .map(|(step, title)| {
            let check = CheckRow::new(step, title);
            rows.append(&check.row);
            check
        })
        .collect();
        let progress = gtk::ProgressBar::builder()
            .margin_start(35)
            .margin_end(12)
            .build();
        let status = upper.map(|_| {
            let status = label("", &["ds-setup-status", "ds-body"]);
            status.set_max_width_chars(53);
            panel.append(&status);
            status
        });
        Self {
            panel,
            rows,
            entries,
            progress,
            status,
        }
    }
}

struct Launcher {
    paths: Arc<Paths>,
    steam: bool,
    window: gtk::ApplicationWindow,
    displays: Option<(gdk::Monitor, gdk::Monitor)>,
    top: Option<gtk::ApplicationWindow>,
    scene: LoadingScene,
    art_theme: ArtTheme,
    checks: Checks,
    heading: gtk::Label,
    content: gtk::Box,
    card: gtk::Box,
    detail: gtk::Label,
    preferences: gtk::Box,
    region_row: gtk::Box,
    region: gtk::DropDown,
    polestar: gtk::CheckButton,
    smart_graphics: gtk::CheckButton,
    graphics: gtk::Button,
    actions: gtk::Box,
    buttons: Vec<(Action, gtk::Button)>,
    play: gtk::Button,
    play_glyph: gtk::Label,
    menu: gtk::Button,
    status: gtk::Label,
    focus: RefCell<Option<gtk::Widget>>,
    choosing_folder: Cell<bool>,
    model: RefCell<Model>,
    quit_after_play: bool,
}

impl Launcher {
    fn new(app: &gtk::Application, options: &LauncherOptions, assets: PathBuf) -> Rc<Self> {
        let paths = Arc::new(Paths::new(assets));
        let settings = Settings::read(&paths.settings());
        let steam = launch::launched_by_steam();
        let window = startup_window(app, "DS Forever Armada");
        let displays = platform::setup_monitor_pair(&WidgetExt::display(&window), steam);
        let scene = LoadingScene::new(&paths.assets);
        if let Some((_, lower)) = &displays {
            window.set_display(&lower.display());
        } else {
            window.add_css_class("launcher-single");
        }
        let checks = Checks::new(displays.as_ref().map(|(upper, _)| upper));
        let top = displays.as_ref().map(|(upper, _)| {
            let top = startup_window(app, "DS Forever startup checks");
            top.set_display(&upper.display());
            if upper.geometry().height() < 800 {
                top.add_css_class("launcher-compact");
            }
            let splash = gtk::Overlay::new();
            splash.set_child(Some(&scene.widget(Screen::Top)));
            let scroll = scrolled();
            scroll.set_child(Some(&checks.panel));
            splash.add_overlay(&scroll);
            top.set_child(Some(&splash));
            top
        });

        let display = WidgetExt::display(&window);
        let upper_display = top
            .as_ref()
            .map(WidgetExt::display)
            .filter(|upper| *upper != display);
        let theme_displays = std::iter::once(&display).chain(upper_display.as_ref());
        let art_theme = ArtTheme::new();
        for display in theme_displays {
            let priority = gtk::STYLE_PROVIDER_PRIORITY_APPLICATION;
            for name in ["theme.css", "launcher.css"] {
                let path = paths.assets.join(name);
                if path.is_file() {
                    let provider = gtk::CssProvider::new();
                    provider.load_from_path(path);
                    gtk::style_context_add_provider_for_display(display, &provider, priority);
                }
            }
            art_theme.install(display);
        }

        let page = gtk::Overlay::new();
        let screen = if displays.is_some() {
            Screen::Bottom
        } else {
            Screen::Single
        };
        page.set_child(Some(&scene.widget(screen)));
        window.set_child(Some(&page));
        let shell = column(24);
        shell.add_css_class("launcher-shell");
        page.add_overlay(&shell);
        let scroll = scrolled();
        scroll.set_vexpand(true);
        shell.append(&scroll);

        let width = displays
            .as_ref()
            .map(|(_, lower)| lower.geometry().width())
            .or_else(|| {
                WidgetExt::display(&window)
                    .monitors()
                    .item(0)?
                    .downcast::<gdk::Monitor>()
                    .ok()
                    .map(|monitor| monitor.geometry().width())
            })
            .unwrap_or(800);
        if width < 1000 {
            window.add_css_class("launcher-compact");
        }
        let wide_single = displays.is_none() && width >= 820;
        let orientation = if wide_single {
            gtk::Orientation::Horizontal
        } else {
            gtk::Orientation::Vertical
        };
        let main = gtk::Box::new(orientation, 24);
        main.set_homogeneous(wide_single);
        scroll.set_child(Some(&main));
        if displays.is_none() {
            main.append(&checks.panel);
        }
        let content = column(24);
        content.set_vexpand(true);
        main.append(&content);
        let heading = label("", &["ds-title", "launcher-title"]);
        content.append(&heading);
        let body = column(0);
        body.set_vexpand(true);
        content.append(&body);
        let card = column(18);
        card.set_vexpand(true);
        card.set_css_classes(&["ds-panel", "ds-setup-prompt", "launcher-panel"]);
        body.append(&card);
        let detail = label("", &["ds-body", "launcher-detail"]);
        detail.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        detail.set_max_width_chars(52);
        card.append(&detail);

        let preferences = column(9);
        card.append(&preferences);
        let region_row = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        region_row.set_halign(gtk::Align::Center);
        let region_label = label("Game _region", &["ds-body"]);
        region_label.set_use_underline(true);
        let region = gtk::DropDown::from_strings(&["US", "EU", "Korea", "Taiwan"]);
        if let Some(index) = options
            .region
            .as_deref()
            .or_else(|| settings.as_ref().map(|settings| settings.region.as_str()))
            .and_then(|region| REGIONS.iter().position(|choice| *choice == region))
        {
            region.set_selected(index as u32);
        }
        region_label.set_mnemonic_widget(Some(&region));
        region_row.append(&region_label);
        region_row.append(&region);
        preferences.append(&region_row);
        let polestar = gtk::CheckButton::with_label("Install the Polestar quest guide");
        polestar.set_halign(gtk::Align::Center);
        polestar.set_active(settings.as_ref().is_some_and(|settings| settings.polestar));
        preferences.append(&polestar);
        let smart_graphics = gtk::CheckButton::with_label("Install Forever Smart Graphics");
        smart_graphics.set_halign(gtk::Align::Center);
        smart_graphics.set_active(
            settings
                .as_ref()
                .is_some_and(|settings| settings.smart_graphics),
        );
        preferences.append(&smart_graphics);
        let graphics = choice("Graphics");
        preferences.append(&graphics);

        let actions = if displays.is_some() {
            gtk::Box::new(gtk::Orientation::Horizontal, 14)
        } else {
            column(14)
        };
        actions.set_homogeneous(true);
        card.append(&actions);
        let buttons: Vec<_> = Action::ALL
            .into_iter()
            .map(|action| {
                let button = choice(action.label());
                actions.append(&button);
                (action, button)
            })
            .collect();

        let (play, play_glyph) = play_card();
        if displays.is_some() {
            play.set_halign(gtk::Align::Center);
            play.set_size_request((f64::from(width) * 0.53).round().min(700.0) as i32, -1);
        }
        body.append(&play);
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 18);
        shell.append(&footer);
        let menu = choice("Menu");
        menu.add_css_class("launcher-menu-button");
        footer.append(&menu);
        let status = label("", &["ds-body", "launcher-status"]);
        status.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        status.set_max_width_chars(60);
        status.set_hexpand(true);
        footer.append(&status);

        let launcher = Rc::new(Self {
            paths,
            steam,
            window,
            displays,
            top,
            scene,
            art_theme,
            checks,
            heading,
            content,
            card,
            detail,
            preferences,
            region_row,
            region,
            polestar,
            smart_graphics,
            graphics,
            actions,
            buttons,
            play,
            play_glyph,
            menu,
            status,
            focus: RefCell::new(None),
            choosing_folder: Cell::new(false),
            model: RefCell::new(Model::default()),
            quit_after_play: steam
                || options.game_root.is_some()
                || options.download
                || options.update,
        });
        launcher.connect();
        launcher
    }

    fn connect(self: &Rc<Self>) {
        for (action, button) in &self.buttons {
            let launcher = Rc::downgrade(self);
            let action = *action;
            button.connect_clicked(move |_| {
                if let Some(launcher) = launcher.upgrade() {
                    launcher.act(action);
                }
            });
        }
        let launcher = Rc::downgrade(self);
        self.play.connect_clicked(move |_| {
            if let Some(launcher) = launcher.upgrade() {
                launcher.run_on_ready_root(Operation::Play);
            }
        });
        let launcher = Rc::downgrade(self);
        self.menu.connect_clicked(move |_| {
            if let Some(launcher) = launcher.upgrade() {
                if !launcher.back_from_menu() {
                    launcher.show_page(Page::Menu);
                }
            }
        });
        let launcher = Rc::downgrade(self);
        self.graphics.connect_clicked(move |_| {
            if let Some(launcher) = launcher.upgrade() {
                launcher.show_page(Page::Graphics);
            }
        });
        for window in std::iter::once(&self.window).chain(self.top.as_ref()) {
            let launcher = Rc::downgrade(self);
            window.connect_close_request(move |_| {
                if let Some(launcher) = launcher.upgrade() {
                    launcher.close();
                }
                glib::Propagation::Stop
            });
        }
        for property in ["focus-widget", "focus-visible"] {
            let launcher = Rc::downgrade(self);
            self.window
                .connect_notify_local(Some(property), move |_, _| {
                    if let Some(launcher) = launcher.upgrade() {
                        launcher.sync_focus();
                    }
                });
        }
        let keys = gtk::EventControllerKey::new();
        let launcher = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let handled = key == gdk::Key::Escape
                && launcher
                    .upgrade()
                    .is_some_and(|launcher| launcher.back_from_menu());
            handled.into()
        });
        self.window.add_controller(keys);
        let launcher = Rc::downgrade(self);
        platform::watch_pad(&self.window, move |button| {
            if let Some(launcher) = launcher.upgrade() {
                launcher.pad_pressed(button);
            }
        });
        let launcher = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(90), move || {
            let Some(launcher) = launcher.upgrade() else {
                return ControlFlow::Break;
            };
            launcher.tick();
            ControlFlow::Continue
        });
    }

    fn button(&self, action: Action) -> &gtk::Button {
        &self.buttons[Action::ALL.iter().position(|item| *item == action).unwrap()].1
    }

    fn startup(self: &Rc<Self>, options: &LauncherOptions) {
        let stored = Settings::read(&self.paths.settings());
        let configured = options
            .game_root
            .clone()
            .or_else(|| stored.as_ref().map(|settings| settings.root.clone()));
        let root = configured.clone().unwrap_or_else(|| self.paths.game());
        let pack = crate::art::cached_art(&self.paths.expand_root(&root));
        self.set_art(pack.as_deref());
        self.present();
        if options.update && configured.is_none() {
            self.ask_folder("Choose an existing managed WoW Forever installation before updating.");
            return;
        }
        let play = !options.choose
            && (options.game_root.is_some()
                || options.download
                || options.update
                || (self.steam && stored.is_some()));
        let operation = if options.download {
            Operation::Install
        } else if options.update {
            Operation::Update
        } else if play {
            Operation::Play
        } else {
            Operation::Check
        };
        self.begin(Request {
            root: if options.download {
                self.paths.game()
            } else {
                root
            },
            operation,
            play,
            missing_ok: configured.is_none(),
        });
    }

    fn present(&self) {
        if let (Some(top), Some((upper, lower))) = (&self.top, &self.displays) {
            top.fullscreen_on_monitor(upper);
            top.present();
            self.window.fullscreen_on_monitor(lower);
        } else {
            self.window.fullscreen();
        }
        self.window.present();
        self.window.set_focus_visible(true);
    }

    fn hide(&self) {
        if let Some(top) = &self.top {
            top.set_visible(false);
        }
        self.window.set_visible(false);
    }

    fn close(&self) {
        let mut model = self.model.borrow_mut();
        if let Some(active) = &model.active {
            if !matches!(model.page, Page::Opening) {
                active.cancel.store(true, Ordering::Relaxed);
                model.status =
                    "Stopping setup. Downloaded data is kept for the next attempt.".into();
                self.button(Action::Cancel).set_sensitive(false);
            }
        } else if let Some(app) = self.window.application() {
            app.quit();
        }
        drop(model);
        self.render_status();
    }

    fn act(self: &Rc<Self>, action: Action) {
        match action {
            Action::Install => self.begin(Request::new(self.paths.game(), Operation::Install)),
            Action::Choose => self.choose_folder(),
            Action::Login => self.configure_login(),
            Action::SkipLogin => self.use_game_login(),
            Action::Update => self.run_on_ready_root(Operation::Update),
            Action::Retry => {
                let request = self.model.borrow().last_request.clone();
                if let Some(request) = request {
                    self.begin(request);
                }
            }
            Action::Cancel => self.close(),
        }
    }

    fn run_on_ready_root(self: &Rc<Self>, operation: Operation) {
        let root = self.model.borrow().ready_root.clone();
        if let Some(root) = root {
            self.begin(Request::new(root, operation));
        }
    }

    fn choose_folder(self: &Rc<Self>) {
        if self.choosing_folder.replace(true) {
            return;
        }
        let chooser = gtk::FileDialog::builder()
            .title("Select WoW Forever folder")
            .accept_label("Use folder")
            .modal(true)
            .build();
        let launcher = Rc::downgrade(self);
        chooser.select_folder(Some(&self.window), gio::Cancellable::NONE, move |result| {
            if let Some(launcher) = launcher.upgrade() {
                launcher.choosing_folder.set(false);
                match result {
                    Ok(file) => {
                        if let Some(root) = file.path() {
                            launcher.begin(Request::new(root, Operation::Check));
                        } else {
                            launcher.ask_folder("Choose a folder on this device.");
                        }
                    }
                    Err(error)
                        if error.matches(gtk::DialogError::Dismissed)
                            || error.matches(gtk::DialogError::Cancelled) => {}
                    Err(error) => {
                        launcher.ask_folder(&format!("Could not open the folder chooser: {error}"));
                    }
                }
            }
        });
    }

    fn use_game_login(&self) {
        self.model.borrow_mut().login = Login::Manual;
        self.show_page(Page::Ready);
    }

    #[allow(
        deprecated,
        reason = "GtkDialog supplies response buttons and the custom login form"
    )]
    fn configure_login(self: &Rc<Self>) {
        let dialog = gtk::Dialog::builder()
            .title("Configure Login")
            .transient_for(&self.window)
            .modal(true)
            .build();
        dialog.add_css_class("ds-screen");
        dialog
            .add_button("Use game sign-in", gtk::ResponseType::Cancel)
            .add_css_class("ds-action");
        dialog
            .add_button("Use once", gtk::ResponseType::Accept)
            .add_css_class("ds-action");
        const FORGET: gtk::ResponseType = gtk::ResponseType::Other(11);
        let marker = self.paths.config.join("use-saved-login");
        if marker.is_file() {
            dialog
                .add_button("Forget saved login", FORGET)
                .add_css_class("ds-action");
        }
        dialog.set_default_response(gtk::ResponseType::Accept);
        let form = column(12);
        form.add_css_class("ds-panel");
        dialog.content_area().append(&form);
        form.append(&label("Battle.net login", &["ds-heading"]));
        let notice = label(
            "Use this login once. The launcher writes a temporary login.txt beside the chosen client.",
            &["ds-muted"],
        );
        notice.set_max_width_chars(50);
        form.append(&notice);
        let email = gtk::Entry::builder()
            .placeholder_text("Battle.net email")
            .input_purpose(gtk::InputPurpose::Email)
            .activates_default(true)
            .build();
        form.append(&email);
        let password = gtk::PasswordEntry::builder()
            .placeholder_text("Password")
            .show_peek_icon(true)
            .activates_default(true)
            .build();
        form.append(&password);

        let launcher = Rc::downgrade(self);
        let email_field = email.clone();
        let busy = Rc::new(Cell::new(false));
        let forgetting = busy.clone();
        dialog.connect_close_request(move |_| forgetting.get().into());
        let forget_armed = Cell::new(false);
        dialog.connect_response(move |dialog, response| {
            if busy.get() {
                return;
            }
            let Some(launcher) = launcher.upgrade() else { return; };
            match response {
                gtk::ResponseType::Accept => {
                    let email = email_field.text();
                    let password_text = password.text();
                    for (label, value) in [("Email", email.as_str()), ("Password", password_text.as_str())] {
                        if value.is_empty() || value.contains(['\r', '\n', '\0']) {
                            notice.set_label(&format!("{label} must be nonempty text without line breaks or NUL characters."));
                            return;
                        }
                    }
                    if email.trim().is_empty() {
                        notice.set_label("Email must not be blank.");
                        return;
                    }
                    launcher.model.borrow_mut().login = Login::Once(Arc::new(LoginCredentials {
                        email: email.trim().into(),
                        password: password_text.into(),
                        account: None,
                    }));
                }
                gtk::ResponseType::Cancel => {
                    launcher.model.borrow_mut().login = Login::Manual;
                }
                FORGET => {
                    if !forget_armed.replace(true) {
                        notice.set_label("Press Forget saved login again to remove it from Armada’s password storage.");
                        return;
                    }
                    launcher.model.borrow_mut().login = Login::Ask;
                    email_field.set_text("");
                    password.set_text("");
                    busy.set(true);
                    set_login_response_sensitive(dialog, false);
                    notice.set_label("Opening Armada’s password storage…");
                    let stored_marker = marker.clone();
                    let (sender, receiver) = mpsc::channel();
                    thread::spawn(move || {
                        let _ = sender.send(crate::keyring::forget(&stored_marker));
                    });
                    let dialog = dialog.clone();
                    let notice = notice.clone();
                    let busy = busy.clone();
                    let launcher = Rc::downgrade(&launcher);
                    glib::timeout_add_local(Duration::from_millis(50), move || {
                        let result = match receiver.try_recv() {
                            Ok(result) => result,
                            Err(mpsc::TryRecvError::Empty) => return ControlFlow::Continue,
                            Err(mpsc::TryRecvError::Disconnected) => Err("Could not clear the saved sign-in setting.".into()),
                        };
                        busy.set(false);
                        match result {
                            Ok(()) => {
                                dialog.destroy();
                                if let Some(launcher) = launcher.upgrade() {
                                    launcher.show_page(Page::Ready);
                                }
                            }
                            Err(error) => {
                                notice.set_label(&error);
                                set_login_response_sensitive(&dialog, true);
                            }
                        }
                        ControlFlow::Break
                    });
                    return;
                }
                _ => {}
            }
            password.set_text("");
            email_field.set_text("");
            dialog.destroy();
            if matches!(response, gtk::ResponseType::Accept | gtk::ResponseType::Cancel) {
                launcher.show_page(Page::Ready);
            }
        });
        dialog.present();
        email.grab_focus();
    }

    fn sync_focus(&self) {
        let focus = self
            .window
            .gets_focus_visible()
            .then(|| gtk::prelude::GtkWindowExt::focus(&self.window))
            .flatten();
        let previous = self.focus.replace(focus.clone());
        if let Some(previous) = previous {
            previous.remove_css_class("launcher-focused");
        }
        if let Some(focus) = &focus {
            focus.add_css_class("launcher-focused");
        }
        self.play_glyph
            .set_visible(focus.as_ref() == Some(self.play.upcast_ref()));
    }

    fn back_from_menu(&self) -> bool {
        let page = match self.model.borrow().page {
            Page::Graphics => Page::Menu,
            Page::Menu => Page::Ready,
            _ => return false,
        };
        let graphics = matches!(page, Page::Menu);
        self.show_page(page);
        if graphics {
            self.graphics.grab_focus();
        }
        true
    }

    fn pad_pressed(&self, button: PadButton) {
        let direction = match button {
            PadButton::Up => gtk::DirectionType::Up,
            PadButton::Down => gtk::DirectionType::Down,
            PadButton::Left => gtk::DirectionType::Left,
            PadButton::Right => gtk::DirectionType::Right,
            PadButton::Accept => {
                if let Some(focus) = gtk::prelude::GtkWindowExt::focus(&self.window) {
                    focus.activate();
                }
                return;
            }
            PadButton::Back => {
                if self.button(Action::Cancel).is_visible() {
                    self.close();
                } else {
                    self.back_from_menu();
                }
                return;
            }
        };
        self.window.child_focus(direction);
        self.window.set_focus_visible(true);
    }

    fn ask_folder(&self, detail: &str) {
        let mut model = self.model.borrow_mut();
        model.step = Step::Folder;
        model.check_state = CheckState::Idle;
        model.art_ready = false;
        model.status = "Waiting for the game folder".into();
        drop(model);
        self.show_page(Page::Folder(detail.into()));
    }

    fn show_page(&self, page: Page) {
        let mut model = self.model.borrow_mut();
        if matches!(page, Page::Ready) {
            model.status = "Ready".into();
        }
        model.page = page;
        drop(model);
        self.render();
    }

    fn render(&self) {
        let model = self.model.borrow();
        let mut actions = Vec::new();
        let in_menu = matches!(model.page, Page::Menu | Page::Graphics);
        let graphics = matches!(model.page, Page::Graphics);
        let mut play = false;
        let mut preferences = false;
        let menu = in_menu || matches!(model.page, Page::Ready);
        let (title, detail): (&str, &str) = match &model.page {
            Page::Folder(detail) => {
                preferences = true;
                actions.extend([Action::Install, Action::Choose]);
                (
                    "Where is WoW Forever?",
                    if detail.is_empty() {
                        "Install it directly, or choose the folder with .build.info, Data, and the Windows ARM64 client."
                    } else {
                        detail
                    },
                )
            }
            Page::Working => {
                actions.push(Action::Cancel);
                (
                    model
                        .active
                        .as_ref()
                        .map_or("", |active| active.request.operation.title()),
                    "",
                )
            }
            Page::Opening => ("", ""),
            Page::Ready => {
                if matches!(model.login, Login::Ask) {
                    actions.extend([Action::Login, Action::SkipLogin]);
                    (
                        "Your Battle.net login",
                        "Use your login once, or sign in directly in the game.",
                    )
                } else {
                    play = true;
                    ("Play WoW Forever", "")
                }
            }
            Page::Menu => {
                preferences = true;
                actions.extend([Action::Choose, Action::Login]);
                if model
                    .ready_root
                    .as_ref()
                    .is_some_and(|root| root.join(".ds-streamed").is_file())
                {
                    actions.push(Action::Update);
                }
                ("Menu", "")
            }
            Page::Graphics => {
                preferences = true;
                (
                    "Graphics",
                    "Armada applies this add-on option the next time you play.",
                )
            }
            Page::Failed(error) => {
                actions.extend([Action::Retry, Action::Choose]);
                ("WoW Forever couldn’t start", error)
            }
            Page::UpdateRequired(error) => {
                actions.extend([Action::Update, Action::Choose]);
                ("The game needs an update", error)
            }
        };
        self.heading.set_label(title);
        self.heading.set_visible(!title.is_empty());
        self.card.set_visible(!title.is_empty() && !play);
        self.detail.set_label(detail);
        self.detail.set_visible(!detail.is_empty());
        let separate_menu = self.displays.is_some() && in_menu;
        self.content.set_valign(if play || separate_menu {
            gtk::Align::Fill
        } else {
            gtk::Align::Center
        });
        self.card.set_valign(if separate_menu {
            gtk::Align::Start
        } else {
            gtk::Align::Center
        });
        self.preferences.set_visible(preferences);
        self.region_row.set_visible(!graphics);
        self.polestar.set_visible(!graphics);
        self.smart_graphics
            .set_visible(!matches!(model.page, Page::Menu));
        self.graphics.set_visible(matches!(model.page, Page::Menu));
        self.button(Action::Login).set_label(if in_menu {
            "Change login"
        } else {
            "Enter login"
        });
        if in_menu {
            self.card
                .reorder_child_after(&self.preferences, Some(&self.actions));
        } else {
            self.card
                .reorder_child_after(&self.preferences, Some(&self.detail));
        }
        let mut previous = None;
        for action in &actions {
            let button = self.button(*action);
            self.actions.reorder_child_after(button, previous);
            previous = Some(button);
        }
        for (action, button) in &self.buttons {
            button.set_visible(actions.contains(action));
        }
        self.actions.set_visible(!actions.is_empty());
        self.play.set_visible(play);
        self.menu.set_visible(menu);
        self.menu.set_label(if in_menu { "Back" } else { "Menu" });
        self.checks
            .rows
            .set_visible(!matches!(model.page, Page::Opening));
        drop(model);
        self.render_checks();
        self.render_status();
        if let Some(action) = actions.first() {
            self.button(*action).grab_focus();
        } else if play {
            self.play.grab_focus();
        } else if graphics {
            self.smart_graphics.grab_focus();
        }
        self.window.set_focus_visible(true);
    }

    fn render_checks(&self) {
        let model = self.model.borrow();
        let progress = &self.checks.progress;
        if let Some(parent) = progress.parent().and_downcast::<gtk::Box>() {
            parent.remove(progress);
        }
        for check in &self.checks.entries {
            let Some(step) = check.step else {
                let (title, state, glyph) = match &model.login {
                    Login::Ask => (check.title, "waiting", "◆"),
                    Login::Manual => ("Battle.net login (in game)", "done", "✓"),
                    Login::Once(_) => ("Battle.net login (use once)", "done", "✓"),
                };
                check.render(title, state, glyph);
                continue;
            };
            let (mut title, mut state, mut glyph) = (check.title, "waiting", "◆");
            if step < model.step {
                if step == Step::Art && !model.art_ready {
                    title = "Game art (waiting for local files)";
                } else {
                    (state, glyph) = ("done", "✓");
                }
            } else if step == model.step {
                match model.check_state {
                    CheckState::Failed => (state, glyph) = ("failed", "●"),
                    CheckState::Active => {
                        state = "current";
                        check.row.append(progress);
                    }
                    CheckState::Idle if step == Step::Addons => {
                        title = "Add-ons (installed when you play)"
                    }
                    CheckState::Idle => {}
                }
            }
            check.render(title, state, glyph);
        }
        progress.set_visible(progress.parent().is_some());
        progress.set_fraction(model.progress.unwrap_or(0.0));
    }

    fn render_status(&self) {
        if !self.window.is_visible() {
            return;
        }
        let model = self.model.borrow();
        let dots = ".".repeat((1 + glib::monotonic_time() / 500_000 % 3) as usize);
        let line = if matches!(model.page, Page::Opening) || model.status.is_empty() {
            let status = if model.status.is_empty() {
                "Loading"
            } else {
                &model.status
            };
            format!("{status}{dots}")
        } else {
            model.status.clone()
        };
        if self.status.text() != line {
            self.status.set_label(&line);
            if let Some(status) = &self.checks.status {
                status.set_label(&line);
            }
        }
    }

    fn tick(&self) {
        if self.model.borrow().progress.is_none()
            && self.checks.progress.is_visible()
            && self.window.is_visible()
        {
            self.checks.progress.pulse();
        }
        self.render_status();
    }

    fn begin(self: &Rc<Self>, mut request: Request) {
        let mut model = self.model.borrow_mut();
        if model.active.is_some() {
            return;
        }
        request.root = self.paths.expand_root(&request.root);
        let credentials = match &model.login {
            Login::Once(credentials) if request.play => Some(credentials.clone()),
            _ => None,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        model.active = Some(Active {
            request: request.clone(),
            cancel: cancel.clone(),
        });
        model.last_request = Some(request.clone());
        model.art_ready = false;
        model.step = Step::Folder;
        model.check_state = CheckState::Active;
        model.progress = None;
        model.status.clear();
        drop(model);
        self.button(Action::Cancel).set_sensitive(true);
        self.show_page(Page::Working);

        let region = REGIONS
            .get(self.region.selected() as usize)
            .unwrap_or(&REGIONS[0]);
        let settings = Settings {
            root: request.root.clone(),
            region: (*region).into(),
            polestar: self.polestar.is_active(),
            smart_graphics: self.smart_graphics.is_active(),
        };
        let monitor_count = WidgetExt::display(&self.window).monitors().n_items();
        let paths = self.paths.clone();
        let (sender, receiver) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("armada-setup".into())
            .spawn(move || {
                let send = |event| {
                    let _ = sender.send(event);
                };
                let result = session::setup(
                    &paths,
                    &request,
                    settings,
                    credentials.as_deref(),
                    monitor_count,
                    &cancel,
                    &send,
                );
                send(Event::Done(result));
            });
        if let Err(error) = worker {
            self.finished(Err(format!("Could not start setup: {error}").into()));
            return;
        }
        let launcher = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(32), move || {
            let Some(launcher) = launcher.upgrade() else {
                return ControlFlow::Break;
            };
            loop {
                match receiver.try_recv() {
                    Ok(Event::Done(result)) => {
                        launcher.finished(result);
                        return ControlFlow::Break;
                    }
                    Ok(event) => launcher.handle(event),
                    Err(mpsc::TryRecvError::Empty) => return ControlFlow::Continue,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        launcher.finished(Err("The setup worker stopped unexpectedly.".into()));
                        return ControlFlow::Break;
                    }
                }
            }
        });
    }

    fn set_art(&self, pack: Option<&Path>) {
        self.model.borrow_mut().art_ready = pack.is_some();
        self.scene.set_art(pack);
        self.art_theme.apply(pack, &self.window.pango_context());
    }

    fn handle(&self, event: Event) {
        match event {
            Event::Stage(step) => {
                let mut model = self.model.borrow_mut();
                model.step = step;
                model.progress = None;
                drop(model);
                self.render_checks();
            }
            Event::Progress(message) => {
                let mut model = self.model.borrow_mut();
                if model
                    .active
                    .as_ref()
                    .is_some_and(|active| active.cancel.load(Ordering::Relaxed))
                {
                    return;
                }
                model.progress = progress_fraction(&message);
                if let Some(progress) = model.progress {
                    self.checks.progress.set_fraction(progress);
                }
                model.status = message;
                drop(model);
                self.render_status();
            }
            Event::Art(pack) => {
                self.set_art(pack.as_deref());
                self.render_checks();
            }
            Event::Opening(ready) => {
                let mut model = self.model.borrow_mut();
                let cancelled = model
                    .active
                    .as_ref()
                    .is_some_and(|active| active.cancel.load(Ordering::Relaxed));
                if cancelled {
                    let _ = ready.send(false);
                    return;
                }
                if matches!(model.login, Login::Once(_)) {
                    model.login = Login::Ask;
                }
                model.status = "Opening the game".into();
                drop(model);
                self.show_page(Page::Opening);
                let _ = ready.send(true);
            }
            Event::Hide => self.hide(),
            Event::Done(_) => unreachable!(),
        }
    }

    fn finished(&self, result: Result<Outcome, SetupError>) {
        let mut model = self.model.borrow_mut();
        let cancelled = model
            .active
            .take()
            .is_some_and(|active| active.cancel.load(Ordering::Relaxed));
        let opened = matches!(model.page, Page::Opening);
        if (cancelled && !opened)
            || (self.quit_after_play && matches!(result, Ok(Outcome::Played(_))))
        {
            drop(model);
            if let Some(app) = self.window.application() {
                app.quit();
            }
            return;
        }
        model.progress = None;
        let page = match result {
            Ok(Outcome::Missing) => {
                drop(model);
                self.ask_folder("");
                return;
            }
            Ok(Outcome::Ready(root)) | Ok(Outcome::Played(root)) => {
                model.ready_root = Some(root);
                model.check_state = CheckState::Idle;
                model.step = if opened { Step::Finished } else { Step::Addons };
                if opened {
                    model.login = Login::Manual;
                }
                Page::Ready
            }
            Err(error) => {
                model.check_state = CheckState::Failed;
                model.status = "Setup needs attention".into();
                match error {
                    SetupError::Failure(message) => {
                        eprintln!("{message}");
                        Page::Failed(message)
                    }
                    SetupError::UpdateRequired(root, message) => {
                        model.ready_root = Some(root);
                        Page::UpdateRequired(message)
                    }
                }
            }
        };
        drop(model);
        self.present();
        self.show_page(page);
    }
}

#[allow(deprecated, reason = "GtkDialog supplies the response buttons")]
fn set_login_response_sensitive(dialog: &gtk::Dialog, sensitive: bool) {
    for response in [
        gtk::ResponseType::Cancel,
        gtk::ResponseType::Accept,
        gtk::ResponseType::Other(11),
    ] {
        if dialog.widget_for_response(response).is_some() {
            dialog.set_response_sensitive(response, sensitive);
        }
    }
}

fn startup_window(app: &gtk::Application, title: &str) -> gtk::ApplicationWindow {
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title(title)
        .decorated(false)
        .build();
    window.set_css_classes(&["ds-screen", "ds-startup"]);
    window
}

fn scrolled() -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build()
}

fn column(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

fn label(value: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(value)
        .wrap(true)
        .justify(gtk::Justification::Center)
        .build();
    label.set_css_classes(classes);
    label
}

fn choice(title: &str) -> gtk::Button {
    let button = gtk::Button::with_label(title);
    button.set_css_classes(&["ds-action", "launcher-action"]);
    button
}

fn play_card() -> (gtk::Button, gtk::Label) {
    let button = gtk::Button::builder().vexpand(true).build();
    button.add_css_class("launcher-play");
    button.update_property(&[
        gtk::accessible::Property::Label("Play"),
        gtk::accessible::Property::Description("WoW Forever runs on this device."),
    ]);
    let card = column(12);
    card.append(&label("Local", &["ds-title", "launcher-local-title"]));
    let illustration = gtk::DrawingArea::builder()
        .content_height(110)
        .vexpand(true)
        .build();
    illustration
        .set_draw_func(|_, cr, width, height| draw_device(cr, f64::from(width), f64::from(height)));
    card.append(&illustration);
    card.append(&label(
        "WoW Forever runs on this device.",
        &["ds-body", "launcher-detail"],
    ));
    card.append(&label("Play", &["ds-heading"]));
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&card));
    let glyph = label("A", &["launcher-accept"]);
    glyph.set_can_target(false);
    glyph.set_halign(gtk::Align::Start);
    glyph.set_valign(gtk::Align::Start);
    glyph.set_visible(false);
    overlay.add_overlay(&glyph);
    button.set_child(Some(&overlay));
    (button, glyph)
}

fn draw_device(cr: &gtk::cairo::Context, width: f64, height: f64) {
    use std::f64::consts::{FRAC_PI_2, TAU};
    let scale = (width / 116.0).min(height / 164.0).min(1.8);
    if scale <= 0.0 {
        return;
    }
    cr.translate(width / 2.0 - 52.0 * scale, height / 2.0 - 78.0 * scale);
    cr.scale(scale, scale);
    cr.set_line_width(4.0);
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    for y in [2.0, 83.0] {
        for (x, y, quadrant) in [
            (94.0, y + 8.0, -1.0),
            (94.0, y + 64.0, 0.0),
            (10.0, y + 64.0, 1.0),
            (10.0, y + 8.0, 2.0),
        ] {
            let angle = quadrant * FRAC_PI_2;
            cr.arc(x, y, 8.0, angle, angle + FRAC_PI_2);
        }
        cr.close_path();
        cr.set_source_rgba(1.0, 0.82, 0.0, 0.26);
        let _ = cr.fill_preserve();
        cr.set_source_rgb(1.0, 0.82, 0.0);
        let _ = cr.stroke();
    }
    cr.move_to(12.0, 119.0);
    cr.line_to(38.0, 119.0);
    cr.move_to(25.0, 106.0);
    cr.line_to(25.0, 132.0);
    let _ = cr.stroke();
    for (x, y) in [(72.0, 125.0), (85.0, 112.0)] {
        cr.arc(x, y, 4.3, 0.0, TAU);
        let _ = cr.fill();
    }
}

fn progress_fraction(message: &str) -> Option<f64> {
    static FRACTION: OnceLock<Regex> = OnceLock::new();
    let regex = FRACTION.get_or_init(|| Regex::new(r"(\d+)\s*(?:%|/\s*(\d+))").unwrap());
    let capture = regex.captures(message)?;
    let amount = capture[1].parse::<f64>().ok()?;
    let total = capture
        .get(2)
        .map_or(Some(100.0), |total| total.as_str().parse::<f64>().ok())?;
    (total > 0.0).then(|| (amount / total).min(1.0))
}

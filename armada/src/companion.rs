use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::{gdk, gio, glib, pango, prelude::*};
use serde_json::Value;

use crate::input_controls::{Action, HUD_CLOSE_TIME, InputControls};
use crate::keyboard::{Keyboard, compatibility_prefix};
use crate::layer_shell::LayerShell;
use crate::loading::{LoadingScene, Screen};
use crate::platform::{
    PadButton, monitor_index, pause_bottom_shell, require_bottom_display, watch_pad,
};
use crate::terrain::TerrainWorker;
use crate::theme::ArtTheme;
use crate::world::{LogObservation, WorldLog};

mod dashboard;

use dashboard::Dashboard;

const TITLE: &str = "DS Forever Companion";
const DISPLAY_MODES: [&str; 3] = ["upper", "lower", "windowed"];
const WAITING_MESSAGE: &str = "Waiting for the world.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    HomeMenu,
    Settings,
    Room(Room),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Room {
    key: &'static str,
    title: &'static str,
    symbol: &'static str,
    fields: &'static [&'static str],
}

const MAP: Room = Room {
    key: "map",
    title: "Map",
    symbol: "⌖",
    fields: &["map"],
};
const CHAT: Room = Room {
    key: "chat",
    title: "Chat",
    symbol: "☰",
    fields: &["chat"],
};
const CALENDAR: Room = Room {
    key: "calendar",
    title: "Calendar",
    symbol: "▦",
    fields: &["calendar"],
};
const LEFT_ROOMS: &[Room] = &[
    MAP,
    Room {
        key: "quests",
        title: "Quests",
        symbol: "!",
        fields: &["quests"],
    },
    Room {
        key: "spellbook",
        title: "Spellbook",
        symbol: "✦",
        fields: &["spellbook"],
    },
    Room {
        key: "talents",
        title: "Talents",
        symbol: "♧",
        fields: &["talents", "talentsel"],
    },
    Room {
        key: "professions",
        title: "Professions",
        symbol: "⚒",
        fields: &["professions", "recipes"],
    },
    Room {
        key: "groupfinder",
        title: "Group Finder",
        symbol: "♟",
        fields: &["groupfinder", "groupcatalogue"],
    },
];
const RIGHT_ROOMS: &[Room] = &[
    Room {
        key: "character",
        title: "Character",
        symbol: "♙",
        fields: &["character", "player", "equipped", "bags", "map", "pvp"],
    },
    Room {
        key: "bags",
        title: "Bags",
        symbol: "▣",
        fields: &["bags"],
    },
    Room {
        key: "controller",
        title: "Controller",
        symbol: "✥",
        fields: &["actionbar", "padmap", "partycfg", "sradial", "castbar"],
    },
    Room {
        key: "social",
        title: "Social",
        symbol: "☷",
        fields: &["social"],
    },
    Room {
        key: "macros",
        title: "Macros",
        symbol: "?",
        fields: &["macros"],
    },
];

pub fn run(
    flavor: PathBuf,
    display: Option<String>,
    assets: PathBuf,
    game_controls: bool,
) -> glib::ExitCode {
    let gaming_mode = display.as_deref() == Some("gaming-mode");
    if gaming_mode && let Err(error) = require_bottom_display() {
        eprintln!("DS Forever Companion could not start: {error}");
        return glib::ExitCode::FAILURE;
    }
    if gtk::init().is_err() {
        eprintln!("DS Forever Companion could not start: GTK could not connect to a display.");
        return glib::ExitCode::FAILURE;
    }
    if gaming_mode && let Err(error) = pause_bottom_shell() {
        eprintln!("DS Forever Companion could not start: {error}");
        return glib::ExitCode::FAILURE;
    }
    let application = gtk::Application::builder()
        .application_id("org.dsforever.Companion")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let session = Rc::new(RefCell::new(None::<Session>));

    let active_session = session.clone();
    application.connect_activate(move |app| {
        if let Some(current) = active_session.borrow().as_ref() {
            current.surface.present();
            return;
        }
        let Some(gdk_display) = gdk::Display::default() else {
            eprintln!("DS Forever Companion could not start: no GTK display.");
            return;
        };
        let css = install_style(&gdk_display, &assets);
        let settings = gtk::DropDown::from_strings(&["Upper display", "Lower display", "Windowed"]);
        let display = display.as_deref().unwrap_or("lower");
        let selected = DISPLAY_MODES
            .iter()
            .position(|mode| *mode == display)
            .unwrap_or(1);
        settings.set_selected(selected as u32);

        let view = View::new(
            &settings,
            flavor.join("Logs/General.log"),
            &assets,
            game_controls,
            gaming_mode,
        );
        let art_theme = ArtTheme::new();
        art_theme.install(&gdk_display);
        let pack = std::env::var_os("DSF_ART_DIR").map(PathBuf::from);
        art_theme.apply(pack.as_deref(), &view.root.pango_context());
        let monitors = gdk_display.monitors();
        let surface = Rc::new(Surface {
            app: app.downgrade(),
            view: view.clone(),
            monitors: monitors.clone(),
            layer_shell: (game_controls && !gaming_mode)
                .then(|| LayerShell::open(&assets))
                .flatten(),
            window: RefCell::new(None),
        });
        let weak_surface = Rc::downgrade(&surface);
        settings.connect_selected_notify(move |_| {
            if let Some(surface) = weak_surface.upgrade() {
                surface.place();
            }
        });
        let weak_surface = Rc::downgrade(&surface);
        let monitor_changed = monitors.connect_items_changed(move |_, _, _, _| {
            if let Some(surface) = weak_surface.upgrade() {
                surface.place();
            }
        });
        surface.place();
        view.refresh();
        let timer = glib::timeout_add_local(Duration::from_millis(150), move || {
            view.refresh();
            glib::ControlFlow::Continue
        });
        *active_session.borrow_mut() = Some(Session {
            timer,
            monitors,
            monitor_changed,
            gdk_display,
            css,
            art_theme,
            surface,
        });
    });
    let removed_session = session.clone();
    application.connect_window_removed(move |_, removed| {
        let is_current = removed_session.borrow().as_ref().is_some_and(|current| {
            current
                .surface
                .window
                .borrow()
                .as_ref()
                .is_some_and(|window| window.upcast_ref::<gtk::Window>() == removed)
        });
        if is_current && let Some(session) = removed_session.borrow_mut().take() {
            session.stop();
        }
    });
    application.connect_shutdown(move |_| {
        if let Some(session) = session.borrow_mut().take() {
            session.stop();
        }
    });
    let app = application.downgrade();
    let terminate = glib::unix_signal_add_local(libc::SIGTERM, move || {
        if let Some(app) = app.upgrade() {
            if let Some(window) = app.windows().first() {
                window.close();
            } else {
                app.quit();
            }
        }
        glib::ControlFlow::Continue
    });
    let code = application.run_with_args::<&str>(&[]);
    terminate.remove();
    code
}

struct Session {
    timer: glib::SourceId,
    monitors: gio::ListModel,
    monitor_changed: glib::SignalHandlerId,
    gdk_display: gdk::Display,
    css: gtk::CssProvider,
    art_theme: ArtTheme,
    surface: Rc<Surface>,
}

impl Session {
    fn stop(self) {
        self.timer.remove();
        self.monitors.disconnect(self.monitor_changed);
        gtk::style_context_remove_provider_for_display(&self.gdk_display, &self.css);
        self.art_theme.uninstall(&self.gdk_display);
    }
}

struct Surface {
    app: glib::WeakRef<gtk::Application>,
    view: Rc<View>,
    monitors: gio::ListModel,
    layer_shell: Option<LayerShell>,
    window: RefCell<Option<gtk::ApplicationWindow>>,
}

impl Surface {
    fn place(&self) {
        if self.view.closing_at.get().is_some() {
            return;
        }
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let available: Vec<_> = (0..self.monitors.n_items())
            .filter_map(|index| self.monitors.item(index)?.downcast::<gdk::Monitor>().ok())
            .collect();
        if let Some(row) = self.view.display.parent() {
            row.set_visible(!self.view.gaming_mode && available.len() > 1);
        }
        let rectangles: Vec<_> = available.iter().map(gdk::Monitor::geometry).collect();
        let mode = DISPLAY_MODES
            .get(self.view.display.selected() as usize)
            .copied()
            .unwrap_or("lower");
        let monitor = monitor_index(&rectangles, mode).map(|index| &available[index]);
        let use_layer = monitor.is_some() && self.layer_shell.is_some();
        let previous = self.window.borrow().clone();
        let window = if let Some(window) = previous
            .as_ref()
            .filter(|_| use_layer == self.view.layered.get())
        {
            window.clone()
        } else {
            let window = gtk::ApplicationWindow::builder()
                .application(&app)
                .title(TITLE)
                .default_width(760)
                .default_height(662)
                .build();
            window.add_css_class("ds-screen");
            if let Some(layer) = self.layer_shell.as_ref().filter(|_| use_layer) {
                layer.initialize(&window);
            }
            if let Some(previous) = previous {
                previous.set_child(gtk::Widget::NONE);
                self.window.replace(Some(window.clone()));
                previous.destroy();
            } else {
                self.window.replace(Some(window.clone()));
            }
            self.view.layered.set(use_layer);
            self.view.attach(&window);
            window
        };

        if let (Some(layer), Some(monitor)) = (self.layer_shell.as_ref(), monitor) {
            layer.place(&window, monitor);
            window.set_visible(true);
        } else {
            if self.view.gaming_mode {
                window.fullscreen();
            } else if let Some(monitor) = monitor {
                window.fullscreen_on_monitor(monitor);
            } else {
                window.unfullscreen();
            }
            if !window.is_visible() {
                window.present();
            }
        }
    }

    fn present(&self) {
        if !self.view.layered.get()
            && self.view.closing_at.get().is_none()
            && let Some(window) = self.window.borrow().as_ref()
        {
            window.present();
        }
    }
}

struct View {
    log: RefCell<WorldLog>,
    root: gtk::Overlay,
    page: Cell<Page>,
    in_world: Cell<bool>,
    assets: PathBuf,
    body: gtk::Stack,
    dashboard: Dashboard,
    waiting_status: gtk::Label,
    keyboard: Rc<Keyboard>,
    menu_button: gtk::Button,
    settings: gtk::Box,
    connection: gtk::Label,
    home_menu: gtk::Box,
    navigation: gtk::Box,
    nav_buttons: Vec<(Page, gtk::Button)>,
    room_body: gtk::Box,
    room_back: gtk::Button,
    room_fields: RefCell<Vec<Value>>,
    map: crate::rooms::MapRoom,
    controls: RefCell<Option<InputControls>>,
    controls_status: gtk::Label,
    closing_at: Cell<Option<Instant>>,
    display: gtk::DropDown,
    gaming_mode: bool,
    layered: Cell<bool>,
}

impl View {
    fn new(
        display_selector: &gtk::DropDown,
        path: PathBuf,
        assets: &Path,
        game_controls: bool,
        gaming_mode: bool,
    ) -> Rc<Self> {
        let overlay = gtk::Overlay::new();
        overlay.add_css_class("companion-home");
        overlay.add_css_class("native-companion");
        let main = column(0);
        overlay.set_child(Some(&main));

        let body = gtk::Stack::builder()
            .vexpand(true)
            .hexpand(true)
            .hhomogeneous(false)
            .vhomogeneous(false)
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(160)
            .build();
        main.append(&body);

        let intro = gtk::Overlay::new();
        let loading = LoadingScene::new(assets);
        let game_art = std::env::var_os("DSF_ART_DIR").map(PathBuf::from);
        loading.set_art(game_art.as_deref());
        intro.set_child(Some(&loading.widget(Screen::Single)));
        let waiting_strip = gtk::Box::builder()
            .spacing(12)
            .halign(gtk::Align::Fill)
            .valign(gtk::Align::End)
            .margin_start(25)
            .margin_end(25)
            .margin_bottom(25)
            .build();
        waiting_strip.add_css_class("companion-waiting-strip");
        let menu_button = button("Menu", "ds-action");
        waiting_strip.append(&menu_button);
        let waiting_status = label(WAITING_MESSAGE);
        waiting_status.set_xalign(0.5);
        waiting_status.set_hexpand(true);
        waiting_status.set_ellipsize(pango::EllipsizeMode::End);
        waiting_status.add_css_class("home-waiting-status");
        waiting_strip.append(&waiting_status);
        let keyboard_button = button("Keyboard", "ds-action");
        keyboard_button.set_tooltip_text(Some("Open the DS Forever keyboard"));
        waiting_strip.append(&keyboard_button);
        intro.add_overlay(&waiting_strip);
        let flavor = path
            .parent()
            .and_then(Path::parent)
            .unwrap_or(Path::new("."));
        let keyboard = Keyboard::new(flavor.to_owned(), assets, game_controls);
        let terrain = if assets.join("harvest/dsf-casc-read").is_file() {
            TerrainWorker::start(flavor.parent().unwrap_or(flavor), assets)
                .ok()
                .map(Rc::new)
        } else {
            None
        };
        let controls = game_controls.then(|| {
            InputControls::open(
                flavor,
                &compatibility_prefix(),
                &assets.join("touch/post.exe"),
            )
        });
        intro.add_overlay(keyboard.widget());
        body.add_named(&intro, Some("waiting"));

        let dashboard = Dashboard::new(assets, terrain.clone());
        body.add_named(&dashboard.root, Some("world"));

        let room_page = column(0);
        room_page.add_css_class("companion-room");
        let room_body = column(0);
        room_body.set_vexpand(true);
        room_page.append(&room_body);
        let room_back = button("Back to Home", "home-rail");
        room_back.set_halign(gtk::Align::End);
        room_back.set_margin_top(8);
        room_back.set_margin_bottom(10);
        room_back.set_margin_end(12);
        room_page.append(&room_back);
        body.add_named(&room_page, Some("room"));

        let settings = menu_panel("Settings");
        let connection = label("");
        connection.set_wrap(true);
        connection.set_wrap_mode(pango::WrapMode::WordChar);
        connection.add_css_class("ds-muted");
        connection.set_tooltip_text(Some(&path.to_string_lossy()));
        settings.append(&label("Game connection"));
        settings.append(&connection);
        let selector_row = column(5);
        selector_row.append(&label("Companion display"));
        selector_row.append(display_selector);
        settings.append(&selector_row);
        let compact = gtk::CheckButton::with_label("Thin controller row");
        settings.append(&compact);
        let quest_dock = gtk::CheckButton::with_label("Focused quest above chat");
        settings.append(&quest_dock);
        let controls_status = label("");
        controls_status.set_wrap(true);
        let mut frame_controls = Vec::new();
        if let Some(controls) = &controls {
            settings.append(&label("Game frames"));
            if let Err(error) = controls {
                controls_status.set_label(&error.to_string());
            } else {
                let frame_buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                for (name, action) in [
                    ("Show player frame", Action::ShowPlayer),
                    ("Hide player frame", Action::HidePlayer),
                    ("Show target frame", Action::ShowTarget),
                    ("Hide target frame", Action::HideTarget),
                ] {
                    let control = button(name, "home-rail");
                    frame_buttons.append(&control);
                    frame_controls.push((control, action));
                }
                settings.append(&frame_buttons);
            }
            settings.append(&controls_status);
        }
        let settings_actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let settings_back = button("Back to Home", "home-rail");
        settings_actions.append(&settings_back);
        let close = button("Close companion", "home-rail");
        close.set_halign(gtk::Align::End);
        close.set_hexpand(true);
        settings_actions.append(&close);
        settings.append(&settings_actions);
        overlay.add_overlay(&settings);

        let home_menu = menu_panel("Home");
        let home_grid = gtk::Grid::builder()
            .column_spacing(8)
            .row_spacing(8)
            .column_homogeneous(true)
            .build();
        let home_rooms: Vec<_> = LEFT_ROOMS
            .iter()
            .chain(RIGHT_ROOMS)
            .copied()
            .chain([CHAT, CALENDAR])
            .collect();
        let mut home_links = Vec::new();
        for (index, room) in home_rooms.into_iter().enumerate() {
            let route = button(room.title, "home-rail");
            home_grid.attach(&route, (index % 3) as i32, (index / 3) as i32, 1, 1);
            home_links.push((Page::Room(room), route));
        }
        home_menu.append(&home_grid);
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let resume = button("Resume", "home-rail");
        let home_settings = button("Settings", "home-rail");
        footer.append(&resume);
        footer.append(&home_settings);
        home_menu.append(&footer);
        overlay.add_overlay(&home_menu);

        let navigation = gtk::Box::builder().spacing(2).homogeneous(true).build();
        navigation.add_css_class("companion-strip");
        let mut nav_buttons = Vec::new();
        for room in LEFT_ROOMS {
            let item = icon_button(assets, room.title, room.key, room.symbol, 24);
            navigation.append(&item);
            nav_buttons.push((Page::Room(*room), item));
        }
        let home = icon_button(assets, "Home", "home", "◈", 42);
        home.add_css_class("companion-strip-home");
        navigation.append(&home);
        nav_buttons.push((Page::Home, home));
        for room in RIGHT_ROOMS {
            let item = icon_button(assets, room.title, room.key, room.symbol, 24);
            navigation.append(&item);
            nav_buttons.push((Page::Room(*room), item));
        }
        let settings_button = icon_button(assets, "Settings", "settings", "⚙", 24);
        navigation.append(&settings_button);
        nav_buttons.push((Page::Settings, settings_button));
        main.append(&navigation);

        let view = Rc::new(Self {
            log: RefCell::new(WorldLog::new(path)),
            root: overlay,
            page: Cell::new(Page::Home),
            in_world: Cell::new(false),
            assets: assets.to_owned(),
            body,
            dashboard,
            waiting_status,
            keyboard,
            menu_button,
            settings,
            connection,
            home_menu,
            navigation,
            nav_buttons,
            room_body,
            room_back,
            room_fields: RefCell::default(),
            map: crate::rooms::MapRoom::new(terrain),
            controls: RefCell::new(controls.and_then(Result::ok)),
            controls_status,
            closing_at: Cell::new(None),
            display: display_selector.clone(),
            gaming_mode,
            layered: Cell::new(false),
        });
        for (control, action) in frame_controls {
            connect(&control, &view, move |view| {
                if !view.in_world.get() {
                    return;
                }
                if let Some(controls) = view.controls.borrow_mut().as_mut() {
                    let message = match controls.press(action) {
                        Ok(()) => "Sending request…".into(),
                        Err(error) => error.to_string(),
                    };
                    view.controls_status.set_label(&message);
                }
            });
        }
        view.sync_page();
        for (page, control) in &view.nav_buttons {
            let page = *page;
            connect(control, &view, move |view| view.pick(page));
        }
        for (page, control) in home_links {
            connect(&control, &view, move |view| view.show(page));
        }
        connect(&view.menu_button, &view, |view| view.pick(Page::Settings));
        connect(&keyboard_button, &view, |view| {
            view.show(Page::Home);
            view.keyboard.toggle();
        });
        connect(&view.room_back, &view, |view| view.show(Page::Home));
        connect(&settings_back, &view, |view| view.show(Page::Home));
        connect(&resume, &view, |view| view.show(Page::Home));
        connect(&home_settings, &view, |view| view.show(Page::Settings));
        connect(&view.dashboard.zone, &view, |view| {
            view.show(Page::Room(MAP))
        });
        connect(&view.dashboard.calendar, &view, |view| {
            view.show(Page::Room(CALENDAR))
        });
        connect(&view.dashboard.chat_link, &view, |view| {
            view.show(Page::Room(CHAT))
        });
        let weak_view = Rc::downgrade(&view);
        compact.connect_toggled(move |checkbox| {
            if let Some(view) = weak_view.upgrade() {
                view.dashboard.set_compact(checkbox.is_active());
            }
        });
        let weak_view = Rc::downgrade(&view);
        quest_dock.connect_toggled(move |checkbox| {
            if let Some(view) = weak_view.upgrade() {
                view.dashboard.dock_quest(checkbox.is_active());
            }
        });
        close.connect_clicked(move |button| {
            if let Some(window) = button.root().and_downcast::<gtk::ApplicationWindow>() {
                window.close();
            }
        });
        view
    }

    fn attach(self: &Rc<Self>, window: &gtk::ApplicationWindow) {
        window.set_child(Some(&self.root));
        if !self.gaming_mode && !self.layered.get() {
            let view = Rc::downgrade(self);
            let weak_window = window.downgrade();
            watch_pad(window, move |button| {
                if let (Some(window), Some(view)) = (weak_window.upgrade(), view.upgrade()) {
                    view.pad(&window, button);
                }
            });
        }
        let keys = gtk::EventControllerKey::new();
        let weak_view = Rc::downgrade(self);
        let weak_window = window.downgrade();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            if let (Some(view), Some(window)) = (weak_view.upgrade(), weak_window.upgrade()) {
                return view.key(&window, key, modifiers);
            }
            glib::Propagation::Proceed
        });
        window.add_controller(keys);
        let weak_view = Rc::downgrade(self);
        window.connect_close_request(move |window| {
            if let Some(view) = weak_view.upgrade() {
                view.keyboard.close();
                dismiss_popovers(view.room_body.upcast_ref());
                if let Some(controls) = view.controls.borrow_mut().as_mut()
                    && !controls.sync_hud(false)
                {
                    if view.closing_at.get().is_none() {
                        view.closing_at.set(Some(Instant::now() + HUD_CLOSE_TIME));
                        window.set_visible(false);
                    }
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
    }

    fn refresh(&self) {
        self.keyboard.refresh();
        let (changed, in_world) = {
            let mut log = self.log.borrow_mut();
            let mut controls = self.controls.borrow_mut();
            let changed = if let Some(controls) = controls.as_mut() {
                log.poll_with(|event| match event {
                    LogObservation::Restart => controls.reset_log(),
                    LogObservation::Invalidated => controls.invalidate_log(),
                    LogObservation::Document(doc, line) => controls.observe(doc, line),
                })
            } else {
                log.poll()
            };
            set_text(&self.connection, &log.status);
            if self.waiting_status.tooltip_text().as_deref() != Some(&log.status) {
                self.waiting_status.set_tooltip_text(Some(&log.status));
            }
            (changed, log.world.in_world)
        };
        if let Some(controls) = self.controls.borrow_mut().as_mut() {
            let window = self.body.root().and_downcast::<gtk::ApplicationWindow>();
            if let Some(deadline) = self.closing_at.get() {
                if (controls.sync_hud(false) || Instant::now() >= deadline)
                    && let Some(window) = window
                {
                    window.destroy();
                }
                return;
            }
            if let Some(result) = controls.take_press_result() {
                match result {
                    Ok(()) => self
                        .controls_status
                        .set_label("Request sent. Check the game’s player or target frame."),
                    Err(error) => self.controls_status.set_label(&error.to_string()),
                }
            }
            let lower_fullscreen = self.display.selected() == 1
                && window.is_some_and(|window| {
                    let monitors = gtk::prelude::WidgetExt::display(&window).monitors();
                    (self.gaming_mode || monitors.n_items() > 1)
                        && (self.layered.get() || window.is_fullscreen())
                        && !window.is_suspended()
                });
            let log = self.log.borrow();
            controls.sync_hud(
                lower_fullscreen && in_world && self.dashboard.live_hud(&log.world.fields),
            );
        }
        let changed_world = self.in_world.replace(in_world) != in_world;
        if changed_world {
            self.keyboard.close();
            self.show(Page::Home);
        }
        if in_world {
            self.dashboard.update_clock();
        }
        if changed_world || (in_world && changed) {
            let log = self.log.borrow();
            self.dashboard.update(&log.world.fields);
            if let Page::Room(room) = self.page.get() {
                self.update_room(room, &log.world.fields, false);
            }
        }
    }

    fn pick(&self, requested: Page) {
        let current = self.page.get();
        let page = match (current, requested) {
            (Page::Home, Page::Home) if self.in_world.get() => Page::HomeMenu,
            (_, requested) if current == requested => Page::Home,
            (_, requested) => requested,
        };
        self.show(page);
    }

    fn show(&self, requested: Page) {
        let page = if !self.in_world.get() && requested != Page::Settings {
            Page::Home
        } else {
            requested
        };
        let previous = self.page.replace(page);
        if previous != page {
            if previous == Page::Room(MAP) {
                self.map.update(&Value::Null);
            }
            self.keyboard.close();
            if let Page::Room(room) = page {
                self.update_room(room, &self.log.borrow().world.fields, true);
            } else {
                dismiss_popovers(self.room_body.upcast_ref());
                clear(&self.room_body);
                self.room_fields.borrow_mut().clear();
            }
        }
        self.sync_page();
        if previous != page {
            match page {
                Page::Room(_) => self.room_back.grab_focus(),
                Page::HomeMenu => self.home_menu.child_focus(gtk::DirectionType::TabForward),
                Page::Settings => self.settings.child_focus(gtk::DirectionType::TabForward),
                Page::Home if self.in_world.get() => self.dashboard.zone.grab_focus(),
                Page::Home => self.menu_button.grab_focus(),
            };
        }
    }

    fn sync_page(&self) {
        let in_world = self.in_world.get();
        let page = self.page.get();
        self.settings.set_visible(page == Page::Settings);
        self.home_menu.set_visible(page == Page::HomeMenu);
        self.navigation.set_visible(in_world);
        self.menu_button.set_label(if page == Page::Settings {
            "Close Menu"
        } else {
            "Menu"
        });
        self.body.set_visible_child_name(match page {
            Page::Room(_) => "room",
            _ if in_world => "world",
            _ => "waiting",
        });
        for (route, button) in &self.nav_buttons {
            let active = *route == page || (page == Page::HomeMenu && *route == Page::Home);
            if active {
                button.add_css_class("active-room");
            } else {
                button.remove_css_class("active-room");
            }
        }
    }

    fn update_room(&self, room: Room, fields: &Value, opened: bool) {
        let mut previous = self.room_fields.borrow_mut();
        if !opened
            && previous
                .iter()
                .eq(room.fields.iter().map(|key| &fields[*key]))
        {
            return;
        }
        *previous = room.fields.iter().map(|key| fields[*key].clone()).collect();
        if room == MAP {
            self.map.update(&fields["map"]);
            if opened {
                dismiss_popovers(self.room_body.upcast_ref());
                clear(&self.room_body);
                self.room_body.append(&self.map.root);
            }
            return;
        }
        let pane = crate::rooms::render(room.key, fields, &self.assets);
        pane.set_vexpand(true);
        dismiss_popovers(self.room_body.upcast_ref());
        clear(&self.room_body);
        self.room_body.append(&pane);
    }

    fn back(&self) -> bool {
        if self.keyboard.close() || dismiss_popovers(self.room_body.upcast_ref()) {
            return true;
        }
        if self.page.get() == Page::Home {
            return false;
        }
        self.show(Page::Home);
        true
    }

    fn key(
        &self,
        window: &gtk::ApplicationWindow,
        key: gdk::Key,
        modifiers: gdk::ModifierType,
    ) -> glib::Propagation {
        let handled = match key {
            gdk::Key::Escape => self.back(),
            gdk::Key::BackSpace
                if !gtk::prelude::GtkWindowExt::focus(window)
                    .is_some_and(|widget| widget.is::<gtk::Editable>()) =>
            {
                self.back()
            }
            _ if self.in_world.get() && modifiers.contains(gdk::ModifierType::ALT_MASK) => {
                let page = match key {
                    gdk::Key::Left => Page::Room(CHAT),
                    gdk::Key::Right => Page::Room(MAP),
                    gdk::Key::Down => Page::Home,
                    _ => return glib::Propagation::Proceed,
                };
                if page == Page::Home {
                    self.show(page);
                } else {
                    self.pick(page);
                }
                true
            }
            _ => false,
        };
        handled.into()
    }

    fn pad(&self, window: &gtk::ApplicationWindow, button: PadButton) {
        match button {
            PadButton::Back => {
                self.back();
            }
            PadButton::Accept => {
                if let Some(focused) = gtk::prelude::GtkWindowExt::focus(window) {
                    focused.activate();
                }
            }
            direction => {
                let previous = matches!(direction, PadButton::Up | PadButton::Left);
                window.set_focus_visible(true);
                window.child_focus(if previous {
                    gtk::DirectionType::TabBackward
                } else {
                    gtk::DirectionType::TabForward
                });
            }
        }
    }
}

fn connect(button: &gtk::Button, view: &Rc<View>, action: impl Fn(&View) + 'static) {
    let weak = Rc::downgrade(view);
    button.connect_clicked(move |_| {
        if let Some(view) = weak.upgrade() {
            action(&view);
        }
    });
}

fn menu_panel(title: &str) -> gtk::Box {
    let panel = column(12);
    panel.add_css_class("companion-menu");
    panel.set_halign(gtk::Align::Center);
    panel.set_valign(gtk::Align::Center);
    let title = label(title);
    title.add_css_class("ds-heading");
    panel.append(&title);
    panel
}

fn column(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

fn button(text: &str, style: &str) -> gtk::Button {
    let button = gtk::Button::with_label(text);
    button.add_css_class(style);
    button
}

fn icon_button(assets: &Path, name: &str, key: &str, symbol: &str, size: i32) -> gtk::Button {
    let button = button(symbol, "companion-icon");
    button.set_tooltip_text(Some(name));
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    let art = art_file(assets, &format!("ricon_{key}.png"))
        .or_else(|| art_file(assets, &format!("icon_{key}.png")))
        .and_then(|file| gdk::Texture::from_file(&gio::File::for_path(file)).ok())
        .or_else(|| {
            (key == "home")
                .then(|| {
                    gdk::Texture::from_bytes(&glib::Bytes::from_static(include_bytes!(
                        "../art/home_swirl.png"
                    )))
                    .ok()
                })
                .flatten()
        });
    if let Some(texture) = art {
        let icon = gtk::Image::from_paintable(Some(&texture));
        icon.set_pixel_size(size);
        button.set_child(Some(&icon));
    }
    button
}

fn art_file(assets: &Path, name: &str) -> Option<PathBuf> {
    std::env::var_os("DSF_ART_DIR")
        .map(PathBuf::from)
        .into_iter()
        .chain([assets.to_owned()])
        .map(|root| root.join("ui/kit").join(name))
        .find(|file| file.is_file())
}

fn install_style(display: &gdk::Display, assets: &Path) -> gtk::CssProvider {
    let theme = include_str!("../theme.css").replacen("@import url(\"companion.css\");", "", 1);
    let companion =
        include_str!("../companion.css").replacen("@import url(\"settings-chat.css\");", "", 1);
    let settings = include_str!("../settings-chat.css");
    let native = include_str!("companion/native.css");
    let mut css = format!("{settings}\n{companion}\n{theme}\n{native}");
    if let Some(file) = art_file(assets, "zone_band.png") {
        let uri = gio::File::for_path(file).uri();
        css.push_str(&format!(
            "\n.native-companion .home-dashboard button.home-zone {{ background-image: url(\"{uri}\"); background-size: 100% 100%; }}"
        ));
    }
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&css);
    gtk::style_context_add_provider_for_display(
        display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    provider
}

fn label(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).build()
}

fn set_text(label: &gtk::Label, text: &str) {
    if label.text() != text {
        label.set_text(text);
    }
}

fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

fn dismiss_popovers(container: &gtk::Widget) -> bool {
    if let Some(popover) = container.downcast_ref::<gtk::Popover>()
        && popover.is_visible()
    {
        popover.popdown();
        return true;
    }
    let mut children = container.first_child();
    let mut dismissed = false;
    while let Some(child) = children {
        children = child.next_sibling();
        dismissed |= dismiss_popovers(&child);
    }
    dismissed
}

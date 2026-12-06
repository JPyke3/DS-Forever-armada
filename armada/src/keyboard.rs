use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;

use crate::platform::touch::{GameKeys, TouchKey};

const LETTERS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm"];
const SYMBOLS: [&str; 4] = ["1234567890", "!@#$%^&*()", "-_=+[]{}\\'", "`~\"/:;<|"];

#[derive(Clone, Copy, Default)]
enum Shift {
    #[default]
    Off,
    Once,
    Locked,
}

pub struct Keyboard {
    panel: gtk::Revealer,
    keys: gtk::Box,
    status: gtk::Label,
    transport: RefCell<Option<GameKeys>>,
    flavor: PathBuf,
    prefix: PathBuf,
    helper: PathBuf,
    enabled: bool,
    symbols: Cell<bool>,
    shift: Cell<Shift>,
}

impl Keyboard {
    pub fn new(flavor: PathBuf, assets: &Path, enabled: bool) -> Rc<Self> {
        let panel = gtk::Revealer::builder()
            .halign(gtk::Align::Fill)
            .valign(gtk::Align::End)
            .transition_type(gtk::RevealerTransitionType::SlideUp)
            .build();
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 8);
        frame.add_css_class("ds-menu");
        frame.set_margin_bottom(61);
        frame.set_margin_start(20);
        frame.set_margin_end(20);
        for style in ["ds-panel", "companion-room"] {
            frame.add_css_class(style);
        }
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let status = gtk::Label::builder()
            .wrap(true)
            .hexpand(true)
            .xalign(0.)
            .build();
        header.append(&status);
        let close = button("Close keyboard");
        header.append(&close);
        frame.append(&header);
        let keys = gtk::Box::new(gtk::Orientation::Vertical, 6);
        frame.append(&keys);
        panel.set_child(Some(&frame));

        let keyboard = Rc::new(Self {
            panel,
            keys,
            status,
            transport: RefCell::new(None),
            flavor,
            prefix: compatibility_prefix(),
            helper: assets.join("touch/post.exe"),
            enabled,
            symbols: Cell::new(false),
            shift: Cell::new(Shift::Off),
        });
        let weak = Rc::downgrade(&keyboard);
        close.connect_clicked(move |_| {
            if let Some(keyboard) = weak.upgrade() {
                keyboard.close();
            }
        });
        keyboard
    }

    pub fn widget(&self) -> &gtk::Revealer {
        &self.panel
    }

    pub fn toggle(self: &Rc<Self>) {
        if self.close() {
            return;
        }
        self.panel.set_reveal_child(true);
        if !self.helper.is_file() {
            self.status
                .set_label("This build does not include the WoW keyboard transport.");
            return;
        }
        if self.enabled {
            match GameKeys::open(&self.flavor, &self.prefix, &self.helper) {
                Ok(transport) => {
                    self.transport.replace(Some(transport));
                    self.status.set_label("WoW keyboard");
                }
                Err(_) => self.status.set_label("Could not open the WoW keyboard."),
            }
        } else {
            self.status
                .set_label("Start WoW from DS Forever to send keys to the game.");
        }
        self.symbols.set(false);
        self.shift.set(Shift::Off);
        self.draw();
    }

    pub fn close(&self) -> bool {
        let open = self.panel.reveals_child();
        self.panel.set_reveal_child(false);
        self.transport.take();
        open
    }

    pub fn refresh(&self) {
        if let Some(error) = self
            .transport
            .borrow()
            .as_ref()
            .and_then(GameKeys::take_error)
        {
            self.status.set_label(error);
        }
    }

    fn draw(self: &Rc<Self>) {
        while let Some(child) = self.keys.first_child() {
            self.keys.remove(&child);
        }
        let symbols = self.symbols.get();
        let rows = if symbols { SYMBOLS } else { LETTERS };
        for (index, row) in rows.into_iter().enumerate() {
            let keys = gtk::Box::new(gtk::Orientation::Horizontal, 5);
            keys.set_homogeneous(true);
            if index == 3 && !symbols {
                let label = match self.shift.get() {
                    Shift::Off => "Shift",
                    Shift::Once => "Shift ↑",
                    Shift::Locked => "Caps lock",
                };
                keys.append(&self.key(label, |keyboard| {
                    keyboard.shift.set(match keyboard.shift.get() {
                        Shift::Off => Shift::Once,
                        Shift::Once => Shift::Locked,
                        Shift::Locked => Shift::Off,
                    });
                    keyboard.draw();
                }));
            }
            for ch in row.chars() {
                keys.append(&self.letter(ch));
            }
            if index == 3 {
                keys.append(&self.key("⌫", |keyboard| keyboard.send(TouchKey::Backspace)));
            }
            self.keys.append(&keys);
        }

        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 5);
        actions.set_homogeneous(true);
        actions.append(&self.key(if symbols { "ABC" } else { "#+=" }, |keyboard| {
            keyboard.symbols.set(!keyboard.symbols.get());
            keyboard.draw();
        }));
        actions.append(&self.key("Tab", |keyboard| keyboard.send(TouchKey::Tab)));
        for ch in if symbols { "?> ." } else { ", ." }.chars() {
            actions.append(&self.letter(ch));
        }
        actions.append(&self.key("Enter", |keyboard| keyboard.send(TouchKey::Enter)));
        self.keys.append(&actions);
    }

    fn letter(self: &Rc<Self>, ch: char) -> gtk::Button {
        let shifted = match self.shift.get() {
            Shift::Off => ch,
            Shift::Once | Shift::Locked => ch.to_ascii_uppercase(),
        };
        let label = if ch == ' ' {
            "Space".into()
        } else {
            shifted.to_string()
        };
        self.key(&label, move |keyboard| {
            keyboard.send(TouchKey::Character(shifted));
            if matches!(keyboard.shift.get(), Shift::Once) && ch != ' ' {
                keyboard.shift.set(Shift::Off);
                keyboard.draw();
            }
        })
    }

    fn key(self: &Rc<Self>, label: &str, action: impl Fn(&Rc<Self>) + 'static) -> gtk::Button {
        let button = button(label);
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(keyboard) = weak.upgrade() {
                action(&keyboard);
            }
        });
        button
    }

    fn send(&self, key: TouchKey) {
        if let Some(transport) = self.transport.borrow().as_ref() {
            match transport.send(key) {
                Ok(()) => self.status.set_label("WoW keyboard"),
                Err(message) => self.status.set_label(message),
            }
        }
    }
}

fn button(label: &str) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    button.add_css_class("ds-action");
    button
}

pub fn compatibility_prefix() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| gtk::glib::home_dir().join(".local/share"))
        .join("ds-forever-armada/compatdata")
}

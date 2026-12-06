use std::path::{Path, PathBuf};

use iced::widget::{Column, Row, button, text};
use iced::{Element, Fill};

use crate::companion::focus;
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

#[derive(Clone, Copy, Debug)]
pub(crate) enum Message {
    Close,
    Shift,
    Symbols,
    Character(char),
    Backspace,
    Tab,
    Enter,
}

pub struct Keyboard {
    transport: Option<GameKeys>,
    flavor: PathBuf,
    prefix: PathBuf,
    helper: PathBuf,
    enabled: bool,
    open: bool,
    symbols: bool,
    shift: Shift,
    status: &'static str,
}

impl Keyboard {
    pub fn new(flavor: PathBuf, assets: &Path, enabled: bool) -> Self {
        Self {
            transport: None,
            flavor,
            prefix: compatibility_prefix(),
            helper: assets.join("touch/post.exe"),
            enabled,
            open: false,
            symbols: false,
            shift: Shift::Off,
            status: "",
        }
    }

    pub fn toggle(&mut self) {
        if self.close() {
            return;
        }
        self.open = true;
        self.symbols = false;
        self.shift = Shift::Off;
        self.status = if !self.helper.is_file() {
            "This build does not include the WoW keyboard transport."
        } else if !self.enabled {
            "Start WoW from DS Forever to send keys to the game."
        } else {
            match GameKeys::open(&self.flavor, &self.prefix, &self.helper) {
                Ok(transport) => {
                    self.transport = Some(transport);
                    "WoW keyboard"
                }
                Err(_) => "Could not open the WoW keyboard.",
            }
        };
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    pub fn close(&mut self) -> bool {
        self.transport = None;
        std::mem::take(&mut self.open)
    }

    pub fn refresh(&mut self) {
        if let Some(error) = self.transport.as_ref().and_then(GameKeys::take_error) {
            self.status = error;
        }
    }

    pub(crate) fn update(&mut self, message: Message) {
        if !self.open {
            return;
        }
        let key = match message {
            Message::Close => {
                self.close();
                return;
            }
            Message::Shift => {
                self.shift = match self.shift {
                    Shift::Off => Shift::Once,
                    Shift::Once => Shift::Locked,
                    Shift::Locked => Shift::Off,
                };
                return;
            }
            Message::Symbols => {
                self.symbols = !self.symbols;
                return;
            }
            Message::Character(ch) => {
                let sent = self.shifted(ch);
                if matches!(self.shift, Shift::Once) && ch != ' ' {
                    self.shift = Shift::Off;
                }
                TouchKey::Character(sent)
            }
            Message::Backspace => TouchKey::Backspace,
            Message::Tab => TouchKey::Tab,
            Message::Enter => TouchKey::Enter,
        };
        if let Some(transport) = &self.transport {
            self.status = match transport.send(key) {
                Ok(()) => "WoW keyboard",
                Err(message) => message,
            };
        }
    }

    pub(crate) fn view<M: Clone + 'static>(
        &self,
        message: impl Fn(Message) -> M,
    ) -> Option<Element<'_, M>> {
        if !self.open {
            return None;
        }
        let key = |label: String, action| {
            focus::button(button(text(label).size(14)).width(Fill), message(action))
        };
        let letter = |ch| {
            let name = if ch == ' ' {
                "Space".into()
            } else {
                self.shifted(ch).to_string()
            };
            key(name, Message::Character(ch))
        };

        let header = Row::new()
            .spacing(8)
            .push(text(self.status).size(14).width(Fill))
            .push(focus::button_with_id(
                button(text("Close keyboard").size(14)),
                message(Message::Close),
                Some("keyboard-close"),
            ));
        let mut keys = Column::new().spacing(5).push(header);
        if self.helper.is_file() {
            let rows = if self.symbols { SYMBOLS } else { LETTERS };
            for (index, letters) in rows.into_iter().enumerate() {
                let mut row = Row::new().spacing(4);
                if index == 3 && !self.symbols {
                    let shift = match self.shift {
                        Shift::Off => "Shift",
                        Shift::Once => "Shift ↑",
                        Shift::Locked => "Caps lock",
                    };
                    row = row.push(key(shift.into(), Message::Shift));
                }
                row = row.extend(letters.chars().map(letter));
                if index == 3 {
                    row = row.push(key("Backspace".into(), Message::Backspace));
                }
                keys = keys.push(row);
            }

            let mode = if self.symbols { "ABC" } else { "#+=" };
            let punctuation = if self.symbols { "?> ." } else { ", ." };
            keys = keys.push(
                Row::new()
                    .spacing(4)
                    .push(key(mode.into(), Message::Symbols))
                    .push(key("Tab".into(), Message::Tab))
                    .extend(punctuation.chars().map(letter))
                    .push(key("Enter".into(), Message::Enter)),
            );
        }
        Some(keys.into())
    }

    fn shifted(&self, ch: char) -> char {
        match self.shift {
            Shift::Off => ch,
            Shift::Once | Shift::Locked => ch.to_ascii_uppercase(),
        }
    }
}

pub fn compatibility_prefix() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| {
            std::env::home_dir()
                .unwrap_or_default()
                .join(".local/share")
        })
        .join("ds-forever-armada/compatdata")
}

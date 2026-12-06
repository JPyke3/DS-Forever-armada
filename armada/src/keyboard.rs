use std::path::{Path, PathBuf};

use iced::widget::{Column, Row, Space, button, text};
use iced::{Alignment, Color, Element, Fill, Length};

use crate::companion::focus;
use crate::localization::tr;
use crate::platform::touch::{GameKeys, TouchKey};
use crate::skin;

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
    board: Board,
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
            board: Board::default(),
            status: "",
        }
    }

    pub fn toggle(&mut self) {
        if self.close() {
            return;
        }
        self.open = true;
        self.board = Board::default();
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
        if matches!(message, Message::Close) {
            self.close();
            return;
        }
        if let Some(key) = self.board.key(message)
            && let Some(transport) = &self.transport
        {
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
        self.open.then(|| {
            self.board.view(
                "Keyboard",
                self.status,
                Layout::Game {
                    available: self.helper.is_file(),
                },
                message,
            )
        })
    }
}

#[derive(Default)]
pub(crate) struct Board {
    symbols: bool,
    shift: Shift,
}

pub(crate) enum Layout {
    Game { available: bool },
    Chat,
}

impl Board {
    pub(crate) fn key(&mut self, message: Message) -> Option<TouchKey> {
        Some(match message {
            Message::Close => return None,
            Message::Shift => {
                self.shift = match self.shift {
                    Shift::Off => Shift::Once,
                    Shift::Once => Shift::Locked,
                    Shift::Locked => Shift::Off,
                };
                return None;
            }
            Message::Symbols => {
                self.symbols = !self.symbols;
                return None;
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
        })
    }

    pub(crate) fn view<M: Clone + 'static>(
        &self,
        title: &'static str,
        status: &'static str,
        layout: Layout,
        message: impl Fn(Message) -> M,
    ) -> Element<'_, M> {
        let chat = matches!(layout, Layout::Chat);
        let key = |label: String, action, share, size| {
            let selected = (matches!(action, Message::Shift) && !matches!(self.shift, Shift::Off))
                || (matches!(action, Message::Symbols) && self.symbols);
            let control = button(
                text(label)
                    .font(skin::body_font())
                    .size(size)
                    .center()
                    .width(Fill),
            )
            .width(Length::FillPortion(share))
            .height(if chat { 42 } else { 56 })
            .style(move |theme, status| key_style(theme, status, selected));
            focus::button(control, message(action))
        };
        let letter = |ch| key(self.shifted(ch).to_string(), Message::Character(ch), 2, 26);

        let header = Row::new()
            .spacing(12)
            .align_y(Alignment::Center)
            .push(skin::heading(tr(title), 24))
            .push(
                text(tr(status))
                    .style(skin::muted_text)
                    .size(15)
                    .width(Fill),
            )
            .push(focus::button_with_id(
                button(text(tr("Close keyboard")).size(16))
                    .style(|theme, status| skin::button_style(theme, skin::Button::Red, status)),
                message(Message::Close),
                Some(if chat {
                    "chat-keyboard-close"
                } else {
                    "keyboard-close"
                }),
            ));
        let mut keys = Column::new().spacing(5).push(header).width(Fill);
        if matches!(layout, Layout::Game { available: false }) {
            return keys.into();
        }
        let rows = if self.symbols { SYMBOLS } else { LETTERS };
        for (index, letters) in rows.into_iter().enumerate() {
            let mut row = Row::new().spacing(4);
            if index == 2 && !self.symbols {
                row = row.push(Space::with_width(Length::FillPortion(1)));
            }
            if index == 3 && !self.symbols {
                let shift = match self.shift {
                    Shift::Off => tr("Shift"),
                    Shift::Once => tr("Shift on"),
                    Shift::Locked => tr("Caps lock"),
                };
                row = row.push(key(shift.into(), Message::Shift, 3, 17));
            }
            row = row.extend(letters.chars().map(letter));
            if index == 2 && !self.symbols {
                row = row.push(Space::with_width(Length::FillPortion(1)));
            }
            if index == 3 {
                row = row.push(key(tr("Backspace").into(), Message::Backspace, 3, 15));
            }
            keys = keys.push(row);
        }

        let mode = if self.symbols { "ABC" } else { "?123" };
        let (left, right) = if self.symbols { ('?', '>') } else { (',', '.') };
        let mut last = Row::new()
            .spacing(4)
            .push(key(mode.into(), Message::Symbols, 3, 17));
        if !chat {
            last = last.push(key(tr("Tab").into(), Message::Tab, 3, 17));
        }
        last = last
            .push(letter(left))
            .push(key(tr("Space").into(), Message::Character(' '), 6, 17))
            .push(letter(right));
        if self.symbols {
            last = last.push(letter('.'));
        }
        if !chat {
            last = last.push(key(tr("Enter").into(), Message::Enter, 4, 17));
        }
        keys.push(last).into()
    }

    fn shifted(&self, ch: char) -> char {
        match self.shift {
            Shift::Off => ch,
            Shift::Once | Shift::Locked => ch.to_ascii_uppercase(),
        }
    }
}

fn key_style(theme: &iced::Theme, status: button::Status, selected: bool) -> button::Style {
    if selected || matches!(status, button::Status::Hovered | button::Status::Pressed) {
        return skin::button_style(theme, skin::Button::Selected, status);
    }
    button::Style {
        background: Some(Color::from_rgb8(43, 42, 40).into()),
        text_color: Color::from_rgb8(244, 241, 236),
        border: iced::Border {
            radius: 9.0.into(),
            width: 1.0,
            color: Color::from_rgb8(92, 89, 82),
        },
        ..button::Style::default()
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

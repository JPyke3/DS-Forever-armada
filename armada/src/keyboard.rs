use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iced::widget::{Column, Row, Space, button, text};
use iced::{Alignment, Color, Element, Fill, Length};

use crate::companion::focus;
use crate::localization::tr;
use crate::platform::PadButton;
use crate::platform::touch::{GameKeys, TouchKey};
use crate::skin;

const LETTERS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm"];
const SYMBOLS: [&str; 4] = ["1234567890", "!@#$%^&*()", "-_=+[]{}\\'", "`~\"/:;<|"];

/// One touch = one action: a key press a second time within this window is dropped,
/// so a finger tapping twice never posts two keys to the game.
const LOCKOUT_MS: Duration = Duration::from_millis(500);

/// How long a finger holds a letter before its accented forms are offered.
const ACCENT_HOLD_MS: Duration = Duration::from_millis(350);

/// A letter's accented forms (issue 606): lower case; Shift offers their capitals.
const ACCENTS: &[(&str, &str)] = &[
    ("a", "àáâäãåæ"),
    ("c", "ç"),
    ("e", "èéêë"),
    ("i", "ìíîï"),
    ("n", "ñ"),
    ("o", "òóôöõøœ"),
    ("s", "ß"),
    ("u", "ùúûü"),
    ("y", "ýÿ"),
];

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Shift {
    #[default]
    Off,
    Once,
    Locked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Message {
    Close,
    Shift,
    ShiftDown,
    ShiftUp,
    Symbols,
    Character(char),
    Accent(char),
    AccentHold(char),
    AccentClose,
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
    gate: OneShot,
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
            board: Board::sign_in(),
            gate: OneShot::default(),
            status: "",
        }
    }

    pub fn toggle(&mut self) {
        if self.close() {
            return;
        }
        self.open = true;
        self.board = Board::sign_in();
        self.gate = OneShot::default();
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
        if let Some(key) = self.board.key(message) {
            if !self.gate.accepts(message, Instant::now()) {
                return;
            }
            if let Some(transport) = &self.transport {
                self.status = match transport.send(key) {
                    Ok(()) => "WoW keyboard",
                    Err(message) => message,
                };
            }
        }
    }

    pub(crate) fn navigate(&mut self, button: PadButton) {
        if !self.open || !self.helper.is_file() {
            return;
        }
        if let Some(action) = self.board.navigate(button) {
            self.update(action);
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

/// Debounces one repeated key so a double-tap is one touch not two.
#[derive(Default)]
struct OneShot {
    last: Option<(Message, Instant)>,
}

impl OneShot {
    fn accepts(&mut self, message: Message, now: Instant) -> bool {
        let blocked = self
            .last
            .is_some_and(|(last, at)| last == message && now.duration_since(at) < LOCKOUT_MS);
        if !blocked {
            self.last = Some((message, now));
        }
        !blocked
    }
}

#[derive(Default)]
pub(crate) struct Board {
    symbols: bool,
    shift: Shift,
    cursor: Option<(usize, usize)>,
    chat: bool,
    held: bool,
    held_typed: bool,
    pick: Option<Pick>,
}

pub(crate) enum Layout {
    Game { available: bool },
    Chat,
}

struct KeyRow {
    keys: Vec<(Message, u16)>,
    inset: u16,
}

impl KeyRow {
    fn center(&self, column: usize) -> f32 {
        let width: u16 = self.keys.iter().map(|&(_, width)| width).sum();
        let before: u16 = self.keys[..column].iter().map(|&(_, width)| width).sum();
        f32::from(2 * (self.inset + before) + self.keys[column].1)
            / f32::from(2 * (width + 2 * self.inset))
    }
}

/// One letter's accented forms shown above its key while the letter is held.
struct Pick {
    forms: Vec<char>,
    at: usize,
}

impl Pick {
    fn new(forms: Vec<char>) -> Self {
        Self { forms, at: 0 }
    }
}

impl Board {
    /// The chat room's board: it offers accented letters, so it keeps a learnable
    /// word list out instead (this board never learns or suggests).
    pub(crate) fn chat() -> Self {
        Self {
            chat: true,
            ..Self::default()
        }
    }

    /// The sign-in / game board: printable ASCII only, no accents, no learning.
    pub(crate) fn sign_in() -> Self {
        Self::default()
    }

    fn accents_at(&self, ch: char) -> Option<Vec<char>> {
        if !self.chat {
            return None;
        }
        let base = ch.to_ascii_lowercase();
        let forms = ACCENTS
            .iter()
            .find(|(letter, _)| *letter == base.to_string().as_str())?
            .1
            .chars();
        let forms: Vec<char> = match self.shift {
            Shift::Off => forms.collect(),
            Shift::Once | Shift::Locked => forms.flat_map(char::to_uppercase).collect(),
        };
        Some(forms)
    }

    fn open_pick(&mut self, ch: char) -> bool {
        let Some(forms) = self.accents_at(ch) else {
            return false;
        };
        self.pick = Some(Pick::new(forms));
        true
    }

    fn cycle_shift(&mut self) {
        self.shift = match self.shift {
            Shift::Off => Shift::Once,
            Shift::Once => Shift::Locked,
            Shift::Locked => Shift::Off,
        };
    }

    fn rows(&self) -> Vec<KeyRow> {
        use Message::{Backspace, Character, Enter, Shift, Symbols, Tab};
        let letters = if self.symbols { SYMBOLS } else { LETTERS };
        let mut rows: Vec<_> = letters
            .into_iter()
            .enumerate()
            .map(|(index, letters)| {
                let mut keys: Vec<_> = letters.chars().map(|ch| (Character(ch), 2)).collect();
                if index == 3 {
                    if !self.symbols {
                        keys.insert(0, (Shift, 3));
                    }
                    keys.push((Backspace, 3));
                }
                KeyRow {
                    keys,
                    inset: u16::from(index == 2 && !self.symbols),
                }
            })
            .collect();
        let (left, right) = if self.symbols { ('?', '>') } else { (',', '.') };
        let mut keys = vec![(Symbols, 3)];
        if !self.chat {
            keys.push((Tab, 3));
        }
        keys.extend([
            (Character(left), 2),
            (Character(' '), 6),
            (Character(right), 2),
        ]);
        if self.symbols {
            keys.push((Character('.'), 2));
        }
        if !self.chat {
            keys.push((Enter, 4));
        }
        rows.push(KeyRow { keys, inset: 0 });
        rows
    }

    pub(crate) fn navigate(&mut self, button: PadButton) -> Option<Message> {
        if let Some(pick) = &mut self.pick {
            return match button {
                PadButton::Left => {
                    pick.at = (pick.at + pick.forms.len() - 1) % pick.forms.len();
                    None
                }
                PadButton::Right => {
                    pick.at = (pick.at + 1) % pick.forms.len();
                    None
                }
                PadButton::Accept => Some(Message::Accent(pick.forms[pick.at])),
                PadButton::Back => Some(Message::AccentClose),
                _ => None,
            };
        }
        let rows = self.rows();
        let (row, column) = *self.cursor.get_or_insert((2, 0));
        let current = &rows[row];
        let next = match button {
            PadButton::Accept => return Some(current.keys[column].0),
            PadButton::Back => return Some(Message::Close),
            PadButton::Left => (row, (column + current.keys.len() - 1) % current.keys.len()),
            PadButton::Right => (row, (column + 1) % current.keys.len()),
            PadButton::Up | PadButton::Down => {
                let next = if button == PadButton::Up {
                    row.saturating_sub(1)
                } else {
                    (row + 1).min(rows.len() - 1)
                };
                let x = current.center(column);
                let closest = (0..rows[next].keys.len())
                    .min_by(|&a, &b| {
                        (rows[next].center(a) - x)
                            .abs()
                            .total_cmp(&(rows[next].center(b) - x).abs())
                    })
                    .expect("keyboard rows have keys");
                (next, closest)
            }
        };
        self.cursor = Some(next);
        None
    }

    pub(crate) fn key(&mut self, message: Message) -> Option<TouchKey> {
        Some(match message {
            Message::Close => return None,
            Message::AccentClose => {
                self.pick = None;
                return None;
            }
            Message::Shift => {
                self.cycle_shift();
                return None;
            }
            Message::ShiftDown => {
                self.held = true;
                self.held_typed = false;
                return None;
            }
            Message::ShiftUp => {
                // A lift without a letter is a tap: cycle Shift. A lift after a
                // capital was typed just ends the hold.
                if self.held && !self.held_typed {
                    self.cycle_shift();
                }
                self.held = false;
                self.held_typed = false;
                return None;
            }
            Message::Symbols => {
                self.symbols = !self.symbols;
                if let Some((row, column)) = self.cursor {
                    self.cursor = Some((row, column.min(self.rows()[row].keys.len() - 1)));
                }
                return None;
            }
            Message::AccentHold(ch) => {
                self.open_pick(ch);
                return None;
            }
            Message::Accent(ch) => {
                let Some(pick) = self.pick.take() else {
                    return None;
                };
                if !pick.forms.contains(&ch) {
                    return None;
                }
                if self.held {
                    self.held_typed = true;
                } else if matches!(self.shift, Shift::Once) {
                    self.shift = Shift::Off;
                }
                TouchKey::Character(ch)
            }
            Message::Character(ch) => {
                let sent = self.shifted(ch);
                if self.held {
                    self.held_typed = true;
                } else if matches!(self.shift, Shift::Once) && ch.is_alphabetic() {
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
        let height = if chat { 42 } else { 56 };
        let key = |label: String, action: Message, share, size, selected, focused| {
            let control = button(
                text(label)
                    .font(skin::body_font())
                    .size(size)
                    .center()
                    .width(Fill),
            )
            .width(Length::FillPortion(share))
            .height(height)
            .style(move |theme, status| key_style(theme, status, selected));
            let control = focus::highlight(control, focused);
            match action {
                // Shift reports its press and release, so it stays pressed while held.
                Message::Shift => focus::press_button(
                    control,
                    message(Message::ShiftDown),
                    message(Message::ShiftUp),
                )
                .into(),
                // A letter with accents opens its picker when held, types when tapped.
                Message::Character(ch) if self.accents_at(ch).is_some() => focus::hold_button(
                    control,
                    message(action),
                    message(Message::AccentHold(ch)),
                    ACCENT_HOLD_MS,
                )
                .into(),
                _ => focus::button(control, message(action)),
            }
        };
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
        if let Some(pick) = &self.pick {
            let strip = Row::new().spacing(4).push(
                text(tr("Hold for accents"))
                    .style(skin::muted_text)
                    .size(15),
            );
            let strip = strip.extend(pick.forms.iter().enumerate().map(|(i, ch)| {
                let selected = i == pick.at;
                let control = button(text(ch.to_string()).size(24).center())
                    .height(height)
                    .style(|theme, status| key_style(theme, status, false));
                focus::button(
                    focus::highlight(control, selected),
                    message(Message::Accent(*ch)),
                )
            }));
            let strip = strip.push(focus::button(
                button(text(tr("Cancel")).size(15))
                    .height(height)
                    .style(|theme, status| skin::button_style(theme, skin::Button::Red, status)),
                message(Message::AccentClose),
            ));
            keys = keys.push(strip);
        }
        for (index, row) in self.rows().into_iter().enumerate() {
            let mut controls = Row::new().spacing(4);
            if row.inset > 0 {
                controls = controls.push(Space::with_width(Length::FillPortion(row.inset)));
            }
            controls = controls.extend(row.keys.into_iter().enumerate().map(
                |(column, (action, share))| {
                    let (label, size) = match action {
                        Message::Character(' ') => (tr("Space").into(), 17),
                        Message::Character(ch) => (self.shifted(ch).to_string(), 26),
                        Message::Symbols => {
                            ((if self.symbols { "ABC" } else { "?123" }).into(), 17)
                        }
                        Message::Backspace => (tr("Backspace").into(), 15),
                        Message::Tab => (tr("Tab").into(), 17),
                        Message::Enter => (tr("Enter").into(), 17),
                        Message::Shift => (
                            match self.shift {
                                Shift::Off => tr("Shift"),
                                Shift::Once => tr("Shift on"),
                                Shift::Locked => tr("Caps lock"),
                            }
                            .into(),
                            17,
                        ),
                        Message::Close
                        | Message::ShiftDown
                        | Message::ShiftUp
                        | Message::Accent(_)
                        | Message::AccentHold(_)
                        | Message::AccentClose => unreachable!("not a keyboard key"),
                    };
                    let focused = self.pick.is_none() && self.cursor == Some((index, column));
                    let selected = (matches!(action, Message::Shift)
                        && (self.held || !matches!(self.shift, Shift::Off)))
                        || (matches!(action, Message::Symbols) && self.symbols);
                    key(label, action, share, size, selected, focused)
                },
            ));
            if row.inset > 0 {
                controls = controls.push(Space::with_width(Length::FillPortion(row.inset)));
            }
            keys = keys.push(controls);
        }
        keys.into()
    }

    fn shifted(&self, ch: char) -> char {
        if self.held || !matches!(self.shift, Shift::Off) {
            if ch.is_alphabetic() {
                ch.to_uppercase().next().unwrap_or(ch)
            } else {
                ch
            }
        } else {
            ch
        }
    }
}

fn key_style(theme: &iced::Theme, status: button::Status, selected: bool) -> button::Style {
    if selected {
        return skin::button_style(theme, skin::Button::Selected, status);
    }
    if matches!(status, button::Status::Hovered | button::Status::Pressed) {
        return skin::button_style(theme, skin::Button::Bronze, status);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn character(key: Option<TouchKey>) -> Option<char> {
        match key {
            Some(TouchKey::Character(ch)) => Some(ch),
            _ => None,
        }
    }

    #[test]
    fn shift_cycles_and_uppercases_letters_only() {
        let mut board = Board::default();

        // Once: one capital, then Shift goes off again.
        board.key(Message::Shift);
        assert_eq!(board.shift, Shift::Once);
        assert_eq!(character(board.key(Message::Character('a'))), Some('A'));
        assert_eq!(board.shift, Shift::Off);

        // Lock: every letter stays capital, a digit or space is untouched.
        board.key(Message::Shift);
        board.key(Message::Shift);
        assert_eq!(board.shift, Shift::Locked);
        assert_eq!(character(board.key(Message::Character('z'))), Some('Z'));
        assert_eq!(character(board.key(Message::Character('1'))), Some('1'));
        assert_eq!(character(board.key(Message::Character(' '))), Some(' '));
        assert_eq!(board.shift, Shift::Locked);
    }

    #[test]
    fn held_shift_types_a_capital_until_the_finger_lifts_and_a_tap_cycles() {
        let mut board = Board::default();

        // Holding Shift shifts the very next letter without ending the hold.
        board.key(Message::ShiftDown);
        assert!(board.held);
        assert_eq!(character(board.key(Message::Character('b'))), Some('B'));
        assert!(board.held);
        board.key(Message::ShiftUp);
        assert!(!board.held);
        assert_eq!(board.shift, Shift::Off);

        // A press and lift with no letter between is a tap: Shift now cycles.
        board.key(Message::ShiftDown);
        board.key(Message::ShiftUp);
        assert_eq!(board.shift, Shift::Once);
    }

    #[test]
    fn chat_board_offers_a_held_letter_accents_but_the_sign_in_board_does_not() {
        let mut board = Board::chat();
        board.key(Message::AccentHold('e'));
        assert!(board.pick.is_some());
        assert_eq!(character(board.key(Message::Accent('é'))), Some('é'));
        assert!(board.pick.is_none());

        // Shift offers the capitals of the held letter.
        board.key(Message::Shift);
        board.key(Message::AccentHold('e'));
        assert_eq!(character(board.key(Message::Accent('É'))), Some('É'));

        let mut sign_in = Board::sign_in();
        assert!(sign_in.accents_at('e').is_none());
        sign_in.key(Message::AccentHold('e'));
        assert!(sign_in.pick.is_none());
    }

    #[test]
    fn shifting_keeps_non_ascii_letters() {
        let mut board = Board::default();
        board.shift = Shift::Once;
        assert_eq!(board.shifted('é'), 'É');
        assert_eq!(board.shifted('9'), '9');
    }

    #[test]
    fn one_touch_one_action_drops_the_same_key_for_five_hundred_ms() {
        let mut gate = OneShot::default();
        let t0 = Instant::now();

        assert!(gate.accepts(Message::Character('a'), t0));
        assert!(!gate.accepts(Message::Character('a'), t0 + Duration::from_millis(499)));
        // A different key is its own action.
        assert!(gate.accepts(Message::Character('b'), t0 + Duration::from_millis(400)));
        // After the window the same key may be tapped again.
        assert!(gate.accepts(Message::Character('a'), t0 + Duration::from_millis(501)));
    }
}

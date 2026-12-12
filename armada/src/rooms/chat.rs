use iced::widget::text_editor::{Action, Content, Edit, Motion, TextEditor};

use iced::widget::{column, container, row, text};
use iced::{Fill, Length, Task, clipboard};
use serde_json::Value;

use crate::companion::focus::button as press;
use crate::keyboard::{self, Board};
use crate::platform::touch::TouchKey;
use crate::skin::{self, MUTED, SERIF};

use super::{
    Message as RoomMessage, Pane, Surface, action, clean, color, note, pane_scroll, rows, surface,
    word,
};

const THOR_ANDROID_SP_TO_PX: f32 = 369.0 / 160.0;
const CHAT_LINE_PX: f32 = 15.0 * THOR_ANDROID_SP_TO_PX;
const CHAT_DRAFT_PX: f32 = 16.0 * THOR_ANDROID_SP_TO_PX;
const DRAFT_LINE_HEIGHT: f32 = 1.3;
const DRAFT_PADDING_PX: f32 = 5.0;
const DRAFT_HEIGHT_PX: f32 = 2.0 * (CHAT_DRAFT_PX * DRAFT_LINE_HEIGHT + DRAFT_PADDING_PX);

const CHANNELS: &[(&str, &[&str])] = &[
    ("All", &[]),
    ("Say", &["say"]),
    ("Yell", &["yell"]),
    ("Party", &["party"]),
    ("Raid", &["raid"]),
    ("Guild", &["guild", "officer"]),
    ("Whisper", &["whisper"]),
    ("Channels", &["channel", "general", "trade"]),
];

fn feed<'a>(doc: &Value, selected: usize, line_size: f32) -> Pane<'a> {
    let selected = selected.min(CHANNELS.len() - 1);
    let filter = CHANNELS[selected].1;
    let mut messages = rows(&doc["lines"], 200)
        .map(|entry| (word(&entry["ch"]), clean(&entry["text"], 800, false)))
        .filter(|(channel, text)| {
            !text.is_empty() && (filter.is_empty() || filter.contains(&channel.as_str()))
        })
        .peekable();
    let lines = if messages.peek().is_none() {
        column![note(if filter.is_empty() {
            "Waiting for chat"
        } else {
            "No messages in this channel."
        })]
    } else {
        column(messages.map(|(channel, message)| {
            let mut chars = channel.chars();
            let line = if let Some(first) = chars.next() {
                format!("[{}{}] {message}", first.to_uppercase(), chars.as_str())
            } else {
                message
            };
            text(line)
                .font(skin::body_font())
                .size(line_size)
                .color(color(chat_color(&channel)))
                .into()
        }))
        .spacing(6)
    };
    column![
        row(CHANNELS.iter().enumerate().map(|(index, (name, keys))| {
            let mut label = text(*name).font(SERIF).size(16).center().width(Fill);
            if let Some(channel) = keys.first() {
                label = label.color(color(chat_color(channel)));
            }
            press(
                action(label, index == selected).width(Fill).height(34),
                RoomMessage::Chat(Message::Filter(index)),
            )
        }))
        .spacing(4)
        .width(Fill),
        surface(
            container(pane_scroll(lines).height(Length::Shrink).anchor_bottom())
                .width(Fill)
                .align_bottom(Fill),
            Surface::List,
        ),
    ]
    .spacing(4)
    .height(Fill)
    .into()
}

fn chat_color(channel: &str) -> &'static str {
    match channel {
        "say" => "#fff5e1",
        "yell" => "#ff5555",
        "party" => "#aaaaff",
        "raid" => "#ff803f",
        "guild" => "#40ff40",
        "officer" => "#40c040",
        "whisper" => "#ff80ff",
        "channel" | "general" | "trade" => "#ffc0a3",
        "loot" => "#5cff69",
        "system" => "#ffff38",
        _ => "#e8dcc0",
    }
}

const PRESETS: [&str; 11] = [
    "Hello!",
    "Thanks!",
    "On my way",
    "Ready",
    "One moment",
    "Need help?",
    "GG",
    "BRB",
    "Yes",
    "No",
    "lol",
];
const MAX_DRAFT_BYTES: usize = 255;

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Filter(usize),
    Edit(Action),
    ToggleKeyboard,
    TogglePhrases,
    Key(keyboard::Message),
    Phrase(&'static str),
    Copy,
    Clear,
}

#[derive(Default)]
enum InputBoard {
    #[default]
    Closed,
    Keyboard(Board),
    Phrases,
}

#[derive(Default)]
pub(crate) struct State {
    filter: usize,
    whisper_hint: Option<String>,
    draft: Content,
    board: InputBoard,
    phrase_fill: Option<(String, String)>,
    status: &'static str,
}

impl State {
    pub(crate) fn whisper(&mut self, name: &str) {
        self.filter = CHANNELS
            .iter()
            .position(|(_, keys)| keys.contains(&"whisper"))
            .unwrap_or_default();
        self.whisper_hint = Some(format!("Paste the draft into a whisper to {name} in WoW."));
        self.status = "";
    }

    pub(super) fn leave(&mut self) {
        self.whisper_hint = None;
        self.dismiss_board();
    }

    pub(crate) fn dismiss_board(&mut self) -> bool {
        !matches!(std::mem::take(&mut self.board), InputBoard::Closed)
    }

    pub(crate) fn update(&mut self, message: Message) -> Task<RoomMessage> {
        match message {
            Message::Filter(selected) => {
                self.filter = selected;
                self.whisper_hint = None;
            }
            Message::Edit(edit) => {
                self.status = "";
                self.draft.perform(edit);
            }
            Message::ToggleKeyboard => {
                self.board = if matches!(self.board, InputBoard::Keyboard(_)) {
                    InputBoard::Closed
                } else {
                    InputBoard::Keyboard(Board::chat())
                };
            }
            Message::TogglePhrases => {
                self.board = if matches!(self.board, InputBoard::Phrases) {
                    InputBoard::Closed
                } else {
                    InputBoard::Phrases
                };
            }
            Message::Key(keyboard::Message::Close) => self.board = InputBoard::Closed,
            Message::Key(key) => {
                if let InputBoard::Keyboard(board) = &mut self.board {
                    let edit = match board.key(key) {
                        Some(TouchKey::Character(ch)) => Edit::Insert(ch),
                        Some(TouchKey::Backspace) => Edit::Backspace,
                        _ => return Task::none(),
                    };
                    self.status = "";
                    self.draft.perform(Action::Edit(edit));
                }
            }
            Message::Phrase(phrase) => {
                let draft = self.draft();
                let base = match self.phrase_fill.take() {
                    Some((base, previous)) if previous == draft => base,
                    _ => draft,
                };
                let separator = if base.is_empty() || base.ends_with(char::is_whitespace) {
                    ""
                } else {
                    " "
                };
                let filled = format!("{base}{separator}{phrase}");
                self.draft = Content::with_text(&filled);
                self.draft.perform(Action::Move(Motion::DocumentEnd));
                self.phrase_fill = Some((base, filled));
                self.status = "";
            }
            Message::Copy => {
                let draft = self.draft();
                if validate_draft(&draft).is_ok() {
                    self.status = "Copied. Open chat in WoW and paste the draft.";
                    return clipboard::write(draft);
                }
            }
            Message::Clear => {
                self.draft = Content::default();
                self.phrase_fill = None;
                self.status = "";
            }
        }
        Task::none()
    }

    fn draft(&self) -> String {
        self.draft
            .lines()
            .map(|line| line.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(super) fn view<'a>(&'a self, doc: &Value, ui_scale: f32) -> Pane<'a> {
        let draft = self.draft();
        let error = (!draft.is_empty())
            .then(|| validate_draft(&draft).err())
            .flatten();
        let can_copy = !draft.trim().is_empty() && error.is_none();
        let copy = action(text("Copy draft").size(16).center(), false);
        let copy: Pane<'_> = if can_copy {
            press(copy, RoomMessage::Chat(Message::Copy))
        } else {
            copy.into()
        };
        let status = if self.status.is_empty() {
            self.whisper_hint
                .as_deref()
                .unwrap_or("Copy the draft and paste it into chat in WoW.")
        } else {
            self.status
        };
        let control = |label, selected, message| {
            press(
                action(text(label).size(16).center(), selected),
                RoomMessage::Chat(message),
            )
        };
        let tools = row![
            control(
                "Keyboard",
                matches!(self.board, InputBoard::Keyboard(_)),
                Message::ToggleKeyboard
            ),
            control(
                "Quick chat",
                matches!(self.board, InputBoard::Phrases),
                Message::TogglePhrases
            ),
            control("Clear", false, Message::Clear),
            text(format!("{} / {MAX_DRAFT_BYTES} bytes", draft.len()))
                .color(MUTED)
                .size(14)
                .width(Fill),
            copy,
        ]
        .align_y(iced::Alignment::Center)
        .spacing(7);
        let board = match &self.board {
            InputBoard::Closed => None,
            InputBoard::Keyboard(board) => Some(board.view(
                "Chat keyboard",
                "",
                keyboard::Layout::Chat,
                |key| RoomMessage::Chat(Message::Key(key)),
            )),
            InputBoard::Phrases => Some(
                column(PRESETS.chunks(4).map(|phrases| {
                    row(phrases.iter().map(|&phrase| {
                        press(
                            action(text(phrase).size(16).center().width(Fill), false)
                                .width(Fill)
                                .height(38),
                            RoomMessage::Chat(Message::Phrase(phrase)),
                        )
                    }))
                    .spacing(5)
                    .into()
                }))
                .spacing(5)
                .into(),
            ),
        };
        column![
            feed(doc, self.filter, CHAT_LINE_PX / ui_scale),
            container(
                column![
                    TextEditor::new(&self.draft)
                        .placeholder("Write a chat draft")
                        .font(skin::body_font())
                        .size(CHAT_DRAFT_PX / ui_scale)
                        .line_height(DRAFT_LINE_HEIGHT)
                        .padding(DRAFT_PADDING_PX / ui_scale)
                        .height(DRAFT_HEIGHT_PX / ui_scale)
                        .on_action(|edit| RoomMessage::Chat(Message::Edit(edit))),
                    tools,
                    text(error.unwrap_or(status)).size(15).color(MUTED),
                ]
                .push_maybe(board)
                .spacing(7),
            )
            .padding(10)
            .style(skin::panel),
        ]
        .spacing(7)
        .width(Fill)
        .height(Fill)
        .into()
    }
}

fn validate_draft(text: &str) -> Result<(), &'static str> {
    if text.trim().is_empty() {
        return Err("Write a message first.");
    }
    if text.len() > MAX_DRAFT_BYTES {
        return Err("WoW chat accepts up to 255 UTF-8 bytes.");
    }
    if text.trim_start().starts_with('/') {
        return Err("Enter slash commands in WoW.");
    }
    if text.contains('|')
        || text
            .chars()
            .any(|ch| ch.is_control() || (ch.is_whitespace() && ch != ' '))
    {
        return Err("Use one line of plain chat text.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn touch_keys_and_quick_phrases_keep_the_local_draft() {
        let mut chat = State::default();
        let _ = chat.update(Message::Edit(Action::Edit(Edit::Insert('I'))));
        let _ = chat.update(Message::ToggleKeyboard);
        let _ = chat.update(Message::Key(keyboard::Message::Character('!')));
        let _ = chat.update(Message::Key(keyboard::Message::Backspace));
        assert!(chat.dismiss_board());
        let _ = chat.update(Message::TogglePhrases);
        let _ = chat.update(Message::Phrase("Hello!"));
        let _ = chat.update(Message::Phrase("Ready"));
        let _ = chat.update(Message::Filter(3));
        assert!(chat.dismiss_board());
        assert_eq!(chat.draft(), "I Ready");
    }

    #[test]
    fn whisper_from_a_menu_keeps_the_draft_and_forgets_the_name_on_exit() {
        let mut chat = State::default();
        let _ = chat.update(Message::Phrase("Ready"));
        chat.whisper("Scout-Hills");
        assert!(CHANNELS[chat.filter].1.contains(&"whisper"));
        assert!(chat.whisper_hint.as_ref().unwrap().contains("Scout-Hills"));
        chat.leave();
        assert_eq!(chat.draft(), "Ready");
        assert!(chat.whisper_hint.is_none());
    }

    #[test]
    fn pasted_lines_stay_visible_and_cannot_be_copied_as_a_draft() {
        let mut chat = State::default();
        let _ = chat.update(Message::Edit(Action::Edit(Edit::Paste(Arc::new(
            "first\n/dance".into(),
        )))));
        assert_eq!(chat.draft(), "first\n/dance");
        assert!(validate_draft(&chat.draft()).is_err());
    }

    #[test]
    fn caret_stays_visible_after_a_draft_wraps_past_two_rows() {
        use iced::advanced::graphics::text::Editor as GraphicsEditor;
        use iced::advanced::text::{Editor, Wrapping, editor::Cursor, highlighter::PlainText};
        use iced::{Font, Pixels, Size};

        let viewport = Size::new(240.0, DRAFT_HEIGHT_PX - 2.0 * DRAFT_PADDING_PX);
        let layout = |editor: &mut GraphicsEditor| {
            editor.update(
                viewport,
                Font::DEFAULT,
                Pixels(CHAT_DRAFT_PX),
                DRAFT_LINE_HEIGHT.into(),
                Wrapping::Word,
                &mut PlainText,
            );
        };

        for laid_out in [false, true] {
            let mut editor = GraphicsEditor::with_text(
                "Meet at the inn and then run past the crossroads to the river.",
            );
            if laid_out {
                layout(&mut editor);
            }
            editor.perform(Action::Move(Motion::DocumentEnd));
            layout(&mut editor);

            let Cursor::Caret(caret) = editor.cursor() else {
                panic!("moving to the end should show a caret");
            };
            assert!(
                caret.y >= 0.0 && caret.y + CHAT_DRAFT_PX * DRAFT_LINE_HEIGHT <= viewport.height
            );
        }
    }
}

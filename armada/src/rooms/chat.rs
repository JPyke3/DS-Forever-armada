use iced::widget::text_editor::{Action, Edit, TextEditor};

use iced::widget::{column, container, row, text};
use iced::{Fill, Length, Task, clipboard};
use serde_json::Value;

use super::typing::{self, Editor, Options, Pick};
use crate::companion::focus::{button as press, button_with_id, confirm_button, press_button};
use crate::input_controls::{
    InputControls,
    book::chat::{Channel, MAX_BYTES as MAX_DRAFT_BYTES, validate as validate_draft},
};
use crate::keyboard::{self, Board};
use crate::platform::touch::TouchKey;
use crate::skin::{self, MUTED, SERIF};
use std::time::SystemTime;
mod talk;
use talk::Talk;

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
pub(crate) const POD_TYPE_FOCUS: &str = "single-type";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    Room,
    Pod,
}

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

fn feed<'a>(doc: &Value, selected: usize, line_size: f32, compact: bool) -> Pane<'a> {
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
    let log = surface(
        container(pane_scroll(lines).height(Length::Shrink).anchor_bottom())
            .width(Fill)
            .align_bottom(Fill),
        Surface::List,
    );
    if compact {
        return log.into();
    }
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
        log,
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

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Filter(usize),
    Suggestion(Pick),
    TalkDown,
    TalkUp,
    Channel(Channel),
    Send(SystemTime, Channel),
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
    session: Value,
    group: Channel,
    channel: Channel,
    talk_channel: Channel,
    talk: Option<Talk>,
    draft: Editor,
    learned: Vec<String>,
    local: Vec<String>,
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
        self.cancel_talk();
        self.dismiss_board();
    }

    pub(crate) fn game_words(&mut self, fields: &Value) {
        self.local.clear();
        self.local.extend(
            rows(&fields["chat"]["lines"], 160)
                .map(|line| word(&line["who"]))
                .chain(rows(&fields["party"]["m"], 40).map(|member| word(&member["n"])))
                .filter_map(|s| {
                    s.split('-')
                        .next()
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned)
                }),
        );
        for item in rows(&fields["bags"]["items"], 256) {
            self.local
                .extend(word(&item["name"]).split_whitespace().map(str::to_owned));
        }
        self.local.extend_from_slice(&self.learned);
    }

    pub(crate) fn sync(&mut self, doc: &Value, controls: Option<&mut InputControls>) {
        let mut result = controls.and_then(InputControls::take_chat_result);
        if self.session != doc["s"] {
            if !self.session.is_null() {
                *self = Self::default();
                result = None;
            }
            self.session = doc["s"].clone();
        }
        let changed = Channel::group(doc).filter(|group| self.group != *group);
        if let Some(group) = changed {
            self.group = group;
            self.channel = group;
            self.talk_channel = group;
            self.status = "";
        }
        if let Some(result) = result {
            match result {
                Ok((channel, body)) => {
                    typing::learn(&body, &self.local, &mut self.learned);
                    if changed.is_none() {
                        self.talk_channel = channel;
                    }
                    if self.draft.text() == body {
                        self.draft = Editor::default();
                        self.phrase_fill = None;
                    }
                    self.status = "Sent to WoW.";
                }
                Err(reason) => self.status = reason,
            }
        }
        if let Some(talk) = &mut self.talk {
            match talk.poll() {
                Ok(None) => return,
                Ok(Some(words)) => self.heard(words),
                Err(why) => self.status = why,
            }
            self.talk = None;
        }
    }

    fn heard(&mut self, words: String) {
        let mut draft = self.draft.text();
        if draft.is_empty() {
            self.channel = self.talk_channel;
        } else if !draft.ends_with(' ') {
            draft.push(' ');
        }
        draft.push_str(&words);
        self.draft.set(&draft);
        self.status = "Review the transcript before sending.";
    }

    pub(crate) fn cancel_talk(&mut self) -> bool {
        if self.talk.take().is_some() {
            self.status = "Recording cancelled.";
            return true;
        }
        false
    }

    pub(crate) fn dismiss_board(&mut self) -> bool {
        !matches!(std::mem::take(&mut self.board), InputBoard::Closed)
    }

    pub(crate) fn update(
        &mut self,
        message: Message,
        controls: Option<&mut InputControls>,
        options: Options,
    ) -> Task<RoomMessage> {
        match message {
            Message::Filter(selected) => self.filter = selected,
            Message::Suggestion(pick) => {
                self.draft.pick(pick, true);
                self.status = "";
            }
            Message::TalkDown => {
                if self.talk.is_none() {
                    match Talk::start() {
                        Ok(talk) => {
                            self.talk = Some(talk);
                            self.status = "Release to transcribe.";
                        }
                        Err(why) => self.status = why,
                    }
                }
            }
            Message::TalkUp => {
                if let Some(talk) = &mut self.talk {
                    talk.release();
                    self.status = "Transcribing locally…";
                }
            }
            Message::Channel(channel) => {
                if (self.whisper_hint.is_some() || channel != self.channel)
                    && (channel == Channel::Say || channel == self.group)
                {
                    if let Some(controls) = controls {
                        controls.cancel_chat();
                    }
                    self.whisper_hint = None;
                    self.channel = channel;
                    self.status = "";
                }
            }
            Message::Send(capture, channel) => {
                if self.whisper_hint.is_none()
                    && channel == self.channel
                    && let Some(controls) = controls
                {
                    self.draft.finish(options, &self.local);
                    self.status = match controls.submit_chat(capture, channel, self.draft.text()) {
                        Ok(()) => "Waiting for WoW to confirm…",
                        Err(why) => why,
                    };
                }
            }
            Message::Edit(edit) => {
                self.status = "";
                self.draft.apply(edit, options, &self.local);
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
                    self.draft.apply(Action::Edit(edit), options, &self.local);
                }
            }
            Message::Phrase(phrase) => {
                let draft = self.draft.text();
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
                self.draft.set(&filled);
                self.phrase_fill = Some((base, filled));
                self.status = "";
            }
            Message::Copy => {
                let draft = self.draft.text();
                if validate_draft(&draft).is_ok() {
                    self.status = "Copied. Open chat in WoW and paste the draft.";
                    return clipboard::write(draft);
                }
            }
            Message::Clear => {
                self.draft = Editor::default();
                self.phrase_fill = None;
                self.status = "";
            }
        }
        Task::none()
    }

    pub(crate) fn keyboard_button(&self, layout: Layout) -> Pane<'static> {
        let (label, size, id) = match layout {
            Layout::Room => ("Keyboard", 16, None),
            Layout::Pod => ("Type", 19, Some(POD_TYPE_FOCUS)),
        };
        button_with_id(
            action(
                text(crate::localization::tr(label)).size(size).center(),
                matches!(self.board, InputBoard::Keyboard(_)),
            ),
            RoomMessage::Chat(Message::ToggleKeyboard),
            id,
        )
    }

    pub(crate) fn talk_button(&self) -> Pane<'static> {
        let recording = self.talk.as_ref().is_some_and(Talk::recording);
        press_button(
            action(
                text(format!(
                    "{} · {}",
                    if recording {
                        "Listening"
                    } else {
                        "Hold to Talk"
                    },
                    self.talk_channel.label()
                ))
                .size(15),
                recording,
            ),
            RoomMessage::Chat(Message::TalkDown),
            RoomMessage::Chat(Message::TalkUp),
        )
    }

    pub(crate) fn view<'a>(
        &'a self,
        doc: &Value,
        ui_scale: f32,
        controls: Option<&InputControls>,
        options: Options,
        layout: Layout,
    ) -> Pane<'a> {
        let draft = self.draft.text();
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
        let capture = controls.and_then(InputControls::chat_capture);
        let status = if !self.status.is_empty() {
            self.status
        } else if let Some(hint) = &self.whisper_hint {
            hint.as_str()
        } else if controls.is_none() {
            "Copy the draft and paste it into chat in WoW."
        } else if capture.is_none() {
            "Waiting for WoW chat…"
        } else {
            "Choose Send to post this message in WoW."
        };
        let send = controls.filter(|_| self.whisper_hint.is_none()).map(|_| {
            let button = action(
                text(format!("Send to {}", self.channel.label()))
                    .size(16)
                    .center(),
                true,
            );
            if let Some(capture) = capture.filter(|_| can_copy) {
                confirm_button(
                    button,
                    RoomMessage::Chat(Message::Send(capture, self.channel)),
                )
            } else {
                button.into()
            }
        });
        let control = |label, selected, message| {
            press(
                action(text(label).size(16).center(), selected),
                RoomMessage::Chat(message),
            )
        };
        let tools = row![]
            .push_maybe((layout == Layout::Room).then(|| self.keyboard_button(layout)))
            .push(control(
                "Quick chat",
                matches!(self.board, InputBoard::Phrases),
                Message::TogglePhrases,
            ))
            .push(control("Clear", false, Message::Clear))
            .push(
                text(format!("{} / {MAX_DRAFT_BYTES} bytes", draft.len()))
                    .color(MUTED)
                    .size(14)
                    .width(Fill),
            )
            .push(copy)
            .push_maybe(send)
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
        let compact = matches!(self.board, InputBoard::Keyboard(_));
        let height = if compact {
            DRAFT_HEIGHT_PX / 2.0 + DRAFT_PADDING_PX
        } else {
            DRAFT_HEIGHT_PX
        };
        column![
            feed(doc, self.filter, CHAT_LINE_PX / ui_scale, compact),
            container(
                column![
                    TextEditor::new(&self.draft.content)
                        .placeholder("Write a chat draft")
                        .font(skin::body_font())
                        .size(CHAT_DRAFT_PX / ui_scale)
                        .line_height(DRAFT_LINE_HEIGHT)
                        .padding(DRAFT_PADDING_PX / ui_scale)
                        .height(height / ui_scale)
                        .on_action(|edit| RoomMessage::Chat(Message::Edit(edit))),
                    tools,
                    row![control(
                        "Say",
                        self.channel == Channel::Say,
                        Message::Channel(Channel::Say)
                    ),]
                    .push_maybe((self.group != Channel::Say).then(|| control(
                        self.group.label(),
                        self.channel == self.group,
                        Message::Channel(self.group)
                    )))
                    .push_maybe((layout == Layout::Room).then(|| self.talk_button()))
                    .push(text(error.unwrap_or(status)).size(15).color(MUTED))
                    .align_y(iced::Alignment::Center)
                    .spacing(7),
                ]
                .push_maybe(
                    self.draft
                        .strip(options, &[], &self.local, |pick| RoomMessage::Chat(
                            Message::Suggestion(pick)
                        ))
                )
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn touch_keys_and_quick_phrases_keep_the_local_draft() {
        let mut chat = State::default();
        let _ = chat.update(
            Message::Edit(Action::Edit(Edit::Insert('I'))),
            None,
            Options::default(),
        );
        let _ = chat.update(Message::ToggleKeyboard, None, Options::default());
        let _ = chat.update(
            Message::Key(keyboard::Message::Character('!')),
            None,
            Options::default(),
        );
        let _ = chat.update(
            Message::Key(keyboard::Message::Backspace),
            None,
            Options::default(),
        );
        assert!(chat.dismiss_board());
        let _ = chat.update(Message::TogglePhrases, None, Options::default());
        let _ = chat.update(Message::Phrase("Hello!"), None, Options::default());
        let _ = chat.update(Message::Phrase("Ready"), None, Options::default());
        let _ = chat.update(Message::Filter(3), None, Options::default());
        assert!(chat.dismiss_board());
        assert_eq!(chat.draft.text(), "I Ready");
    }

    #[test]
    fn group_changes_move_the_destination_without_spending_the_draft() {
        let mut chat = State::default();
        let report = |party, raid| serde_json::json!({"s":1,"can":{"party":party,"raid":raid}});
        chat.sync(&report(true, false), None);
        assert_eq!(chat.channel, Channel::Party);
        let _ = chat.update(Message::Phrase("Ready"), None, Options::default());
        let _ = chat.update(Message::Channel(Channel::Say), None, Options::default());
        chat.sync(&report(true, false), None);
        assert_eq!(chat.channel, Channel::Say);
        chat.sync(&report(true, true), None);
        assert_eq!(chat.channel, Channel::Raid);
        chat.sync(&report(false, false), None);
        assert_eq!(chat.channel, Channel::Say);
        assert_eq!(chat.draft.text(), "Ready");
        chat.sync(&Value::Null, None);
        assert!(chat.draft.text().is_empty());
    }

    #[test]
    fn new_chat_sessions_do_not_inherit_drafts_or_learned_words() {
        let mut state = State::default();
        let doc = serde_json::json!({"s":"first","can":{"party":true,"raid":false}});
        state.sync(&doc, None);
        state.draft.set("draft");
        state.learned.push("zorbles".into());
        state.sync(&doc, None);
        assert_eq!(state.draft.text(), "draft");
        state.sync(&serde_json::json!({"s":"second"}), None);
        assert!(state.draft.text().is_empty());
        assert!(state.learned.is_empty());
        assert_eq!(state.channel, Channel::Say);
    }

    #[test]
    fn hold_to_talk_follows_the_group_and_only_fills_the_draft() {
        let mut state = State::default();
        let report = |party, raid| serde_json::json!({"s":2,"can":{"party":party,"raid":raid}});
        state.sync(&report(true, false), None);
        let _ = state.update(Message::Channel(Channel::Say), None, Options::default());
        state.heard("Ready".into());
        assert_eq!(state.channel, Channel::Party);
        assert_eq!(state.draft.text(), "Ready");
        state.sync(&report(true, true), None);
        assert_eq!(state.talk_channel, Channel::Raid);
        state.sync(&report(false, false), None);
        assert_eq!(state.talk_channel, Channel::Say);
        state.heard("now".into());
        assert_eq!(state.draft.text(), "Ready now");
    }

    #[test]
    fn whisper_from_a_menu_keeps_the_draft_and_forgets_the_name_on_exit() {
        let mut chat = State::default();
        let _ = chat.update(Message::Phrase("Ready"), None, Options::default());
        chat.whisper("Scout-Hills");
        assert!(CHANNELS[chat.filter].1.contains(&"whisper"));
        assert!(chat.whisper_hint.as_ref().unwrap().contains("Scout-Hills"));
        let _ = chat.update(Message::Filter(0), None, Options::default());
        assert!(chat.whisper_hint.is_some());
        let _ = chat.update(Message::Channel(Channel::Say), None, Options::default());
        assert!(chat.whisper_hint.is_none());
        chat.whisper("Scout-Hills");
        chat.leave();
        assert_eq!(chat.draft.text(), "Ready");
        assert!(chat.whisper_hint.is_none());
    }

    #[test]
    fn pasted_lines_stay_visible_and_cannot_be_copied_as_a_draft() {
        let mut chat = State::default();
        let _ = chat.update(
            Message::Edit(Action::Edit(Edit::Paste(Arc::new("first\n/dance".into())))),
            None,
            Options::default(),
        );
        assert_eq!(chat.draft.text(), "first\n/dance");
        assert!(validate_draft(&chat.draft.text()).is_err());
    }

    #[test]
    fn caret_stays_visible_after_a_draft_wraps_past_two_rows() {
        use iced::advanced::graphics::text::Editor as GraphicsEditor;
        use iced::advanced::text::{Editor, Wrapping, editor::Cursor, highlighter::PlainText};
        use iced::widget::text_editor::Motion;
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

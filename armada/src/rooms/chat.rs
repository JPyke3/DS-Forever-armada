use iced::widget::text_editor::{Action, Edit, TextEditor};

use iced::widget::{Row, column, container, row, text};
use iced::{Fill, Length, Task, clipboard};
use serde_json::Value;

use super::typing::{self, Editor, Options, Pick};
use crate::companion::focus::{button as press, button_with_id, confirm_button, press_button};
use crate::input_controls::{
    InputControls,
    book::chat::{Channel, MAX_BYTES as MAX_DRAFT_BYTES, validate as validate_draft},
};
use crate::keyboard::{self, Board};
use crate::localization::tr;
use crate::platform::touch::TouchKey;
use crate::skin::{self, MUTED, SERIF};
use std::{collections::HashMap, time::SystemTime};
mod tabs;
mod talk;
mod view;

use tabs::Tabs;
pub(crate) use tabs::{Preferences, Tab};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Menu {
    Home,
    Send,
    Talk,
    Filters,
}

#[derive(Clone, Debug)]
pub(crate) enum Message {
    Tab(Tab),
    Menu(Menu),
    Close,
    Cursor(usize),
    Filter(String),
    Suggestion(Pick),
    TalkDown(Channel),
    TalkUp,
    CancelSpeech,
    Target(Menu, Channel),
    Send(SystemTime, Channel, String),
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

enum Submission {
    Typed,
    Transcript,
}

#[derive(Default)]
pub(crate) struct State {
    log: Value,
    lines: Vec<(String, iced::Color)>,
    tabs: Tabs,
    menu: Option<Menu>,
    cursor: usize,
    talk: Option<(Channel, Talk)>,
    review: Option<Channel>,
    copy_whisper: Option<String>,
    draft: Editor,
    parked: HashMap<Channel, Editor>,
    submission: Option<Submission>,
    learned: Vec<String>,
    local: Vec<String>,
    board: InputBoard,
    phrase_fill: Option<(String, String)>,
    status: &'static str,
}

impl State {
    pub(crate) fn whisper(&mut self, name: &str) {
        self.cancel_talk();
        if self.review.take().is_some() {
            self.restore();
        }
        let prior = self.target();
        self.copy_whisper = Some(crate::world::chat::partner(name).unwrap_or_else(|| name.into()));
        self.change_draft(prior);
        self.refresh_lines();
        self.status = "";
    }

    pub(super) fn leave(&mut self) {
        self.cancel_talk();
        self.dismiss_menu();
        self.board = InputBoard::Closed;
        if self.review.take().is_some() {
            self.restore();
        }
        if let Some(name) = self.copy_whisper.take() {
            self.change_draft(Channel::Whisper(name));
            self.refresh_lines();
        }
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

    pub(crate) fn preferences(&self) -> &Preferences {
        &self.tabs.prefs
    }

    pub(crate) fn character(&mut self, prefs: Preferences) {
        *self = Self::default();
        self.tabs.prefs = prefs;
    }

    fn target(&self) -> Channel {
        self.review
            .clone()
            .or_else(|| self.copy_whisper.clone().map(Channel::Whisper))
            .unwrap_or_else(|| self.tabs.target())
    }

    fn change_draft(&mut self, prior: Channel) -> bool {
        if self.review.is_some() || self.target() == prior {
            return false;
        }
        self.park(prior);
        self.restore();
        true
    }

    fn park(&mut self, prior: Channel) {
        let draft = std::mem::take(&mut self.draft);
        if !draft.text().is_empty() {
            self.parked.insert(prior, draft);
        }
        self.phrase_fill = None;
    }

    fn restore(&mut self) {
        self.draft = self.parked.remove(&self.target()).unwrap_or_default();
        self.phrase_fill = None;
        self.status = "";
    }

    pub(crate) fn observe(&mut self, doc: &Value, looking: bool) {
        if self.log == *doc {
            return;
        }
        if !self.log.is_null() && self.log["s"] != doc["s"] {
            let prefs = std::mem::take(&mut self.tabs.prefs);
            self.character(prefs);
        }
        self.log.clone_from(doc);
        let prior = self.target();
        let focused = self
            .menu
            .and_then(|menu| self.options(menu).into_iter().nth(self.cursor));
        self.tabs.refresh(doc, looking);
        if let (Some(menu), Some(focused)) = (self.menu, focused) {
            if let Some(index) = self
                .options(menu)
                .iter()
                .position(|item| item.same_choice(&focused))
            {
                self.cursor = index;
            } else {
                self.dismiss_menu();
            }
        }
        self.refresh_lines();
        if self.tabs.selected().is_some()
            && (self.menu == Some(Menu::Filters)
                || self.menu == Some(Menu::Send) && self.copy_whisper.is_none())
        {
            self.dismiss_menu();
        }
        self.change_draft(prior);
        if self
            .talk
            .as_ref()
            .is_some_and(|(target, _)| !self.tabs.can.allows(target))
        {
            self.cancel_talk();
        }
    }

    pub(crate) fn sync(&mut self, controls: Option<&mut InputControls>) {
        if let Some(result) = controls.and_then(InputControls::take_chat_result)
            && let Some(submission) = self.submission.take()
        {
            match result {
                Ok((channel, body)) => {
                    typing::learn(&body, &self.local, &mut self.learned);
                    if self.tabs.can.allows(&channel) {
                        self.tabs.prefs.talk = channel.clone();
                    }
                    if matches!(submission, Submission::Transcript) {
                        if self.review.as_ref() == Some(&channel) && self.draft.text() == body {
                            self.review = None;
                            self.restore();
                        }
                    } else if self.review.is_none() && self.target() == channel {
                        if self.draft.text() == body {
                            self.draft = Editor::default();
                            self.phrase_fill = None;
                        }
                    } else if self
                        .parked
                        .get(&channel)
                        .is_some_and(|draft| draft.text() == body)
                    {
                        self.parked.remove(&channel);
                    }
                    self.status = "Sent to WoW.";
                }
                Err(reason) => self.status = reason,
            }
        }
        if let Some((channel, talk)) = &mut self.talk {
            match talk.poll() {
                Ok(None) => return,
                Ok(Some(words)) => {
                    let channel = channel.clone();
                    self.heard(channel, words);
                }
                Err(why) => self.status = why,
            }
            self.talk = None;
        }
    }

    fn heard(&mut self, target: Channel, words: String) {
        self.park(self.tabs.target());
        self.review = Some(target);
        self.draft.set(&words);
        self.status = "Review the transcript before sending.";
    }

    pub(crate) fn mark_read(&mut self) {
        self.tabs.read();
    }

    pub(crate) fn cancel_talk(&mut self) -> bool {
        if self.talk.take().is_some() {
            self.status = "Recording cancelled.";
            return true;
        }
        false
    }

    pub(crate) fn dismiss_menu(&mut self) -> bool {
        self.menu.take().is_some()
    }

    pub(crate) fn dismiss_board(&mut self) -> bool {
        if self.dismiss_menu() || !matches!(std::mem::take(&mut self.board), InputBoard::Closed) {
            return true;
        }
        if self.review.take().is_some() {
            self.restore();
            return true;
        }
        false
    }

    pub(crate) fn update(
        &mut self,
        message: Message,
        controls: Option<&mut InputControls>,
        options: Options,
    ) -> Task<RoomMessage> {
        if self.talk.is_some() && !matches!(message, Message::TalkUp) {
            return Task::none();
        }
        match message {
            Message::Tab(selected) => {
                if self.tabs.choices(false).contains(&selected) {
                    let prior = self.target();
                    self.copy_whisper = None;
                    self.tabs.prefs.tab = selected;
                    self.tabs.read();
                    self.refresh_lines();
                    if self.change_draft(prior)
                        && let Some(controls) = controls
                    {
                        controls.cancel_chat();
                    }
                    self.dismiss_menu();
                }
            }
            Message::Menu(menu) => {
                if self.menu == Some(menu) {
                    self.dismiss_menu();
                } else if match menu {
                    Menu::Home => true,
                    Menu::Filters => self.tabs.selected().is_none(),
                    Menu::Send => {
                        self.review.is_none()
                            && (self.copy_whisper.is_some() || self.tabs.selected().is_none())
                    }
                    Menu::Talk => self.review.is_none() && self.copy_whisper.is_none(),
                } {
                    self.menu = Some(menu);
                    let items = self.options(menu);
                    let cursor = items
                        .iter()
                        .position(|row| row.selected)
                        .unwrap_or_default();
                    return crate::companion::focus::set("chat-menu")
                        .chain(self.focus_choice(cursor, items.len()));
                }
            }
            Message::Cursor(cursor) => {
                if let Some(menu) = self.menu {
                    return self.focus_choice(cursor, self.options(menu).len());
                }
            }
            Message::Close => {
                self.dismiss_menu();
            }
            Message::Filter(key) => {
                if self.menu == Some(Menu::Filters) && self.tabs.selected().is_none() {
                    if key.is_empty() {
                        let keys = self.tabs.filters();
                        let hidden = &mut self.tabs.prefs.hidden;
                        let show = keys.iter().any(|(k, _)| hidden.contains(k));
                        for (key, _) in keys {
                            if show {
                                hidden.remove(&key);
                            } else {
                                hidden.insert(key);
                            }
                        }
                    } else if !self.tabs.prefs.hidden.remove(&key) {
                        self.tabs.prefs.hidden.insert(key);
                    }
                    self.refresh_lines();
                }
            }
            Message::Target(menu, channel) => {
                if self.menu == Some(menu)
                    && self.tabs.can.allows(&channel)
                    && self.review.is_none()
                {
                    if menu == Menu::Send
                        && (self.copy_whisper.is_some() || self.tabs.selected().is_none())
                    {
                        let prior = self.target();
                        if self.copy_whisper.take().is_some() {
                            self.tabs.prefs.tab = None;
                            self.tabs.read();
                            self.refresh_lines();
                        }
                        self.tabs.all = channel;
                        if self.change_draft(prior)
                            && let Some(controls) = controls
                        {
                            controls.cancel_chat();
                        }
                    } else if menu == Menu::Talk && self.copy_whisper.is_none() {
                        self.tabs.prefs.talk = channel;
                    }
                    self.dismiss_menu();
                }
            }
            Message::Suggestion(pick) => {
                self.draft.pick(pick, true);
                self.status = "";
            }
            Message::TalkDown(target) => {
                if self.review.is_none()
                    && self.copy_whisper.is_none()
                    && self.menu.is_none()
                    && target == self.tabs.prefs.talk
                    && self.tabs.can.allows(&target)
                {
                    match Talk::start() {
                        Ok(talk) => {
                            self.talk = Some((target, talk));
                            self.status = "Release to transcribe.";
                        }
                        Err(why) => self.status = why,
                    }
                }
            }
            Message::TalkUp => {
                if let Some((_, talk)) = &mut self.talk {
                    talk.release();
                    self.status = "Transcribing locally…";
                }
            }
            Message::CancelSpeech => {
                if self.review.take().is_some() {
                    self.restore();
                }
            }
            Message::Send(capture, channel, body) => {
                if self.menu.is_none()
                    && self.copy_whisper.is_none()
                    && channel == self.target()
                    && body == self.draft.text()
                    && self.tabs.can.allows(&channel)
                    && let Some(controls) = controls
                {
                    self.draft.finish(options, &self.local);
                    if self.draft.text() != body {
                        self.status = "Review the corrected draft before sending.";
                        return Task::none();
                    }
                    self.status = match controls.submit_chat(capture, channel, body) {
                        Ok(()) => {
                            self.submission = Some(if self.review.is_some() {
                                Submission::Transcript
                            } else {
                                Submission::Typed
                            });
                            "Waiting for WoW to confirm…"
                        }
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
                text(tr(label)).size(size).center(),
                matches!(self.board, InputBoard::Keyboard(_)),
            ),
            RoomMessage::Chat(Message::ToggleKeyboard),
            id,
        )
    }

    pub(crate) fn voice_controls(&self) -> Option<Pane<'static>> {
        (self.copy_whisper.is_none()).then(|| {
            if self.review.is_some() {
                press(
                    action(text(tr("Cancel")).size(16).center(), false),
                    RoomMessage::Chat(Message::CancelSpeech),
                )
            } else {
                let target = self
                    .talk
                    .as_ref()
                    .map_or(&self.tabs.prefs.talk, |(target, _)| target);
                let recording = self.talk.as_ref().is_some_and(|(_, talk)| talk.recording());
                row![
                    press_button(
                        action(
                            text(tr(if recording {
                                "Listening"
                            } else {
                                "Hold to Talk"
                            }))
                            .size(15),
                            recording
                        ),
                        RoomMessage::Chat(Message::TalkDown(target.clone())),
                        RoomMessage::Chat(Message::TalkUp),
                    ),
                    press(
                        action(
                            text(format!("{}  ▴", view::shorten(&target.caption(), 18)))
                                .shaping(text::Shaping::Advanced)
                                .color(target.tint())
                                .size(15),
                            false
                        ),
                        RoomMessage::Chat(Message::Menu(Menu::Talk))
                    ),
                ]
                .spacing(4)
                .into()
            }
        })
    }

    pub(crate) fn view<'a>(
        &'a self,
        width: f32,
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
        let copy = action(text(tr("Copy draft")).size(16).center(), false);
        let copy: Pane<'_> = if can_copy {
            press(copy, RoomMessage::Chat(Message::Copy))
        } else {
            copy.into()
        };
        let capture = controls.and_then(InputControls::chat_capture);
        let hint = self
            .copy_whisper
            .as_ref()
            .map(|name| format!("Paste the draft into a whisper to {name} in WoW."));
        let status = if !self.status.is_empty() {
            self.status
        } else if let Some(hint) = &hint {
            hint
        } else if !self.tabs.can.allows(&self.target()) {
            "This chat is no longer available."
        } else if controls.is_none() {
            "Copy the draft and paste it into chat in WoW."
        } else if capture.is_none() {
            "Waiting for WoW chat…"
        } else {
            "Choose Send to post this message in WoW."
        };
        let send = controls.filter(|_| self.copy_whisper.is_none()).map(|_| {
            let button = action(text(tr("Send")).size(16).center(), true);
            if let Some(capture) = capture
                .filter(|_| can_copy && self.talk.is_none() && self.tabs.can.allows(&self.target()))
            {
                confirm_button(
                    button,
                    RoomMessage::Chat(Message::Send(capture, self.target(), draft.clone())),
                )
            } else {
                button.into()
            }
        });
        let control = |label: &'static str, selected, message| {
            press(
                action(text(tr(label)).size(16).center(), selected),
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
                text(format!(
                    "{} / {MAX_DRAFT_BYTES} {}",
                    draft.len(),
                    tr("bytes")
                ))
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
            self.feed(CHAT_LINE_PX / ui_scale, width),
            container(
                column![
                    row![
                        self.chip(),
                        TextEditor::new(&self.draft.content)
                            .placeholder(tr("Write a chat draft"))
                            .font(skin::body_font())
                            .size(CHAT_DRAFT_PX / ui_scale)
                            .line_height(DRAFT_LINE_HEIGHT)
                            .padding(DRAFT_PADDING_PX / ui_scale)
                            .height(height / ui_scale)
                            .on_action(|edit| RoomMessage::Chat(Message::Edit(edit)))
                    ]
                    .spacing(7)
                    .align_y(iced::Alignment::Center),
                    tools,
                    Row::new()
                        .push_maybe(
                            (layout == Layout::Room)
                                .then(|| self.voice_controls())
                                .flatten()
                        )
                        .push(
                            text(tr(error.unwrap_or(status)).to_owned())
                                .size(15)
                                .color(MUTED)
                                .width(Fill)
                        )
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
        let _ = chat.update(Message::Tab(Some(Channel::Say)), None, Options::default());
        assert!(chat.dismiss_board());
        assert_eq!(chat.draft.text(), "I Ready");
    }

    fn act(chat: &mut State, message: Message) {
        let _ = chat.update(message, None, Options::default());
    }

    fn target(chat: &mut State, menu: Menu, channel: Channel) {
        act(chat, Message::Menu(menu));
        act(chat, Message::Target(menu, channel));
    }

    #[test]
    fn group_changes_move_all_but_never_move_a_draft_to_another_recipient() {
        let mut chat = State::default();
        let report =
            |party, raid| serde_json::json!({"s":1,"can":{"party":party,"raid":raid,"guild":true}});
        chat.observe(&report(true, false), true);
        assert_eq!(chat.target(), Channel::Party);
        act(&mut chat, Message::Phrase("Ready"));
        target(&mut chat, Menu::Send, Channel::Say);
        chat.observe(&report(true, false), true);
        assert_eq!(chat.target(), Channel::Say);
        assert!(chat.draft.text().is_empty());
        act(&mut chat, Message::Tab(Some(Channel::Guild)));
        chat.observe(&report(true, true), true);
        assert_eq!(chat.target(), Channel::Guild);
        act(&mut chat, Message::Tab(None));
        assert_eq!(chat.target(), Channel::Raid);
        act(&mut chat, Message::Tab(Some(Channel::Party)));
        assert_eq!(chat.draft.text(), "Ready");
        chat.observe(&report(false, false), true);
        assert_eq!(chat.band().0, "All");
        assert_eq!(chat.target(), Channel::Say);
        assert!(chat.draft.text().is_empty());
        chat.observe(&Value::Null, false);
        assert!(chat.parked.is_empty());
    }

    #[test]
    fn new_chat_sessions_do_not_inherit_drafts_or_learned_words() {
        let mut state = State::default();
        let doc = serde_json::json!({"s":"first","can":{"party":true,"raid":false}});
        state.observe(&doc, true);
        state.draft.set("draft");
        state.learned.push("zorbles".into());
        state.observe(&doc, true);
        assert_eq!(state.draft.text(), "draft");
        state.observe(&serde_json::json!({"s":"second"}), true);
        assert!(state.draft.text().is_empty());
        assert!(state.learned.is_empty());
        assert_eq!(state.target(), Channel::Say);
    }

    #[test]
    fn hold_to_talk_review_keeps_the_intended_whisper_and_restores_typed_text() {
        let mut chat = State::default();
        let report = |party, last| {
            serde_json::json!({"s":2,"can":{"party":party,"raid":false},
            "lines":[{"i":1,"ch":"whisper","who":"Bo"},{"i":2,"ch":"whisper","who":"El"},
                     {"i":last,"ch":"whisper","who":"Ty"}]})
        };
        chat.observe(&report(false, 3), true);
        let bo = Channel::Whisper("Bo".into());
        target(&mut chat, Menu::Talk, bo.clone());
        chat.draft.set("Private draft");
        chat.heard(bo.clone(), "Ready".into());
        chat.observe(&report(true, 4), true);
        assert_eq!(chat.target(), bo);
        assert_eq!(chat.draft.text(), "Ready");
        assert_eq!(chat.preferences().talk, bo);
        act(&mut chat, Message::CancelSpeech);
        assert_eq!(chat.target(), Channel::Party);
        assert_eq!(chat.draft.text(), "");
        act(&mut chat, Message::Tab(Some(Channel::Say)));
        assert_eq!(chat.draft.text(), "Private draft");
    }

    #[test]
    fn home_and_chat_share_full_tab_filters_and_only_all_allows_a_picker() {
        let mut chat = State::default();
        let doc = serde_json::json!({"s":4,"can":{"party":true,"raid":true,"guild":true,
            "chans":[{"i":2,"n":"Trade - City"},{"i":1,"n":"General"},{"i":4,"n":"Trade"}]},
            "lines":[{"i":1,"ch":"officer","text":"officer line"},{"i":2,"ch":"guild","text":"guild line"},
             {"i":3,"ch":"channel","chan":"5. Trade - City","text":"rejoined"},
             {"i":4,"ch":"instance_chat","text":"instance"},{"i":5,"ch":"emote","text":"waves"}]});
        chat.observe(&doc, true);
        assert_eq!(
            chat.tabs.choices(false),
            vec![
                None,
                Some(Channel::Say),
                Some(Channel::Party),
                Some(Channel::Raid),
                Some(Channel::Guild),
                Some(Channel::Named("General".into())),
                Some(Channel::Named("Trade".into()))
            ]
        );
        assert!(chat.band().2);
        act(&mut chat, Message::Menu(Menu::Filters));
        act(&mut chat, Message::Filter(String::new()));
        assert_eq!(chat.lines().count(), 0);
        act(&mut chat, Message::Close);
        target(&mut chat, Menu::Send, Channel::Yell);
        act(&mut chat, Message::Menu(Menu::Home));
        act(&mut chat, Message::Tab(Some(Channel::Guild)));
        assert_eq!(chat.band().0, "Guild");
        assert_eq!(chat.lines().count(), 2);
        assert!(!chat.tabs.unread(&Some(Channel::Guild)));
        act(&mut chat, Message::Menu(Menu::Filters));
        assert!(!chat.menu_open());
        target(&mut chat, Menu::Send, Channel::Raid);
        assert_eq!(chat.target(), Channel::Guild);
        for (channel, message) in [
            (Channel::Party, "instance"),
            (Channel::Say, "waves"),
            (Channel::Named("Trade".into()), "rejoined"),
        ] {
            act(&mut chat, Message::Tab(Some(channel)));
            assert!(chat.lines().next().unwrap().0.contains(message));
        }
        act(&mut chat, Message::Tab(None));
        assert_eq!(chat.target(), Channel::Yell);
    }

    #[test]
    fn whispers_merge_both_directions_but_never_cross_realms_or_follow_list_indices() {
        let mut chat = State::default();
        let doc = serde_json::json!({"s":1,"lines":[
            {"i":1,"ch":"whisper","who":"Old"},{"i":2,"ch":"whisper","who":"Eve"},
            {"i":3,"ch":"whisper","who":"Bob"},{"i":4,"ch":"whisper","who":"Jay"},
            {"i":5,"ch":"whisper","who":"Zoe-A"},{"i":6,"ch":"whisper","who":"Zoe-B"},
            {"i":7,"ch":"whisper","who":"Ada","text":"hello"},
            {"i":8,"ch":"whisper","who":"Ada Realm","dir":"out","text":"hi"},
            {"i":9,"ch":"whisper","who":"Battle.net friend"},
            {"i":10,"ch":"whisper","who":"Beacon","bn":true}]});
        chat.observe(&doc, true);
        let whisper = |name: &str| Some(Channel::Whisper(name.to_owned()));
        assert_eq!(
            &chat.tabs.choices(false)[2..],
            &[whisper("Ada-Realm"), whisper("Zoe-B"), whisper("Zoe-A")]
        );
        assert_eq!(chat.options(Menu::Send).len(), 8);
        act(&mut chat, Message::Tab(whisper("Ada-Realm")));
        assert_eq!(chat.lines().count(), 2);
        chat.draft.set("Secret");
        chat.observe(
            &serde_json::json!({"s":1,"lines":[{"i":11,"ch":"whisper","who":"Bob"}]}),
            true,
        );
        assert_eq!(chat.target(), whisper("Ada-Realm").unwrap());
        act(&mut chat, Message::Tab(whisper("Bob")));
        assert!(chat.draft.text().is_empty());
        assert!(
            !serde_json::to_string(chat.preferences())
                .unwrap()
                .contains("Secret")
        );
    }

    #[test]
    fn picker_and_draft_keep_the_exact_target_when_recent_partners_reorder() {
        use crate::input_controls::PadPress;
        use crate::platform::PadButton;
        let mut chat = State::default();
        let report = |i, who| serde_json::json!({"s":1,"lines":[{"i":i,"ch":"whisper","who":who}]});
        chat.observe(&report(1, "Ada"), true);
        target(&mut chat, Menu::Send, Channel::Whisper("Ada".into()));
        chat.draft.set("Hello Ada");
        act(&mut chat, Message::Menu(Menu::Send));
        chat.observe(&report(2, "Ada-Realm"), true);
        chat.observe(&report(3, "Bo"), true);
        let accept = chat
            .navigate(PadPress::Navigate(PadButton::Accept))
            .unwrap();
        act(&mut chat, accept);
        assert_eq!(chat.target(), Channel::Whisper("Ada".into()));
        assert_eq!(chat.draft.text(), "Hello Ada");
        target(&mut chat, Menu::Send, Channel::Whisper("Ada-Realm".into()));
        assert_eq!(chat.target(), Channel::Whisper("Ada-Realm".into()));
        assert!(chat.draft.text().is_empty());
        assert_eq!(
            chat.parked[&Channel::Whisper("Ada".into())].text(),
            "Hello Ada"
        );
    }

    #[test]
    fn whisper_from_a_menu_stays_copy_only_and_parks_each_draft_on_exit() {
        let mut chat = State::default();
        act(&mut chat, Message::Phrase("Ready"));
        chat.whisper("Scout-Hills");
        assert_eq!(chat.copy_whisper.as_deref(), Some("Scout-Hills"));
        assert!(chat.draft.text().is_empty());
        act(&mut chat, Message::Phrase("One moment"));
        chat.whisper("Scout-Valley");
        assert!(chat.draft.text().is_empty());
        chat.whisper("Scout-Hills");
        assert_eq!(chat.draft.text(), "One moment");
        chat.leave();
        assert_eq!(chat.draft.text(), "Ready");
        assert!(chat.copy_whisper.is_none());
        chat.whisper("Scout-Hills");
        let recipient = Channel::Whisper("Scout-Hills".into());
        target(&mut chat, Menu::Send, recipient.clone());
        assert!(chat.copy_whisper.is_none());
        assert_eq!(chat.target(), recipient);
        assert_eq!(chat.draft.text(), "One moment");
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

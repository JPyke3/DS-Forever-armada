use super::typing::{Editor, Options, Pick};
use super::{Message, Pane, action, press, skin, tr};
use crate::input_controls::PadPress;
use crate::keyboard::{self, Board};
use crate::platform::touch::TouchKey;
use iced::Fill;
use iced::widget::text_editor::{self, Action, Edit};
use iced::widget::{column, row, text};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub(crate) enum Event {
    Edit(Action),
    Toggle,
    Clear,
    Key(keyboard::Message),
    Pick(Pick),
}

#[derive(Default)]
pub(super) struct Search {
    editor: Editor,
    board: Option<Board>,
    names: Vec<String>,
    words: Vec<String>,
}

impl Search {
    pub fn query(&self) -> String {
        self.editor.text()
    }

    pub fn set_query(&mut self, query: &str) {
        self.editor.set(query);
    }

    pub fn open(&mut self, names: Vec<String>) {
        if self.board.is_some() {
            return;
        }
        self.board = Some(Board::chat());
        self.words = names
            .iter()
            .flat_map(|n| n.split_whitespace().map(str::to_owned))
            .collect();
        self.names = names;
        self.editor
            .apply(Action::SelectAll, Options::default(), &[]);
    }

    pub fn dismiss(&mut self) -> bool {
        if self.board.take().is_none() {
            return false;
        }
        self.names.clear();
        self.words.clear();
        self.editor.apply(
            Action::Move(text_editor::Motion::DocumentEnd),
            Options::default(),
            &[],
        );
        true
    }

    pub fn is_open(&self) -> bool {
        self.board.is_some()
    }

    pub fn navigate(&mut self, press: PadPress) -> Option<Event> {
        let board = self.board.as_mut()?;
        Some(Event::Key(match press {
            PadPress::Start => keyboard::Message::Close,
            PadPress::Navigate(button) => board.navigate(button)?,
            _ => return None,
        }))
    }

    pub fn update(
        &mut self,
        event: Event,
        options: Options,
        names: impl FnOnce() -> Vec<String>,
    ) -> bool {
        let before = self.query();
        match event {
            Event::Toggle => {
                if !self.dismiss() {
                    self.open(names());
                }
            }
            Event::Edit(Action::Click(_) | Action::SelectWord | Action::SelectLine)
                if !self.is_open() =>
            {
                self.open(names());
            }
            Event::Key(keyboard::Message::Close) | Event::Edit(Action::Edit(Edit::Enter)) => {
                self.dismiss();
            }
            Event::Key(key) => {
                let edit = match self.board.as_mut().and_then(|board| board.key(key)) {
                    Some(TouchKey::Character(ch)) => Edit::Insert(ch),
                    Some(TouchKey::Backspace) => Edit::Backspace,
                    _ => return false,
                };
                self.editor.apply(Action::Edit(edit), options, &self.words);
            }
            Event::Edit(mut action) => {
                if let Action::Edit(Edit::Paste(paste)) = &mut action {
                    *paste = Arc::new(paste.lines().collect::<Vec<_>>().join(" "));
                }
                self.editor.apply(action, options, &self.words);
            }
            Event::Clear => self.editor.set(""),
            Event::Pick(pick) if self.is_open() => self.editor.pick(pick, false),
            Event::Pick(_) => return false,
        }
        self.query() != before
    }

    pub fn field(&self, placeholder: &'static str, focused: bool) -> Pane<'_> {
        text_editor::TextEditor::new(&self.editor.content)
            .placeholder(placeholder)
            .on_action(|a| Message::Search(Event::Edit(a)))
            .height(36)
            .padding(6)
            .size(16)
            .style(move |theme, status| {
                let mut style = text_editor::default(theme, status);
                let colors = skin::colors(theme);
                style.background = colors.panel.into();
                style.value = colors.text;
                style.placeholder = colors.muted;
                if focused || status == text_editor::Status::Focused {
                    style.border = crate::companion::focus::border();
                } else {
                    style.border.color = if self.is_open() {
                        colors.accent
                    } else {
                        colors.edge
                    };
                }
                style
            })
            .into()
    }

    pub fn tools(&self, placeholder: &'static str, focused: bool) -> Pane<'_> {
        row![
            self.field(placeholder, focused),
            press(
                action(text(tr("Keyboard")).size(15), self.is_open()),
                Message::Search(Event::Toggle)
            ),
        ]
        .push_maybe((!self.query().is_empty()).then(|| {
            press(
                action(text(tr("Clear")).size(15), false),
                Message::Search(Event::Clear),
            )
        }))
        .spacing(6)
        .align_y(iced::Alignment::Center)
        .width(Fill)
        .into()
    }

    pub fn keyboard(&self, options: Options) -> Option<Pane<'_>> {
        let board = self.board.as_ref()?;
        let strip = self
            .editor
            .strip(options, &self.names, &self.words, |pick| {
                Message::Search(Event::Pick(pick))
            });
        let status = if self.editor.content.selection().is_some() {
            "Selection will be replaced"
        } else {
            ""
        };
        Some(
            column![]
                .push_maybe(strip)
                .push(board.view("Search", status, keyboard::Layout::Chat, |key| {
                    Message::Search(Event::Key(key))
                }))
                .spacing(4)
                .into(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyboard::Message::{Backspace, Character, Close};

    fn update(search: &mut Search, event: Event) -> bool {
        search.update(event, Options::default(), || {
            vec!["Café Gloves".into(), "Higuys Hood".into()]
        })
    }

    #[test]
    fn reopening_selects_the_whole_query_once_for_touch_and_physical_keys() {
        let mut s = Search::default();
        update(&mut s, Event::Toggle);
        update(&mut s, Event::Pick(Pick::Phrase("Café Gloves".into())));
        assert_eq!(s.query(), "Café Gloves");
        assert!(!update(&mut s, Event::Key(Close)));
        let click = Event::Edit(Action::Click(iced::Point::ORIGIN));
        assert!(!update(&mut s, click.clone()));
        assert_eq!(s.editor.content.selection().as_deref(), Some("Café Gloves"));
        assert!(update(&mut s, Event::Key(Character('h'))));
        s.open(vec![]);
        update(&mut s, Event::Key(Character('i')));
        assert_eq!(s.query(), "hi");
        update(&mut s, Event::Key(Close));
        update(&mut s, Event::Toggle);
        update(&mut s, Event::Edit(Action::Edit(Edit::Insert('é'))));
        assert_eq!(s.query(), "é");
        update(&mut s, Event::Edit(Action::Edit(Edit::Enter)));
        assert!(!s.is_open());
        update(&mut s, click);
        assert!(update(&mut s, Event::Key(Backspace)));
        assert_eq!(s.query(), "");
    }

    #[test]
    fn search_uses_game_names_respects_preferences_and_keeps_paste_on_one_line() {
        let mut s = Search::default();
        update(&mut s, Event::Toggle);
        for ch in "higuys teh ".chars() {
            update(&mut s, Event::Key(Character(ch)));
        }
        assert_eq!(s.query(), "higuys the ");
        update(&mut s, Event::Key(Backspace));
        assert_eq!(s.query(), "higuys teh ");
        update(&mut s, Event::Clear);
        for ch in "teh ".chars() {
            s.update(
                Event::Key(Character(ch)),
                Options {
                    autocorrect: false,
                    suggestions: false,
                },
                Vec::new,
            );
        }
        assert_eq!(s.query(), "teh ");
        update(
            &mut s,
            Event::Edit(Action::Edit(Edit::Paste(Arc::new("Blue\r\nGloves".into())))),
        );
        assert_eq!(s.query(), "teh Blue Gloves");
    }
}

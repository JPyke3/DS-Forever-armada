mod dictionary;

use super::{Message, Pane, action, press};
use iced::Fill;
use iced::widget::{
    Row, text,
    text_editor::{Action, Content, Edit, Motion},
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub(crate) struct Options {
    pub suggestions: bool,
    pub autocorrect: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            suggestions: true,
            autocorrect: true,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Pick {
    Word(String),
    Phrase(String),
}

impl Pick {
    fn label(&self) -> &str {
        match self {
            Self::Word(s) | Self::Phrase(s) => s,
        }
    }
}

fn letter(c: char) -> bool {
    c.is_alphanumeric() || c == '\''
}

fn guarded(line: &str, start: usize, word: &str) -> bool {
    let before = &line[..start];
    let token = before.split_whitespace().next_back().unwrap_or_default();
    line.trim_start().starts_with('/')
        || line.contains('|')
        || before.rfind('[') > before.rfind(']')
        || (!before.ends_with(char::is_whitespace) && token.contains(['@', '.', ':', '/']))
        || word.chars().any(char::is_numeric)
        || word.chars().skip(1).any(char::is_uppercase)
        || (word.starts_with(char::is_uppercase)
            && !before.trim().is_empty()
            && !before.trim_end().ends_with(['.', '!', '?']))
}

fn match_case(word: &str, replacement: &str) -> String {
    let mut result = replacement.to_string();
    if word.starts_with(char::is_uppercase)
        && let Some(first) = result.get_mut(..1)
    {
        first.make_ascii_uppercase();
    }
    result
}

pub(super) fn learn(sent: &str, known: &[String], learned: &mut Vec<String>) {
    for (index, w) in sent.match_indices(char::is_alphabetic) {
        if index > 0 && sent[..index].ends_with(letter) {
            continue;
        }
        let word = sent[index..].split(|c| !letter(c)).next().unwrap_or(w);
        let token = sent[index..]
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .trim_end_matches(['.', ',', '!', '?']);
        if !(2..=24).contains(&word.len())
            || token.contains(['@', '.', ':', '/'])
            || guarded(sent, index, word)
        {
            continue;
        }
        let lower = word.to_lowercase();
        if !dictionary::known(&lower)
            && !known
                .iter()
                .chain(learned.iter())
                .any(|name| name.eq_ignore_ascii_case(&lower))
        {
            learned.insert(0, lower);
            learned.truncate(128);
        }
    }
}

#[derive(Default)]
pub(super) struct Editor {
    pub content: Content,
    undo: Option<(String, usize)>,
}

impl Editor {
    pub fn set(&mut self, text: &str) {
        self.undo = None;
        self.content = Content::with_text(text);
        self.content.perform(Action::Move(Motion::DocumentEnd));
    }

    pub fn text(&self) -> String {
        self.content
            .lines()
            .map(|l| l.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn word(&self) -> Option<String> {
        if self.content.selection().is_some() {
            return None;
        }
        let (row, end) = self.content.cursor_position();
        let line = self.content.line(row)?;
        if line[end..].starts_with(letter) {
            return None;
        }
        let word = line[..end]
            .rsplit(|c| !letter(c))
            .next()?
            .trim_start_matches('\'');
        (!word.is_empty() && !guarded(&line, end - word.len(), word)).then(|| word.to_owned())
    }

    fn replace(&mut self, count: usize, replacement: String) {
        for _ in 0..count {
            self.content.perform(Action::Select(Motion::Left));
        }
        self.content
            .perform(Action::Edit(Edit::Paste(Arc::new(replacement))));
    }

    fn correction(&self, local: &[String]) -> Option<(String, String)> {
        let word = self.word()?;
        if local.iter().any(|v| v.eq_ignore_ascii_case(&word)) {
            return None;
        }
        let fix = dictionary::correction(&word.to_ascii_lowercase())?;
        let fix = match_case(&word, &fix);
        Some((word, fix))
    }

    pub fn finish(&mut self, options: Options, local: &[String]) {
        self.undo = None;
        if options.autocorrect
            && let Some((word, fix)) = self.correction(local)
        {
            self.replace(word.len(), fix);
        }
    }

    pub fn apply(&mut self, edit: Action, options: Options, local: &[String]) {
        let undo = self.undo.take();
        if let Action::Edit(Edit::Backspace) = edit
            && let Some((typed, count)) = undo
        {
            self.replace(count, typed);
            return;
        }
        if options.autocorrect
            && let Action::Edit(Edit::Insert(ch @ (' ' | ',' | '!' | '?'))) = edit
            && let Some((word, fix)) = self.correction(local)
        {
            self.undo = Some((format!("{word}{ch}"), fix.len() + 1));
            self.replace(word.len(), format!("{fix}{ch}"));
            return;
        }
        self.content.perform(edit);
    }

    pub fn pick(&mut self, pick: Pick, space: bool) {
        self.undo = None;
        match pick {
            Pick::Phrase(p) => self.set(&p),
            Pick::Word(mut w) => {
                if let Some(word) = self.word() {
                    let (row, at) = self.content.cursor_position();
                    if space
                        && !self
                            .content
                            .line(row)
                            .is_some_and(|line| line[at..].starts_with(' '))
                    {
                        w.push(' ');
                    }
                    self.replace(word.chars().count(), w);
                }
            }
        }
    }

    fn suggestions(&self, phrases: &[String], local: &[String]) -> Vec<Pick> {
        let mut result = Vec::new();
        let mut add = |p: Pick| {
            if result.len() < 3
                && !result
                    .iter()
                    .any(|s: &Pick| s.label().eq_ignore_ascii_case(p.label()))
            {
                result.push(p);
            }
            result.len() == 3
        };
        if !phrases.is_empty() && self.content.selection().is_none() {
            let query = self.text();
            let lower = query.trim().to_lowercase();
            if !lower.is_empty() && self.content.cursor_position() == (0, query.len()) {
                let mut matches =
                    phrases
                        .iter()
                        .filter_map(|name| {
                            let n = name.to_lowercase();
                            (n != lower && lower.split_whitespace().all(|w| n.contains(w)))
                                .then_some((!n.starts_with(&lower), name.len(), name))
                        })
                        .collect::<Vec<_>>();
                matches.sort_unstable();
                for (_, _, name) in matches {
                    if add(Pick::Phrase(name.clone())) {
                        return result;
                    }
                }
            }
        }
        let Some(word) = self.word() else {
            return result;
        };
        if let Some((_, fix)) = self.correction(local)
            && add(Pick::Word(fix))
        {
            return result;
        }
        let prefix = word.to_lowercase();
        for v in local
            .iter()
            .map(String::as_str)
            .chain(dictionary::completions())
        {
            if v.len() > word.len()
                && v.get(..word.len())
                    .is_some_and(|p| p.eq_ignore_ascii_case(&prefix))
                && add(Pick::Word(match_case(&word, v)))
            {
                break;
            }
        }
        result
    }

    pub fn strip(
        &self,
        options: Options,
        phrases: &[String],
        local: &[String],
        message: impl Fn(Pick) -> Message,
    ) -> Option<Pane<'static>> {
        if !options.suggestions {
            return None;
        }
        let picks = self.suggestions(phrases, local);
        if picks.is_empty() {
            return None;
        }
        Some(
            Row::with_children(picks.into_iter().map(|p| {
                press(
                    action(
                        text(p.label().to_owned()).size(16).center().width(Fill),
                        false,
                    )
                    .height(34)
                    .width(Fill),
                    message(p),
                )
            }))
            .spacing(5)
            .into(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn type_line(text: &str) -> Editor {
        let mut e = Editor::default();
        for c in text.chars() {
            e.apply(Action::Edit(Edit::Insert(c)), Options::default(), &[]);
        }
        e
    }

    #[test]
    fn editing_at_the_caret_keeps_the_suffix_and_allows_one_backspace_undo() {
        let mut e = Editor::default();
        e.set("Higuys later");
        e.content.perform(Action::Move(Motion::Home));
        for _ in 0..6 {
            e.content.perform(Action::Move(Motion::Right));
        }
        e.apply(Action::Edit(Edit::Insert('!')), Options::default(), &[]);
        assert_eq!(e.text(), "Hi guys! later");
        e.apply(Action::Edit(Edit::Backspace), Options::default(), &[]);
        assert_eq!(e.text(), "Higuys! later");
        assert_eq!(e.content.cursor_position(), (0, 7));
        e.apply(Action::Edit(Edit::Backspace), Options::default(), &[]);
        assert_eq!(e.text(), "Higuys later");
    }

    #[test]
    fn corrections_respect_names_addresses_numbers_commands_and_preferences() {
        assert_eq!(type_line("Teh THNKS ").text(), "The THNKS ");
        for s in [
            "hi Higuys ",
            "/p teh ",
            "x@higuys ",
            "https://teh ",
            "[higuys ",
            "teh5 ",
            "a|higuys ",
            "go iPhone ",
        ] {
            assert_eq!(type_line(s).text(), s);
        }
        let mut e = type_line("higuys");
        assert_eq!(e.suggestions(&[], &[])[0].label(), "hi guys");
        e.finish(Options::default(), &["Higuys".into()]);
        assert_eq!(e.text(), "higuys");
        e.apply(
            Action::Edit(Edit::Insert(' ')),
            Options {
                autocorrect: false,
                suggestions: true,
            },
            &[],
        );
        assert_eq!(e.text(), "higuys ");
        e.set("thankyou");
        e.finish(Options::default(), &[]);
        assert_eq!(e.text(), "thank you");
    }

    #[test]
    fn suggestions_replace_just_the_word_and_learning_excludes_guarded_text() {
        let mut learned = Vec::new();
        learn(
            "zorbles Higuys user@woofoo.net hi9 meepfoo.com JJJ",
            &[],
            &mut learned,
        );
        assert_eq!(learned, ["zorbles"]);
        let mut e = type_line("hello zor");
        let pick = e.suggestions(&[], &learned).remove(0);
        e.pick(pick, true);
        assert_eq!(e.text(), "hello zorbles ");
    }
}

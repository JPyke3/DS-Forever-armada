use super::*;
use crate::input_controls::interact::Action;
use crate::world::Dialog;
use iced::widget::{button, column, scrollable};

#[derive(Default)]
pub(super) struct State {
    revision: u64,
    pub(super) down: Option<Named>,
}

impl State {
    pub(super) fn observe(&mut self, event: &LogObservation<'_>) {
        match event {
            LogObservation::Document(doc, _) => match doc.get("type").and_then(Value::as_str) {
                Some("dialogs" | "bye" | "hello" | "load") => self.interrupt(),
                _ => {}
            },
            LogObservation::Restart | LogObservation::Invalidated => self.interrupt(),
        }
    }

    pub(super) fn interrupt(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
}

impl Companion {
    pub(super) fn covered(&self) -> bool {
        self.power == Power::Idle
            && self.log.world.in_world
            && self.log.world.docs.dialog().is_some()
    }

    pub(super) fn modal_key(&mut self, key: Named, pressed: bool) {
        let key_name = match key {
            Named::Enter | Named::Space => "PAD1",
            Named::Escape | Named::Backspace => "PAD2",
            _ => return,
        };
        if !pressed {
            if self.interact.down == Some(key) {
                self.interact.down = None;
            }
            return;
        }
        if self.interact.down.is_some() {
            return;
        }
        self.interact.down = Some(key);
        if let Some(slot) = self
            .log
            .world
            .docs
            .dialog()
            .and_then(|d| d.answer(key_name))
        {
            self.modal_action(self.interact.revision, Action::Answer(slot));
        }
    }

    pub(super) fn modal_action(&mut self, revision: u64, action: Action) {
        if self.covered()
            && self.interact.revision == revision
            && let Some(controls) = &mut self.controls
        {
            controls.interact(&self.log.world.docs, action);
        }
    }

    pub(super) fn modal_view(&self) -> Option<Element<'_, Message>> {
        if !self.covered() {
            return None;
        }
        let dialog = self.log.world.docs.dialog()?;
        let card = self.dialog_card(dialog);
        Some(
            opaque(container(card).center(Fill).padding(16).style(|_| {
                container::Style::default().background(Color::from_rgba8(0, 0, 0, 0.68))
            }))
            .into(),
        )
    }

    fn dialog_card<'a>(&'a self, d: &'a Dialog) -> Element<'a, Message> {
        let mut content = column![skin::heading(
            d.text.as_deref().unwrap_or("World of Warcraft"),
            23
        ),]
        .spacing(14);
        if let Some(sub) = &d.sub {
            content = content.push(text(sub.as_str()).size(17));
        }
        if let Some(seconds) = d.seconds_left {
            content = content.push(text(format!("{seconds} s")).style(skin::muted_text));
        }
        if !d.focused
            && !d.pad_ab
            && let Some(key) = &d.focus_key
        {
            content = content.push(text(format!("{key}  Focus dialog")));
        }
        let mut choices = row![].spacing(10);
        for b in &d.buttons {
            let label = b.label.as_deref().unwrap_or("…");
            let primary = d.answer("PAD1") == Some(b.slot);
            let hint = if primary {
                "A   "
            } else if d.answer("PAD2") == Some(b.slot) {
                "B   "
            } else {
                ""
            };
            let face = button(text(format!("{hint}{label}")).size(17))
                .padding([10, 18])
                .style(move |theme, status| {
                    skin::button_style(
                        theme,
                        if primary {
                            skin::Button::Selected
                        } else {
                            skin::Button::Bronze
                        },
                        status,
                    )
                });
            let choice = if self.controls.is_some()
                && self
                    .log
                    .world
                    .docs
                    .dialogs
                    .as_ref()
                    .is_some_and(|d| d.touch)
                && d.cell(b.slot).is_some()
            {
                focus::confirm_button(
                    face,
                    Message::Interact(self.interact.revision, Action::Answer(b.slot)),
                )
            } else {
                face.into()
            };
            choices = choices.push(choice);
        }
        content = content.push(choices.wrap());
        if let Some(status) = self
            .controls
            .as_ref()
            .and_then(InputControls::interact_error)
        {
            content = content.push(text(status).style(skin::muted_text));
        }
        container(scrollable(content).height(iced::Shrink))
            .max_width(480)
            .max_height(self.viewport.height - 40.)
            .padding(24)
            .style(skin::panel)
            .into()
    }
}

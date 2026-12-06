use std::fmt::Display;

use iced::widget::{Column, Row, button, column, container, text};
use iced::{Element, Fill, Task};

use super::{Event, Message, focus};
use crate::appearance::{
    Accent, Appearance, Art, Choice, Presentation, Preset, Shade, Text, Tint, Trim,
};
use crate::skin;

const PICKER: &str = "settings-theme-picker";
const FIRST_PRESET: &str = "settings-theme-classic";

#[derive(Clone, Copy, Debug)]
pub(in crate::companion) enum Action {
    Toggle,
    Choose(Choice),
}

pub(in crate::companion) struct Picker {
    appearance: Appearance,
    pub presentation: Presentation,
    open: bool,
    feedback: Option<String>,
}

impl Picker {
    pub fn new() -> Self {
        let appearance = Appearance::read();
        Self {
            appearance,
            presentation: appearance.presentation(),
            open: false,
            feedback: None,
        }
    }

    pub fn preset(&self) -> Preset {
        self.appearance.preset
    }

    pub fn update(&mut self, action: Action) -> Task<Message> {
        match action {
            Action::Toggle => {
                self.open = !self.open;
                return focus::set(if self.open { FIRST_PRESET } else { PICKER });
            }
            Action::Choose(choice) => match Appearance::save(choice) {
                Ok(appearance) => {
                    self.appearance = appearance;
                    self.presentation = appearance.presentation();
                    self.feedback = None;
                }
                Err(error) => self.feedback = Some(format!("Could not save the theme. {error}")),
            },
        }
        Task::none()
    }

    pub fn toggle(&self) -> Column<'static, Message> {
        column![control(
            self.preset().to_string(),
            self.open,
            Action::Toggle,
            Some(PICKER),
        )]
    }

    pub fn view(&self) -> Option<Element<'_, Message>> {
        self.open.then(|| {
            let presets = Row::with_children(Preset::ALL.iter().copied().map(|preset| {
                control(
                    preset.to_string(),
                    preset == self.preset(),
                    Action::Choose(Choice::Preset(preset)),
                    (preset == Preset::Classic).then_some(FIRST_PRESET),
                )
            }))
            .spacing(6)
            .wrap();
            let custom = self.appearance.custom;
            let content = column![presets]
                .push_maybe((self.preset() == Preset::Custom).then(|| {
                    column![
                        group("Accent", Accent::ALL, custom.accent, Choice::Accent),
                        group("Trim", Trim::ALL, custom.trim, Choice::Trim),
                        group("Background tint", Tint::ALL, custom.tint, Choice::Tint),
                        group("Background shade", Shade::ALL, custom.shade, Choice::Shade),
                        group("Text", Text::ALL, custom.text, Choice::Text),
                        group("Background art", Art::ALL, custom.art, Choice::Art),
                        control(
                            "OLED black",
                            custom.oled,
                            Action::Choose(Choice::Oled(!custom.oled)),
                            None
                        ),
                    ]
                    .spacing(9)
                }))
                .push_maybe(
                    self.feedback
                        .as_deref()
                        .map(|message| text(message).style(skin::muted_text)),
                )
                .spacing(12);
            container(content)
                .padding(12)
                .width(Fill)
                .style(skin::panel)
                .into()
        })
    }
}

fn control(
    label: impl text::IntoFragment<'static>,
    selected: bool,
    action: Action,
    id: Option<&'static str>,
) -> Element<'static, Message> {
    let style = if selected {
        skin::Button::Selected
    } else {
        skin::Button::Bronze
    };
    focus::button_with_id(
        button(text(label).size(14))
            .padding([7, 10])
            .style(move |theme, status| skin::button_style(theme, style, status)),
        Message::Settings(Event::Theme(action)),
        id,
    )
}

fn group<T: Copy + PartialEq + Display>(
    label: &'static str,
    values: &[T],
    selected: T,
    change: impl Fn(T) -> Choice,
) -> Column<'static, Message> {
    column![
        text(label).size(14),
        Row::with_children(values.iter().copied().map(|value| {
            control(
                value.to_string(),
                value == selected,
                Action::Choose(change(value)),
                None,
            )
        }))
        .spacing(5)
        .wrap(),
    ]
    .spacing(4)
}

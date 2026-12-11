use std::fmt::Display;

use iced::Element;
use iced::widget::{Column, Row, button, column, text};

use super::{Event, Message, focus};
use crate::appearance::{
    Accent, Appearance, Art, Choice, Presentation, Preset, Shade, Text, Tint, Trim,
};
use crate::skin;

pub(in crate::companion) struct Picker {
    appearance: Appearance,
    pub presentation: Presentation,
    feedback: Option<String>,
}

impl Picker {
    pub fn new() -> Self {
        let appearance = Appearance::read();
        Self {
            appearance,
            presentation: appearance.presentation(),
            feedback: None,
        }
    }

    pub fn preset(&self) -> Preset {
        self.appearance.preset
    }

    pub fn choose(&mut self, choice: Choice) {
        match Appearance::save(choice) {
            Ok(appearance) => {
                self.appearance = appearance;
                self.presentation = appearance.presentation();
                self.feedback = None;
            }
            Err(error) => self.feedback = Some(format!("Could not save the theme. {error}")),
        }
    }

    pub fn view(&self) -> Column<'_, Message> {
        let presets = Row::with_children(Preset::ALL.iter().copied().map(|preset| {
            control(
                preset.to_string(),
                preset == self.preset(),
                Choice::Preset(preset),
            )
        }))
        .spacing(6)
        .wrap();
        let custom = self.appearance.custom;
        let adjusted = self.presentation.adjusted;
        column![presets]
            .push_maybe((self.preset() == Preset::Custom).then(|| {
                column![
                    group(
                        "Accent",
                        Accent::ALL,
                        custom.accent,
                        Choice::Accent,
                        adjusted
                            .accent
                            .then_some("Lightened to stand apart from the words and the page."),
                    ),
                    group("Trim", Trim::ALL, custom.trim, Choice::Trim, None),
                    group(
                        "Background tint",
                        Tint::ALL,
                        custom.tint,
                        Choice::Tint,
                        None
                    ),
                    group(
                        "Background shade",
                        Shade::ALL,
                        custom.shade,
                        Choice::Shade,
                        None
                    ),
                    group(
                        "Text",
                        Text::ALL,
                        custom.text,
                        Choice::Text,
                        adjusted
                            .text
                            .then_some("Lightened to keep its 7:1 contrast on the panels."),
                    ),
                    group("Background art", Art::ALL, custom.art, Choice::Art, None),
                    control("OLED black", custom.oled, Choice::Oled(!custom.oled)),
                ]
                .spacing(9)
            }))
            .push_maybe(
                self.feedback
                    .as_deref()
                    .map(|message| text(message).style(skin::muted_text)),
            )
            .spacing(12)
    }
}

fn control(
    label: impl text::IntoFragment<'static>,
    selected: bool,
    choice: Choice,
) -> Element<'static, Message> {
    let style = if selected {
        skin::Button::Selected
    } else {
        skin::Button::Bronze
    };
    focus::button(
        button(text(label).size(14))
            .padding([7, 10])
            .style(move |theme, status| skin::button_style(theme, style, status)),
        Message::Settings(Event::Theme(choice)),
    )
}

fn group<T: Copy + PartialEq + Display>(
    label: &'static str,
    values: &[T],
    selected: T,
    change: impl Fn(T) -> Choice,
    adjusted: Option<&'static str>,
) -> Column<'static, Message> {
    column![
        text(label).size(14),
        Row::with_children(values.iter().copied().map(|value| control(
            value.to_string(),
            value == selected,
            change(value)
        )))
        .spacing(5)
        .wrap(),
    ]
    .push_maybe(adjusted.map(|mark| text(mark).size(12).style(skin::muted_text)))
    .spacing(4)
}

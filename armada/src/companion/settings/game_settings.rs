use iced::widget::{Column, Row, button, column, row, text};
use iced::{Element, Fill};

use super::{
    Card, Choice, Companion, Event, Group, Message, Picture, cards, control, focus, named_control,
    note, skin,
};
use crate::input_controls::{GameMenuAction, SETTINGS, Setting, SettingView};
use crate::localization::tr;

impl Companion {
    pub(super) fn game_menu_controls(&self) -> Option<Element<'_, Message>> {
        if !self.log.world.in_world {
            return None;
        }
        let art = &self.button_art;
        let Some(controls) = &self.controls else {
            return Some(cards::line(
                "World of Warcraft",
                column![note(tr("Use Esc in WoW to open its menu."))],
            ));
        };
        let content = if self.settings.game_exit_confirmation {
            column![
                note(tr("Exit World of Warcraft?")),
                row![
                    named_control(
                        art,
                        "Cancel",
                        Message::Settings(Event::ConfirmGameExit(false)),
                        Some("settings-cancel-game-exit"),
                    ),
                    control(art, "Exit Game", Message::Settings(Event::ExitGame)),
                ]
                .spacing(8)
            ]
        } else {
            column![
                row![
                    control(art, "Open WoW Menu", Message::Settings(Event::OpenGameMenu),),
                    named_control(
                        art,
                        "Exit Game…",
                        Message::Settings(Event::ConfirmGameExit(true)),
                        Some("settings-game-exit"),
                    ),
                ]
                .spacing(8),
                note(tr("Choose Options in WoW’s menu for all game settings.")),
            ]
        };
        let feedback = controls
            .game_menu_feedback()
            .map(|feedback| match feedback {
                Ok(GameMenuAction::Open) => {
                    tr("If WoW closed another panel, select Open WoW Menu again.")
                }
                Ok(GameMenuAction::Quit) => {
                    tr("Exit requested. You can cancel any countdown in WoW.")
                }
                Err(error) => tr(error),
            });
        Some(cards::line(
            "World of Warcraft",
            content.push_maybe(feedback.map(note)),
        ))
    }

    pub(super) fn choose_game_setting(&mut self, choice: Choice) {
        if self.log.world.in_world
            && let Some(controls) = &mut self.controls
        {
            self.controls_status = controls
                .choose(choice)
                .err()
                .map(|error| error.to_string())
                .unwrap_or_default();
        }
    }

    pub(super) fn game_group(
        &self,
        picture: Picture,
        title: &'static str,
        group: Group,
    ) -> Card<'_> {
        let mut rows = Vec::new();
        if self.log.world.in_world
            && let Some(controls) = &self.controls
        {
            for setting in SETTINGS.iter().filter(|setting| setting.group == group) {
                if let Some(state) = controls.setting(setting) {
                    rows.push(setting_row(setting, state));
                }
            }
        }
        let available = !rows.is_empty();
        if !available {
            let status = if self.controls.is_none() {
                if self.controls_status.is_empty() {
                    "These controls require a launcher-owned WoW session."
                } else {
                    self.controls_status.as_str()
                }
            } else if !self.log.world.in_world {
                "Enter the world to change these settings."
            } else if group == Group::Graphics {
                "Waiting for Forever Smart Graphics."
            } else {
                "Waiting for WoW to report available controls."
            };
            rows.push(note(status).into());
        } else if !self.controls_status.is_empty() {
            rows.push(note(self.controls_status.as_str()).into());
        }
        Card::new(
            picture,
            title,
            if available { "" } else { "Unavailable" },
            Column::with_children(rows).spacing(10),
        )
    }
}

fn setting_row(setting: &'static Setting, state: SettingView) -> Element<'static, Message> {
    let choices = Row::with_children(setting.choices.iter().zip(state.enabled).enumerate().map(
        |(index, (&label, enabled))| {
            let selected = Some(index) == state.value;
            let style = if selected {
                skin::Button::Selected
            } else {
                skin::Button::Bronze
            };
            let button = button(text(label).size(14).center().width(Fill))
                .style(move |theme, status| {
                    let status = if selected {
                        button::Status::Active
                    } else {
                        status
                    };
                    skin::button_style(theme, style, status)
                })
                .width(Fill)
                .padding([6, 4]);
            let message = Message::Settings(Event::Game(Choice { setting, index }));
            if enabled && !selected {
                focus::button(button, message)
            } else {
                button.into()
            }
        },
    ))
    .spacing(4);
    let mut content = column![text(setting.label).size(15)]
        .push_maybe((!setting.choices.is_empty()).then_some(choices))
        .spacing(4);
    if !state.detail.is_empty() {
        content = content.push(note(state.detail));
    }
    if !state.note.is_empty() {
        content = content.push(note(state.note));
    }
    content.into()
}

use iced::widget::{column, container, row, text};
use iced::{Element, Fill, Task};

use crate::localization::tr;
use crate::skin;

use super::{Companion, Message, Page};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Power {
    Idle,
    Confirm,
    Waiting,
    Failed(String),
}

#[derive(Debug, Clone, Copy)]
pub(super) enum PowerAction {
    Cancel,
    Close,
}

impl Companion {
    pub(super) fn update_power(&mut self, action: PowerAction) -> Task<Message> {
        match (&self.power, action) {
            (Power::Confirm | Power::Failed(_), PowerAction::Cancel) => {
                self.power = Power::Idle;
                if !self.log.world.in_world {
                    return self.show(Page::Home);
                }
            }
            (Power::Confirm, PowerAction::Close) if !self.managed => {
                return self.begin_close();
            }
            (Power::Confirm, PowerAction::Close) => {
                let result = self
                    .controls
                    .as_mut()
                    .ok_or_else(|| {
                        if self.controls_status.is_empty() {
                            tr("WoW game controls are unavailable.").to_owned()
                        } else {
                            self.controls_status.clone()
                        }
                    })
                    .and_then(|controls| {
                        controls.request_quit().map_err(|error| error.to_string())
                    });
                match result {
                    Ok(()) => {
                        self.power = Power::Waiting;
                        self.release_relayed_pad();
                    }
                    Err(error) => self.power = Power::Failed(error),
                }
            }
            _ => {}
        }
        Task::none()
    }

    pub(super) fn game_reaped(&mut self) -> Task<Message> {
        self.poll_log();
        self.quit_launcher.set(
            self.power == Power::Waiting
                && self
                    .controls
                    .as_mut()
                    .is_some_and(|controls| controls.quit_acknowledged()),
        );
        self.keyboard.close();
        iced::exit()
    }

    pub(super) fn power_view(&self) -> Element<'_, Message> {
        let title = match &self.power {
            Power::Waiting => "Waiting for WoW to exit",
            Power::Failed(_) => "Could not close DS Forever",
            _ => "Close DS Forever?",
        };
        let detail = match &self.power {
            Power::Waiting => tr("You can cancel the countdown in WoW."),
            Power::Failed(error) => error,
            _ if self.managed => tr("WoW will save your progress and exit."),
            _ => tr("The companion will close."),
        };
        let scale = (self.viewport.width / 760.0).clamp(0.65, 1.25);
        let action = |label, action| {
            self.red_action(
                label,
                Message::Power(action),
                None,
                125.0 * scale,
                42.0 * scale,
                18.0 * scale,
            )
        };
        let buttons = match &self.power {
            Power::Confirm => row![
                action("Cancel", PowerAction::Cancel),
                action("Close", PowerAction::Close),
            ],
            Power::Failed(_) => row![action("Back", PowerAction::Cancel)],
            _ => row![],
        };
        container(
            container(
                column![
                    text(tr(title)).size(28.0 * scale),
                    text(detail).size(18.0 * scale),
                    buttons.spacing(12)
                ]
                .spacing(18)
                .align_x(iced::Alignment::Center),
            )
            .padding(24)
            .max_width(470)
            .style(skin::panel),
        )
        .center(Fill)
        .into()
    }
}

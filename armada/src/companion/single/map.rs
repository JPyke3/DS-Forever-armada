use super::*;
use iced::widget::column;
use rooms::auras::MAP_COLUMN;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(in crate::companion) enum Sheet {
    #[default]
    Closed,
    Map,
    Auras,
    AuraDetail,
    Mail,
    Senders,
    Calendar,
}

impl Companion {
    pub(in crate::companion) fn map_sheet(&mut self, sheet: Sheet) -> Task<Message> {
        let task = self.show(Page::Room(MAP));
        if self.page != Page::Room(MAP) {
            return task;
        }
        if self.single.sheet == Sheet::AuraDetail
            && sheet != Sheet::AuraDetail
            && let Some(controls) = &mut self.controls
        {
            controls.leave_auras();
        }
        self.single.sheet = sheet;
        if sheet == Sheet::Auras || sheet == Sheet::Map {
            let sync = self.rooms.auras.sync(&self.log.world, MAP_COLUMN, None);
            if sheet == Sheet::Auras && self.rooms.auras.selected.is_none() {
                self.single.sheet = Sheet::Mail;
            }
            return task.chain(sync.map(Message::Room));
        }
        task
    }

    pub(in crate::companion) fn sheet_press(&mut self, press: PadPress) -> Option<Task<Message>> {
        use PadButton::*;
        use Sheet::*;
        let sheet = self.single.sheet;
        if press == PadPress::FaceTop {
            return Some(self.map_sheet(if sheet == Closed { Map } else { Closed }));
        }
        let PadPress::Navigate(button) = press else {
            return None;
        };
        let next = match (sheet, button) {
            (Closed, _) => return None,
            (Map, Right | Accept) => Auras,
            (Map, Down) => Mail,
            (Map, _) => return Some(Task::none()),
            (AuraDetail, Back) => Auras,
            (Senders, Back | Accept) => Mail,
            (_, Back) => Map,
            (Auras, Accept) => AuraDetail,
            (AuraDetail, Accept) => {
                if let Some(AuraKey::Buff(id)) = self.rooms.auras.selected {
                    return Some(self.aura_event(AuraEvent::Remove(id)));
                }
                return Some(Task::none());
            }
            (Auras | AuraDetail, _) => {
                if let Some(task) = self.rooms.auras.step_map(&self.log.world, button) {
                    return Some(task.map(Message::Room));
                }
                match button {
                    Left => Map,
                    Down => Mail,
                    _ => sheet,
                }
            }
            (Calendar, Accept) => return Some(self.show(Page::Room(CALENDAR))),
            (Mail, Accept) => Senders,
            (Mail | Senders, Right) => Calendar,
            (Calendar, Left) => Mail,
            (Mail | Senders, Left) => Map,
            (Mail | Senders | Calendar, Up) => Auras,
            _ => sheet,
        };
        Some(self.map_sheet(next))
    }

    pub(super) fn map_column(&self) -> Element<'_, Message> {
        use Sheet::*;
        let world = &self.log.world;
        let sheet = self.single.sheet;
        let mail = &world.fields["calendar"]["mail"];
        let unread = mail["on"] == true && mail["off"] != true;
        let title = if sheet == Senders {
            "Mail"
        } else {
            "Buffs and debuffs"
        };
        let back = match sheet {
            AuraDetail => Some(Auras),
            Senders => Some(Mail),
            _ => None,
        };
        let header = row![
            text(if sheet == Map {
                format!("→  {}", tr(title))
            } else {
                tr(title).to_owned()
            })
            .size(25)
            .shaping(iced::widget::text::Shaping::Advanced)
            .font(skin::SERIF)
            .color(skin::GOLD),
            Space::with_width(Fill)
        ]
        .push_maybe(back.map(|to| chip("Back", false, Event::Sheet(to).into())))
        .align_y(iced::Alignment::Center);
        let body: Element<'_, Message> = if sheet == Senders {
            let status = if mail["off"] == true || !mail["on"].is_boolean() {
                "Mail status unavailable"
            } else if unread {
                "New mail"
            } else {
                "No new mail"
            };
            let senders = mail["from"]
                .as_array()
                .into_iter()
                .flatten()
                .take(3)
                .filter_map(|v| v.as_str())
                .filter(|_| unread)
                .map(|s| text(s).size(23).into());
            column![text(tr(status)).size(24).color(skin::GOLD)]
                .extend(senders)
                .spacing(10)
                .into()
        } else {
            self.rooms
                .map_auras(
                    world,
                    &self.assets,
                    self.controls.as_ref(),
                    self.controller.display().glyphs,
                    sheet == Auras,
                    sheet == AuraDetail,
                )
                .map(Message::Room)
        };
        let chips = row![
            chip(
                if unread { "New mail" } else { "Mail" },
                matches!(sheet, Mail | Senders),
                Event::Sheet(if sheet == Senders { Mail } else { Senders }).into()
            ),
            chip(
                "Calendar",
                sheet == Calendar,
                Message::Show(Page::Room(CALENDAR))
            ),
        ]
        .spacing(12);
        glass(
            column![header, container(body).height(Fill), chips]
                .spacing(14)
                .padding(16),
            1.,
        )
    }
}

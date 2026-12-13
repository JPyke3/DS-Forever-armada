use super::*;
use crate::input_controls::PadPress;
use crate::platform::PadButton;
use iced::Color;
use iced::widget::{Space, column, mouse_area, opaque, stack, text::Shaping};

pub(super) struct Choice {
    label: String,
    color: Color,
    pub selected: bool,
    message: Message,
}

impl Choice {
    pub fn same_choice(&self, other: &Self) -> bool {
        match (&self.message, &other.message) {
            (Message::Tab(Some(a)), Message::Tab(Some(b)))
            | (Message::Target(_, a), Message::Target(_, b)) => a == b,
            (Message::Tab(None), Message::Tab(None)) => true,
            (Message::Filter(a), Message::Filter(b)) => a == b,
            _ => false,
        }
    }
}

pub(super) fn shorten(label: &str, limit: usize) -> String {
    if label.chars().count() > limit {
        format!("{}…", label.chars().take(limit - 1).collect::<String>())
    } else {
        label.to_owned()
    }
}

fn face(tab: &Tab) -> (String, Color) {
    match tab {
        None => (tr("All").into(), skin::GOLD),
        Some(Channel::Whisper(name)) => (name.clone(), color(chat_color("whisper"))),
        Some(target) => (target.caption(), target.tint()),
    }
}

impl State {
    pub(crate) fn band(&self) -> (String, Color, bool) {
        let (label, color) = face(&self.tabs.selected());
        (shorten(&label, 22), color, self.tabs.other_unread())
    }

    pub(crate) fn lines(&self) -> impl Iterator<Item = (&str, Color)> {
        self.lines.iter().map(|(line, tint)| (line.as_str(), *tint))
    }

    pub(super) fn refresh_lines(&mut self) {
        let selected = self
            .copy_whisper
            .clone()
            .map(Channel::Whisper)
            .or_else(|| self.tabs.selected());
        self.lines = rows(&self.log["lines"], 160)
            .filter(|line| self.tabs.shows(&selected, line))
            .filter_map(|line| {
                let body = clean(&line["text"], 800, false);
                if body.is_empty() {
                    return None;
                }
                let ch = word(&line["ch"]);
                let who = word(&line["who"]);
                let label = match ch.as_str() {
                    "channel" => word(&line["chan"]),
                    "whisper" if line["dir"] == "out" => format!("→ {who}"),
                    "whisper" => who.clone(),
                    _ => ch
                        .chars()
                        .next()
                        .map(|first| {
                            tr(&format!(
                                "{}{}",
                                first.to_uppercase(),
                                &ch[first.len_utf8()..]
                            ))
                            .to_owned()
                        })
                        .unwrap_or_default(),
                };
                let speaker = if who.is_empty() || ch == "whisper" || line["style"] == "plain" {
                    String::new()
                } else {
                    format!("{who}: ")
                };
                let line = if label.is_empty() {
                    body
                } else {
                    format!("[{label}] {speaker}{body}")
                };
                Some((line, color(chat_color(&ch))))
            })
            .collect();
    }

    pub(super) fn options(&self, menu: Menu) -> Vec<Choice> {
        if menu == Menu::Filters {
            let hidden = &self.tabs.prefs.hidden;
            let filters = self.tabs.filters();
            let all = filters.iter().all(|(key, _)| !hidden.contains(key));
            return std::iter::once((String::new(), tr("All").into()))
                .chain(filters)
                .map(|(key, label)| {
                    let selected = if key.is_empty() {
                        all
                    } else {
                        !hidden.contains(&key)
                    };
                    Choice {
                        label,
                        color: skin::TEXT,
                        selected,
                        message: Message::Filter(key),
                    }
                })
                .collect();
        }
        let home = menu == Menu::Home;
        let active = match menu {
            Menu::Home => self.tabs.selected(),
            Menu::Talk => Some(self.tabs.prefs.talk.clone()),
            _ => Some(self.target()),
        };
        let mut choices = self.tabs.choices(!home);
        if !home
            && active
                .as_ref()
                .is_some_and(|target| self.tabs.can.allows(target))
            && !choices.contains(&active)
        {
            choices.push(active.clone());
        }
        choices
            .into_iter()
            .map(|tab| {
                let selected = tab == active;
                let (mut label, color) = face(&tab);
                let message = if home {
                    if !selected && self.tabs.unread(&tab) {
                        label.push_str("  ●");
                    }
                    Message::Tab(tab)
                } else {
                    let target = tab.expect("send targets exclude All");
                    label = target.caption();
                    Message::Target(menu, target)
                };
                Choice {
                    label,
                    color,
                    selected,
                    message,
                }
            })
            .collect()
    }

    pub(super) fn focus_choice(&mut self, cursor: usize, count: usize) -> Task<RoomMessage> {
        use iced::widget::scrollable::{self, RelativeOffset};
        self.cursor = cursor.min(count - 1);
        scrollable::snap_to(
            scrollable::Id::new("chat-choices"),
            RelativeOffset {
                x: 0.,
                y: self.cursor as f32 / (count - 1).max(1) as f32,
            },
        )
    }

    pub(crate) fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    pub(crate) fn navigate(&mut self, press: PadPress) -> Option<Message> {
        use PadButton::{Accept, Back, Down, Up};
        use PadPress::{Navigate, PageLeft, PageRight};
        if matches!(press, PageLeft | PageRight) {
            let choices = self.tabs.choices(false);
            let index = choices
                .iter()
                .position(|tab| *tab == self.tabs.selected())?;
            let next = index
                .saturating_add_signed(if press == PageRight { 1 } else { -1 })
                .min(choices.len() - 1);
            return Some(Message::Tab(choices[next].clone()));
        }
        if let Some(menu) = self.menu {
            let choices = self.options(menu);
            self.cursor = self.cursor.min(choices.len() - 1);
            return Some(match press {
                Navigate(Back) | PadPress::FaceTop => Message::Close,
                Navigate(Accept) => choices[self.cursor].message.clone(),
                Navigate(Up | Down) => Message::Cursor(
                    self.cursor
                        .saturating_add_signed(if press == Navigate(Up) { -1 } else { 1 })
                        .min(choices.len() - 1),
                ),
                _ => return None,
            });
        }
        (press == PadPress::Select).then_some(Message::Menu(Menu::Filters))
    }

    pub(crate) fn overlay(&self) -> Option<Pane<'static>> {
        let menu = self.menu?;
        let title = match menu {
            Menu::Home => "Chat",
            Menu::Talk => "Hold to Talk",
            Menu::Send => "Send to",
            Menu::Filters => "Filters",
        };
        let choices = self.options(menu);
        let cursor = self.cursor.min(choices.len() - 1);
        let items = column(choices.into_iter().enumerate().map(|(i, choice)| {
            let mark = match (menu, choice.selected) {
                (Menu::Filters, true) => "[x]",
                (Menu::Filters, false) => "[ ]",
                (_, true) => "●",
                _ => " ",
            };
            confirm_button(
                crate::rooms::cursor_action(
                    row![
                        text(mark)
                            .shaping(Shaping::Advanced)
                            .size(16)
                            .width(32)
                            .color(skin::GOLD),
                        text(choice.label)
                            .shaping(Shaping::Advanced)
                            .size(17)
                            .color(choice.color)
                    ],
                    i == cursor,
                )
                .width(Fill)
                .padding([6, 12]),
                RoomMessage::Chat(choice.message),
            )
        }))
        .spacing(3);
        let panel = container(
            column![
                row![
                    text(tr(title))
                        .font(SERIF)
                        .size(22)
                        .color(skin::GOLD)
                        .width(Fill),
                    crate::companion::focus::button_with_id(
                        action(text(tr("Close")).size(16), false),
                        RoomMessage::Chat(Message::Close),
                        Some("chat-menu")
                    )
                ]
                .align_y(iced::Alignment::Center),
                pane_scroll(items)
                    .id(iced::widget::scrollable::Id::new("chat-choices"))
                    .height(Length::Shrink),
            ]
            .spacing(8),
        )
        .style(skin::panel)
        .padding(14)
        .width(380)
        .max_height(470);
        Some(
            stack![
                opaque(
                    mouse_area(container(Space::new(Fill, Fill)).style(|_| {
                        container::Style::default().background(Color::from_rgba(0., 0., 0., 0.52))
                    }))
                    .on_press(RoomMessage::Chat(Message::Close))
                ),
                container(opaque(panel)).center(Fill)
            ]
            .into(),
        )
    }

    pub(super) fn feed(&self, line_size: f32, width: f32) -> Pane<'_> {
        let mut messages = self.lines().peekable();
        let selected = self.tabs.selected();
        let lines = if messages.peek().is_none() {
            column![note(tr(if selected.is_none() {
                "Waiting for chat"
            } else {
                "No messages in this channel."
            }))]
        } else {
            column(messages.map(|(line, tint)| {
                text(line)
                    .font(skin::body_font())
                    .shaping(Shaping::Advanced)
                    .size(line_size)
                    .color(tint)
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
        let choices = self.tabs.choices(false);
        let index = choices
            .iter()
            .position(|t| *t == selected)
            .unwrap_or_default();
        let fit = (((width - 200.) / 95.) as usize).clamp(2, choices.len());
        let start = index
            .saturating_sub((fit - 2) / 2)
            .clamp(1, choices.len() - fit + 1);
        let tab = |key: Tab| {
            let (mut label, tint) = face(&key);
            if let Some(Channel::Named(name)) = &key {
                label = match name.as_str() {
                    "LookingForGroup" => "LFG".into(),
                    "LocalDefense" => tr("Defense").into(),
                    "WorldDefense" => tr("World").into(),
                    _ => label,
                };
            }
            let dot = if key != selected && self.tabs.unread(&key) {
                " ●"
            } else {
                ""
            };
            let label = text(format!("{}{dot}", shorten(&label, 8)))
                .shaping(Shaping::Advanced)
                .size(15)
                .color(tint)
                .center()
                .width(Fill)
                .wrapping(iced::widget::text::Wrapping::None);
            confirm_button(
                action(label, key == selected)
                    .padding([5, 2])
                    .width(Fill)
                    .height(36),
                RoomMessage::Chat(Message::Tab(key)),
            )
        };
        let arrow = |label: &'static str, step: isize| -> Pane<'static> {
            let button = action(text(label).size(19).center().width(Fill), false)
                .width(36)
                .height(36);
            if let Some(key) = index.checked_add_signed(step).and_then(|i| choices.get(i)) {
                confirm_button(button, RoomMessage::Chat(Message::Tab(key.clone())))
            } else {
                button.into()
            }
        };
        let bar = row![arrow("‹", -1), tab(None)]
            .extend(choices[start..start + fit - 1].iter().cloned().map(tab))
            .push(arrow("›", 1))
            .push_maybe(selected.is_none().then(|| {
                press(
                    action(text(tr("Filters")).size(15), false).height(36),
                    RoomMessage::Chat(Message::Menu(Menu::Filters)),
                )
            }))
            .spacing(4);
        column![bar, log].spacing(5).height(Fill).into()
    }

    pub(super) fn chip(&self) -> Pane<'static> {
        let target = self.target();
        let live = self.review.is_none()
            && (self.copy_whisper.is_some() || self.tabs.selected().is_none());
        let label = target.caption();
        let text = text(format!(
            "{}{}",
            shorten(&label, 16),
            if live { "  ▴" } else { "" }
        ))
        .shaping(Shaping::Advanced)
        .size(16)
        .color(target.tint())
        .center()
        .width(Fill);
        let chip = action(text, live).width(158).padding([8, 4]);
        let chip = if live {
            press(chip, RoomMessage::Chat(Message::Menu(Menu::Send)))
        } else {
            chip.into()
        };
        if label.chars().count() > 16 {
            super::super::hint(chip, label)
        } else {
            chip
        }
    }
}

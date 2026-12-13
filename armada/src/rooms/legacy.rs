use super::*;
use crate::input_controls::{
    InputControls,
    book::{LegacyAction as Action, Page},
};
use crate::world::{Legacy, LegacyFocus as Focus, LegacyRoom, LegacySection as Section};
use iced::widget::column;
use std::time::SystemTime;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Event {
    revision: u64,
    capture: Option<SystemTime>,
    action: Action,
    confirm: bool,
}

#[derive(Default)]
pub(crate) struct State {
    pub from_talents: bool,
    inspect_section: Option<Section>,
    inspect_tree: Option<i64>,
    inspect_node: Option<i64>,
    confirmation: Option<Event>,
}

impl State {
    pub fn update(&mut self, event: Event, data: &Legacy, controls: Option<&mut InputControls>) {
        self.confirmation = None;
        if event.revision != data.revision {
            return;
        }
        let Some(controls) = controls else {
            match event.action {
                Action::Section(section) => self.inspect_section = Some(section),
                Action::Tree(tree) => {
                    self.inspect_tree = Some(tree);
                    self.inspect_node = None;
                }
                Action::Node(id) => self.inspect_node = Some(id),
                _ => {}
            }
            return;
        };
        let Some(capture) = event.capture else { return };
        if event.action == Action::Cancel && data.ctl.as_ref().is_none_or(|ctl| ctl.boxed.is_none())
        {
            return;
        }
        if matches!(event.action, Action::Apply | Action::Undo) && !event.confirm {
            self.confirmation = Some(event);
        } else {
            controls.legacy_action(data, capture, event.action);
        }
    }

    pub fn back(&mut self, data: &Legacy, controls: Option<&mut InputControls>) -> bool {
        if self.confirmation.take().is_some() {
            return true;
        }
        if data.ctl.as_ref().is_some_and(|ctl| ctl.boxed.is_some())
            && let Some(controls) = controls
            && let Some(capture) = controls.book_capture(Page::Legacy)
        {
            controls.legacy_action(data, capture, Action::Cancel);
            return true;
        }
        false
    }
}

pub(crate) fn locked(data: &Legacy) -> Option<&str> {
    data.room.as_ref().filter(|room| !room.unlocked).map(|r| {
        r.lock_text
            .as_deref()
            .unwrap_or("Legacy unlocks when your first character reaches level 25.")
    })
}

pub(super) fn entrance(data: &Legacy) -> Pane<'static> {
    if let Some(why) = locked(data) {
        note(format!("Legacy · {why}")).into()
    } else {
        crate::companion::focus::button_with_id(
            action(text("Legacy"), false),
            Message::OpenLegacy,
            Some("talents-legacy"),
        )
    }
}

struct View<'a> {
    data: &'a Legacy,
    room: &'a LegacyRoom,
    controls: Option<&'a InputControls>,
    art: &'a Art,
}

impl View<'_> {
    fn event(&self, action: Action, confirm: bool) -> Message {
        Message::Legacy(Event {
            revision: self.data.revision,
            capture: self.controls.and_then(|c| c.book_capture(Page::Legacy)),
            action,
            confirm,
        })
    }

    fn button(
        &self,
        label: impl Into<String>,
        op: Action,
        selected: bool,
        confirm: bool,
    ) -> Pane<'static> {
        let focused = self
            .data
            .ctl
            .as_ref()
            .is_some_and(|ctl| match (ctl.focus, op) {
                (Focus::Sections, Action::Section(section)) => ctl.section == section,
                (Focus::Trees, Action::Tree(tree)) => ctl.tree == tree,
                (Focus::Category(index), Action::Category(id)) if index > 0 => self
                    .room
                    .categories
                    .get((index - 1) as usize)
                    .is_some_and(|cat| cat.id == id),
                (Focus::Footer(1), Action::Undo)
                | (Focus::Footer(2), Action::Reset)
                | (Focus::Footer(3), Action::Apply) => !confirm,
                _ => false,
            });
        let button = focus::highlight(action(text(label.into()).size(15), selected), focused);
        let enabled = self.controls.map_or(
            matches!(op, Action::Section(_) | Action::Tree(_) | Action::Node(_)),
            |c| c.legacy_enabled(self.data, op),
        );
        if enabled
            || (op == Action::Cancel
                && self.data.ctl.as_ref().is_none_or(|ctl| ctl.boxed.is_none()))
        {
            press(button, self.event(op, confirm))
        } else {
            button.into()
        }
    }

    fn confirmation(&self, op: Action) -> Pane<'static> {
        let apply = op == Action::Apply;
        let mut changes = column![heading(if apply {
            "Apply changes?"
        } else {
            "Undo staged changes?"
        })]
        .spacing(8);
        for n in &self.room.nodes {
            if let Some(active) = n.active
                && active != n.rank
            {
                changes = changes.push(text(format!(
                    "{}   {active} → {}",
                    n.name.as_deref().unwrap_or("Talent"),
                    n.rank
                )));
            }
        }
        panel(
            column![
                pane_scroll(changes),
                row![
                    self.button("Cancel", Action::Cancel, false, true),
                    self.button(if apply { "Apply" } else { "Undo" }, op, true, true)
                ]
                .spacing(8)
            ]
            .spacing(8),
        )
        .height(Fill)
        .into()
    }

    fn trees(&self, state: &State) -> Pane<'static> {
        let room = self.room;
        let tree = state.inspect_tree.unwrap_or(room.tree);
        let selected = state.inspect_node.or(room.selected);
        let trees = tabs(room.trees.iter().take(3).enumerate().map(|(i, t)| {
            let index = i as i64 + 1;
            self.button(
                format!("{} · {}", t.name, t.spent),
                Action::Tree(index),
                index == tree,
                false,
            )
        }));
        let on_grid = self
            .data
            .ctl
            .as_ref()
            .is_some_and(|ctl| ctl.focus == Focus::Grid);
        let mut grid = column![].spacing(5);
        let nodes = || room.nodes.iter().filter(|n| n.tree == tree);
        for r in 0..4 {
            let mut line = row![].spacing(5);
            for c in 0..4 {
                let cell: Pane =
                    if let Some(n) = nodes().find(|n| n.column == Some(c) && n.row == Some(r)) {
                        let icon = self.art.icon(n.icon.and_then(|v| v.try_into().ok()));
                        let name = n.name.as_deref().unwrap_or("Talent");
                        let rank = format!(
                            "{} / {}{}",
                            n.rank,
                            n.max,
                            n.pending.map_or(String::new(), |p| format!(" {p}"))
                        );
                        let tile =
                            column![]
                                .align_x(iced::Alignment::Center)
                                .width(Fill)
                                .push(if let Some(icon) = icon {
                                    Pane::from(image_at(icon, 32))
                                } else {
                                    text(name.chars().take(12).collect::<String>())
                                        .size(12)
                                        .into()
                                })
                                .push(text(rank).size(14).color(
                                    if n.can_add || n.pending.is_some() {
                                        GOLD
                                    } else {
                                        INK
                                    },
                                ));
                        let current = selected == Some(n.id);
                        let button = focus::highlight(action(tile, current), current && on_grid)
                            .width(Fill)
                            .padding(5);
                        if self
                            .controls
                            .is_none_or(|ctl| ctl.legacy_enabled(self.data, Action::Node(n.id)))
                        {
                            hint(press(button, self.event(Action::Node(n.id), false)), name)
                        } else {
                            button.into()
                        }
                    } else {
                        iced::widget::Space::new(Fill, 52).into()
                    };
                line = line.push(container(cell).width(Fill));
            }
            grid = grid.push(line);
        }
        let mut details = column![].spacing(6);
        if let Some(n) = nodes().find(|n| Some(n.id) == selected) {
            details = details
                .push(
                    text(n.name.clone().unwrap_or_else(|| "Talent".into()))
                        .font(SERIF)
                        .size(21)
                        .color(GOLD),
                )
                .push(note(format!("Rank {} / {} · {}", n.rank, n.max, n.state)));
            if let Some(d) = self
                .data
                .detail
                .as_ref()
                .filter(|d| d.id == Some(n.id) && d.tree == Some(tree) && d.rank == n.rank)
            {
                if let Some(line) = &d.text {
                    details = details.push(text(line.clone()).size(16));
                }
                if let Some(next) = &d.next {
                    details = details.push(note(format!("Next rank · {next}")));
                }
                for need in &d.needs {
                    details = details.push(text(need.text.clone()).size(14).color(if need.met {
                        MUTED
                    } else {
                        GOLD
                    }));
                }
            }
            details = details.push(
                row![
                    self.button("Add", Action::Add(n.id), false, false),
                    self.button("Remove", Action::Remove(n.id), false, false)
                ]
                .spacing(6),
            );
        } else {
            details = details.push(note("Select a talent to inspect its ranks."));
        }
        let buttons = row![
            self.button("Undo", Action::Undo, false, false),
            self.button("Reset tree", Action::Reset, false, false),
            self.button("Apply", Action::Apply, false, false)
        ]
        .spacing(6);
        let message = if room.combat {
            "In combat · Stage changes now and apply after combat."
        } else if room.staged {
            "Changes staged"
        } else {
            room.why_not.as_deref().unwrap_or_default()
        };
        column![
            trees,
            row![
                panel(pane_scroll(grid))
                    .height(Fill)
                    .width(Length::FillPortion(6)),
                panel(pane_scroll(details))
                    .height(Fill)
                    .width(Length::FillPortion(5))
            ]
            .spacing(8)
            .height(Fill),
            row![buttons, note(message)]
                .spacing(12)
                .align_y(iced::Alignment::Center)
        ]
        .spacing(8)
        .into()
    }

    fn challenges(&self) -> Pane<'static> {
        let ctl = self.data.ctl.as_ref();
        let mut cats = column![].spacing(4);
        for cat in &self.room.categories {
            let prefix = if cat.open {
                "− "
            } else if cat.kids.is_some() {
                "+ "
            } else if cat.depth > 0 {
                "   "
            } else {
                ""
            };
            cats = cats.push(self.button(
                format!("{prefix}{}   {} / {}", cat.name, cat.done, cat.count),
                Action::Category(cat.id),
                self.room.category == Some(cat.id),
                false,
            ));
        }
        let mut items = column![].spacing(6);
        if self.room.challenges.is_empty() {
            items = items.push(note("Select a challenge category in WoW."));
        }
        for (i, challenge) in self.room.challenges.iter().enumerate() {
            let progress = match (challenge.done, challenge.have, challenge.need) {
                (true, _, _) => "Complete".into(),
                (_, Some(q), Some(r)) => format!("{q} / {r}"),
                _ => "In progress".into(),
            };
            let focus = ctl.is_some_and(|c| c.focus == Focus::Challenge(i as i64 + 1));
            items = items.push(self.card(
                challenge.icon,
                &challenge.name,
                &progress,
                challenge.text.as_deref(),
                focus,
            ));
        }
        row![
            panel(pane_scroll(cats))
                .height(Fill)
                .width(Length::FillPortion(2)),
            pane_scroll(items).width(Length::FillPortion(3))
        ]
        .spacing(8)
        .into()
    }

    fn card(
        &self,
        icon: Option<i64>,
        name: &str,
        progress: &str,
        description: Option<&str>,
        focused: bool,
    ) -> Pane<'static> {
        let title = if focused {
            format!("› {name}")
        } else {
            name.to_owned()
        };
        let copy = column![text(title).size(18).font(SERIF).color(GOLD), note(progress)]
            .push_maybe(description.map(|s| text(s.to_owned()).size(15)))
            .spacing(3);
        let card = panel(
            row![]
                .push_maybe(
                    self.art
                        .icon(icon.and_then(|i| i.try_into().ok()))
                        .map(|i| image_at(i, 40)),
                )
                .push(copy)
                .spacing(10),
        );
        if focused {
            card.style(|theme| {
                skin::panel(theme)
                    .background(focus::GROUND)
                    .border(focus::border())
            })
            .into()
        } else {
            card.into()
        }
    }

    fn rewards(&self) -> Pane<'static> {
        let mut cards = column![].spacing(6);
        for (i, reward) in self.room.rewards.iter().enumerate() {
            let earned = if self.room.renown >= reward.level {
                "Earned"
            } else {
                "Locked"
            };
            let focus = self
                .data
                .ctl
                .as_ref()
                .is_some_and(|c| c.focus == Focus::Reward(i as i64 + 1));
            cards = cards.push(self.card(
                reward.icon,
                reward.name.as_deref().unwrap_or("Reward"),
                &format!("{earned} · {} points", reward.level),
                reward.text.as_deref().or(reward.toast.as_deref()),
                focus,
            ));
        }
        if self.room.rewards.is_empty() {
            cards = cards.push(note("Waiting for rewards from WoW."));
        }
        pane_scroll(cards).into()
    }
}

pub(super) fn view(
    data: &Legacy,
    state: &State,
    art: &Art,
    controls: Option<&InputControls>,
) -> Pane<'static> {
    let Some(room) = data.room.as_ref() else {
        return panel(note("Waiting for Legacy data from WoW."))
            .height(Fill)
            .into();
    };
    if let Some(why) = locked(data) {
        return panel(column![heading("Legacy"), note(why)].spacing(8))
            .height(Fill)
            .into();
    }
    let view = View {
        data,
        room,
        controls,
        art,
    };
    let section = state.inspect_section.unwrap_or(room.section);
    let tabs = tabs(
        [
            (Section::Trees, "Trees"),
            (Section::Challenges, "Challenges"),
            (Section::Rewards, "Rewards"),
        ]
        .into_iter()
        .map(|(s, label)| view.button(label, Action::Section(s), s == section, false)),
    );
    let mut points = format!(
        "Legacy Points {} / {}",
        room.renown,
        room.cap.unwrap_or(room.renown)
    );
    if let Some(pool) = &room.pool {
        points += &format!("   ·   {} available", pool.have);
    }
    let status = match controls {
        None => "Inspect only. Start WoW with Respec to change talents.",
        Some(c) if !c.book_status().is_empty() => c.book_status(),
        Some(c) if c.book_capture(Page::Legacy).is_none() => "Waiting for the Legacy controller…",
        _ => "",
    };
    let confirmation = state
        .confirmation
        .filter(|e| e.revision == data.revision)
        .map(|e| e.action)
        .or_else(|| match data.ctl.as_ref()?.boxed.as_deref()? {
            "apply" => Some(Action::Apply),
            "undo" => Some(Action::Undo),
            _ => None,
        });
    let body = match confirmation {
        Some(op) => view.confirmation(op),
        None => match section {
            Section::Trees => view.trees(state),
            Section::Challenges => view.challenges(),
            Section::Rewards => view.rewards(),
        },
    };
    column![
        row![heading("Legacy"), note(points)]
            .spacing(16)
            .align_y(iced::Alignment::Center)
    ]
    .push_maybe((!status.is_empty()).then(|| note(status)))
    .push(tabs)
    .push(body)
    .spacing(7)
    .height(Fill)
    .into()
}

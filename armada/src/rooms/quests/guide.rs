use super::*;
use crate::world::Guide;
use iced::widget::column;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Focus {
    #[default]
    Steps,
    Bar,
    Guides(usize),
    Paths(usize),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Cursor {
    focus: Focus,
    step: usize,
    stamp: Option<i64>,
}

fn levels(low: Option<i64>, high: Option<i64>) -> String {
    match (low, high) {
        (Some(low), Some(high)) => format!("{} {low}–{high}", tr("Level")),
        (Some(low), None) => format!("{} {low}+", tr("Level")),
        _ => String::new(),
    }
}

fn title(ps: &Polestar, g: &Guide, index: usize) -> String {
    let text = ps
        .titles
        .get(&g.stamp)
        .and_then(|v| v.get(index))
        .and_then(Option::as_deref)
        .unwrap_or("");
    format!("{}. {text}", index + 1)
}

fn flip(g: &Guide, delta: i64) -> Option<Command> {
    let tab = g.active_tab?.checked_add(delta)?;
    let target = g.tabs.get(usize::try_from(tab.checked_sub(1)?).ok()?)?;
    Some(Command::Continue {
        stamp: target.stamp,
        tab,
    })
}

impl Cursor {
    pub(super) fn focus_bar(&mut self) {
        self.focus = Focus::Bar;
    }

    fn at(self, focus: Focus) -> Action {
        Action::Guide(Self { focus, ..self })
    }

    pub(super) fn sync(&mut self, ps: &Polestar) {
        let Some(g) = ps.guide.as_ref().filter(|g| g.have) else {
            *self = Self::default();
            return;
        };
        if self.stamp != Some(g.stamp) {
            let on_bar = self.focus == Focus::Bar;
            self.stamp = Some(g.stamp);
            self.step = g.shown.or(g.live).unwrap_or(1).max(1) as usize - 1;
            self.focus = if on_bar || g.none {
                Focus::Bar
            } else {
                Focus::Steps
            };
        }
        self.step = self.step.min((g.steps as usize).saturating_sub(1));
        if matches!(self.focus, Focus::Paths(_)) && ps.route.is_none() {
            self.focus = Focus::Steps;
        }
    }

    pub(super) fn back(self) -> Option<Self> {
        match self.focus {
            Focus::Guides(_) | Focus::Paths(_) => Some(Self {
                focus: Focus::Bar,
                ..self
            }),
            _ => None,
        }
    }

    fn position(self, ps: &Polestar) -> (usize, usize) {
        match self.focus {
            Focus::Guides(i) => (i, ps.list.as_ref().map_or(0, |l| l.guides.len())),
            Focus::Paths(i) => (i, ps.route.as_ref().map_or(0, |r| r.options.len())),
            _ => (self.step, ps.guide.as_ref().map_or(0, |g| g.steps as usize)),
        }
    }

    pub(super) fn reveal(self, ps: &Polestar) -> Task<Message> {
        let (index, len) = self.position(ps);
        reveal(index, len)
    }

    fn command(self, ps: &Polestar) -> Option<Command> {
        let g = ps.guide.as_ref()?;
        match self.focus {
            Focus::Bar => None,
            Focus::Steps if g.steps > 0 && g.shown != Some(self.step as i64 + 1) => {
                Some(Command::Step {
                    stamp: g.stamp,
                    step: self.step as i64 + 1,
                })
            }
            Focus::Steps => None,
            Focus::Guides(i) => {
                let list = ps.list.as_ref()?;
                Some(Command::Load {
                    stamp: list.stamp,
                    guide: list.guides.get(i)?.index,
                })
            }
            Focus::Paths(i) => {
                let path = ps.route.as_ref()?;
                Some(Command::Choose {
                    stamp: path.stamp,
                    option: path.options.get(i)?.index,
                })
            }
        }
    }

    pub(super) fn press(self, ps: &Polestar, button: PadButton) -> Action {
        use PadButton::*;
        let Some(g) = ps.guide.as_ref() else {
            return Action::Idle;
        };
        let (i, len) = self.position(ps);
        match (self.focus, button) {
            (Focus::Bar, Left | Right) => {
                flip(g, if button == Left { -1 } else { 1 }).map_or(Action::Idle, Action::Command)
            }
            (Focus::Bar, Up) => Action::FocusTabs(Tab::Polestar),
            (Focus::Bar, Down) if !g.none => self.at(Focus::Steps),
            (Focus::Bar, Accept) => self.at(Focus::Guides(0)),
            (Focus::Steps, Left) => self.at(Focus::Bar),
            (Focus::Steps, Right) if ps.route.is_some() => self.at(Focus::Paths(0)),
            (_, Accept) => self.command(ps).map_or(Action::Idle, Action::Command),
            (focus, Up | Down) => {
                let index = moved(i, if button == Up { -1 } else { 1 }, len);
                match focus {
                    Focus::Steps if button == Up && i == 0 => self.at(Focus::Bar),
                    Focus::Steps => Action::Guide(Self {
                        step: index,
                        ..self
                    }),
                    Focus::Guides(_) => self.at(Focus::Guides(index)),
                    Focus::Paths(_) => self.at(Focus::Paths(index)),
                    Focus::Bar => Action::Idle,
                }
            }
            _ => Action::Idle,
        }
    }

    pub(super) fn view<'a>(self, ps: &Polestar, badge: controller::Badge) -> Pane<'a> {
        let Some(g) = ps.guide.as_ref() else {
            return note(tr("No guide")).into();
        };
        let on_bar = self.focus == Focus::Bar;
        let flip_button = |delta, caption: &'static str| {
            let b = action(text(caption).size(18), false);
            match flip(g, delta) {
                Some(cmd) => press(b, msg(Action::Command(cmd))),
                None => b.into(),
            }
        };
        let info = joined([
            levels(g.low, g.high),
            g.shown
                .map(|s| format!("{} {s}/{}", tr("Step"), g.steps))
                .unwrap_or_default(),
            g.done
                .zip(g.total)
                .map(|(n, t)| format!("{n}/{t} {}", tr("done")))
                .unwrap_or_default(),
            g.active_tab
                .filter(|_| g.tabs.len() > 1)
                .map(|t| format!("{} {t}/{}", tr("Open"), g.tabs.len()))
                .unwrap_or_default(),
        ]);
        let bar = row![
            note(if self.focus == Focus::Steps {
                "◀"
            } else {
                ""
            })
            .shaping(text::Shaping::Advanced)
            .width(16),
            flip_button(-1, "‹"),
            press(
                action(
                    column![
                        heading(
                            g.title
                                .clone()
                                .unwrap_or_else(|| tr("No active guide").into())
                        )
                        .size(19),
                        note(info)
                    ],
                    on_bar
                )
                .width(Fill),
                msg(self.at(Focus::Bar))
            ),
            flip_button(1, "›"),
            if on_bar {
                confirm(badge, "Change guide", msg(self.at(Focus::Guides(0))))
            } else {
                tab(tr("Change guide"), false, msg(self.at(Focus::Guides(0))))
            },
        ]
        .spacing(5)
        .align_y(iced::Alignment::Center);
        let mut list = column![].spacing(4);
        let mut detail = column![].spacing(8);
        let button = match self.focus {
            Focus::Guides(_) => "Load guide",
            Focus::Paths(_) => "Choose path",
            _ => "Go to step",
        };
        match self.focus {
            Focus::Guides(index) => {
                detail = detail.push(heading(tr("Change guide")));
                if ps.list.is_none() {
                    detail = detail.push(note(tr("Waiting for guides")));
                }
                if let Some(book) = &ps.list {
                    for (i, guide) in book.guides.iter().enumerate() {
                        list = list.push(press(
                            action(text(guide.title.clone()), index == i).width(Fill),
                            msg(self.at(Focus::Guides(i))),
                        ));
                        if index == i {
                            detail = detail
                                .push(text(guide.title.clone()))
                                .push(note(levels(guide.low, guide.high)));
                            if guide.suggested.is_some() {
                                detail = detail.push(note(tr("Suggested")));
                            }
                        }
                    }
                }
            }
            Focus::Paths(index) => {
                detail = detail.push(heading(tr("Choose your path")));
                if let Some(path) = &ps.route {
                    for (i, option) in path.options.iter().enumerate() {
                        list = list.push(press(
                            action(text(option.title.clone()), index == i).width(Fill),
                            msg(self.at(Focus::Paths(i))),
                        ));
                        if index == i {
                            if option.recommended {
                                detail = detail.push(note(tr("Recommended")));
                            }
                            if let Some(pitch) = &option.pitch {
                                detail = detail.push(text(pitch.clone()));
                            }
                            for pro in &option.pros {
                                detail = detail.push(text(format!("+ {pro}")));
                            }
                            for con in &option.cons {
                                detail = detail.push(text(format!("− {con}")));
                            }
                        }
                    }
                }
            }
            Focus::Bar | Focus::Steps => {
                for i in 0..g.steps as usize {
                    let status = match g.status.as_ref().and_then(|s| s.as_bytes().get(i)) {
                        Some(b'd') => tr("Done"),
                        Some(b's' | b'k') => "–",
                        Some(b'l') => "›",
                        _ => " ",
                    };
                    list = list.push(press(
                        action(
                            text(format!("{status} {}", title(ps, g, i)))
                                .size(16)
                                .shaping(text::Shaping::Advanced),
                            !on_bar && i == self.step,
                        )
                        .width(Fill),
                        msg(Action::Guide(Self {
                            focus: Focus::Steps,
                            step: i,
                            ..self
                        })),
                    ));
                }
                if g.none {
                    detail = detail.push(note(tr("Choose a guide to see its steps.")));
                } else if on_bar {
                    detail = detail.push(note(tr("Left / Right  Switch guide     Down  Steps")));
                    for (i, t) in g.tabs.iter().enumerate() {
                        let tab_no = i as i64 + 1;
                        detail = detail.push(tab(
                            t.title.clone(),
                            g.active_tab == Some(tab_no),
                            msg(Action::Command(Command::Continue {
                                stamp: t.stamp,
                                tab: tab_no,
                            })),
                        ));
                    }
                } else {
                    let i = self.step as i64 + 1;
                    if let Some(step) = ps.details.get(&(g.stamp, i)) {
                        detail = detail.push(
                            heading(
                                step.title
                                    .clone()
                                    .unwrap_or_else(|| title(ps, g, self.step)),
                            )
                            .size(20),
                        );
                        for goal in &step.goals {
                            let progress = goal
                                .current
                                .zip(goal.max)
                                .map(|(n, t)| format!("  {n}/{t}"))
                                .unwrap_or_default();
                            detail = detail.push(text(format!(
                                "{}{progress}",
                                goal.text.as_deref().unwrap_or_default()
                            )));
                        }
                        if let Some(note_text) = &step.note {
                            detail = detail.push(note(note_text.clone()));
                        }
                    } else {
                        detail = detail.push(heading(title(ps, g, self.step)).size(20));
                    }
                    if g.complete {
                        detail = detail.push(note(tr("Guide complete")));
                    }
                }
                if ps.route.is_some() {
                    detail = detail.push(tab(
                        tr("Choose your path"),
                        false,
                        msg(self.at(Focus::Paths(0))),
                    ));
                }
            }
        }
        if let Some(command) = self.command(ps) {
            detail = detail.push(confirm(badge, button, msg(Action::Command(command))));
        }
        if let Some(answer) = ps.answer.as_ref().filter(|a| !a.ok) {
            detail = detail.push(note(
                answer
                    .why
                    .clone()
                    .unwrap_or_else(|| tr("Polestar refused this action.").into()),
            ));
        }
        column![
            bar,
            row![
                surface(list_scroll(list), Surface::List),
                surface(details(detail), Surface::Detail)
            ]
            .spacing(8)
            .height(Fill)
        ]
        .spacing(6)
        .height(Fill)
        .into()
    }
}

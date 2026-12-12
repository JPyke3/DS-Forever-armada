use super::*;
use crate::companion::controller::{Face, Glyphs};
use iced::widget::{Space, column, slider};
use iced::{Alignment::Center, Border, Radians, gradient::Linear};

const GOLDEN: Color = Color::from_rgb(0.95, 0.8, 0.51);
const CREAM: Color = Color::from_rgb(0.96, 0.92, 0.84);
const BLUE: Color = Color::from_rgb(0.60, 0.88, 0.93);
const GREEN: Color = Color::from_rgb(0.66, 0.81, 0.59);
const DIM: Color = Color::from_rgb(0.77, 0.71, 0.63);

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Plain,
    Tile,
    Tracked,
}

fn control<'a>(content: impl Into<Pane<'a>>, style: Style, selected: bool) -> Button<'a, Message> {
    button(content).padding([6, 10]).style(move |_, status| {
        let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let background = match style {
            Style::Tracked => color("#193235"),
            _ if selected || hover => color("#3a3020"),
            Style::Tile => color("#29231c"),
            Style::Plain => Color::TRANSPARENT,
        };
        let edge = match style {
            Style::Tracked if !selected => color("#649a9b"),
            _ if selected || hover => GOLDEN,
            Style::Tile => color("#63533b"),
            _ => Color::TRANSPARENT,
        };
        button::Style {
            background: Some(background.into()),
            text_color: CREAM,
            border: Border {
                width: if selected { 1.5 } else { 1. },
                radius: 6.into(),
                color: edge,
            },
            ..Default::default()
        }
    })
}

fn clickable<'a>(button: Button<'a, Message>, action: Action) -> Pane<'a> {
    if matches!(action, Action::Idle) {
        button.into()
    } else {
        press(button, msg(action))
    }
}

fn caption<'a>(label: impl Into<String>) -> Text<'a> {
    text(label.into().to_uppercase())
        .size(12)
        .color(GOLDEN)
        .shaping(text::Shaping::Advanced)
}

fn title_text<'a>(label: impl Into<String>, size: u16) -> Text<'a> {
    text(label.into())
        .font(crate::skin::BOOK)
        .size(size)
        .color(color("#fff0ce"))
        .shaping(text::Shaping::Advanced)
}

fn toggle<'a>(on: bool) -> Pane<'a> {
    let knob = container(Space::new(14, 14)).style(|_| {
        container::Style::default()
            .background(CREAM)
            .border(Border::default().rounded(8))
    });
    container(knob)
        .width(38)
        .padding(3)
        .align_x(if on {
            iced::alignment::Horizontal::Right
        } else {
            iced::alignment::Horizontal::Left
        })
        .style(move |_| {
            container::Style::default()
                .background(if on {
                    color("#357873")
                } else {
                    color("#5b5348")
                })
                .border(Border::default().rounded(12))
        })
        .into()
}

fn action_icon<'a>(art: &Art, icon: &'static str, size: u16) -> Pane<'a> {
    let picture: Pane<'a> = match icon {
        "book" => art.kit("icon_spellbook"),
        "map" => art.kit("icon_map"),
        "list" | "note" => art.kit("plate_quest"),
        "gear" | "sliders" => art.kit("icon_settings"),
        "pin" => art.kit("map_pin"),
        "pause" => art.kit("ready_waiting"),
        _ => None,
    }
    .map_or_else(
        || mark(icon, GOLDEN, f32::from(size) * 0.68).into(),
        |image| image_at(image, size).into(),
    );
    container(picture)
        .center_x(size + 2)
        .center_y(size + 2)
        .style(|_| {
            container::Style::default()
                .background(color("#171618"))
                .border(
                    Border::default()
                        .color(color("#ac8e59"))
                        .rounded(6)
                        .width(1.),
                )
        })
        .clip(true)
        .into()
}

impl Cursor {
    fn shortcuts<'a>(&self, g: &Guide, glyphs: Glyphs) -> Row<'a, Message> {
        let mut controls = row![].spacing(8).align_y(Center);
        if g.steps > 0 && !matches!(self.mode, Mode::Steps { .. }) {
            controls = controls.push(shortcut(
                glyphs.badge(Face::X),
                "All steps",
                self.browse(self.step().or(self.shown).unwrap_or(1)),
            ));
        }
        let (label, action) = if matches!(self.mode, Mode::Actions(_)) {
            ("Guide", self.open(Mode::Current))
        } else {
            ("Actions", self.group(Group::Step))
        };
        controls.push(shortcut(glyphs.badge(Face::Y), label, action))
    }

    fn book_line<'a>(&self, g: &Guide) -> Pane<'a> {
        let picker = control(
            text(format!(
                "{} ⌄",
                g.title.as_deref().unwrap_or(tr("Choose guide"))
            ))
            .size(16)
            .color(BLUE)
            .width(Fill)
            .shaping(text::Shaping::Advanced),
            Style::Plain,
            false,
        )
        .padding([6, 4])
        .width(Fill);
        let arrow = |next| {
            let action = self.navigate(g, next);
            let tint = if matches!(action, Action::Idle) {
                DIM.scale_alpha(0.4)
            } else {
                GOLDEN
            };
            clickable(
                control(
                    container(title_text(if next { "›" } else { "‹" }, 26).color(tint))
                        .center_x(32),
                    Style::Plain,
                    false,
                )
                .padding(3),
                action,
            )
        };
        row![
            clickable(picker, self.open(Mode::Guides)),
            arrow(false),
            arrow(true)
        ]
        .align_y(Center)
        .spacing(4)
        .into()
    }

    fn status(&self, ps: &Polestar, g: &Guide) -> String {
        let detail = if g.tool(Tool::EndTrip).is_some() {
            tr("Detour").into()
        } else if g.tool(Tool::Pause).is_some_and(|t| t.value == Some(1)) {
            tr("Paused").into()
        } else if let Some(live) = g.live.filter(|live| Some(*live) != self.shown) {
            format!("{} {live}", tr("Live step"))
        } else if g.complete {
            tr("Guide complete").into()
        } else if let Some(level) = g.gate {
            format!("{} {level}", tr("Requires level"))
        } else if g.tool(Tool::Free).is_some_and(|t| t.value == Some(1)) {
            tr("Free mode").into()
        } else {
            ps.route
                .as_ref()
                .and_then(|r| r.options.iter().find(|o| o.chosen))
                .map(|o| o.title.clone())
                .or_else(|| g.zone.clone().filter(|z| Some(z) != g.title.as_ref()))
                .unwrap_or_else(|| levels(g.low, g.high))
        };
        joined([
            self.shown.map(|n| g.step_label(n)).unwrap_or_default(),
            detail,
        ])
    }

    fn current<'a>(
        &self,
        ps: &Polestar,
        g: &Guide,
        glyphs: Option<Glyphs>,
        inline: Option<&'a TerrainView>,
    ) -> Pane<'a> {
        static SKY: LazyLock<Handle> = LazyLock::new(|| {
            Handle::from_bytes(include_bytes!("../../../../art/polestar-sky.jpg").as_slice())
        });
        let mut page = column![self.book_line(g)].spacing(10).padding([18, 14]);
        if let Some(step) = self.shown {
            page = page.push(self.objectives_view(ps, g, step, inline.is_some()));
        } else {
            let label = if g.complete {
                "Guide complete"
            } else if g.waiting {
                "Choose your path"
            } else {
                "No active guide"
            };
            page = page
                .push(title_text(tr(label), 26).color(GOLDEN))
                .push(note(self.status(ps, g)))
                .push(self.item_list(self.items(ps, g)));
        }
        let journal = stack![
            image(SKY.clone())
                .content_fit(ContentFit::Cover)
                .width(Fill)
                .height(Fill)
                .opacity(0.55_f32),
            container(
                column![list_scroll(page)]
                    .push_maybe(glyphs.map(|pad| {
                        container(self.shortcuts(g, pad))
                            .padding([10, 14])
                            .center_x(Fill)
                    }))
                    .height(Fill)
            )
            .height(Fill)
            .width(Fill)
            .style(|_| container::Style::default().background(
                Linear::new(Radians(std::f32::consts::PI))
                    .add_stop(0., color("#091719").scale_alpha(0.45))
                    .add_stop(0.5, color("#101519").scale_alpha(0.95))
                    .add_stop(1., color("#101216"))
            ))
        ]
        .width(Fill)
        .height(Fill);
        match inline {
            Some(map) => row![journal, self.inline(map)].height(Fill).into(),
            None => journal.into(),
        }
    }

    fn actions<'a>(
        &self,
        group: Group,
        ps: &Polestar,
        g: &Guide,
        art: &Art,
        glyphs: Option<Glyphs>,
        inline: bool,
    ) -> Pane<'a> {
        let tabs = glyphs.map(|_| {
            let mut tabs = row![caption("LB")].align_y(Center).spacing(4);
            for choice in Group::ALL {
                tabs = tabs.push(section_tab(
                    choice.label(),
                    choice == group,
                    self.group(choice),
                ));
            }
            tabs.push(caption("RB"))
        });
        let items = self.items(ps, g);
        let selected = self.selected.min(items.len().saturating_sub(1));
        let mut list = column![].spacing(2);
        let mut detail = column![].align_x(Center).spacing(10).padding(12);
        if items.is_empty() {
            list = list.push(note(tr("No available choices reported by Polestar.")));
        }
        for (i, item) in items.into_iter().enumerate() {
            let active = selected == i;
            let hint = match &item.end {
                End::Text(s) => s.as_str(),
                _ if matches!(item.action, Action::GuideMap(MapAction::Inline)) => {
                    tr(if inline { "On" } else { "Off" })
                }
                _ => "",
            };
            let face =
                column![title_text(&item.label, 19).color(if active { GOLDEN } else { CREAM })]
                    .push_maybe(
                        (!hint.is_empty()).then(|| text(hint.to_owned()).color(DIM).size(14)),
                    )
                    .spacing(2)
                    .width(Fill);
            let target = if active {
                detail = detail
                    .push(action_icon(art, item.icon, 72))
                    .push_maybe((!hint.is_empty()).then(|| caption(hint)))
                    .push(title_text(item.label, 24).color(GOLDEN))
                    .push(
                        text(item.description)
                            .size(17)
                            .color(CREAM)
                            .shaping(text::Shaping::Advanced),
                    )
                    .push_maybe(
                        glyphs.map(|pad| shortcut(pad.badge(Face::A), "Open", item.action.clone())),
                    );
                item.action
            } else {
                Action::Guide(Self {
                    selected: i,
                    ..self.clone()
                })
            };
            list = list.push(clickable(
                choice_row(
                    row![action_icon(art, item.icon, 40), face]
                        .spacing(12)
                        .align_y(Center),
                    active,
                ),
                target,
            ));
        }
        if g.hidden {
            detail = detail.push(note(tr("Polestar windows are hidden on the top screen.")));
        }
        let right = column![details(container(detail).center_x(Fill).padding([36, 0]))]
            .push_maybe(glyphs.map(|pad| container(self.shortcuts(g, pad)).center_x(Fill)))
            .width(Fill)
            .height(Fill);
        let accent = match group {
            Group::Guides => color("#2b3440"),
            Group::Step => color("#332930"),
            Group::Map => color("#233336"),
            Group::Tools => color("#352f2b"),
        };
        container(
            column![]
                .push_maybe(tabs)
                .push(row![list_scroll(list), right].height(Fill).spacing(10))
                .padding(10)
                .spacing(10)
                .height(Fill),
        )
        .style(move |_| {
            container::Style::default().background(
                Linear::new(Radians(std::f32::consts::PI))
                    .add_stop(0., accent)
                    .add_stop(1., color("#111216")),
            )
        })
        .into()
    }

    fn item<'a>(&self, i: usize, item: Item, selected: bool) -> Pane<'a> {
        let split = matches!(self.mode, Mode::Steps { .. });
        let style = match item.icon {
            "tracked" => Style::Tracked,
            _ if matches!(self.mode, Mode::Confirm(_)) => Style::Tile,
            _ => Style::Plain,
        };
        let tint = match item.icon {
            "done" | "fold" => GREEN,
            "tracked" => BLUE,
            "reset" => color("#f0a18c"),
            "note" => BLUE,
            _ => CREAM,
        };
        let mut line = row![].align_y(Center).spacing(9);
        if matches!(item.action, Action::Command(Command::Tick { .. })) {
            let check = if item.icon == "done" { "✓" } else { "" };
            line = line.push(
                container(
                    text(check)
                        .size(16)
                        .color(GREEN)
                        .shaping(text::Shaping::Advanced),
                )
                .center_x(23)
                .center_y(23)
                .style(|_| {
                    container::Style::default()
                        .border(Border::default().rounded(4).color(GOLDEN).width(1.))
                }),
            );
        } else if !item.icon.is_empty() {
            line = line.push(mark(
                item.icon,
                if tint == CREAM { GOLDEN } else { tint },
                18.,
            ));
        }
        let size = if split || self.mode == Mode::Settings {
            15
        } else if self.mode == Mode::Current {
            18
        } else {
            16
        };
        line = line.push(
            text(item.label)
                .color(tint)
                .size(size)
                .shaping(text::Shaping::Advanced)
                .width(Fill),
        );
        match item.end {
            End::Text(s) => {
                line = line.push(text(s).size(14).color(if style == Style::Tracked {
                    BLUE
                } else {
                    DIM
                }))
            }
            End::Toggle(on) => line = line.push(toggle(on)),
            End::Opacity(n) => {
                let position = self.opacity.unwrap_or(n as i16);
                let slide = slider(6..=20, position, move |v| msg(Action::Opacity(Some(v))))
                    .on_release(msg(Action::Opacity(None)))
                    .width(169)
                    .height(20)
                    .style(|theme, status| {
                        let mut style = slider::default(theme, status);
                        style.rail.backgrounds = (GOLDEN.into(), DIM.into());
                        style.handle.background = GOLDEN.into();
                        style.with_circular_handle(6.)
                    });
                line = line
                    .push(slide)
                    .push(text(format!("{}%", position * 5)).width(49).size(14));
            }
            End::None => {}
        }
        let padding = if self.mode == Mode::Settings { 5 } else { 6 };
        let mut b = control(line, style, selected)
            .width(Fill)
            .padding([padding, 10]);
        if matches!(self.mode, Mode::Confirm(_)) {
            b = b.padding([9, 17]);
        }
        let mut action = item.action;
        if let Action::Guide(cursor) = &mut action
            && let Some(previous) = &mut cursor.previous
            && previous.mode == self.mode
        {
            Arc::make_mut(previous).selected = i;
        }
        clickable(b, action)
    }

    fn item_list<'a>(&self, items: Vec<Item>) -> Pane<'a> {
        let mut list = column![].spacing(3);
        let mut section = String::new();
        let index = self.selected.min(items.len().saturating_sub(1));
        for (i, item) in items.into_iter().enumerate() {
            if !item.section.is_empty() && section != item.section {
                section.clone_from(&item.section);
                list = list.push(container(caption(section.clone())).padding([4, 8]));
            }
            list = list.push(self.item(i, item, i == index));
        }
        list.into()
    }

    fn objectives_view<'a>(&self, ps: &Polestar, g: &Guide, step: i64, inline: bool) -> Pane<'a> {
        let split = matches!(self.mode, Mode::Steps { .. });
        let detail = ps.details.get(&(g.stamp, step));
        let mut title = title(ps, g, step);
        if let Some(prefix) = &g.title
            && let Some(suffix) = title
                .strip_prefix(prefix)
                .and_then(|s| s.strip_prefix(": "))
        {
            let mut chars = suffix.chars();
            if let Some(first) = chars.next() {
                title = format!("{}{}", first.to_uppercase(), chars.as_str());
            }
        }
        let mut items = self.items(ps, g);
        let fold = items.iter().position(|it| it.icon == "fold");
        let mut bar = row![
            title_text(title, if split { 22 } else { 27 })
                .color(GOLDEN)
                .width(Fill)
        ]
        .align_y(Center);
        if let Some(i) = fold {
            let item = items.remove(i);
            let button = control(
                row![
                    mark("check", GREEN, 15.),
                    text(item.label).size(14).color(GREEN),
                    text(if self.expanded { "▴" } else { "▾" })
                        .shaping(text::Shaping::Advanced)
                        .color(GREEN)
                ]
                .spacing(5)
                .align_y(Center),
                Style::Plain,
                i == self.selected && !matches!(self.mode, Mode::Steps { detail: false, .. }),
            );
            bar = bar.push(clickable(button, item.action));
        }
        let mut body = column![].spacing(9);
        if split {
            body = body.push(caption(format!(
                "{}  ·  {step} / {}",
                if self.shown == Some(step) {
                    tr("Current step")
                } else {
                    tr("Preview")
                },
                g.steps
            )));
        }
        body = body.push(bar);
        if !split {
            body =
                body.push(text(self.status(ps, g)).size(15).color(DIM))
                    .push(container(Space::new(Fill, 1)).style(|_| {
                        container::Style::default().background(GOLDEN.scale_alpha(0.25))
                    }));
        }
        if detail.is_none() {
            if !split
                && !g.none
                && !g.complete
                && let Some(words) = ps
                    .step
                    .as_ref()
                    .and_then(|s| s.action.as_ref().or(s.words.as_ref()))
            {
                body = body.push(
                    text(words.clone())
                        .color(CREAM)
                        .size(18)
                        .shaping(text::Shaping::Advanced),
                );
            }
            body = body.push(note(tr("Waiting for step details from WoW.")));
        } else if split
            && let Some(npc) = detail.and_then(|s| s.goals.iter().find_map(|g| g.npc.clone()))
        {
            body = body.push(note(npc).color(GOLDEN));
        }
        for (j, mut item) in items.into_iter().enumerate() {
            let i = j + usize::from(fold.is_some_and(|f| j >= f));
            let selected =
                i == self.selected && !matches!(self.mode, Mode::Steps { detail: false, .. });
            if item.icon == "tracked"
                && !split
                && !inline
                && let Some((x, y)) = ps.step.as_ref().and_then(|s| s.x.zip(s.y))
            {
                item.label
                    .push_str(&format!("    {:.1}, {:.1}", x * 100., y * 100.));
            }
            body = body.push(self.item(i, item, selected));
        }
        body.into()
    }

    fn step_list<'a>(&self, ps: &Polestar, g: &Guide, step: i64) -> Pane<'a> {
        let mut list = column![].spacing(2);
        for i in 1..=g.steps {
            let status = g
                .status
                .as_ref()
                .and_then(|s| s.as_bytes().get(i as usize - 1));
            let tint = match status {
                Some(b'n') => MUTED,
                Some(b'd') => GREEN,
                _ => CREAM,
            };
            let mut line = row![
                text(i.to_string()).width(32).size(14).color(GOLDEN),
                text(title(ps, g, i))
                    .size(14)
                    .color(if i == step { BLUE } else { tint })
                    .width(Fill)
                    .shaping(text::Shaping::Advanced)
            ]
            .align_y(Center)
            .spacing(4);
            if g.live == Some(i) {
                line = line.push(mark("arrow", BLUE, 15.));
            } else if matches!(status, Some(b'k' | b's')) {
                line = line.push(mark("skip", DIM, 14.));
            }
            let style = if i == step {
                Style::Tracked
            } else {
                Style::Plain
            };
            list = list.push(press(
                control(line, style, false).padding([7, 5]).width(Fill),
                msg(self.browse(i)),
            ));
        }
        row![
            container(list_scroll(list)).width(Length::FillPortion(46)),
            container(details(self.objectives_view(ps, g, step, false)))
                .width(Length::FillPortion(54))
        ]
        .spacing(9)
        .height(Fill)
        .into()
    }

    fn confirm<'a>(&self, ps: &Polestar, g: &Guide, command: Command) -> Pane<'a> {
        let mut body = column![mark("route", GOLDEN, 36.)]
            .align_x(Center)
            .spacing(8);
        let (question, explanation) = match command {
            Command::Skip { step, .. } => {
                (format!("{} {step}?", tr("Skip step")), title(ps, g, step))
            }
            Command::Reset { .. } => (
                tr("Reset guide progress?").into(),
                tr("This clears checkmarks and skips. Your quests stay in the log.").into(),
            ),
            Command::Choose { option, .. } => {
                if let Some(path) = ps
                    .route
                    .as_ref()
                    .and_then(|r| r.options.iter().find(|o| o.index == option))
                {
                    body = body.push(title_text(path.title.clone(), 26));
                    for pro in &path.pros {
                        body = body.push(text(format!("+ {pro}")).size(15).color(GREEN));
                    }
                    for con in &path.cons {
                        body = body.push(text(format!("− {con}")).size(15).color(DIM));
                    }
                    (
                        tr("Choose this path?").into(),
                        path.pitch.clone().unwrap_or_default(),
                    )
                } else {
                    (tr("Path unavailable").into(), String::new())
                }
            }
            Command::Load { guide, .. } | Command::NewTab { guide, .. } => {
                let entry = ps
                    .list
                    .as_ref()
                    .and_then(|l| l.guides.iter().find(|e| e.index == guide));
                (
                    entry.map(|e| e.title.clone()).unwrap_or_default(),
                    entry.map(|e| levels(e.low, e.high)).unwrap_or_default(),
                )
            }
            _ => (
                format!(
                    "{} {}?",
                    tr("Continue to"),
                    g.tool(Tool::Next)
                        .and_then(|t| t.title.as_deref())
                        .unwrap_or_default()
                ),
                g.title.clone().unwrap_or_default(),
            ),
        };
        body = body
            .push(title_text(question, 26))
            .push(text(explanation).color(DIM));
        body = body.push(container(self.item_list(self.items(ps, g))).width(270));
        container(list_scroll(container(body).center_x(Fill).padding(12)))
            .center_y(Fill)
            .into()
    }

    pub(in crate::rooms::quests) fn view<'a>(
        &self,
        ps: &Polestar,
        art: &Art,
        glyphs: Option<Glyphs>,
        map: &'a TerrainView,
        inline: bool,
    ) -> Pane<'a> {
        let Some(g) = &ps.guide else {
            return note(tr("No guide")).into();
        };
        match self.mode {
            Mode::Current => self.current(
                ps,
                g,
                glyphs,
                (inline && self.shown.is_some()).then_some(map),
            ),
            Mode::Actions(group) => self.actions(group, ps, g, art, glyphs, inline),
            mode => {
                let label = match mode {
                    Mode::Steps { .. } => "All steps",
                    Mode::Note(_) => "Guide note",
                    Mode::Confirm(_) => "Confirm",
                    Mode::More => "More actions",
                    Mode::Settings => "Quick settings",
                    Mode::Pins => "Pin along the way",
                    Mode::Services => "Nearby services",
                    Mode::Guides => "Open tabs",
                    Mode::Browse { new_tab: true } => "Open in new tab",
                    Mode::Browse { new_tab: false } => "Browse all",
                    Mode::Paths => "Choose your path",
                    _ => "Polestar",
                };
                let mut header = row![].spacing(12).align_y(Center);
                if let (Some(glyphs), Some(back)) = (glyphs, self.back()) {
                    header =
                        header.push(shortcut(glyphs.badge(Face::B), "Back", Action::Guide(back)));
                }
                header = header.push(title_text(tr(label), 23).color(GOLDEN).width(Fill));
                if let Some(glyphs) = glyphs
                    && matches!(mode, Mode::Steps { .. })
                {
                    header = header.push(self.shortcuts(g, glyphs));
                }
                let content: Pane<'a> = match mode {
                    Mode::Steps { step, .. } => self.step_list(ps, g, step),
                    Mode::Note(step) => {
                        let words = ps
                            .details
                            .get(&(g.stamp, step))
                            .and_then(|s| s.note.clone())
                            .unwrap_or_else(|| tr("Waiting for step details from WoW.").into());
                        details(
                            column![
                                title_text(title(ps, g, step), 26),
                                text(words)
                                    .size(18)
                                    .color(CREAM)
                                    .shaping(text::Shaping::Advanced)
                            ]
                            .spacing(12)
                            .padding(14),
                        )
                        .into()
                    }
                    Mode::Confirm(command) => self.confirm(ps, g, command),
                    _ => {
                        let items = self.items(ps, g);
                        let mut list = column![].spacing(6);
                        if g.hidden && mode == Mode::Settings {
                            list = list
                                .push(note(tr("Polestar windows are hidden on the top screen.")));
                        }
                        if items.is_empty() {
                            list =
                                list.push(note(tr("No available choices reported by Polestar.")));
                        }
                        list_scroll(list.push(self.item_list(items))).into()
                    }
                };
                column![header, content]
                    .padding(10)
                    .spacing(10)
                    .height(Fill)
                    .into()
            }
        }
    }
}

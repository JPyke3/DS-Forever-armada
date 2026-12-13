use super::*;
use crate::companion::controller::{Display, Face};
use iced::widget::{Space, column, slider};
use iced::{
    Alignment::Center, Border, Font, Radians, Shadow, Vector, font::Weight, gradient::Linear,
};

const GOLDEN: Color = iced::color!(0xffdd93);
const CREAM: Color = iced::color!(0xfff3d7);
const BLUE: Color = iced::color!(0x95dfea);
const GREEN: Color = iced::color!(0x92dfa6);
const DIM: Color = iced::color!(0xd1bc94);
const SEMIBOLD: Font = Font {
    weight: Weight::Semibold,
    ..Font::DEFAULT
};

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Plain,
    Tile,
    Tracked,
}

fn control<'a>(content: impl Into<Pane<'a>>, style: Style, selected: bool) -> Button<'a, Message> {
    let control = button(content).padding([6, 10]).style(move |_, status| {
        let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let background = match style {
            Style::Tracked => color("#193235"),
            _ if hover => color("#3a3020"),
            Style::Tile => color("#29231c"),
            Style::Plain => Color::TRANSPARENT,
        };
        let edge = match style {
            Style::Tracked => color("#649a9b"),
            _ if hover => GOLDEN,
            Style::Tile => color("#63533b"),
            _ => Color::TRANSPARENT,
        };
        button::Style {
            background: Some(background.into()),
            text_color: CREAM,
            border: Border {
                width: 1.,
                radius: 6.into(),
                color: edge,
            },
            ..Default::default()
        }
    });
    focus::highlight(control, selected)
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
        .size(13)
        .font(SEMIBOLD)
        .color(color("#ffe3a5"))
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
    let picture = match icon {
        "book" | "list" => art.kit("icon_quests"),
        "more" | "plus" => art.kit("icon_spellbook"),
        "map" | "route" | "skip" | "back" => art.kit("icon_map"),
        "note" => art.icon(Some(134327)).or_else(|| art.kit("icon_chat")),
        "layers" | "search" => art.kit("icon_groupfinder"),
        "gear" | "sliders" => art.kit("icon_settings"),
        "pin" => art.kit("icon_professions"),
        "pause" | "play" => art.kit("icon_calendar"),
        "check" => art.kit("icon_turnin"),
        _ => None,
    };
    let fallback = picture.is_none();
    let picture: Pane<'a> = match picture {
        Some(handle) => image_at(skin::icon::framed(handle), size).into(),
        None => mark(icon, GOLDEN, f32::from(size) * 0.62).into(),
    };
    container(picture)
        .center(size)
        .style(move |_| {
            container::Style::default()
                .background(color("#171618"))
                .border(
                    Border::default()
                        .color(color("#ac8e59"))
                        .rounded(f32::from(size) * 0.14)
                        .width(if fallback { 1. } else { 0. }),
                )
                .shadow(Shadow {
                    color: Color::BLACK.scale_alpha(0.6),
                    offset: Vector::new(0., 3.),
                    blur_radius: 7.,
                })
        })
        .into()
}

impl Cursor {
    fn shortcuts<'a>(&self, g: &Guide, display: Display) -> Row<'a, Message> {
        let mut controls = row![].spacing(8).align_y(Center);
        if g.steps > 0 && !matches!(self.mode, Mode::Steps { .. }) {
            controls = controls.push(shortcut(
                display.command_badge(Face::X),
                "All steps",
                self.browse(self.step().or(self.shown).unwrap_or(1)),
            ));
        }
        let (label, action) = if matches!(self.mode, Mode::Actions(_)) {
            ("Guide", self.open(Mode::Current))
        } else {
            ("Actions", self.group(Group::Step))
        };
        controls.push(shortcut(display.command_badge(Face::Y), label, action))
    }

    fn book_line<'a>(&self, g: &Guide) -> Pane<'a> {
        let picker = control(
            text(format!(
                "{} ⌄",
                g.title.as_deref().unwrap_or(tr("Choose guide"))
            ))
            .size(15)
            .font(SEMIBOLD)
            .color(BLUE)
            .width(Fill)
            .shaping(text::Shaping::Advanced),
            Style::Plain,
            false,
        )
        .padding([11, 0])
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
                    container(title_text(if next { "›" } else { "‹" }, 29).color(tint)).center(41),
                    Style::Plain,
                    false,
                )
                .padding([0, 2]),
                action,
            )
        };
        row![
            clickable(picker, self.open(Mode::Guides)),
            arrow(false),
            arrow(true)
        ]
        .align_y(Center)
        .into()
    }

    fn status(&self, ps: &Polestar, g: &Guide) -> String {
        let detail = if g.tool(Tool::EndTrip).is_some() {
            tr("Detour").into()
        } else if g.tool(Tool::Pause).is_some_and(|t| t.value == Some(1)) {
            tr("Paused").into()
        } else if let Some(live) = g.live.filter(|live| Some(*live) != self.shown) {
            format!("{} · {} {live}", tr("Preview"), tr("Live step"))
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
        display: Option<Display>,
        inline: Option<&'a TerrainView>,
    ) -> Pane<'a> {
        static SKY: LazyLock<Handle> = LazyLock::new(|| {
            Handle::from_bytes(include_bytes!("../../../../art/polestar-sky.jpg").as_slice())
        });
        let mut page = column![self.book_line(g)].spacing(10).padding([17, 21]);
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
        let opacity = g
            .tool(Tool::Opacity)
            .and_then(|tool| tool.value)
            .unwrap_or(20)
            .clamp(6, 20) as f32
            / 20.;
        let sky = column![
            image(SKY.clone())
                .content_fit(ContentFit::Cover)
                .width(Fill)
                .height(Length::FillPortion(65))
                .opacity(0.38 * opacity),
            Space::with_height(Length::FillPortion(35))
        ];
        let journal = stack![
            container(sky).width(Fill).height(Fill).style(|_| {
                container::Style::default().background(
                    Linear::new(Radians(std::f32::consts::FRAC_PI_2))
                        .add_stop(0., color("#141a1d"))
                        .add_stop(1., color("#13171c")),
                )
            }),
            container(
                column![container(list_scroll(page).height(Length::Shrink)).center_y(Fill)]
                    .push_maybe(display.map(|pad| {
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
                    .add_stop(0., color("#161718").scale_alpha(0.06))
                    .add_stop(0.82, color("#13161b"))
            ))
        ]
        .width(Fill)
        .height(Fill);
        let body = row![journal].push_maybe(inline.map(|map| self.inline(map)));
        column![
            container(Space::new(Fill, 1))
                .style(|_| container::Style::default().background(color("#ac8d53"))),
            body.height(Fill)
        ]
        .into()
    }

    fn actions<'a>(
        &self,
        group: Group,
        ps: &Polestar,
        g: &Guide,
        art: &Art,
        display: Option<Display>,
        inline: bool,
    ) -> Pane<'a> {
        let tabs = display.map(|pad| {
            let [left, right] = pad.glyphs.bumpers();
            let mut tabs = row![left.view(24.)].align_y(Center).spacing(4);
            for choice in Group::ALL {
                tabs = tabs.push(section_tab(
                    choice.label(),
                    choice == group,
                    self.group(choice),
                ));
            }
            tabs.push(right.view(24.))
        });
        let items = self.items(ps, g);
        let selected = self.selected.min(items.len().saturating_sub(1));
        let mut list = column![];
        let mut detail = column![]
            .align_x(Center)
            .spacing(11)
            .padding(iced::Padding::from([10, 8]).left(20));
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
            let face = column![
                title_text(&item.label, 20)
                    .line_height(1.05)
                    .color(if active {
                        color("#ffe1a0")
                    } else {
                        CREAM.scale_alpha(0.81)
                    })
            ]
            .push_maybe((!hint.is_empty()).then(|| {
                text(hint.to_owned())
                    .color(color("#ded5c7").scale_alpha(if active { 1. } else { 0.81 }))
                    .size(13)
            }))
            .spacing(4)
            .width(Fill);
            let target = if active {
                detail = detail
                    .push(action_icon(art, item.icon, 84))
                    .push_maybe((!hint.is_empty()).then(|| caption(hint).center()))
                    .push(
                        title_text(item.label, 25)
                            .color(GOLDEN)
                            .center()
                            .line_height(1.05),
                    )
                    .push(
                        text(item.description)
                            .size(16)
                            .center()
                            .line_height(1.4)
                            .color(CREAM)
                            .shaping(text::Shaping::Advanced),
                    )
                    .push_maybe(display.map(|pad| {
                        shortcut(pad.command_badge(Face::A), "Open", item.action.clone())
                    }));
                item.action
            } else {
                Action::Guide(Self {
                    selected: i,
                    ..self.clone()
                })
            };
            list = list.push(clickable(
                choice_row(
                    row![
                        container(action_icon(art, item.icon, if active { 50 } else { 44 }))
                            .center(50),
                        face
                    ]
                    .spacing(10)
                    .align_y(Center),
                    active,
                )
                .padding(iced::Padding::from([10.5, 12.]).left(22)),
                target,
            ));
        }
        if g.hidden {
            detail = detail.push(note(tr("Polestar windows are hidden on the top screen.")));
        }
        let right = column![
            container(details(container(detail).center_x(Fill)).height(Length::Shrink))
                .center_y(Fill)
        ]
        .push_maybe(display.map(|pad| container(self.shortcuts(g, pad)).center_x(Fill)))
        .width(Length::FillPortion(49))
        .height(Fill);
        column![]
            .push_maybe(tabs)
            .push(row![list_scroll(list).width(Length::FillPortion(51)), right].height(Fill))
            .height(Fill)
            .into()
    }

    fn item<'a>(&self, i: usize, item: Item, selected: bool) -> Pane<'a> {
        let guide_row = matches!(self.mode, Mode::Guides | Mode::Browse { .. } | Mode::Paths);
        let goal = self.mode == Mode::Current
            && matches!(
                item.icon,
                "goal" | "tracked" | "done" | "swords" | "package"
            );
        let read_note = self.mode == Mode::Current && item.icon == "note";
        let style = match item.icon {
            "tracked" if !goal => Style::Tracked,
            _ if matches!(self.mode, Mode::Confirm(_)) => Style::Tile,
            _ => Style::Plain,
        };
        let tint = match item.icon {
            "done" | "fold" => GREEN,
            "tracked" if !goal => BLUE,
            "reset" => color("#f0a18c"),
            "note" => BLUE,
            _ => CREAM,
        };
        let mut line = row![].align_y(Center).spacing(if goal { 11 } else { 9 });
        let tickable = matches!(item.action, Action::Command(Command::Tick { .. }));
        if tickable || goal {
            let glyph: Pane<'a> = if tickable {
                text(if item.icon == "done" { "✓" } else { "" })
                    .size(19)
                    .color(GREEN)
                    .shaping(text::Shaping::Advanced)
                    .into()
            } else {
                mark(
                    item.icon,
                    if item.icon == "tracked" { BLUE } else { tint },
                    17.,
                )
                .into()
            };
            line = line.push(container(glyph).center(if goal { 26 } else { 23 }).style(
                move |_| {
                    let edge = if selected {
                        color("#d1ac65")
                    } else {
                        DIM.scale_alpha(0.5)
                    };
                    container::Style::default()
                        .background(color("#0c0c0c").scale_alpha(0.73))
                        .border(
                            Border::default()
                                .rounded(4)
                                .color(edge)
                                .width(if selected && tickable { 2. } else { 1. }),
                        )
                },
            ));
        } else if !item.icon.is_empty() && !read_note {
            line = line.push(mark(
                item.icon,
                if tint == CREAM { GOLDEN } else { tint },
                18.,
            ));
        }
        let (size, font) = match self.mode {
            _ if read_note => (15, SEMIBOLD),
            _ if guide_row => (19, skin::BOOK),
            _ if goal => (
                18,
                Font {
                    weight: Weight::Medium,
                    ..Font::DEFAULT
                },
            ),
            Mode::Current => (18, Font::DEFAULT),
            Mode::Steps { .. } | Mode::Settings => (15, Font::DEFAULT),
            _ => (16, Font::DEFAULT),
        };
        line = line.push(
            text(if read_note {
                format!("{} ›", item.label)
            } else {
                item.label
            })
            .color(tint)
            .size(size)
            .font(font)
            .line_height(1.32)
            .shaping(text::Shaping::Advanced)
            .width(Fill),
        );
        match item.end {
            End::Text(s) => {
                line = line.push(text(s).size(14).color(if item.icon == "tracked" {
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
        let b = if guide_row {
            choice_row(line, selected)
        } else if goal {
            let divider = container(Space::new(Fill, 1)).style(|_| {
                container::Style::default().background(color("#a78848").scale_alpha(0.3))
            });
            control(
                column![divider, container(line).padding([14, 6])],
                Style::Plain,
                selected,
            )
            .padding(0)
        } else {
            let padding = match self.mode {
                _ if read_note => [10, 6],
                Mode::Settings => [5, 10],
                Mode::Confirm(_) => [9, 17],
                _ => [6, 10],
            };
            control(line, style, selected).padding(padding)
        }
        .width(Fill);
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
            title_text(title, if split { 22 } else { 29 })
                .line_height(1.05)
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
        let mut body = column![].spacing(10);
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
            body = body.push(text(self.status(ps, g)).size(14).color(DIM));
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
                title_text(title(ps, g, i), 18)
                    .color(if i == step { GOLDEN } else { tint })
                    .width(Fill)
            ]
            .align_y(Center)
            .spacing(4);
            if g.live == Some(i) {
                line = line.push(mark("arrow", BLUE, 15.));
            } else if matches!(status, Some(b'k' | b's')) {
                line = line.push(mark("skip", DIM, 14.));
            }
            list = list.push(press(
                choice_row(
                    line,
                    i == step && matches!(self.mode, Mode::Steps { detail: false, .. }),
                ),
                msg(self.browse(i)),
            ));
        }
        row![
            container(list_scroll(list)).width(Length::FillPortion(46)),
            container(details(self.objectives_view(ps, g, step, false)).height(Length::Shrink))
                .center_y(Fill)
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
        display: Option<Display>,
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
                display,
                (inline && self.shown.is_some()).then_some(map),
            ),
            Mode::Actions(group) => self.actions(group, ps, g, art, display, inline),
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
                if let (Some(display), Some(back)) = (display, self.back()) {
                    header = header.push(shortcut(
                        display.command_badge(Face::B),
                        "Back",
                        Action::Guide(back),
                    ));
                }
                header = header.push(title_text(tr(label), 23).color(GOLDEN).width(Fill));
                if let Some(display) = display
                    && matches!(mode, Mode::Steps { .. })
                {
                    header = header.push(self.shortcuts(g, display));
                }
                let content: Pane<'a> = match mode {
                    Mode::Steps { step, .. } => self.step_list(ps, g, step),
                    Mode::Note(step) => {
                        let words = ps
                            .details
                            .get(&(g.stamp, step))
                            .and_then(|s| s.note.clone())
                            .unwrap_or_else(|| tr("Waiting for step details from WoW.").into());
                        let note = column![
                            caption(g.step_label(step)),
                            title_text(title(ps, g, step), 26).color(GOLDEN),
                            text(words)
                                .size(17)
                                .line_height(1.4)
                                .color(CREAM)
                                .shaping(text::Shaping::Advanced)
                        ]
                        .spacing(10)
                        .width(Fill);
                        let body = row![action_icon(art, "note", 67), note]
                            .spacing(18)
                            .padding(14);
                        container(details(body).height(Length::Shrink))
                            .center_y(Fill)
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

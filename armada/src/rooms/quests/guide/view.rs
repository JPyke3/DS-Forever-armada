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
    Heading,
    Note,
    Tracked,
}

fn control<'a>(content: impl Into<Pane<'a>>, style: Style, selected: bool) -> Button<'a, Message> {
    button(content).padding([6, 10]).style(move |_, status| {
        let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let background = match style {
            Style::Tracked => color("#193235"),
            _ if selected || hover => color("#3a3020"),
            Style::Tile | Style::Note => color("#29231c"),
            Style::Heading => Color::from_rgba(0.055, 0.09, 0.10, 0.92),
            Style::Plain => Color::TRANSPARENT,
        };
        let edge = match style {
            Style::Tracked if !selected => color("#649a9b"),
            _ if selected || hover => GOLDEN,
            Style::Heading => color("#8b886c"),
            Style::Tile | Style::Note => color("#63533b"),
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
        .font(SERIF)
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

impl Cursor {
    fn header<'a>(self, ps: &Polestar, g: &Guide, inline: bool) -> Pane<'a> {
        static SKY: LazyLock<Handle> = LazyLock::new(|| {
            Handle::from_bytes(include_bytes!("../../../../art/polestar-sky.jpg").as_slice())
        });
        let tool = |icon, label, mode| {
            press(
                control(
                    row![
                        mark(icon, GOLDEN, 16.),
                        text(tr(label)).size(14).color(CREAM)
                    ]
                    .spacing(6)
                    .align_y(Center),
                    Style::Heading,
                    self.mode == mode,
                ),
                msg(self.open(mode)),
            )
        };
        let buttons = if self.mode == Mode::Current && self.shown.is_some() {
            let icon = |name, label, mode| {
                tooltip(
                    press(
                        control(mark(name, GOLDEN, 18.), Style::Heading, false),
                        msg(self.open(mode)),
                    ),
                    text(tr(label)),
                    tooltip::Position::Bottom,
                )
            };
            let map = |label, action| {
                clickable(
                    control(
                        row![mark("map", GOLDEN, 16.), text(tr(label)).size(14)]
                            .spacing(5)
                            .align_y(Center),
                        Style::Heading,
                        false,
                    ),
                    Action::GuideMap(action),
                )
            };
            row![
                map("Full map", MapAction::Open(Origin::Guide, false)),
                map(
                    if inline { "Hide map" } else { "Show map" },
                    MapAction::Inline
                ),
                icon("book", "Guides", Mode::Guides),
                icon("sliders", "Quick settings", Mode::Settings)
            ]
        } else {
            row![
                tool("book", "Guides", Mode::Guides),
                tool("sliders", "Quick settings", Mode::Settings)
            ]
        }
        .spacing(6);
        let step = self
            .shown
            .map(|n| format!("{} {n} {} {}", tr("Step"), tr("of"), g.steps))
            .unwrap_or_default();
        let detail = if g.tool(Tool::Pause).is_some_and(|t| t.value == Some(1)) {
            tr("Paused").to_owned()
        } else if let Some(live) = g.live.filter(|live| Some(*live) != self.shown) {
            format!("{} {live}", tr("Live step"))
        } else if g.complete {
            tr("Guide complete").to_owned()
        } else if let Some(level) = g.gate {
            format!("{} {level}", tr("Requires level"))
        } else {
            ps.step
                .as_ref()
                .and_then(|step| step.quest_title.clone())
                .or_else(|| g.zone.clone().filter(|z| Some(z) != g.title.as_ref()))
                .unwrap_or_default()
        };
        let summary = [levels(g.low, g.high), step, detail]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("    ◆    ");
        let header = column![
            row![
                mark("star", GOLDEN, 20.),
                caption("P O L E S T A R"),
                caption("/"),
                caption(tr("Quests"))
            ]
            .spacing(7)
            .align_y(Center),
            title_text(
                g.title
                    .clone()
                    .unwrap_or_else(|| tr("No active guide").into()),
                32
            )
            .width(Fill)
            .wrapping(text::Wrapping::None),
            text(summary)
                .size(14)
                .line_height(iced::Pixels(18.))
                .color(CREAM)
                .width(Fill)
                .wrapping(text::Wrapping::None)
                .shaping(text::Shaping::Advanced),
        ]
        .spacing(2)
        .padding([4, 16])
        .width(Fill);
        let banner = stack![
            image(SKY.clone())
                .content_fit(ContentFit::Cover)
                .width(Fill)
                .height(Fill),
            container(header)
                .height(Fill)
                .width(Fill)
                .style(|_| container::Style::default().background(
                    Linear::new(Radians(std::f32::consts::FRAC_PI_2))
                        .add_stop(0., color("#101516"))
                        .add_stop(0.32, color("#101516").scale_alpha(0.86))
                        .add_stop(0.65, Color::TRANSPARENT)
                        .add_stop(1., color("#101516").scale_alpha(0.3))
                )),
            container(buttons).padding([9, 13]).align_right(Fill),
        ]
        .width(Fill)
        .height(96);
        let progress = if g.complete {
            1.
        } else {
            g.live.or(g.shown).unwrap_or(0) as f32 / g.steps.max(1) as f32
        };
        column![
            banner,
            progress_bar(0.0..=1., progress)
                .height(3)
                .style(|_| progress_bar::Style {
                    background: color("#55462e").into(),
                    bar: GOLDEN.into(),
                    border: Border::default()
                })
        ]
        .into()
    }

    fn footer<'a>(self, g: &Guide, glyphs: Glyphs) -> Pane<'a> {
        let key =
            |face: Option<Face>, trigger: &'static str, label: &'static str, action: Action| {
                let badge = face.map(|f| glyphs.badge(f));
                let enabled = !matches!(action, Action::Idle);
                let ink = if enabled {
                    badge.map_or(CREAM, |b| b.ink)
                } else {
                    DIM.scale_alpha(0.55)
                };
                let symbol = badge.map_or(trigger, |b| b.symbol);
                let glyph = container(
                    text(symbol)
                        .size(12)
                        .color(ink)
                        .shaping(text::Shaping::Advanced),
                )
                .center_x(if badge.is_some() { 21 } else { 29 })
                .center_y(21)
                .style(move |_| {
                    container::Style::default().border(Border {
                        color: ink,
                        width: 1.,
                        radius: if badge.is_some() { 11. } else { 4. }.into(),
                    })
                });
                let words =
                    text(tr(label))
                        .size(15)
                        .color(if enabled && matches!(face, Some(Face::Y)) {
                            GOLDEN
                        } else {
                            ink
                        });
                clickable(
                    control(
                        container(row![glyph, words].spacing(7).align_y(Center)).center_x(Fill),
                        Style::Tile,
                        false,
                    )
                    .width(Fill),
                    action,
                )
            };
        let mut bar = row![].spacing(7);
        let current = self.mode == Mode::Current && self.shown.is_some();
        if current {
            bar = bar.push(key(None, "LT", "Previous", self.navigate(g, false)));
        } else if let Some(back) = self.back() {
            bar = bar.push(key(Some(Face::B), "", "Back", Action::Guide(back)));
        }
        if g.steps > 0 && !matches!(self.mode, Mode::Steps { .. }) {
            bar = bar.push(key(
                Some(Face::X),
                "",
                "All steps",
                self.browse(self.shown.unwrap_or(1)),
            ));
        }
        if self.mode != Mode::Actions {
            bar = bar.push(key(Some(Face::Y), "", "Actions", self.open(Mode::Actions)));
        }
        if current {
            bar = bar.push(key(None, "RT", "Next", self.navigate(g, true)));
        } else if let Mode::Steps { step, .. } = self.mode {
            bar = bar.push(key(
                None,
                "RT",
                "Next",
                if step < g.steps {
                    self.browse(step + 1)
                } else {
                    Action::Idle
                },
            ));
        }
        container(bar)
            .padding([7, 13])
            .width(Fill)
            .style(|_| container::Style::default().background(color("#100f0d")))
            .into()
    }

    fn item<'a>(self, i: usize, item: Item, selected: bool) -> Pane<'a> {
        let grid = self.mode == Mode::Actions;
        let split = matches!(self.mode, Mode::Steps { .. });
        let style = match item.icon {
            "tracked" => Style::Tracked,
            "note" if self.mode == Mode::Current => Style::Note,
            _ if grid || matches!(self.mode, Mode::Confirm(_)) => Style::Tile,
            _ => Style::Plain,
        };
        let tint = match item.icon {
            "done" | "fold" => GREEN,
            "tracked" => BLUE,
            "reset" => color("#f0a18c"),
            "note" => color("#dfd0b6"),
            _ => CREAM,
        };
        let mut line = row![].align_y(Center).spacing(9);
        if !item.icon.is_empty() {
            line = line.push(mark(
                item.icon,
                if tint == CREAM || style == Style::Note {
                    GOLDEN
                } else {
                    tint
                },
                18.,
            ));
        }
        let size = if style == Style::Note {
            14
        } else if grid || split || self.mode == Mode::Settings {
            15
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
        let padding = if grid {
            10
        } else if self.mode == Mode::Settings {
            5
        } else {
            6
        };
        let mut b = control(line, style, selected)
            .width(Fill)
            .padding([padding, 10]);
        if matches!(self.mode, Mode::Confirm(_)) {
            b = b.padding([9, 17]);
        }
        let action = match item.action {
            Action::Guide(c) if c.previous.is_some() => Action::Guide(Self {
                previous: Some((self.mode, i)),
                ..c
            }),
            action => action,
        };
        clickable(b, action)
    }

    fn item_list<'a>(self, items: Vec<Item>) -> Pane<'a> {
        let mut list = column![].spacing(if self.mode == Mode::Actions { 7 } else { 2 });
        let mut section = String::new();
        let index = self.selected.min(items.len().saturating_sub(1));
        let mut iter = items.into_iter().enumerate();
        while let Some((i, item)) = iter.next() {
            if !item.section.is_empty() && section != item.section {
                section.clone_from(&item.section);
                list = list.push(container(caption(section.clone())).padding([4, 8]));
            }
            let selected =
                |i| i == index && !matches!(self.mode, Mode::Steps { detail: false, .. });
            let first = self.item(i, item, selected(i));
            if self.mode == Mode::Actions {
                let second = iter.next().map_or_else(
                    || Space::with_width(Fill).into(),
                    |(j, item)| self.item(j, item, selected(j)),
                );
                list = list.push(row![first, second].spacing(8));
            } else {
                list = list.push(first);
            }
        }
        list.into()
    }

    fn objectives_view<'a>(
        self,
        ps: &Polestar,
        g: &Guide,
        step: i64,
        inline: Option<&'a TerrainView>,
    ) -> Pane<'a> {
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
            title_text(
                title,
                if inline.is_some() {
                    20
                } else if split {
                    22
                } else {
                    26
                }
            )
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
                i == self.selected && !split,
            );
            bar = bar.push(clickable(button, item.action));
        }
        let mut body = column![].spacing(3);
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
        if detail.is_none() {
            body = body.push(note(tr("Waiting for step details from WoW.")));
        } else if split
            && let Some(npc) = detail.and_then(|s| s.goals.iter().find_map(|g| g.npc.clone()))
        {
            body = body.push(note(npc).color(GOLDEN));
        }
        let mut footnote = None;
        for (j, mut item) in items.into_iter().enumerate() {
            let i = j + usize::from(fold.is_some_and(|f| j >= f));
            let selected =
                i == self.selected && !matches!(self.mode, Mode::Steps { detail: false, .. });
            if inline.is_some() && item.icon == "note" {
                if item.label.chars().count() > 155 {
                    item.label = item.label.chars().take(152).collect::<String>() + "…";
                }
                footnote = Some(self.item(i, item, selected));
                continue;
            }
            if item.icon == "tracked"
                && !split
                && inline.is_none()
                && let Some((x, y)) = ps.step.as_ref().and_then(|s| s.x.zip(s.y))
            {
                item.label
                    .push_str(&format!("    {:.1}, {:.1}", x * 100., y * 100.));
            }
            body = body.push(self.item(i, item, selected));
        }
        if let Some(map) = inline {
            let panels = row![
                container(list_scroll(body))
                    .width(Length::FillPortion(6))
                    .height(Fill),
                container(self.inline(map))
                    .width(Length::FillPortion(5))
                    .height(Fill)
            ]
            .spacing(10)
            .height(Fill);
            column![panels]
                .push_maybe(footnote)
                .spacing(5)
                .height(Fill)
                .into()
        } else if split {
            details(body).into()
        } else {
            list_scroll(body).into()
        }
    }

    fn step_list<'a>(self, ps: &Polestar, g: &Guide, step: i64) -> Pane<'a> {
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
            container(list_scroll(list)).width(Length::FillPortion(36)),
            container(self.objectives_view(ps, g, step, None)).width(Length::FillPortion(64))
        ]
        .spacing(9)
        .height(Fill)
        .into()
    }

    fn confirm<'a>(self, ps: &Polestar, g: &Guide, command: Command) -> Pane<'a> {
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
        self,
        ps: &Polestar,
        glyphs: Glyphs,
        map: &'a TerrainView,
        inline: bool,
    ) -> Pane<'a> {
        let Some(g) = &ps.guide else {
            return note(tr("No guide")).into();
        };
        let body: Pane<'a> = match self.mode {
            Mode::Current if self.shown.is_some() => {
                self.objectives_view(ps, g, self.shown.unwrap(), inline.then_some(map))
            }
            Mode::Steps { step, .. } => self.step_list(ps, g, step),
            Mode::Note(step) => {
                let words = ps
                    .details
                    .get(&(g.stamp, step))
                    .and_then(|s| s.note.clone())
                    .unwrap_or_default();
                list_scroll(
                    column![
                        title_text(tr("Guide note"), 26),
                        text(words).size(18).color(CREAM)
                    ]
                    .spacing(12),
                )
                .into()
            }
            Mode::Confirm(command) => self.confirm(ps, g, command),
            mode => {
                let label = match mode {
                    Mode::Actions => "Guide actions",
                    Mode::More => "More actions",
                    Mode::Settings => "Quick settings",
                    Mode::Pins => "Pin along the way",
                    Mode::Services => "Nearby services",
                    Mode::Guides => "Choose guide",
                    Mode::Browse { new_tab: true } => "Open in new tab",
                    Mode::Browse { new_tab: false } => "Browse all",
                    Mode::Paths => "Choose your path",
                    _ if g.complete => "Guide complete",
                    _ => "No active guide",
                };
                let items = self.items(ps, g);
                let mut body = column![title_text(tr(label), 25)].spacing(6);
                if g.hidden && matches!(mode, Mode::Settings | Mode::Actions) {
                    body = body.push(note(tr("Polestar windows are hidden on the top screen.")));
                }
                if items.is_empty() {
                    body = body.push(note(tr("No available choices reported by Polestar.")));
                }
                body.push(list_scroll(self.item_list(items)))
                    .height(Fill)
                    .into()
            }
        };
        container(
            column![
                self.header(ps, g, inline),
                container(body).padding([7, 14]).width(Fill).height(Fill),
                self.footer(g, glyphs)
            ]
            .height(Fill),
        )
        .height(Fill)
        .width(Fill)
        .style(|_| {
            container::Style::default()
                .background(
                    Linear::new(Radians(std::f32::consts::PI))
                        .add_stop(0., color("#27221a"))
                        .add_stop(1., color("#141310")),
                )
                .color(CREAM)
        })
        .into()
    }
}

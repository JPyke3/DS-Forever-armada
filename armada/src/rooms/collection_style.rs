use super::*;
use crate::companion::focus::confirm_button;
use iced::widget::{Space, column};
use iced::{
    Alignment::Center, Degrees, Font, Shadow, Vector, color, font::Weight, gradient::Linear,
};

pub(super) const MEDIUM: Font = Font {
    weight: Weight::Medium,
    ..Font::DEFAULT
};
pub(super) const SEMIBOLD: Font = Font {
    weight: Weight::Semibold,
    ..Font::DEFAULT
};
pub(super) const BOLD: Font = Font {
    weight: Weight::Bold,
    ..Font::DEFAULT
};

pub(super) fn label<'a>(value: impl Into<String>, size: f32) -> Text<'a> {
    text(value.into())
        .size(size)
        .font(MEDIUM)
        .shaping(text::Shaping::Advanced)
        .wrapping(text::Wrapping::None)
}

pub(super) fn shadowed<'a>(make: impl Fn() -> Text<'a>, tint: Color) -> Pane<'a> {
    stack![
        container(make().color(color!(0x000000, 0.85))).padding(iced::padding::top(1)),
        make().color(tint),
    ]
    .into()
}

pub(super) fn title<'a>(value: &str, size: f32, tint: Color) -> Pane<'a> {
    shadowed(
        || label(value, size).font(skin::BOOK).line_height(1.03),
        tint,
    )
}

pub(super) fn token(_: &Theme) -> container::Style {
    container::Style::default()
        .background(color!(0x0a0707))
        .border(iced::border::rounded(6))
        .shadow(Shadow {
            color: color!(0x030101, 0.7),
            offset: Vector::new(0., 2.),
            blur_radius: 5.,
        })
}

pub(super) fn sheet<'a>(grid: impl Into<Pane<'a>>) -> Pane<'a> {
    container(grid)
        .padding(iced::Padding::new(2.).top(0).bottom(5))
        .width(Fill)
        .height(Fill)
        .into()
}

pub(super) fn tile<'a>(content: impl Into<Pane<'a>>, selected: bool) -> Button<'a, Message> {
    let face = container(content)
        .padding([0, 11])
        .center_y(Fill)
        .width(Fill);
    let mut layers = stack![face];
    if selected {
        for (angle, depth) in [(0., 0.16), (90., 0.04)] {
            layers = layers.push(container(Space::new(Fill, Fill)).style(move |_| {
                let glow = color!(0xffb73a, 0.22);
                container::background(
                    Linear::new(Degrees(angle))
                        .add_stop(0., glow)
                        .add_stop(depth, glow.scale_alpha(0.))
                        .add_stop(1. - depth, glow.scale_alpha(0.))
                        .add_stop(1., glow),
                )
            }));
        }
    }
    button(layers)
        .padding(0)
        .width(Fill)
        .height(Fill)
        .clip(true)
        .style(move |theme, state| {
            let active =
                selected || matches!(state, button::Status::Hovered | button::Status::Pressed);
            let colors = skin::colors(theme);
            let (background, edge) = if active && skin::is_classic(theme) {
                (
                    Linear::new(Degrees(110.))
                        .add_stop(0., color!(0xa65226, 0.73))
                        .add_stop(0.75, color!(0x783118, 0.48))
                        .add_stop(1., color!(0x9d5e27, 0.46)),
                    color!(0xffd58a),
                )
            } else if active {
                (
                    Linear::new(Degrees(110.))
                        .add_stop(0., colors.selected)
                        .add_stop(1., colors.panel),
                    colors.focus,
                )
            } else {
                (
                    Linear::new(Degrees(90.))
                        .add_stop(0., color!(0x0b0909, 0.36))
                        .add_stop(1., color!(0x181316, 0.26)),
                    color!(0xcbb185, 0.17),
                )
            };
            button::Style {
                background: Some(background.into()),
                text_color: colors.text,
                border: iced::border::color(edge).width(if selected {
                    1.5
                } else if active {
                    1.
                } else {
                    0.5
                }),
                ..Default::default()
            }
        })
}

pub(super) struct Pager<'a> {
    pub keys: [&'static str; 2],
    pub turns: [Option<(String, Message)>; 2],
    pub filter: &'a str,
    pub open: Option<Message>,
    pub page: std::ops::Range<usize>,
    pub total: usize,
}

impl Pager<'_> {
    pub(super) fn view<'a>(self, stacked: bool) -> Pane<'a> {
        let range = if self.page.is_empty() {
            "0".into()
        } else {
            tr_format(
                "{start}–{end} of {total}",
                &[
                    ("start", &(self.page.start + 1)),
                    ("end", &self.page.end),
                    ("total", &self.total),
                ],
            )
        };
        let text = if self.open.is_some() {
            format!("{} ⌄", self.filter)
        } else {
            self.filter.to_owned()
        };
        let filter = shadowed(
            || label(&text, if stacked { 15.3 } else { 16. }).font(SEMIBOLD),
            color!(0xffdf9f),
        );
        let range = shadowed(
            || label(&range, if stacked { 13.3 } else { 15. }),
            color!(0xebdfce),
        );
        let center: Pane<'a> = if stacked {
            column![filter, range].align_x(Center).spacing(1).into()
        } else {
            row![filter, range].align_y(Center).spacing(14).into()
        };
        let center = if stacked {
            strip(center, Length::FillPortion(5))
        } else {
            strip(center, Length::Shrink).padding([0, 8])
        };
        let center = match self.open {
            Some(message) => press(center, message),
            None => center.into(),
        };
        let single = self.turns.iter().all(Option::is_none);
        let turn = |next: bool, target: Option<(String, Message)>| -> Pane<'a> {
            let width = if stacked {
                Length::FillPortion(2)
            } else {
                Fill
            };
            if single {
                return Space::new(width, Fill).into();
            }
            let opacity = if target.is_some() { 1. } else { 0.35 };
            let cap = keycap(self.keys[next as usize], opacity);
            let arrow = label(if next { "›" } else { "‹" }, 32.)
                .font(skin::BOOK)
                .color(color!(0xffdf9f, opacity));
            let name = target.as_ref().map_or("", |(name, _)| name.as_str());
            let caption = label(name, 13.8)
                .font(SEMIBOLD)
                .color(color!(0xeddbbc))
                .width(Fill);
            let face = match (next, stacked) {
                (false, true) => row![cap, arrow],
                (true, true) => row![arrow, cap],
                (false, false) => row![cap, arrow, caption],
                (true, false) => row![caption.align_x(iced::Alignment::End), arrow, cap],
            };
            let control = strip(face.spacing(7).align_y(Center).into(), width);
            match target {
                Some((_, message)) => confirm_button(control, message),
                None => control.into(),
            }
        };
        let [prev, next] = self.turns;
        let bar = row![turn(false, prev), center, turn(true, next)]
            .padding([0, if stacked { 11 } else { 6 }])
            .height(if stacked { 59 } else { 51 });
        let mut contents = column![];
        if stacked {
            contents = contents.push(
                container(Space::new(Fill, 1))
                    .style(|_| container::background(color!(0xcbac68, 0.29))),
            );
        }
        container(contents.push(bar))
            .style(|_| {
                container::background(
                    Linear::new(Degrees(180.))
                        .add_stop(0., color!(0x130d0b, 0.))
                        .add_stop(1., color!(0x130d0b, 0.7)),
                )
            })
            .into()
    }
}

fn strip<'a>(content: Pane<'a>, width: Length) -> Button<'a, Message> {
    button(
        container(content)
            .width(width)
            .align_x(Center)
            .center_y(Fill),
    )
    .width(width)
    .height(Fill)
    .padding(0)
    .clip(true)
    .style(|_, status| button::Style {
        background: matches!(status, button::Status::Hovered | button::Status::Pressed)
            .then(|| color!(0x38251a, 0.6).into()),
        ..Default::default()
    })
}

fn keycap<'a>(symbol: &str, opacity: f32) -> Pane<'a> {
    let key = label(symbol, 13.5)
        .font(BOLD)
        .color(color!(0xeedfc1, opacity));
    container(key)
        .center_x(29)
        .center_y(26)
        .style(move |_| {
            container::Style::default()
                .background(color!(0x1a1613, opacity))
                .border(
                    iced::border::rounded(5)
                        .width(1)
                        .color(color!(0x9f907a, opacity)),
                )
                .shadow(Shadow {
                    color: color!(0x000000, opacity),
                    offset: Vector::new(0., 2.),
                    blur_radius: 1.,
                })
        })
        .into()
}

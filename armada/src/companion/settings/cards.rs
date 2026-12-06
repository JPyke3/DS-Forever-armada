mod pictures;

use std::sync::LazyLock;

use iced::widget::{Column, Row, Space, button, column, container, image, row, stack, text};
use iced::{Alignment, ContentFit, Element, Fill, Length, Theme};

use super::{Event, Message, focus, skin, tr};
pub(in crate::companion) use pictures::Picture;

pub(in crate::companion) struct Card<'a> {
    picture: Picture,
    title: &'static str,
    value: String,
    width: u16,
    body: Body<'a>,
}

enum Body<'a> {
    Expand(Column<'a, Message>),
    Open(Message, &'static str),
}

impl<'a> Card<'a> {
    pub(in crate::companion) fn new(
        picture: Picture,
        title: &'static str,
        value: impl Into<String>,
        controls: Column<'a, Message>,
    ) -> Self {
        Self {
            picture,
            title,
            value: value.into(),
            width: 1,
            body: Body::Expand(controls),
        }
    }

    pub(in crate::companion) fn link(
        picture: Picture,
        title: &'static str,
        value: &'static str,
        action: Message,
        id: &'static str,
    ) -> Self {
        Self {
            picture,
            title,
            value: value.into(),
            width: 1,
            body: Body::Open(action, id),
        }
    }

    pub(in crate::companion) fn wide(mut self) -> Self {
        self.width = 2;
        self
    }
}

pub(in crate::companion) fn card_row<'a>(
    open: Option<Picture>,
    columns: u16,
    cards: impl IntoIterator<Item = Card<'a>>,
) -> Column<'a, Message> {
    let mut strip = Row::new().spacing(10).width(Fill);
    let mut detail = None;
    let mut used = 0;
    for card in cards {
        let selected = open == Some(card.picture) && matches!(&card.body, Body::Expand(_));
        let (action, id) = match card.body {
            Body::Open(action, id) => (action, Some(id)),
            Body::Expand(controls) => {
                if selected {
                    detail = Some(
                        container(
                            row![
                                card.picture
                                    .image()
                                    .width(Length::FillPortion(1))
                                    .height(140),
                                container(controls.spacing(8)).width(Length::FillPortion(2)),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(14),
                        )
                        .padding(12)
                        .width(Fill)
                        .style(skin::panel),
                    );
                }
                (Message::Settings(Event::ToggleCard(card.picture)), None)
            }
        };
        let label = column![
            container(card.picture.image().width(Fill).height(Fill))
                .height(Fill)
                .max_height(108),
            text(tr(card.title))
                .font(skin::body_font())
                .size(20)
                .line_height(1.0),
            text(tr(&card.value).to_owned())
                .font(skin::body_font())
                .size(17)
                .line_height(1.0)
                .style(skin::accent_text),
        ]
        .spacing(3)
        .height(Fill);
        strip = strip.push(focus::button_with_id(
            button(label)
                .padding(7)
                .width(Length::FillPortion(card.width))
                .height(184)
                .style(move |theme, status| {
                    let colors = skin::colors(theme);
                    let mut style = skin::button_style(theme, skin::Button::Bronze, status);
                    style.background = Some(
                        if selected {
                            colors.selected
                        } else {
                            colors.raised
                        }
                        .into(),
                    );
                    if selected {
                        style.border.color = colors.accent;
                        style.border.width = 2.0;
                    }
                    style
                }),
            action,
            id,
        ));
        used += card.width;
    }
    if used < columns {
        strip = strip.push(Space::with_width(Length::FillPortion(columns - used)));
    }
    column![strip].push_maybe(detail).spacing(9)
}

pub(in crate::companion) fn section(title: &'static str) -> text::Text<'static> {
    skin::heading(tr(title), 29)
}

pub(super) fn line<'a>(title: &'static str, content: Column<'a, Message>) -> Element<'a, Message> {
    container(
        row![
            text(tr(title))
                .size(22)
                .font(skin::body_font())
                .width(Length::FillPortion(2)),
            container(content.spacing(6)).width(Length::FillPortion(3)),
        ]
        .align_y(Alignment::Center)
        .spacing(12),
    )
    .width(Fill)
    .padding([10, 18])
    .style(|theme| {
        let colors = skin::colors(theme);
        container::Style::default().background(iced::Color {
            a: 0.7,
            ..colors.raised
        })
    })
    .into()
}

pub(super) fn ground<'a>(
    content: impl Into<Element<'a, Message>>,
    rock: Option<image::Handle>,
) -> Element<'a, Message> {
    static GRAIN: LazyLock<image::Handle> = LazyLock::new(|| {
        image::Handle::from_bytes(include_bytes!("../../../art/room_grain.png").as_slice())
    });
    let opacity = if rock.is_some() { 0.13_f32 } else { 0.06_f32 };
    let rock = rock.unwrap_or_else(|| GRAIN.clone());
    stack![
        container(
            image(rock)
                .content_fit(ContentFit::Fill)
                .width(Fill)
                .height(Fill)
                .opacity(opacity),
        )
        .style(|theme| container::Style::default().background(skin::colors(theme).panel)),
        content.into(),
    ]
    .width(Fill)
    .height(Fill)
    .into()
}

pub(super) fn tab_style(theme: &Theme, status: button::Status, active: bool) -> button::Style {
    let colors = skin::colors(theme);
    let kind = if active {
        skin::Button::Selected
    } else {
        skin::Button::Bronze
    };
    let mut style = skin::button_style(theme, kind, status);
    style.border.radius = iced::border::top(5);
    if !active {
        style.text_color = colors.accent;
    }
    style
}

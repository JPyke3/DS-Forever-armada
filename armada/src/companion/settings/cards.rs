mod pictures;

use std::sync::LazyLock;

use iced::widget::{Column, button, column, container, image, row, stack, text};
use iced::{Alignment, ContentFit, Element, Fill, Length, Theme};

use super::{Event, Message, Tab, focus, skin, tr};
pub(in crate::companion) use pictures::Picture;

pub(super) const OPEN_CARD: &str = "settings-open-card";

pub(in crate::companion) struct Card<'a> {
    picture: Picture,
    title: &'static str,
    value: String,
    preview_width: u16,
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
            preview_width: 48,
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
            preview_width: 48,
            body: Body::Open(action, id),
        }
    }

    pub(in crate::companion) fn wide(mut self) -> Self {
        self.preview_width = 72;
        self
    }
}

pub(in crate::companion) fn card_row<'a>(
    open: Option<Picture>,
    _columns: u16,
    cards: impl IntoIterator<Item = Card<'a>>,
) -> Column<'a, Message> {
    Column::with_children(cards.into_iter().map(|card| {
        let (action, id, detail) = match card.body {
            Body::Open(action, id) => (action, Some(id), None),
            Body::Expand(controls) => {
                let key = card.picture;
                (
                    Message::Settings(Event::ToggleCard(key)),
                    None,
                    (open == Some(key)).then_some(controls),
                )
            }
        };
        let selected = detail.is_some();
        let label = row![
            container(card.picture.view(card.preview_width.into(), 38.into())).center_x(72),
            text(tr(card.title))
                .font(skin::body_font())
                .size(17)
                .width(Fill),
            container(
                text(tr(&card.value).to_owned())
                    .size(14)
                    .style(skin::accent_text)
            )
            .max_width(170),
            text(if selected { "−" } else { "›" })
                .size(20)
                .style(skin::accent_text),
        ]
        .align_y(Alignment::Center)
        .spacing(9);
        let button = focus::button_with_id(
            button(label)
                .padding([5, 10])
                .width(Fill)
                .style(move |theme, status| {
                    let kind = if selected {
                        skin::Button::Selected
                    } else {
                        skin::Button::Bronze
                    };
                    skin::button_style(theme, kind, status)
                }),
            action,
            id.or(selected.then_some(OPEN_CARD)),
        );
        column![button]
            .push_maybe(detail.map(|controls| {
                container(controls.spacing(8))
                    .width(Fill)
                    .padding(10)
                    .style(skin::panel)
            }))
            .spacing(4)
            .into()
    }))
    .spacing(6)
}

pub(in crate::companion) fn section(title: &'static str) -> text::Text<'static> {
    skin::heading(tr(title), 21)
}

pub(super) fn line<'a>(title: &'static str, content: Column<'a, Message>) -> Element<'a, Message> {
    container(
        row![
            text(tr(title))
                .size(17)
                .font(skin::body_font())
                .width(Length::FillPortion(2)),
            container(content.spacing(6)).width(Length::FillPortion(4)),
        ]
        .align_y(Alignment::Center)
        .spacing(8),
    )
    .width(Fill)
    .padding([6, 10])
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

pub(super) fn tab(tab: Tab, selected: bool) -> Element<'static, Message> {
    let label = row![
        container(tab.picture().view(40.into(), 36.into()))
            .padding(2)
            .style(skin::panel),
        text(tr(tab.label()))
            .font(skin::title_font())
            .size(17)
            .width(Fill),
    ]
    .align_y(Alignment::Center)
    .spacing(8);
    focus::button_with_id(
        button(container(label).center_y(Fill))
            .width(Fill)
            .height(Fill)
            .padding([3, 8])
            .style(move |theme, status| tab_style(theme, status, selected)),
        Message::Settings(Event::Tab(tab)),
        Some(tab.id()),
    )
}

fn tab_style(theme: &Theme, status: button::Status, active: bool) -> button::Style {
    let colors = skin::colors(theme);
    let highlighted = active || matches!(status, button::Status::Hovered | button::Status::Pressed);
    let background = highlighted.then(|| {
        iced::gradient::Linear::new(iced::Radians(std::f32::consts::FRAC_PI_2))
            .add_stop(
                0.,
                if active {
                    colors.selected
                } else {
                    colors.raised
                },
            )
            .add_stop(1., colors.ink)
            .into()
    });
    button::Style {
        background,
        text_color: if highlighted {
            colors.accent
        } else {
            colors.text
        },
        ..button::Style::default()
    }
}

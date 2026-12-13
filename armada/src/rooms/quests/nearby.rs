use super::*;
use crate::world::{GuideTool, RouteSource, ServiceKey, ToolKind};
use iced::widget::{column, row};

const PAGE_SIZE: usize = 5;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Open,
    Back,
    More,
    Page(bool),
    Move(bool),
    Accept,
    Choose(Command),
    EndTrip(i64),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum MenuPage {
    #[default]
    Closed,
    Quick,
    More(usize),
}

#[derive(Default)]
pub(super) struct Menu {
    page: MenuPage,
    index: usize,
    error: Option<String>,
    pub(super) pending: Option<Command>,
}

impl Menu {
    pub(super) fn open(&self) -> bool {
        self.page != MenuPage::Closed
    }

    pub(super) fn complete(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => *self = Self::default(),
            Err(error) => {
                self.pending = None;
                self.error = Some(error);
            }
        }
    }
}

fn tools(ps: &Polestar) -> &[GuideTool] {
    ps.guide
        .as_ref()
        .filter(|g| g.have && g.open && g.companion != Some(false))
        .map_or(&[], |g| g.tools.as_slice())
}

fn quick(tool: &GuideTool) -> Option<usize> {
    match tool.service {
        Some(ServiceKey::Vendor) => Some(0),
        Some(ServiceKey::Flight) => Some(1),
        Some(ServiceKey::Repair) => Some(2),
        Some(ServiceKey::Innkeeper) => Some(3),
        _ => None,
    }
}

fn end_trip(ps: &Polestar, requested: i64) -> Option<Command> {
    let route = ps.active_route()?;
    let RouteSource::Trip { id, .. } = route.source else {
        return None;
    };
    if requested != id {
        return None;
    }
    tools(ps)
        .iter()
        .find(|t| t.kind == ToolKind::EndTrip && t.value == Some(id))
        .map(|t| t.command(0))
}

struct Choices<'a> {
    services: Vec<&'a GuideTool>,
    more: bool,
    pages: usize,
    page: usize,
}

impl<'a> Choices<'a> {
    fn from(ps: &'a Polestar, page: MenuPage) -> Self {
        let mut all = tools(ps)
            .iter()
            .filter(|tool| tool.kind == ToolKind::Service && tool.title.is_some())
            .collect::<Vec<_>>();
        let quick_count = all.iter().filter(|tool| quick(tool).is_some()).count();
        if matches!(page, MenuPage::More(_)) || quick_count == 0 {
            all.retain(|tool| quick(tool).is_none());
            let pages = all.len().div_ceil(PAGE_SIZE).max(1);
            let page = match page {
                MenuPage::More(page) => page.min(pages - 1),
                _ => 0,
            };
            Self {
                services: all
                    .into_iter()
                    .skip(page * PAGE_SIZE)
                    .take(PAGE_SIZE)
                    .collect(),
                more: false,
                pages,
                page,
            }
        } else {
            let more = all.len() > quick_count;
            all.retain(|tool| quick(tool).is_some());
            all.sort_by_key(|tool| quick(tool));
            Self {
                services: all,
                more,
                pages: 1,
                page: 0,
            }
        }
    }

    fn len(&self) -> usize {
        self.services.len() + usize::from(self.more) + 2 * usize::from(self.pages > 1)
    }

    fn select(&self, index: usize) -> Option<Event> {
        let index = index.min(self.len().saturating_sub(1));
        if let Some(tool) = self.services.get(index) {
            return Some(Event::Choose(tool.command(0)));
        }
        if self.more {
            return Some(Event::More);
        }
        (self.pages > 1).then_some(Event::Page(index > self.services.len()))
    }
}

impl State {
    pub(crate) fn nearby_available(&self, docs: &Docs) -> bool {
        self.options.enabled
            && docs.polestar.guide.as_ref().is_some_and(|g| {
                g.have
                    && g.companion != Some(false)
                    && (g.nearby
                        || g.tools
                            .iter()
                            .any(|tool| tool.kind == ToolKind::Service && tool.title.is_some()))
            })
    }

    pub(crate) fn nearby_open(&self) -> bool {
        self.nearby.open()
    }

    pub(crate) fn dismiss_nearby(&mut self) -> bool {
        if !self.nearby.open() {
            return false;
        }
        self.nearby.page = MenuPage::Closed;
        self.nearby.error = None;
        true
    }

    pub(crate) fn nearby_event(
        &mut self,
        event: Event,
        world: &World,
        input: Option<&mut InputControls>,
    ) {
        let docs = &world.docs;
        let ps = &docs.polestar;
        if !self.options.enabled || !world.in_world {
            return;
        }
        let choices = Choices::from(ps, self.nearby.page);
        let event = match event {
            Event::Accept if self.nearby.open() => {
                let Some(event) = choices.select(self.nearby.index) else {
                    return;
                };
                event
            }
            _ => event,
        };
        match event {
            Event::Open if self.nearby_available(docs) => {
                if self.nearby.open() {
                    self.dismiss_nearby();
                } else {
                    self.nearby.page = MenuPage::Quick;
                    self.nearby.index = 0;
                    self.nearby.error = None;
                }
            }
            Event::Back => {
                if matches!(self.nearby.page, MenuPage::More(_)) {
                    self.nearby.page = MenuPage::Quick;
                    self.nearby.index = usize::MAX;
                    self.nearby.error = None;
                } else {
                    self.dismiss_nearby();
                }
            }
            Event::More if self.nearby.open() => {
                self.nearby.page = MenuPage::More(0);
                self.nearby.index = 0;
            }
            Event::Page(next) if self.nearby.open() => {
                self.nearby.page = MenuPage::More(if next {
                    (choices.page + 1) % choices.pages
                } else {
                    (choices.page + choices.pages - 1) % choices.pages
                });
                self.nearby.index = 0;
            }
            Event::Move(back) if self.nearby.open() && choices.len() > 0 => {
                let len = choices.len();
                self.nearby.index =
                    (self.nearby.index.min(len - 1) + if back { len - 1 } else { 1 }) % len;
            }
            Event::Choose(_) | Event::EndTrip(_) => {
                let command = match event {
                    Event::Choose(command) if self.nearby.open() => choices
                        .services
                        .iter()
                        .any(|t| t.command(0) == command)
                        .then_some(command),
                    Event::EndTrip(id) => end_trip(ps, id),
                    _ => return,
                };
                let result = if docs.corpse_run() {
                    Err(tr("Return to your body before changing routes.").into())
                } else if world.fields["actionbar"]["hudS"]["c"] == true {
                    Err(tr("Try again after combat.").into())
                } else if let Some(input) = input {
                    match command {
                        Some(command) => self
                            .session
                            .send(input, command, ps, Instant::now())
                            .map(|()| command),
                        None => Err(tr(
                            "The destination or service list changed. Check it and try again.",
                        )
                        .into()),
                    }
                } else {
                    Err(tr("Start WoW with Respec to use Nearby services.").into())
                };
                match result {
                    Ok(command) => {
                        self.nearby.pending = Some(command);
                        self.nearby.error = None;
                    }
                    Err(error) => self.nearby.error = Some(error),
                }
            }
            _ => {}
        }
    }

    pub(crate) fn nearby_error(&self) -> Option<&str> {
        self.nearby.error.as_deref()
    }

    pub(crate) fn nearby_overlay<'a>(
        &'a self,
        docs: &'a Docs,
        live: bool,
        display: controller::Display,
    ) -> Option<Pane<'a>> {
        if !self.nearby.open() {
            return None;
        }
        let choices = Choices::from(&docs.polestar, self.nearby.page);
        let more = matches!(self.nearby.page, MenuPage::More(_));
        let back = Message::Quest(Action::Nearby(Event::Back));
        let glyph = |face| controller::ButtonGlyph::Face(display.command_badge(face)).view(18.);
        let mut list = column![
            row![
                heading(tr(if more { "More services" } else { "Nearby" }))
                    .size(20)
                    .width(Fill),
                press(
                    action(
                        row![
                            glyph(controller::Face::B),
                            text(tr(if more { "Back" } else { "Close" })).size(14)
                        ]
                        .align_y(iced::Alignment::Center)
                        .spacing(4),
                        false
                    ),
                    back
                )
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center)
        ]
        .spacing(4);
        for (index, tool) in choices.services.iter().enumerate() {
            let Some(label) = tool.title.as_deref() else {
                continue;
            };
            let focused = index == self.nearby.index.min(choices.len() - 1);
            let face = row![text(label).size(17).width(Fill)]
                .push_maybe(focused.then(|| glyph(controller::Face::A)))
                .align_y(iced::Alignment::Center)
                .spacing(4);
            list = list.push(press(
                cursor_action(face, focused).width(Fill).padding([5, 9]),
                Message::Quest(Action::Nearby(Event::Choose(tool.command(0)))),
            ));
        }
        if choices.more {
            list = list.push(press(
                cursor_action(
                    text(tr("More services")).size(16),
                    self.nearby.index >= choices.services.len(),
                )
                .width(Fill),
                Message::Quest(Action::Nearby(Event::More)),
            ));
        }
        if choices.pages > 1 {
            let index = self.nearby.index.min(choices.len() - 1);
            let pager = |next, text_label| {
                press(
                    cursor_action(
                        text(text_label).size(15),
                        index == choices.services.len() + usize::from(next),
                    ),
                    Message::Quest(Action::Nearby(Event::Page(next))),
                )
            };
            list = list.push(
                row![
                    pager(false, tr("Previous")),
                    container(note(format!("{} / {}", choices.page + 1, choices.pages)))
                        .center_x(Fill),
                    pager(true, tr("Next"))
                ]
                .align_y(iced::Alignment::Center),
            );
        }
        if let Some(error) = self.nearby_error() {
            list = list.push(note(error));
        } else if self.nearby.pending.is_some() {
            list = list.push(note(tr("Waiting for Polestar…")));
        } else if choices.services.is_empty() {
            list = list.push(note(tr(if !live {
                "Start WoW with Respec to load nearby services."
            } else if docs.polestar.guide.as_ref().is_some_and(|g| g.open) {
                "Polestar found no services to show here."
            } else {
                "Loading nearby services…"
            })));
        }
        Some(panel(list).padding(9).width(245).into())
    }
}

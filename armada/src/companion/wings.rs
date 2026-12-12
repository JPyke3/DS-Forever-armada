use super::*;
use crate::platform::{UpperOutput, WingsSurface};

#[derive(Default)]
pub(super) enum Layer {
    #[default]
    Off,
    Opening(window::Id, UpperOutput),
    Ready {
        id: window::Id,
        surface: WingsSurface,
        pieces: Option<dashboard::Pieces>,
    },
    Failed(UpperOutput),
}

impl Layer {
    pub fn ready(&self) -> bool {
        matches!(self, Self::Ready { .. })
    }

    pub fn closed(&mut self, closed: window::Id) {
        match self {
            Self::Ready { id, surface, .. } if *id == closed => {
                *self = Self::Failed(surface.output)
            }
            Self::Opening(id, output) if *id == closed => *self = Self::Failed(*output),
            _ => {}
        }
    }

    fn close(&mut self) -> Task<Message> {
        match std::mem::take(self) {
            Self::Opening(id, _) | Self::Ready { id, .. } => window::close(id),
            _ => Task::none(),
        }
    }

    pub fn opened(&mut self, id: window::Id, handle: Option<u32>) -> Task<Message> {
        let Self::Opening(expected, output) = *self else {
            return Task::none();
        };
        if id != expected {
            return Task::none();
        }
        if let Some(surface) = handle.and_then(|handle| {
            WingsSurface::new(handle, output)
                .map_err(|e| eprintln!("Wings overlay unavailable: {e}"))
                .ok()
        }) {
            *self = Self::Ready {
                id,
                surface,
                pieces: None,
            };
            window::change_mode(id, window::Mode::Windowed)
        } else {
            *self = Self::Failed(output);
            window::close(id)
        }
    }
}

impl Companion {
    pub(super) fn update_wings(&mut self, output: Option<UpperOutput>) -> Task<Message> {
        let top = &self.dashboard.top;
        let bottom = &self.settings.bottom;
        let Some(output) = output.filter(|_| {
            self.display == Display::Lower
                && self.secondary_display()
                && bottom.layout().combat == bottom::Combat::Top
                && bottom.preferences().app_wings
                && top.app_capable
                && self.dashboard.live_hud
        }) else {
            return self.wings.close();
        };
        match &mut self.wings {
            Layer::Ready { surface, .. } if surface.output == output => self.sync_wings_frame(),
            Layer::Opening(_, current) | Layer::Failed(current) if *current == output => {
                Task::none()
            }
            _ => {
                let close = self.wings.close();
                let mut settings = window::Settings {
                    size: Size::new(output.width.into(), output.height.into()),
                    visible: false,
                    decorations: false,
                    level: window::Level::AlwaysOnTop,
                    ..Default::default()
                };
                settings.platform_specific.override_redirect = true;
                let (id, opened) = window::open(settings);
                self.wings = Layer::Opening(id, output);
                Task::batch([
                    close,
                    opened
                        .then(platform::wings_handle)
                        .map(move |handle| Message::WingsHandle(id, handle)),
                ])
            }
        }
    }

    pub(super) fn sync_wings_frame(&mut self) -> Task<Message> {
        let Layer::Ready {
            id,
            surface,
            pieces,
        } = &mut self.wings
        else {
            return Task::none();
        };
        let output = surface.output;
        let size = Size::new(output.width.into(), output.height.into());
        *pieces = self
            .dashboard
            .top
            .pieces(self.log.world.docs.wings.as_ref(), size);
        let clip: Vec<_> = pieces
            .iter()
            .flat_map(|p| p.boxes.iter().flatten().copied())
            .collect();
        if let Err(error) = surface.show(&clip) {
            eprintln!("Wings overlay lost: {error}");
            let id = *id;
            self.wings = Layer::Failed(output);
            return window::close(id);
        }
        Task::none()
    }

    pub(super) fn wings_view(&self) -> Element<'_, Message> {
        let pieces = match &self.wings {
            Layer::Ready { pieces, .. } => *pieces,
            _ => None,
        };
        iced::widget::canvas(dashboard::UpperBand {
            dashboard: &self.dashboard,
            controller: self.controller.display(),
            pieces,
        })
        .width(Fill)
        .height(Fill)
        .into()
    }
}

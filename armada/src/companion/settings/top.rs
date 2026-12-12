use super::*;
use crate::companion::{
    bottom::{Combat, LayoutChange},
    paint,
};
use crate::world::CastLayout;
use iced::widget::{canvas, column};
use iced::{Point, Rectangle, Renderer, Theme, mouse, touch};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub(in crate::companion) enum Edit {
    Place([f64; 2]),
    Move(i8, i8),
    Save,
    Reset,
    Cancel,
}

impl From<Edit> for Message {
    fn from(edit: Edit) -> Self {
        Message::Settings(Event::Cast(edit))
    }
}

#[derive(Clone, Copy)]
pub(in crate::companion) struct Draft {
    layout: CastLayout,
    spot: [f64; 2],
    sent: Option<Instant>,
}

impl CastLayout {
    fn clamp(&self, mut spot: [f64; 2]) -> [f64; 2] {
        let r = self.rect;
        for (i, (start, size)) in [(r.x, r.w), (r.y, r.h)].into_iter().enumerate() {
            let offset = self.anchor[i] - start;
            spot[i] = (spot[i] * self.screen[i] - offset).clamp(0., self.screen[i] - size);
            spot[i] = (spot[i] + offset) / self.screen[i];
        }
        spot
    }
}

impl Companion {
    fn cast_draft(&self) -> Option<Draft> {
        let layout = self.log.world.docs.cast_layout?;
        let [x, y] = layout.anchor;
        let [w, h] = layout.screen;
        Some(
            self.settings
                .cast
                .filter(|d| d.layout == layout)
                .unwrap_or(Draft {
                    layout,
                    spot: [x / w, y / h],
                    sent: None,
                }),
        )
    }

    pub(super) fn edit_cast(&mut self, edit: Edit) {
        if self.page != Page::Settings || self.settings.tab != Tab::Top {
            return;
        }
        let Some(mut draft) = self.cast_draft() else {
            return;
        };
        if draft.layout.editing || draft.waiting() {
            return;
        }
        draft.sent = None;
        match edit {
            Edit::Place(point) => draft.spot = draft.layout.clamp(point),
            Edit::Move(x, y) => {
                let [w, h] = draft.layout.screen;
                draft.spot = draft.layout.clamp([
                    draft.spot[0] + x as f64 * 8. / w,
                    draft.spot[1] + y as f64 * 8. / h,
                ]);
            }
            Edit::Cancel => {
                self.settings.cast = None;
                return;
            }
            Edit::Save | Edit::Reset => {
                let Some(controls) = self.controls.as_mut() else {
                    return;
                };
                match controls.save_cast_position(matches!(edit, Edit::Save).then_some(draft.spot))
                {
                    Ok(()) => {
                        draft.sent = Some(Instant::now());
                        self.settings.feedback.clear();
                    }
                    Err(error) => self.settings.feedback = tr(error).into(),
                }
            }
        }
        self.settings.cast = Some(draft);
    }

    pub(super) fn combat_layout(&self) -> Column<'_, Message> {
        let layout = self.settings.bottom.layout();
        let mut content = column![
            section("Combat layout"),
            cards::line(
                "Controller in fights",
                column![choices(
                    [
                        ("Grow", Combat::Grow),
                        ("Same size", Combat::SameSize),
                        ("Top screen", Combat::Top)
                    ]
                    .map(|(name, value)| (
                        name,
                        layout.combat == value,
                        bottom::Event::Layout(LayoutChange::Combat(value))
                    ))
                )]
            )
        ]
        .spacing(8);
        if layout.combat != Combat::Top {
            return content;
        }
        let app = self.settings.bottom.preferences().app_wings;
        content = content.push(cards::line(
            "Top bar drawn by",
            column![choices([("App", true), ("Game add-on", false)].map(
                |(name, value)| (
                    name,
                    app == value,
                    bottom::Event::Setting(bottom::Setting::AppWings(value))
                )
            ))],
        ));
        content = content.push(cards::line(
            "Cast bar in fights",
            column![choices(
                [("Bottom screen", false), ("Top screen", true)].map(|(name, value)| (
                    name,
                    layout.cast_top == value,
                    bottom::Event::Layout(LayoutChange::CastTop(value))
                ))
            )],
        ));
        if !layout.cast_top {
            return content;
        }
        let Some(draft) = self.cast_draft() else {
            return content.push(note(tr("Waiting for WoW to report the top cast bar.")));
        };
        let art = &self.button_art;
        let blocked = draft.layout.editing || draft.waiting();
        let button = |name, edit: Edit| control(art, name, edit.into());
        let status = if draft.layout.editing {
            "Close the in-game layout editor first."
        } else if draft.waiting() {
            "Waiting for WoW to confirm the position…"
        } else if draft.sent.is_some() {
            "WoW did not confirm the position. Try again."
        } else if self.controls.is_none() {
            "Preview only. Start WoW with Armada to save this position."
        } else {
            "Tap the preview or use the arrows. WoW sets the size. Auto restores the default position."
        };
        let mut controls = column![note(tr(status))].spacing(6);
        if !blocked {
            controls = controls.push(
                row![
                    button("Left", Edit::Move(-1, 0)),
                    button("Right", Edit::Move(1, 0)),
                    button("Up", Edit::Move(0, -1)),
                    button("Down", Edit::Move(0, 1)),
                ]
                .spacing(5),
            );
            let mut actions = row![button("Cancel", Edit::Cancel)].spacing(5);
            if self.controls.is_some() {
                actions = actions
                    .push(button("Auto", Edit::Reset))
                    .push(button("Save", Edit::Save));
            }
            controls = controls.push(actions);
        }
        content.push(section("Top cast bar")).push(
            row![canvas(draft).width(Fill).height(176), controls.width(Fill),]
                .spacing(12)
                .align_y(iced::Alignment::Center),
        )
    }
}

impl Draft {
    fn waiting(self) -> bool {
        self.sent
            .is_some_and(|at| at.elapsed() < Duration::from_secs(5))
    }

    fn screen(self, bounds: Rectangle) -> Rectangle {
        let [w, h] = self.layout.screen.map(|value| value as f32);
        let scale = (bounds.width / w).min(bounds.height / h);
        Rectangle {
            x: (bounds.width - w * scale) * 0.5,
            y: (bounds.height - h * scale) * 0.5,
            width: w * scale,
            height: h * scale,
        }
    }
}

impl canvas::Program<Message> for Draft {
    type State = ();

    fn update(
        &self,
        _: &mut (),
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<Message>) {
        use canvas::event::Status::{Captured, Ignored};
        let p = match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                cursor.position()
            }
            canvas::Event::Touch(touch::Event::FingerPressed { position, .. }) => Some(position),
            _ => None,
        };
        let Some(p) = p else { return (Ignored, None) };
        let screen = self.screen(bounds);
        let point = Point::new(p.x - bounds.x, p.y - bounds.y);
        if !screen.contains(point) {
            return (Ignored, None);
        }
        let x = (point.x - screen.x) / screen.width;
        let y = (point.y - screen.y) / screen.height;
        (Captured, Some(Edit::Place([x.into(), y.into()]).into()))
    }

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = paint::frame(renderer, bounds);
        let c = skin::colors(theme);
        let screen = self.screen(bounds);
        frame.fill_rectangle(screen.position(), screen.size(), c.ink);
        let [w, h] = self.layout.screen;
        let r = self.layout.rect;
        let scale = screen.width / w as f32;
        let origin = Point::new(
            screen.x + (self.spot[0] * w + r.x - self.layout.anchor[0]) as f32 * scale,
            screen.y + (self.spot[1] * h + r.y - self.layout.anchor[1]) as f32 * scale,
        );
        let size = iced::Size::new(r.w as f32 * scale, r.h as f32 * scale);
        let path = canvas::Path::rectangle(origin, size);
        let mut stroke = canvas::Stroke::default()
            .with_color(c.accent)
            .with_width(2.);
        if !self.layout.visible {
            stroke.line_dash.segments = &[5., 3.];
        }
        frame.stroke(&path, stroke);
        paint::label(
            &mut frame,
            tr("Cast bar"),
            Point::new(
                origin.x + size.width / 2.,
                if origin.y > screen.y + 18. {
                    origin.y - 12.
                } else {
                    origin.y + size.height + 12.
                },
            ),
            14.,
            c.text,
            iced::Font::DEFAULT,
        );
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Box4;

    #[test]
    fn top_cast_keeps_the_whole_bar_on_screen_with_an_off_centre_anchor() {
        let layout = CastLayout {
            screen: [1000., 500.],
            rect: Box4 {
                x: 100.,
                y: 100.,
                w: 200.,
                h: 40.,
            },
            anchor: [150., 130.],
            visible: false,
            saves: 0,
            editing: false,
        };
        assert_eq!(layout.clamp([0., 0.]), [0.05, 0.06]);
        assert_eq!(layout.clamp([1., 1.]), [0.85, 0.98]);
    }
}

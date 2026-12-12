use super::*;
use crate::rooms::item_tip::{self, ROOM, WINDOW};
use crate::world::interact::Tip;
use iced::advanced::widget::{Id, Operation, operation};
use iced::widget::{column, scrollable};
use iced::{Rectangle, Vector};

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Clipped {
    pane: &'static str,
    item: Id,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) clipped: Option<Clipped>,
    steps: Option<(u64, i64)>,
    updated: Option<Instant>,
}

impl State {
    fn delta(&mut self, tip: Option<&Tip>, axis: f32, now: Instant) -> f32 {
        let previous = self.updated.replace(now);
        let steps = tip.and_then(|t| Some((item_tip::identity(&t.data), t.steps?)));
        let old = std::mem::replace(&mut self.steps, steps);
        if let Some((key, step)) = steps {
            return match old {
                Some((last, before))
                    if key == last && self.clipped.as_ref().is_some_and(|c| c.pane == WINDOW) =>
                {
                    step.saturating_sub(before).clamp(-10, 10) as f32 * 48.
                }
                _ => 0.,
            };
        }
        let elapsed = previous.map_or(0., |then| now.duration_since(then).as_secs_f32());
        let strength = (axis.abs().min(1.) - 0.25).max(0.) / 0.75;
        axis.signum() * strength * 1200. * elapsed.min(0.05)
    }

    pub(super) fn scroll(&self, y: f32) -> Task<Message> {
        if let Some(target) = &self.clipped
            && y != 0.
        {
            scrollable::scroll_by(
                scrollable::Id::new(target.pane),
                scrollable::AbsoluteOffset { x: 0., y },
            )
        } else {
            Task::none()
        }
    }
}

// Measure the actual wrapped lines, including after a resize or replacement.
// Scroll notifications alone never report the transition back to a fitting item.
struct Measure {
    id: &'static str,
    before: Option<Clipped>,
    parent: Option<Id>,
    clipped: Option<Clipped>,
}

impl Operation<Message> for Measure {
    fn container(
        &mut self,
        id: Option<&Id>,
        _: Rectangle,
        children: &mut dyn FnMut(&mut dyn Operation<Message>),
    ) {
        let parent = std::mem::replace(&mut self.parent, id.cloned());
        children(self);
        self.parent = parent;
    }

    fn scrollable(
        &mut self,
        state: &mut dyn operation::Scrollable,
        id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        _: Vector,
    ) {
        if id == Some(&Id::new(self.id))
            && bounds.height > 0.
            && content.height > bounds.height
            && let Some(item) = self.parent.clone()
        {
            let target = Clipped {
                pane: self.id,
                item,
            };
            if self.before.as_ref() != Some(&target) {
                state.scroll_to(scrollable::AbsoluteOffset { x: 0., y: 0. });
            }
            self.clipped = Some(target);
        }
    }

    fn finish(&self) -> operation::Outcome<Message> {
        if self.clipped == self.before {
            operation::Outcome::None
        } else {
            operation::Outcome::Some(Message::TipClipped(self.clipped.clone()))
        }
    }
}

impl Companion {
    pub(super) fn window_tip(&self) -> Option<&Tip> {
        let docs = &self.log.world.docs;
        if self.power != Power::Idle
            || !self.log.world.in_world
            || self.page == Page::Room(NPC)
            || self.wheel.is_some()
            || self.context.is_some()
            || docs.dialog().is_some()
            || docs.space().is_some_and(|s| s.quest_log || s.rare)
        {
            return None;
        }
        docs.interact.as_ref()?.tip.as_ref()
    }

    pub(super) fn tip_view(&self) -> Option<Element<'_, Message>> {
        let tip = self.window_tip().filter(|_| !self.covered())?;
        let height = (self.viewport.height - 115.).max(60.);
        let title = if tip.trade { "Trade" } else { "Item" };
        let body = item_tip::card(&tip.data, WINDOW, height, false)?.map(Message::Room);
        let panel = container(column![skin::heading(title, 20), body].spacing(10))
            .width((self.viewport.width * 0.44).min(440.))
            .padding(16)
            .style(skin::panel);
        Some(
            container(opaque(panel))
                .padding(12)
                .align_right(Fill)
                .into(),
        )
    }

    pub(super) fn refresh_tip(&mut self) -> Task<Message> {
        if self.combat_overlay.blocks_page() {
            if let Some(controls) = &mut self.controls {
                controls.tip_stick(false);
            }
            return Task::none();
        }
        let window = self.window_tip().is_some();
        let room = !self.covered()
            && self.power == Power::Idle
            && self.log.world.in_world
            && self.wheel.is_none()
            && matches!(self.page, Page::Room(_));
        let id = if window { WINDOW } else { ROOM };
        if (!room && !window) || self.tips.clipped.as_ref().is_some_and(|c| c.pane != id) {
            self.tips.clipped = None;
        }
        let lease =
            self.tips.clipped.is_some() && self.window_tip().is_none_or(|t| t.steps.is_none());
        let mut axis = 0.;
        if let Some(controls) = &mut self.controls {
            controls.tip_stick(lease);
            if lease {
                axis = controls.tip_axis(Instant::now());
            }
        }
        let tip = self
            .log
            .world
            .docs
            .interact
            .as_ref()
            .and_then(|i| i.tip.as_ref())
            .filter(|_| window);
        let delta = self.tips.delta(tip, axis, Instant::now());
        if !room && !window {
            return Task::none();
        }
        Task::batch([
            self.tips.scroll(delta),
            iced::advanced::widget::operate(Measure {
                id,
                before: self.tips.clipped.clone(),
                parent: None,
                clipped: None,
            }),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn measuring_a_new_clipped_item_resets_only_that_item_and_releases_on_fit() {
        use scrollable::{AbsoluteOffset, RelativeOffset};
        struct Offset(f32);
        impl operation::Scrollable for Offset {
            fn snap_to(&mut self, _: RelativeOffset) {
                unreachable!()
            }
            fn scroll_to(&mut self, at: AbsoluteOffset) {
                self.0 = at.y;
            }
            fn scroll_by(&mut self, _: AbsoluteOffset, _: Rectangle, _: Rectangle) {
                unreachable!()
            }
        }
        let mut before = None;
        for (item, height, expected) in [
            ("first", 420., 0.),
            ("first", 420., 80.),
            ("second", 420., 0.),
            ("second", 200., 80.),
        ] {
            let mut op = Measure {
                id: WINDOW,
                before,
                parent: None,
                clipped: None,
            };
            let mut offset = Offset(80.);
            let bounds = Rectangle {
                height: 200.,
                ..Rectangle::default()
            };
            op.container(Some(&Id::new(item)), bounds, &mut |op| {
                op.scrollable(
                    &mut offset,
                    Some(&Id::new(WINDOW)),
                    bounds,
                    Rectangle { height, ..bounds },
                    Vector::ZERO,
                );
            });
            assert_eq!(offset.0, expected);
            assert_eq!(op.clipped.is_some(), height > bounds.height);
            before = op.clipped;
        }
    }

    #[test]
    fn trade_steps_start_at_the_visible_item_and_never_cross_replacements() {
        let mut state = State::default();
        let mut tip = Tip {
            trade: true,
            data: json!({"key":"tslot t 1","lines":[{"t":"First item"}]}),
            steps: Some(11),
        };
        let now = Instant::now();
        assert_eq!(state.delta(Some(&tip), 1., now), 0.);
        tip.steps = Some(12);
        assert_eq!(state.delta(Some(&tip), 1., now), 0.);
        state.clipped = Some(Clipped {
            pane: WINDOW,
            item: Id::new("first"),
        });
        tip.steps = Some(14);
        assert_eq!(state.delta(Some(&tip), 1., now), 96.);
        tip.data["lines"][0]["t"] = json!("Replacement");
        tip.steps = Some(15);
        assert_eq!(state.delta(Some(&tip), 1., now), 0.);
        tip.steps = Some(14);
        assert_eq!(state.delta(Some(&tip), 1., now), -48.);
        assert_eq!(state.delta(None, 0.25, now + Duration::from_secs(1)), 0.);
        assert_eq!(state.delta(None, -1., now + Duration::from_secs(2)), -60.);
    }
}

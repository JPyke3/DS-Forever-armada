use super::motion::Motion;
use crate::companion::focus;
use iced::advanced::{Layout, Renderer as _, Shell, renderer};
use iced::{Border, Color, Point, Renderer, Shadow, Vector, window};
use std::time::Instant;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Cell {
    pub(super) index: usize,
    pub(super) first: usize,
    pub(super) columns: usize,
}

impl Cell {
    fn position(self) -> Point {
        let local = self.index - self.first;
        Point::new((local % self.columns) as f32, (local / self.columns) as f32)
    }
}

pub(super) struct Flight {
    cell: Cell,
    start: Point,
    focus: Motion,
    page: Motion,
    direction: f32,
}

impl Flight {
    pub(super) fn new(cell: Cell) -> Self {
        Self {
            cell,
            start: cell.position(),
            focus: Motion::new(155, 1.),
            page: Motion::new(235, 1.),
            direction: 1.,
        }
    }

    fn position(&self) -> Point {
        self.start + (self.cell.position() - self.start) * self.focus.eased()
    }

    pub(super) fn select(&mut self, next: Cell) {
        if self.cell == next {
            return;
        }
        if self.cell.first != next.first || self.cell.columns != next.columns {
            self.direction = if self.cell.first > next.first {
                -1.
            } else {
                1.
            };
            self.page.replay(true);
            self.start = next.position();
            self.focus.replay(false);
        } else {
            self.start = self.position();
            self.focus.replay(true);
        }
        self.cell = next;
    }

    pub(super) fn tick<M>(&mut self, now: Instant, shell: &mut Shell<'_, M>) {
        if self.page.moving() {
            self.page.tick(now);
            shell.invalidate_layout();
        }
        self.focus.tick(now);
        if self.page.moving() || self.focus.moving() {
            shell.request_redraw(window::RedrawRequest::NextFrame);
        }
    }

    pub(super) fn offset(&self, width: f32) -> Vector {
        Vector::new(self.direction * width * 0.12 * (1. - self.page.eased()), 0.)
    }

    pub(super) fn draw(&self, layout: Layout<'_>, renderer: &mut Renderer) {
        if self.page.moving() {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: layout.bounds(),
                    ..Default::default()
                },
                Color::BLACK.scale_alpha((1. - self.page.eased()) * 0.63),
            );
        }
        if !self.focus.moving() {
            return;
        }
        let Some(row) = layout.children().next() else {
            return;
        };
        let Some(first) = row.children().next() else {
            return;
        };
        let origin = first.position();
        let x = row
            .children()
            .nth(1)
            .map_or(0., |n| n.position().x - origin.x);
        let y = layout
            .children()
            .nth(1)
            .map_or(0., |n| n.position().y - origin.y);
        let p = self.position();
        let bounds = first.bounds() + Vector::new(x * p.x, y * p.y);
        let glow = focus::CYAN.scale_alpha((1. - self.focus.eased().powi(5)).sqrt());
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: Border::default()
                    .width(2.)
                    .color(glow)
                    .rounded(if self.cell.columns == 5 { 8. } else { 2. }),
                shadow: Shadow {
                    color: glow.scale_alpha(0.48),
                    offset: Vector::ZERO,
                    blur_radius: 9.,
                },
            },
            glow.scale_alpha(0.13),
        );
    }
}

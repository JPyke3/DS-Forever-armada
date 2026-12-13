use super::*;
use crate::companion::paint::{at, frame, label, outline, polygon};
use crate::input_controls::spellbook::SaveTarget;
use iced::widget::image::Handle;
use iced::{Font, Size, Vector, mouse, touch};

// Wing centres and widths in the study's 1240-wide coordinate system.
// The same interpolated geometry draws the slots and handles touches.
type Layout = [[f32; 3]; 4];
const LAYOUTS: [Layout; 4] = [
    [
        [620., 268., 800.],
        [330., 514., 570.],
        [910., 514., 570.],
        [620., 720., 551.],
    ],
    [
        [620., 227., 580.],
        [393., 466., 730.],
        [980., 466., 443.],
        [620., 713., 580.],
    ],
    [
        [620., 227., 580.],
        [260., 466., 443.],
        [847., 466., 730.],
        [620., 713., 580.],
    ],
    [
        [620., 220., 550.],
        [330., 417., 570.],
        [910., 417., 570.],
        [620., 663., 800.],
    ],
];

pub(super) struct Preview {
    pub(super) active: u8,
    layout: Layout,
    transition: Option<(Instant, Layout)>,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            active: 1,
            layout: LAYOUTS[0],
            transition: None,
        }
    }
}

impl Preview {
    pub(super) fn select(&mut self, set: u8) {
        if self.active != set {
            self.active = set;
            self.transition = Some((Instant::now(), self.layout));
        }
    }

    pub(super) fn moving(&self) -> bool {
        self.transition.is_some()
    }

    pub(super) fn frame(&mut self, now: Instant) {
        let Some((start, from)) = self.transition else {
            return;
        };
        let t = (now.saturating_duration_since(start).as_secs_f32() / 0.1).min(1.);
        let target = LAYOUTS[usize::from(self.active - 1)];
        let eased = t * t * (3. - 2. * t);
        self.layout = std::array::from_fn(|i| {
            std::array::from_fn(|j| from[i][j] + (target[i][j] - from[i][j]) * eased)
        });
        if t >= 1. {
            self.transition = None;
        }
    }
}

pub(super) fn accent(set: u8) -> Color {
    color(match set {
        2 => "#8bd9ff",
        3 => "#ffad6d",
        4 => "#c5a3f2",
        _ => "#f5d279",
    })
}

struct Slot {
    icon: Option<Handle>,
    name: String,
    marker: &'static str,
    locked: bool,
    hold: bool,
}

pub(super) struct Diagram {
    input: Input,
    layout: Layout,
    pub(super) active: u8,
    display: Display,
    slots: [Vec<Slot>; 4],
    backdrop: Option<canvas::Cache>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Input {
    Captured {
        spell: Spell,
        revision: u64,
    },
    Local {
        stamp: Stamp,
        combat: bool,
        form: u8,
        side: Side,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Layer(u8),
    Slot { set: u8, pos: u8 },
}

pub(super) struct Press {
    finger: Option<touch::Finger>,
    hit: Hit,
    input: Input,
    start: Instant,
}

impl Diagram {
    pub(super) fn new(
        preview: &Preview,
        input: Input,
        w: &Value,
        pinned: Option<u8>,
        display: Display,
        art: &Art,
    ) -> Self {
        let slots = std::array::from_fn(|i| {
            list(&w["sets"][i], 10)
                .map(|slot| {
                    let alternate = matches!(
                        input,
                        Input::Local {
                            side: Side::Alternate,
                            ..
                        }
                    );
                    let assignment = &slot[if alternate { "alt" } else { "press" }];
                    Slot {
                        icon: art.icon(icon_id(&assignment["i"])),
                        name: assignment_name(assignment),
                        marker: if slot["alt"]["dt"] == 1 {
                            "2×"
                        } else if slot["alt"].is_object() {
                            "H"
                        } else {
                            ""
                        },
                        locked: !slot.is_object()
                            || if alternate {
                                slot["canHold"] != true
                            } else {
                                slot["locked"] == true
                            },
                        hold: slot["canHold"] == true,
                    }
                })
                .collect()
        });
        Self {
            input,
            layout: pinned.map_or(preview.layout, |i| LAYOUTS[usize::from(i - 1)]),
            active: pinned.unwrap_or(preview.active),
            display,
            slots,
            backdrop: (pinned.is_some()
                || (matches!(input, Input::Captured { .. }) && !w["review"].is_null()))
            .then(canvas::Cache::new),
        }
    }

    fn wings(&self, size: Size) -> [Wing; 4] {
        let scale = (size.width / 1200.).min(size.height / 712.);
        std::array::from_fn(|i| {
            let [x, y, width] = self.layout[i];
            Wing {
                center: Point::new(
                    size.width * 0.5 + (x - 620.) * scale,
                    size.height * 0.5 + (y - 470.) * scale,
                ),
                unit: width * scale / 800.,
                set: i as u8 + 1,
            }
        })
    }

    fn hit(&self, point: Point, size: Size) -> Option<Hit> {
        if self.backdrop.is_some() {
            return None;
        }
        for wing in self.wings(size) {
            let set = wing.set;
            if (point.x - wing.center.x).abs() > 400. * wing.unit
                || (point.y - wing.center.y).abs() > 138. * wing.unit
            {
                continue;
            }
            if set != self.active {
                return Some(Hit::Layer(set));
            }
            for (pos, slot) in self.slots[usize::from(set - 1)].iter().enumerate() {
                if (!slot.locked || slot.hold)
                    && wing.button(self.display.position_of(pos)).contains(point)
                {
                    return Some(Hit::Slot {
                        set,
                        pos: pos as u8 + 1,
                    });
                }
            }
        }
        None
    }

    fn release(&self, press: Press) -> Option<Msg> {
        Some(match (self.input, press.hit) {
            (Input::Captured { .. }, Hit::Layer(set)) => Msg::Book(Event::Preview(set)),
            (Input::Local { stamp, .. }, Hit::Layer(set)) => {
                Msg::Book(Event::Edit(stamp, Edit::Preview(set)))
            }
            (input, Hit::Slot { set, pos }) => {
                let slot = &self.slots[usize::from(set - 1)][usize::from(pos - 1)];
                let side = if slot.hold && press.start.elapsed() >= self.display.hold {
                    Side::Alternate
                } else if let Input::Local {
                    side: Side::Alternate,
                    ..
                } = input
                    && slot.hold
                {
                    Side::Alternate
                } else if !slot.locked {
                    Side::Press
                } else {
                    return None;
                };
                match input {
                    Input::Captured { spell, revision } => Msg::Spell(SpellAction::Binding {
                        spell,
                        revision,
                        op: BindingOp::Pick { set, pos, side },
                    }),
                    Input::Local {
                        stamp,
                        combat,
                        form,
                        ..
                    } => Msg::Book(Event::Edit(
                        stamp,
                        Edit::Pick(SaveTarget::Controller {
                            combat,
                            form,
                            set,
                            pos,
                            side,
                        }),
                    )),
                }
            }
        })
    }
}

#[derive(Clone, Copy)]
struct Wing {
    center: Point,
    unit: f32,
    set: u8,
}

impl Wing {
    fn at(self, x: f32, y: f32) -> Point {
        self.center + Vector::new(x * self.unit, y * self.unit)
    }

    fn button(self, i: usize) -> Rectangle {
        if i >= 8 {
            let p = self.at(-50., 48. + 25. * (i - 8) as f32);
            return Rectangle::new(p, Size::new(100. * self.unit, 25. * self.unit));
        }
        let x = if i < 4 { -211. } else { 211. };
        let (dx, dy) = [(-104., 0.), (0., -54.), (104., 0.), (0., 54.)][i % 4];
        at(self.at(x + dx, dy), 97. * self.unit)
    }

    fn draw(self, f: &mut canvas::Frame, diagram: &Diagram, hover: Option<Hit>) {
        let active = self.set == diagram.active;
        let u = self.unit;
        let accent = accent(self.set);
        let edge = if active {
            focus::CYAN
        } else if hover == Some(Hit::Layer(self.set)) {
            accent
        } else {
            color("#806b50")
        };
        let path = polygon(
            [
                (-395., -76.),
                (-270., -76.),
                (-244., -105.),
                (-92., -105.),
                (-63., -133.),
                (63., -133.),
                (92., -105.),
                (244., -105.),
                (270., -76.),
                (395., -76.),
                (395., 76.),
                (282., 76.),
                (255., 105.),
                (103., 105.),
                (74., 133.),
                (-74., 133.),
                (-103., 105.),
                (-255., 105.),
                (-282., 76.),
                (-395., 76.),
            ]
            .map(|(x, y)| self.at(x, y)),
        );
        f.fill(&path, accent.scale_alpha(if active { 0.18 } else { 0.085 }));
        outline(f, &path, edge, if active { 3. } else { 1. });
        for x in [-382., 382.] {
            for y in [-60., 60.] {
                let dot = polygon(
                    [(-6., 0.), (0., -6.), (6., 0.), (0., 6.)].map(|(a, b)| self.at(x + a, y + b)),
                );
                f.fill(&dot, edge);
            }
        }
        let slots = &diagram.slots[usize::from(self.set - 1)];
        let title = layer(self.set, diagram.display);
        if active {
            label(
                f,
                tr("Active"),
                self.at(0., -84.),
                (19. * u).max(10.),
                edge,
                Font::DEFAULT,
            );
        }
        if self.set == 1 {
            let (one, two) = title.split_once(' ').unwrap_or((&title, ""));
            label(f, one, self.at(0., -33.), 31. * u, accent, SERIF);
            label(f, two, self.at(0., 2.), 27. * u, accent, SERIF);
        } else {
            label(
                f,
                &title,
                self.at(0., -15.),
                if self.set == 4 { 25. * u } else { 48. * u },
                accent,
                SERIF,
            );
        }
        let rule = canvas::Path::line(self.at(-50., 39.), self.at(50., 39.));
        outline(f, &rule, accent, 1.);
        for (index, slot) in slots.iter().enumerate() {
            let visual = diagram.display.position_of(index);
            let rect = self.button(visual);
            let center = rect.center();
            let pos = index as u8 + 1;
            let pointed = hover == Some(Hit::Slot { set: self.set, pos });
            if index >= 8 {
                let name = if slot.name.is_empty() {
                    "+".into()
                } else {
                    short(&slot.name, 6)
                };
                label(
                    f,
                    &format!("{}  {name}", if pos == 9 { "L3" } else { "R3" }),
                    center,
                    18. * u,
                    if pointed { accent } else { INK },
                    Font::DEFAULT,
                );
                continue;
            }
            let shape =
                canvas::Path::rounded_rectangle(rect.position(), rect.size(), (10. * u).into());
            f.fill(&shape, color("#0e0d10"));
            if let Some(icon) = &slot.icon {
                f.draw_image(at(center, 88. * u), icon);
            } else if !slot.name.is_empty() {
                let (one, two) = slot.name.split_once(' ').unwrap_or((&slot.name, ""));
                for (line, dy) in [(one, if two.is_empty() { 8. } else { -3. }), (two, 21.)] {
                    let name = short(line, 9);
                    label(
                        f,
                        &name,
                        center + Vector::new(0., dy * u),
                        u * (165. / name.chars().count().max(1) as f32).clamp(16., 23.),
                        if slot.locked { MUTED } else { INK },
                        Font::DEFAULT,
                    );
                }
            } else {
                label(
                    f,
                    if slot.locked { "–" } else { "+" },
                    center + Vector::new(0., 6. * u),
                    47. * u,
                    accent,
                    Font::DEFAULT,
                );
            }
            outline(
                f,
                &shape,
                if pointed {
                    Color::WHITE
                } else if slot.locked {
                    color("#756b60")
                } else {
                    edge
                },
                if pointed { 2.5 } else { 1.2 },
            );
            let badge = diagram.display.badge_at(visual);
            let symbol = badge.map_or_else(|| ["←", "↑", "→", "↓"][visual], |b| b.symbol);
            let ink = badge.map_or(INK, |b| b.ink);
            for (v, dx, c) in [(symbol, -34., ink), (slot.marker, 34., accent)] {
                if v.is_empty() {
                    continue;
                }
                let p = center + Vector::new(dx * u, -34. * u);
                let circle = canvas::Path::circle(p, 16. * u);
                f.fill(&circle, color("#100f12"));
                outline(f, &circle, c, 0.8);
                f.fill_text(canvas::Text {
                    content: v.into(),
                    position: p,
                    color: c,
                    size: (if v == "2×" { 17. * u } else { 24. * u }).into(),
                    shaping: text::Shaping::Advanced,
                    horizontal_alignment: iced::alignment::Horizontal::Center,
                    vertical_alignment: iced::alignment::Vertical::Center,
                    ..Default::default()
                });
            }
        }
    }
}

fn short(name: &str, n: usize) -> String {
    if name.chars().count() <= n {
        name.into()
    } else {
        format!("{}…", name.chars().take(n - 1).collect::<String>())
    }
}

impl canvas::Program<Msg> for Diagram {
    type State = Option<Press>;

    fn update(
        &self,
        pressed: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<Msg>) {
        use canvas::Event::{Mouse, Touch};
        use canvas::event::Status::{Captured, Ignored};
        use mouse::{Button::Left, Event::*};
        use touch::Event::*;
        let (finger, point, down) = match event {
            Mouse(ButtonPressed(Left)) => (None, cursor.position(), true),
            Mouse(ButtonReleased(Left)) => (None, cursor.position(), false),
            Mouse(CursorLeft) => (None, None, false),
            Touch(FingerPressed { id, position }) => (Some(id), Some(position), true),
            Touch(FingerLifted { id, position }) => (Some(id), Some(position), false),
            Touch(FingerLost { id, .. }) => (Some(id), None, false),
            _ => return (Ignored, None),
        };
        let hit = point.and_then(|p| self.hit(p - Vector::new(bounds.x, bounds.y), bounds.size()));
        if down
            && pressed.is_none()
            && let Some(hit) = hit
        {
            *pressed = Some(Press {
                finger,
                hit,
                input: self.input,
                start: Instant::now(),
            });
            return (Captured, None);
        }
        if !down && pressed.as_ref().is_some_and(|p| p.finger == finger) {
            let msg = pressed
                .take()
                .filter(|p| p.input == self.input && Some(p.hit) == hit)
                .and_then(|p| self.release(p));
            return (Captured, msg);
        }
        (Ignored, None)
    }

    fn mouse_interaction(
        &self,
        _: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor
            .position_in(bounds)
            .and_then(|p| self.hit(p, bounds.size()))
            .is_some()
        {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        _: &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let draw = |f: &mut canvas::Frame| {
            let hover = cursor
                .position_in(bounds)
                .and_then(|p| self.hit(p, bounds.size()));
            for wing in self.wings(bounds.size()) {
                wing.draw(f, self, hover);
            }
        };
        if let Some(backdrop) = &self.backdrop {
            // Keep the frozen diagram in a single damage region under the modal.
            let size = Size::new(bounds.x + bounds.width, bounds.y + bounds.height);
            return vec![backdrop.draw(renderer, size, draw)];
        }
        let mut f = frame(renderer, bounds);
        draw(&mut f);
        vec![f.into_geometry()]
    }
}

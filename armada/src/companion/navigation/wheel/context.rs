use super::*;
use crate::companion::{Companion, focus};
use crate::input_controls::{PadPress, context::UNAVAILABLE};
use crate::platform::PadButton;
use crate::world::{MenuEntry, PlayerMenu};
use iced::widget::{button, canvas, column, container, opaque, row, stack, text};
use iced::{Alignment, Element, Fill};
use std::time::Instant;

const ICONS: [&str; 7] = [
    "chat",
    "groupfinder",
    "bags",
    "character",
    "map",
    "spellbook",
    "social",
];

fn preferred(entry: &MenuEntry) -> Option<usize> {
    let key = entry
        .key
        .as_ref()
        .unwrap_or(&entry.text)
        .to_lowercase()
        .replace(' ', "");
    [
        "whisper", "invite", "trade", "inspect", "follow", "duel", "friend",
    ]
    .iter()
    .position(|word| {
        key.contains(word)
            && (*word != "invite" || !(key.contains("uninvite") || key.contains("invitetoguild")))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slice {
    Entry(usize),
    More,
}

// Indices always refer to the source level, even when labels are repeated.
fn order(menu: &PlayerMenu, entries: &[MenuEntry], root: bool) -> Vec<Option<usize>> {
    let mut rest: Vec<_> = (0..entries.len()).filter(|&i| !entries[i].title).collect();
    let overflow = rest.len() > 8;
    if overflow {
        rest.sort_by_key(|&i| !menu.available(&entries[i]));
    }
    if !root {
        return rest.into_iter().map(Some).collect();
    }
    let mut ring = vec![None; 7];
    // On a single page greyed entries can keep their usual positions. With
    // overflow, reserve positions for every available entry before placing grey.
    for available_only in [true, false] {
        if available_only && !overflow {
            continue;
        }
        let eligible = |i: &usize| !available_only || menu.available(&entries[*i]);
        for (slot, dest) in ring.iter_mut().enumerate() {
            if dest.is_none()
                && let Some(pos) = rest
                    .iter()
                    .position(|i| eligible(i) && preferred(&entries[*i]) == Some(slot))
            {
                *dest = Some(rest.remove(pos));
            }
        }
        for dest in &mut ring {
            if dest.is_none() && rest.first().is_some_and(eligible) {
                *dest = Some(rest.remove(0));
            }
        }
    }
    ring.extend(rest.into_iter().map(Some));
    ring
}

struct Level {
    parent: Option<usize>,
    order: Vec<Option<usize>>,
    offset: usize,
    pointed: Option<usize>,
}

impl Level {
    fn slices(&self) -> [Option<Slice>; 8] {
        let left = &self.order[self.offset..];
        std::array::from_fn(|i| {
            if i == 7 && left.len() > 8 {
                Some(Slice::More)
            } else {
                left.get(i).copied().flatten().map(Slice::Entry)
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::companion) enum Action {
    Aim(usize),
    Pick(usize),
    Press(PadPress),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::companion) struct Touch {
    revision: Instant,
    action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Stay,
    Close,
    Run(usize),
}

pub(in crate::companion) struct Wheel {
    menu: PlayerMenu,
    levels: Vec<Level>,
    question: Option<usize>,
    note: String,
    revision: Instant,
    accept_down: Option<Touch>,
}

impl Wheel {
    pub(in crate::companion) fn new(menu: PlayerMenu) -> Self {
        let order = order(&menu, &menu.entries, true);
        Self {
            menu,
            levels: vec![Level {
                parent: None,
                order,
                offset: 0,
                pointed: None,
            }],
            question: None,
            note: String::new(),
            revision: Instant::now(),
            accept_down: None,
        }
    }

    fn level(&self) -> &Level {
        self.levels.last().unwrap()
    }

    pub(in crate::companion) fn cancel_press(&mut self) {
        self.accept_down = None;
    }

    fn entries(&self) -> (&str, &[MenuEntry]) {
        let mut title = match self.menu.source.as_deref() {
            Some("radial") => tr("Target"),
            Some("party") => tr("Party"),
            _ => tr("Player"),
        };
        let mut entries = self.menu.entries.as_slice();
        for level in &self.levels {
            if let Some(i) = level.parent {
                title = &entries[i].text;
                entries = &entries[i].sub;
            }
        }
        if self.level().offset != 0 {
            title = tr("More");
        }
        (title, entries)
    }

    fn name(&self) -> &str {
        self.menu
            .full_name
            .as_deref()
            .or(self.menu.name.as_deref())
            .or_else(|| {
                self.menu
                    .entries
                    .iter()
                    .find(|e| e.title)
                    .map(|e| e.text.as_str())
            })
            .unwrap_or_else(|| tr("Unknown unit"))
    }

    fn touch(&self, action: Action) -> Touch {
        Touch {
            revision: self.revision,
            action,
        }
    }

    // A press on Yes and a press on the original slice are distinct events.
    fn update(&mut self, action: Action) -> Outcome {
        use Action::*;
        use Outcome::*;
        use PadButton::*;
        use PadPress::Navigate;
        self.note.clear();
        let selected = if let Some(i) = self.question {
            match action {
                Press(Navigate(Accept)) => {
                    self.question = None;
                    i
                }
                Press(Navigate(Back)) => {
                    self.question = None;
                    self.revision = Instant::now();
                    return Stay;
                }
                _ => return Stay,
            }
        } else {
            let level = self.levels.last_mut().unwrap();
            let slices = level.slices();
            let slot = match action {
                Press(PadPress::FaceTop) => return Close,
                Press(Navigate(Back)) => {
                    if level.offset > 0 {
                        level.offset -= 7;
                        level.pointed = Some(7);
                    } else if self.levels.len() > 1 {
                        self.levels.pop();
                    } else {
                        return Close;
                    }
                    self.revision = Instant::now();
                    return Stay;
                }
                Press(Navigate(Left | Right)) => {
                    let right = action == Press(Navigate(Right));
                    let start = level.pointed.unwrap_or(if right { 7 } else { 0 });
                    level.pointed = (1..=8)
                        .map(|n| (start + if right { n } else { 8 - n }) % 8)
                        .find(|&i| slices[i].is_some());
                    return Stay;
                }
                Press(Navigate(Up | Down)) | Aim(_) => {
                    let i = match action {
                        Aim(i) => i,
                        Press(Navigate(Up)) => 0,
                        _ => 4,
                    };
                    level.pointed = slices.get(i).and_then(|s| s.map(|_| i));
                    return Stay;
                }
                Press(Navigate(Accept)) => level.pointed,
                Pick(i) => Some(i),
                _ => return Stay,
            };
            let Some(slot) = slot else { return Stay };
            level.pointed = Some(slot);
            self.revision = Instant::now();
            match slices.get(slot).copied().flatten() {
                None => return Stay,
                Some(Slice::More) => {
                    level.offset += 7;
                    level.pointed = None;
                    return Stay;
                }
                Some(Slice::Entry(i)) => {
                    let entry = &self.entries().1[i];
                    if !self.menu.available(entry) {
                        self.note = entry.why.as_deref().unwrap_or(tr(UNAVAILABLE)).into();
                        return Stay;
                    }
                    if !entry.sub.is_empty() {
                        self.levels.push(Level {
                            parent: Some(i),
                            order: order(&self.menu, &entry.sub, false),
                            offset: 0,
                            pointed: None,
                        });
                        return Stay;
                    }
                    if entry.confirm.is_some() {
                        self.question = Some(i);
                        return Stay;
                    }
                    i
                }
            }
        };
        self.revision = Instant::now();
        Run(selected)
    }
}

impl Companion {
    pub(in crate::companion) fn context_key(
        &mut self,
        key: iced::keyboard::key::Named,
        modifiers: iced::keyboard::Modifiers,
        pressed: bool,
    ) -> iced::Task<Message> {
        use PadButton::*;
        use iced::keyboard::key::Named;
        let Some(wheel) = self.context.as_mut() else {
            return iced::Task::none();
        };
        if matches!(key, Named::Enter | Named::Space) {
            if pressed && modifiers.is_empty() {
                let pick = wheel.touch(Action::Press(PadPress::Navigate(Accept)));
                wheel.accept_down.get_or_insert(pick);
            } else if !pressed && let Some(pick) = wheel.accept_down.take() {
                return self.context_touch(pick);
            }
            return iced::Task::none();
        }
        if !pressed {
            return iced::Task::none();
        }
        let button = match key {
            Named::ArrowLeft => Left,
            Named::ArrowRight => Right,
            Named::ArrowUp => Up,
            Named::ArrowDown => Down,
            Named::Tab if modifiers.shift() => Left,
            Named::Tab => Right,
            Named::Escape | Named::Backspace => Back,
            _ => return iced::Task::none(),
        };
        self.navigate_pad(PadPress::Navigate(button))
    }

    pub(in crate::companion) fn context_action(&mut self, action: Action) -> iced::Task<Message> {
        let Some(wheel) = self.context.as_mut() else {
            return iced::Task::none();
        };
        match wheel.update(action) {
            Outcome::Stay => return iced::Task::none(),
            Outcome::Close => {}
            Outcome::Run(i) => {
                let Some(controls) = &mut self.controls else {
                    wheel.note =
                        tr("Inspect only. Start WoW with Armada to use menu actions.").into();
                    return iced::Task::none();
                };
                let entry = &wheel.entries().1[i];
                if let Err(error) = controls.run_menu(&wheel.menu, entry) {
                    wheel.note = error;
                    return iced::Task::none();
                }
                if entry.app.as_deref() == Some("whisper") {
                    controls.cancel_chat();
                    self.rooms.chat.whisper(wheel.name());
                    return self.show(Page::Room(CHAT));
                }
            }
        }
        self.context = None;
        self.release_controller();
        self.focus_page()
    }

    pub(in crate::companion) fn context_touch(&mut self, pick: Touch) -> iced::Task<Message> {
        if self
            .context
            .as_ref()
            .is_some_and(|wheel| wheel.revision == pick.revision)
        {
            return self.context_action(pick.action);
        }
        iced::Task::none()
    }
}

struct View<'a> {
    wheel: &'a Wheel,
    companion: &'a Companion,
}

impl Wheel {
    pub(in crate::companion) fn view<'a>(
        &'a self,
        companion: &'a Companion,
    ) -> Element<'a, Message> {
        let ring = canvas(View {
            wheel: self,
            companion,
        })
        .width(Fill)
        .height(Fill);
        let Some(i) = self.question else {
            return ring.into();
        };
        let entry = &self.entries().1[i];
        let choice = |face, caption, button_id| {
            let badge = companion.controller.display().command_badge(face);
            focus::confirm_button(
                button(
                    container(
                        row![
                            ButtonGlyph::Face(badge).view(24.),
                            text(tr(caption)).size(19)
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .center_x(Fill),
                )
                .width(132)
                .padding(12)
                .style(|theme, status| skin::button_style(theme, skin::Button::Bronze, status)),
                Message::Context(self.touch(Action::Press(PadPress::Navigate(button_id)))),
            )
        };
        let dialog = container(
            column![
                text(self.name()).size(22).font(SERIF).center(),
                text(entry.confirm.as_deref().unwrap_or(&entry.text))
                    .center()
                    .size(20),
                row![
                    choice(Face::A, "Yes", PadButton::Accept),
                    choice(Face::B, "No", PadButton::Back)
                ]
                .spacing(14),
            ]
            .align_x(Alignment::Center)
            .spacing(18),
        )
        .style(skin::panel)
        .padding(24)
        .max_width(460);
        stack![
            ring,
            opaque(
                container(dialog).center(Fill).style(
                    |_| container::Style::default().background(Color::BLACK.scale_alpha(0.68))
                )
            )
        ]
        .into()
    }
}

fn caption(entry: &MenuEntry) -> String {
    let words = entry.text.as_str();
    if words.chars().count() <= 12 {
        return words.to_owned();
    }
    let split = words
        .char_indices()
        .take(13)
        .filter(|(_, ch)| ch.is_whitespace())
        .last()
        .or_else(|| words.char_indices().nth(12))
        .unwrap()
        .0;
    let (a, b) = words.split_at(split);
    let mut second: String = b.trim().chars().take(12).collect();
    if b.trim().chars().count() > 12 {
        second.pop();
        second.push('…');
    }
    format!("{a}\n{second}")
}

impl View<'_> {
    fn hit(&self, size: Size, point: Point) -> Option<WheelControl> {
        if self.wheel.question.is_some() {
            return None;
        }
        let hit = WheelLayout::new(size).hit(point)?;
        if let WheelControl::Slice(i) = hit {
            self.wheel.level().slices()[i]?;
        }
        Some(hit)
    }
}

impl canvas::Program<Message> for View<'_> {
    type State = Option<(WheelContact, Touch)>;

    fn update(
        &self,
        pressed: &mut Self::State,
        event: canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<Message>) {
        let (status, choice) = contact(pressed, event, bounds, cursor, |p| {
            Some(self.wheel.touch(match self.hit(bounds.size(), p)? {
                WheelControl::Slice(i) => Action::Pick(i),
                _ => Action::Press(PadPress::Navigate(PadButton::Back)),
            }))
        });
        (status, choice.map(Message::Context))
    }

    fn draw(
        &self,
        _: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let wheel = self.wheel;
        let level = wheel.level();
        let (title, entries) = wheel.entries();
        let hovered = cursor
            .position_in(bounds)
            .and_then(|point| self.hit(bounds.size(), point));
        let pointed = level.pointed.or(match hovered {
            Some(WheelControl::Slice(i)) => Some(i),
            _ => None,
        });
        let highlight = Highlight {
            focus: level.pointed.map(WheelControl::Slice),
            hover: hovered,
        };
        let slices = level.slices();
        let art = slices.map(|slice| {
            Some(match slice? {
                Slice::More => RingEntry {
                    key: "more",
                    title: tr("More").into(),
                    art: None,
                    enabled: true,
                },
                Slice::Entry(i) => {
                    let entry = &entries[i];
                    RingEntry {
                        key: if entry.checked == Some(true) {
                            "check"
                        } else {
                            match entry.secure {
                                Some(31) => "remove",
                                Some(32) => "leader",
                                Some(0 | 3 | 12..=16) => "focus",
                                Some(1) => "clear-focus",
                                _ => preferred(entry).map_or("marker", |idx| ICONS[idx]),
                            }
                        },
                        title: caption(entry).into(),
                        art: entry.icon.and_then(|id| {
                            self.companion
                                .rooms
                                .icon(&self.companion.assets, id.try_into().ok()?)
                        }),
                        enabled: wheel.menu.available(entry),
                    }
                }
            })
        });
        let (mut frame, front) = self
            .companion
            .pause
            .draw_ring(renderer, theme, bounds, highlight, art, true);
        let colors = skin::colors(theme);
        let layout = WheelLayout::new(bounds.size());
        let scale = layout.scale;
        let label = |frame: &mut canvas::Frame, s: &str, y: f32, size, color| {
            paint::label(
                frame,
                s,
                Point::new(layout.center.x, y),
                size * scale,
                color,
                SERIF,
            )
        };
        label(&mut frame, wheel.name(), 36.0 * scale, 36.0, colors.accent);
        label(&mut frame, title, 77.0 * scale, 24.0, colors.text);
        let display = self.companion.controller.display();
        let detail = if !wheel.note.is_empty() {
            &wheel.note
        } else if let Some(Slice::Entry(i)) = pointed.and_then(|slot| slices[slot]) {
            &entries[i].text
        } else if slices.iter().all(Option::is_none) {
            tr("No actions available")
        } else if wheel.menu.source.as_deref() == Some("radial") {
            tr("Right stick or D-pad to choose")
        } else {
            tr("Stick or D-pad to choose")
        };
        label(
            &mut frame,
            detail,
            layout.footer + 45.0 * scale,
            28.0,
            colors.text,
        );
        for (face, caption, x) in [(Face::A, "Select", -110.), (Face::B, "Back", 110.)] {
            prompt(
                &mut frame,
                display.command_badge(face),
                tr(caption),
                Point::new(layout.center.x + x * scale, layout.footer + 98. * scale),
                26. * scale,
                colors.accent,
            );
        }
        vec![frame.into_geometry(), front.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn wheel(items: Value) -> Wheel {
        let doc = json!({"type":"pmenu", "src":"radial", "unit":"target", "nm":"Scout", "focus":1, "items":items});
        Wheel::new(PlayerMenu::parse(doc.as_object().unwrap()).unwrap())
    }

    fn labels(wheel: &Wheel) -> [&str; 8] {
        wheel.level().slices().map(|s| match s {
            None => "",
            Some(Slice::More) => "More",
            Some(Slice::Entry(i)) => &wheel.entries().1[i].text,
        })
    }

    const BACK: Action = Action::Press(PadPress::Navigate(PadButton::Back));
    const ACCEPT: Action = Action::Press(PadPress::Navigate(PadButton::Accept));

    #[test]
    fn grey_entries_do_not_displace_live_actions_and_back_restores_the_parent() {
        let mut w = wheel(json!([
            {"t":"Scout","ttl":1},{"t":"Whisper","i":0},{"t":"Invite","en":0,"wy":"Grouped"},
            {"t":"Trade","en":0},{"t":"Inspect","en":0},{"t":"Follow","i":1},{"t":"Duel","i":2},
            {"t":"Set Focus","sc":3},{"t":"Markers","sub":[{"t":"Star","i":3},{"t":"Diamond","i":4}]},
            {"t":"Clear Focus","sc":1},{"t":"Promote","sc":32,"cf":"Promote?"},
            {"t":"Uninvite","sc":31,"cf":"Uninvite?"}
        ]));
        let root = [
            "Whisper",
            "Set Focus",
            "Markers",
            "Clear Focus",
            "Follow",
            "Duel",
            "Promote",
            "More",
        ];
        assert_eq!(labels(&w), root);
        w.update(Action::Press(PadPress::Navigate(PadButton::Left)));
        w.update(ACCEPT);
        assert_eq!(
            labels(&w),
            ["Uninvite", "Invite", "Trade", "Inspect", "", "", "", ""]
        );
        w.update(Action::Pick(1));
        assert_eq!(w.note, "Grouped");
        w.update(Action::Aim(0));
        w.update(ACCEPT);
        assert_eq!(
            w.entries().1[w.question.unwrap()].confirm.as_deref(),
            Some("Uninvite?")
        );
        assert_eq!(w.update(BACK), Outcome::Stay);
        assert_eq!(labels(&w)[0], "Uninvite");
        assert_eq!(w.update(BACK), Outcome::Stay);
        assert_eq!(labels(&w), root);
        w.update(Action::Pick(2));
        assert_eq!(labels(&w)[..2], ["Star", "Diamond"]);
        assert_eq!(w.update(BACK), Outcome::Stay);
        assert_eq!(labels(&w), root);
        assert_eq!(w.update(BACK), Outcome::Close);
    }

    #[test]
    fn confirming_a_question_runs_only_its_original_row() {
        let mut w = wheel(json!([
            {"t":"Scout","ttl":1},{"t":"Promote","sc":32,"cf":"Promote?"},
            {"t":"Uninvite","sc":31,"cf":"Uninvite?"}
        ]));
        assert_eq!(w.update(Action::Pick(1)), Outcome::Stay);
        let yes = w.touch(ACCEPT);
        assert_eq!(w.update(Action::Aim(0)), Outcome::Stay);
        assert_eq!(w.update(BACK), Outcome::Stay);
        assert_eq!(w.update(Action::Pick(0)), Outcome::Stay);
        assert_ne!(w.touch(ACCEPT), yes);
        assert_eq!(w.update(Action::Pick(1)), Outcome::Stay);
        assert_eq!(w.update(ACCEPT), Outcome::Run(1));
        assert_eq!(w.entries().1[1].secure, Some(32));
        assert_eq!(w.update(ACCEPT), Outcome::Stay);
    }

    #[test]
    fn repeated_more_and_duplicate_submenu_titles_keep_original_rows() {
        let items: Vec<_> = (0..22)
            .map(|i| json!({"t":format!("Item {i}"),"i":i,"en":i32::from(i>=10)}))
            .collect();
        let mut w =
            wheel(json!([{"t":"Marks","sub":[{"t":"First","i":1}]},{"t":"Marks","sub":items}]));
        w.update(Action::Pick(1));
        assert_eq!(labels(&w)[0], "Item 10");
        w.update(Action::Pick(7));
        assert_eq!(
            labels(&w),
            [
                "Item 17", "Item 18", "Item 19", "Item 20", "Item 21", "Item 0", "Item 1", "More"
            ]
        );
        w.update(Action::Pick(7));
        assert_eq!(labels(&w)[7], "Item 9");
        w.update(BACK);
        assert_eq!(labels(&w)[0], "Item 17");
    }

    #[test]
    fn single_page_retains_preferred_positions_and_uses_the_eighth_slice() {
        let w = wheel(
            json!([{"t":"Set Focus","sc":3},{"t":"Trade","en":0},{"t":"Follow","i":1},{"t":"Whisper","i":2},
            {"t":"Invite","en":0},{"t":"Inspect","en":0},{"t":"Duel","i":3},{"t":"Add Friend","i":4}]),
        );
        assert_eq!(
            labels(&w),
            [
                "Whisper",
                "Invite",
                "Trade",
                "Inspect",
                "Follow",
                "Duel",
                "Add Friend",
                "Set Focus"
            ]
        );
    }
}

use super::{
    Art, GOLD, INK, MUTED, Message, Pane, SERIF, World, action, heading, image_at, note,
    pane_scroll, panel, press, skin, tr,
};
use crate::companion::controller::{Display, Face};
use crate::input_controls::InputControls;
use crate::platform::PadButton;
use crate::world::{Aura, Auras};
use iced::widget::{
    Column, Row, Space, button, column, container, horizontal_space, progress_bar, row, scrollable,
    stack, text,
};
use iced::{Alignment, Border, Color, Fill, Size, Task};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Buff(i64),
    Debuff(i64),
    Enchant(i64),
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Open(Key),
    Select(Key),
    Scrolled(f32),
    Remove(i64),
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Magic,
    Poison,
    Curse,
    Disease,
    OtherDebuffs,
    Yours,
    Others,
    Enchants,
    Consumables,
    Unknown,
}

impl Group {
    fn label(self) -> &'static str {
        tr(match self {
            Self::Magic => "Magic",
            Self::Poison => "Poison",
            Self::Curse => "Curse",
            Self::Disease => "Disease",
            Self::OtherDebuffs => "Other debuffs",
            Self::Yours => "Yours",
            Self::Others => "From others",
            Self::Enchants => "Weapon enchants",
            Self::Consumables => "Food & flasks",
            Self::Unknown => "Other buffs",
        })
    }

    fn color(self) -> Color {
        match self {
            Self::Magic => Color::from_rgb8(97, 182, 255),
            Self::Poison => Color::from_rgb8(140, 211, 82),
            Self::Curse => Color::from_rgb8(209, 130, 253),
            Self::Disease => Color::from_rgb8(220, 153, 92),
            Self::OtherDebuffs => Color::from_rgb8(255, 113, 99),
            Self::Yours => GOLD,
            Self::Others => Color::from_rgb8(125, 217, 220),
            Self::Enchants => Color::from_rgb8(191, 155, 255),
            Self::Consumables => Color::from_rgb8(254, 180, 92),
            Self::Unknown => MUTED,
        }
    }
}

struct Entry<'a> {
    key: Key,
    group: Group,
    kind: &'static str,
    name: &'a str,
    icon: Option<i64>,
    stacks: Option<i64>,
    expires: Option<f64>,
    duration: Option<f64>,
    tip: &'a [String],
}

impl<'a> Entry<'a> {
    fn aura(a: &'a Aura, debuff: bool) -> Self {
        use Group::*;
        let (group, kind) = if debuff {
            match a.dispel.as_deref() {
                Some("Magic") => (Magic, "Magic debuff"),
                Some("Poison") => (Poison, "Poison debuff"),
                Some("Curse") => (Curse, "Curse debuff"),
                Some("Disease") => (Disease, "Disease debuff"),
                _ => (OtherDebuffs, "Debuff"),
            }
        } else {
            match (a.kind.as_deref(), a.mine) {
                (Some("flask"), _) => (Consumables, "Flask"),
                (Some("food"), _) => (Consumables, "Food"),
                (_, Some(true)) => (Yours, "Your buff"),
                (_, Some(false)) => (Others, "A buff from someone else"),
                _ => (Unknown, "Buff"),
            }
        };
        Self {
            key: if debuff {
                Key::Debuff(a.id)
            } else {
                Key::Buff(a.id)
            },
            group,
            kind: tr(kind),
            name: a.name.as_deref().unwrap_or("?"),
            icon: a.icon,
            stacks: a.stacks,
            expires: a.expires,
            duration: a.duration,
            tip: &a.tip,
        }
    }

    fn time(&self, now: Option<f64>) -> String {
        let Some((exp, now)) = self.expires.zip(now) else {
            return if self.name != "?" && self.duration == Some(0.) {
                tr("No limit").into()
            } else {
                String::new()
            };
        };
        let s = (exp - now).max(0.) as u64;
        match s {
            3600.. if s % 3600 < 60 => format!("{} h", s / 3600),
            3600.. => format!("{} h {} m", s / 3600, (s % 3600) / 60),
            600.. => format!("{} m", (s + 30) / 60),
            60.. => format!("{}:{:02}", s / 60, s % 60),
            _ => format!("{s} s"),
        }
    }

    fn icon(&self, art: &Art, size: u16, locked: bool) -> Pane<'static> {
        let edge = if locked { MUTED } else { self.group.color() };
        let inner = size - 4;
        let face: Pane<'static> = match art.icon(self.icon.and_then(|i| u32::try_from(i).ok())) {
            Some(image) => image_at(image, inner)
                .opacity(if locked { 0.45_f32 } else { 1.0_f32 })
                .into(),
            None => container(
                text(self.name.chars().take(2).collect::<String>())
                    .font(SERIF)
                    .color(edge)
                    .size(inner / 2),
            )
            .center(inner)
            .into(),
        };
        let mut tile = stack![face].width(inner).height(inner);
        if let Some(n) = self.stacks {
            tile = tile.push(
                container(
                    container(
                        text(n.to_string())
                            .size((inner / 3).max(11))
                            .color(Color::WHITE),
                    )
                    .padding([0, 2])
                    .style(|_| container::Style::default().background(skin::INK)),
                )
                .align_right(Fill)
                .align_bottom(Fill),
            );
        }
        container(tile)
            .padding(2)
            .style(move |_| {
                container::Style::default()
                    .background(skin::INK)
                    .border(Border {
                        color: edge,
                        width: 1.5,
                        radius: 3.into(),
                    })
            })
            .into()
    }
}

fn entries(auras: &Auras) -> Vec<Entry<'_>> {
    let mut all: Vec<_> = auras
        .debuffs
        .iter()
        .map(|a| Entry::aura(a, true))
        .chain(auras.buffs.iter().map(|a| Entry::aura(a, false)))
        .chain(auras.enchants.iter().enumerate().map(|(i, e)| Entry {
            key: Key::Enchant(e.slot.unwrap_or(-(i as i64) - 1)),
            group: Group::Enchants,
            kind: tr("Weapon enchant"),
            name: tr(match e.slot {
                Some(16) => "Main hand",
                Some(17) => "Off hand",
                Some(18) => "Ranged",
                _ => "Weapon enchant",
            }),
            icon: e.icon,
            stacks: e.charges,
            expires: e.expires,
            duration: None,
            tip: &[],
        }))
        .collect();
    all.sort_by_key(|entry| entry.group);
    all
}

pub(super) fn widget(world: &World, art: &Art, limit: usize) -> Option<Pane<'static>> {
    let (auras, _) = world.visible_auras()?;
    let all = entries(auras);
    let split = all.partition_point(|entry| matches!(entry.key, Key::Debuff(_)));
    let (debuffs, buffs) = all.split_at(split);
    if all.is_empty() {
        return None;
    }
    let mut strip = row![].spacing(3).align_y(Alignment::Center);
    let positive = limit
        .saturating_sub(debuffs.len().min(limit / 2))
        .min(buffs.len());
    for (label, group, count) in [
        ("Buffs", buffs, positive),
        ("Debuffs", debuffs, limit - positive),
    ] {
        let Some(first) = group.first() else { continue };
        let caption = if group.len() > count {
            format!("{} +{}", tr(label), group.len() - count)
        } else {
            tr(label).to_owned()
        };
        strip = strip.push(press(
            action(text(caption).font(SERIF).size(15), false).padding([6, 7]),
            Message::Aura(Event::Open(first.key)),
        ));
        for entry in group.iter().take(count) {
            strip = strip.push(press(
                button(entry.icon(art, 32, auras.locked))
                    .padding(1)
                    .style(button::text),
                Message::Aura(Event::Open(entry.key)),
            ));
        }
    }
    Some(container(strip).padding(3).style(skin::panel).into())
}

struct Cell {
    row: usize,
    x: f32,
}

struct Grid {
    cells: Vec<Cell>,
    size: u16,
    row_height: f32,
    visible: f32,
}

impl Grid {
    fn new(all: &[Entry<'_>], viewport: Size) -> Self {
        let width = (viewport.width - 80.).max(150.);
        let available = (viewport.height * 0.40).max(102.);
        for size in [60, 48, 40] {
            let pitch = Self::pitch(size);
            let row_height = f32::from(size) + 52.;
            let mut cells = Vec::with_capacity(all.len());
            let (mut row, mut x) = (0, 0.);
            for group in all.chunk_by(|a, b| a.group == b.group) {
                let label = Self::label_width(group[0].group);
                if x > 0. && x + label.max(pitch) > width {
                    row += 1;
                    x = 0.;
                }
                let label_row = row;
                let end = x + label;
                for _ in group {
                    if x + pitch > width {
                        row += 1;
                        x = 0.;
                    }
                    cells.push(Cell { row, x });
                    x += pitch;
                }
                if row == label_row {
                    x = x.max(end);
                }
                x += 14.;
            }
            let height = (row + 1) as f32 * row_height;
            if height <= available || size == 40 {
                return Self {
                    cells,
                    size,
                    row_height,
                    visible: height.min(available),
                };
            }
        }
        unreachable!()
    }

    fn pitch(size: u16) -> f32 {
        (f32::from(size) + 12.).max(60.)
    }

    fn label_width(group: Group) -> f32 {
        8. * group.label().chars().count() as f32 + 6.
    }

    fn step(&self, index: usize, button: PadButton) -> Option<usize> {
        let here = &self.cells[index];
        let next = match button {
            PadButton::Left => return index.checked_sub(1),
            PadButton::Right => return (index + 1 < self.cells.len()).then_some(index + 1),
            PadButton::Up => here.row.checked_sub(1)?,
            PadButton::Down => here.row + 1,
            _ => return None,
        };
        self.cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.row == next)
            .min_by(|(_, a), (_, b)| (a.x - here.x).abs().total_cmp(&(b.x - here.x).abs()))
            .map(|(index, _)| index)
    }
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) from_map: bool,
    pub(crate) selected: Option<Key>,
    details: bool,
    offset: f32,
}

const GRID: &str = "aura-grid";
const TIP: &str = "aura-tip";

impl State {
    pub(crate) fn select(&mut self, key: Key) -> Task<Message> {
        self.selected = Some(key);
        self.details = false;
        self.offset = 0.;
        scrollable::snap_to(scrollable::Id::new(TIP), scrollable::RelativeOffset::START)
    }

    pub(crate) fn scrolled(&mut self, offset: f32) {
        self.offset = offset;
    }

    pub(crate) fn details(&mut self) {
        self.details = self.selected.is_some();
    }

    pub(crate) fn back(&mut self) -> bool {
        std::mem::take(&mut self.details)
    }

    pub(crate) fn sync(
        &mut self,
        world: &World,
        viewport: Size,
        target: Option<Key>,
    ) -> Task<Message> {
        let Some((auras, _)) = world.visible_auras() else {
            self.selected = None;
            self.details = false;
            return Task::none();
        };
        let all = entries(auras);
        if all.is_empty() {
            self.selected = None;
            self.details = false;
            return Task::none();
        }
        let index = all
            .iter()
            .position(|entry| Some(entry.key) == target.or(self.selected));
        if target.is_none() && index.is_some() {
            return Task::none();
        }
        self.focus(&all, &Grid::new(&all, viewport), index.unwrap_or_default())
    }

    fn focus(&mut self, all: &[Entry<'_>], grid: &Grid, i: usize) -> Task<Message> {
        let y = (grid.cells[i].row as f32 * grid.row_height
            - (grid.visible - grid.row_height) / 2.)
            .max(0.);
        Task::batch([
            self.select(all[i].key),
            scrollable::scroll_to(
                scrollable::Id::new(GRID),
                scrollable::AbsoluteOffset { x: 0., y },
            ),
        ])
    }

    pub(crate) fn navigate(
        &mut self,
        world: &World,
        viewport: Size,
        button: PadButton,
    ) -> Task<Message> {
        if self.details {
            match button {
                PadButton::Up if self.offset <= 0. => self.details = false,
                PadButton::Up | PadButton::Down => {
                    let y = if button == PadButton::Down { 65. } else { -65. };
                    return scrollable::scroll_by(
                        scrollable::Id::new(TIP),
                        scrollable::AbsoluteOffset { x: 0., y },
                    );
                }
                _ => {}
            }
            return Task::none();
        }
        let Some((auras, _)) = world.visible_auras() else {
            return Task::none();
        };
        let all = entries(auras);
        let Some(i) = all
            .iter()
            .position(|entry| Some(entry.key) == self.selected)
        else {
            return self.sync(world, viewport, None);
        };
        let grid = Grid::new(&all, viewport);
        if let Some(next) = grid.step(i, button) {
            return self.focus(&all, &grid, next);
        }
        if button == PadButton::Down {
            self.details = true;
        }
        Task::none()
    }
}

pub(crate) const MAP_COLUMN: Size = Size::new(472., 792.);

impl State {
    pub(crate) fn step_map(&mut self, world: &World, button: PadButton) -> Option<Task<Message>> {
        let all = entries(world.visible_auras()?.0);
        let i = all
            .iter()
            .position(|entry| Some(entry.key) == self.selected)?;
        let grid = Grid::new(&all, MAP_COLUMN);
        let next = grid.step(i, button)?;
        Some(self.focus(&all, &grid, next))
    }
}

impl super::RoomState {
    pub(crate) fn map_auras<'a>(
        &self,
        world: &'a World,
        root: &std::path::Path,
        controls: Option<&InputControls>,
        display: Display,
        focused: bool,
        open: bool,
    ) -> Pane<'a> {
        let Some((auras, now)) = world.visible_auras() else {
            return note(tr("Waiting for fresh aura data from WoW.")).into();
        };
        let all = entries(auras);
        let Some(selected) = all
            .iter()
            .find(|e| Some(e.key) == self.auras.selected)
            .or(all.first())
        else {
            return note(tr("No active buffs or debuffs.")).into();
        };
        let art = self.art(root);
        if open {
            return details(selected, &art, auras, now, controls, true, display);
        }
        grid_view(
            &all,
            MAP_COLUMN,
            &art,
            auras.locked,
            now,
            selected.key,
            !focused,
        )
    }
}

pub(super) fn view<'a>(
    world: &'a World,
    art: &Art,
    state: &State,
    viewport: Size,
    controls: Option<&InputControls>,
    display: Display,
) -> Pane<'a> {
    let live = world.visible_auras();
    let header = row![heading(tr("Buffs and debuffs")), horizontal_space()]
        .push_maybe(
            live.filter(|(a, _)| a.locked)
                .map(|_| note(tr("Before the fight"))),
        )
        .push(action(text(tr("Close")), false).on_press(Message::Aura(Event::Close)))
        .align_y(Alignment::Center)
        .spacing(12);
    let page = column![header].height(Fill).spacing(8);
    let Some((auras, now)) = live else {
        return page
            .push(panel(note(tr("Waiting for fresh aura data from WoW."))))
            .into();
    };
    let all = entries(auras);
    let Some(selected) = all
        .iter()
        .find(|a| Some(a.key) == state.selected)
        .or(all.first())
    else {
        return page
            .push(panel(note(tr("No active buffs or debuffs."))))
            .into();
    };
    let icons = grid_view(
        &all,
        viewport,
        art,
        auras.locked,
        now,
        selected.key,
        state.details,
    );
    let details = details(selected, art, auras, now, controls, state.details, display);
    page.push(panel(icons).padding([6, 10]))
        .push(details)
        .into()
}

fn grid_view(
    all: &[Entry<'_>],
    viewport: Size,
    art: &Art,
    locked: bool,
    now: Option<f64>,
    selected: Key,
    details: bool,
) -> Pane<'static> {
    let grid = Grid::new(all, viewport);
    let pitch = Grid::pitch(grid.size);
    let mut rows = Column::new();
    let mut i = 0;
    for cells in grid.cells.chunk_by(|a, b| a.row == b.row) {
        let mut line = Row::new().height(grid.row_height).spacing(14);
        for group in all[i..i + cells.len()].chunk_by(|a, b| a.group == b.group) {
            let category = group[0].group;
            let mut tiles = Row::new();
            for entry in group {
                let active = entry.key == selected && !details;
                let tile = column![
                    entry.icon(art, grid.size, locked),
                    text(entry.time(now))
                        .size(12)
                        .wrapping(text::Wrapping::None)
                        .color(if locked { MUTED } else { INK })
                ]
                .align_x(Alignment::Center)
                .spacing(2)
                .width(Fill);
                tiles = tiles.push(
                    button(tile)
                        .padding(4)
                        .width(pitch)
                        .style(move |_, status| {
                            let hover =
                                matches!(status, button::Status::Hovered | button::Status::Pressed);
                            button::Style {
                                background: (active || hover)
                                    .then(|| Color::from_rgba(0.9, 0.65, 0.08, 0.17).into()),
                                border: Border {
                                    color: GOLD,
                                    width: if active { 3. } else { 0. },
                                    radius: 5.into(),
                                },
                                ..Default::default()
                            }
                        })
                        .on_press(Message::Aura(Event::Select(entry.key))),
                );
            }
            let mut width = group.len() as f32 * pitch;
            let label: Pane<'_> = if i == 0 || all[i - 1].group != category {
                width = width.max(Grid::label_width(category));
                text(category.label())
                    .color(if locked { MUTED } else { category.color() })
                    .size(14)
                    .wrapping(text::Wrapping::None)
                    .into()
            } else {
                Space::with_height(18).into()
            };
            line = line.push(column![container(label).height(20), tiles].width(width));
            i += group.len();
        }
        rows = rows.push(line);
    }
    pane_scroll(rows)
        .id(scrollable::Id::new(GRID))
        .height(grid.visible)
        .into()
}

fn details<'a>(
    selected: &Entry<'a>,
    art: &Art,
    auras: &Auras,
    now: Option<f64>,
    controls: Option<&InputControls>,
    focused: bool,
    display: Display,
) -> Pane<'a> {
    let tint = if auras.locked {
        MUTED
    } else {
        selected.group.color()
    };
    let mut title = column![
        row![
            heading(selected.name).size(23).color(tint).width(Fill),
            text(selected.time(now)).size(18).color(INK)
        ]
        .spacing(12),
        text(match selected.stacks {
            Some(n) => format!("{}  ×{n}", selected.kind),
            None => selected.kind.to_owned(),
        })
        .color(tint)
        .size(16),
    ]
    .spacing(4)
    .width(Fill);
    if let (Some(exp), Some(now), Some(dur)) = (selected.expires, now, selected.duration)
        && dur > 0.
    {
        title = title.push(
            progress_bar(0.0..=1., ((exp - now) / dur).clamp(0., 1.) as f32)
                .height(6)
                .style(move |_| progress_bar::Style {
                    background: skin::INK.into(),
                    bar: tint.into(),
                    border: Border::default(),
                }),
        );
    }
    let description = if !selected.tip.is_empty() {
        selected.tip.join("\n")
    } else if auras.locked {
        tr("Hidden by the game").to_owned()
    } else {
        match selected.key {
            Key::Debuff(_) => tr("Debuffs cannot be removed").to_owned(),
            Key::Enchant(_) => tr("A weapon enchant cannot be removed here").to_owned(),
            _ => String::new(),
        }
    };
    let body = pane_scroll(text(description).size(17).shaping(text::Shaping::Advanced))
        .id(scrollable::Id::new(TIP))
        .on_scroll(|v| Message::Aura(Event::Scrolled(v.absolute_offset().y)));
    let status = controls.map(InputControls::aura_status).unwrap_or_default();
    let mut footer = row![].spacing(12).align_y(Alignment::Center);
    if !status.is_empty() {
        footer = footer.push(note(tr(status)));
    } else if controls.is_none() {
        footer = footer.push(note(tr(
            "Inspect only. Start WoW with Armada to remove your buffs.",
        )));
    }
    if let Key::Buff(id) = selected.key
        && controls.is_some_and(|c| c.can_remove_buff(auras, id))
    {
        let badge = display.command_badge(Face::A);
        let remove = row![text(badge.symbol).color(badge.ink), text(tr("Remove"))].spacing(8);
        footer = footer
            .push(horizontal_space())
            .push(action(remove, false).on_press(Message::Aura(Event::Remove(id))));
    }
    let details = column![
        row![selected.icon(art, 66, auras.locked), title]
            .spacing(12)
            .align_y(Alignment::Center),
        body,
        footer
    ]
    .spacing(10);
    panel(details)
        .padding(14)
        .height(Fill)
        .style(move |theme| {
            let mut style = skin::panel(theme);
            if focused {
                style.border.color = GOLD;
                style.border.width = 3.;
            }
            style
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::WorldLog;
    use std::io::Write;

    #[test]
    fn aura_cursor_follows_the_drawn_rows_and_returns_from_details() {
        let mut log = tempfile::NamedTempFile::new().unwrap();
        write!(
            log,
            "{}",
            include_str!("../../../.agents/skills/verify-armada/fixtures/auras.log")
        )
        .unwrap();
        let mut reader = WorldLog::new(log.path().into());
        assert!(reader.poll());
        let viewport = Size::new(760., 662.);
        let mut sheet = State::default();
        let _ = sheet.sync(&reader.world, viewport, None);
        assert_eq!(sheet.selected, Some(Key::Debuff(32)));
        for (direction, expected) in [
            (PadButton::Right, Key::Debuff(31)),
            (PadButton::Right, Key::Buff(42)),
            (PadButton::Right, Key::Buff(41)),
            (PadButton::Right, Key::Enchant(16)),
            (PadButton::Right, Key::Buff(43)),
            (PadButton::Right, Key::Buff(44)),
            (PadButton::Down, Key::Buff(45)),
            (PadButton::Up, Key::Debuff(32)),
            (PadButton::Down, Key::Buff(45)),
            (PadButton::Down, Key::Buff(45)),
        ] {
            let _ = sheet.navigate(&reader.world, viewport, direction);
            assert_eq!(sheet.selected, Some(expected));
        }
        assert!(sheet.back());
        assert!(!sheet.back());
        let _ = sheet.navigate(&reader.world, viewport, PadButton::Left);
        assert_eq!(sheet.selected, Some(Key::Buff(44)));
    }

    #[test]
    fn aura_refresh_keeps_the_selection_and_current_clock_until_combat() {
        let mut log = tempfile::NamedTempFile::new().unwrap();
        let mut reader = WorldLog::new(log.path().into());
        let viewport = Size::new(760., 662.);
        let mut sheet = State::default();
        for (i, report) in [
            r#""now":10,"b":[{"id":17,"n":"Spirit","exp":110}]"#,
            r#""now":15,"b":[{"id":18,"n":"Other"},{"id":17,"n":"Spirit","exp":110}]"#,
            r#""now":80,"lock":true,"b":[{"id":17}]"#,
        ]
        .iter()
        .enumerate()
        {
            writeln!(
                log,
                r#"[N][Lua] WCB1|{}|1/1|{{"type":"auras",{report}}}"#,
                i + 1
            )
            .unwrap();
            assert!(reader.poll());
            let _ = sheet.sync(&reader.world, viewport, None);
            assert_eq!(sheet.selected, Some(Key::Buff(17)));
        }
        let (shown, now) = reader.world.visible_auras().unwrap();
        assert!(shown.locked);
        assert_eq!(shown.buffs[1].name.as_deref(), Some("Spirit"));
        assert!(now.unwrap() >= 80.);

        writeln!(log, r#"[N][Lua] WCB1|4|1/1|{{"type":"auras","hide":true}}"#).unwrap();
        assert!(reader.poll());
        assert!(reader.world.visible_auras().is_none());
    }
}

use super::{Art, PAD_POSITIONS, button_name, cast_belt, cast_slot_name, pad_badge};
use crate::companion::controller::{Display, Face, skills};
use crate::companion::focus;
use crate::input_controls::{
    InputControls,
    spellbook::{BarLayer, BarSlot, BarTarget, Edit, Side, Situation, SpellAction},
};
use crate::localization::{tr, tr_format};
use crate::rooms::{
    Message, Pane, action, assignment_name, heading, icon_id, image_at, note, or, pane_scroll,
    panel, press, rows, tabs, word,
};
use crate::world::{PadChooser, PadTabs, SkillLook, World};
use iced::widget::{Space, canvas, column, container, row, text};
use iced::{Alignment, Fill, Length};
use serde_json::Value;

const WINDOWS: [u64; 10] = [150, 200, 250, 300, 350, 400, 500, 600, 800, 1000];

#[derive(Debug, PartialEq)]
enum Focus<'a> {
    Buttons,
    Skill(Side),
    Gear(Side),
    Sheet(Side),
    Moving(i64, i64),
    Choosing(&'a PadChooser),
    Confirm(&'a crate::world::PadBox),
}

impl<'a> Focus<'a> {
    fn read(c: &'a PadTabs) -> Self {
        if let Some(b) = &c.boxed {
            return Self::Confirm(b);
        }
        if let Some(ch) = &c.chooser {
            return Self::Choosing(ch);
        }
        if let Some((set, pos)) = c.carry {
            return Self::Moving(set, pos);
        }
        let side = if c.side == Some(2) {
            Side::Alternate
        } else {
            Side::Press
        };
        match c.focus.as_deref() {
            Some("skills" | "pright") => Self::Skill(side),
            Some("modes") => Self::Gear(side),
            Some("sheet") => Self::Sheet(side),
            _ => Self::Buttons,
        }
    }
}

pub(super) struct Editor<'a> {
    world: &'a World,
    cursor: &'a PadTabs,
    art: &'a Art,
    display: Display,
    capture: Option<u64>,
    tab: Situation,
    set: u8,
    pos: u8,
    bar: Option<BarSlot>,
    focus: Focus<'a>,
}

impl<'a> Editor<'a> {
    pub(super) fn new(
        world: &'a World,
        art: &'a Art,
        display: Display,
        controls: Option<&InputControls>,
    ) -> Option<Self> {
        let c = world.docs.pad_tabs.as_ref().filter(|c| c.on)?;
        let tab = match c.view.as_deref()? {
            "normal" | "castbar" => Situation::Normal,
            "combat" | "cbfight" => Situation::Combat,
            "party" | "pbar" => Situation::Party,
            "radial" => Situation::Radial,
            _ => return None,
        };
        let capture = controls.and_then(InputControls::controller_capture);
        if controls.is_some() && (capture.is_none() || c.revision.is_none()) {
            return None;
        }
        Some(Self {
            world,
            cursor: c,
            art,
            display,
            capture,
            tab,
            set: c.shown.filter(|v| (1..=4).contains(v)).unwrap_or(1) as u8,
            pos: c.position.filter(|v| (1..=10).contains(v)).unwrap_or(1) as u8,
            bar: match c.view.as_deref() {
                Some("castbar" | "cbfight" | "pbar") => {
                    Some(BarSlot::new(u8::try_from(c.position?).ok()?)?)
                }
                _ => None,
            },
            focus: Focus::read(c),
        })
    }

    pub(super) fn radial(&self) -> bool {
        self.tab == Situation::Radial
    }

    fn control(
        &self,
        content: impl Into<Pane<'static>>,
        focused: bool,
        edit: Option<Edit>,
    ) -> Pane<'static> {
        self.option(content, false, focused, edit)
    }

    fn option(
        &self,
        content: impl Into<Pane<'static>>,
        selected: bool,
        focused: bool,
        edit: Option<Edit>,
    ) -> Pane<'static> {
        let button = focus::highlight(action(content, selected), focused).padding([6, 8]);
        let edit = edit.filter(|e| {
            !matches!(e, Edit::Tab(_))
                || !matches!(
                    self.focus,
                    Focus::Choosing(_) | Focus::Confirm(_) | Focus::Moving(..)
                )
        });
        if let (Some(capture), Some(revision), Some(edit)) =
            (self.capture, self.cursor.revision, edit)
        {
            press(
                button,
                Message::Spell(SpellAction::EditButton {
                    capture,
                    revision,
                    edit,
                }),
            )
        } else {
            button.into()
        }
    }

    fn choice(&self, caption: &str, focused: bool, edit: Edit) -> Pane<'static> {
        self.control(text(tr(caption).to_string()).size(15), focused, Some(edit))
    }

    fn tab(&self, caption: &str, active: bool, focused: bool, edit: Edit) -> Pane<'static> {
        self.option(
            text(tr(caption).to_string()).size(15),
            active,
            focused,
            Some(edit),
        )
    }

    pub(super) fn tabs(&self) -> Pane<'static> {
        use Situation::*;
        tabs(
            [
                (Normal, "Out of combat"),
                (Combat, "In combat"),
                (Party, "Party mode"),
                (Radial, "Spell radial"),
            ]
            .into_iter()
            .filter(|(tab, _)| *tab != Party || self.cursor.party_enabled || self.tab == Party)
            .map(|(tab, name)| {
                let active = self.tab == tab;
                self.tab(
                    name,
                    active,
                    active
                        && self.focus == Focus::Buttons
                        && self.cursor.focus.as_deref() == Some("tabs"),
                    Edit::Tab(tab),
                )
            }),
        )
    }

    fn slot(&self, pos: u8) -> &'a Value {
        skills::assignment(&self.world.fields["padmap"], self.set, pos)
    }

    fn assignment(&self, pos: u8, side: Side) -> &'a Value {
        let fields = &self.world.fields;
        if self.tab == Situation::Party {
            let cfg = &fields["partycfg"];
            return match (self.set, pos) {
                (1, 6) => &cfg["yc"],
                (1, 7) => &cfg["b"],
                (1..=3, 5 | 6 | 8) => {
                    let key = ["", "zl", "zr"][self.set as usize - 1];
                    &cfg["slots"][format!("{key}{}", ["x", "y", "b", "a"][pos as usize - 5])]
                }
                _ => &Value::Null,
            };
        }
        let slot = self.slot(pos);
        let fight = self.tab == Situation::Combat;
        if side == Side::Alternate {
            return &slot[if fight { "hc" } else { "h" }];
        }
        if fight
            && let Some(form) = self.cursor.form
            && !(self.set == 1 && pos == 7)
        {
            return rows(&fields["padmap"]["ff"], 512)
                .find(|f| {
                    f["f"] == form
                        && f["p"] == pos
                        && f["b"].as_u64().unwrap_or(1) == u64::from(self.set)
                })
                .unwrap_or(&Value::Null);
        }
        match (fight, slot["kind"].as_str()) {
            (true, Some("fixed")) if slot["cf"].is_object() => &slot["cf"],
            (true, Some("combat")) => &slot["c"],
            (false, Some("combat")) => &slot["o"],
            (_, Some("none")) => &Value::Null,
            _ => slot,
        }
    }

    fn name(&self, pos: u8) -> &'static str {
        if pos > 8 {
            return if pos == 9 { "L3" } else { "R3" };
        }
        tr(button_name(pos as usize - 1, self.display))
    }

    fn toolbar(&self, pos: u8) -> bool {
        self.tab == Situation::Normal
            && self.set == 1
            && pos <= 4
            && self.world.fields["padmap"]["dpad"]["want"] == true
    }

    fn locked(&self, pos: u8) -> bool {
        self.toolbar(pos)
            || (self.tab == Situation::Party
                && (pos <= 4 || self.set == 4 || (pos == 7 && self.set != 1)))
    }

    fn side_label(&self, side: Side) -> &'static str {
        tr(match side {
            Side::Press => "Press",
            Side::Alternate if double(self.assignment(self.pos, side)) => "Double tap",
            Side::Alternate => "Hold",
        })
    }

    fn grid(&self) -> Pane<'static> {
        let set_count = if self.tab == Situation::Party { 3 } else { 4 };
        let mut grid = column![tabs(
            self.display
                .glyphs
                .layers()
                .iter()
                .take(set_count)
                .enumerate()
                .map(|(i, name)| {
                    let set = i as u8 + 1;
                    let on_set = matches!(self.cursor.focus.as_deref(), Some("sets" | "psets"));
                    self.tab(
                        name,
                        set == self.set,
                        on_set && self.cursor.row == Some(i as i64 + 1),
                        Edit::Layer(set),
                    )
                })
        )]
        .spacing(7);
        let toolbar = &self.world.fields["padmap"]["dpad"];
        for y in 0..3 {
            let mut band = row![].spacing(3).width(Fill);
            for x in 0..6 {
                let Some(i) = PAD_POSITIONS.iter().position(|p| *p == (x, y)) else {
                    band = band.push(Space::new(Fill, 1));
                    continue;
                };
                let pos = self.display.at_position(i) as u8 + 1;
                let assigned = self.assignment(pos, Side::Press);
                let tool = self.toolbar(pos);
                let locked = self.locked(pos);
                let name = if tool {
                    word(&toolbar["d"][pos.to_string()])
                } else {
                    assignment_name(assigned)
                };
                let mut face = column![pad_badge((x, y), self.display, self.art, 22)]
                    .align_x(Alignment::Center);
                if let Some(icon) = self.art.icon(icon_id(&assigned["i"])).filter(|_| !tool) {
                    face = face.push(image_at(icon, 30));
                } else {
                    let label = if name.is_empty() {
                        if locked {
                            "–".to_string()
                        } else {
                            "+".to_string()
                        }
                    } else {
                        if name.chars().count() <= 7 {
                            name
                        } else {
                            format!("{}…", name.chars().take(6).collect::<String>())
                        }
                    };
                    face = face.push(text(label).size(12).center());
                }
                let active = self.bar.is_none() && pos == self.pos;
                let on_grid = matches!(self.cursor.focus.as_deref(), Some("buttons" | "pdiam"))
                    || matches!(self.focus, Focus::Moving(..));
                let button = self.option(
                    container(face)
                        .width(Fill)
                        .height(58)
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center),
                    active,
                    active && on_grid,
                    (!locked && !(self.bar.is_some() && matches!(self.focus, Focus::Moving(..))))
                        .then_some(Edit::Select(pos)),
                );
                band = band.push(container(button).width(Fill));
            }
            grid = grid.push(band);
        }
        let hint = match self.cursor.focus.as_deref() {
            Some("switches") => match (self.tab, self.cursor.row) {
                (Situation::Normal, _) => "D-pad toolbar",
                (Situation::Combat, Some(1)) => "Combat controls",
                (Situation::Combat, Some(2)) => "Start attack on cast",
                _ => "Tap-to-cast bar",
            },
            Some("sets" | "psets") => "Select a layer",
            Some("forms") => "Select a form",
            Some("ptouch") => "Touch",
            _ => "Select a button",
        };
        grid.push(note(tr(hint))).into()
    }

    fn details(&self) -> Pane<'static> {
        let slot = self.slot(self.pos);
        let party = self.tab == Situation::Party;
        let combat = self.tab == Situation::Combat;
        let b = self.pos == 7;
        let alt = self.assignment(self.pos, Side::Alternate);
        let selected = matches!(self.focus, Focus::Skill(_));
        let moving = matches!(self.focus, Focus::Moving(..));
        let mut detail = column![heading(self.name(self.pos)).size(21)].spacing(8);
        if self.locked(self.pos) && !moving {
            if self.toolbar(self.pos) {
                detail = detail.push(note(tr("D-pad toolbar")));
            }
            return detail.push(note(tr("Locked"))).into();
        }
        for side in [Side::Press, Side::Alternate] {
            let second = side == Side::Alternate;
            if second && (party || b || !(self.cursor.can_hold || alt.is_object())) {
                continue;
            }
            let skill = self.assignment(self.pos, side);
            let mut line = row![].align_y(Alignment::Center).spacing(8);
            if let Some(icon) = self.art.icon(icon_id(&skill["i"])) {
                line = line.push(image_at(icon, 36));
            }
            let name = or(assignment_name(skill), || tr("Unassigned").into());
            line = line.push(column![note(self.side_label(side)), text(name).size(17)].width(Fill));
            let gear = !moving
                && !party
                && self.pos <= 8
                && (alt.is_object() || combat && !second && (!b || self.set == 1));
            let can_bind = second || party || combat || slot["kind"] != "fixed";
            let bind = if moving {
                None
            } else if selected {
                can_bind.then_some(Edit::Bind(side))
            } else {
                Some(Edit::Select(self.pos))
            };
            let mut entry = row![
                container(self.control(line, self.focus == Focus::Skill(side), bind)).width(Fill)
            ]
            .spacing(4);
            if gear {
                entry = entry.push(self.choice(
                    "Settings",
                    self.focus == Focus::Gear(side),
                    Edit::Settings(side),
                ));
            }
            detail = detail.push(entry);
        }
        if b && self.set == 1 && (combat || party) {
            detail = detail.push(
                self.control(
                    text(self.display.command_label(
                        Face::B,
                        if party {
                            "Hold {button} to leave Party mode."
                        } else {
                            "Hold {button} to return Home."
                        },
                    ))
                    .size(15),
                    self.focus == Focus::Skill(Side::Alternate),
                    None,
                ),
            );
        }
        if let Focus::Moving(set, pos) = self.focus {
            detail = detail
                .push(note(tr_format(
                    "Moving {button} · {layer}",
                    &[
                        ("button", &self.name(pos.clamp(1, 8) as u8)),
                        (
                            "layer",
                            &tr(&self.display.glyphs.layers()[set.clamp(1, 4) as usize - 1]),
                        ),
                    ],
                )))
                .push(note(tr("Select a destination to move or swap.")))
                .push(self.choice("Cancel", false, Edit::Back));
        } else if let Focus::Skill(side) = self.focus {
            let mut controls = row![].spacing(5);
            if !(b && side == Side::Alternate)
                && (party || combat || side == Side::Alternate || slot["kind"] != "fixed")
            {
                controls = controls.push(self.choice(
                    &self.display.command_label(Face::A, "{button} · Bind"),
                    false,
                    Edit::Bind(side),
                ));
            }
            if !party
                && !matches!(
                    slot["kind"].as_str(),
                    None | Some("none" | "fixed" | "bind")
                )
                && (!combat || slot["kind"] == "combat")
            {
                controls = controls.push(self.choice(
                    &self.display.command_label(Face::Y, "{button} · Move"),
                    false,
                    Edit::Move,
                ));
            }
            detail = detail.push(controls.push(self.choice("Back", false, Edit::Back)));
        } else if matches!(self.focus, Focus::Gear(_)) {
            detail = detail.push(self.choice("Back", false, Edit::Back));
        }
        detail.into()
    }

    fn layer(&self) -> BarLayer {
        match self.tab {
            Situation::Normal => BarLayer::Base,
            Situation::Combat => BarLayer::Combat,
            Situation::Party => BarLayer::Party,
            Situation::Radial => unreachable!("radials have no cast bar"),
        }
    }

    fn bar_edit(&self, slot: BarSlot) -> Option<Edit> {
        let bar = &self.world.fields["castbar"];
        if !self.layer().available(bar)
            || bar["fight"] == true
            || bar["any"] != 1
            || self.layer().entry(bar, slot).is_some_and(|e| e["q"] == 1)
            || (self.bar.is_none() && matches!(self.focus, Focus::Moving(..)))
        {
            return None;
        }
        Some(Edit::Bar(BarTarget {
            slot,
            revision: bar["armadaRev"].as_u64()?,
        }))
    }

    fn target_name(&self) -> String {
        if let Some(slot) = self.bar {
            tr_format("Tap-to-cast bar · {slot}", &[("slot", &slot.number())])
        } else {
            self.name(self.pos).into()
        }
    }

    fn bar_details(&self, slot: BarSlot) -> Pane<'static> {
        let fields = &self.world.fields;
        let entry = self.layer().entry(&fields["castbar"], slot);
        let mut detail = column![heading(self.target_name()).size(20)].spacing(8);
        if let Some(e) = entry {
            detail = detail.push(text(cast_slot_name(e, &fields["spellbook"])).size(18));
        }
        if let Focus::Moving(_, from) = self.focus {
            detail = detail
                .push(note(tr_format("Moving slot {slot}", &[("slot", &from)])))
                .push(note(tr("Select a destination to move or swap.")));
        } else if let Some(edit) = self.bar_edit(slot) {
            let mut actions = row![self.choice(
                &self.display.command_label(Face::A, "{button} · Bind"),
                false,
                edit
            )]
            .spacing(6);
            if entry.is_some() {
                actions = actions.push(self.choice(
                    &self.display.command_label(Face::X, "{button} · Move"),
                    false,
                    Edit::Move,
                ));
            }
            detail = detail.push(actions);
        } else {
            detail = detail.push(note(tr("Locked")));
        }
        detail.push(self.choice("Back", false, Edit::Back)).into()
    }

    fn choice_name(&self, item: &crate::world::PadChoice) -> String {
        if let Some(n) = &item.name {
            return n.clone();
        }
        if let Some(id) = item.id {
            let book = &self.world.fields["spellbook"];
            for list in [
                &book["items"],
                &book["pet"]["items"],
                &self.world.fields["partycfg"]["spells"],
            ] {
                if let Some(entry) = rows(list, 1000).find(|e| e["id"] == id || e["a"] == id) {
                    return assignment_name(entry);
                }
            }
            return tr_format("Game ID {id}", &[("id", &id)]);
        }
        let key = item.key.as_deref().unwrap_or_default();
        tr(match (item.kind.as_str(), key) {
            ("clear" | "unhold" | "uncombat" | "uncface", _) => "Clear",
            ("pnone", _) => "Unassigned",
            ("head", "gen") => "General",
            ("head", "prof") => "Professions",
            ("head", "mount") => "Mounts",
            ("head", "cmd") => "Commands",
            ("head", "ds") => "DS Forever",
            ("head", "item") => "Items",
            ("head", "bind") => "Controller",
            _ => key,
        })
        .into()
    }

    fn chooser(&self, ch: &PadChooser) -> Pane<'static> {
        let mut content = column![].spacing(6);
        if self.tab != Situation::Party || self.bar.is_some() {
            // PadTabCtl only allows spells for the out-of-combat side of a combat button.
            let spells_only = self.cursor.view.as_deref() == Some("normal")
                && !ch.hold
                && self.slot(self.pos)["kind"] == "combat";
            content = content.push(tabs(
                [
                    ("spells", "Spells"),
                    ("general", "General"),
                    ("extra", "Extra"),
                    ("macros", "Macros"),
                ]
                .into_iter()
                .take(if spells_only { 2 } else { 4 })
                .enumerate()
                .map(|(i, (key, name))| {
                    let active = ch.list.as_deref() == Some(key);
                    self.tab(name, active, active && ch.tabs, Edit::List(i as u8 + 1))
                }),
            ));
        }
        let mut offset = 0;
        while offset < ch.entries.len() {
            let items = &ch.entries[offset..];
            let count = if items[0].kind == "head" || ch.list.as_deref() == Some("extra") {
                1
            } else {
                items
                    .iter()
                    .take(4)
                    .take_while(|item| item.kind != "head" && item.kind != "clear")
                    .count()
                    .max(1)
            };
            let mut band = row![].spacing(4);
            for item in &items[..count] {
                let active = !ch.tabs && ch.first.saturating_add(offset as i64) == ch.row;
                let name = self.choice_name(item);
                let edit = Edit::Choose(offset as u8 + 1);
                let cell = if item.kind == "head" {
                    self.choice(
                        &format!("{} {name}", if item.folded { "+" } else { "−" }),
                        active,
                        edit,
                    )
                } else if let Some(icon) = item
                    .id
                    .and_then(|id| {
                        rows(&self.world.fields["spellbook"]["items"], 1000)
                            .find(|e| e["id"] == id || e["a"] == id)
                    })
                    .and_then(|e| self.art.icon(icon_id(&e["i"])))
                    .filter(|_| {
                        matches!(
                            item.kind.as_str(),
                            "spell" | "combat" | "otherwise" | "cface"
                        )
                    })
                {
                    self.control(
                        row![image_at(icon, 24), text(name).size(15)]
                            .spacing(4)
                            .align_y(Alignment::Center),
                        active,
                        Some(edit),
                    )
                } else {
                    self.choice(&name, active, edit)
                };
                band = band.push(container(cell).width(Fill));
                offset += 1;
            }
            if count < 4
                && items[0].kind != "head"
                && items[0].kind != "clear"
                && ch.list.as_deref() != Some("extra")
            {
                band = band.push(Space::new(Length::FillPortion(4 - count as u16), 1));
            }
            content = content.push(band);
        }
        let mut buttons = row![self.choice("Back", false, Edit::Back)].spacing(6);
        if ch.first > 1 {
            buttons = buttons.push(self.choice("Previous", false, Edit::Previous));
        }
        if ch.total >= ch.first.saturating_add(12) {
            buttons = buttons.push(self.choice("Next", false, Edit::Next));
        }
        if ch.entries.is_empty() {
            content = content.push(note(tr("No assignments for this layer.")));
        }
        content.push(buttons).into()
    }

    pub(super) fn view(&self, status: &str) -> Pane<'static> {
        let mut page = column![heading(tr("Controller")), self.tabs()]
            .spacing(6)
            .height(Fill);
        if self.capture.is_none() {
            page = page.push(note(tr("Live preview")));
        }
        if !status.is_empty() {
            page = page.push(note(tr(status)));
        }
        if let Some(msg) = match self.cursor.note.as_deref() {
            Some("locked" | "hold-b" | "bind-move" | "dpad-bar") => Some("Locked"),
            Some("move-refused" | "put-refused" | "holdmode-refused" | "alert-refused") => {
                Some("WoW declined the controller change.")
            }
            Some("changed") => Some("The controller selection changed. Select the button again."),
            _ => None,
        } {
            page = page.push(note(tr(msg)));
        }
        let content = match &self.focus {
            Focus::Confirm(b) => {
                let title = match b.kind.as_deref() {
                    Some("clear") => "Clear this assignment?",
                    Some("replace") => "Replace this assignment?",
                    Some("make") => "Create a macro for this command?",
                    Some("full" | "cfull") => "No free macro slots.",
                    _ => "Confirm binding?",
                };
                let target = if let Some(ch) = &self.cursor.chooser {
                    ch.row
                        .checked_sub(ch.first)
                        .and_then(|i| ch.entries.get(i as usize))
                        .map(|item| self.choice_name(item))
                } else {
                    None
                };
                let mut dialog = column![
                    heading(tr(title)),
                    text(format!(
                        "{} · {}",
                        self.target_name(),
                        target.or(b.what.clone()).unwrap_or_default()
                    ))
                ]
                .spacing(9);
                let mut buttons = row![self.choice("Cancel", false, Edit::Back)].spacing(8);
                if !matches!(b.kind.as_deref(), Some("full" | "cfull")) {
                    buttons = buttons.push(self.choice("Confirm", false, Edit::Confirm));
                }
                dialog = dialog.push(buttons);
                panel(dialog).into()
            }
            Focus::Choosing(ch) => column![
                heading(if self.bar.is_some() {
                    format!("{} · {}", tr("Bind"), self.target_name())
                } else {
                    format!(
                        "{} · {} · {}",
                        tr("Bind"),
                        self.name(self.pos),
                        self.side_label(if ch.hold {
                            Side::Alternate
                        } else {
                            Side::Press
                        })
                    )
                })
                .size(20),
                self.chooser(ch)
            ]
            .spacing(6)
            .into(),
            Focus::Sheet(side) => self.sheet(*side),
            _ => {
                let details = self
                    .bar
                    .map_or_else(|| self.details(), |slot| self.bar_details(slot));
                row![
                    container(self.grid()).width(Length::FillPortion(6)),
                    panel(details).width(Length::FillPortion(5))
                ]
                .spacing(10)
                .into()
            }
        };
        page = page.push(pane_scroll(content));
        if !matches!(
            self.focus,
            Focus::Sheet(_) | Focus::Choosing(_) | Focus::Confirm(_)
        ) {
            page = page.push(cast_belt(
                &self.world.fields["castbar"][self.layer().key()],
                &self.world.fields["spellbook"],
                self.art,
                |slot, face| self.control(face, self.bar == Some(slot), self.bar_edit(slot)),
            ));
        }
        page.into()
    }

    fn sheet(&self, side: Side) -> Pane<'static> {
        let skill = self.assignment(self.pos, side);
        let alt = self.assignment(self.pos, Side::Alternate);
        let is_double = double(alt);
        let is_alt = side == Side::Alternate;
        let mut left = column![].spacing(5);
        let mut index = i64::from(self.pos == 7);
        let mut line =
            |label: &'static str, options: &[&str], chosen: usize, start: u8, alert: bool| {
                index += 1;
                let selected = self.cursor.row == Some(index);
                let choices = options.iter().enumerate().map(|(i, name)| {
                    let val = if !alert && start == 1 {
                        // Left means press, Right means release. PadMap columns are in reverse order.
                        2 - i as u8
                    } else {
                        start + i as u8
                    };
                    let edit = if alert {
                        Edit::Alert(val)
                    } else {
                        Edit::Timing(val)
                    };
                    self.option(
                        text(tr(name).to_string()).size(14),
                        i == chosen,
                        selected && i == chosen,
                        (!(edit == Edit::Timing(4) && self.set == 4)).then_some(edit),
                    )
                });
                row![
                    text(tr(label)).size(15).width(112).color(if selected {
                        super::GOLD
                    } else {
                        super::INK
                    }),
                    container(tabs(choices)).width(Fill)
                ]
                .align_y(Alignment::Center)
                .spacing(4)
            };
        if self.pos == 7 {
            left = left.push(
                self.control(
                    text(
                        self.display
                            .command_label(Face::B, "Hold {button} to return Home."),
                    )
                    .size(15),
                    self.cursor.row == Some(1),
                    None,
                ),
            );
        } else if is_alt {
            left = left.push(line(
                "Second action",
                &["Hold", "Double tap"],
                is_double as usize,
                3,
                false,
            ));
            if is_double {
                let words = WINDOWS.map(|v| format!("{v} ms"));
                let selected = WINDOWS.iter().position(|&n| alt["dw"] == n).unwrap_or(3);
                left = left.push(line(
                    "Double-tap window",
                    &words.each_ref().map(String::as_str),
                    selected,
                    10,
                    false,
                ));
            } else {
                let ticks = alt["hn"]
                    .as_u64()
                    .or_else(|| self.world.fields["padmap"]["hold"]["n"].as_u64())
                    .unwrap_or(3)
                    .clamp(2, 6);
                left = left.push(line(
                    "Hold time",
                    &["0.2 s", "0.4 s", "0.6 s", "0.8 s", "1.0 s"],
                    ticks as usize - 2,
                    5,
                    false,
                ));
            }
        } else if alt.is_object() {
            let jump = self.set == 1
                && self.pos == 8
                && !(self.tab == Situation::Combat && self.slot(self.pos)["cf"].is_object());
            let release = match alt["fm"].as_str() {
                Some("r") => true,
                Some("p") => false,
                _ => !jump,
            };
            left = left.push(line(
                "Main action",
                &["On press", "On release"],
                release as usize,
                1,
                false,
            ));
        }
        let mut look = None;
        if self.tab == Situation::Combat {
            look = self.slot(self.pos)["al"][if is_alt { "a" } else { "m" }]
                .as_object()
                .map(SkillLook::parse)
                .or_else(|| {
                    let place = self.world.docs.alerts.as_ref()?.place(self.set, self.pos)?;
                    if is_alt { place.hold } else { place.press }
                });
            let style = look.unwrap_or(SkillLook {
                style: 2,
                colour: 1,
                intensity: 2,
                speed: 2,
                buff: false,
            });
            left = left
                .push(line(
                    "Skill alert",
                    &["Off", "On"],
                    look.is_some() as usize,
                    0,
                    true,
                ))
                .push(line(
                    "Style",
                    &["Glow", "Pulse", "Flash", "Outline"],
                    style.style as usize - 1,
                    2,
                    true,
                ))
                .push(line(
                    "Colour",
                    &["Gold", "Red", "Green", "Blue", "Purple", "White"],
                    style.colour as usize - 1,
                    6,
                    true,
                ))
                .push(line(
                    "Intensity",
                    &["Low", "Medium", "High"],
                    style.intensity as usize - 1,
                    12,
                    true,
                ))
                .push(line(
                    "Speed",
                    &["Slow", "Normal", "Fast"],
                    style.speed as usize - 1,
                    15,
                    true,
                ))
                .push(line(
                    "Trigger",
                    &["Ready", "Buff missing"],
                    style.buff as usize,
                    18,
                    true,
                ));
        }
        let name = or(assignment_name(skill), || tr("Unassigned").into());
        let preview = skills::Preview {
            look,
            icon: self.art.icon(icon_id(&skill["i"])),
            label: self.name(self.pos),
        };
        let mut right = column![
            heading(format!(
                "{} · {}",
                self.name(self.pos),
                self.side_label(side)
            ))
            .size(20),
            text(name).size(19),
            canvas(preview).height(140).width(Fill)
        ]
        .align_x(Alignment::Center)
        .spacing(8);
        if self.tab == Situation::Combat {
            right = right.push(note(tr(if look.is_some() { "Preview" } else { "Off" })));
        }
        if is_alt && !is_double {
            right = right.push(note(tr("Hold until the ring fills.")));
        }
        right = right.push(self.choice("Back", false, Edit::Back));
        row![
            container(left).width(Length::FillPortion(7)),
            panel(right).width(Length::FillPortion(3))
        ]
        .spacing(10)
        .into()
    }
}

fn double(hold: &Value) -> bool {
    hold["dt"] == 1 || hold["dt"] == true
}

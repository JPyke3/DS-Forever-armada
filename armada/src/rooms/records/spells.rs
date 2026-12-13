use super::*;
use crate::companion::controller::{ButtonGlyph, Display, Face};
use crate::input_controls::{
    PadPress,
    spellbook::{BindingOp, Side},
};
use crate::platform::{PadButton, TriggerLayer};
use crate::rooms::Message as Msg;
use iced::widget::column;
use iced::{Alignment, Border, Color};
use std::time::Instant;

mod browse;
mod wings;

use browse::Browser;
pub(crate) use browse::Cursor;

// Book.lua still reports a two-column, three-row page within one skill line.
const WIRE_PAGE: usize = 6;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Select(Cursor),
    Preview(u8),
}

#[derive(Default)]
pub(crate) struct State {
    cursor: Cursor,
    followed: Option<Selection>,
    trigger: u8,
    preview: wings::Preview,
}

#[derive(PartialEq)]
struct Selection {
    rank: Option<u32>,
    line: Option<u64>,
    page: usize,
    index: usize,
    tabs: bool,
    binding: bool,
}

fn select(cursor: Cursor) -> Msg {
    Msg::Book(Event::Select(cursor))
}

fn intent(ctl: &Value, spell: Spell, op: BindingOp) -> Option<Msg> {
    Some(Msg::Spell(SpellAction::Binding {
        spell,
        revision: ctl["wings"]["rev"].as_u64()?,
        op,
    }))
}

// The add-on owns the captured spell, including any hidden lower rank.
// A local cursor can point elsewhere until WoW accepts a direct row tap.
struct Target<'a> {
    dest: Destination,
    spell: Spell,
    item: &'a Value,
}

fn target(fields: &Value) -> Option<Target<'_>> {
    let ctl = &fields["spellsctl"];
    let dest = spellbook::destination(ctl)?;
    let id = icon_id(&ctl["bind"])?;
    if ctl["sel"] != id {
        return None;
    }
    let book = &fields["spellbook"];
    for (items, pet, limit) in [
        (&book["items"], false, 400),
        (&book["pet"]["items"], true, 40),
    ] {
        for item in rows(items, limit) {
            if item.get("id").unwrap_or(&item["a"]) == id
                && let Some(spell) = Spell::from_entry(item, pet)
            {
                return Some(Target { dest, spell, item });
            }
        }
    }
    None
}

impl State {
    pub(crate) fn update(&mut self, event: Event) {
        match event {
            Event::Select(cursor) => self.cursor = cursor,
            Event::Preview(set) => self.preview.select(set),
        }
    }

    pub(crate) fn trigger(&mut self, layer: Option<TriggerLayer>) {
        self.trigger = match layer.unwrap_or(TriggerLayer::Base) {
            TriggerLayer::Base => 1,
            TriggerLayer::Left => 2,
            TriggerLayer::Right => 3,
            TriggerLayer::Both => 4,
        };
        self.preview.select(self.trigger);
    }

    pub(crate) fn moving(&self) -> bool {
        self.preview.moving()
    }

    pub(crate) fn frame(&mut self, now: Instant) {
        self.preview.frame(now);
    }

    pub(crate) fn binding(&self, fields: &Value) -> bool {
        fields["spellsctl"]["wings"]["rev"].is_u64() && target(fields).is_some()
    }

    pub(crate) fn follow(&mut self, fields: &Value) {
        let ctl = &fields["spellsctl"];
        let next = (spellbook::book_room(ctl) && ctl["on"] == true).then(|| Selection {
            rank: icon_id(&ctl["sel"]),
            line: count(&ctl["line"]),
            page: count(&ctl["page"]).unwrap_or(1).clamp(1, 400) as usize - 1,
            index: count(&ctl["idx"]).unwrap_or(1).clamp(1, WIRE_PAGE as u64) as usize - 1,
            tabs: ctl["tabs"] == true,
            binding: ctl["mode"] == "bind",
        });
        if self.followed == next {
            return;
        }
        self.followed = next;
        if !self.followed.as_ref().is_some_and(|s| s.binding) {
            self.preview.select(self.trigger.max(1));
        }
        let Some(selection) = &self.followed else {
            return;
        };
        let book = &fields["spellbook"];
        let room = spellbook(book, selection.rank);
        self.cursor.follow(&room, book, selection);
    }

    pub(crate) fn press(&self, fields: &Value, key: PadPress) -> Option<Msg> {
        use PadButton::*;
        use PadPress::*;
        let ctl = &fields["spellsctl"];
        let book = &fields["spellbook"];
        if let Some(Target { dest, spell, .. }) = target(fields) {
            if key == Navigate(Back)
                && (self.trigger <= 1
                    || !ctl["wings"]["review"].is_null()
                    || matches!(dest, Destination::Bar { .. }))
            {
                return intent(ctl, spell, BindingOp::Back);
            }
            if !ctl["wings"]["review"].is_null() {
                return (key == Navigate(Accept))
                    .then(|| intent(ctl, spell, BindingOp::Replace))
                    .flatten();
            }
            if matches!(dest, Destination::Bar { .. }) {
                return None;
            }
            let pos: u8 = match key {
                Navigate(Left) => 1,
                Navigate(Up) => 2,
                Navigate(Right) => 3,
                Navigate(Down) => 4,
                FaceLeft => 5,
                FaceTop => 6,
                Navigate(Back) => 7,
                Navigate(Accept) => 8,
                _ => return None,
            };
            let set = self.preview.active;
            let slot = &ctl["wings"]["sets"][usize::from(set - 1)][usize::from(pos - 1)];
            if !slot.is_object() || slot["locked"] == true {
                return None;
            }
            return intent(
                ctl,
                spell,
                BindingOp::Pick {
                    set,
                    pos,
                    side: Side::Press,
                },
            );
        }
        let room = spellbook(book, self.cursor.rank);
        Browser::new(&room, fields, self.cursor)?.press(key)
    }

    pub(in crate::rooms) fn view<'a>(
        &self,
        fields: &Value,
        art: &Art,
        display: Display,
        status: &str,
        animate: bool,
    ) -> Pane<'a> {
        if let Some(binding) = target(fields) {
            return self.dialog(binding, fields, art, display, status);
        }
        let room = spellbook(&fields["spellbook"], self.cursor.rank);
        let Some(browser) = Browser::new(&room, fields, self.cursor) else {
            let message = if !status.is_empty() {
                tr(status).to_owned()
            } else if !room.message.is_empty() {
                room.message
            } else if room.sections.is_empty() {
                tr(WAITING).into()
            } else {
                tr("No visible spells.").into()
            };
            return container(note(message))
                .center_x(Fill)
                .center_y(Fill)
                .into();
        };
        browser.view(art, display, status, animate)
    }
}

fn picture<'a>(art: &Art, icon: Option<u32>, name: &str, size: u16) -> Pane<'a> {
    let face: Pane<'a> = match art.icon(icon) {
        Some(handle) => image_at(skin::icon::framed(handle), size).into(),
        None => text(initials(name))
            .font(SERIF)
            .color(GOLD)
            .size(size as f32 * 0.43)
            .into(),
    };
    container(face)
        .center_x(size)
        .center_y(size)
        .style(crate::rooms::collection_style::token)
        .into()
}

fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|s| s.chars().next())
        .take(2)
        .collect()
}

fn layer(set: u8, display: Display) -> String {
    let [left, right] = display.glyphs.shoulders().1;
    match set {
        2 => left.into(),
        3 => right.into(),
        4 => format!("{left} + {right}"),
        _ => tr("No triggers").into(),
    }
}

fn chord<'a>(set: u8, pos: u8, display: Display, size: f32) -> iced::widget::Row<'a, Msg> {
    let mut chord = row![].align_y(Alignment::Center).spacing(1);
    let [left, right] = display.glyphs.shoulders().1;
    for (layer, trigger) in [(2, left), (3, right)] {
        if set == layer || set == 4 {
            chord = chord
                .push(ButtonGlyph::Key(trigger).view(size))
                .push(text("+").size(size * 0.55).color(INK));
        }
    }
    let position = display.position_of(usize::from(pos - 1));
    chord.push_maybe(display.button_at(position).map(|glyph| glyph.view(size)))
}

impl State {
    fn dialog<'a>(
        &self,
        binding: Target<'_>,
        fields: &Value,
        art: &Art,
        display: Display,
        status: &str,
    ) -> Pane<'a> {
        let ctl = &fields["spellsctl"];
        let bar = &fields["castbar"];
        let w = &ctl["wings"];
        let Target { spell, dest, item } = binding;
        let name = word(&item["n"]);
        let icon = icon_id(&item["i"]);
        let mut title = column![heading(format!("{} {}", tr("Bind"), name)).size(23)];
        let combat = matches!(
            dest,
            Destination::Controller { combat: true } | Destination::Bar { combat: true }
        );
        let context = if combat {
            tr("In combat")
        } else {
            tr("Out of combat")
        };
        let form = rows(&w["forms"], 10)
            .find(|f| f["id"] == w["form"])
            .map(|f| word(&f["n"]))
            .unwrap_or_default();
        let context = joined([context.to_string(), form]);
        title = title.push(
            text(joined([
                word(&item["sub"]),
                context.clone(),
                if w["review"]["alt"] == true {
                    tr("Alternate").into()
                } else {
                    tr("Press").into()
                },
            ]))
            .size(14),
        );
        let mut header = row![picture(art, icon, &name, 45), title.width(Fill)]
            .spacing(12)
            .align_y(Alignment::Center);
        let command = |face, caption| {
            row![
                ButtonGlyph::Face(display.command_badge(face)).view(23.),
                text(tr(caption)).size(16),
            ]
            .align_y(Alignment::Center)
            .spacing(8)
        };
        if let Some(back) = intent(ctl, spell, BindingOp::Back) {
            header = header.push(
                action(command(Face::B, "Cancel"), false)
                    .padding([8, 16])
                    .on_press_maybe(w["review"].is_null().then_some(back)),
            );
        }
        let tab = |caption: &str, value| {
            action(
                text(tr(caption).to_string()).size(14).center(),
                value == dest,
            )
            .width(Fill)
            .on_press_maybe(
                (w["review"].is_null() && value != dest)
                    .then_some(Msg::Spell(SpellAction::Tab(spell, value))),
            )
        };
        let mut targets = row![
            tab("Out of combat", Destination::Controller { combat: false }),
            tab("In combat", Destination::Controller { combat: true }),
        ]
        .spacing(5);
        if ctl["cboff"] != true && spellbook::bar_available(bar, false) {
            targets = targets.push(tab("Tap to cast", Destination::Bar { combat: false }));
            if spellbook::bar_available(bar, true) {
                targets = targets.push(tab(
                    "Tap to cast in combat",
                    Destination::Bar { combat: true },
                ));
            }
        }
        if matches!(dest, Destination::Controller { .. })
            && let Some(forms) = w["forms"].as_array().filter(|f| !f.is_empty())
        {
            let next = forms
                .iter()
                .position(|f| f["id"] == w["form"])
                .map_or(1, |i| (i + 2) % (forms.len() + 1));
            let name = if next == 0 {
                tr("Caster").into()
            } else {
                word(&forms[next - 1]["n"])
            };
            targets = targets.push(
                action(text(format!("› {name}")).size(14).center(), false).on_press_maybe(
                    intent(ctl, spell, BindingOp::Form(next as u8))
                        .filter(|_| w["review"].is_null()),
                ),
            );
        }
        let mut page = column![header, targets].spacing(7).height(Fill);
        let info = if !status.is_empty() {
            status
        } else {
            match ctl["note"].as_str() {
                Some("bind-changed") => "The slot changed. Choose again.",
                Some("bind-same") => "This slot already casts that spell.",
                Some("bind-reserved") => "That button is reserved. Choose another.",
                Some("bind-failed") => "Binding failed. Choose a slot to retry.",
                Some("bind-cb-hidden") => "Show in combat is turned off in WoW.",
                _ => "",
            }
        };
        if let Destination::Bar { combat } = dest {
            page = page.push(note(tr(
                "Choose a slot. Choosing the same spell again removes it.",
            )));
            if ctl["cboff"] != true && spellbook::bar_available(bar, combat) {
                for group in BarSlot::ALL.chunks(4) {
                    let mut band = row![].spacing(5);
                    for &slot in group {
                        let number = slot.number();
                        let name = rows(&bar[if combat { "f" } else { "e" }], 8)
                            .find(|i| i["s"] == number)
                            .map(|item| cast_slot_name(item, &fields["spellbook"]))
                            .unwrap_or_else(|| tr("Empty").to_owned());
                        band = band.push(press(
                            action(
                                text(format!("{number} · {name}")).center(),
                                ctl["bcb"] == number,
                            )
                            .width(Fill)
                            .height(65),
                            Msg::Spell(SpellAction::Slot(spell, combat, slot)),
                        ));
                    }
                    page = page.push(band);
                }
            }
            return page.push(note(tr(info).to_owned())).into();
        }
        let Some(revision) = w["rev"].as_u64() else {
            return page
                .push(note(tr(
                    "Update the packaged Spellbook add-on to bind by touch.",
                )))
                .into();
        };
        let review = &w["review"];
        let diagram = wings::Diagram::new(&self.preview, spell, revision, w, display, art);
        let active = diagram.active;
        page = page.push(canvas(diagram).width(Fill).height(Fill));
        let help = if info.is_empty() {
            tr("Tap a slot or press a button. Hold to assign its alternate.")
        } else {
            tr(info)
        };
        page = page
            .push(iced::widget::horizontal_rule(1))
            .push(row![
                heading(layer(active, display))
                    .size(18)
                    .color(wings::accent(active))
                    .width(Fill),
                text(tr("D-pad on left    /    Face on right"))
                    .size(14)
                    .color(MUTED)
            ])
            .push(row![
                text(help.to_string()).size(14).width(Fill),
                text(tr("H   Hold      2×   Double tap"))
                    .size(13)
                    .color(MUTED)
            ]);
        let page = container(page)
            .padding(9)
            .width(Fill)
            .height(Fill)
            .style(|_| {
                container::Style::default()
                    .background(color("#100f12"))
                    .border(Border {
                        color: color("#967343"),
                        radius: 9.0.into(),
                        width: 1.0,
                    })
            });
        let (Some(set), Some(pos)) = (
            count(&review["set"]).filter(|s| (1..=4).contains(s)),
            count(&review["pos"]).filter(|p| (1..=10).contains(p)),
        ) else {
            return page.into();
        };
        let slot = &w["sets"][set as usize - 1][pos as usize - 1];
        let alt = review["alt"] == true;
        let old = &slot[if alt { "alt" } else { "press" }];
        let kept = &slot[if alt { "press" } else { "alt" }];
        let old_name = assignment_name(old);
        let alternate = if slot["alt"]["dt"] == 1 {
            tr("Double tap")
        } else {
            tr("Hold")
        };
        let (side, other) = if alt {
            (alternate, tr("Press"))
        } else {
            (tr("Press"), alternate)
        };
        let target = row![
            chord(set as u8, pos as u8, display, 25.),
            text(format!("/  {side}  /  {context}")).size(16),
        ]
        .spacing(9)
        .align_y(Alignment::Center);
        let skill = |icon, name: &str, rank: &Value| {
            column![
                picture(art, icon, name, 60),
                text(name.to_owned()).center().font(SERIF).size(18)
            ]
            .push_maybe(
                rank.as_str()
                    .filter(|rank| !rank.is_empty())
                    .map(|rank| text(rank.to_owned()).size(14).color(MUTED)),
            )
            .width(Fill)
            .spacing(5)
            .align_x(Alignment::Center)
        };
        let mut modal = column![
            heading(tr_format("Replace {name}?", &[("name", &old_name)]))
                .center()
                .size(26),
            target,
            row![
                skill(icon_id(&old["i"]), &old_name, &review["rank"]),
                text("→")
                    .shaping(text::Shaping::Advanced)
                    .size(30)
                    .color(GOLD),
                skill(icon, &name, &item["sub"])
            ]
            .align_y(Alignment::Center),
        ]
        .align_x(Alignment::Center)
        .spacing(13);
        if kept.is_object() {
            modal = modal.push(
                text(tr_format(
                    "{side} still casts {name}.",
                    &[("side", &other), ("name", &assignment_name(kept))],
                ))
                .color(color("#bce9ff")),
            );
        }
        if !info.is_empty() {
            modal = modal.push(note(tr(info).to_owned()));
        }
        let back = action(container(command(Face::B, "Back")).center_x(Fill), true)
            .width(Fill)
            .padding(9);
        let replace = action(container(command(Face::A, "Replace")).center_x(Fill), false)
            .padding(9)
            .style(|t, s| skin::button_style(t, skin::Button::Red, s))
            .width(Fill);
        modal = modal.push(
            row![
                focus::confirm_button(back, intent(ctl, spell, BindingOp::Back).unwrap()),
                focus::confirm_button(replace, intent(ctl, spell, BindingOp::Replace).unwrap())
            ]
            .spacing(16),
        );
        let panel = container(modal)
            .padding(22)
            .width(Fill)
            .max_width(485)
            .style(|_| {
                container::Style::default()
                    .background(color("#251d18"))
                    .border(Border {
                        color: GOLD,
                        width: 1.5,
                        radius: 10.0.into(),
                    })
            });
        stack![
            page,
            container(panel)
                .center_x(Fill)
                .center_y(Fill)
                .style(|_| container::Style::default().background(Color::BLACK.scale_alpha(0.7)))
        ]
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PadButton::*;
    use PadPress::*;
    use serde_json::json;

    fn fields() -> Value {
        json!({"spellbook":{"lines":[{"k":1,"n":"General"},{"k":2,"n":"Frost"}],"items":[
            {"ln":1,"t":1,"sl":1,"id":1,"pas":true,"n":"Passive"},
            {"ln":2,"t":1,"sl":2,"id":2,"sub":"Rank 1","low":true,"n":"Nova","pv":12},
            {"ln":2,"t":1,"sl":3,"id":3,"sub":"Rank 2","n":"Nova","pv":4}
        ]}})
    }

    fn browse(state: &mut State, fields: &Value, keys: &[PadPress]) {
        for &key in keys {
            let Some(Msg::Book(event)) = state.press(fields, key) else {
                panic!("expected local navigation for {key:?}");
            };
            state.update(event);
        }
    }

    fn bind_id(state: &State, fields: &Value) -> Option<u32> {
        match state.press(fields, FaceLeft) {
            Some(Msg::Spell(SpellAction::Start(spell))) => Some(spell.id),
            None => None,
            _ => panic!("unexpected binding action"),
        }
    }

    #[test]
    fn spellbook_only_opens_eligible_ranks_and_returns_to_the_chosen_spell() {
        let mut state = State::default();
        let mut fields = fields();
        assert_eq!(bind_id(&state, &fields), None);
        browse(&mut state, &fields, &[Navigate(Accept)]);
        assert_eq!(bind_id(&state, &fields), None);
        browse(
            &mut state,
            &fields,
            &[Navigate(Back), Navigate(Right), Navigate(Accept)],
        );
        assert_eq!(bind_id(&state, &fields), Some(3));
        browse(&mut state, &fields, &[Navigate(Left)]);
        assert_eq!(bind_id(&state, &fields), Some(2));
        assert!(state.press(&fields, Navigate(Left)).is_none());
        browse(&mut state, &fields, &[Navigate(Right), Navigate(Back)]);
        assert_eq!(bind_id(&state, &fields), Some(3));
        fields["spellsctl"] = json!({"pg":"book","via":"touch","on":true,"sel":2,"line":2,
            "mode":"bind","bind":2,"wings":{"rev":6}});
        state.follow(&fields);
        assert!(state.binding(&fields));
        fields["spellsctl"] = json!({"pg":"book","via":"touch","on":true,"sel":2,"line":2,
            "mode":"book","note":"bound","bound":{"id":2,"pad":{"b":2,"p":3}}});
        state.follow(&fields);
        assert!(!state.binding(&fields));
        assert_eq!(bind_id(&state, &fields), Some(2));
        assert!(state.press(&fields, Navigate(Back)).is_none());
    }

    fn many_spells() -> Value {
        let items = (1..=14)
            .map(|i| json!({"ln":1,"t":1,"sl":i,"id":i,"n":format!("Spell {i}"),"pv":i}))
            .collect::<Vec<_>>();
        json!({"spellbook":{"lines":[{"k":1,"n":"General"}],"items":items}})
    }

    #[test]
    fn spellbook_dpad_stays_in_the_grid_and_triggers_keep_the_offset_or_clamp() {
        let mut state = State::default();
        let fields = many_spells();
        for key in [
            Navigate(Left),
            Navigate(Up),
            PageLeft,
            PageRight,
            TriggerLeft,
        ] {
            assert!(state.press(&fields, key).is_none());
        }
        browse(&mut state, &fields, &[Navigate(Right), Navigate(Right)]);
        assert!(state.press(&fields, Navigate(Right)).is_none());
        browse(&mut state, &fields, &[Navigate(Down); 3]);
        assert_eq!(bind_id(&state, &fields), Some(12));
        assert!(state.press(&fields, Navigate(Down)).is_none());
        browse(&mut state, &fields, &[TriggerRight]);
        assert_eq!(bind_id(&state, &fields), Some(14));
        assert!(state.press(&fields, TriggerRight).is_none());
        browse(&mut state, &fields, &[TriggerLeft]);
        assert_eq!(bind_id(&state, &fields), Some(2));
        browse(&mut state, &fields, &[FaceTop, FaceTop, TriggerRight]);
        assert_eq!(bind_id(&state, &fields), Some(10));
        assert!(state.press(&fields, Navigate(Right)).is_none());
        browse(&mut state, &fields, &[Navigate(Down)]);
        assert_eq!(bind_id(&state, &fields), Some(12));
    }

    #[test]
    fn spellbook_wire_pages_are_six_per_school_even_in_details() {
        let mut state = State::default();
        let mut fields = many_spells();
        fields["spellbook"]["items"][7]["pas"] = json!(true);
        fields["spellsctl"] =
            json!({"pg":"book","via":"touch","on":true,"mode":"book","line":1,"page":2,"idx":2});
        for _ in 0..2 {
            state.follow(&fields);
            assert_eq!(bind_id(&state, &fields), None);
            browse(&mut state, &fields, &[Navigate(Left)]);
            assert_eq!(bind_id(&state, &fields), Some(7));
            state.follow(&fields);
            assert_eq!(bind_id(&state, &fields), Some(7));
            browse(&mut state, &fields, &[FaceTop, FaceTop]);
            state.follow(&Value::Null);
        }
    }

    #[test]
    fn spellbook_filter_preserves_the_spell_and_back_clears_before_leaving() {
        let mut state = State::default();
        let mut fields = fields();
        fields["spellbook"]["pet"] = json!({"book":true,"k":101,"n":"Pet","items":[
            {"n":"Bite","id":5,"bind":true,"pv":8,"pad":[{"b":2,"p":8}]},
            {"n":"Follow","id":6,"cmd":true}
        ]});
        // All, General, Frost, Pet, Bound, Unbound.
        browse(
            &mut state,
            &fields,
            &[FaceTop, Navigate(Down), Navigate(Accept)],
        );
        assert_eq!(bind_id(&state, &fields), Some(3));
        assert!(state.press(&fields, Navigate(Right)).is_none());
        browse(
            &mut state,
            &fields,
            &[FaceTop, Navigate(Down), Navigate(Accept)],
        );
        assert_eq!(bind_id(&state, &fields), Some(5));
        browse(&mut state, &fields, &[Navigate(Back)]);
        assert_eq!(bind_id(&state, &fields), Some(5));
        assert!(state.press(&fields, Navigate(Back)).is_none());
        assert!(state.press(&fields, Navigate(Right)).is_none());
        browse(
            &mut state,
            &fields,
            &[Navigate(Left), Navigate(Left), Navigate(Down)],
        );
        assert_eq!(bind_id(&state, &fields), None);
    }

    #[test]
    fn spellbook_bound_filter_uses_spell_slots_and_confirmed_changes() {
        let mut state = State::default();
        let mut fields = many_spells();
        fields["padmap"] = json!({"sets":[{"set":2,"slots":[
            {"pos":1,"kind":"item","id":1},
            {"pos":2,"kind":"combat","c":{"id":3},"o":{"id":2,"item":true}},
            {"pos":3,"kind":"fixed","hc":{"id":5,"dt":1}},
            {"pos":4,"kind":"spell","id":6},
            {"pos":11,"kind":"spell","id":7}
        ]}]});
        fields["spellsctl"] = json!({"bound":{"id":9,"pad":{"b":3,"p":4}}});
        browse(
            &mut state,
            &fields,
            &[FaceTop, Navigate(Down), Navigate(Accept)],
        );
        assert_eq!(bind_id(&state, &fields), Some(3));
        for (key, expected) in [(Right, 5), (Right, 6), (Left, 5), (Left, 3), (Down, 9)] {
            browse(&mut state, &fields, &[Navigate(key)]);
            assert_eq!(bind_id(&state, &fields), Some(expected));
        }
        assert!(state.press(&fields, Navigate(Right)).is_none());
    }

    #[test]
    fn spellbook_local_preview_never_retargets_a_pending_replacement() {
        let mut state = State::default();
        let mut fields = fields();
        fields["spellsctl"] = json!({"pg":"book","via":"touch","on":true,"sel":3,"mode":"bind",
            "bind":3,"wings":{"rev":8,"sets":[[],[{},{},{"press":{"id":42}}]]}});
        state.follow(&fields);
        state.trigger(Some(TriggerLayer::Left));
        assert!(state.moving());
        assert!(state.press(&fields, TriggerLeft).is_none());
        assert!(matches!(
            state.press(&fields, Navigate(Right)),
            Some(Msg::Spell(SpellAction::Binding {
                revision: 8,
                op: BindingOp::Pick {
                    set: 2,
                    pos: 3,
                    side: Side::Press
                },
                ..
            }))
        ));
        fields["spellsctl"]["wings"]["review"] = json!({"set":2,"pos":3});
        fields["spellsctl"]["wings"]["rev"] = json!(9);
        state.trigger(Some(TriggerLayer::Base));
        state.frame(Instant::now() + std::time::Duration::from_millis(101));
        assert!(!state.moving());
        assert!(state.press(&fields, Navigate(Down)).is_none());
        for (key, expected) in [(Accept, BindingOp::Replace), (Back, BindingOp::Back)] {
            let Some(Msg::Spell(SpellAction::Binding { op, revision, .. })) =
                state.press(&fields, Navigate(key))
            else {
                panic!("{key:?}")
            };
            assert_eq!((op, revision), (expected, 9));
        }
    }
}

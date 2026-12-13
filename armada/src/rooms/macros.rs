use super::*;
use crate::companion::focus::confirm_button;
use crate::input_controls::{
    InputControls,
    book::macros::{Action, Capture, confirmation, tooltip},
};
use crate::keyboard::{self, Board};
use crate::platform::touch::TouchKey;
use iced::widget::{column, text_editor};

#[derive(Clone, Debug)]
pub(crate) enum Event {
    Tap(Capture, Action),
    Edit(u64, text_editor::Action),
    Key(u64, keyboard::Message),
    Save(Capture, u64),
}

struct Field {
    id: u64,
    draft: text_editor::Content,
    board: Board,
}

impl Field {
    fn text(&self) -> String {
        self.draft
            .lines()
            .map(|l| l.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Default)]
pub(crate) struct State {
    field: Option<Field>,
}

impl State {
    pub(crate) fn sync(&mut self, m: &Value) {
        if m["mode"] != "kbd" {
            self.field = None;
            return;
        }
        let id = m["kid"].as_u64().unwrap_or(0);
        if self.field.as_ref().is_none_or(|field| field.id != id) {
            let mut draft = text_editor::Content::with_text(&clean(&m["kbd"]["text"], 255, true));
            draft.perform(text_editor::Action::Move(text_editor::Motion::DocumentEnd));
            self.field = Some(Field {
                id,
                draft,
                board: Board::chat(),
            });
        }
    }

    pub(crate) fn update(&mut self, event: Event, m: &Value, controls: Option<&mut InputControls>) {
        let Some(c) = controls else { return };
        if let Event::Tap(capture, action) = event {
            c.macro_action(m, capture, action);
            return;
        }
        let Some(field) = &mut self.field else { return };
        if m["kid"] != field.id || c.macro_capture(m).is_none() {
            return;
        }
        match event {
            Event::Edit(id, edit) if id == field.id => field.draft.perform(edit),
            Event::Save(capture, id) if id == field.id => c.macro_text(m, capture, field.text()),
            Event::Key(id, key) if id == field.id => {
                let edit = match field.board.key(key) {
                    Some(TouchKey::Character(ch)) => text_editor::Edit::Insert(ch),
                    Some(TouchKey::Backspace) => text_editor::Edit::Backspace,
                    _ => return,
                };
                field.draft.perform(text_editor::Action::Edit(edit));
            }
            _ => {}
        }
    }
}

fn reason(why: &str) -> &'static str {
    match why {
        "combat" => "In combat",
        "window" => "Game window open",
        "loading" => "Loading macros",
        "off" => "Macros are off",
        "changed" => "The macro changed in WoW. Reopen the line.",
        "taken" => "Name taken",
        "locked" => "Locked",
        "long" => "Too long",
        "empty" => "Empty",
        "pick" => "Choose a spell or item",
        "missing" => "Missing macro",
        "full" => "No free macro slots",
        "bad" => "Not allowed",
        _ => "WoW refused the change",
    }
}

fn feedback(m: &Value, controls: Option<&InputControls>, back: &str) -> String {
    let wait = &m["ws"];
    let pop = m["b"]["pop"].is_object() || m["pop"].is_object();
    if let Some(why) = m["note"].as_str().filter(|why| !why.is_empty()) {
        return format!("Not saved · {}", tr(reason(why)));
    }
    if wait.is_object() || m["b"]["dr"] == true {
        let message = match wait["why"].as_str() {
            Some("combat") => "Not saved · Use Done after combat",
            Some("window") => "Not saved · Game window open",
            Some(_) => "Not saved",
            None if m["b"]["h"].is_string() || pop || m["mode"] == "kbd" => "Not saved",
            None if m["view"] == "build" => "Not saved · Press Done or {button}",
            None => "Not saved · Reopen the line and press Done",
        };
        let line = count(&wait["l"])
            .map(|l| format!("Line {l}"))
            .unwrap_or_default();
        let name = if m["mode"] == "grid" || wait["n"] != m["mac"]["n"] {
            word(&wait["n"])
        } else {
            String::new()
        };
        return joined([name, line, tr_format(message, &[("button", &back)])]);
    }
    if m["cb"] == true {
        return tr("In combat").into();
    }
    if m["win"] == true {
        return tr("Game window open").into();
    }
    if m["sv"] == true
        && matches!(m["mode"].as_str(), Some("grid" | "edit"))
        && confirmation(m).is_none()
        && !pop
        && controls.is_none_or(|c| c.book_status().is_empty())
    {
        if let Some((bar, faces, sticks)) = controls.and_then(|c| c.macro_copies(m)) {
            return format!("Saved · Bar {bar} · Faces {faces} · Sticks {sticks}");
        }
        return tr("Saved").into();
    }
    String::new()
}

struct View<'a> {
    m: &'a Value,
    art: &'a Art,
    capture: Option<Capture>,
    writable: bool,
    display: controller::Display,
}

fn command(key: &str) -> &str {
    match key {
        "tip" => "Tooltip",
        "seq" => "Sequence",
        "cast" => "Cast",
        "use" => "Use",
        "chat" => "Chat line",
        "target" => "Target",
        "focus" => "Focus",
        "assist" => "Assist",
        "equip" => "Equip",
        "startattack" => "Start attack",
        "stopattack" => "Stop attack",
        "stopcasting" => "Stop casting",
        "cancelaura" => "Cancel buff",
        "cancelform" => "Leave form",
        "equipslot" => "Equip slot",
        "cleartarget" => "Clear target",
        "clearfocus" => "Clear focus",
        "targetenemy" => "Target enemy",
        "lasttarget" => "Last target",
        "stopmacro" => "Stop macro",
        _ => key,
    }
}

fn option(kind: &str, r: &Value) -> String {
    let o = r["o"].as_str().unwrap_or_default();
    let k = r["k"].as_str().unwrap_or_default();
    let name = word(&r["n"]);
    if !name.is_empty() {
        return name;
    }
    let label = match kind {
        "cmd" => command(k),
        "more" => match o {
            "ins" => "Insert below",
            "pre" => "Presets",
            "del" => "Delete",
            "text" => "Aa Text",
            "rem" if flag(&r["rv"]) => "Revert",
            "rem" => "Remove",
            _ => o,
        },
        "case" => match o {
            "sf1" => "Soft friend first",
            "fo1" => "Focus first",
            "se1" => "Soft enemy first",
            "me" => "Else on me",
            "tg" => "Else on target",
            "sp" => "Else another spell",
            _ => "Blank",
        },
        "on" => return or(word(&r["u"]), || "Target".into()),
        "if" if r["s"] == 2 => return format!("!{k}"),
        "if" => k,
        "rank" => return or(word(&r["sub"]), || "Highest rank".into()),
        "seq" if flag(&r["add"]) => "+ Spell",
        "icon" if flag(&r["auto"]) => "Auto",
        "icon" => return format!("Icon {}", count(&r["i"]).unwrap_or(0)),
        "arg" if r["sl"].is_number() => return format!("Slot {}", r["sl"]),
        _ => o,
    };
    label.into()
}

fn preset(k: &Value) -> &'static str {
    match k.as_str() {
        Some("blank") => "Blank",
        Some("heal") => "Heal, else me",
        Some("fof") => "Friend or foe",
        Some("int") => "Focus interrupt",
        Some("focus") => "Set focus",
        Some("atk") => "Attack + spell",
        Some("petatk") => "Pet attack + spell",
        Some("seq") => "Sequence",
        Some("form") => "Leave form + spell",
        Some("trink") => "Trinket + spell",
        Some("mo") => "Mouseover heal",
        _ => "Preset",
    }
}

fn code(value: &Value) -> Text<'static> {
    text(clean(value, 255, true))
        .font(iced::Font::MONOSPACE)
        .size(16)
}

fn grid(cells: Vec<Pane<'static>>, width: usize) -> Pane<'static> {
    let mut rows = column![].spacing(5);
    let mut cells = cells.into_iter().peekable();
    while cells.peek().is_some() {
        let mut line = row![].spacing(5);
        for _ in 0..width {
            line = line.push(
                cells
                    .next()
                    .unwrap_or_else(|| iced::widget::Space::with_width(Fill).into()),
            );
        }
        rows = rows.push(line);
    }
    rows.into()
}

impl View<'_> {
    fn control(
        &self,
        face: impl Into<Pane<'static>>,
        focused: bool,
        op: Action,
        allowed: bool,
    ) -> Pane<'static> {
        self.command(cursor_action(face, focused), op, allowed)
    }

    fn command(
        &self,
        button: Button<'static, Message>,
        op: Action,
        allowed: bool,
    ) -> Pane<'static> {
        let button = button.width(Fill);
        match self.capture.filter(|_| allowed) {
            Some(capture) => confirm_button(button, Message::Macro(Event::Tap(capture, op))),
            None => button.into(),
        }
    }

    fn button(&self, label: impl Into<String>, op: Action, focused: bool) -> Pane<'static> {
        self.control(
            text(label.into()).size(15).center().width(Fill),
            focused,
            op,
            true,
        )
    }

    fn active_button(&self, label: impl Into<String>, op: Action, selected: bool) -> Pane<'static> {
        let face = text(label.into()).size(15).center().width(Fill);
        self.command(action(face, selected), op, true)
    }

    fn face(&self, item: &Value, label: String) -> Pane<'static> {
        row![]
            .push_maybe(self.art.icon(icon_id(&item["i"])).map(|i| image_at(i, 28)))
            .push(text(label).size(15).width(Fill))
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .into()
    }

    fn pages(&self, doc: &Value) -> Option<Pane<'static>> {
        let pages = number(&doc["pages"], 2, 1000)?;
        let page = number(&doc["page"], 1, pages)?;
        Some(
            row![
                self.control(text("Previous"), false, Action::Previous, page > 1),
                text(format!("{page} / {pages}")).size(15),
                self.control(text("Next"), false, Action::Next, page < pages)
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .into(),
        )
    }

    fn slots(&self) -> Pane<'static> {
        let m = self.m;
        let tab = |key: &str, label: &str, op| {
            let counts = &m["cnt"][key];
            let label = match count(&counts["n"]).zip(count(&counts["max"])) {
                Some((n, max)) => format!("{label}   {n} / {max}"),
                None => label.into(),
            };
            self.active_button(label, op, m["tab"] == key)
        };
        let cells = list(&m["cells"], 24)
            .enumerate()
            .map(|(i, c)| {
                let label = if flag(&c["plus"]) {
                    "+ New".into()
                } else {
                    word(&c["n"])
                };
                let mut content = column![self.face(c, label)];
                if flag(&c["lk"]) {
                    content = content.push(note(tr("Locked")));
                }
                if flag(&c["ws"]) {
                    content = content.push(text(tr("Not saved")).size(14).color(GOLD));
                }
                self.control(
                    content,
                    m["cur"] == i as u64,
                    Action::Pick(i as u32),
                    !flag(&c["lk"]),
                )
            })
            .collect();
        let mac = &m["mac"];
        let mut preview = column![heading(word(&mac["n"])).size(20)].spacing(6);
        for line in list(&mac["lines"], 256) {
            preview = preview.push(code(line));
        }
        column![
            row![
                tab("g", tr("General"), Action::General),
                tab(
                    "c",
                    &or(word(&m["me"]), || tr("Character").into()),
                    Action::Character
                )
            ]
            .spacing(6),
            grid(cells, 6),
        ]
        .push_maybe(self.pages(m))
        .push_maybe(mac.is_object().then(|| panel(preview)))
        .spacing(7)
        .into()
    }

    fn tiles(&self, editing: bool) -> Pane<'static> {
        let m = self.m;
        let cells = list(&m["tiles"], 8)
            .enumerate()
            .map(|(i, t)| {
                let selected = if editing {
                    m["ef"] == format!("t{}", i + 1)
                } else {
                    m["pcur"] == (i + 1) as u64
                };
                self.button(
                    tr(preset(&t["k"])),
                    Action::Pick(i as u32 + if editing { 2 } else { 0 }),
                    selected,
                )
            })
            .collect();
        grid(cells, 4)
    }

    fn lines(&self) -> Pane<'static> {
        let m = self.m;
        let moving = m["mode"] == "move";
        let mac = &m["mac"];
        let mut lines = column![].spacing(6);
        if !moving {
            lines = lines.push(
                row![
                    self.control(
                        self.face(mac, word(&mac["n"])),
                        m["ef"] == "name",
                        Action::Pick(0),
                        self.writable
                    ),
                    self.control(
                        text("Icon"),
                        m["ef"] == "icon",
                        Action::Pick(1),
                        self.writable
                    ),
                ]
                .spacing(6),
            );
            if m["tiles"].is_array() {
                lines = lines.push(self.tiles(true));
            }
        } else {
            lines = lines.push(note(self.display.command_label(
                controller::Face::B,
                "Select where to drop the line. {button} cancels.",
            )));
        }
        for (i, line) in list(&mac["lines"], 256).enumerate() {
            let slot = i as u32 + 2;
            let tip = tooltip(m, i);
            let locked = line.as_str().is_none_or(|l| l.contains('|'))
                || list(&mac["lock"], 19).any(|x| x == (i + 1) as u64)
                || i >= 19;
            let selected = if moving {
                m["mv"]["at"] == (i + 1) as u64
            } else {
                m["efc"] == slot
            };
            let mut face = column![].spacing(3);
            if tip {
                face = face.push(note("Tooltip spell"));
            }
            face = face.push(code(line));
            if m["dr"]["n"] == (i + 1) as u64 && m["ws"].is_object() {
                face = face.push(text(tr("Not saved")).size(14).color(GOLD));
            }
            let mut controls = row![
                note((i + 1).to_string()).width(22),
                self.control(
                    face,
                    selected,
                    Action::Pick(slot),
                    !locked && (!moving || (!tip && self.writable))
                )
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center);
            if locked {
                controls = controls.push(note(tr("Locked")));
            } else if !moving && self.writable {
                if !tip {
                    controls = controls.push(
                        container(self.button(tr("Move"), Action::Move(slot), false)).width(77),
                    );
                }
                controls = controls.push(
                    container(self.button(tr("Remove"), Action::Remove(slot), false)).width(90),
                );
            }
            lines = lines.push(controls);
        }
        if !moving {
            let add = if m["dr"]["at"].is_number() && m["ws"].is_object() {
                "+ Line · Not saved"
            } else {
                "+ Line"
            };
            lines = lines.push(
                row![
                    self.button(add, Action::Pick(21), m["ef"] == "add"),
                    self.button(tr("More"), Action::Pick(22), m["ef"] == "more")
                ]
                .spacing(6),
            );
        }
        lines.into()
    }

    fn picker(&self, pop: &Value) -> Pane<'static> {
        let kind = pop["k"].as_str().unwrap_or_default();
        let title = match kind {
            "cmd" => "Action",
            "arg" if pop["forc"] == "tip" => "Tooltip spell",
            "arg" => "Spell or item",
            "on" => "On",
            "if" => "If",
            "rank" => "Rank",
            "case" => "Add a case",
            "seq" => "Sequence",
            "reset" => "Reset",
            "icon" => "Icon",
            _ => "More",
        };
        let mut contents = column![heading(tr(title)).size(21)].spacing(7);
        if kind == "arg" {
            let mut tabs = row![].spacing(5);
            for (i, t) in list(&pop["tabs"], 5).enumerate() {
                let title = match t.as_str() {
                    Some("pet") => "Pet",
                    Some("gen") => "General",
                    Some("it") => "Items",
                    Some("sl") => "Slots",
                    _ => "Spells",
                };
                tabs = tabs.push(self.active_button(
                    tr(title),
                    Action::Pick(i as u32),
                    pop["tab"] == *t,
                ));
            }
            contents = contents.push(tabs).push(self.button(
                joined([tr("Search").into(), word(&pop["q"])]),
                Action::Pick(5),
                pop["cur"] == "q",
            ));
            if pop["forc"] == "tip" && self.m["b"]["t"] == "#showtooltip" {
                contents = contents.push(note(self.display.command_label(
                    controller::Face::B,
                    "Press {button} to keep the automatic tooltip.",
                )));
            }
        }
        let base = if kind == "arg" { 6 } else { 0 };
        let cells = list(&pop["rows"], 24 - base)
            .enumerate()
            .map(|(i, r)| {
                let label = option(kind, r);
                let focused = pop["cur"] == format!("r{}", i + 1);
                let selected = r["on"] == true || r["s"] == 1;
                let allowed = !label.is_empty()
                    && !flag(&r["off"])
                    && pop["base"] == base as u64
                    && (!matches!(kind, "icon") || self.writable)
                    && (r["o"] != "del" || self.writable);
                self.command(
                    focus::highlight(action(self.face(r, label), selected), focused),
                    Action::Pick((base + i) as u32),
                    allowed,
                )
            })
            .collect();
        let width = number(&pop["cols"], 1, 6).unwrap_or(1) as usize;
        contents = contents
            .push(grid(cells, width))
            .push_maybe(self.pages(pop));
        if matches!(kind, "if" | "seq") {
            contents = contents.push(self.button("Clear selected", Action::Reset, false));
        }
        contents.into()
    }

    fn builder(&self) -> Pane<'static> {
        let b = &self.m["b"];
        let mut lines = column![panel(code(&b["t"]))].spacing(6);
        if let Some(h) = b["h"].as_str() {
            lines = lines.push(text(tr(reason(h))).size(16).color(GOLD));
        }
        for w in list(&b["w"], 4) {
            lines = lines.push(note(match w.as_str() {
                Some("book") => "Not in book",
                Some("bags") => "Not in bags or worn",
                _ => "No else",
            }));
        }
        for keys in list(&b["rows"], 8) {
            let mut line = row![].spacing(6);
            for key in list(keys, 4).filter_map(Value::as_str) {
                let Some(slot) = number(&b["ch"][key], 0, 23) else {
                    continue;
                };
                let label = match key {
                    "cmd" => or(word(&b["cn"]), || {
                        command(b["c"].as_str().unwrap_or_default()).into()
                    }),
                    "arg" if b["c"] == "tip" => format!(
                        "Tooltip spell · {}",
                        or(word(&b["a"]["n"]), || tr("Auto").into())
                    ),
                    "arg" => or(word(&b["a"]["n"]), || "Choose spell or item".into()),
                    "rank" => joined(["Rank".into(), word(&b["a"]["sub"])]),
                    "keep" => if flag(&b["a"]["bang"]) {
                        "Keep on ✓"
                    } else {
                        "Keep on"
                    }
                    .into(),
                    "reset" => joined(["Reset".into(), word(&b["rs"])]),
                    "add" => "+ Case".into(),
                    "more" => tr("More").into(),
                    "done" => tr("Done").into(),
                    _ => {
                        let [b'c', i @ b'1'..=b'4', part] = *key.as_bytes() else {
                            continue;
                        };
                        let c = &b["cs"][(i - b'1') as usize];
                        match part {
                            b'u' => format!(
                                "{} · {}",
                                if i == b'1' { "On" } else { "Else on" },
                                or(word(&c["u"]), || "Target".into())
                            ),
                            b'f' => joined([
                                "If".into(),
                                list(&c["f"], 12).map(word).collect::<Vec<_>>().join(", "),
                            ]),
                            _ => word(&c["a"]["n"]),
                        }
                    }
                };
                let op = if key == "done" {
                    Action::Done
                } else {
                    Action::Pick(slot as u32)
                };
                line = line.push(self.control(
                    text(label).size(16).center().width(Fill),
                    b["cur"] == key,
                    op,
                    key != "done" || self.writable,
                ));
            }
            lines = lines.push(line);
        }
        if b["ym"] != true && b["cur"].is_string() {
            let label = if b["cur"].as_str().is_some_and(|key| key.starts_with('c')) {
                "Remove case"
            } else {
                "Reset selected"
            };
            lines = lines.push(self.button(label, Action::Reset, false));
        }
        lines.into()
    }

    fn content(&self) -> Pane<'static> {
        let m = self.m;
        if !m.is_object() {
            return note(tr("Waiting for this room's data from WoW.")).into();
        }
        if flag(&m["off"]) {
            return note(tr("Macros are disabled in WoW.")).into();
        }
        if !flag(&m["ready"]) {
            return note(tr("WoW has not loaded the macros yet.")).into();
        }
        if let Some(ask) = confirmation(m) {
            let prompt = match ask {
                "Remove" => format!(
                    "Remove line {}?",
                    m["rem"].as_u64().or(m["b"]["ln"].as_u64()).unwrap_or(1)
                ),
                "Replace" => format!("Replace {} with this preset?", word(&m["mac"]["n"])),
                _ => format!("Delete {}?", word(&m["mac"]["n"])),
            };
            let preview = if ask == "Replace" {
                code(&m["ps"]["t"])
            } else {
                let body = list(&m["mac"]["lines"], 256)
                    .map(|l| clean(l, 255, true))
                    .collect::<Vec<_>>()
                    .join("\n");
                text(body).font(iced::Font::MONOSPACE).size(16)
            };
            return column![
                heading(prompt),
                preview,
                row![
                    self.active_button("Cancel", Action::Back, true),
                    self.control(text(tr(ask)), false, Action::Confirm, self.writable)
                ]
                .spacing(8)
            ]
            .spacing(10)
            .into();
        }
        if m["b"]["pop"].is_object() {
            return self.picker(&m["b"]["pop"]);
        }
        if m["pop"].is_object() {
            return self.picker(&m["pop"]);
        }
        match m["mode"].as_str() {
            Some("edit" | "move") => self.lines(),
            Some("build") => self.builder(),
            Some("pre") => self.tiles(false),
            Some("ps") => {
                let p = &m["ps"];
                let mut preview = column![heading(tr(preset(&p["k"]))), code(&p["t"])].spacing(6);
                for (i, pick) in list(&p["picks"], 3).enumerate() {
                    preview = preview.push(self.button(
                        or(word(&pick["n"]), || "Pick spell".into()),
                        Action::Pick(i as u32),
                        p["cur"] == format!("p{}", i + 1),
                    ));
                }
                preview
                    .push(self.control(
                        text(tr("Done")),
                        p["cur"] == "done",
                        Action::Done,
                        self.writable,
                    ))
                    .into()
            }
            Some("bind") => note(self.display.command_label(
                controller::Face::B,
                "Choose a binding in WoW. Press {button} to go back.",
            ))
            .into(),
            _ => self.slots(),
        }
    }

    fn keyboard<'a>(&self, field: &'a Field) -> Pane<'a> {
        let k = &self.m["kbd"];
        let label = match k["name"].as_str() {
            Some("macnew") => "New",
            Some("macname" | "macunit") => "Name",
            Some("macsearch") => "Search",
            _ => "Line",
        };
        let max = number(&k["max"], 1, 255).unwrap_or(0);
        let draft = field.text();
        let invalid = draft.len() > max as usize
            || draft.chars().any(|c| c == '|' || c.is_control())
            || (draft.trim().is_empty() && k["name"] != "macsearch");
        let id = field.id;
        let mut editor = text_editor(&field.draft)
            .font(iced::Font::MONOSPACE)
            .size(16)
            .height(68);
        let mut done: Pane<'_> = action(text(tr("Done")), false).into();
        if let Some(capture) = self.capture {
            editor = editor.on_action(move |edit| Message::Macro(Event::Edit(id, edit)));
            if !invalid && (self.writable || k["name"] == "macsearch" || k["name"] == "macunit") {
                done = confirm_button(
                    action(text(tr("Done")), false),
                    Message::Macro(Event::Save(capture, id)),
                );
            }
        }
        let status = if invalid {
            "Enter one line without |, within the byte limit."
        } else if draft != k["text"] {
            tr("Not saved")
        } else {
            ""
        };
        column![
            editor,
            row![
                note(format!("{} / {max} bytes", draft.len())),
                text(status).size(15).color(GOLD).width(Fill),
                done
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center),
            field
                .board
                .view(label, "", keyboard::Layout::Chat, move |key| {
                    Message::Macro(
                        if key == keyboard::Message::Close
                            && let Some(capture) = self.capture
                        {
                            Event::Tap(capture, Action::Back)
                        } else {
                            Event::Key(id, key)
                        },
                    )
                })
        ]
        .spacing(6)
        .into()
    }
}

pub(super) fn view<'a>(
    m: &Value,
    state: &'a State,
    art: &Art,
    controls: Option<&InputControls>,
    display: controller::Display,
) -> Pane<'a> {
    let capture = controls.and_then(|c| c.macro_capture(m));
    let v = View {
        m,
        art,
        capture,
        display,
        writable: !flag(&m["cb"]) && !flag(&m["win"]) && !flag(&m["mac"]["lk"]),
    };
    let mut header = row![heading(tr("Macros")).size(24)]
        .spacing(12)
        .align_y(iced::Alignment::Center);
    if m["mode"] != "grid" && m["mode"] != "kbd" {
        header = header.push(text(word(&m["mac"]["n"])).size(17));
        if let Some(n) = count(&m["b"]["len"])
            .or(count(&m["ps"]["len"]))
            .or(count(&m["mac"]["len"]))
        {
            header = header.push(note(format!("{n}/255")));
        }
    }
    header = header.push(
        text(feedback(
            m,
            controls,
            display.command_badge(controller::Face::B).symbol,
        ))
        .size(15)
        .width(Fill)
        .color(GOLD),
    );
    let mut body = column![header].spacing(5);
    if flag(&m["win"]) && flag(&m["wxa"]) {
        body = body.push(v.button("Close WoW macro window", Action::CloseWindow, false));
    }
    let status = match controls {
        None => "Inspect only. Start WoW with Respec to edit macros.",
        Some(c) if !c.book_status().is_empty() => c.book_status(),
        _ if flag(&m["norow"]) => "No pad row",
        _ if capture.is_none() => "Waiting for WoW to confirm the macro controls.",
        _ => "",
    };
    if !status.is_empty() {
        body = body.push(note(status));
    }
    if count(&m["tw"]).is_some_and(|n| n > 0) {
        body = body.push(note(
            "Duplicate name. The bar uses the first macro with this name.",
        ));
    }
    let content = if let Some(field) = &state.field {
        v.keyboard(field)
    } else {
        v.content()
    };
    body.push(pane_scroll(content)).height(Fill).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn previous_save_does_not_mask_a_prompt_refusal_or_waiting_draft() {
        let mut m = json!({"sv":true,"mode":"edit","mac":{"n":"Bolt"}});
        assert_eq!(feedback(&m, None, "B"), tr("Saved"));
        m["rem"] = json!(2);
        assert!(feedback(&m, None, "B").is_empty());
        m["rem"] = Value::Null;
        m["ws"] = json!({"n":"Bolt","l":1,"why":"combat"});
        let draft = feedback(&m, None, "B");
        assert!(draft.contains("Line 1") && draft.contains("Not saved") && !draft.contains("Bolt"));
        m["note"] = json!("changed");
        assert!(feedback(&m, None, "B").contains("changed"));
    }
}

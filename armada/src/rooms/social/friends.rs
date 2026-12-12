use super::*;
use iced::widget::{Space, column};
use iced::{Alignment::Center, Border};

const ROWS: usize = 5;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Layout {
    #[default]
    Overview,
    Details,
}

impl Layout {
    fn columns(self) -> usize {
        match self {
            Self::Overview => 3,
            Self::Details => 2,
        }
    }

    pub(super) fn other(self) -> Self {
        match self {
            Self::Overview => Self::Details,
            Self::Details => Self::Overview,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Menu {
    Social,
    Filters,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Scope {
    #[default]
    All,
    Online,
    Party,
    Favorites,
    Nearby,
    Offline,
}

impl Scope {
    fn label(self) -> &'static str {
        tr(match self {
            Self::All => "All friends",
            Self::Online => "Online",
            Self::Party => "In party",
            Self::Favorites => "Favorites",
            Self::Nearby => "Nearby",
            Self::Offline => "Offline",
        })
    }

    pub(super) fn predicate(self, doc: &Value) -> impl Fn(&Member<'_>) -> bool {
        let group = || Tab::Group.rows(&doc["group"]);
        let party = (self == Self::Party).then(|| {
            group()
                .filter_map(|r| r.data["n"].as_str())
                .collect::<std::collections::HashSet<_>>()
        });
        let here = (self == Self::Nearby)
            .then(|| {
                or(zone(&doc["me"]), || {
                    group()
                        .find(|r| flag(&r.data["me"]))
                        .map(|r| zone(r.data))
                        .unwrap_or_default()
                })
            })
            .filter(|z| !z.is_empty());
        move |friend| match self {
            Self::All => true,
            Self::Online => flag(&friend.data["on"]),
            Self::Offline => friend.data["on"] == false,
            Self::Favorites => flag(&friend.data["fav"]),
            Self::Party => party.as_ref().is_some_and(|names| {
                friend
                    .id
                    .character()
                    .is_some_and(|name| names.contains(name))
            }),
            Self::Nearby => {
                flag(&friend.data["on"]) && here.as_ref().is_some_and(|z| zone(friend.data) == *z)
            }
        }
    }
}

fn step(press: PadPress, index: usize, len: usize, columns: usize) -> usize {
    use PadButton::*;
    use PadPress::*;
    let size = columns * ROWS;
    let base = index / size * size;
    let end = (base + size).min(len);
    match press {
        Navigate(Left) if index % columns > 0 => index - 1,
        Navigate(Right) if index % columns + 1 < columns && index + 1 < end => index + 1,
        Navigate(Up) if index >= base + columns => index - columns,
        Navigate(Down) if index + columns < end => index + columns,
        TriggerLeft if base > 0 => index - size,
        TriggerRight if end < len => (index + size).min(len - 1),
        _ => index,
    }
}

fn selection(r: &Member<'_>) -> Selection {
    Selection {
        tab: Tab::Friends,
        id: r.id.clone(),
    }
}

impl State {
    pub(crate) fn commands(&self) -> crate::companion::Commands {
        use crate::companion::Commands;
        if self.tab != Tab::Friends || self.selected.is_some() || self.confirm.is_some() {
            return Commands::new("Select", "Back", "", "");
        }
        match self.menu.as_ref().map(|(menu, _)| *menu) {
            Some(Menu::Filters) => Commands::new(
                "Show",
                "Back",
                "Show all",
                if self.layout == Layout::Details {
                    "Overview"
                } else {
                    "Details"
                },
            ),
            Some(Menu::Social) => Commands::new("Open", "Back", "", ""),
            None => Commands::new(
                "Profile",
                if self.friends.scope == Scope::All {
                    "Home"
                } else {
                    "Back"
                },
                "Social",
                "Filter",
            ),
        }
    }

    fn cursor(&self, rows: &[Member<'_>]) -> usize {
        rows.iter()
            .position(|r| matches!(&self.focus, Some(Event::Select(sel)) if sel.id == r.id))
            .unwrap_or_default()
    }

    pub(super) fn open_menu(&mut self, menu: Menu, doc: &Value) {
        let rows = self.members(doc);
        self.focus = rows
            .get(self.cursor(&rows))
            .map(|r| Event::Select(selection(r)));
        let event = match menu {
            Menu::Social => Event::Tab(Tab::Friends),
            Menu::Filters => Event::Show(self.friends.scope),
        };
        self.menu = Some((menu, event));
    }

    fn options(&self, menu: Menu, doc: &Value) -> Vec<(Event, String, String)> {
        if menu == Menu::Social {
            return self
                .header(doc)
                .into_iter()
                .filter_map(|event| {
                    let Event::Tab(tab) = event else {
                        return None;
                    };
                    Some((event, tab_caption(tab, doc), String::new()))
                })
                .collect();
        }

        let rows: Vec<_> = Tab::Friends.rows(&doc["friends"]).collect();
        let mut options = Vec::new();
        for scope in [
            Scope::All,
            Scope::Online,
            Scope::Party,
            Scope::Favorites,
            Scope::Nearby,
            Scope::Offline,
        ] {
            let matches = scope.predicate(doc);
            let n = rows.iter().filter(|r| matches(r)).count();
            if n > 0 || scope == Scope::All || self.friends.scope == scope {
                options.push((Event::Show(scope), scope.label().into(), n.to_string()));
            }
        }
        options.push((
            Event::Sort,
            tr("Sort").into(),
            match self.friends.sort {
                Sort::Default => tr("Online first"),
                sort => sort.label(),
            }
            .into(),
        ));
        let layout = match self.layout.other() {
            Layout::Overview => tr("Overview"),
            Layout::Details => tr("Details"),
        };
        options.push((Event::Layout, layout.into(), "Y".into()));
        options
    }

    pub(super) fn navigate_friends(
        &mut self,
        press: PadPress,
        doc: &Value,
        controls: Option<&InputControls>,
    ) -> Option<Event> {
        use PadButton::*;
        use PadPress::*;
        if self.selected.is_some() {
            let mut buttons = vec![Event::Back];
            buttons.extend(
                self.buttons(doc, controls)
                    .into_iter()
                    .filter_map(|(_, event)| event),
            );
            let index = buttons
                .iter()
                .position(|e| Some(e) == self.focus.as_ref())
                .unwrap_or(0);
            let next = match press {
                Navigate(Accept) => return Some(buttons[index].clone()),
                Navigate(Right | Down) => (index + 1) % buttons.len(),
                Navigate(Left | Up) => (index + buttons.len() - 1) % buttons.len(),
                FaceLeft if buttons.len() > 1 => 1,
                _ => return None,
            };
            self.focus = Some(buttons[next].clone());
        } else if let Some((menu, active)) = &self.menu {
            let options = self.options(*menu, doc);
            let index = options.iter().position(|(e, ..)| e == active).unwrap_or(0);
            match press {
                Navigate(Accept) => return Some(options[index].0.clone()),
                FaceLeft if *menu == Menu::Filters => return Some(Event::Show(Scope::All)),
                FaceTop if *menu == Menu::Filters => return Some(Event::Layout),
                Navigate(Left | Right | Up | Down) => {
                    let next = step(press, index, options.len(), 2);
                    self.menu = Some((*menu, options[next].0.clone()));
                }
                _ => {}
            }
        } else {
            match press {
                FaceLeft => self.open_menu(Menu::Social, doc),
                FaceTop => self.open_menu(Menu::Filters, doc),
                Navigate(_) | TriggerLeft | TriggerRight => {
                    let rows = self.members(doc);
                    let index = self.cursor(&rows);
                    let next = step(press, index, rows.len(), self.layout.columns());
                    if let Some(r) = rows.get(next) {
                        let event = Event::Select(selection(r));
                        if press == Navigate(Accept) {
                            return Some(event);
                        }
                        self.focus = Some(event);
                    }
                }
                _ => {}
            }
        }
        None
    }

    pub(super) fn friends_view(
        &self,
        doc: &Value,
        art: &Art,
        controls: Option<&InputControls>,
    ) -> Pane<'static> {
        if let Some((menu, active)) = &self.menu {
            return self.menu_view(*menu, active, doc);
        }

        let mut page = column![].height(Fill);
        if flag(&doc["me"]["lock"]) {
            page = page.push(note(tr("WoW reports a chat messaging lockdown.")));
        }
        if let Some(sel) = &self.selected
            && let Some(friend) = sel.row(&doc["friends"])
        {
            let top = row![
                token(&friend, art),
                heading(tr("Profile")).size(22).width(Fill),
                tab(
                    tr("Back"),
                    self.confirm.is_none()
                        && !matches!(self.focus, Some(Event::Act(..) | Event::Whisper(_))),
                    Message::Social(Event::Back)
                ),
            ]
            .spacing(10)
            .align_y(Center);
            return surface(
                page.push(top)
                    .push(pane_scroll(self.card(doc, controls)))
                    .spacing(12),
                Surface::Detail,
            )
            .into();
        }

        let rows = self.members(doc);
        let cols = self.layout.columns();
        let index = self.cursor(&rows);
        let size = cols * ROWS;
        let base = index / size * size;
        let end = (base + size).min(rows.len());
        if rows.is_empty() {
            let message = if self.friends.scope != Scope::All
                && Tab::Friends.rows(&doc["friends"]).next().is_some()
            {
                tr("No matching friends")
            } else {
                empty(Tab::Friends, &doc["friends"])
            };
            page = page.push(container(note(message)).center(Fill));
        } else {
            for y in 0..ROWS {
                let mut line = row![].width(Fill).height(Fill);
                for x in 0..cols {
                    let i = base + y * cols + x;
                    if let Some(r) = rows.get(i) {
                        let chosen = i == index;
                        let event = if chosen {
                            Event::Select(selection(r))
                        } else {
                            Event::Focus(selection(r))
                        };
                        line = line.push(tile(cell(r, art, self.layout), chosen, event));
                    } else {
                        line = line.push(Space::with_width(Fill));
                    }
                }
                page = page.push(line);
            }
        }
        let range = if rows.is_empty() {
            String::new()
        } else {
            tr_format(
                "{first}–{last} of {total}",
                &[
                    ("first", &(base + 1)),
                    ("last", &end),
                    ("total", &rows.len()),
                ],
            )
        };
        let turn = |press| -> Pane<'static> {
            let next = step(press, index, rows.len(), cols);
            let right = press == PadPress::TriggerRight;
            let key = text(if right { "›  RT" } else { "LT  ‹" }).size(16);
            let direction = if right {
                iced::Alignment::End
            } else {
                iced::Alignment::Start
            };
            if next == index {
                return container(key.color(MUTED))
                    .width(Fill)
                    .align_x(direction)
                    .padding(10)
                    .into();
            }
            let first = next / size * size;
            let last = (first + size).min(rows.len()) - 1;
            let mut names = title(&rows[first].id).to_owned();
            if first != last {
                names.push('–');
                names.push_str(title(&rows[last].id));
            }
            let names = text(names)
                .size(14)
                .width(Fill)
                .align_x(direction)
                .wrapping(text::Wrapping::None);
            let face = if right {
                row![names, key]
            } else {
                row![key, names]
            };
            confirm_button(
                button(face.align_y(Center).spacing(6))
                    .width(Fill)
                    .padding(10)
                    .clip(true)
                    .style(button::text),
                Message::Social(Event::Focus(selection(&rows[next]))),
            )
        };
        let filter = row![
            text(self.friends.scope.label()).size(17).color(INK),
            text("▾")
                .shaping(text::Shaping::Advanced)
                .size(16)
                .color(GOLD),
            text(range).size(15)
        ]
        .spacing(10)
        .align_y(Center);
        let nav = row![
            turn(PadPress::TriggerLeft),
            press(
                button(filter).style(button::text).padding(10),
                Message::Social(Event::Menu(Menu::Filters))
            ),
            turn(PadPress::TriggerRight),
        ]
        .align_y(Center)
        .height(56)
        .spacing(8);
        page.push(nav).into()
    }

    fn menu_view(&self, menu: Menu, active: &Event, doc: &Value) -> Pane<'static> {
        let title = match menu {
            Menu::Social => tr("Social"),
            Menu::Filters => tr("Filter friends"),
        };
        let top = row![
            heading(title).width(Fill),
            tab(tr("Back"), false, Message::Social(Event::Back))
        ]
        .align_y(Center);
        let mut page = column![top].height(Fill).spacing(6);
        let options = self.options(menu, doc);
        for pair in options.chunks(2) {
            let mut line = row![].width(Fill).height(Fill);
            for (event, label, meta) in pair {
                let content = row![
                    text(label.clone()).size(20).font(skin::BOOK).width(Fill),
                    text(meta.clone()).size(16).color(MUTED),
                ]
                .align_y(Center);
                line = line.push(tile(content, event == active, event.clone()));
            }
            if pair.len() == 1 {
                line = line.push(Space::with_width(Fill));
            }
            page = page.push(line);
        }
        page.into()
    }
}

fn tile(content: Row<'static, Message>, selected: bool, event: Event) -> Pane<'static> {
    let button = button(container(content).center_y(Fill).width(Fill))
        .width(Fill)
        .height(Fill)
        .padding([2, 11])
        .clip(true)
        .style(move |theme, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let colors = skin::colors(theme);
            let (start, end, edge) = if selected && skin::is_classic(theme) {
                (color("#803f20"), color("#422115"), color("#ffd58a"))
            } else if selected || hovered {
                (colors.selected, colors.panel, colors.focus)
            } else {
                (
                    colors.ink.scale_alpha(0.21),
                    colors.panel.scale_alpha(0.22),
                    colors.edge.scale_alpha(0.34),
                )
            };
            button::Style {
                background: Some(
                    iced::gradient::Linear::new(iced::Radians(1.9))
                        .add_stop(0., start)
                        .add_stop(1., end)
                        .into(),
                ),
                text_color: colors.text,
                border: Border {
                    width: if selected { 2. } else { 0.5 },
                    color: edge,
                    ..Border::default()
                },
                ..button::Style::default()
            }
        });
    confirm_button(button, Message::Social(event))
}

fn tint(data: &Value) -> Color {
    if data["on"] == false {
        return color("#b6aca0");
    }
    match data["cls"].as_str() {
        Some("PRIEST") => color("#fff8e7"),
        Some("WARRIOR") => color("#e4b487"),
        Some("MAGE") => color("#83d8ff"),
        Some("ROGUE") => color("#ffec7b"),
        Some("HUNTER") => color("#b7df83"),
        Some("DRUID") => color("#ff9852"),
        Some("WARLOCK") => color("#baa4ff"),
        Some("PALADIN") => color("#ffaec7"),
        Some("SHAMAN") => color("#70aaff"),
        _ => INK,
    }
}

fn token(friend: &Member<'_>, art: &Art) -> Pane<'static> {
    let data = friend.data;
    let edge = tint(data);
    let face: Pane<'_> = if let Some(icon) = class_icon(art, data) {
        image_at(icon, 44)
            .opacity(if data["on"] == false {
                0.5_f32
            } else {
                1.0_f32
            })
            .into()
    } else {
        text(title(&friend.id).chars().take(1).collect::<String>())
            .size(22)
            .font(skin::BOOK)
            .color(edge)
            .into()
    };
    let portrait = container(face).center(47).style(move |_| {
        container::Style::default()
            .background(skin::INK)
            .border(Border {
                width: 1.,
                color: edge.scale_alpha(0.72),
                radius: 8.into(),
            })
    });
    let (status, mark) = match presence(data) {
        Some(Presence::Offline) => (color("#878686"), (7, 7)),
        Some(Presence::Busy) => (color("#ff665a"), (7, 3)),
        Some(Presence::Away) => (color("#ffc35f"), (7, 2)),
        Some(Presence::Online) => (color("#7eec72"), (0, 0)),
        None => return portrait.into(),
    };
    let center = container(Space::new(mark.0, mark.1)).style(|_| {
        container::Style::default()
            .background(skin::INK)
            .border(iced::border::rounded(4))
    });
    let dot = container(center).center(16).style(move |_| {
        container::Style::default()
            .background(status)
            .border(Border {
                width: 2.,
                color: skin::INK,
                radius: 8.into(),
            })
    });
    stack![
        portrait,
        container(dot).align_right(Fill).align_bottom(Fill)
    ]
    .into()
}

fn subtitle(data: &Value, layout: Layout) -> String {
    let status = match presence(data) {
        Some(Presence::Offline) => last_online(data)
            .map(ago)
            .unwrap_or_else(|| tr("Offline").into()),
        state => or(zone(data), || {
            state.map(Presence::label).unwrap_or_default().into()
        }),
    };
    match layout {
        Layout::Overview => status,
        Layout::Details => joined([records::member_bits(data), status]),
    }
}

fn cell(friend: &Member<'_>, art: &Art, layout: Layout) -> Row<'static, Message> {
    let data = friend.data;
    let name = text(title(&friend.id).to_owned())
        .font(skin::BOOK)
        .size(20)
        .color(tint(data))
        .shaping(text::Shaping::Advanced)
        .wrapping(text::Wrapping::None);
    let name = row![name.width(Fill)].push_maybe(flag(&data["fav"]).then(|| {
        text("★")
            .shaping(text::Shaping::Advanced)
            .size(16)
            .color(GOLD)
    }));
    let secondary = text(subtitle(data, layout))
        .size(14)
        .color(if data["on"] == false { MUTED } else { INK })
        .wrapping(text::Wrapping::None);
    let words = column![name, secondary].width(Fill).clip(true);
    row![token(friend, art), words].spacing(10).align_y(Center)
}

#[cfg(test)]
mod tests {
    use super::*;
    use PadButton::*;
    use PadPress::*;
    use serde_json::json;

    fn drive(state: &mut State, doc: &Value, presses: &[PadPress]) {
        for &press in presses {
            if let Some(event) = state.navigate_friends(press, doc, None) {
                let _ = state.update(event, doc, None);
            }
        }
    }

    #[test]
    fn dpad_stays_in_the_rectangle_and_triggers_preserve_the_cell_until_the_last_page() {
        let list: Vec<_> = (0..32).map(|i| json!({"n":format!("P{i:02}")})).collect();
        let doc = json!({"friends":{"list":list}});
        let mut state = State::default();
        let mut check = |presses: &[PadPress], expected: &str| {
            drive(&mut state, &doc, presses);
            let selected = state.navigate_friends(Navigate(Accept), &doc, None);
            assert_eq!(
                selected,
                Some(Event::Select(Selection {
                    tab: Tab::Friends,
                    id: Id::Player(expected.into())
                }))
            );
        };
        check(&[Navigate(Left), Navigate(Up), TriggerLeft], "P00");
        check(
            &[
                Navigate(Right),
                Navigate(Right),
                Navigate(Right),
                Navigate(Down),
            ],
            "P05",
        );
        check(&[TriggerRight], "P20");
        check(&[Navigate(Down); 4], "P29");
        check(&[TriggerRight, TriggerRight], "P31");
        check(&[TriggerLeft, PageLeft, PageRight], "P16");
        check(&[FaceTop, FaceTop, Navigate(Left)], "P16");
        check(&[Navigate(Right), Navigate(Right)], "P17");
        check(&[Navigate(Down), TriggerLeft], "P09");
    }

    #[test]
    fn filters_use_the_live_roster_and_drop_a_profile_when_it_no_longer_matches() {
        let mut doc = json!({
            "friends":{"bn":[{"tag":"Bee","char":"Joy","realm":"Field","on":true,"fav":true,"area":"Vale"}],
                       "list":[{"n":"Ann","on":false},{"n":"Rob","on":true,"area":"Forest"}]},
            "group":{"kind":"party","list":[{"n":"Joy-Field"},{"n":"Me","me":true,"zone":"Vale"}]}
        });
        let mut state = State::default();
        drive(
            &mut state,
            &doc,
            &[FaceTop, Navigate(Right), Navigate(Accept)],
        );
        assert_eq!(state.members(&doc).len(), 2);
        for scope in [Scope::Nearby, Scope::Favorites, Scope::Party] {
            let _ = state.update(Event::Show(scope), &doc, None);
            let rows = state.members(&doc);
            assert_eq!(rows.len(), 1);
            assert_eq!(title(&rows[0].id), "Bee");
        }
        drive(&mut state, &doc, &[Navigate(Accept), FaceLeft]);
        let Event::Whisper(sel) = state
            .navigate_friends(Navigate(Accept), &doc, None)
            .unwrap()
        else {
            panic!("Whisper should target the current character");
        };
        assert_eq!(state.whisper(&doc, &sel).as_deref(), Some("Joy-Field"));
        doc["group"]["kind"] = json!("none");
        state.sync(&doc, None);
        assert_eq!(state.whisper(&doc, &sel), None);
        assert_eq!(state.navigate_friends(Navigate(Accept), &doc, None), None);
        assert!(state.back(None));
        assert_eq!(state.members(&doc).len(), 3);
    }

    #[test]
    fn sort_and_layout_keep_the_highlighted_identity_and_social_opens_other_tabs() {
        let doc = json!({"friends":{"list":[{"n":"Bo","lvl":50},{"n":"Amy","lvl":10}]}});
        let mut state = State::default();
        drive(
            &mut state,
            &doc,
            &[
                Navigate(Right),
                FaceTop,
                Navigate(Right),
                Navigate(Accept),
                FaceTop,
            ],
        );
        assert_eq!(title(&state.members(&doc)[0].id), "Bo");
        drive(&mut state, &doc, &[Navigate(Accept)]);
        assert_eq!(state.selected.as_ref().unwrap().id, Id::Player("Bo".into()));
        assert!(state.back(None));
        drive(
            &mut state,
            &doc,
            &[FaceLeft, Navigate(Right), Navigate(Accept)],
        );
        assert_eq!(state.tab, Tab::Guild);
    }

    #[test]
    fn details_include_only_supplied_fields_and_offline_time_replaces_the_zone() {
        let data = json!({"lvl":35,"cls":"MAGE","on":true,"area":"Westfall"});
        assert_eq!(subtitle(&data, Layout::Overview), "Westfall");
        assert_eq!(
            subtitle(&data, Layout::Details),
            "Level 35 · Mage · Westfall"
        );
        assert_eq!(
            subtitle(
                &json!({"on":false,"ago":48,"zone":"Vale"}),
                Layout::Overview
            ),
            "2 days ago"
        );
        assert_eq!(subtitle(&json!({"afk":true}), Layout::Details), "Away");
        assert_eq!(subtitle(&json!({}), Layout::Details), "");
    }
}

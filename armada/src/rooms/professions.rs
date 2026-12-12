use super::*;
use iced::widget::column;

fn profession_overview<'a>(message: String, art: &Art) -> Pane<'a> {
    let card = |title: &'static str, artwork: &'static str| {
        surface_art(
            container(
                column![
                    heading(title).size(22),
                    note(tr("Visit a profession trainer in WoW."))
                ]
                .spacing(5)
                .align_x(iced::Alignment::Center),
            )
            .center_x(Fill)
            .center_y(Fill),
            Surface::Detail,
            art.kit(artwork),
        )
    };
    surface(
        column![
            card(tr("First Profession"), "prof_card"),
            card(tr("Second Profession"), "prof_card"),
            row![
                card(tr("Cooking"), "prof_small_cooking"),
                card(tr("Fishing"), "prof_small_fishing"),
                card(tr("First Aid"), "prof_small_firstaid"),
            ]
            .spacing(4)
            .height(Fill),
            note(message),
        ]
        .spacing(4)
        .height(Fill),
        Surface::List,
    )
    .into()
}

#[derive(Clone, Debug)]
pub(crate) enum Event {
    Page(Option<u32>),
    Recipe(u32, u32),
}

#[derive(Default)]
pub(crate) struct State {
    page: Option<u32>,
    recipe: Option<u32>,
}

fn line(world: &World, id: u32) -> Option<&Value> {
    rows(&world.fields["professions"]["list"], 7)
        .find(|line| line["craft"] == true && line["id"] == id)
}

pub(crate) fn active(world: &World) -> Option<u32> {
    let overview = &world.fields["professions"];
    let id = icon_id(&overview["open"])?;
    (overview["openListed"] != false && overview["foreign"] != true && line(world, id).is_some())
        .then_some(id)
}

fn book(world: &World, id: u32) -> (&Value, bool) {
    let current = &world.fields["recipes"];
    if active(world) == Some(id) && current["id"] == id && current["foreign"] != true {
        (current, true)
    } else {
        (world.last_books.get(&id).unwrap_or(&Value::Null), false)
    }
}

fn skill(line: &Value, book: &Value, live: bool) -> String {
    let data = if (live || count(&line["rank"]).unwrap_or(0) == 0) && book["rank"].is_number() {
        book
    } else {
        line
    };
    let Some(rank) = count(&data["rank"]) else {
        return String::new();
    };
    let modifier = data["mod"]
        .as_i64()
        .filter(|&n| n != 0)
        .map(|n| format!(" ({n:+})"))
        .unwrap_or_default();
    let max = count(&data["max"])
        .map(|n| format!(" / {n}"))
        .unwrap_or_default();
    format!("{rank}{modifier}{max}")
}

fn recipe(book: &Value, id: u32) -> Option<&Value> {
    rows(&book["r"], 2000).find(|r| r["id"] == id)
}

impl State {
    pub(crate) fn enter(&mut self, world: &World) {
        self.update(Event::Page(active(world)), world);
    }

    pub(crate) fn update(&mut self, event: Event, world: &World) {
        match event {
            Event::Page(page) => {
                self.page = page.filter(|&id| line(world, id).is_some());
                self.recipe = (self.page == active(world))
                    .then(|| icon_id(&world.fields["professions"]["sel"]))
                    .flatten();
            }
            Event::Recipe(id, rid)
                if self.page == Some(id) && recipe(book(world, id).0, rid).is_some() =>
            {
                self.recipe = Some(rid);
            }
            _ => {}
        }
    }

    pub(super) fn view(&self, world: &World, art: &Art) -> Pane<'static> {
        let overview = &world.fields["professions"];
        if !overview["list"].is_array() {
            return note(tr("Waiting for this room's data from WoW.")).into();
        }
        if rows(&overview["list"], 7).next().is_none() {
            return profession_overview(tr("No professions were reported.").into(), art);
        }
        let page = self.page.and_then(|id| Some((id, line(world, id)?)));
        let mut buttons = vec![tab(
            tr("Overview"),
            page.is_none(),
            Message::Profession(Event::Page(None)),
        )];
        let mut cards = column![].spacing(6);
        for profession in rows(&overview["list"], 7) {
            let Some(id) = icon_id(&profession["id"]) else {
                continue;
            };
            let title = or(word(&profession["name"]), || format!("Profession {id}"));
            let open = Message::Profession(Event::Page(Some(id)));
            let mut card = row![]
                .spacing(12)
                .align_y(iced::Alignment::Center)
                .push_maybe(
                    art.icon(icon_id(&profession["icon"]))
                        .map(|icon| image_at(icon, 42)),
                )
                .push(heading(title.clone()).size(21))
                .push(text(skill(profession, &Value::Null, false)).color(GOLD));
            for control in rows(&profession["btn"], 2) {
                let status = match control["trk"].as_u64() {
                    Some(1) => " (on)",
                    Some(0) => " (off)",
                    _ => "",
                };
                card = card.push(note(format!("{}{status}", word(&control["n"]))));
            }
            if profession["craft"] == true {
                buttons.push(tab(title, self.page == Some(id), open.clone()));
                cards = cards.push(press(
                    action(card, active(world) == Some(id)).width(Fill),
                    open,
                ));
            } else {
                cards = cards.push(panel(card));
            }
        }
        let body = if let Some((id, profession)) = page {
            self.page_view(world, art, id, profession)
        } else {
            pane_scroll(cards).into()
        };
        column![tabs(buttons), body].spacing(8).into()
    }

    fn page_view(&self, world: &World, art: &Art, id: u32, profession: &Value) -> Pane<'static> {
        let (book, live) = book(world, id);
        let mut page = column![
            row![
                heading(word(&profession["name"])).size(22),
                text(skill(profession, book, live)).size(20).color(GOLD)
            ]
            .spacing(12)
        ]
        .spacing(6);
        if !book["r"].is_array() {
            let reason = if active(world) == Some(id) {
                "Waiting for WoW to send the open recipe book."
            } else {
                "Open a profession in WoW to receive its recipes."
            };
            return page.push(note(tr(reason))).into();
        }
        if !live {
            page = page.push(note("Last seen. Open this profession in WoW to craft."));
        }
        let mut entries = column![].spacing(3);
        for r in rows(&book["r"], 2000) {
            let Some(rid) = icon_id(&r["id"]) else {
                continue;
            };
            let face = row![]
                .spacing(6)
                .align_y(iced::Alignment::Center)
                .push_maybe(
                    art.icon(icon_id(&r["icon"]).or_else(|| icon_id(&r["out"]["icon"])))
                        .map(|h| image_at(h, 30)),
                )
                .push(
                    text(or(word(&r["name"]), || format!("Recipe {rid}")))
                        .size(16)
                        .width(Fill),
                )
                .push_maybe(
                    live.then(|| count(&r["n"]))
                        .flatten()
                        .map(|n| text(n.to_string()).color(GOLD)),
                );
            entries = entries.push(press(
                action(face, self.recipe == Some(rid)).width(Fill),
                Message::Profession(Event::Recipe(id, rid)),
            ));
        }
        if rows(&book["r"], 2000).next().is_none() {
            entries = entries.push(note("No learned recipes reported."));
        }
        let details = if let Some(r) = self.recipe.and_then(|rid| recipe(book, rid)) {
            recipe_details(r)
        } else {
            column![note(tr("Select a recipe"))]
        };
        page.push(
            row![
                surface(pane_scroll(entries), Surface::List),
                surface(pane_scroll(details), Surface::Detail)
            ]
            .spacing(5)
            .height(Fill),
        )
        .into()
    }
}

fn recipe_details(r: &Value) -> Column<'static, Message> {
    let mut details = column![heading(word(&r["name"])).size(21)].spacing(5);
    add_text(&mut details, clean(&r["desc"], 1000, false), INK);
    add_text(&mut details, word(&r["why"]), GOLD);
    if count(&r["cd"]).is_some_and(|n| n > 0) {
        details = details.push(note(stat("Cooldown, seconds:", &r["cd"])));
    }
    for req in rows(&r["req"], 32).filter(|v| v["met"] != true) {
        details = details.push(text(format!("Requires {}", word(&req["name"]))).color(GOLD));
    }
    for item in rows(&r["reag"], 32) {
        let name = or(word(&item["name"]), || {
            format!(
                "Item {}",
                item["item"]
                    .as_u64()
                    .or_else(|| item["cur"].as_u64())
                    .unwrap_or_default()
            )
        });
        details = details.push(text(format!(
            "{} × {name}",
            count(&item["need"]).unwrap_or(1)
        )));
    }
    for tip in rows(&r["tip"], 16) {
        add_text(
            &mut details,
            joined([word(&tip["t"]), word(&tip["r"])]),
            MUTED,
        );
    }
    details
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_own_listed_crafting_pages_follow_the_game() {
        let mut world = World::default();
        world.fields = json!({"professions":{"open":165,"list":[{"id":165,"craft":true}]}});
        let mut room = State::default();
        room.enter(&world);
        assert_eq!(room.page, Some(165));
        for key in ["foreign", "openListed"] {
            world.fields["professions"][key] = json!(key == "foreign");
            room.enter(&world);
            assert_eq!(room.page, None);
            world.fields["professions"][key] = Value::Null;
        }
        world.fields["professions"]["list"][0]["craft"] = json!(false);
        assert_eq!(active(&world), None);
    }

    #[test]
    fn rank_tracks_the_live_skill_line_then_the_overview() {
        let line = json!({"rank":230,"max":300,"mod":5});
        let book = json!({"rank":194,"max":225});
        assert_eq!(skill(&line, &book, true), "194 / 225");
        assert_eq!(skill(&line, &book, false), "230 (+5) / 300");
        assert_eq!(skill(&Value::Null, &book, false), "194 / 225");
    }
}

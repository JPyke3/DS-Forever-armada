mod guide;
mod tracking;
pub(crate) use tracking::Target;
mod rail;
use rail::{Category, Filter};
mod space;
use super::*;
use crate::companion::focus::confirm_button;
use crate::input_controls::{
    InputControls, PadPress,
    professions::{Action, Intent},
};
use iced::widget::column;
pub(crate) use space::follow_space;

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
    Category(Category),
    Makeable,
    SkillUp,
    Count(u32),
    Send(Intent),
    Favorite(u32, u32, Intent),
    Recipe(u32, u32),
    Track(String, Target, bool),
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) tracker: tracking::Tracker,
    category: Option<Category>,
    filter: Filter,
    pub(super) search: search::Search,
    trip: Option<space::Trip>,
    page: Option<u32>,
    recipe: Option<u32>,
    count: u32,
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
        self.update(Event::Page(active(world)), world, None);
    }

    pub(crate) fn update(
        &mut self,
        event: Event,
        world: &World,
        controls: Option<&mut InputControls>,
    ) {
        if matches!(event, Event::Makeable | Event::SkillUp)
            && self.category == Some(Category::Guide)
        {
            self.category = None;
        }
        match event {
            Event::Page(page) => {
                self.count = 1;
                self.category = None;
                self.filter = Filter::default();
                self.search = search::Search::default();
                self.page = page.filter(|&id| line(world, id).is_some());
                self.recipe = (self.page == active(world))
                    .then(|| icon_id(&world.fields["professions"]["sel"]))
                    .flatten();
            }
            Event::Recipe(id, rid)
                if self.page == Some(id) && recipe(book(world, id).0, rid).is_some() =>
            {
                if self.category == Some(Category::Guide) {
                    self.category = None;
                }
                self.recipe = Some(rid);
                self.count = 1;
                if let Some(controls) = controls
                    && let Some(intent) = Intent::new(world, id, rid, Action::Select)
                {
                    controls.profession_action(world, &intent);
                }
            }
            Event::Category(key) => {
                if key == Category::Guide {
                    self.filter = Filter::default();
                    self.search = search::Search::default();
                }
                self.category = Some(key);
                self.recipe = None;
            }
            Event::Makeable => {
                self.filter.makeable = !self.filter.makeable;
                self.recipe = None;
            }
            Event::SkillUp => {
                self.filter.skill_up = !self.filter.skill_up;
                self.recipe = None;
            }
            Event::Favorite(id, rid, intent) if self.page == Some(id) => {
                if self.recipe != Some(rid) {
                    self.count = 1;
                }
                self.recipe = Some(rid);
                if let Some(c) = controls {
                    c.profession_action(world, &intent);
                }
            }
            Event::Track(owner, key, on) => self.tracker.change(world, &owner, key, on),
            Event::Count(n) => self.count = n.clamp(1, 26),
            Event::Send(intent) if intent.matches(self.page, self.recipe, self.count) => {
                if let Some(controls) = controls {
                    controls.profession_action(world, &intent);
                }
            }
            _ => {}
        }
    }

    pub(super) fn update_search(
        &mut self,
        event: search::Event,
        world: &World,
        options: typing::Options,
    ) {
        let Some(id) = self.page else { return };
        let (book, _) = book(world, id);
        if self.search.update(event, options, || {
            rows(&book["r"], 2000)
                .flat_map(rail::search_names)
                .map(word)
                .filter(|name| !name.is_empty())
                .collect()
        }) {
            if self.category == Some(Category::Guide) {
                self.category = None;
            }
            self.recipe = None;
        }
    }

    pub(crate) fn shortcut(&self, press: PadPress, world: &World) -> Option<Event> {
        if world
            .docs
            .interact
            .as_ref()
            .is_some_and(|d| d.craft.is_some())
        {
            return None;
        }
        match press {
            PadPress::PageLeft | PadPress::PageRight => {
                let pages: Vec<_> = std::iter::once(None)
                    .chain(
                        rows(&world.fields["professions"]["list"], 7)
                            .filter(|p| p["craft"] == true)
                            .filter_map(|p| icon_id(&p["id"]).map(Some)),
                    )
                    .collect();
                let from = pages.iter().position(|&id| id == self.page).unwrap_or(0);
                let next = if press == PadPress::PageRight {
                    from + 1
                } else {
                    from.checked_sub(1)?
                };
                pages.get(next).copied().map(Event::Page)
            }
            PadPress::Select => {
                let id = self.page?;
                let rid = self.recipe?;
                favorite(world, id, rid)
            }
            PadPress::FaceTop
                if self.category == Some(Category::Guide)
                    || (self.category.is_none()
                        && self.recipe.is_none()
                        && !self.filter.active(&self.search.query())
                        && (guide::current(world, self.page?).is_some()
                            || self.tracker.saved_guide(self.page?).is_some())) =>
            {
                Some(self.tracker.toggle(Target::Guide(self.page?)))
            }
            PadPress::FaceTop => Some(
                self.tracker
                    .toggle(Target::Recipe(self.page?, self.recipe?)),
            ),
            PadPress::FaceLeft => {
                let id = self.page?;
                let intent = if active(world) == Some(id) {
                    Intent::new(world, id, self.recipe?, Action::Create(self.count))?
                } else {
                    Intent::new(world, id, 0, Action::Open)?
                };
                Some(Event::Send(intent))
            }
            _ => None,
        }
    }

    pub(super) fn view(
        &self,
        world: &World,
        art: &Art,
        controls: Option<&InputControls>,
        typing: typing::Options,
        display: controller::Display,
    ) -> Pane<'_> {
        if let Some(dialog) = world
            .docs
            .interact
            .as_ref()
            .and_then(|value| value.craft.as_ref())
        {
            return self.make_space(world, dialog, art, controls, display);
        }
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
            self.page_view(world, art, id, profession, controls)
        } else {
            pane_scroll(cards).into()
        };
        column![tabs(buttons), body]
            .push_maybe(self.tracker.error.clone().map(note))
            .push_maybe(self.search.keyboard(typing))
            .spacing(8)
            .into()
    }

    fn page_view(
        &self,
        world: &World,
        art: &Art,
        id: u32,
        profession: &Value,
        controls: Option<&InputControls>,
    ) -> Pane<'_> {
        let (book, live) = book(world, id);
        let mut page = column![
            row![
                heading(word(&profession["name"])).size(22),
                text(skill(profession, book, live)).size(20).color(GOLD)
            ]
            .spacing(12)
        ]
        .spacing(6);
        if active(world) != Some(id) {
            page = page.push(game_button(
                "Open in WoW",
                world,
                controls,
                Intent::new(world, id, 0, Action::Open),
            ));
        }
        if let Some(controls) = controls {
            add_text(&mut page, controls.profession_status(), GOLD);
        } else {
            page = page.push(note("Inspect only. Start WoW with Respec to craft."));
        }
        let busy = &world.fields["professions"]["busy"];
        if let Some(n) = count(&busy["n"]).filter(|&n| n > 0) {
            let made = count(&busy["made"]).unwrap_or(0);
            let cast = &busy["cast"];
            let part = match (count(&cast["el"]), count(&cast["d"])) {
                (Some(el), Some(d)) if d > 0 => ((el as f32
                    + world
                        .profession_at
                        .map_or(0., |at| at.elapsed().as_secs_f32() * 1000.))
                    / d as f32)
                    .min(1.),
                _ => 0.,
            };
            page = page.push(
                row![
                    text(format!("Crafting {made} / {n}")),
                    progress_bar(0.0..=n as f32, made as f32 + part)
                ]
                .spacing(8),
            );
        }
        if let Some(rid) = self.recipe
            && recipe(book, rid).is_none()
            && let Some(saved) = self.tracker.snapshot(Target::Recipe(id, rid))
        {
            let details =
                recipe_details(saved, world, 1).push(self.tracker.button(Target::Recipe(id, rid)));
            return page
                .push(note("Saved recipe. Open its book in WoW to refresh."))
                .push(pane_scroll(details))
                .into();
        }
        let guide = guide::current(world, id).or_else(|| self.tracker.saved_guide(id));
        if !book["r"].is_array() && guide.is_none() {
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
        let query = self.search.query();
        page = page.push(
            row![
                self.search.tools("Search recipes or materials", false),
                tab(
                    "Can make",
                    self.filter.makeable,
                    Message::Profession(Event::Makeable)
                ),
                tab(
                    "Skill up",
                    self.filter.skill_up,
                    Message::Profession(Event::SkillUp)
                )
            ]
            .spacing(5),
        );
        let mut groups = rail::groups(world, book, live, &self.filter, &query);
        if let Some(g) = guide.filter(|_| !self.filter.active(&query)) {
            groups.insert(
                0,
                rail::Group {
                    category: Category::Guide,
                    name: if g.steps > 0 && !g.done {
                        format!("{}  {}/{}", tr("Guide"), g.step, g.steps)
                    } else {
                        tr("Guide").into()
                    },
                    items: Vec::new(),
                },
            );
        }
        let Some(group) = rail::shown(&groups, self.category, self.recipe) else {
            return page.push(note("No matching recipes.")).into();
        };
        let mut rail = column![].spacing(3);
        for entry in &groups {
            let label = if entry.category == Category::Guide {
                entry.name.clone()
            } else {
                format!("{}  {}", entry.name, entry.items.len())
            };
            rail = rail.push(press(
                action(text(label).size(15), entry.category == group.category).width(Fill),
                Message::Profession(Event::Category(entry.category)),
            ));
        }
        let rail = container(pane_scroll(rail)).width(Length::FillPortion(3));
        if let Some(g) = guide.filter(|_| group.category == Category::Guide) {
            return page
                .push(
                    row![rail, self.guide_page(world, id, g)]
                        .spacing(5)
                        .height(Fill),
                )
                .into();
        }
        let mut entries = column![].spacing(3);
        if group.items.is_empty() {
            entries = entries.push(note(if !self.filter.active(&query) {
                "No favorites yet. Select a star beside a recipe."
            } else {
                "No matching recipes."
            }));
        }
        for &(r, can) in &group.items {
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
                .push(text(can.to_string()).color(GOLD));
            let select = Message::Profession(Event::Recipe(id, rid));
            let button = action(face, self.recipe == Some(rid)).width(Fill);
            let marked = is_favorite(book, rid);
            let star = action(
                iced::widget::canvas(rail::Star(marked))
                    .width(20.)
                    .height(20.),
                false,
            )
            .padding([5, 7]);
            let (pick, star) =
                if let Some(event) = favorite(world, id, rid).filter(|_| controls.is_some()) {
                    let toggle = Message::Profession(event);
                    (
                        crate::companion::focus::hold_button(
                            button,
                            select,
                            toggle.clone(),
                            std::time::Duration::from_millis(600),
                        ),
                        confirm_button(star, toggle),
                    )
                } else {
                    (press(button, select), star.into())
                };
            entries = entries.push(row![pick, star].spacing(3));
        }
        let details = if let Some((rid, r)) = self.recipe.and_then(|rid| {
            group
                .items
                .iter()
                .find(|(r, _)| r["id"] == rid)
                .map(|(r, _)| (rid, *r))
        }) {
            let mut details = recipe_details(r, world, self.count)
                .push(self.tracker.button(Target::Recipe(id, rid)));
            if let Some(event) = favorite(world, id, rid).filter(|_| controls.is_some()) {
                let label = if is_favorite(book, rid) {
                    "Remove favorite"
                } else {
                    "Add favorite"
                };
                details = details.push(confirm_button(
                    action(text(label).size(15), false),
                    Message::Profession(event),
                ));
            }
            if live {
                if world.fields["professions"]["sel"] != rid {
                    details = details.push(note(if r["slot"].is_number() {
                        "Select this recipe in WoW before creating."
                    } else {
                        "No selection cell for this recipe."
                    }));
                }
                let max = count(&r["n"]).unwrap_or_default().min(26) as u32;
                let change = |label: &str, n: u32| {
                    press(
                        action(text(label.to_owned()), false),
                        Message::Profession(Event::Count(n)),
                    )
                };
                let amount = row![
                    change("−", self.count.saturating_sub(1)),
                    text(self.count.to_string()),
                    change("+", (self.count + 1).min(max))
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center);
                let create = |label: &str, a| {
                    game_button(label, world, controls, Intent::new(world, id, rid, a))
                };
                details = details.push(amount).push(
                    row![
                        create("Create", Action::Create(self.count)),
                        create("Create All", Action::All)
                    ]
                    .spacing(4)
                    .wrap(),
                );
            }
            details
        } else {
            column![note(tr("Select a recipe"))]
        };
        page.push(
            row![
                rail,
                surface(pane_scroll(entries), Surface::List).width(Length::FillPortion(5)),
                surface(pane_scroll(details), Surface::Detail).width(Length::FillPortion(6))
            ]
            .spacing(5)
            .height(Fill),
        )
        .into()
    }
}

fn is_favorite(book: &Value, rid: u32) -> bool {
    list(&book["fav"], 2000).any(|v| *v == rid)
}

fn favorite(world: &World, id: u32, rid: u32) -> Option<Event> {
    let want = !is_favorite(&world.fields["recipes"], rid);
    let action = if world.fields["professions"]["sel"] == rid {
        Action::Favorite(want)
    } else {
        Action::SelectFavorite(want)
    };
    Some(Event::Favorite(
        id,
        rid,
        Intent::new(world, id, rid, action)?,
    ))
}

fn game_button(
    label: &str,
    world: &World,
    controls: Option<&InputControls>,
    intent: Option<Intent>,
) -> Pane<'static> {
    let button = action(text(label.to_owned()).size(16), false);
    if let Some(intent) = intent.filter(|i| controls.is_some_and(|c| c.can_profession(world, i))) {
        confirm_button(button, Message::Profession(Event::Send(intent)))
    } else {
        button.into()
    }
}

fn have(world: &World, item: &Value) -> u64 {
    rows(&world.fields["bags"]["items"], 512)
        .filter(|it| {
            it["id"] == item["item"] && it["id"].is_number() && it["bag"].as_u64().unwrap_or(0) <= 4
        })
        .map(|it| count(&it["count"]).unwrap_or(1))
        .fold(0, u64::saturating_add)
}

fn recipe_details(r: &Value, world: &World, amount: u32) -> Column<'static, Message> {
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
        let need = count(&item["need"])
            .unwrap_or(1)
            .saturating_mul(u64::from(amount));
        let have = have(world, item);
        details = details.push(
            text(format!("{have} / {need}  {name}")).color(if have < need {
                Color::from_rgb8(250, 131, 110)
            } else {
                INK
            }),
        );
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
        assert!(room.shortcut(PadPress::PageRight, &world).is_none());
        assert!(matches!(
            room.shortcut(PadPress::PageLeft, &world),
            Some(Event::Page(None))
        ));
        room.update(Event::Page(None), &world, None);
        assert!(room.shortcut(PadPress::PageLeft, &world).is_none());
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

use super::*;
use iced::widget::canvas;
use std::cmp::Reverse;

pub(super) struct Star(pub bool);

impl canvas::Program<Message> for Star {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        _: &Theme,
        bounds: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let shape = canvas::Path::new(|path| {
            let center = frame.center();
            for i in 0..10 {
                let angle = i as f32 * std::f32::consts::PI / 5.;
                let r = if i % 2 == 0 { 9. } else { 4. };
                let point = center + iced::Vector::new(r * angle.sin(), -r * angle.cos());
                if i == 0 {
                    path.move_to(point);
                } else {
                    path.line_to(point);
                }
            }
            path.close();
        });
        if self.0 {
            frame.fill(&shape, GOLD);
        } else {
            frame.stroke(
                &shape,
                canvas::Stroke::default().with_width(1.5).with_color(MUTED),
            );
        }
        vec![frame.into_geometry()]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Category {
    Guide,
    Favorites,
    Named(u32),
    Other,
}

#[derive(Default)]
pub(super) struct Filter {
    pub query: String,
    pub makeable: bool,
    pub skill_up: bool,
}

impl Filter {
    pub fn active(&self) -> bool {
        self.makeable || self.skill_up || !self.query.trim().is_empty()
    }
}

pub(super) struct Group<'a> {
    pub category: Category,
    pub name: String,
    pub items: Vec<(&'a Value, u64)>,
}

pub(super) fn groups<'a>(
    world: &World,
    book: &'a Value,
    live: bool,
    filter: &Filter,
) -> Vec<Group<'a>> {
    let mut cats: Vec<_> = rows(&book["cats"], 512)
        .filter_map(|c| {
            Some((
                icon_id(&c["id"])?,
                c["ord"].as_i64().unwrap_or_default(),
                word(&c["name"]),
            ))
        })
        .collect();
    cats.sort_by_cached_key(|(_, ord, name)| (*ord, name.to_lowercase()));
    let known: std::collections::HashSet<_> = cats.iter().map(|c| c.0).collect();
    let query = filter.query.trim().to_lowercase();
    let mut by_category: HashMap<Category, Vec<_>> = HashMap::new();
    let favorites: std::collections::HashSet<_> =
        list(&book["fav"], 2000).filter_map(icon_id).collect();
    by_category.insert(Category::Favorites, Vec::new());
    let mut stock = HashMap::new();
    for r in rows(&book["r"], 2000) {
        if icon_id(&r["id"]).is_none() || (filter.skill_up && number(&r["diff"], 0, 2).is_none()) {
            continue;
        }
        if !query.is_empty()
            && ![&r["name"], &r["out"]["name"]]
                .into_iter()
                .chain(rows(&r["reag"], 32).map(|v| &v["name"]))
                .any(|v| word(v).to_lowercase().contains(&query))
        {
            continue;
        }
        let can = if live {
            count(&r["n"]).unwrap_or_default()
        } else {
            rows(&r["reag"], 32)
                .map(|mat| {
                    let have = *stock
                        .entry(icon_id(&mat["item"]))
                        .or_insert_with(|| have(world, mat));
                    have / count(&mat["need"]).unwrap_or(1).max(1)
                })
                .min()
                .unwrap_or_default()
        };
        if filter.makeable && can == 0 {
            continue;
        }
        let category = icon_id(&r["cat"])
            .filter(|c| known.contains(c))
            .map(Category::Named)
            .unwrap_or(Category::Other);
        if icon_id(&r["id"]).is_some_and(|rid| favorites.contains(&rid)) {
            by_category
                .entry(Category::Favorites)
                .or_default()
                .push((r, can));
        }
        by_category.entry(category).or_default().push((r, can));
    }
    let mut result = Vec::new();
    for (category, name) in std::iter::once((Category::Favorites, tr("Favorites").into())).chain(
        cats.into_iter()
            .map(|(id, _, name)| (Category::Named(id), name))
            .chain([(Category::Other, tr("Other").into())]),
    ) {
        if let Some(mut items) = by_category.remove(&category) {
            items.sort_by_cached_key(|(r, _)| {
                (
                    Reverse(count(&r["triv"]).unwrap_or_default()),
                    Reverse(count(&r["ilvl"]).unwrap_or_default()),
                    word(&r["name"]).to_lowercase(),
                )
            });
            result.push(Group {
                category,
                name,
                items,
            });
        }
    }
    result
}

pub(super) fn shown<'a, 'b>(
    groups: &'a [Group<'b>],
    category: Option<Category>,
    chosen: Option<u32>,
) -> Option<&'a Group<'b>> {
    groups
        .iter()
        .find(|g| Some(g.category) == category)
        .or_else(|| {
            groups.iter().find(|g| {
                g.category != Category::Favorites
                    && g.items.iter().any(|(r, _)| icon_id(&r["id"]) == chosen)
            })
        })
        .or_else(|| groups.iter().find(|g| g.category != Category::Favorites))
        .or_else(|| groups.first())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn rail_filters_materials_orders_categories_and_follows_selection() {
        let world = World::default();
        let book = json!({"fav":[10,21],"cats":[{"id":2,"ord":2,"name":"Armor"},{"id":1,"ord":1,"name":"Materials"},{"id":3,"ord":3,"name":"Empty"}],
            "r":[{"id":10,"cat":1,"triv":40},{"id":20,"cat":2,"triv":60,"n":3,"reag":[{"name":"Leather"}]},{"id":21,"cat":2,"triv":80},{"id":30,"cat":99}]});
        let rail = groups(&world, &book, true, &Filter::default());
        assert_eq!(
            rail.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(),
            ["Favorites", "Materials", "Armor", "Other"]
        );
        let stars = shown(&rail, Some(Category::Favorites), None).unwrap();
        assert_eq!(stars.items.len(), 2);
        assert_eq!(stars.items[0].0["id"], 21);
        let group = shown(&rail, None, Some(20)).unwrap();
        assert_eq!(group.items[0].0["id"], 21);
        let filter = Filter {
            query: "LEATHER".into(),
            makeable: true,
            ..Default::default()
        };
        let narrowed = groups(&world, &book, true, &filter);
        assert_eq!(narrowed.len(), 2);
        assert!(narrowed[0].items.is_empty());
        assert_eq!(narrowed[1].items[0].0["id"], 20);
    }
}

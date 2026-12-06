use super::*;
use std::collections::BTreeMap;

const QUALITY: [&str; 9] = [
    "#9d9d9d", "#ffffff", "#1eff00", "#0070dd", "#a335ee", "#ff8000", "#e6cc80", "#00ccff",
    "#00ccff",
];
const MAX_SLOTS: u64 = 240;

#[derive(Default)]
struct Bag<'a> {
    slots: usize,
    info: Option<&'a Value>,
    items: BTreeMap<usize, &'a Value>,
}

fn inventory(doc: &Value) -> BTreeMap<u64, Bag<'_>> {
    let mut bags = BTreeMap::<u64, Bag<'_>>::new();
    for info in rows(&doc["bags"], MAX_SLOTS as usize) {
        if let (Some(id), Some(slots)) = (
            number(&info["bag"], 0, 5),
            number(&info["slots"], 1, MAX_SLOTS),
        ) {
            bags.insert(
                id,
                Bag {
                    slots: slots as usize,
                    info: Some(info),
                    ..Bag::default()
                },
            );
        }
    }
    let explicit = !bags.is_empty();
    let mut loose = Vec::new();
    for item in rows(&doc["items"], MAX_SLOTS as usize) {
        if let (Some(id), Some(slot)) = (
            number(&item["bag"], 0, 5),
            number(&item["slot"], 1, MAX_SLOTS),
        ) {
            let bag = if explicit {
                bags.get_mut(&id)
            } else {
                Some(bags.entry(id).or_default())
            };
            if let Some(bag) = bag {
                if !explicit || slot as usize <= bag.slots {
                    bag.items.insert(slot as usize, item);
                    if !explicit {
                        bag.slots = bag.slots.max(slot as usize);
                    }
                }
            }
        } else if !explicit && item.get("bag").is_none() && item.get("slot").is_none() {
            loose.push(item);
        }
    }
    if !explicit {
        let other: usize = bags
            .iter()
            .filter(|(id, _)| **id > 0)
            .map(|(_, bag)| bag.slots)
            .sum();
        let backpack = bags.entry(0).or_default();
        let mut loose = loose.into_iter();
        for slot in 1..=MAX_SLOTS as usize {
            if let std::collections::btree_map::Entry::Vacant(entry) = backpack.items.entry(slot) {
                let Some(item) = loose.next() else { break };
                entry.insert(item);
                backpack.slots = backpack.slots.max(slot);
            }
        }
        let total = number(&doc["total"], 0, MAX_SLOTS).unwrap_or(0) as usize;
        backpack.slots = backpack.slots.max(total.saturating_sub(other));
        if other == 0 {
            backpack.info = Some(doc);
        }
    }
    bags.retain(|_, bag| bag.slots > 0);
    bags
}

pub(super) fn bags(doc: &Value, art: &Art) -> gtk::Widget {
    let page = column(0, &["armada-bags"]);
    page.set_vexpand(true);
    let header = row(18, &["room-header", "bags-header"]);
    if let (Some(free), Some(total)) = (count(&doc["free"]), count(&doc["total"])) {
        if free <= total {
            let space = label(&format!("{} / {total}", total - free), &["bags-space"]);
            space.set_hexpand(true);
            header.append(&space);
        }
    }
    if let Some(copper) = count(&doc["money"]) {
        for (name, amount, suffix) in [
            ("gold", copper / 10_000, "g"),
            ("silver", copper / 100 % 100, "s"),
            ("copper", copper % 100, "c"),
        ] {
            let coin = row(3, &[]);
            if let Some(texture) = art
                .texture(&format!("ui/ui-{name}icon.png"))
                .or_else(|| art.kit(&format!("coin_{name}")))
            {
                coin.append(&label(&amount.to_string(), &["bags-coin"]));
                coin.append(&image(&texture, 15));
            } else {
                coin.append(&label(&format!("{amount}{suffix}"), &["bags-coin"]));
            }
            header.append(&coin);
        }
    }
    if header.first_child().is_some() {
        page.append(&header);
    }

    let selectors = row(8, &["bags-bar"]);
    let search = gtk::Entry::builder()
        .placeholder_text("Search")
        .width_chars(8)
        .hexpand(true)
        .build();
    search.set_icon_from_icon_name(
        gtk::EntryIconPosition::Primary,
        Some("system-search-symbolic"),
    );
    accessible(&search, "Search bags");
    page.append(&selectors);
    page.append(&styled(
        gtk::Separator::new(gtk::Orientation::Horizontal),
        &["bags-rule"],
    ));
    let body = column(12, &[]);
    margins(&body, 14);

    let inventory = inventory(doc);
    let display = label(
        if !doc["items"].is_array() {
            "Waiting for your bags"
        } else if inventory.is_empty() {
            "No bag items"
        } else {
            "All bags closed"
        },
        &["ds-muted"],
    );
    body.append(&display);
    display.set_visible(inventory.is_empty());
    let empty_slot = art
        .texture("ui/ui-backpack-emptyslot.png")
        .or_else(|| art.kit("slot"));
    let mut searchable = Vec::new();
    let mut toggles = Vec::new();
    for (id, bag) in inventory {
        let info = bag.info.unwrap_or(&Value::Null);
        let name = or(word(&info["name"]), || {
            if id == 0 {
                "Backpack".into()
            } else {
                format!("Bag {id}")
            }
        });
        let selector = styled(gtk::ToggleButton::new(), &["bags-button"]);
        let caption = number(&info["free"], 0, bag.slots as u64)
            .map(|n| format!("{name}, {n} free"))
            .unwrap_or(name);
        let tile = row(4, &["bags-slot", "bags-item"]);
        if let Some(texture) = art.icon(icon_id(&info["icon"])).or_else(|| {
            if id == 0 {
                art.texture("ui/button-backpack-up.png")
                    .or_else(|| art.kit("icon_bags"))
            } else {
                art.texture("ui/ui-paperdoll-slot-bag.png")
            }
        }) {
            tile.append(&image(&texture, 28));
        }
        add_text(&tile, &caption, &["bags-name"]);
        selector.set_child(Some(&tile));
        accessible(&selector, &caption);
        selectors.append(&selector);
        let grid = gtk::Grid::builder()
            .column_homogeneous(true)
            .row_homogeneous(true)
            .column_spacing(8)
            .row_spacing(8)
            .build();
        body.append(&grid);
        selector.set_active(true);
        for slot in 1..=bag.slots {
            let tile = column(2, &["bags-slot"]);
            tile.set_size_request(36, 44);
            let control = if let Some(item) = bag.items.get(&slot) {
                let name = or(word(&item["name"]), || "Unknown item".into());
                let quantity = count(&item["count"]).filter(|n| *n > 1);
                let quality = number(&item["quality"], 0, 8);
                tile.add_css_class("bags-item");
                if let Some(quality) = quality.filter(|n| *n >= 2) {
                    tile.add_css_class(&format!("bags-quality-{quality}"));
                }
                if item["cls"].as_u64() == Some(12) || item["itype"] == "Quest" {
                    tile.add_css_class("bags-quest");
                }
                if let Some(texture) = art.icon(icon_id(&item["icon"])) {
                    tile.append(&image(&texture, 40));
                } else {
                    let name_label = label(&name, &["bags-name"]);
                    name_label.set_lines(2);
                    name_label.set_max_width_chars(10);
                    name_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    tile.append(&name_label);
                }
                if let Some(n) = quantity {
                    add_text(&tile, &n.to_string(), &["bags-badge"]);
                }
                let control = styled(gtk::Button::new(), &["bags-button"]);
                control.set_child(Some(&tile));
                accessible(&control, &name);
                control.set_tooltip_text(Some(&name));
                let details = [
                    joined([word(&item["itype"]), word(&item["isub"])]),
                    number(&item["ilvl"], 1, 10_000)
                        .map(|n| format!("Item level {n}"))
                        .unwrap_or_default(),
                    quantity
                        .map(|n| format!("Stack of {n}"))
                        .unwrap_or_default(),
                ];
                inspection(&control, name.clone(), details.into(), quality, true);
                searchable.push((control.downgrade(), name.to_lowercase()));
                control.upcast::<gtk::Widget>()
            } else {
                if let Some(empty) = &empty_slot {
                    tile.append(&image(empty, 36));
                }
                tile.upcast()
            };
            grid.attach(
                &control,
                (slot as i32 - 1) % 10,
                (slot as i32 - 1) / 10,
                1,
                1,
            );
        }
        toggles.push((selector, grid));
    }
    let groups: Vec<_> = toggles
        .iter()
        .map(|(toggle, _)| toggle.downgrade())
        .collect();
    for (toggle, grid) in toggles {
        let display = display.clone();
        let groups = groups.clone();
        toggle.connect_toggled(move |toggle| {
            grid.set_visible(toggle.is_active());
            display.set_visible(
                !groups
                    .iter()
                    .filter_map(glib::WeakRef::upgrade)
                    .any(|t| t.is_active()),
            );
        });
    }
    search.connect_changed(move |search| {
        let query = search.text().trim().to_lowercase();
        for (widget, name) in &searchable {
            if let Some(widget) = widget.upgrade() {
                widget.set_opacity(if name.contains(&query) { 1. } else { 0.28 });
            }
        }
    });
    selectors.append(&search);
    page.append(&framed(
        &scroller(&body),
        art.kit("ground_rock"),
        "room-stone",
        0.34,
    ));
    page.upcast()
}

fn inspection(
    control: &gtk::Button,
    title: String,
    details: Vec<String>,
    quality: Option<u64>,
    bag: bool,
) {
    let active = Rc::new(glib::WeakRef::<gtk::Popover>::new());
    let on_unmap = active.clone();
    control.connect_unmap(move |_| {
        if let Some(popover) = on_unmap.upgrade() {
            popover.popdown();
            close_inspection(&popover);
        }
    });
    control.connect_clicked(move |control| {
        if active
            .upgrade()
            .is_some_and(|popover| popover.parent().is_some())
        {
            return;
        }
        let popover = styled(gtk::Popover::new(), &["bags-inspection"]);
        let card = column(5, &[]);
        margins(&card, 7);
        let title = if let Some(quality) = quality {
            colored(
                &title,
                QUALITY[quality as usize],
                &["bags-inspection-title"],
            )
        } else {
            label(&title, &["bags-inspection-title"])
        };
        title.set_max_width_chars(30);
        card.append(&title);
        for line in &details {
            if !line.is_empty() {
                let text = label(line, &[]);
                text.set_max_width_chars(30);
                card.append(&text);
            }
        }
        popover.set_child(Some(&card));
        popover.set_parent(control);
        if bag {
            control.add_css_class("bags-inspected");
        }
        popover.connect_closed(close_inspection);
        active.set(Some(&popover));
        control.grab_focus();
        popover.popup();
    });
}

fn close_inspection(popover: &gtk::Popover) {
    if let Some(parent) = popover.parent() {
        parent.remove_css_class("bags-inspected");
        popover.unparent();
    }
}

pub(super) fn character(fields: &Value, art: &Art) -> gtk::Widget {
    let doc = &fields["character"];
    let player = &fields["player"];
    let who = &doc["who"];
    let name = or(word(&who["name"]), || word(&player["name"]));
    let page = column(8, &["character-room"]);
    page.set_vexpand(true);
    if name.is_empty() {
        add_text(&page, "Waiting for game data", &["character-subtitle"]);
        return page.upcast();
    }
    let overview = column(5, &["character-header"]);
    margins(&overview, 8);
    let class = or(word(&who["cls"]), || word(&player["class"]));
    let identity = or(word(&who["line"]), || {
        joined([
            or(stat("Level", &who["lvl"]), || {
                stat("Level", &player["level"])
            }),
            word(&who["race"]),
            class.clone(),
        ])
    });
    add_text(&overview, &name, &["character-title"]);
    add_text(&overview, &identity, &["character-subtitle"]);
    let xp = &doc["xp"];
    if flag(&xp["show"]) {
        let title = or(word(&xp["text"]), || fraction(&xp["cur"], &xp["max"]));
        add_text(&overview, &title, &["character-value"]);
        if let Some(fill) = ratio(&xp["cur"], &xp["max"]) {
            overview.append(&gtk::ProgressBar::builder().fraction(fill).build());
        }
    }
    page.append(&overview);
    let notebook = styled(gtk::Notebook::new(), &["ds-room-tabs"]);
    notebook.set_vexpand(true);
    notebook.set_scrollable(true);
    let main = row(10, &[]);
    margins(&main, 8);
    let equipped = fields
        .get("equipped")
        .filter(|v| v.is_object())
        .unwrap_or(&fields["bags"]["equipped"]);
    main.append(&equipment(
        equipped,
        &or(word(&who["clsFile"]), || class),
        art,
    ));
    let sidebar = gtk::Notebook::new();
    sidebar.set_hexpand(true);
    for (key, name) in [("st", "Stats"), ("sets", "Gear sets"), ("pet", "Pet")] {
        let entries = character_records(doc, &Value::Null, key, art);
        if key == "st" {
            let place = location(&fields["map"]);
            let item_level = scalar(&equipped["ilvl"]);
            if !place.is_empty() || !item_level.is_empty() {
                add_text(&entries, "Overview", &["character-section"]);
                add_text(
                    &entries,
                    &item_level
                        .is_empty()
                        .then(String::new)
                        .unwrap_or_else(|| format!("Item level {item_level}")),
                    &["character-value"],
                );
                add_text(&entries, &place, &["character-value"]);
            }
        }
        sidebar.append_page(&scroller(&entries), Some(&label(name, &[])));
    }
    main.append(&sidebar);
    notebook.append_page(&main, Some(&label("Character", &[])));
    for (key, name) in [
        ("rep", "Reputation"),
        ("sk", "Skills"),
        ("pvp", "PvP"),
        ("cur", "Currency"),
        ("sx", "Statistics"),
    ] {
        notebook.append_page(
            &scroller(&character_records(doc, &fields["pvp"], key, art)),
            Some(&label(name, &[])),
        );
    }
    page.append(&notebook);
    page.upcast()
}

fn scalar(value: &Value) -> String {
    if value.is_number() {
        value.to_string()
    } else {
        word(value)
    }
}

fn fraction(current: &Value, max: &Value) -> String {
    count(current)
        .map(|n| {
            count(max)
                .map(|m| format!("{n} / {m}"))
                .unwrap_or_else(|| n.to_string())
        })
        .unwrap_or_default()
}

fn character_records(doc: &Value, pvp: &Value, key: &str, art: &Art) -> gtk::Box {
    let entries = column(6, &[]);
    margins(&entries, 8);
    if key == "st" || key == "pet" {
        if key == "pet" && doc["petinfo"].is_object() {
            let pet = &doc["petinfo"];
            let details = ["xpText", "happyText", "loyalty", "diet"]
                .map(|key| word(&pet[key]))
                .to_vec();
            let entry = Entry {
                title: or(word(&pet["name"]), || "Pet".into()),
                subtitle: word(&pet["line"]),
                icon: icon_id(&pet["icon"]),
                details,
                ..Entry::default()
            };
            character_record(&entries, &entry, art, None);
        }
        for section in rows(&doc[key], 36) {
            add_text(&entries, &word(&section["h"]), &["character-section"]);
            for stat in rows(&section["r"], 120) {
                let name = or(word(&stat["l"]), || word(&stat["k"]));
                if !name.is_empty() {
                    let value = or(scalar(&stat["v"]), || "?".into());
                    let details = list(&stat["t"], 8)
                        .map(|tip| clean(tip, 1000, false))
                        .collect();
                    let entry = Entry {
                        title: name,
                        subtitle: value,
                        details,
                        ..Entry::default()
                    };
                    character_record(&entries, &entry, art, None);
                }
            }
        }
    } else if key == "pvp" {
        let rank = &pvp["rank"];
        let lines = &rank["lines"];
        if flag(&rank["ok"]) {
            let entry = Entry {
                title: or(word(&lines["rank"]), || {
                    or(word(&rank["title"]), || "Rank".into())
                }),
                subtitle: or(word(&lines["progress"]), || scalar(&rank["level"])),
                details: ["season", "seasonProgress", "desc"]
                    .map(|key| word(&lines[key]))
                    .to_vec(),
                ..Entry::default()
            };
            character_record(
                &entries,
                &entry,
                art,
                ratio(&rank["earned"], &rank["threshold"]),
            );
        } else {
            add_text(&entries, &word(&rank["unavailable"]), &["character-value"]);
        }
        let honor = &pvp["honor"];
        let currency = &honor["currency"];
        let entry = Entry {
            title: or(word(&currency["name"]), || "Honor".into()),
            subtitle: or(scalar(&currency["have"]), || scalar(&honor["unitHonor"])),
            icon: icon_id(&currency["icon"]),
            ..Entry::default()
        };
        if !entry.subtitle.is_empty() {
            character_record(&entries, &entry, art, None);
        }
        for (key, name) in [
            ("hkToday", "Honorable kills today"),
            ("hkLife", "Lifetime honorable kills"),
        ] {
            add_text(&entries, &stat(name, &honor[key]), &["character-value"]);
        }
    } else {
        for item in rows(&doc[key], 1000) {
            let name = word(&item["n"]);
            if name.is_empty() {
                continue;
            }
            if flag(&item["h"]) && !flag(&item["hb"]) {
                add_text(&entries, &name, &["character-section"]);
                continue;
            }
            let bar = &item["bar"];
            let (value, fill) = match key {
                "rep" => (
                    joined([word(&bar["st"]), word(&bar["p"])]),
                    ratio(&bar["cur"], &bar["max"]),
                ),
                "sk" => (word(&item["bt"]), ratio(&item["rank"], &item["max"])),
                "cur" => (or(word(&item["qt"]), || scalar(&item["q"])), None),
                "sets" => (
                    joined([
                        if flag(&item["eq"]) {
                            "Equipped".into()
                        } else {
                            String::new()
                        },
                        count(&item["lost"])
                            .filter(|n| *n > 0)
                            .map(|n| format!("{n} missing"))
                            .unwrap_or_default(),
                    ]),
                    None,
                ),
                _ => (scalar(&item["v"]), None),
            };
            let mut details = vec![clean(&item["desc"], 1000, false), word(&item["note"])];
            details.extend(
                rows(&item[if key == "sk" { "w" } else { "rows" }], 25)
                    .map(|line| joined([word(&line["l"]), scalar(&line["v"])])),
            );
            if flag(&item["fold"]) {
                details.push("Collapsed in WoW".into());
            }
            character_record(
                &entries,
                &Entry {
                    title: name,
                    subtitle: value,
                    details,
                    icon: icon_id(&item["icon"]),
                    ..Entry::default()
                },
                art,
                fill,
            );
        }
    }
    if key != "st" && entries.first_child().is_none() {
        add_text(
            &entries,
            if doc[key].is_array() || (key == "pvp" && pvp.is_object()) {
                "No entries."
            } else {
                "WoW hasn’t published this data."
            },
            &["character-subtitle"],
        );
    }
    entries
}

fn character_record(entries: &gtk::Box, entry: &Entry, art: &Art, fill: Option<f64>) {
    let card = column(4, &["character-record"]);
    let header = row(6, &[]);
    if let Some(texture) = art.icon(entry.icon) {
        header.append(&image(&texture, 26));
    }
    let title = label(&entry.title, &["character-key"]);
    title.set_hexpand(true);
    header.append(&title);
    add_text(&header, &entry.subtitle, &["character-value"]);
    card.append(&header);
    if let Some(fill) = fill {
        card.append(&gtk::ProgressBar::builder().fraction(fill).build());
    }
    for line in &entry.details {
        add_text(&card, line, &["character-value"]);
    }
    entries.append(&card);
}

fn equipment(doc: &Value, class: &str, art: &Art) -> gtk::Widget {
    let shell = column(6, &["character-doll"]);
    let grid = gtk::Grid::builder()
        .column_spacing(5)
        .row_spacing(5)
        .build();
    let class = class.to_ascii_lowercase();
    let class_face = column(4, &["character-emblem"]);
    class_face.set_size_request(135, -1);
    class_face.set_valign(gtk::Align::Center);
    if class.bytes().all(|byte| byte.is_ascii_alphabetic()) {
        if let Some(texture) = art.kit(&format!("class_{class}")) {
            let picture = gtk::Picture::for_paintable(&texture);
            picture.set_content_fit(gtk::ContentFit::Contain);
            class_face.append(&picture);
        }
    }
    if class_face.first_child().is_none() {
        let marks = [
            ("warrior", "⚔"),
            ("paladin", "☼"),
            ("hunter", "➶"),
            ("rogue", "♠"),
            ("priest", "✧"),
            ("shaman", "ϟ"),
            ("mage", "✶"),
            ("warlock", "☽"),
            ("druid", "♣"),
        ];
        let mark = marks
            .into_iter()
            .find(|(key, _)| *key == class)
            .map(|(_, mark)| mark)
            .unwrap_or("♙");
        let symbol = label(mark, &["character-crest"]);
        symbol.set_xalign(0.5);
        class_face.append(&symbol);
    }
    grid.attach(&class_face, 1, 0, 2, 8);
    let mut slots: BTreeMap<_, _> = rows(&doc["slots"], 19)
        .filter_map(|entry| number(&entry["slot"], 1, 19).map(|slot| (slot, entry)))
        .collect();
    if flag(&doc["ammoNeeded"]) {
        slots.insert(0, &doc["ammo"]);
    }
    const POSITIONS: [(u64, &str, &str, i32, i32); 20] = [
        (1, "Head", "head", 0, 0),
        (2, "Neck", "neck", 0, 1),
        (3, "Shoulder", "shoulder", 0, 2),
        (15, "Back", "rear", 0, 3),
        (5, "Chest", "chest", 0, 4),
        (4, "Shirt", "shirt", 0, 5),
        (19, "Tabard", "tabard", 0, 6),
        (9, "Wrist", "wrists", 0, 7),
        (10, "Hands", "hands", 3, 0),
        (6, "Waist", "waist", 3, 1),
        (7, "Legs", "legs", 3, 2),
        (8, "Feet", "feet", 3, 3),
        (11, "Finger 1", "finger", 3, 4),
        (12, "Finger 2", "rfinger", 3, 5),
        (13, "Trinket 1", "trinket", 3, 6),
        (14, "Trinket 2", "trinket", 3, 7),
        (16, "Main Hand", "mainhand", 0, 8),
        (17, "Off Hand", "secondaryhand", 1, 8),
        (18, "Ranged", "ranged", 2, 8),
        (0, "Ammo", "ranged", 3, 8),
    ];
    for (slot, name, art_name, x, y) in POSITIONS {
        if (slot == 0 && !flag(&doc["ammoNeeded"]))
            || (slot == 18 && doc["rangedShown"].as_bool() == Some(false))
        {
            continue;
        }
        let item = slots.get(&slot).copied().unwrap_or(&Value::Null);
        let slot_name = or(word(&item["name"]), || {
            if slot == 18 && flag(&doc["relic"]) {
                "Relic".into()
            } else {
                name.into()
            }
        });
        let title = or(word(&item["item"]), || {
            if icon_id(&item["id"]).is_some() {
                "Unknown item".into()
            } else {
                String::new()
            }
        });
        let control = styled(gtk::Button::new(), &["character-slot"]);
        control.set_size_request(46, 36);
        if let Some(texture) = art
            .icon(icon_id(&item["icon"]))
            .or_else(|| art.texture(&format!("ui/ui-paperdoll-slot-{art_name}.png")))
        {
            control.set_child(Some(&image(&texture, 34)));
        } else {
            control.set_label(if title.is_empty() { "◇" } else { "◆" });
        }
        let info = joined([slot_name.clone(), title.clone()]);
        accessible(&control, &info);
        control.set_tooltip_text(Some(&info));
        let mut details = vec![
            slot_name,
            stat("Item level", &item["ilvl"]),
            count(&item["dur"])
                .map(|n| format!("Durability {n}%"))
                .unwrap_or_default(),
            stat("Quantity", &item["count"]),
        ];
        details.extend(
            rows(&item["tip"], 30).map(|line| joined([word(&line["t"]), word(&line["r"])])),
        );
        inspection(
            &control,
            or(title, || "Empty slot".into()),
            details,
            number(&item["quality"], 0, 8),
            false,
        );
        grid.attach(&control, x, y, 1, 1);
    }
    shell.append(&grid);
    framed(&shell, art.kit("ground_rock"), "room-stone", 0.35)
}

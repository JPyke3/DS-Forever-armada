use gtk::{gdk, glib, prelude::*};
use serde_json::Value;
use std::cell::{Cell, OnceCell, RefCell};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::LazyLock;

use crate::terrain::{MapRequest, MapView, TerrainWorker};
use crate::terrain_view::TerrainView;

mod calendar;
mod inventory;
mod records;

pub fn render(room: &str, fields: &Value, assets: &Path) -> gtk::Widget {
    let assets = Art::new(assets);
    let name = room.to_ascii_lowercase();
    let root = column(0, &["room-view"]);
    root.set_hexpand(true);
    root.set_vexpand(true);
    install_style(&root.display(), &assets);

    let contents = match name.as_str() {
        "character" => inventory::character(fields, &assets),
        "bags" => inventory::bags(&fields["bags"], &assets),
        "quests" => quests(&fields["quests"], &assets),
        "calendar" => calendar::render(&fields["calendar"], &assets),
        "chat" => chat(&fields["chat"]),
        "controller" => records::controller(fields, &assets),
        _ => records::render(&name, fields, &assets),
    };
    root.append(&contents);
    root.upcast()
}

static MARKUP: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"\|c[0-9a-fA-F]{8}|\|cn[A-Z0-9_]+:|\|r|\|[TA][^|]*\|[ta]|\|H[^|]*\|h([^|]*)\|h",
    )
    .expect("valid WoW markup pattern")
});

fn clean(value: &Value, limit: usize, code: bool) -> String {
    let bounded: String = value
        .as_str()
        .unwrap_or("")
        .chars()
        .take(limit)
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    if code {
        bounded
    } else {
        MARKUP.replace_all(&bounded, "$1").trim().to_owned()
    }
}

fn word(value: &Value) -> String {
    clean(value, 256, false)
}

fn number(value: &Value, min: u64, max: u64) -> Option<u64> {
    value.as_u64().filter(|n| (min..=max).contains(n))
}

fn count(value: &Value) -> Option<u64> {
    number(value, 0, 9_999_999_999_999_999)
}

fn icon_id(value: &Value) -> Option<u32> {
    number(value, 1, u32::MAX as u64).map(|id| id as u32)
}

fn flag(value: &Value) -> bool {
    value.as_bool() == Some(true)
}

fn list(value: &Value, limit: usize) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten().take(limit)
}

fn rows(value: &Value, limit: usize) -> impl Iterator<Item = &Value> {
    list(value, limit).filter(|row| row.is_object())
}

fn or(value: String, fallback: impl FnOnce() -> String) -> String {
    if value.is_empty() { fallback() } else { value }
}

fn joined<const N: usize>(values: [String; N]) -> String {
    values
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn stat(label: &str, value: &Value) -> String {
    count(value)
        .map(|n| format!("{label} {n}"))
        .unwrap_or_default()
}

fn coin_text(copper: u64) -> String {
    [
        (copper / 10_000, "g"),
        (copper / 100 % 100, "s"),
        (copper % 100, "c"),
    ]
    .into_iter()
    .filter(|(amount, _)| *amount > 0)
    .map(|(amount, unit)| format!("{amount}{unit}"))
    .collect::<Vec<_>>()
    .join(" ")
}

fn ratio(current: &Value, max: &Value) -> Option<f64> {
    let max = max.as_f64().filter(|max| *max > 0.)?;
    Some((current.as_f64()? / max).clamp(0., 1.))
}

fn styled<W: IsA<gtk::Widget>>(widget: W, classes: &[&str]) -> W {
    for class in classes {
        widget.add_css_class(class);
    }
    widget
}

fn column(spacing: i32, classes: &[&str]) -> gtk::Box {
    styled(gtk::Box::new(gtk::Orientation::Vertical, spacing), classes)
}

fn row(spacing: i32, classes: &[&str]) -> gtk::Box {
    styled(
        gtk::Box::new(gtk::Orientation::Horizontal, spacing),
        classes,
    )
}

fn label(text: &str, classes: &[&str]) -> gtk::Label {
    styled(
        gtk::Label::builder()
            .label(text)
            .xalign(0.)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .build(),
        classes,
    )
}

fn add_text(parent: &gtk::Box, text: &str, classes: &[&str]) {
    if !text.is_empty() {
        parent.append(&label(text, classes));
    }
}

fn colored(text: &str, color: &str, classes: &[&str]) -> gtk::Label {
    let label = label("", classes);
    label.set_markup(&format!(
        "<span foreground=\"{color}\">{}</span>",
        glib::markup_escape_text(text)
    ));
    label
}

fn margins(widget: &impl IsA<gtk::Widget>, size: i32) {
    widget.set_margin_top(size);
    widget.set_margin_bottom(size);
    widget.set_margin_start(size);
    widget.set_margin_end(size);
}

fn clear(parent: &gtk::Box) {
    while let Some(child) = parent.first_child() {
        parent.remove(&child);
    }
}

fn scroller(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(child)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .hexpand(true)
        .vexpand(true)
        .build()
}

fn button(text: &str, class: &str) -> gtk::Button {
    styled(gtk::Button::with_label(text), &[class])
}

fn accessible(widget: &impl IsA<gtk::Accessible>, text: &str) {
    widget.update_property(&[gtk::accessible::Property::Label(text)]);
}

fn framed(
    child: &impl IsA<gtk::Widget>,
    art: Option<gdk::Texture>,
    class: &str,
    opacity: f64,
) -> gtk::Widget {
    if let Some(art) = art {
        let surface = styled(gtk::Overlay::new(), &[class]);
        let picture = gtk::Picture::for_paintable(&art);
        picture.set_content_fit(gtk::ContentFit::Fill);
        picture.set_can_target(false);
        picture.set_opacity(opacity);
        surface.set_child(Some(&picture));
        surface.add_overlay(child);
        surface.set_measure_overlay(child, true);
        surface.upcast()
    } else {
        child.add_css_class(class);
        child.clone().upcast()
    }
}

#[derive(Clone)]
struct Art(Rc<ArtSource>);

struct ArtSource {
    root: PathBuf,
    pack: Option<PathBuf>,
    icon_pack: OnceCell<Option<RefCell<IconPack>>>,
}

impl Art {
    fn new(root: &Path) -> Self {
        Self(Rc::new(ArtSource {
            root: root.to_owned(),
            pack: std::env::var_os("DSF_ART_DIR").map(PathBuf::from),
            icon_pack: OnceCell::new(),
        }))
    }

    fn path(&self, relative: &str) -> Option<PathBuf> {
        self.0
            .pack
            .iter()
            .cloned()
            .chain([self.0.root.clone(), self.0.root.join("art")])
            .map(|root| root.join(relative))
            .find(|path| path.is_file())
    }

    fn texture(&self, relative: &str) -> Option<gdk::Texture> {
        gdk::Texture::from_filename(self.path(relative)?).ok()
    }

    fn kit(&self, name: &str) -> Option<gdk::Texture> {
        self.texture(&format!("ui/kit/{name}.png"))
    }

    fn icon(&self, id: Option<u32>) -> Option<gdk::Texture> {
        let id = id?;
        self.kit(&format!("fid_{id}")).or_else(|| {
            self.0
                .icon_pack
                .get_or_init(|| IconPack::open(self.path("icons.pak")?).map(RefCell::new))
                .as_ref()?
                .borrow_mut()
                .texture(id)
        })
    }
}

struct IconPack {
    file: File,
    base: u64,
    ids: Vec<u32>,
    offsets: Vec<u32>,
}

impl IconPack {
    fn open(path: PathBuf) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let mut header = [0; 12];
        file.read_exact(&mut header).ok()?;
        if &header[..4] != b"WCI1" {
            return None;
        }
        let size = u32::from_le_bytes(header[4..8].try_into().ok()?) as usize;
        let base = u32::from_le_bytes(header[8..12].try_into().ok()?) as u64;
        if !(1..=200_000).contains(&size) || base < (16 + 8 * size) as u64 {
            return None;
        }
        let mut index = vec![0; 8 * size + 4];
        file.read_exact(&mut index).ok()?;
        let mut words = index
            .chunks_exact(4)
            .map(|word| u32::from_le_bytes(word.try_into().unwrap()));
        let ids = words.by_ref().take(size).collect();
        let offsets = words.collect();
        Some(Self {
            file,
            base,
            ids,
            offsets,
        })
    }

    fn texture(&mut self, id: u32) -> Option<gdk::Texture> {
        let index = self.ids.binary_search(&id).ok()?;
        let start = self.offsets[index];
        let size = self.offsets[index + 1].checked_sub(start)?;
        if !(1..=65_536).contains(&size) {
            return None;
        }
        self.file
            .seek(SeekFrom::Start(self.base + u64::from(start)))
            .ok()?;
        let mut bytes = vec![0; size as usize];
        self.file.read_exact(&mut bytes).ok()?;
        gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)).ok()
    }
}

fn image(texture: &gdk::Texture, size: i32) -> gtk::Image {
    let image = gtk::Image::from_paintable(Some(texture));
    image.set_pixel_size(size);
    image.set_can_target(false);
    image
}

fn install_style(display: &gdk::Display, art: &Art) {
    thread_local! {
        static INSTALLED: RefCell<glib::WeakRef<gdk::Display>> = RefCell::new(glib::WeakRef::new());
    }
    INSTALLED.with(|installed| {
        if installed.borrow().upgrade().as_ref() == Some(display) {
            return;
        }
        let grain = art
            .path("room_grain.png")
            .map(|path| gtk::gio::File::for_path(path).uri())
            .map(|uri| format!("url(\"{uri}\")"))
            .unwrap_or_else(|| "none".into());
        let room_css =
            include_str!("../room_style.css").replace("url(\"art/room_grain.png\")", &grain);
        let css = gtk::CssProvider::new();
        css.load_from_string(&format!(
            "{}\n{}\n{room_css}",
            include_str!("../room_view.css"),
            include_str!("rooms/character.css"),
        ));
        gtk::style_context_add_provider_for_display(
            display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 2,
        );
        installed.borrow().set(Some(display));
    });
}

#[derive(Default)]
struct Entry {
    title: String,
    subtitle: String,
    details: Vec<String>,
    icon: Option<u32>,
    highlighted: bool,
    position: Option<(i32, i32)>,
}

impl Entry {
    fn named(title: String) -> Self {
        Self {
            title,
            ..Self::default()
        }
    }
}

fn entry_face(entry: &Entry, art: &Art, size: i32) -> gtk::Box {
    let header = row(8, &[]);
    if let Some(texture) = art.icon(entry.icon) {
        header.append(&image(&texture, size));
    }
    let words = column(3, &[]);
    words.set_hexpand(true);
    add_text(&words, &entry.title, &["reader-entry-title"]);
    add_text(&words, &entry.subtitle, &["reader-caption"]);
    header.append(&words);
    header
}

fn entry_detail(target: &gtk::Box, entry: &Entry, art: &Art, code: bool) {
    clear(target);
    target.append(&entry_face(entry, art, 48));
    for detail in entry.details.iter().filter(|text| !text.is_empty()) {
        let text = label(detail, &[if code { "reader-code" } else { "reader-copy" }]);
        text.set_selectable(true);
        target.append(&text);
    }
}

fn quests(doc: &Value, art: &Art) -> gtk::Widget {
    let page = column(4, &["armada-quests"]);
    page.set_vexpand(true);
    let quests: Vec<_> = rows(&doc["list"], 100).collect();
    if let Some(total) = count(&doc["maxQ"]).filter(|n| *n > 0) {
        add_text(
            &page,
            &format!("{} / {total}", quests.len()),
            &["quest-meta", "quest-header"],
        );
    }
    if quests.is_empty() {
        let message = if doc["list"].is_array() {
            "Your quest log is empty."
        } else {
            "Waiting for quests"
        };
        let empty = label(message, &["quest-meta"]);
        margins(&empty, 12);
        page.append(&empty);
        return page.upcast();
    }
    let focused = count(&doc["focus"])
        .filter(|n| *n > 0)
        .and_then(|id| quests.iter().position(|q| count(&q["id"]) == Some(id)))
        .or_else(|| quests.iter().position(|q| flag(&q["focus"])));
    let sidebar = gtk::ListBox::new();
    margins(&sidebar, 6);
    let panes = gtk::Grid::builder()
        .column_homogeneous(true)
        .column_spacing(2)
        .vexpand(true)
        .build();
    let detail = column(10, &[]);
    margins(&detail, 16);
    let detail_scroll = scroller(&detail);
    panes.attach(
        &framed(
            &scroller(&sidebar),
            art.kit("pane_left"),
            "room-list-pane",
            1.,
        ),
        0,
        0,
        4,
        1,
    );
    panes.attach(
        &framed(
            &detail_scroll,
            art.kit("pane_right"),
            "room-detail-pane",
            1.,
        ),
        4,
        0,
        3,
        1,
    );
    page.append(&panes);

    let mut previous_zone = String::new();
    let mut pages = Vec::new();
    for (i, quest) in quests.iter().enumerate() {
        let zone = word(&quest["zone"]);
        let title = or(word(&quest["title"]), || "Untitled quest".into());
        let status = if flag(&quest["failed"]) {
            "Failed"
        } else if flag(&quest["ready"]) || flag(&quest["done"]) {
            "Ready to turn in"
        } else {
            ""
        };
        let status_style = if status == "Failed" {
            "quest-failed"
        } else {
            "quest-ready"
        };
        let tag = if focused == Some(i) {
            "Focused"
        } else if count(&quest["watch"]).is_some() {
            "Tracked"
        } else {
            ""
        };
        let tint = quest_color(quest, doc);
        let objectives: Vec<_> = rows(&quest["obj"], 32)
            .map(|obj| {
                let have = count(&obj["have"]);
                let need = count(&obj["need"]).unwrap_or(0);
                let done = flag(&obj["f"]);
                let title = word(&obj["t"]);
                let progress = have
                    .filter(|_| need > 0)
                    .map(|n| format!("{n}/{need}"))
                    .unwrap_or_default();
                let line = if title.contains(&progress) {
                    title
                } else {
                    joined([title, progress])
                };
                (
                    or(line, || "Objective".into()),
                    have.unwrap_or(0),
                    need,
                    done,
                )
            })
            .collect();

        let quest_row = styled(gtk::ListBoxRow::new(), &["quest-list-row"]);
        if focused == Some(i) {
            quest_row.add_css_class("quest-focused");
        }
        if !zone.is_empty() && zone != previous_zone {
            quest_row.set_header(Some(&label(&zone, &["quest-zone"])));
        }
        previous_zone = zone.clone();
        let face = row(8, &["quest-row-content"]);
        face.append(&label(
            if status == "Ready to turn in" {
                "?"
            } else {
                "!"
            },
            &["quest-mark"],
        ));
        let words = column(3, &[]);
        words.set_hexpand(true);
        words.append(&colored(&title, tint, &["quest-title"]));
        let pending: Vec<_> = objectives.iter().filter(|(_, _, _, done)| !done).collect();
        let summary = if !status.is_empty() {
            status.to_owned()
        } else {
            match pending.as_slice() {
                [] => word(&quest["wp"]),
                [one] => one.0.clone(),
                [one, rest @ ..] => format!("{}  +{} more", one.0, rest.len()),
            }
        };
        add_text(
            &words,
            &summary,
            &[if status.is_empty() {
                "quest-meta"
            } else {
                status_style
            }],
        );
        if !objectives.is_empty() {
            let have: u64 = objectives
                .iter()
                .map(|(_, have, need, done)| {
                    if *need > 0 {
                        (*have).min(*need)
                    } else {
                        u64::from(*done)
                    }
                })
                .sum();
            let need: u64 = objectives
                .iter()
                .map(|(_, _, need, _)| (*need).max(1))
                .sum();
            let progress = gtk::ProgressBar::builder()
                .fraction(have as f64 / need as f64)
                .build();
            accessible(&progress, "Objective progress");
            words.append(&progress);
        }
        face.append(&words);
        add_text(&face, tag, &["quest-meta"]);
        quest_row.set_child(Some(&face));
        sidebar.append(&quest_row);

        let panel = column(10, &[]);
        panel.append(&colored(
            &title,
            tint,
            &["quest-title", "quest-detail-title"],
        ));
        add_text(
            &panel,
            &joined([
                count(&quest["lv"])
                    .filter(|n| *n > 0)
                    .map(|n| format!("Level {n}"))
                    .unwrap_or_default(),
                zone,
                tag.into(),
            ]),
            &["quest-meta"],
        );
        add_text(&panel, status, &[status_style]);
        let waypoint = word(&quest["wp"]);
        if !waypoint.is_empty() {
            add_text(&panel, &format!("Next: {waypoint}"), &[]);
        }
        if !objectives.is_empty() {
            add_text(&panel, "Objectives", &["quest-section"]);
            for (line, _, _, done) in objectives {
                let objective = row(8, &[]);
                let mark = label(
                    if done { "✓" } else { "•" },
                    &[if done { "quest-ready" } else { "quest-open" }],
                );
                accessible(&mark, if done { "Completed" } else { "Incomplete" });
                objective.append(&mark);
                add_text(&objective, &line, &[]);
                panel.append(&objective);
            }
        }
        quest_rewards(&panel, &quest["rw"], art);
        let description = clean(&quest["desc"], 4000, false);
        if !description.is_empty() {
            let paper = column(7, &["quest-paper-content"]);
            add_text(&paper, "Description", &["quest-section"]);
            add_text(&paper, &description, &[]);
            panel.append(&framed(&paper, art.kit("parchment"), "room-paper", 1.));
        }
        pages.push(panel);
    }
    sidebar.connect_row_selected(move |_, selected| {
        clear(&detail);
        if let Some(panel) = selected.and_then(|item| pages.get(item.index() as usize)) {
            detail.append(panel);
            detail_scroll.vadjustment().set_value(0.);
        }
    });
    sidebar.select_row(sidebar.row_at_index(focused.unwrap_or(0) as i32).as_ref());
    page.upcast()
}

fn quest_color(quest: &Value, doc: &Value) -> &'static str {
    if flag(&quest["trivial"]) {
        return "#a5a29b";
    }
    let level = |value: &Value| number(value, 1, 10_000).map(|n| n as i64);
    let (Some(quest), Some(player)) = (level(&quest["lv"]), level(&doc["plv"])) else {
        return "#f3cf83";
    };
    match quest - player {
        5.. => "#ff6d62",
        3..=4 => "#ff9859",
        -2..=2 => "#ffdc6a",
        diff if diff >= -(count(&doc["trivRange"]).unwrap_or(5) as i64) => "#8bd278",
        _ => "#a5a29b",
    }
}

fn quest_rewards(panel: &gtk::Box, rewards: &Value, art: &Art) {
    let paper = column(7, &["quest-paper-content"]);
    for (key, name, limit) in [
        ("ch", "Choose one", 10),
        (
            "it",
            if rewards["ch"].as_array().is_some_and(|ch| !ch.is_empty()) {
                "You will also receive"
            } else {
                "You will receive"
            },
            10,
        ),
        ("sp", "You will learn", 4),
    ] {
        let mut header = false;
        for reward in rows(&rewards[key], limit) {
            let mut title = word(&reward["n"]);
            if title.is_empty() {
                if key == "sp" || icon_id(&reward["id"]).is_none() {
                    continue;
                }
                title = "…".into();
            }
            if !header {
                add_text(&paper, name, &["quest-reward-heading"]);
                header = true;
            }
            let reward_row = row(7, &["quest-reward"]);
            if let Some(icon) = art.icon(icon_id(&reward["ic"])) {
                reward_row.append(&image(&icon, 40));
            } else {
                add_text(&reward_row, "◇", &["quest-reward-icon"]);
            }
            let color = if reward["u"].as_bool() == Some(false) {
                title.push_str(" · Unusable");
                "#ff8273"
            } else {
                let colors = [
                    "#aaa59f", "#fff4dc", "#86e25e", "#81bbff", "#d096fa", "#ffb653", "#ead4aa",
                    "#9fe1f1",
                ];
                colors[number(&reward["q"], 0, 7).unwrap_or(1) as usize]
            };
            reward_row.append(&colored(&title, color, &[]));
            if let Some(quantity) = count(&reward["c"]).filter(|n| *n > 1) {
                add_text(&reward_row, &format!("×{quantity}"), &[]);
            }
            paper.append(&reward_row);
        }
    }
    let amount = |key, name| {
        count(&rewards[key])
            .filter(|n| *n > 0)
            .map(|n| format!("{name} {n}"))
            .unwrap_or_default()
    };
    add_text(
        &paper,
        &joined([
            amount("xp", "Experience"),
            coin_text(count(&rewards["m"]).unwrap_or(0)),
            amount("hon", "Honor"),
        ]),
        &["quest-reward-heading"],
    );
    if paper.first_child().is_some() {
        paper.prepend(&label("Rewards", &["quest-section"]));
        panel.append(&framed(&paper, art.kit("parchment"), "room-paper", 1.));
    }
}

fn chat(doc: &Value) -> gtk::Widget {
    let channels: &[(&str, &[&str])] = &[
        ("All", &[]),
        ("Say", &["say"]),
        ("Yell", &["yell"]),
        ("Party", &["party"]),
        ("Raid", &["raid"]),
        ("Guild", &["guild", "officer"]),
        ("Whisper", &["whisper"]),
        ("Channels", &["channel", "general", "trade"]),
    ];
    let notebook = styled(gtk::Notebook::new(), &["chat-view", "ds-room-tabs"]);
    notebook.set_vexpand(true);
    notebook.set_scrollable(true);
    let messages: Vec<_> = rows(&doc["lines"], 200)
        .map(|entry| (word(&entry["ch"]), clean(&entry["text"], 800, false)))
        .filter(|(_, text)| !text.is_empty())
        .collect();
    for &(name, filter) in channels {
        let lines = column(6, &[]);
        margins(&lines, 14);
        lines.set_valign(gtk::Align::End);
        for (channel, message) in messages
            .iter()
            .filter(|(channel, _)| filter.is_empty() || filter.contains(&channel.as_str()))
        {
            let mut chars = channel.chars();
            let text = if let Some(first) = chars.next() {
                format!("[{}{}] {message}", first.to_uppercase(), chars.as_str())
            } else {
                message.clone()
            };
            lines.append(&colored(&text, chat_color(channel), &[]));
        }
        if lines.first_child().is_none() {
            add_text(
                &lines,
                if filter.is_empty() {
                    "Waiting for chat"
                } else {
                    "No messages in this channel."
                },
                &["ds-muted"],
            );
        }
        let scroll = styled(scroller(&lines), &["chat-log"]);
        scroll.set_overlay_scrolling(false);
        scroll.vadjustment().connect_changed(|adjustment| {
            adjustment.set_value(adjustment.upper() - adjustment.page_size());
        });
        let tab = if let Some(channel) = filter.first() {
            colored(name, chat_color(channel), &[])
        } else {
            label(name, &[])
        };
        notebook.append_page(&scroll, Some(&tab));
        notebook.page(&scroll).set_tab_expand(true);
    }
    notebook.upcast()
}

fn chat_color(channel: &str) -> &'static str {
    match channel {
        "say" => "#fff5e1",
        "yell" => "#ff5555",
        "party" => "#aaaaff",
        "raid" => "#ff803f",
        "guild" => "#40ff40",
        "officer" => "#40c040",
        "whisper" => "#ff80ff",
        "channel" | "general" | "trade" => "#ffc0a3",
        "loot" => "#5cff69",
        "system" => "#ffff38",
        _ => "#e8dcc0",
    }
}

fn point(value: &Value) -> Option<(f64, f64)> {
    let coordinate = |c: &Value| c.as_f64().filter(|n| (0. ..=1.).contains(n));
    Some((coordinate(&value["x"])?, coordinate(&value["y"])?))
}

fn location(place: &Value) -> String {
    if place["ok"].as_bool() == Some(false) {
        return String::new();
    }
    let zone = word(&place["zone"]);
    let mut subzone = word(&place["subzone"]);
    if subzone == zone {
        subzone.clear();
    }
    let coordinates = point(place)
        .map(|(x, y)| format!("{:.1}%, {:.1}%", x * 100., y * 100.))
        .unwrap_or_default();
    joined([zone, subzone, coordinates])
}

pub struct MapRoom {
    pub root: gtk::Box,
    title: gtk::Label,
    location: gtk::Label,
    waiting: gtk::Label,
    viewport: gtk::Overlay,
    canvas: gtk::DrawingArea,
    terrain: Option<Rc<RefCell<TerrainView>>>,
    place: Rc<RefCell<Value>>,
}

impl MapRoom {
    pub fn new(worker: Option<Rc<TerrainWorker>>) -> Self {
        let page = column(8, &["ds-panel", "room-view"]);
        margins(&page, 12);
        let title = label("", &["ds-title"]);
        page.append(&title);
        let waiting = label("Waiting for map data", &["ds-body"]);
        waiting.set_vexpand(true);
        waiting.set_halign(gtk::Align::Center);
        page.append(&waiting);

        let viewport = gtk::Overlay::new();
        viewport.set_vexpand(true);
        viewport.set_overflow(gtk::Overflow::Hidden);
        let canvas = gtk::DrawingArea::builder().content_height(190).build();
        accessible(&canvas, "Map markers");
        viewport.set_child(Some(&canvas));
        let tools = column(8, &[]);
        tools.set_halign(gtk::Align::End);
        tools.set_valign(gtk::Align::Center);
        tools.set_margin_end(12);
        viewport.add_overlay(&tools);
        let zoom_in = button("+", "ds-action");
        let zoom_out = button("−", "ds-action");
        let center = button("Center", "ds-action");
        for (control, name) in [
            (&zoom_in, "Zoom in"),
            (&zoom_out, "Zoom out"),
            (&center, "Center on player"),
        ] {
            accessible(control, name);
            tools.append(control);
        }
        let view = Rc::new(Cell::new((1.0_f64, 0.0_f64, 0.0_f64)));
        let redraw = {
            let canvas = canvas.downgrade();
            let zoom_in = zoom_in.downgrade();
            let zoom_out = zoom_out.downgrade();
            let center = center.downgrade();
            let view = view.clone();
            move || {
                let (zoom, x, y) = view.get();
                if let Some(canvas) = canvas.upgrade() {
                    canvas.queue_draw();
                }
                if let Some(control) = zoom_in.upgrade() {
                    control.set_sensitive(zoom < 4.);
                }
                if let Some(control) = zoom_out.upgrade() {
                    control.set_sensitive(zoom > 1.);
                }
                if let Some(control) = center.upgrade() {
                    control.set_sensitive(x != 0. || y != 0.);
                }
            }
        };
        redraw();
        for (control, scale) in [(&zoom_in, 2.), (&zoom_out, 0.5)] {
            let view = view.clone();
            let redraw = redraw.clone();
            control.connect_clicked(move |_| {
                let (zoom, x, y) = view.get();
                let next = (zoom * scale).clamp(1., 4.);
                let margin = (next - 1.) / 2.;
                view.set((
                    next,
                    (x * scale).clamp(-margin, margin),
                    (y * scale).clamp(-margin, margin),
                ));
                redraw();
            });
        }
        {
            let view = view.clone();
            let redraw = redraw.clone();
            center.connect_clicked(move |_| {
                view.set((view.get().0, 0., 0.));
                redraw();
            });
        }
        let drag = gtk::GestureDrag::new();
        let origin = Rc::new(Cell::new((0., 0.)));
        {
            let origin = origin.clone();
            let view = view.clone();
            drag.connect_drag_begin(move |_, _, _| {
                let (_, x, y) = view.get();
                origin.set((x, y));
            });
        }
        {
            let canvas = canvas.downgrade();
            let view = view.clone();
            drag.connect_drag_update(move |_, dx, dy| {
                let Some(canvas) = canvas.upgrade() else {
                    return;
                };
                let (zoom, _, _) = view.get();
                let (x, y) = origin.get();
                let margin = (zoom - 1.) / 2.;
                view.set((
                    zoom,
                    (x + dx / f64::from(canvas.width().max(1))).clamp(-margin, margin),
                    (y + dy / f64::from(canvas.height().max(1))).clamp(-margin, margin),
                ));
                redraw();
            });
        }
        canvas.add_controller(drag);
        let place = Rc::new(RefCell::new(Value::Null));
        let terrain = worker.map(|worker| TerrainView::new(worker, MapView::Room));
        let terrain_status = label("Terrain unavailable", &["ds-muted"]);
        if let Some(terrain) = &terrain {
            let place = place.clone();
            let route = view.clone();
            TerrainView::connect(terrain, &canvas, &terrain_status, move |width, height| {
                let (zoom, dx, dy) = route.get();
                MapRequest::from_map(&place.borrow(), width, height)
                    .map(|request| request.with_view(zoom, dx, dy))
            });
        }
        let current = place.clone();
        let map_terrain = terrain.clone();
        canvas.set_draw_func(move |_, cr, width, height| {
            let place = current.borrow();
            let (zoom, dx, dy) = view.get();
            let width = f64::from(width);
            let height = f64::from(height);
            let at = |(x, y): (f64, f64)| {
                (
                    width * ((x - 0.5) * zoom + 0.5 + dx),
                    height * ((y - 0.5) * zoom + 0.5 + dy),
                )
            };
            cr.set_source_rgb(0.087, 0.080, 0.061);
            let _ = cr.paint();
            let terrain = map_terrain.as_ref().map(|terrain| terrain.borrow());
            let paint = terrain
                .as_ref()
                .filter(|terrain| terrain.draw(cr, width, height));
            for (kind, key) in ["pois", "quests"].into_iter().enumerate() {
                for marker in rows(&place[key], 120).filter_map(point) {
                    let (x, y) = if let Some(terrain) = paint {
                        let Some(point) = terrain.project(Some(marker), width, height) else {
                            continue;
                        };
                        point
                    } else {
                        at(marker)
                    };
                    if kind == 0 {
                        cr.set_source_rgb(0.51, 0.72, 0.98);
                    } else {
                        cr.set_source_rgb(0.98, 0.81, 0.30);
                    }
                    cr.arc(x, y, 5., 0., std::f64::consts::TAU);
                    let _ = cr.fill();
                }
            }
            let position = paint
                .and_then(|terrain| terrain.project(None, width, height))
                .or_else(|| point(&place).map(at));
            let Some((x, y)) = position else { return };
            cr.translate(x, y);
            cr.rotate(-place["facing"].as_f64().unwrap_or(0.));
            cr.move_to(0., -10.);
            cr.line_to(7., 7.);
            cr.line_to(0., 4.);
            cr.line_to(-7., 7.);
            cr.close_path();
            cr.set_source_rgb(1., 0.85, 0.35);
            let _ = cr.fill_preserve();
            cr.set_source_rgb(0.22, 0.15, 0.06);
            let _ = cr.stroke();
        });
        page.append(&viewport);
        let location = label("", &["ds-muted"]);
        page.append(&location);
        page.append(&terrain_status);
        Self {
            root: page,
            title,
            location,
            waiting,
            viewport,
            canvas,
            terrain,
            place,
        }
    }

    pub fn update(&self, place: &Value) {
        let previous = self.place.replace(place.clone());
        if ["mapID", "cont", "indoors", "rect"]
            .into_iter()
            .any(|key| previous[key] != place[key])
            && let Some(terrain) = &self.terrain
        {
            terrain.borrow_mut().clear();
        }
        let available = place["ok"].as_bool() != Some(false) && !place.is_null();
        let title = if available {
            or(word(&place["subzone"]), || word(&place["zone"]))
        } else {
            String::new()
        };
        self.title.set_label(&title);
        self.location.set_label(&location(place));
        self.viewport.set_visible(available);
        self.waiting.set_visible(!available);
        self.canvas.queue_draw();
    }
}

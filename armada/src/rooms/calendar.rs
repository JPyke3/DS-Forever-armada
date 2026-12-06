use super::*;
use std::collections::BTreeMap;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const STATUS: [&str; 9] = [
    "Invited",
    "Accepted",
    "Declined",
    "Confirmed",
    "Out",
    "Standby",
    "Signed Up",
    "Not Signed Up",
    "Tentative",
];

#[derive(Clone)]
struct DayEvent {
    order: (bool, i32, u64),
    title: String,
    subtitle: String,
    icon: Option<u32>,
    event: Rc<Entry>,
    invitation: bool,
    banner: Option<u32>,
}

struct Month {
    start: glib::DateTime,
    days: Vec<Vec<DayEvent>>,
    first_weekday: i32,
}

#[derive(Clone, Copy)]
struct Selection {
    month: usize,
    day: usize,
    event: Option<usize>,
}

struct Calendar {
    months: Vec<Month>,
    today: Option<glib::DateTime>,
    first: i32,
    month_names: [String; 12],
    weekday_names: [String; 7],
    ongoing_label: String,
    selection: Cell<Selection>,
    show_scheduled: Cell<bool>,
    show_ongoing: Cell<bool>,
    art: Art,
    month_grid: glib::WeakRef<gtk::Grid>,
    month_name: glib::WeakRef<gtk::Label>,
    previous: glib::WeakRef<gtk::Button>,
    next: glib::WeakRef<gtk::Button>,
    detail: glib::WeakRef<gtk::Box>,
}

struct Words<'a> {
    strings: &'a Value,
    military: bool,
}

impl Words<'_> {
    fn get(&self, key: &str, fallback: &str) -> String {
        or(clean(&self.strings[key], 512, false), || fallback.into())
    }

    fn clock(&self, time: Option<&glib::DateTime>) -> String {
        let Some(time) = time else {
            return String::new();
        };
        let (hour, min) = (time.hour(), time.minute());
        if self.military {
            format!("{hour:02}:{min:02}")
        } else {
            let meridiem = if hour < 12 {
                self.get("TIMEMANAGER_AM", "AM")
            } else {
                self.get("TIMEMANAGER_PM", "PM")
            };
            format!("{}:{min:02} {meridiem}", (hour + 11) % 12 + 1)
        }
    }

    fn status(&self, value: &Value) -> String {
        let Some(index) = number(value, 0, 8) else {
            return String::new();
        };
        let name = STATUS[index as usize];
        let key = if index == 7 {
            "NOT_SIGNEDUP".into()
        } else {
            name.replace(' ', "").to_ascii_uppercase()
        };
        self.get(&format!("CALENDAR_STATUS_{key}"), name)
    }
}

fn date(value: &Value, day: u64) -> Option<glib::DateTime> {
    let y = number(&value["y"], 2, 9998)? as i32;
    let m = number(&value["m"], 1, 12)? as i32;
    let hour = number(&value["h"], 0, 23).unwrap_or(0) as i32;
    let minute = number(&value["mi"], 0, 59).unwrap_or(0) as i32;
    glib::DateTime::new(&glib::TimeZone::utc(), y, m, day as i32, hour, minute, 0.).ok()
}

fn time(value: &Value) -> Option<glib::DateTime> {
    date(value, number(&value["d"], 1, 31)?)
}

fn text(value: &Value, limit: usize) -> String {
    if let Some(value) = value.as_str().filter(|s| s.contains("|n")) {
        return clean(&Value::String(value.replace("|n", "\n")), limit, false);
    }
    clean(value, limit, false)
}

fn months(doc: &Value, words: &Words<'_>) -> Vec<Month> {
    let mut months = BTreeMap::new();
    for raw in rows(&doc["months"], 4) {
        let Some(start) = date(raw, 1) else { continue };
        let Some(size) = number(&raw["n"], 1, 31).filter(|days| date(raw, *days).is_some()) else {
            continue;
        };
        let mut days = vec![Vec::new(); size as usize];
        let first_weekday = number(&raw["wd1"], 1, 7)
            .map(|day| day as i32 - 1)
            .unwrap_or_else(|| start.day_of_week() % 7);
        for raw_event in rows(&raw["ev"], size as usize * 60) {
            let title = text(&raw_event["t"], 256);
            let kind = raw_event["ct"].as_str().unwrap_or("");
            if title.is_empty() || kind.is_empty() {
                continue;
            }
            let start_time = time(&raw_event["st"]);
            let end_time = time(&raw_event["en"]);
            let by = word(&raw_event["by"]);
            let player_event = matches!(
                kind,
                "PLAYER" | "GUILD_EVENT" | "COMMUNITY_EVENT" | "GUILD_ANNOUNCEMENT"
            );
            let invitation = player_event
                && kind != "GUILD_ANNOUNCEMENT"
                && raw_event["inv"].as_u64() == Some(0);
            let byline = if !player_event || by.is_empty() {
                String::new()
            } else if by == word(&doc["me"]) {
                "This is your event".into()
            } else if kind == "GUILD_ANNOUNCEMENT" {
                format!("Created by {by}")
            } else {
                format!("Invited by {by}")
            };
            let event = Rc::new(event(
                doc,
                raw_event,
                words,
                &title,
                kind,
                &byline,
                start_time.as_ref(),
                end_time.as_ref(),
            ));
            for occurrence in list(&raw_event["on"], size as usize) {
                let Some(parts) = occurrence.as_array().filter(|parts| parts.len() >= 4) else {
                    continue;
                };
                let (Some(day), Some(index)) =
                    (number(&parts[0], 1, size), number(&parts[1], 1, 60))
                else {
                    continue;
                };
                let sequence = parts[2].as_str().unwrap_or("");
                if sequence == "END" && flag(&raw_event["ne"]) {
                    continue;
                }
                let ongoing = sequence == "ONGOING";
                let current_time = if sequence == "END" {
                    end_time.as_ref()
                } else {
                    start_time.as_ref()
                };
                let subtitle = if ongoing {
                    match (&start_time, &end_time) {
                        (Some(start), Some(end)) => {
                            format!("{} - {}", short_date(start), short_date(end))
                        }
                        _ => String::new(),
                    }
                } else {
                    joined([words.clock(current_time), byline.clone()])
                };
                let title = match (kind, sequence) {
                    ("HOLIDAY", "START") => format!("{title} Begins"),
                    ("HOLIDAY", "END") => format!("{title} Ends"),
                    ("RAID_LOCKOUT", _) => format!("{} Unlocks", event.title),
                    ("RAID_RESET", _) => format!("{} Resets", event.title),
                    _ => title.clone(),
                };
                let icon =
                    icon_id(&parts[3]).or_else(|| player_event.then_some(event.icon).flatten());
                let banner = if kind == "HOLIDAY"
                    && number(&raw_event["nSeq"], 3, u32::MAX as u64).is_some()
                    && !flag(&raw_event["nb"])
                {
                    icon
                } else {
                    None
                };
                let minute = current_time
                    .map(|t| t.hour() * 60 + t.minute())
                    .unwrap_or(0);
                days[(day - 1) as usize].push(DayEvent {
                    order: (ongoing, minute, index),
                    title,
                    subtitle,
                    icon,
                    event: event.clone(),
                    invitation,
                    banner,
                });
            }
        }
        for day in &mut days {
            day.sort_by_key(|event| event.order);
        }
        months.insert(
            (start.year(), start.month()),
            Month {
                start,
                days,
                first_weekday,
            },
        );
    }
    months.into_values().collect()
}

fn short_date(time: &glib::DateTime) -> String {
    format!("{}/{:02}", time.month(), time.day_of_month())
}

fn event(
    doc: &Value,
    raw: &Value,
    words: &Words<'_>,
    title: &str,
    kind: &str,
    byline: &str,
    start: Option<&glib::DateTime>,
    end: Option<&glib::DateTime>,
) -> Entry {
    let mut result = Entry::named(title.into());
    result.icon = icon_id(&raw["icon"]);
    if kind == "HOLIDAY" {
        let id = raw["id"]
            .as_u64()
            .map(|id| id.to_string())
            .unwrap_or_default();
        let holiday = &doc["hol"][id.as_str()];
        result.title = or(word(&holiday["name"]), || result.title.clone());
        result.icon = icon_id(&holiday["tex"]).or(result.icon);
        result.details.push(text(&holiday["desc"], 2000));
        for (name, time) in [("Begins:", start), ("Ends:", end)] {
            if let Some(time) = time {
                result.details.push(format!(
                    "{name} {}  {}",
                    short_date(time),
                    words.clock(Some(time))
                ));
            }
        }
    } else if matches!(kind, "RAID_LOCKOUT" | "RAID_RESET") {
        if let Some(difficulty) = raw["diff"].as_str().filter(|s| !s.is_empty()) {
            result.title.push_str(&format!(
                " ({})",
                clean(&Value::String(difficulty.into()), 256, false)
            ));
        }
        if start.is_some() {
            let clock = words.clock(start);
            let name = &result.title;
            result.details.push(if kind == "RAID_RESET" {
                format!("{name} resets at {clock}.")
            } else {
                format!("Your {name} instance unlocks at {clock}.")
            });
        }
    } else {
        let key = text(&raw["k"], 256);
        let detail = &doc["det"][key.as_str()];
        let dungeon = &detail["dun"];
        result.icon = icon_id(&dungeon["icon"]).or(result.icon);
        let kind_index = number(detail.get("et").unwrap_or(&raw["et"]), 0, 4);
        let venue = word(&dungeon["t"]);
        let kind_name = kind_index
            .map(|index| ["Raid", "Dungeon", "PvP", "Meeting", "Other"][index as usize])
            .map(|name| {
                words.get(
                    &format!("CALENDAR_TYPE_{}", name.to_ascii_uppercase()),
                    name,
                )
            })
            .unwrap_or_default();
        let venue = if !kind_name.is_empty() && !venue.is_empty() {
            format!("{kind_name} - {venue}")
        } else {
            or(kind_name, || venue)
        };
        result.details.push(venue);
        if let Some(start) = start {
            result.details.push(joined([
                long_date(start, words.strings),
                words.clock(Some(start)),
            ]));
        }
        result.details.extend([
            byline.into(),
            words.status(&raw["inv"]),
            text(&detail["desc"], 2000),
        ]);
        if matches!(kind, "PLAYER" | "GUILD_EVENT" | "COMMUNITY_EVENT") {
            if !detail.is_object() {
                result
                    .details
                    .push(words.get("RETRIEVING_INVITE_LIST", "Retrieving invite list"));
            }
            for invite in rows(&detail["inv"], 100) {
                let name = or(word(&invite["n"]), || "?".into());
                let name = match invite["mod"].as_str() {
                    Some("CREATOR") => format!("{name} (Creator)"),
                    Some("MODERATOR") => format!("{name} (Moderator)"),
                    _ => name,
                };
                result
                    .details
                    .push(joined([name, words.status(&invite["s"])]));
            }
        }
        if flag(&raw["lock"]) {
            result.title.push_str(" (Locked)");
        }
        if ["acc", "ten", "dec", "sig", "rem"]
            .iter()
            .any(|key| number(&raw["ans"][*key], 1, 38).is_some())
        {
            result.details.push("Respond to invitations in WoW.".into());
        }
    }
    result
}

fn month_name(strings: &Value, month: usize) -> String {
    or(word(&strings["months"][month]), || MONTHS[month].into())
}

fn weekday_name(strings: &Value, weekday: usize) -> String {
    or(word(&strings["weekdays"][weekday]), || {
        WEEKDAYS[weekday].into()
    })
}

fn long_date(date: &glib::DateTime, strings: &Value) -> String {
    format!(
        "{}, {} {} {}",
        weekday_name(strings, date.day_of_week() as usize % 7),
        month_name(strings, date.month() as usize - 1),
        date.day_of_month(),
        date.year()
    )
}

pub(super) fn render(doc: &Value, art: &Art) -> gtk::Widget {
    let page = column(8, &["armada-calendar"]);
    page.set_vexpand(true);
    let words = Words {
        strings: &doc["str"],
        military: flag(&doc["mil"]),
    };
    let disabled = if flag(&doc["off"]) {
        "The calendar is switched off on this realm."
    } else if doc["api"].as_bool() == Some(false) {
        "The calendar is unavailable in this WoW client."
    } else {
        ""
    };
    if !disabled.is_empty() {
        add_text(&page, disabled, &["calendar-status"]);
        return page.upcast();
    }
    let months = months(doc, &words);
    if flag(&doc["secret"]) {
        add_text(
            &page,
            if months.is_empty() {
                "WoW has temporarily hidden the calendar."
            } else {
                "WoW has temporarily hidden the calendar. Showing the last available data."
            },
            &["calendar-status"],
        );
    } else if months.is_empty() {
        add_text(
            &page,
            "Waiting for the calendar from WoW.",
            &["calendar-status"],
        );
    }
    if months.is_empty() {
        return page.upcast();
    }

    let today = time(&doc["now"]);
    let current_month = today.as_ref().and_then(|day| {
        months.iter().position(|month| {
            day.year() == month.start.year() && day.month() == month.start.month()
        })
    });
    let day = current_month
        .and(today.as_ref())
        .map(|day| day.day_of_month() as usize - 1)
        .unwrap_or(0);
    let month = current_month.unwrap_or_else(|| if months.len() > 1 { 1 } else { 0 });
    let day = day.min(months[month].days.len() - 1);
    let body = gtk::Grid::builder()
        .column_homogeneous(true)
        .vexpand(true)
        .build();
    let calendar = column(4, &[]);
    let bar = row(4, &["calendar-month-bar"]);
    let previous = button("◀", "calendar-arrow");
    let next = button("▶", "calendar-arrow");
    accessible(&previous, "Previous month");
    accessible(&next, "Next month");
    let month_name_label = label("", &["room-title", "calendar-month-name"]);
    month_name_label.set_hexpand(true);
    month_name_label.set_xalign(0.5);
    bar.append(&previous);
    bar.append(&month_name_label);
    bar.append(&next);
    calendar.append(&bar);
    let month_grid = gtk::Grid::builder()
        .column_homogeneous(true)
        .column_spacing(2)
        .row_spacing(2)
        .vexpand(true)
        .build();
    calendar.append(&month_grid);
    body.attach(
        &framed(&calendar, art.kit("pane_left"), "room-list-pane", 1.),
        0,
        0,
        8,
        1,
    );

    let sidebar = column(12, &["calendar-details"]);
    let choices = column(5, &[]);
    let scheduled = gtk::CheckButton::with_label("Scheduled events");
    let ongoing = gtk::CheckButton::with_label("Ongoing events");
    choices.append(&scheduled);
    choices.append(&ongoing);
    scheduled.set_active(true);
    ongoing.set_active(true);
    let filter = styled(
        gtk::MenuButton::builder()
            .label(words.get("CALENDAR_FILTERS", "Filters"))
            .build(),
        &["calendar-filter"],
    );
    let popover = gtk::Popover::builder().child(&choices).build();
    filter.set_popover(Some(&popover));
    sidebar.append(&filter);
    let detail = column(8, &[]);
    sidebar.append(&scroller(&detail));
    body.attach(
        &framed(&sidebar, art.kit("pane_right"), "room-detail-pane", 1.),
        8,
        0,
        5,
        1,
    );
    page.append(&body);

    let state = Rc::new(Calendar {
        months,
        today,
        first: number(&doc["first"], 1, 7).unwrap_or(1) as i32 - 1,
        month_names: std::array::from_fn(|i| month_name(words.strings, i)),
        weekday_names: std::array::from_fn(|i| weekday_name(words.strings, i)),
        ongoing_label: words.get("CALENDAR_TOOLTIP_ONGOING", "Ongoing"),
        selection: Cell::new(Selection {
            month,
            day,
            event: None,
        }),
        show_scheduled: Cell::new(true),
        show_ongoing: Cell::new(true),
        art: art.clone(),
        month_grid: month_grid.downgrade(),
        month_name: month_name_label.downgrade(),
        previous: previous.downgrade(),
        next: next.downgrade(),
        detail: detail.downgrade(),
    });
    for (control, step) in [(previous, -1), (next, 1)] {
        let state = state.clone();
        control.connect_clicked(move |_| {
            let current = state.selection.get();
            let month = current
                .month
                .saturating_add_signed(step)
                .min(state.months.len() - 1);
            let day = current.day.min(state.months[month].days.len() - 1);
            state.selection.set(Selection {
                month,
                day,
                event: None,
            });
            state.render_month(false);
        });
    }
    for (control, ongoing) in [(scheduled, false), (ongoing, true)] {
        let state = state.clone();
        control.connect_toggled(move |control| {
            if ongoing {
                state.show_ongoing.set(control.is_active());
            } else {
                state.show_scheduled.set(control.is_active());
            }
            state.close_event();
        });
    }
    let key = gtk::EventControllerKey::new();
    key.set_propagation_phase(gtk::PropagationPhase::Capture);
    {
        let state = state.clone();
        key.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape && state.selection.get().event.is_some() {
                state.close_event();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
    }
    page.add_controller(key);
    state.render_month(false);
    page.upcast()
}

impl Calendar {
    fn render_month(self: &Rc<Self>, focus_day: bool) {
        let (Some(grid), Some(name), Some(previous), Some(next)) = (
            self.month_grid.upgrade(),
            self.month_name.upgrade(),
            self.previous.upgrade(),
            self.next.upgrade(),
        ) else {
            return;
        };
        while let Some(child) = grid.first_child() {
            grid.remove(&child);
        }
        let selected = self.selection.get();
        let month = &self.months[selected.month];
        name.set_label(&format!(
            "{} {}",
            self.month_names[month.start.month() as usize - 1],
            month.start.year()
        ));
        previous.set_sensitive(selected.month > 0);
        next.set_sensitive(selected.month + 1 < self.months.len());
        for i in 0..7 {
            let text = &self.weekday_names[(self.first + i) as usize % 7];
            let name = label(text, &["calendar-weekday"]);
            name.set_ellipsize(gtk::pango::EllipsizeMode::End);
            name.set_tooltip_text(Some(text));
            grid.attach(&name, i, 0, 1, 1);
        }
        let lead = (month.first_weekday - self.first).rem_euclid(7);
        for i in 0..42 {
            let Ok(date) = month.start.add_days(i - lead) else {
                continue;
            };
            let day = date.day_of_month() as usize - 1;
            let target = self.months.iter().position(|m| {
                m.start.year() == date.year()
                    && m.start.month() == date.month()
                    && day < m.days.len()
            });
            let current = target == Some(selected.month);
            let events = if current { &month.days[day][..] } else { &[] };
            let is_selected = current && selected.day == day;
            let today = self.today.as_ref().is_some_and(|today| {
                today.year() == date.year() && today.day_of_year() == date.day_of_year()
            });
            let title = format!(
                "{}, {} {} {}",
                self.weekday_names[(self.first + i % 7) as usize % 7],
                self.month_names[date.month() as usize - 1],
                day + 1,
                date.year()
            );
            let mut hint = title;
            let control = styled(gtk::Button::new(), &["calendar-day", "room-paper"]);
            control.set_vexpand(true);
            let details = column(2, &[]);
            add_text(&details, &(day + 1).to_string(), &["calendar-day-number"]);
            if !events.is_empty() {
                hint.push_str(&format!(
                    " · {} event{}",
                    events.len(),
                    if events.len() == 1 { "" } else { "s" }
                ));
                let marks = row(2, &[]);
                for event in events.iter().take(4) {
                    if let Some(texture) = self.art.icon(event.icon) {
                        marks.append(&image(&texture, 13));
                    } else {
                        add_text(&marks, "●", &["calendar-marker"]);
                    }
                }
                if events.iter().any(|event| event.invitation) {
                    add_text(&marks, "!", &["calendar-marker"]);
                    hint.push_str(" · Pending invitation");
                }
                details.append(&marks);
            }
            if !current {
                control.add_css_class("calendar-other");
            }
            if today {
                control.add_css_class("calendar-today");
                hint.push_str(" · Today");
            }
            if is_selected {
                control.add_css_class("calendar-selected");
                hint.push_str(" · Selected");
            }
            accessible(&control, &hint);
            control.set_tooltip_text(Some(&hint));
            if let Some(target) = target {
                let state = self.clone();
                control.connect_clicked(move |_| {
                    state.selection.set(Selection {
                        month: target,
                        day,
                        event: None,
                    });
                    state.render_month(true);
                });
            } else {
                control.set_sensitive(false);
            }
            let banner = events.iter().find_map(|event| event.banner);
            control.set_child(Some(&framed(
                &details,
                self.art.icon(banner),
                "calendar-day-face",
                1.,
            )));
            grid.attach(&control, i % 7, i / 7 + 1, 1, 1);
            if focus_day && is_selected {
                control.grab_focus();
            }
        }
        self.render_day(None);
    }

    fn close_event(self: &Rc<Self>) {
        let mut selected = self.selection.get();
        let previous = selected.event.take();
        self.selection.set(selected);
        self.render_day(previous);
    }

    fn render_day(self: &Rc<Self>, restore_focus: Option<usize>) {
        let Some(detail) = self.detail.upgrade() else {
            return;
        };
        clear(&detail);
        let selection = self.selection.get();
        let month = &self.months[selection.month];
        let events = &month.days[selection.day];
        let index = (month.first_weekday as usize + selection.day) % 7;
        let date = format!(
            "{}, {} {} {}",
            self.weekday_names[index],
            self.month_names[month.start.month() as usize - 1],
            selection.day + 1,
            month.start.year()
        );
        add_text(&detail, &date, &["calendar-date"]);
        if let Some(event) = selection.event.and_then(|index| events.get(index)) {
            let back = button("Back to day", "home-rail");
            let state = self.clone();
            back.connect_clicked(move |_| state.close_event());
            detail.append(&back);
            let head = row(6, &[]);
            if let Some(icon) = self.art.icon(event.event.icon) {
                head.append(&image(&icon, 36));
            }
            add_text(&head, &event.event.title, &["calendar-event-title"]);
            detail.append(&head);
            for line in &event.event.details {
                add_text(&detail, line, &[]);
            }
            back.grab_focus();
            return;
        }
        let mut shown = false;
        let mut ongoing_header = false;
        for (index, event) in events.iter().enumerate() {
            let ongoing = event.order.0;
            if !(if ongoing {
                self.show_ongoing.get()
            } else {
                self.show_scheduled.get()
            }) {
                continue;
            }
            if ongoing && !ongoing_header {
                add_text(&detail, &self.ongoing_label, &["calendar-date"]);
                ongoing_header = true;
            }
            shown = true;
            let control = styled(gtk::Button::new(), &["calendar-event"]);
            accessible(&control, &event.title);
            let face = row(8, &[]);
            if let Some(texture) = self.art.icon(event.icon) {
                face.append(&image(&texture, 36));
            }
            let content = column(2, &[]);
            add_text(&content, &event.title, &["calendar-event-title"]);
            add_text(&content, &event.subtitle, &["calendar-muted"]);
            face.append(&content);
            control.set_child(Some(&face));
            let state = self.clone();
            control.connect_clicked(move |_| {
                state.selection.set(Selection {
                    event: Some(index),
                    ..selection
                });
                state.render_day(None);
            });
            detail.append(&control);
            if restore_focus == Some(index) {
                control.grab_focus();
            }
        }
        if !shown {
            add_text(
                &detail,
                if events.is_empty() {
                    "Nothing on this day."
                } else {
                    "No events match these filters."
                },
                &["calendar-muted"],
            );
        }
    }
}

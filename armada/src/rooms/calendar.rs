use super::{
    Art, Entry, GOLD, INK, MUTED, Pane, action, add_text, clean, entry_detail, flag, heading, hint,
    icon_id, image_at, joined, list, note, number, or, pane_scroll, panel, press, rows, tab, tabs,
    word,
};
use chrono::{Datelike, Days, NaiveDate, NaiveDateTime, Timelike};
use iced::widget::{Column, Space, column, container, row, text};
use iced::{Fill, Length};
use serde_json::Value;
use std::collections::BTreeMap;
use std::rc::Rc;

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
    order: (bool, u32, u64),
    title: String,
    subtitle: String,
    icon: Option<u32>,
    event: Rc<Entry>,
    invitation: bool,
    banner: Option<u32>,
}

struct Month {
    start: NaiveDate,
    days: Vec<Vec<DayEvent>>,
    first_weekday: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventKey {
    order: (bool, u32, u64),
    title: String,
}

impl DayEvent {
    fn key(&self) -> EventKey {
        EventKey {
            order: self.order,
            title: self.title.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Message {
    Day(NaiveDate),
    Event(NaiveDate, Option<EventKey>),
    Scheduled(bool),
    Ongoing(bool),
}

pub struct State {
    date: Option<NaiveDate>,
    event: Option<EventKey>,
    scheduled: bool,
    ongoing: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            date: None,
            event: None,
            scheduled: true,
            ongoing: true,
        }
    }
}

impl State {
    pub fn update(&mut self, message: Message) {
        match message {
            Message::Day(day) => {
                self.date = Some(day);
                self.event = None;
            }
            Message::Event(day, event) => {
                self.date = Some(day);
                self.event = event;
            }
            Message::Scheduled(shown) => {
                self.scheduled = shown;
                self.event = None;
            }
            Message::Ongoing(shown) => {
                self.ongoing = shown;
                self.event = None;
            }
        }
    }

    pub fn dismiss_detail(&mut self) -> bool {
        self.event.take().is_some()
    }
}

struct Words<'a> {
    strings: &'a Value,
    military: bool,
}

impl Words<'_> {
    fn get(&self, key: &str, fallback: &str) -> String {
        or(clean(&self.strings[key], 512, false), || fallback.into())
    }

    fn clock(&self, time: Option<&NaiveDateTime>) -> String {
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

fn date(value: &Value, day: u64) -> Option<NaiveDateTime> {
    let year = number(&value["y"], 2, 9998)? as i32;
    let month = number(&value["m"], 1, 12)? as u32;
    let hour = number(&value["h"], 0, 23).unwrap_or(0) as u32;
    let minute = number(&value["mi"], 0, 59).unwrap_or(0) as u32;
    NaiveDate::from_ymd_opt(year, month, day as u32)?.and_hms_opt(hour, minute, 0)
}

fn time(value: &Value) -> Option<NaiveDateTime> {
    date(value, number(&value["d"], 1, 31)?)
}

fn event_text(value: &Value, limit: usize) -> String {
    if let Some(value) = value.as_str().filter(|s| s.contains("|n")) {
        return clean(&Value::String(value.replace("|n", "\n")), limit, false);
    }
    clean(value, limit, false)
}

fn months(doc: &Value, words: &Words<'_>) -> Vec<Month> {
    let mut months = BTreeMap::new();
    for raw in rows(&doc["months"], 4) {
        let Some(start) = date(raw, 1).map(|date| date.date()) else {
            continue;
        };
        let Some(size) = number(&raw["n"], 1, 31).filter(|days| date(raw, *days).is_some()) else {
            continue;
        };
        let mut days = vec![Vec::new(); size as usize];
        let first_weekday = number(&raw["wd1"], 1, 7)
            .map(|day| day as i32 - 1)
            .unwrap_or_else(|| start.weekday().num_days_from_sunday() as i32);
        for raw_event in rows(&raw["ev"], size as usize * 60) {
            let title = event_text(&raw_event["t"], 256);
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

fn short_date(time: &NaiveDateTime) -> String {
    format!("{}/{:02}", time.month(), time.day())
}

fn event(
    doc: &Value,
    raw: &Value,
    words: &Words<'_>,
    title: &str,
    kind: &str,
    byline: &str,
    start: Option<&NaiveDateTime>,
    end: Option<&NaiveDateTime>,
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
        result.details.push(event_text(&holiday["desc"], 2000));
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
        let key = event_text(&raw["k"], 256);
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
            event_text(&detail["desc"], 2000),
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

fn long_date(date: &NaiveDateTime, strings: &Value) -> String {
    format!(
        "{}, {} {} {}",
        weekday_name(strings, date.weekday().num_days_from_sunday() as usize),
        month_name(strings, date.month() as usize - 1),
        date.day(),
        date.year()
    )
}

pub(super) fn view<'a>(doc: &Value, art: &Art, state: &State) -> Pane<'a> {
    let mut page = column![].spacing(8).height(Fill);
    let words = Words {
        strings: &doc["str"],
        military: flag(&doc["mil"]),
    };
    if flag(&doc["off"]) {
        return panel(note("The calendar is switched off on this realm."))
            .height(Fill)
            .into();
    }
    if doc["api"].as_bool() == Some(false) {
        return panel(note("The calendar is unavailable in this WoW client."))
            .height(Fill)
            .into();
    }

    let months = months(doc, &words);
    if flag(&doc["secret"]) {
        page = page.push(note(if months.is_empty() {
            "WoW has temporarily hidden the calendar."
        } else {
            "WoW has temporarily hidden the calendar. Showing the last available data."
        }));
    } else if months.is_empty() {
        page = page.push(note("Waiting for the calendar from WoW."));
    }
    if months.is_empty() {
        return page.into();
    }

    let today = time(&doc["now"]).map(|date| date.date());
    let month_index = |date: NaiveDate| {
        months.iter().position(|month| {
            date.year() == month.start.year()
                && date.month() == month.start.month()
                && date.day() as usize <= month.days.len()
        })
    };
    let selected = state
        .date
        .filter(|day| month_index(*day).is_some())
        .or_else(|| today.filter(|day| month_index(*day).is_some()))
        .unwrap_or_else(|| months[usize::from(months.len() > 1)].start);
    let index = month_index(selected).unwrap_or(0);
    let month = &months[index];
    let same_day = |month: &Month| {
        month.start + Days::new(u64::from(selected.day()).min(month.days.len() as u64) - 1)
    };
    let go = |caption, target: Option<&Month>| {
        let control = action(text(caption).size(14), false);
        match target {
            Some(month) => press(
                control,
                super::Message::Calendar(Message::Day(same_day(month))),
            ),
            None => control.into(),
        }
    };
    let bar = row![
        go(
            "‹ Previous",
            index.checked_sub(1).and_then(|i| months.get(i))
        ),
        heading(format!(
            "{} {}",
            month_name(words.strings, month.start.month0() as usize),
            month.start.year()
        ))
        .width(Fill)
        .align_x(iced::alignment::Horizontal::Center),
        go("Next ›", months.get(index + 1)),
    ]
    .spacing(4)
    .align_y(iced::Alignment::Center);
    let first_weekday = number(&doc["first"], 1, 7).unwrap_or(1) as i32 - 1;
    let weekday_labels = row((0..7).map(|i| {
        let name = weekday_name(words.strings, ((first_weekday + i) % 7) as usize);
        let short: String = name.chars().take(3).collect();
        hint(container(note(short)).center_x(Fill), name)
    }))
    .spacing(3);
    let lead = (month.first_weekday - first_weekday).rem_euclid(7);
    let mut grid = column![bar, weekday_labels].spacing(4);
    for week in 0..6 {
        let days = row((0..7).map(|weekday| {
            let offset = week * 7 + weekday - lead;
            let day = if offset >= 0 {
                month.start.checked_add_days(Days::new(offset as u64))
            } else {
                month
                    .start
                    .checked_sub_days(Days::new(offset.unsigned_abs() as u64))
            };
            let Some(day) = day else {
                return Space::with_width(Fill).into();
            };
            let target = month_index(day);
            let events = if target == Some(index) {
                &month.days[day.day0() as usize][..]
            } else {
                &[]
            };
            calendar_day(
                day,
                today,
                selected,
                target,
                events,
                art,
                &words,
                (first_weekday + weekday) as usize % 7,
            )
        }))
        .spacing(3);
        grid = grid.push(days);
    }
    let filters = tabs([
        tab(
            "Scheduled events",
            state.scheduled,
            super::Message::Calendar(Message::Scheduled(!state.scheduled)),
        ),
        tab(
            "Ongoing events",
            state.ongoing,
            super::Message::Calendar(Message::Ongoing(!state.ongoing)),
        ),
    ]);
    let day = selected.day0() as usize;
    let date = format!(
        "{}, {} {} {}",
        weekday_name(words.strings, (month.first_weekday as usize + day) % 7),
        month_name(words.strings, selected.month0() as usize),
        selected.day(),
        selected.year(),
    );
    let event = state
        .event
        .as_ref()
        .filter(|_| state.date == Some(selected));
    let detail = day_details(&month.days[day], selected, event, state, &words, art);
    let sidebar = column![heading(date).size(16), filters, pane_scroll(detail),]
        .spacing(8)
        .height(Fill);
    page.push(
        row![
            panel(pane_scroll(grid)).width(Length::FillPortion(8)),
            panel(sidebar).width(Length::FillPortion(5)),
        ]
        .spacing(8)
        .height(Fill),
    )
    .into()
}

fn calendar_day<'a>(
    day: NaiveDate,
    today: Option<NaiveDate>,
    selected: NaiveDate,
    target: Option<usize>,
    events: &[DayEvent],
    art: &Art,
    words: &Words<'_>,
    weekday: usize,
) -> Pane<'a> {
    let numeric = text(day.day().to_string())
        .size(15)
        .color(if today == Some(day) {
            GOLD
        } else if target.is_some() {
            INK
        } else {
            MUTED
        });
    let mut face = column![numeric].spacing(3);
    let mut description = format!(
        "{}, {} {} {}",
        weekday_name(words.strings, weekday),
        month_name(words.strings, day.month0() as usize),
        day.day(),
        day.year()
    );
    if !events.is_empty() {
        let invitation = events.iter().any(|event| event.invitation);
        description.push_str(&format!(
            " · {} {}",
            events.len(),
            if events.len() == 1 { "event" } else { "events" }
        ));
        if invitation {
            description.push_str(" · Pending invitation");
        }
        let mut marks = row![].spacing(2);
        for event in events.iter().take(3) {
            let marker = art.icon(event.banner.or(event.icon));
            marks = if let Some(marker) = marker {
                marks.push(image_at(marker, 11))
            } else {
                marks.push(text("•").size(11).color(GOLD))
            };
        }
        if invitation {
            marks = marks.push(text("!").size(11).color(GOLD));
        }
        face = face.push(marks);
    }
    if today == Some(day) {
        description.push_str(" · Today");
    }
    let control = action(face, day == selected)
        .width(Fill)
        .height(52)
        .padding([4, 5]);
    let control = if target.is_some() {
        press(control, super::Message::Calendar(Message::Day(day)))
    } else {
        control.into()
    };
    hint(control, description)
}

fn day_details<'a>(
    events: &[DayEvent],
    day: NaiveDate,
    event: Option<&EventKey>,
    state: &State,
    words: &Words<'_>,
    art: &Art,
) -> Column<'a, super::Message> {
    if let Some(event) = event.and_then(|key| events.iter().find(|event| event.key() == *key)) {
        return column![
            tab(
                "Back to day",
                false,
                super::Message::Calendar(Message::Event(day, None))
            ),
            entry_detail(&event.event, art, false),
        ]
        .spacing(9);
    }
    let mut detail = column![].spacing(6);
    let mut shown_ongoing = false;
    let mut shown = false;
    for event in events {
        let ongoing = event.order.0;
        if (ongoing && !state.ongoing) || (!ongoing && !state.scheduled) {
            continue;
        }
        if ongoing && !shown_ongoing {
            detail =
                detail.push(heading(words.get("CALENDAR_TOOLTIP_ONGOING", "Ongoing")).size(15));
            shown_ongoing = true;
        }
        shown = true;
        let mut face = row![].spacing(6).align_y(iced::Alignment::Center);
        if let Some(icon) = art.icon(event.icon) {
            face = face.push(image_at(icon, 26));
        }
        let mut words = column![text(event.title.clone())].spacing(3);
        add_text(&mut words, event.subtitle.clone(), MUTED);
        face = face.push(words);
        detail = detail.push(press(
            action(face, false).width(Fill),
            super::Message::Calendar(Message::Event(day, Some(event.key()))),
        ));
    }
    if !shown {
        detail = detail.push(note(if events.is_empty() {
            "Nothing on this day."
        } else {
            "No events match these filters."
        }));
    }
    detail
}

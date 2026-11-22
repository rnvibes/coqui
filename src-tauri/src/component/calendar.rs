//! The calendar as components: a panel in the sidebar (tabs over lists of months, weeks and days) and a view in the main
//! page (a grid of days, of days by hours, or of one day by hours). All of them are drawn around one date, the focus:
//! what a list marks as current, what a list lists (the weeks of the focus's year, the days of its month) and what the
//! view shows. The page keeps the focus and gives it to every drawing; a row or a button says in `data-cal-*` attributes
//! what the focus becomes when it is pressed.
//!
//! Weeks begin on Sunday, and week 1 is the one that holds 1 January.

use std::collections::BTreeMap;

use jiff::{civil::Date, tz::TimeZone, Timestamp, ToSpan};

use super::sidebar::label_of;
use super::{CQComponent, Cx};
use crate::markup::Vault;
use crate::node::Node;
use crate::query::{Cond, Query, MAX_LIMIT};

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// What a list lists, and what a view shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Unit {
    Month,
    Week,
    Day,
}

impl Unit {
    fn of(cx: &Cx) -> Result<Unit, String> {
        match cx.param("unit").map(str::to_lowercase).as_deref() {
            Some("month") => Ok(Unit::Month),
            Some("week") => Ok(Unit::Week),
            Some("day") => Ok(Unit::Day),
            Some(other) => Err(format!("\"{}\": `unit` is month, week or day, not `{other}`", cx.note.title)),
            None => Err(format!("\"{}\" needs a `unit`: month, week or day", cx.note.title)),
        }
    }
    fn name(self) -> &'static str {
        match self {
            Unit::Month => "month",
            Unit::Week => "week",
            Unit::Day => "day",
        }
    }
}

fn day(y: i16, m: i8, d: i8) -> Date {
    Date::new(y, m, d).expect("a real date")
}

/// The Sunday on or before `d`.
fn sunday_of(d: Date) -> Date {
    d.saturating_sub(i32::from(d.weekday().to_sunday_zero_offset()).days())
}

/// The week of its year that `d` is in: 1 is the week with 1 January.
fn week_of(d: Date) -> i32 {
    let jan1 = day(d.year(), 1, 1);
    (i32::from(jan1.weekday().to_sunday_zero_offset()) + i32::from(d.day_of_year()) - 1) / 7 + 1
}

fn weeks_in(year: i16) -> i32 {
    week_of(day(year, 12, 31))
}

/// The first and last days of week `w` of `year`, within the year (the first week may begin in the days before it, and
/// the last may end after it; they are cut at the year's ends).
fn week_days(year: i16, w: i32) -> (Date, Date) {
    let jan1 = day(year, 1, 1);
    let sunday = sunday_of(jan1).saturating_add((7 * (w - 1)).days());
    (sunday.max(jan1), sunday.saturating_add(6.days()).min(day(year, 12, 31)))
}

fn days_in(year: i16, month: i8) -> i8 {
    day(year, month, 1).days_in_month()
}

fn short(d: Date) -> String {
    format!("{} {}", &MONTHS[d.month() as usize - 1][..3], d.day())
}

fn button(label: &str, class: &str, unit: Unit, focus: Date, title: String) -> Node {
    Node::el_attrs(
        "a",
        vec![
            ("href", "#".into()),
            ("role", "button".into()),
            ("class", class.into()),
            ("title", title),
            ("data-cal-view", unit.name().into()),
            ("data-cal-focus", focus.to_string()),
        ],
        vec![Node::text(label)],
    )
}

/// The panel: tabs over the lists under it, one list to a tab. The page shows the tab it last had open.
pub struct CalendarTabs;

impl CQComponent for CalendarTabs {
    fn name(&self) -> &'static str {
        "calendar-tabs"
    }
    fn params(&self) -> &'static [&'static str] {
        &["icon", "order"]
    }
    fn draw(&self, cx: &Cx) -> Result<Node, String> {
        let parts = cx.parts();
        let tabs: Vec<Node> = parts
            .iter()
            .enumerate()
            .map(|(i, place)| {
                Node::el_attrs(
                    "a",
                    vec![
                        ("href", "#".into()),
                        ("role", "tab".into()),
                        ("class", "calendar-tab".into()),
                        ("aria-selected", (i == 0).to_string()),
                        ("data-cal-tab", place.clone()),
                    ],
                    vec![Node::text(label_of(cx, place))],
                )
            })
            .collect();
        let lists: Vec<Node> = parts
            .iter()
            .enumerate()
            .map(|(i, place)| {
                let mut attrs = vec![("class", "calendar-tab-panel".to_string()), ("data-cal-tab-panel", place.clone())];
                if i > 0 {
                    attrs.push(("hidden", String::new()));
                }
                Node::el_attrs("div", attrs, vec![cx.draw(place)])
            })
            .collect();
        Ok(Node::el_attrs(
            "div",
            vec![("class", "calendar-panel".into()), ("data-location", cx.location.to_string())],
            vec![
                Node::el_attrs("p", vec![("class", "calendar-year".into())], vec![Node::text(cx.focus().year().to_string())]),
                Node::el_attrs("div", vec![("class", "calendar-tabs".into()), ("role", "tablist".into())], tabs),
                Node::Fragment(lists),
            ],
        ))
    }
}

/// A list of the months of the focus's year, the weeks of it, or the days of its month. A row is pressed to look at it.
pub struct CalendarList;

impl CQComponent for CalendarList {
    fn name(&self) -> &'static str {
        "calendar-list"
    }
    fn params(&self) -> &'static [&'static str] {
        &["unit"]
    }
    fn draw(&self, cx: &Cx) -> Result<Node, String> {
        let unit = Unit::of(cx)?;
        let focus = cx.focus();
        let today = cx.today();
        let year = focus.year();
        // each row: what it says, what the focus becomes, the days it holds (to mark the focus and today)
        let rows: Vec<(String, Option<String>, Date, (Date, Date))> = match unit {
            Unit::Month => (1..=12i8).map(|m| (MONTHS[m as usize - 1].to_string(), None, day(year, m, 1), (day(year, m, 1), day(year, m, days_in(year, m))))).collect(),
            Unit::Week => (1..=weeks_in(year))
                .map(|w| {
                    let (first, last) = week_days(year, w);
                    (format!("Week {w}"), Some(format!("{} – {}", short(first), short(last))), first, (first, last))
                })
                .collect(),
            Unit::Day => {
                let month = focus.month();
                (1..=days_in(year, month))
                    .map(|d| {
                        let date = day(year, month, d);
                        (format!("{d} {}", DAYS[date.weekday().to_sunday_zero_offset() as usize]), None, date, (date, date))
                    })
                    .collect()
            }
        };
        let items: Vec<Node> = rows
            .into_iter()
            .map(|(label, note, target, (first, last))| {
                let mut class = String::from("calendar-row");
                if first <= focus && focus <= last {
                    class.push_str(" cal-current");
                }
                if first <= today && today <= last {
                    class.push_str(" cal-today");
                }
                let mut kids = vec![Node::text(label)];
                if let Some(note) = note {
                    kids.push(Node::text(" "));
                    kids.push(Node::el_attrs("small", vec![("class", "calendar-row-note".into())], vec![Node::text(note)]));
                }
                let link = Node::el_attrs(
                    "a",
                    vec![("href", "#".into()), ("data-cal-view", unit.name().into()), ("data-cal-focus", target.to_string())],
                    kids,
                );
                Node::el_attrs("li", vec![("class", class)], vec![link])
            })
            .collect();
        Ok(Node::el_attrs(
            "ul",
            vec![("class", "calendar-list".into()), ("data-location", cx.location.to_string()), ("data-cal-unit", unit.name().into())],
            items,
        ))
    }
}

/// One event in a day: the note it is, and when in the day it begins and ends.
struct Event {
    id: String,
    title: String,
    /// When it begins in this day (the start of the day, if it began before), and when it ends there (the end of the day, if
    /// it goes on after).
    start: Timestamp,
    end: Timestamp,
    /// The span as the note has it, for the hover.
    whole: (Timestamp, Timestamp),
    /// It fills the day: a date with no time, or a span that covers the day.
    all_day: bool,
    /// What the note's `color` field says, if it is a colour.
    color: Option<String>,
}

/// A colour as a note writes it: a name, `#rrggbb`, or `rgb(...)`, `hsl(...)`. Anything else is not one, and is not
/// put in a page.
fn color_of(text: &str) -> Option<String> {
    let t = text.trim();
    let plain = !t.is_empty() && t.len() <= 40 && t.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'#' | b'(' | b')' | b',' | b'.' | b'%' | b' ' | b'-' | b'/'));
    plain.then(|| t.to_string())
}

/// An event that says when it begins and not when it ends lasts this long.
const DEFAULT_SECONDS: i64 = 3600;

/// The first value of a note's time field, as a span of seconds since the epoch: when it begins, and when it ends.
fn time_field(note: &crate::script::NoteData, name: &str) -> Option<(i64, i64)> {
    let (_, values) = note.fields.iter().find(|(k, _)| k == name)?;
    match values.first()? {
        crate::script::Val::Time { start, end } => Some((start.parse::<Timestamp>().ok()?.as_second(), end.parse::<Timestamp>().ok()?.as_second())),
        _ => None,
    }
}

/// The events of each day from `first` to `last`: every note with a `scheduled` span in the window, and each occurrence
/// of one that repeats (`every`, `until`), under each day it touches, by when it begins.
fn events_by_day(cx: &Cx, first: Date, last: Date, tz: &TimeZone) -> BTreeMap<Date, Vec<Event>> {
    let mut out: BTreeMap<Date, Vec<Event>> = BTreeMap::new();
    let (Some((win_start, _)), Some((_, win_end))) = (crate::calendar::day_utc_bounds(first, tz), crate::calendar::day_utc_bounds(last, tz)) else {
        return out;
    };
    let time_cond = Cond::TimeIntersects { field: "scheduled".into(), start: win_start.to_string(), end: win_end.to_string() };
    let query = Query { from: None, conds: vec![Cond::Or(vec![time_cond, Cond::Has("every".into())])], sort: None, desc: false, limit: Some(MAX_LIMIT) };
    let vault = crate::note::ConnVault::new(cx.scene.conn);
    let Ok(matched) = vault.select(&query) else {
        return out;
    };
    let fields = ["scheduled".to_string()];
    for (note, spans) in crate::calendar::note_spans(&matched, &fields, tz, win_start, win_end) {
        let color = note.fields.iter().find(|(k, _)| k == "color").and_then(|(_, v)| v.first()).and_then(|v| match v {
            crate::script::Val::Text(t) => color_of(t),
            _ => None,
        });
        // How long it lasts: from when it begins to what its `ends` field says (a date there is that whole day), and an hour if
        // it says nothing, or says a time that is not after the beginning. Each occurrence of one that repeats lasts the same.
        let begins = time_field(note, "scheduled");
        let lasts = match (begins, time_field(note, "ends")) {
            (Some((from, _)), Some((start, end))) => {
                let until = if end - start >= 24 * 3600 { end } else { start };
                (until > from).then_some(until - from)
            }
            _ => None,
        };
        for (start, end) in spans {
            // a time (to the minute) is a moment, and lasts as it is said to; a date, or a span, is as long as it is
            let end = match lasts {
                Some(seconds) => Timestamp::from_second(start.as_second() + seconds).unwrap_or(end),
                None if end.as_second() - start.as_second() < 24 * 3600 => Timestamp::from_second(start.as_second() + DEFAULT_SECONDS).unwrap_or(end),
                None => end,
            };
            let mut d = first;
            while d <= last {
                if let Some((from, to)) = crate::calendar::day_utc_bounds(d, tz) {
                    if from < end && start < to {
                        out.entry(d).or_default().push(Event {
                            id: note.id.clone(),
                            title: note.title.clone(),
                            start: start.max(from),
                            end: end.min(to),
                            whole: (start, end),
                            all_day: start <= from && end >= to,
                            color: color.clone(),
                        });
                    }
                }
                match d.tomorrow() {
                    Ok(next) => d = next,
                    Err(_) => break,
                }
            }
        }
    }
    for events in out.values_mut() {
        events.sort_by(|a, b| b.all_day.cmp(&a.all_day).then(a.start.cmp(&b.start)).then(a.title.cmp(&b.title)));
    }
    out
}

fn clock(at: Timestamp, tz: &TimeZone) -> String {
    at.to_zoned(tz.clone()).strftime("%-I:%M %p").to_string()
}

/// Minutes since midnight, in `tz`.
fn minutes(at: Timestamp, tz: &TimeZone) -> i32 {
    let t = at.to_zoned(tz.clone()).datetime().time();
    i32::from(t.hour()) * 60 + i32::from(t.minute())
}

/// The hover of an event: its whole span, and its title.
fn hover(e: &Event, tz: &TimeZone) -> String {
    if e.all_day {
        e.title.clone()
    } else {
        format!("{} – {}  {}", clock(e.whole.0, tz), clock(e.whole.1, tz), e.title)
    }
}

/// The values the page's styles read, as `name:value;` pairs in a `data-vars` attribute (the page sets each as the custom
/// property `--name`: the writer refuses custom properties in a `style`). An event's colour is added to them.
fn with_color(mut style: String, e: &Event) -> String {
    if let Some(c) = &e.color {
        style.push_str(&format!("ev:{c};"));
    }
    style
}

/// A line of an event in a month: its title, and when it begins at the right.
fn chip(e: &Event, tz: &TimeZone) -> Node {
    let mut kids = vec![Node::el_attrs("span", vec![("class", "cal-chip-title".into())], vec![Node::text(&e.title)])];
    if !e.all_day {
        kids.push(Node::el_attrs("span", vec![("class", "cal-chip-time".into())], vec![Node::text(clock(e.start, tz))]));
    }
    Node::el_attrs(
        "a",
        vec![("href", "#".into()), ("class", "cal-chip".into()), ("data-id", e.id.clone()), ("title", hover(e, tz)), ("data-vars", with_color(String::new(), e))],
        kids,
    )
}

/// Where each of a day's events goes beside the others: which lane it is in, and how many lanes there are where it is.
/// Events that overlap share the width; one that overlaps nothing has all of it.
fn lanes(spans: &[(i32, i32)]) -> Vec<(usize, usize)> {
    let mut out = vec![(0, 1); spans.len()];
    let mut cluster: Vec<usize> = Vec::new();
    let mut lane_ends: Vec<i32> = Vec::new();
    let mut cluster_end = i32::MIN;
    let close = |cluster: &mut Vec<usize>, lane_ends: &mut Vec<i32>, out: &mut Vec<(usize, usize)>| {
        for &i in cluster.iter() {
            out[i].1 = lane_ends.len().max(1);
        }
        cluster.clear();
        lane_ends.clear();
    };
    for (i, &(start, end)) in spans.iter().enumerate() {
        if start >= cluster_end {
            close(&mut cluster, &mut lane_ends, &mut out);
        }
        let lane = lane_ends.iter().position(|&e| e <= start).unwrap_or(lane_ends.len());
        if lane == lane_ends.len() {
            lane_ends.push(end);
        } else {
            lane_ends[lane] = end;
        }
        out[i].0 = lane;
        cluster.push(i);
        cluster_end = if cluster.len() == 1 { end } else { cluster_end.max(end) };
    }
    close(&mut cluster, &mut lane_ends, &mut out);
    out
}

fn day_class(base: &str, d: Date, cx: &Cx) -> String {
    let mut class = base.to_string();
    if d == cx.today() {
        class.push_str(" cal-today");
    }
    if d == cx.focus() {
        class.push_str(" cal-focus");
    }
    class
}

fn hour_label(h: i8) -> String {
    match h {
        0 => "12 AM".into(),
        1..=11 => format!("{h} AM"),
        12 => "12 PM".into(),
        _ => format!("{} PM", h - 12),
    }
}

/// The main view: a month as a grid of days, a week as days by hours, a day as hours. It says which date is in focus, and
/// its buttons move the focus by a month, a week or a day.
pub struct CalendarView;

impl CQComponent for CalendarView {
    fn name(&self) -> &'static str {
        "calendar-view"
    }
    fn params(&self) -> &'static [&'static str] {
        &["unit"]
    }
    fn draw(&self, cx: &Cx) -> Result<Node, String> {
        let unit = Unit::of(cx)?;
        let focus = cx.focus();
        let tz = cx.tz();
        let (first, last, title, before, after) = match unit {
            Unit::Month => {
                let first = day(focus.year(), focus.month(), 1);
                let last = day(focus.year(), focus.month(), days_in(focus.year(), focus.month()));
                (first, last, format!("{} {}", MONTHS[focus.month() as usize - 1], focus.year()), focus.saturating_sub(1.month()), focus.saturating_add(1.month()))
            }
            Unit::Week => {
                let first = sunday_of(focus);
                let last = first.saturating_add(6.days());
                let title = format!("Week {}, {} · {} – {}", week_of(focus), focus.year(), short(first), short(last));
                (first, last, title, focus.saturating_sub(7.days()), focus.saturating_add(7.days()))
            }
            Unit::Day => {
                let title = format!("{}, {} {}, {}", DAYS[focus.weekday().to_sunday_zero_offset() as usize], MONTHS[focus.month() as usize - 1], focus.day(), focus.year());
                (focus, focus, title, focus.saturating_sub(1.days()), focus.saturating_add(1.days()))
            }
        };
        let name = unit.name();
        let head = Node::el_attrs(
            "header",
            vec![("class", "calendar-head".into())],
            vec![
                Node::el_attrs("h2", vec![("class", "calendar-title".into())], vec![Node::text(&title)]),
                Node::el_attrs(
                    "nav",
                    vec![("class", "calendar-nav".into())],
                    vec![
                        button("‹", "calendar-step", unit, before, format!("Previous {name}")),
                        button("Today", "calendar-today", unit, cx.today(), format!("Today, {}", cx.today())),
                        button("›", "calendar-step", unit, after, format!("Next {name}")),
                    ],
                ),
            ],
        );
        // the date in focus is said whatever the view is
        let focus_line = Node::el_attrs(
            "p",
            vec![("class", "calendar-focus".into())],
            vec![Node::text(format!(
                "Focus: {}, {} {}, {}",
                DAYS[focus.weekday().to_sunday_zero_offset() as usize],
                MONTHS[focus.month() as usize - 1],
                focus.day(),
                focus.year()
            ))],
        );
        // a month is shown with the days around it that fill its weeks
        let (from, to) = match unit {
            Unit::Month => (sunday_of(first), sunday_of(last).saturating_add(6.days())),
            _ => (first, last),
        };
        let events = events_by_day(cx, from, to, &tz);
        let grid = match unit {
            Unit::Month => month_grid(cx, from, to, focus, &events, &tz),
            Unit::Week | Unit::Day => hour_grid(cx, from, to, &events, &tz),
        };
        Ok(Node::el_attrs(
            "div",
            vec![("class", "calendar-main".into()), ("data-location", cx.location.to_string()), ("data-cal-unit", name.into())],
            vec![head, focus_line, grid],
        ))
    }
}

/// The most lines of events a day of a month shows before it says how many more there are.
const MONTH_LINES: usize = 3;

fn month_grid(cx: &Cx, from: Date, to: Date, focus: Date, events: &BTreeMap<Date, Vec<Event>>, tz: &TimeZone) -> Node {
    let head = Node::el("thead", vec![Node::el("tr", DAYS.iter().map(|d| Node::el_attrs("th", vec![("scope", "col".into())], vec![Node::text(&d[..3])])).collect())]);
    let mut rows = Vec::new();
    let mut d = from;
    while d <= to {
        let mut cells = Vec::new();
        for _ in 0..7 {
            let mut class = day_class("cal-day", d, cx);
            if d.month() != focus.month() {
                class.push_str(" cal-out");
            }
            let here = events.get(&d).map(Vec::as_slice).unwrap_or_default();
            let mut kids = vec![Node::el_attrs("span", vec![("class", "cal-num".into())], vec![Node::text(d.day().to_string())])];
            if !here.is_empty() {
                let mut lines: Vec<Node> = here.iter().take(MONTH_LINES).map(|e| Node::el("li", vec![chip(e, tz)])).collect();
                if here.len() > MONTH_LINES {
                    // the rest are one press away: the day, with room for all of them
                    lines.push(Node::el(
                        "li",
                        vec![Node::el_attrs(
                            "a",
                            vec![("href", "#".into()), ("class", "cal-more".into()), ("data-cal-view", "day".into()), ("data-cal-focus", d.to_string())],
                            vec![Node::text(format!("{} more…", here.len() - MONTH_LINES))],
                        )],
                    ));
                }
                kids.push(Node::el_attrs("ul", vec![("class", "cal-events".into())], lines));
            }
            cells.push(Node::el_attrs("td", vec![("class", class), ("data-date", d.to_string())], kids));
            d = d.saturating_add(1.days());
        }
        rows.push(Node::el("tr", cells));
    }
    Node::el_attrs("table", vec![("class", "calendar-grid calendar-month".into())], vec![head, Node::el("tbody", rows)])
}

/// A block in a column of hours: as tall as the event lasts, beside the ones it overlaps.
fn block(e: &Event, lane: (usize, usize), tz: &TimeZone) -> Node {
    let top = minutes(e.start, tz);
    // what is shorter than half an hour is drawn that tall, so that it can be read and pressed
    let len = ((e.end.as_second() - e.start.as_second()) / 60).max(30) as i32;
    let vars = with_color(format!("top:{top};len:{len};lane:{};lanes:{};", lane.0, lane.1), e);
    Node::el_attrs(
        "a",
        vec![("href", "#".into()), ("class", "cal-block".into()), ("data-id", e.id.clone()), ("title", hover(e, tz)), ("data-vars", vars)],
        vec![
            Node::el_attrs("span", vec![("class", "cal-block-title".into())], vec![Node::text(&e.title)]),
            Node::el_attrs("span", vec![("class", "cal-block-time".into())], vec![Node::text(format!("{} – {}", clock(e.start, tz), clock(e.end, tz)))]),
        ],
    )
}

/// Days across, hours down: a week, or a day alone. What fills a day is in a strip under the day's name; the rest are
/// blocks as tall as they last, with a line across today's column at the time it is now.
fn hour_grid(cx: &Cx, from: Date, to: Date, events: &BTreeMap<Date, Vec<Event>>, tz: &TimeZone) -> Node {
    let mut dates = Vec::new();
    let mut d = from;
    while d <= to {
        dates.push(d);
        d = d.saturating_add(1.days());
    }
    let corner = |class: &str, kids: Vec<Node>| Node::el_attrs("div", vec![("class", class.to_string())], kids);
    let mut cells = vec![corner("cal-corner", vec![])];
    cells.extend(dates.iter().map(|d| {
        let label = format!("{} {}", &DAYS[d.weekday().to_sunday_zero_offset() as usize][..3], d.day());
        Node::el_attrs("div", vec![("class", day_class("cal-colhead", *d, cx)), ("data-date", d.to_string())], vec![Node::text(label)])
    }));
    // the strip of what fills a day
    cells.push(corner("cal-allday-label", vec![Node::text("all day")]));
    cells.extend(dates.iter().map(|d| {
        let all: Vec<Node> = events.get(d).map(|es| es.iter().filter(|e| e.all_day).map(|e| chip(e, tz)).collect()).unwrap_or_default();
        Node::el_attrs("div", vec![("class", day_class("cal-allday", *d, cx)), ("data-date", d.to_string())], all)
    }));
    // the hours, down the left
    let labels: Vec<Node> =
        (0..24i8).map(|h| Node::el_attrs("div", vec![("class", "cal-hourlabel".into()), ("data-hour", h.to_string()), ("data-vars", format!("h:{h};"))], vec![Node::text(hour_label(h))])).collect();
    cells.push(corner("cal-gutter", labels));
    let now = jiff::Zoned::now().with_time_zone(tz.clone());
    cells.extend(dates.iter().map(|d| {
        let timed: Vec<&Event> = events.get(d).map(|es| es.iter().filter(|e| !e.all_day).collect()).unwrap_or_default();
        let spans: Vec<(i32, i32)> = timed.iter().map(|e| (minutes(e.start, tz), minutes(e.start, tz) + ((e.end.as_second() - e.start.as_second()) / 60).max(30) as i32)).collect();
        let placed = lanes(&spans);
        let mut kids: Vec<Node> = timed.iter().zip(placed).map(|(e, lane)| block(e, lane, tz)).collect();
        if *d == cx.today() {
            let at = i32::from(now.hour()) * 60 + i32::from(now.minute());
            kids.push(Node::el_attrs("div", vec![("class", "cal-now".into()), ("data-vars", format!("top:{at};"))], vec![]));
        }
        Node::el_attrs("div", vec![("class", day_class("cal-track", *d, cx)), ("data-date", d.to_string())], kids)
    }));
    let class = if dates.len() == 1 { "calendar-grid calendar-hours calendar-day" } else { "calendar-grid calendar-hours calendar-week" };
    Node::el_attrs("div", vec![("class", class.into()), ("data-vars", format!("cols:{};", dates.len()))], cells)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component::Scene;
    use crate::note::{write_note, FieldIn, NoteIn};

    fn put(conn: &rusqlite::Connection, id: &str, fields: &[(&str, &str)]) {
        let note = NoteIn {
            id: id.into(),
            title: id.into(),
            content: String::new(),
            content_type: crate::content_type::NOTE.into(),
            tags: vec![],
            fields: fields.iter().map(|(n, t)| FieldIn { name: (*n).into(), text: (*t).into() }).collect(),
        };
        write_note(conn, &note).unwrap();
    }

    /// `location` drawn with the calendar on `focus`, and today the first of March 2026.
    fn drawn(conn: &rusqlite::Connection, location: &str, focus: &str) -> String {
        let mut scene = Scene::new(conn, false).unwrap().focused(Some(focus));
        scene.today = day(2026, 3, 1);
        crate::node::to_html(&scene.draw(location))
    }

    fn vault() -> rusqlite::Connection {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        conn
    }

    #[test]
    fn weeks_begin_on_sunday_and_week_one_holds_the_first_of_january() {
        // 1 January 2026 is a Thursday: week 1 is that Thursday to Saturday the 3rd
        assert_eq!(week_days(2026, 1), (day(2026, 1, 1), day(2026, 1, 3)));
        assert_eq!(week_days(2026, 2), (day(2026, 1, 4), day(2026, 1, 10)));
        assert_eq!(week_of(day(2026, 12, 31)), 53);
        assert_eq!(weeks_in(2026), 53);
        assert_eq!(week_days(2026, 53), (day(2026, 12, 27), day(2026, 12, 31)));
        // a year that begins on a Sunday: week 1 is a whole week, and the year's last day, a Sunday, is alone in week 53
        assert_eq!(week_days(2023, 1), (day(2023, 1, 1), day(2023, 1, 7)));
        assert_eq!(week_days(2023, 53), (day(2023, 12, 31), day(2023, 12, 31)));
        // 2024 begins on a Monday and is a leap year: 53 weeks; 2027 begins on a Friday: 53 too; 2022 on a Saturday: 53
        assert_eq!(weeks_in(2024), 53);
        assert_eq!(weeks_in(2021), 53); // begins on a Friday
    }

    #[test]
    fn the_panel_has_a_tab_and_a_list_for_each_unit() {
        let conn = vault();
        let rail = drawn(&conn, "sidebar.collapsed", "2026-03-15");
        assert!(rail.contains(r#"data-panel="sidebar.calendar""#) && rail.contains("ph-calendar"), "{rail}");

        let panel = drawn(&conn, "sidebar.calendar", "2026-03-15");
        let tabs: Vec<usize> = ["month", "week", "day"].iter().map(|u| panel.find(&format!(r#"data-cal-tab="sidebar.calendar.{u}""#)).unwrap_or_else(|| panic!("{panel}"))).collect();
        assert!(tabs.windows(2).all(|w| w[0] < w[1]), "{panel}");
        assert!(panel.contains("2026</p>"), "{panel}");

        // the months of the focus's year, the focused one marked, none of them today's but March
        let months = drawn(&conn, "sidebar.calendar.month", "2026-03-15");
        assert_eq!(months.matches("<li").count(), 12, "{months}");
        assert!(months.contains(r#"data-cal-focus="2026-12-01""#) && months.contains("cal-current"), "{months}");
        assert_eq!(months.matches("cal-current").count(), 1, "{months}");
        let march = &months[months.find(">March<").unwrap() - 160..months.find(">March<").unwrap()];
        assert!(march.contains("cal-current") && march.contains("cal-today"), "{march}");

        // the weeks of the year: 53 in 2026, the one with the focus marked
        let weeks = drawn(&conn, "sidebar.calendar.week", "2026-03-15");
        assert_eq!(weeks.matches("<li").count(), 53, "{weeks}");
        assert!(weeks.contains("Week 12") && weeks.contains("Mar 15 – Mar 21"), "{weeks}");
        assert_eq!(weeks.matches("cal-current").count(), 1, "{weeks}");

        // the days of the focus's month: 29 in February of a leap year
        let days = drawn(&conn, "sidebar.calendar.day", "2028-02-10");
        assert_eq!(days.matches("<li").count(), 29, "{days}");
        assert!(days.contains(r#"data-cal-focus="2028-02-29""#) && days.contains(">10 Thursday<"), "{days}");
    }

    #[test]
    fn the_month_is_a_grid_of_whole_weeks_that_says_its_focus() {
        let conn = vault();
        let month = drawn(&conn, "main.calendar.month", "2026-03-15");
        assert!(month.contains(">March 2026</h2>") && month.contains("Focus: Sunday, March 15, 2026"), "{month}");
        // March 2026 begins on a Sunday and ends on a Tuesday: five weeks, Sunday the 1st to Saturday the 4th of April
        assert_eq!(month.matches("<td").count(), 35, "{month}");
        assert!(month.contains(r#"data-date="2026-03-01""#) && month.contains(r#"data-date="2026-04-04""#), "{month}");
        assert_eq!(month.matches("cal-day cal-focus").count(), 1, "{month}");
        assert!(month.contains(r#"class="cal-day cal-today" data-date="2026-03-01""#), "{month}");
        assert!(month.contains("cal-out"), "the days of April are dimmed: {month}");
        // the buttons move the focus by a month, and back to today
        assert!(month.contains(r#"data-cal-focus="2026-02-15""#) && month.contains(r#"data-cal-focus="2026-04-15""#) && month.contains(r#"data-cal-focus="2026-03-01""#), "{month}");
    }

    #[test]
    fn the_week_and_the_day_are_hours_down_and_events_are_blocks_as_tall_as_they_last() {
        let conn = vault();
        put(&conn, "Dentist", &[("scheduled", "2026-03-16 14:30"), ("ends", "2026-03-16 16:00"), ("color", "#cc3366")]);
        let week = drawn(&conn, "main.calendar.week", "2026-03-15");
        assert!(week.contains("Week 12, 2026 · Mar 15 – Mar 21"), "{week}");
        assert_eq!(week.matches("cal-hourlabel").count(), 24, "{week}");
        assert!(week.contains("2 PM"), "{week}");
        assert_eq!(week.matches("class=\"cal-track").count(), 7, "{week}");
        // 14:30 is 870 minutes down, for 90 minutes, alone in its day (one lane of one), in the colour the note says
        assert!(week.contains("top:870;len:90;lane:0;lanes:1;ev:#cc3366;"), "{week}");
        assert!(week.contains(r#"data-cal-focus="2026-03-08""#) && week.contains(r#"data-cal-focus="2026-03-22""#), "{week}");
        // it is in Monday's track and no other's
        let monday = &week[week.find(r#"data-date="2026-03-16""#).unwrap()..];
        assert!(monday.contains(">Dentist<"), "{week}");
        assert_eq!(week.matches(">Dentist<").count(), 1, "{week}");

        let one = drawn(&conn, "main.calendar.day", "2026-03-16");
        assert!(one.contains("Monday, March 16, 2026") && one.contains(">Dentist<") && one.contains("2:30 PM – 4:00 PM"), "{one}");
        assert_eq!(one.matches("class=\"cal-track").count(), 1, "{one}");
        // another day does not have it
        assert!(!drawn(&conn, "main.calendar.day", "2026-03-17").contains("Dentist"));

        // and in the month it is a line in its day, with when it begins at the right
        let month = drawn(&conn, "main.calendar.month", "2026-03-15");
        let at = month.find(r#"data-date="2026-03-16""#).unwrap();
        assert!(month[at..at + 700].contains("cal-chip-title\">Dentist</span><span class=\"cal-chip-time\">2:30 PM</span>"), "{month}");
    }

    #[test]
    fn events_that_overlap_share_the_width_and_a_whole_day_is_in_its_strip() {
        let conn = vault();
        put(&conn, "A", &[("scheduled", "2026-03-16 09:00"), ("ends", "2026-03-16 11:00")]);
        put(&conn, "B", &[("scheduled", "2026-03-16 10:00"), ("ends", "2026-03-16 12:00")]);
        put(&conn, "C", &[("scheduled", "2026-03-16 10:30"), ("ends", "2026-03-16 11:00")]);
        put(&conn, "D", &[("scheduled", "2026-03-16 13:00")]);
        put(&conn, "Holiday", &[("scheduled", "2026-03-17")]);
        let week = drawn(&conn, "main.calendar.week", "2026-03-15");
        // A and B overlap, and C overlaps both: three lanes; D is alone, after them
        for style in ["top:540;len:120;lane:0;lanes:3;", "top:600;len:120;lane:1;lanes:3;", "top:630;len:30;lane:2;lanes:3;", "top:780;len:60;lane:0;lanes:1;"] {
            assert!(week.contains(style), "{style}: {week}");
        }
        // a date with no time is not a block: it is a line in the strip above the hours
        assert!(!week.contains("cal-block-title\">Holiday"), "{week}");
        let strip = &week[week.find("cal-allday-label").unwrap()..week.find("cal-gutter").unwrap()];
        assert!(strip.contains("cal-chip-title\">Holiday</span></a>"), "{strip}");
        assert!(!strip.contains("cal-chip-time"), "{strip}");
    }

    #[test]
    fn an_event_lasts_until_it_ends_and_an_hour_if_it_does_not_say() {
        let conn = vault();
        put(&conn, "No end", &[("scheduled", "2026-03-16 09:00")]);
        put(&conn, "Backwards", &[("scheduled", "2026-03-17 09:00"), ("ends", "2026-03-17 08:00")]);
        put(&conn, "Long", &[("scheduled", "2026-03-18 09:00"), ("ends", "2026-03-18 17:30")]);
        // a trip: from a date to a date, the last day included
        put(&conn, "Trip", &[("scheduled", "2026-03-19"), ("ends", "2026-03-20")]);
        // it begins in one day and ends in the next: in both
        put(&conn, "Late", &[("scheduled", "2026-03-20 22:00"), ("ends", "2026-03-21 02:00")]);
        let week = drawn(&conn, "main.calendar.week", "2026-03-15");
        for vars in ["top:540;len:60;lane:0;lanes:1;", "top:540;len:510;lane:0;lanes:1;", "top:1320;len:120;lane:0;lanes:1;", "top:0;len:120;lane:0;lanes:1;"] {
            assert!(week.contains(vars), "{vars}: {week}");
        }
        // the one that ends before it begins is an hour long, as one with no end is
        assert_eq!(week.matches("top:540;len:60;").count(), 2, "{week}");
        // the trip is in the strip for both its days
        let strip = &week[week.find("cal-allday-label").unwrap()..week.find("cal-gutter").unwrap()];
        assert_eq!(strip.matches(">Trip<").count(), 2, "{strip}");
    }

    #[test]
    fn lanes_are_shared_only_by_what_overlaps() {
        assert_eq!(lanes(&[(0, 60), (30, 90), (60, 120), (200, 230)]), [(0, 2), (1, 2), (0, 2), (0, 1)]);
        assert_eq!(lanes(&[(0, 100), (10, 20), (30, 40), (50, 60)]), [(0, 2), (1, 2), (1, 2), (1, 2)]);
        assert_eq!(lanes(&[]), []);
    }

    #[test]
    fn a_month_shows_three_lines_to_a_day_and_says_how_many_more() {
        let conn = vault();
        for (i, hour) in [8, 9, 10, 11, 12].iter().enumerate() {
            put(&conn, &format!("E{i}"), &[("scheduled", &format!("2026-03-16 {hour:02}:00")), ("ends", &format!("2026-03-16 {hour:02}:30"))]);
        }
        let month = drawn(&conn, "main.calendar.month", "2026-03-15");
        let at = month.find(r#"data-date="2026-03-16""#).unwrap();
        let day = &month[at..at + month[at..].find("</td>").unwrap()];
        assert_eq!(day.matches("cal-chip\"").count(), 3, "{day}");
        assert!(day.contains("2 more…") && day.contains(r#"data-cal-view="day" data-cal-focus="2026-03-16""#), "{day}");
        // a colour that is not one is not put in the page
        put(&conn, "Odd", &[("scheduled", "2026-03-18 08:00"), ("color", "red;}</style>")]);
        let month = drawn(&conn, "main.calendar.month", "2026-03-15");
        assert!(month.contains(">Odd<") && !month.contains("</style>") && !month.contains("ev:red"), "{month}");
    }

    #[test]
    fn a_unit_that_is_not_one_is_said() {
        let conn = vault();
        put(&conn, "odd", &[("coqui:kind", "component"), ("component", "calendar-list"), ("locations", "sidebar.calendar.odd"), ("unit", "fortnight")]);
        assert!(drawn(&conn, "sidebar.calendar.odd", "2026-03-15").contains("`unit` is month, week or day, not `fortnight`"));
    }
}

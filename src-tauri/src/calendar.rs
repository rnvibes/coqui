//! Calendar notes (`vnd.note-calendar`): a calendar is a paginator and in-place
//! presenter of notes, configured by fields on the calendar note.
//!
//! Each month, week, or day view compiles a `Query` combining the calendar's base
//! selector (`query`, `filter-tag`) with a `Cond::TimeIntersects` window over the
//! configured `time-field` (defaulting to `scheduled`). Matched notes are projected
//! into day buckets and rendered in place with `<view>` semantics (clickable title,
//! time span, ad-hoc fields such as `provider` or `location`, and resolved `content`
//! whose task boxes belong to the event note).

use jiff::{
    civil::{Date, Time},
    tz::TimeZone,
    Span, Timestamp, Zoned,
};
use rusqlite::Connection;

use crate::markup::{cell, mark_links, view_content_block, Vault};
use crate::node::{to_html, Node};
use crate::note::{find_note_id, load_note, no_vault, write_note, ConnVault, FieldIn, NoteIn, NoteOut};
use crate::query::{Cond, Query, MAX_LIMIT};
use crate::script::{NoteData, Val};

pub const DEFAULT_CALENDAR_TITLE: &str = "Calendar";
pub const FIELD_TIME_KEYWORDS: &str = "time-keywords";
pub const FIELD_QUERY: &str = "query";
pub const FIELD_SHOW_FIELDS: &str = "show-fields";
pub const FIELD_VISIBLE: &str = "visible";
pub const FIELD_DURATION: &str = "duration";
pub const FIELD_WEEK_START: &str = "week-start";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Month,
    Week,
    Day,
}

impl ViewMode {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "week" | "w" => ViewMode::Week,
            "day" | "d" => ViewMode::Day,
            _ => ViewMode::Month,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ViewMode::Month => "month",
            ViewMode::Week => "week",
            ViewMode::Day => "day",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShowFields {
    All,
    None,
    Named(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct CalendarConfig {
    pub time_fields: Vec<String>,
    pub query: Option<String>,
    pub show_fields: ShowFields,
    pub visible: bool,
    pub duration: ViewMode,
    pub week_start_sunday: bool,
}

impl Default for CalendarConfig {
    fn default() -> Self {
        CalendarConfig {
            time_fields: vec!["scheduled".to_string()],
            query: None,
            show_fields: ShowFields::All,
            visible: true,
            duration: ViewMode::Month,
            week_start_sunday: false,
        }
    }
}

pub fn parse_anchor_date(raw: &str) -> Option<Date> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(d) = t.parse::<Date>() {
        return Some(d);
    }
    if let Ok(ts) = t.parse::<Timestamp>() {
        return Some(ts.to_zoned(TimeZone::system()).date());
    }
    // Support YYYY-MM as the first of that month
    let parts: Vec<&str> = t.split('-').collect();
    if parts.len() == 2 && parts[0].len() == 4 && parts[1].len() == 2 {
        let y: i16 = parts[0].parse().ok()?;
        let m: i8 = parts[1].parse().ok()?;
        return Date::new(y, m, 1).ok();
    }
    if let crate::note::FieldValue::Time { wall_start, .. } = crate::note::infer(t) {
        if let Some((date_part, _)) = wall_start.split_once('T') {
            return date_part.parse::<Date>().ok();
        }
    }
    None
}

impl CalendarConfig {
    pub fn from_pairs<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut cfg = CalendarConfig::default();
        let mut time_fields = Vec::new();
        for (raw_name, raw_val) in pairs {
            let name = raw_name.trim();
            let val = raw_val.trim();
            match name {
                FIELD_TIME_KEYWORDS | "field" | "on" | "date-field" => {
                    let cleaned = val.trim().trim_start_matches('\'');
                    let inner = cleaned
                        .strip_prefix('(')
                        .and_then(|s| s.strip_suffix(')'))
                        .unwrap_or(cleaned);
                    for part in inner.split(|c: char| c.is_whitespace() || c == ',') {
                        let f = part.trim().trim_start_matches("#:").trim_start_matches(':');
                        if !f.is_empty() && !time_fields.iter().any(|x| x == f) {
                            time_fields.push(f.to_string());
                        }
                    }
                }
                FIELD_QUERY => {
                    if !val.is_empty() {
                        cfg.query = Some(val.to_string());
                    }
                }
                FIELD_SHOW_FIELDS | "fields" => {
                    let lower = val.to_ascii_lowercase();
                    if lower.is_empty() || lower == "*" || lower == "all" || lower == "true" || lower == "#t" {
                        cfg.show_fields = ShowFields::All;
                    } else if lower == "none" || lower == "false" || lower == "#f" {
                        cfg.show_fields = ShowFields::None;
                    } else {
                        let list: Vec<String> = val
                            .split(',')
                            .map(|s| s.trim().trim_start_matches(':').to_string())
                            .filter(|s| !s.is_empty())
                            .collect();
                        cfg.show_fields = if list.is_empty() { ShowFields::None } else { ShowFields::Named(list) };
                    }
                }
                FIELD_VISIBLE => {
                    let lower = val.to_ascii_lowercase();
                    cfg.visible = !matches!(lower.as_str(), "false" | "#f" | "0" | "no" | "none");
                }
                FIELD_DURATION | "view" => {
                    if !val.is_empty() {
                        cfg.duration = ViewMode::parse(val);
                    }
                }
                FIELD_WEEK_START => {
                    cfg.week_start_sunday = val.to_ascii_lowercase().starts_with("sun");
                }
                _ => {}
            }
        }
        if !time_fields.is_empty() {
            cfg.time_fields = time_fields;
        }
        cfg
    }

    pub fn from_note_data(data: &NoteData) -> Self {
        let mut pairs: Vec<(String, String)> = Vec::new();
        for (name, vals) in &data.fields {
            for v in vals {
                let text = match v {
                    Val::Text(s) => s.clone(),
                    Val::Number(n) => n.to_string(),
                    Val::Bool(b) => b.to_string(),
                    Val::Time { start, .. } => start.clone(),
                };
                pairs.push((name.clone(), text));
            }
        }
        Self::from_pairs(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())))
    }
}

/// Step the anchor date backward by one unit of `mode`.
pub fn prev_anchor(mode: ViewMode, anchor: Date) -> Date {
    match mode {
        ViewMode::Month => {
            let first = Date::new(anchor.year(), anchor.month(), 1).unwrap_or(anchor);
            first
                .checked_sub(Span::new().months(1))
                .unwrap_or_else(|_| first.yesterday().unwrap_or(anchor))
        }
        ViewMode::Week => anchor.checked_sub(Span::new().days(7)).unwrap_or(anchor),
        ViewMode::Day => anchor.yesterday().unwrap_or(anchor),
    }
}

/// Step the anchor date forward by one unit of `mode`.
pub fn next_anchor(mode: ViewMode, anchor: Date) -> Date {
    match mode {
        ViewMode::Month => {
            let first = Date::new(anchor.year(), anchor.month(), 1).unwrap_or(anchor);
            first
                .checked_add(Span::new().months(1))
                .unwrap_or_else(|_| anchor.last_of_month().tomorrow().unwrap_or(anchor))
        }
        ViewMode::Week => anchor.checked_add(Span::new().days(7)).unwrap_or(anchor),
        ViewMode::Day => anchor.tomorrow().unwrap_or(anchor),
    }
}

fn week_start_of(d: Date, sunday: bool) -> Date {
    let offset = if sunday {
        d.weekday().to_sunday_zero_offset()
    } else {
        d.weekday().to_monday_zero_offset()
    };
    d.checked_sub(Span::new().days(offset as i64)).unwrap_or(d)
}

/// Compute `(first_day, last_day_inclusive, all_days)` for the active view mode and anchor date.
pub fn window_days(mode: ViewMode, anchor: Date, week_start_sunday: bool) -> (Date, Date, Vec<Date>) {
    match mode {
        ViewMode::Day => (anchor, anchor, vec![anchor]),
        ViewMode::Week => {
            let start = week_start_of(anchor, week_start_sunday);
            let mut days = Vec::with_capacity(7);
            let mut cur = start;
            for _ in 0..7 {
                days.push(cur);
                cur = cur.tomorrow().unwrap_or(cur);
            }
            let last = *days.last().unwrap_or(&anchor);
            (start, last, days)
        }
        ViewMode::Month => {
            let first_of_month = Date::new(anchor.year(), anchor.month(), 1).unwrap_or(anchor);
            let last_of_month = anchor.last_of_month();
            let grid_start = week_start_of(first_of_month, week_start_sunday);
            let last_week_start = week_start_of(last_of_month, week_start_sunday);
            let grid_end = last_week_start.checked_add(Span::new().days(6)).unwrap_or(last_of_month);
            let mut days = Vec::with_capacity(42);
            let mut cur = grid_start;
            while cur <= grid_end && days.len() < 42 {
                days.push(cur);
                let Some(next) = cur.tomorrow().ok() else { break };
                cur = next;
            }
            let last = *days.last().unwrap_or(&last_of_month);
            (grid_start, last, days)
        }
    }
}

pub fn window_title(mode: ViewMode, anchor: Date, first_day: Date, last_day: Date) -> String {
    match mode {
        ViewMode::Month => anchor.strftime("%B %Y").to_string(),
        ViewMode::Week => {
            if first_day.year() == last_day.year() && first_day.month() == last_day.month() {
                format!("{} – {}, {}", first_day.strftime("%b %-d"), last_day.day(), first_day.year())
            } else if first_day.year() == last_day.year() {
                format!("{} – {}, {}", first_day.strftime("%b %-d"), last_day.strftime("%b %-d"), first_day.year())
            } else {
                format!("{} – {}", first_day.strftime("%b %-d, %Y"), last_day.strftime("%b %-d, %Y"))
            }
        }
        ViewMode::Day => anchor.strftime("%A, %B %-d, %Y").to_string(),
    }
}

pub(crate) fn day_utc_bounds(day: Date, tz: &TimeZone) -> Option<(Timestamp, Timestamp)> {
    let start = day.to_datetime(Time::midnight()).to_zoned(tz.clone()).ok()?.timestamp();
    let tomorrow = day.tomorrow().ok()?;
    let end = tomorrow.to_datetime(Time::midnight()).to_zoned(tz.clone()).ok()?.timestamp();
    Some((start, end))
}

struct EventPlacement<'a> {
    note: &'a NoteData,
    start: Timestamp,
    time_badge: Option<String>,
}

fn format_time_badge(start: Timestamp, end: Timestamp, day_start: Timestamp, day_end: Timestamp, tz: &TimeZone) -> Option<String> {
    let z_start = start.to_zoned(tz.clone());
    let z_end = end.to_zoned(tz.clone());
    let dur_secs = end.duration_since(start).as_secs();
    // A whole-day span starts at local midnight and is a multiple of 24 hours (or covers the whole day)
    let is_midnight_start = z_start.time() == Time::midnight();
    let is_midnight_end = z_end.time() == Time::midnight();
    if (is_midnight_start && is_midnight_end && dur_secs >= 86_400) || (start <= day_start && end >= day_end && is_midnight_start) {
        return None;
    }
    let start_str = z_start.strftime("%H:%M").to_string();
    // Point-in-time clock readings (e.g. `2027-01-17 14:30`) have a 60s precision span
    if dur_secs <= 60 {
        Some(start_str)
    } else if z_start.date() == z_end.date() {
        Some(format!("{}–{}", start_str, z_end.strftime("%H:%M")))
    } else {
        Some(start_str)
    }
}

/// Collect any `<a data-target="...">` note links inside `node` for dependency recording.
fn collect_note_links(node: &Node, out: &mut Vec<String>) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(kids) => kids.iter().for_each(|k| collect_note_links(k, out)),
        Node::Element { tag, attrs, children } => {
            if tag == "a" {
                if let Some((_, target)) = attrs.iter().find(|(k, _)| k == "data-target") {
                    out.push(target.clone());
                }
            }
            children.iter().for_each(|k| collect_note_links(k, out));
        }
        Node::Rana(r) => crate::tree::kids(r).for_each(|k| collect_note_links(k, out)),
    }
}

fn is_empty_node(node: &Node) -> bool {
    match node {
        Node::Text(t) => t.trim().is_empty(),
        Node::Fragment(kids) => kids.iter().all(is_empty_node),
        Node::Element { .. } | Node::Rana(_) => false,
    }
}

fn render_event_card(
    placement: &EventPlacement<'_>,
    cfg: &CalendarConfig,
    vault: &dyn Vault,
    stack: &mut Vec<String>,
) -> Node {
    let note = placement.note;
    let display_title = if note.title.trim().is_empty() {
        format!("Untitled ({})", note.id.chars().take(8).collect::<String>())
    } else {
        note.title.clone()
    };

    let mut head_kids = Vec::new();
    if let Some(badge) = &placement.time_badge {
        head_kids.push(Node::el_attrs(
            "span",
            vec![("class", "ui-cal-event-time".into())],
            vec![Node::text(badge.clone())],
        ));
        head_kids.push(Node::text(" "));
    }
    let title_link = if note.title.trim().is_empty() {
        Node::el_attrs("strong", vec![("class", "ui-cal-event-title".into())], vec![Node::text(display_title)])
    } else {
        Node::el_attrs(
            "a",
            vec![
                ("class", "ui-cal-event-title".into()),
                ("data-target", note.title.clone()),
            ],
            vec![Node::text(display_title)],
        )
    };
    head_kids.push(title_link);

    let mut card_kids = vec![Node::el_attrs(
        "div",
        vec![("class", "ui-cal-event-head".into())],
        head_kids,
    )];

    // Ad-hoc fields projection
    let field_names: Vec<String> = match &cfg.show_fields {
        ShowFields::None => Vec::new(),
        ShowFields::All => note
            .fields
            .iter()
            .map(|(k, _)| k.clone())
            .filter(|k| !cfg.time_fields.contains(k) && !k.starts_with("coqui:"))
            .collect(),
        ShowFields::Named(names) => names
            .iter()
            .filter(|want| note.fields.iter().any(|(k, _)| k == *want))
            .cloned()
            .collect(),
    };

    if !field_names.is_empty() {
        let mut field_rows = Vec::new();
        for fname in field_names {
            let val_node = cell(vault, &note.id, &fname);
            if !is_empty_node(&val_node) {
                field_rows.push(Node::el_attrs(
                    "div",
                    vec![("class", "ui-cal-event-field".into())],
                    vec![
                        Node::el_attrs("span", vec![("class", "ui-cal-field-key".into())], vec![Node::text(format!("{fname}:"))]),
                        Node::text(" "),
                        Node::el_attrs("span", vec![("class", "ui-cal-field-val".into())], vec![val_node]),
                    ],
                ));
            }
        }
        if !field_rows.is_empty() {
            card_kids.push(Node::el_attrs(
                "div",
                vec![("class", "ui-cal-event-fields".into())],
                field_rows,
            ));
        }
    }

    // In-place note content projection (<view> semantics with interactive task checkboxes)
    if cfg.visible && !note.content.trim().is_empty() {
        let body_node = view_content_block(vault, &note.id, stack);
        if !is_empty_node(&body_node) {
            card_kids.push(Node::el_attrs(
                "div",
                vec![("class", "ui-cal-event-body".into())],
                vec![body_node],
            ));
        }
    }

    Node::el_attrs(
        "article",
        vec![
            ("class", "ui-cal-event".into()),
            ("data-event-note", note.id.clone()),
        ],
        card_kids,
    )
}

/// Build the calendar `Node` during normal page resolution (`walk`).
pub fn build_in_walk(vault: &dyn Vault, scope: Option<&str>, stack: &mut Vec<String>) -> Node {
    let cfg = scope
        .and_then(|id| vault.note_data(id))
        .map(|d| CalendarConfig::from_note_data(&d))
        .unwrap_or_default();
    build_calendar_node(vault, scope, &cfg, None, None, stack, &Zoned::now())
}

/// The time spans of each matched note in the window, over the `time_fields` (a note with `every` and `until` gives each
/// of its occurrences). Shared by the calendar note and the calendar component.
pub(crate) fn note_spans<'a>(
    matched: &'a [NoteData],
    time_fields: &[String],
    tz: &TimeZone,
    win_start_ts: Timestamp,
    win_end_ts: Timestamp,
) -> Vec<(&'a NoteData, Vec<(Timestamp, Timestamp)>)> {
    matched
        .iter()
        .map(|n| {
            let mut spans = Vec::new();
            let every_rule = n
                .fields
                .iter()
                .find(|(k, _)| k == "every")
                .and_then(|(_, vals)| vals.first())
                .and_then(|v| match v {
                    Val::Text(s) => teke_time::parse_every(s).ok(),
                    _ => None,
                });
            let until_zoned = n
                .fields
                .iter()
                .find(|(k, _)| k == "until")
                .and_then(|(_, vals)| vals.first())
                .and_then(|v| match v {
                    Val::Time { start, .. } => start.parse::<Timestamp>().ok().map(|ts| ts.to_zoned(tz.clone())),
                    Val::Text(s) => {
                        if let crate::note::FieldValue::Time { start, .. } = crate::note::infer(s) {
                            start.parse::<Timestamp>().ok().map(|ts| ts.to_zoned(tz.clone()))
                        } else {
                            None
                        }
                    }
                    _ => None,
                });

            for (fname, vals) in &n.fields {
                if time_fields.contains(fname) {
                    for v in vals {
                        if let Val::Time { start, end } = v {
                            if let (Ok(s), Ok(e)) = (start.parse::<Timestamp>(), end.parse::<Timestamp>()) {
                                if s < e {
                                    if let Some(ref rule) = every_rule {
                                        let dur_secs = e.duration_since(s).as_secs().max(1);
                                        let tp = teke_time::TimePoint {
                                            starting: s.to_zoned(tz.clone()),
                                            every: rule.clone(),
                                            until: until_zoned.clone(),
                                            duration: Span::new().seconds(dur_secs),
                                            all_day: false,
                                            action: (),
                                        };
                                        if let Ok(occs) = tp.occurrences_between(win_start_ts, win_end_ts) {
                                            for occ in occs {
                                                spans.push((occ.interval.start, occ.interval.end));
                                            }
                                        }
                                    } else {
                                        spans.push((s, e));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            (n, spans)
        })
        .collect()
}

/// Build the calendar `Node` with optional view-mode and anchor-date overrides from the interactive paginator.
pub fn build_calendar_node(
    vault: &dyn Vault,
    scope: Option<&str>,
    cfg: &CalendarConfig,
    mode_override: Option<ViewMode>,
    anchor_override: Option<Date>,
    stack: &mut Vec<String>,
    now: &Zoned,
) -> Node {
    let tz = now.time_zone().clone();
    let today = now.date();
    let mode = mode_override.unwrap_or(cfg.duration);
    let anchor = anchor_override.unwrap_or(today);

    let (first_day, last_day, all_days) = window_days(mode, anchor, cfg.week_start_sunday);
    let title = window_title(mode, anchor, first_day, last_day);
    let prev_date = prev_anchor(mode, anchor);
    let next_date = next_anchor(mode, anchor);

    let (win_start_ts, _) = day_utc_bounds(first_day, &tz).unwrap_or((Timestamp::UNIX_EPOCH, Timestamp::UNIX_EPOCH));
    let (_, win_end_ts) = day_utc_bounds(last_day, &tz).unwrap_or((Timestamp::UNIX_EPOCH, Timestamp::UNIX_EPOCH));
    let win_start_str = win_start_ts.to_string();
    let win_end_str = win_end_ts.to_string();

    // Build Query: base conditions + temporal intersection OR recurring (`every`) notes
    let mut query_error: Option<String> = None;
    let mut base_conds: Vec<Cond> = Vec::new();
    if let Some(raw_q) = &cfg.query {
        match crate::script::parse_query_source(raw_q) {
            Ok(parsed_q) => base_conds.extend(parsed_q.conds),
            Err(err) => query_error = Some(err),
        }
    }
    let time_cond = if cfg.time_fields.len() == 1 {
        Cond::TimeIntersects {
            field: cfg.time_fields[0].clone(),
            start: win_start_str,
            end: win_end_str,
        }
    } else {
        Cond::Or(
            cfg.time_fields
                .iter()
                .map(|f| Cond::TimeIntersects {
                    field: f.clone(),
                    start: win_start_str.clone(),
                    end: win_end_str.clone(),
                })
                .collect(),
        )
    };
    let mut conds = base_conds;
    conds.push(Cond::Or(vec![time_cond, Cond::Has("every".to_string())]));

    let query = Query {
        from: None,
        conds,
        sort: None,
        desc: false,
        limit: Some(MAX_LIMIT),
    };

    let matched: Vec<NoteData> = match vault.select(&query) {
        Ok(list) => list
            .into_iter()
            .filter(|n| scope != Some(n.id.as_str()))
            .collect(),
        Err(err) => {
            if query_error.is_none() {
                query_error = Some(err);
            }
            Vec::new()
        }
    };

    let note_spans = note_spans(&matched, &cfg.time_fields, &tz, win_start_ts, win_end_ts);

    // Header navigation & view mode bar
    let nav = Node::el_attrs(
        "div",
        vec![("class", "ui-calendar-nav".into())],
        vec![
            Node::el_attrs(
                "span",
                vec![
                    ("class", "ui-cal-btn".into()),
                    ("role", "button".into()),
                    ("tabindex", "0".into()),
                    ("data-cal-nav", "prev".into()),
                    ("data-cal-target", prev_date.to_string()),
                    ("title", format!("Previous ({prev_date})")),
                ],
                vec![Node::text("‹")],
            ),
            Node::text(" "),
            Node::el_attrs(
                "span",
                vec![
                    ("class", "ui-cal-btn".into()),
                    ("role", "button".into()),
                    ("tabindex", "0".into()),
                    ("data-cal-nav", "today".into()),
                    ("data-cal-target", today.to_string()),
                    ("title", format!("Today ({today})")),
                ],
                vec![Node::text("Today")],
            ),
            Node::text(" "),
            Node::el_attrs(
                "span",
                vec![
                    ("class", "ui-cal-btn".into()),
                    ("role", "button".into()),
                    ("tabindex", "0".into()),
                    ("data-cal-nav", "next".into()),
                    ("data-cal-target", next_date.to_string()),
                    ("title", format!("Next ({next_date})")),
                ],
                vec![Node::text("›")],
            ),
        ],
    );

    let title_node = Node::el_attrs(
        "strong",
        vec![("class", "ui-calendar-title".into())],
        vec![Node::text(title.clone())],
    );

    let mode_btn = |m: ViewMode, label: &str| {
        let active = m == mode;
        Node::el_attrs(
            "span",
            vec![
                ("class", if active { "ui-cal-mode-btn active".into() } else { "ui-cal-mode-btn".into() }),
                ("role", "button".into()),
                ("tabindex", "0".into()),
                ("data-cal-mode-set", m.as_str().into()),
                ("aria-selected", if active { "true".into() } else { "false".into() }),
            ],
            vec![Node::text(label)],
        )
    };
    let modes_bar = Node::el_attrs(
        "div",
        vec![("class", "ui-calendar-modes".into()), ("role", "tablist".into())],
        vec![
            mode_btn(ViewMode::Month, "Month"),
            Node::text(" "),
            mode_btn(ViewMode::Week, "Week"),
            Node::text(" "),
            mode_btn(ViewMode::Day, "Day"),
        ],
    );

    let header = Node::el_attrs(
        "header",
        vec![("class", "ui-calendar-header".into())],
        vec![nav, title_node, modes_bar],
    );

    // Subtitle metadata describing the active query selector
    let mut meta_parts = vec![format!("time-keywords: {}", cfg.time_fields.join(", "))];
    if let Some(q) = &cfg.query {
        meta_parts.push(format!("query: {q}"));
    }
    let meta_bar = Node::el_attrs(
        "div",
        vec![("class", "ui-calendar-meta".into())],
        vec![Node::text(meta_parts.join(" · "))],
    );

    // Helper to build rendered event nodes for one day `d`
    let mut build_day_events = |d: Date| -> Vec<Node> {
        let Some((d_start, d_end)) = day_utc_bounds(d, &tz) else {
            return Vec::new();
        };
        let mut placements: Vec<EventPlacement<'_>> = Vec::new();
        for (note, spans) in &note_spans {
            if let Some(&(s, e)) = spans.iter().find(|&&(s, e)| s < d_end && d_start < e) {
                let time_badge = format_time_badge(s, e, d_start, d_end, &tz);
                placements.push(EventPlacement {
                    note,
                    start: s,
                    time_badge,
                });
            }
        }
        placements.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.note.title.cmp(&b.note.title)));
        placements
            .iter()
            .map(|p| render_event_card(p, cfg, vault, stack))
            .collect()
    };

    let body = match mode {
        ViewMode::Month => {
            let weekdays = if cfg.week_start_sunday {
                ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
            } else {
                ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
            };
            let thead = Node::el(
                "thead",
                vec![Node::el(
                    "tr",
                    weekdays
                        .iter()
                        .map(|w| Node::el_attrs("th", vec![("class", "ui-cal-weekday".into())], vec![Node::text(*w)]))
                        .collect(),
                )],
            );
            let mut rows = Vec::new();
            for week in all_days.chunks(7) {
                let mut cells = Vec::with_capacity(7);
                for &d in week {
                    let events = build_day_events(d);
                    let mut classes = vec!["ui-cal-cell"];
                    if d.month() != anchor.month() {
                        classes.push("ui-cal-outside");
                    }
                    if d == today {
                        classes.push("ui-cal-today");
                    }
                    if !events.is_empty() {
                        classes.push("ui-cal-has-events");
                    }
                    let day_num = Node::el_attrs(
                        "span",
                        vec![
                            ("class", "ui-cal-day-num".into()),
                            ("role", "button".into()),
                            ("tabindex", "0".into()),
                            ("data-cal-drill", d.to_string()),
                            ("title", format!("Open day view for {d}")),
                        ],
                        vec![Node::text(d.day().to_string())],
                    );
                    let day_head = Node::el_attrs("div", vec![("class", "ui-cal-day-head".into())], vec![day_num]);
                    let mut cell_kids = vec![day_head];
                    if !events.is_empty() {
                        cell_kids.push(Node::el_attrs("div", vec![("class", "ui-cal-day-events".into())], events));
                    }
                    cells.push(Node::el_attrs(
                        "td",
                        vec![("class", classes.join(" ")), ("data-cal-day", d.to_string())],
                        cell_kids,
                    ));
                }
                rows.push(Node::el("tr", cells));
            }
            Node::el_attrs(
                "table",
                vec![("class", "ui-cal-month".into())],
                vec![thead, Node::el("tbody", rows)],
            )
        }
        ViewMode::Week => {
            let mut cols = Vec::with_capacity(all_days.len());
            for &d in &all_days {
                let events = build_day_events(d);
                let mut classes = vec!["ui-cal-week-day"];
                if d == today {
                    classes.push("ui-cal-today");
                }
                if !events.is_empty() {
                    classes.push("ui-cal-has-events");
                }
                let day_label = Node::el_attrs(
                    "span",
                    vec![
                        ("class", "ui-cal-day-num".into()),
                        ("role", "button".into()),
                        ("tabindex", "0".into()),
                        ("data-cal-drill", d.to_string()),
                        ("title", format!("Open day view for {d}")),
                    ],
                    vec![Node::text(d.strftime("%a, %b %-d").to_string())],
                );
                let col_head = Node::el_attrs("header", vec![("class", "ui-cal-week-day-head".into())], vec![day_label]);
                let events_box = if events.is_empty() {
                    Node::el_attrs("div", vec![("class", "ui-cal-day-empty".into())], vec![Node::text("—")])
                } else {
                    Node::el_attrs("div", vec![("class", "ui-cal-day-events".into())], events)
                };
                cols.push(Node::el_attrs(
                    "div",
                    vec![("class", classes.join(" ")), ("data-cal-day", d.to_string())],
                    vec![col_head, events_box],
                ));
            }
            Node::el_attrs("div", vec![("class", "ui-cal-week".into())], cols)
        }
        ViewMode::Day => {
            let events = build_day_events(anchor);
            let inner = if events.is_empty() {
                vec![Node::el_attrs(
                    "p",
                    vec![("class", "ui-cal-empty".into())],
                    vec![Node::text(format!("No notes scheduled for {title}."))],
                )]
            } else {
                vec![Node::el_attrs("div", vec![("class", "ui-cal-day-events".into())], events)]
            };
            Node::el_attrs(
                "div",
                vec![("class", "ui-cal-day-view".into()), ("data-cal-day", anchor.to_string())],
                inner,
            )
        }
    };

    let mut kids = vec![header, meta_bar];
    if let Some(err) = query_error {
        kids.push(Node::el_attrs(
            "div",
            vec![("class", "error".into())],
            vec![Node::text(format!("calendar query error: {err}"))],
        ));
    }
    kids.push(body);

    let mut root_attrs = vec![
        ("class", "ui-calendar".into()),
        ("data-cal-mode", mode.as_str().into()),
        ("data-cal-date", anchor.to_string()),
    ];
    if let Some(id) = scope {
        root_attrs.push(("data-cal-note", id.to_string()));
    }
    let cal_node = Node::el_attrs("section", root_attrs, kids);

    let mut links = Vec::new();
    collect_note_links(&cal_node, &mut links);
    vault.script_ran(&links);

    cal_node
}

/// Render only the `<section class="ui-calendar">...</section>` HTML for a calendar note at a
/// specific `(mode, anchor_date)` window, used by the interactive paginator on the page.
pub fn render_calendar_in(
    conn: &Connection,
    pages: Option<&crate::pages::PageCache>,
    note_id: Option<&str>,
    mode: Option<&str>,
    anchor_date: Option<&str>,
    fields_override: Option<&[FieldIn]>,
) -> String {
    let vault = match pages {
        Some(p) => ConnVault::with_pages(conn, p),
        None => ConnVault::new(conn),
    };
    let cfg = if let Some(fields) = fields_override {
        CalendarConfig::from_pairs(fields.iter().map(|f| (f.name.as_str(), f.text.as_str())))
    } else if let Some(id) = note_id.and_then(|id| vault.note_data(id)) {
        CalendarConfig::from_note_data(&id)
    } else {
        CalendarConfig::default()
    };
    let mode_ov = mode.filter(|s| !s.trim().is_empty()).map(ViewMode::parse);
    let date_ov = anchor_date.and_then(parse_anchor_date);
    let mut stack: Vec<String> = note_id
        .and_then(|id| vault.value(id, "title"))
        .filter(|t| !t.is_empty())
        .into_iter()
        .collect();
    let mut node = build_calendar_node(&vault, note_id, &cfg, mode_ov, date_ov, &mut stack, &Zoned::now());
    mark_links(&mut node, &|t| find_note_id(conn, t).is_ok());
    to_html(&node)
}

#[tauri::command]
pub async fn render_calendar(
    state: crate::session::VaultState,
    note_id: Option<String>,
    mode: Option<String>,
    date: Option<String>,
    fields: Option<Vec<FieldIn>>,
) -> Result<String, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = crate::vault::hold(&session);
        let Some(s) = guard.as_ref() else {
            return Err(no_vault());
        };
        Ok(render_calendar_in(
            &s.conn,
            Some(&s.pages),
            note_id.as_deref(),
            mode.as_deref(),
            date.as_deref(),
            fields.as_deref(),
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Open (or create) a calendar note with title `title` (defaulting to `"Calendar"`),
/// configured with default calendar fields.
pub fn open_calendar_in(conn: &Connection, title: Option<&str>) -> Result<NoteOut, String> {
    let wanted = title.map(str::trim).filter(|t| !t.is_empty()).unwrap_or(DEFAULT_CALENDAR_TITLE);
    if let Ok(id) = find_note_id(conn, wanted) {
        return load_note(conn, &id)?.ok_or_else(|| "calendar note is gone".to_string());
    }
    let id = uuid::Uuid::new_v4().to_string();
    let fields = vec![
        FieldIn {
            name: FIELD_TIME_KEYWORDS.to_string(),
            text: "(:scheduled)".to_string(),
        },
        FieldIn {
            name: FIELD_DURATION.to_string(),
            text: "month".to_string(),
        },
        FieldIn {
            name: FIELD_SHOW_FIELDS.to_string(),
            text: "*".to_string(),
        },
        FieldIn {
            name: FIELD_VISIBLE.to_string(),
            text: "true".to_string(),
        },
    ];
    write_note(
        conn,
        &NoteIn {
            id: id.clone(),
            title: wanted.to_string(),
            content: String::new(),
            content_type: crate::content_type::CALENDAR.to_string(),
            tags: vec!["calendar".to_string()],
            fields,
        },
    )?;
    load_note(conn, &id)?.ok_or_else(|| "calendar note is gone".to_string())
}

#[tauri::command(async)]
pub fn open_calendar(state: crate::session::VaultState, title: Option<String>) -> Result<NoteOut, String> {
    let guard = crate::vault::hold(&state.session);
    let s = guard.as_ref().ok_or_else(no_vault)?;
    open_calendar_in(&s.conn, title.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn make_note(conn: &Connection, id: &str, title: &str, content: &str, content_type: &str, tags: &[&str], fields: &[(&str, &str)]) {
        crate::note::write_note_refreshing(
            conn,
            &NoteIn {
                id: id.into(),
                title: title.into(),
                content: content.into(),
                content_type: content_type.into(),
                tags: tags.iter().map(|t| t.to_string()).collect(),
                fields: fields
                    .iter()
                    .map(|(k, v)| FieldIn {
                        name: k.to_string(),
                        text: v.to_string(),
                    })
                    .collect(),
            },
        )
        .unwrap();
    }

    #[test]
    fn calendar_projects_notes_in_place_across_month_week_and_day_views() {
        let conn = crate::db::open_scratch().unwrap();
        make_note(
            &conn,
            "appt1",
            "DR APPOINTMENT",
            "Meet with Urologist for annual checkup.\n* [ ] Bring lab work",
            crate::content_type::NOTE,
            &["medical"],
            &[
                ("scheduled", "2027-01-17"),
                ("provider", "Dr. Smith"),
                ("location", "Main Clinic"),
            ],
        );
        make_note(
            &conn,
            "appt2",
            "DENTIST",
            "Cleaning at 2:30pm",
            crate::content_type::NOTE,
            &["medical"],
            &[("scheduled", "2027-01-17 14:30"), ("location", "Downtown Dental")],
        );
        make_note(
            &conn,
            "feb_event",
            "FEB CONFERENCE",
            "Out of window event",
            crate::content_type::NOTE,
            &["work"],
            &[("scheduled", "2027-02-20")],
        );

        make_note(
            &conn,
            "cal",
            "My Calendar",
            "# Upcoming Schedule",
            crate::content_type::CALENDAR,
            &["calendar"],
            &[
                ("time-keywords", "(:scheduled :due)"),
                ("duration", "month"),
            ],
        );

        // Full page render of the calendar note includes its Rana heading + Month calendar projection
        let full_html = crate::note::render_page(Some(&conn), "# Upcoming Schedule", crate::content_type::CALENDAR, Some("cal"));
        assert!(full_html.contains("<h1>Upcoming Schedule</h1>"), "{full_html}");

        // Render January 2027 in Month view
        let jan_html = render_calendar_in(&conn, None, Some("cal"), Some("month"), Some("2027-01-17"), None);
        assert!(jan_html.contains("January 2027"), "{jan_html}");
        assert!(jan_html.contains("DR APPOINTMENT"), "{jan_html}");
        assert!(jan_html.contains("Meet with Urologist for annual checkup."), "{jan_html}");
        assert!(jan_html.contains("Dr. Smith") && jan_html.contains("Main Clinic"), "{jan_html}");
        assert!(jan_html.contains("data-task-note=\"appt1\""), "task box in event content is interactive and bound to DR APPOINTMENT: {jan_html}");
        assert!(jan_html.contains("DENTIST") && jan_html.contains("14:30"), "{jan_html}");
        assert!(!jan_html.contains("FEB CONFERENCE"), "February event is not in January month grid: {jan_html}");

        // Paginate to February 2027 in Month view
        let feb_html = render_calendar_in(&conn, None, Some("cal"), Some("month"), Some("2027-02-01"), None);
        assert!(feb_html.contains("February 2027"), "{feb_html}");
        assert!(feb_html.contains("FEB CONFERENCE"), "{feb_html}");
        assert!(!feb_html.contains("DR APPOINTMENT"), "{feb_html}");

        // Switch to Week view for 2027-01-17
        let week_html = render_calendar_in(&conn, None, Some("cal"), Some("week"), Some("2027-01-17"), None);
        assert!(week_html.contains("ui-cal-week"), "{week_html}");
        assert!(week_html.contains("DR APPOINTMENT") && week_html.contains("DENTIST"), "{week_html}");

        // Switch to Day view for 2027-01-17
        let day_html = render_calendar_in(&conn, None, Some("cal"), Some("day"), Some("2027-01-17"), None);
        assert!(day_html.contains("Sunday, January 17, 2027"), "{day_html}");
        assert!(day_html.contains("DR APPOINTMENT") && day_html.contains("DENTIST"), "{day_html}");

        // Switch to Day view for an empty day (2027-01-18)
        let empty_day = render_calendar_in(&conn, None, Some("cal"), Some("day"), Some("2027-01-18"), None);
        assert!(empty_day.contains("No notes scheduled for Monday, January 18, 2027."), "{empty_day}");
    }

    #[test]
    fn calendar_respects_custom_queries_tags_and_show_fields() {
        let conn = crate::db::open_scratch().unwrap();
        make_note(
            &conn,
            "n1",
            "DR APPOINTMENT",
            "Urologist visit",
            crate::content_type::NOTE,
            &["medical"],
            &[
                ("scheduled", "2027-01-17"),
                ("provider", "Dr. Smith"),
                ("location", "Suite 300"),
                ("secret-code", "XYZ"),
            ],
        );
        make_note(
            &conn,
            "n2",
            "TEAM SYNC",
            "Weekly standup",
            crate::content_type::NOTE,
            &["work"],
            &[("scheduled", "2027-01-17"), ("location", "Zoom")],
        );

        let fields = vec![
            FieldIn { name: "time-keywords".into(), text: "(:due :scheduled :birthday)".into() },
            FieldIn { name: "query".into(), text: "(or (tag medical) (tag clinical))".into() },
            FieldIn { name: "show-fields".into(), text: "provider, location".into() },
        ];
        let html = render_calendar_in(&conn, None, None, Some("day"), Some("2027-01-17"), Some(&fields));
        assert!(html.contains("DR APPOINTMENT"), "{html}");
        assert!(!html.contains("TEAM SYNC"), "filtered out by :tag \"medical\": {html}");
        assert!(html.contains("Dr. Smith") && html.contains("Suite 300"), "{html}");
        assert!(!html.contains("XYZ"), "secret-code is not in show-fields: {html}");
    }

    #[test]
    fn recurring_notes_expand_into_calendar_window_with_every_and_until() {
        let conn = crate::db::open_scratch().unwrap();
        make_note(
            &conn,
            "guitar",
            "Guitar Lessons",
            "Practice pentatonic scale",
            crate::content_type::NOTE,
            &["music", "enrichment"],
            &[
                ("scheduled", "2027-11-11T19:15"),
                ("every", "week"),
                ("until", "2027-12-01T00:00"),
            ],
        );

        let nov_html = render_calendar_in(&conn, None, None, Some("month"), Some("2027-11-01"), None);
        assert!(nov_html.contains("November 2027"), "{nov_html}");
        assert_eq!(nov_html.matches("data-event-note=\"guitar\"").count(), 3, "Nov 11, Nov 18, Nov 25: {nov_html}");
        assert!(nov_html.contains("19:15"), "{nov_html}");

        // Past `until` (Dec 2027) has no occurrences
        let dec_html = render_calendar_in(&conn, None, None, Some("month"), Some("2027-12-01"), None);
        assert!(!dec_html.contains("Guitar Lessons"), "stopped by until: {dec_html}");
    }

    #[test]
    fn window_navigation_steps_correctly() {
        let d = date(2027, 1, 17);
        assert_eq!(prev_anchor(ViewMode::Month, d), date(2026, 12, 1));
        assert_eq!(next_anchor(ViewMode::Month, d), date(2027, 2, 1));
        assert_eq!(prev_anchor(ViewMode::Week, d), date(2027, 1, 10));
        assert_eq!(next_anchor(ViewMode::Week, d), date(2027, 1, 24));
        assert_eq!(prev_anchor(ViewMode::Day, d), date(2027, 1, 16));
        assert_eq!(next_anchor(ViewMode::Day, d), date(2027, 1, 18));
    }
}

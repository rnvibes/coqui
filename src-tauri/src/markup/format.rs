//! How `<view format="...">` shows a value. The kind of the value (text, number,
//! true or false, date or time) decides which formats it may have, as it does
//! for inputs; a format from another kind is an error and the default is shown.

use super::bind::Category;
use crate::note::{infer, FieldValue};
use jiff::tz::TimeZone;
use jiff::Timestamp;

pub(super) const FORMATS: &[&str] = &["markup", "plain", "code", "fixed", "percent", "yesno", "check", "iso", "date", "time", "datetime", "relative"];

pub(super) fn allowed(cat: Category) -> &'static [&'static str] {
    match cat {
        Category::Text => &["markup", "plain", "code"],
        Category::Number => &["plain", "fixed", "percent"],
        Category::Boolean => &["plain", "yesno", "check"],
        Category::Time => &["iso", "date", "time", "datetime", "relative"],
    }
}

/// What is shown when `format` is not given. Titles and ids are names, not markup.
pub(super) fn default_for(cat: Category, prop: &str) -> &'static str {
    match cat {
        Category::Text if matches!(prop, "title" | "id") => "plain",
        Category::Text => "markup",
        Category::Number | Category::Boolean => "plain",
        Category::Time => "iso",
    }
}

/// The kind of value `text` is, for the property or field it came from.
pub(super) fn category_of(prop: &str, text: &str) -> Category {
    match prop {
        "created" | "modified" if text.parse::<Timestamp>().is_ok() => Category::Time,
        "title" | "content" | "id" | "created" | "modified" => Category::Text,
        _ => match infer(text) {
            FieldValue::Number(_) => Category::Number,
            FieldValue::Boolean(_) => Category::Boolean,
            FieldValue::Time { .. } => Category::Time,
            FieldValue::Text(_) => Category::Text,
        },
    }
}

/// The span a time value covers: its start, and how long it lasts in seconds.
fn span_of(prop: &str, text: &str) -> Option<(Timestamp, i64)> {
    if matches!(prop, "created" | "modified") {
        return Some((text.parse().ok()?, 1));
    }
    match infer(text) {
        FieldValue::Time { start, end, .. } => {
            let (s, e): (Timestamp, Timestamp) = (start.parse().ok()?, end.parse().ok()?);
            Some((s, e.as_second() - s.as_second()))
        }
        _ => None,
    }
}

fn plural(n: i64, unit: &str) -> String {
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

pub(super) fn relative(start: Timestamp, now: Timestamp) -> String {
    let secs = start.as_second() - now.as_second();
    let abs = secs.abs();
    let (n, unit) = match abs {
        0..=59 => return "just now".into(),
        60..=3599 => (abs / 60, "minute"),
        3600..=86399 => (abs / 3600, "hour"),
        86400..=2_591_999 => (abs / 86400, "day"),
        2_592_000..=31_535_999 => (abs / 2_592_000, "month"),
        _ => (abs / 31_536_000, "year"),
    };
    if secs < 0 {
        format!("{} ago", plural(n, unit))
    } else {
        format!("in {}", plural(n, unit))
    }
}

/// The text a non-markup format gives, or None when the value cannot be read
/// that way. `digits` is for `fixed` (default 2) and `percent` (default 0).
pub(super) fn text_of(format: &str, prop: &str, text: &str, digits: Option<usize>, now: Timestamp) -> Option<String> {
    match format {
        "plain" | "code" | "iso" | "markup" => Some(text.to_string()),
        "fixed" | "percent" => {
            let FieldValue::Number(n) = infer(text) else { return None };
            Some(if format == "fixed" {
                format!("{:.*}", digits.unwrap_or(2), n)
            } else {
                format!("{:.*}%", digits.unwrap_or(0), n * 100.0)
            })
        }
        "yesno" | "check" => {
            let FieldValue::Boolean(b) = infer(text) else { return None };
            Some(match (format, b) {
                ("yesno", true) => "yes",
                ("yesno", false) => "no",
                (_, true) => "☑",
                (_, false) => "☐",
            }
            .to_string())
        }
        "date" | "time" | "datetime" | "relative" => {
            let (start, length) = span_of(prop, text)?;
            if format == "relative" {
                return Some(relative(start, now));
            }
            let local = start.to_zoned(TimeZone::system());
            Some(match format {
                "date" => local.strftime("%Y-%m-%d").to_string(),
                "time" if length < 60 => local.strftime("%H:%M:%S").to_string(),
                "time" => local.strftime("%H:%M").to_string(),
                _ => local.strftime(if length < 60 { "%Y-%m-%d %H:%M:%S" } else { "%Y-%m-%d %H:%M" }).to_string(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    #[test]
    fn numbers_booleans_and_text_format_as_asked() {
        let now = ts("2026-01-01T00:00:00Z");
        assert_eq!(text_of("fixed", "x", "3.14159", Some(3), now).as_deref(), Some("3.142"));
        assert_eq!(text_of("fixed", "x", "5", None, now).as_deref(), Some("5.00"));
        assert_eq!(text_of("percent", "x", "0.256", None, now).as_deref(), Some("26%"));
        assert_eq!(text_of("percent", "x", "0.256", Some(1), now).as_deref(), Some("25.6%"));
        assert_eq!(text_of("fixed", "x", "words", None, now), None);
        assert_eq!(text_of("yesno", "x", "true", None, now).as_deref(), Some("yes"));
        assert_eq!(text_of("yesno", "x", "false", None, now).as_deref(), Some("no"));
        assert_eq!(text_of("check", "x", "true", None, now).as_deref(), Some("☑"));
        assert_eq!(text_of("check", "x", "false", None, now).as_deref(), Some("☐"));
        assert_eq!(text_of("plain", "x", "5 mg", None, now).as_deref(), Some("5 mg"));
    }

    #[test]
    fn relative_time_picks_the_largest_unit_and_the_direction() {
        let now = ts("2026-06-15T12:00:00Z");
        assert_eq!(relative(ts("2026-06-15T12:00:30Z"), now), "just now");
        assert_eq!(relative(ts("2026-06-15T11:55:00Z"), now), "5 minutes ago");
        assert_eq!(relative(ts("2026-06-15T11:59:00Z"), now), "1 minute ago");
        assert_eq!(relative(ts("2026-06-15T15:00:00Z"), now), "in 3 hours");
        assert_eq!(relative(ts("2026-06-12T12:00:00Z"), now), "3 days ago");
        assert_eq!(relative(ts("2026-07-20T12:00:00Z"), now), "in 1 month");
        assert_eq!(relative(ts("2024-06-15T12:00:00Z"), now), "2 years ago");
    }

    #[test]
    fn times_are_shown_in_local_time_and_each_kind_has_its_own_formats() {
        let now = ts("2026-01-01T00:00:00Z");
        // the local zone moves the clock, so compare against the same conversion
        let local = |s: &str, f: &str| ts(s).to_zoned(TimeZone::system()).strftime(f).to_string();
        let text = "2026-11-09T14:30";
        let start = span_of("when", text).unwrap().0;
        assert_eq!(text_of("date", "when", text, None, now).unwrap(), local(&start.to_string(), "%Y-%m-%d"));
        assert_eq!(text_of("time", "when", text, None, now).unwrap(), "14:30");
        assert_eq!(text_of("datetime", "when", text, None, now).unwrap(), "2026-11-09 14:30");
        assert_eq!(text_of("time", "when", "T09:15:30", None, now).unwrap(), "09:15:30", "seconds show when they were given");
        assert_eq!(text_of("date", "when", "2026-11-09", None, now).unwrap(), "2026-11-09");
        assert_eq!(text_of("date", "modified", "2026-11-10T01:23:45.5Z", None, now).unwrap(), local("2026-11-10T01:23:45.5Z", "%Y-%m-%d"));
        assert!(allowed(Category::Time).contains(&"relative") && !allowed(Category::Text).contains(&"relative"));
        assert_eq!(category_of("modified", "2026-11-10T01:23:45.5Z"), Category::Time);
        assert_eq!(category_of("title", "2026-11-09"), Category::Text);
        assert_eq!(category_of("dose", "5"), Category::Number);
        assert_eq!(default_for(Category::Text, "title"), "plain");
        assert_eq!(default_for(Category::Text, "fields.x"), "markup");
    }
}

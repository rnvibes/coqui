//! Calendar time: a rule is stored once, occurrences are computed for a bounded
//! window and compared as proper intervals, with Allen's 13 relations.
//!
//! Brought over from teke's `teke-time` crate. Intervals and their relations are
//! what stored time fields use today, through the `allen()` SQL function; the
//! recurrence rules (`TimePoint`) wait for a field type and for queries and
//! scripts to use them.
#![allow(dead_code)]

use jiff::{civil::{Date, Weekday}, Span, Timestamp, Zoned};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Date(#[from] jiff::Error),
    #[error("interval end must be after its start")]
    EmptyInterval,
    #[error("every N days requires N > 0")]
    ZeroFrequency,
    #[error("February 29 is the only Gregorian date allowed to be missing in some years")]
    InvalidYearlyDate,
    #[error("Easter offset must be within one year")]
    EasterOffsetOutOfRange,
}

pub type Result<T> = std::result::Result<T, Error>;

/// The calendar's treatment of February 29 in a non-leap year.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MissingDate {
    Skip,
    PreviousDay,
    NextDay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EasterTradition {
    Western,
    Orthodox,
}

/// `every` is a recurrence, including the one-occurrence case. More calendar
/// systems can be added without changing TimePoint or its occurrence API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Recurrence {
    Once,
    EveryDays {
        interval: u32,
    },
    EveryWeeks {
        interval: u32,
        /// Monday=0 .. Sunday=6
        weekdays: Vec<u8>,
    },
    EveryMonths {
        interval: u32,
        /// Optional `(nth, weekday_monday_zero)` pairs (1..=5, or -1 for last). Empty means same day-of-month as `starting`.
        nth_weekdays: Vec<(i8, u8)>,
    },
    EveryYears {
        interval: u32,
    },
    YearlyGregorian {
        month: i8,
        day: i8,
        missing: MissingDate,
    },
    Easter {
        tradition: EasterTradition,
        offset_days: i32,
    },
}

/// An app supplies its own typed action, such as OpenEmail or ReviewChain.
/// `starting` carries a named time zone; recurrence stays at its local time
/// across daylight-saving changes. `until` limits occurrence *starts* and is
/// inclusive. An absent `until` is indefinite only for a repeating rule.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimePoint<A> {
    pub starting: Zoned,
    pub every: Recurrence,
    pub until: Option<Zoned>,
    pub duration: Span,
    pub all_day: bool,
    pub action: A,
}

impl<A> TimePoint<A> {
    pub fn indefinite(&self) -> bool {
        !matches!(self.every, Recurrence::Once) && self.until.is_none()
    }

    pub fn validate(&self) -> Result<()> {
        let end = self.starting.checked_add(self.duration)?;
        Interval::new(self.starting.timestamp(), end.timestamp())?;
        match self.every {
            Recurrence::EveryDays { interval: 0 }
            | Recurrence::EveryWeeks { interval: 0, .. }
            | Recurrence::EveryMonths { interval: 0, .. }
            | Recurrence::EveryYears { interval: 0 } => Err(Error::ZeroFrequency),
            Recurrence::YearlyGregorian { month, day, .. }
                if Date::new(2000, month, day).is_err() =>
            {
                Err(Error::InvalidYearlyDate)
            }
            Recurrence::Easter { offset_days, .. } if offset_days.unsigned_abs() > 366 => {
                Err(Error::EasterOffsetOutOfRange)
            }
            _ => Ok(()),
        }
    }

    /// Return occurrences intersecting the half-open window [from, to).
    /// A finite window makes even an indefinite schedule safe to expand.
    pub fn occurrences_between(&self, from: Timestamp, to: Timestamp) -> Result<Vec<Occurrence>> {
        self.validate()?;
        Interval::new(from, to)?;
        let mut out = Vec::new();
        match &self.every {
            Recurrence::Once => self.push_occurrence(self.starting.clone(), from, to, &mut out)?,
            Recurrence::EveryDays { interval } => {
                let mut date = self.starting.date();
                let last = to.to_zoned(self.starting.time_zone().clone()).date();
                while date <= last {
                    let start = date
                        .to_datetime(self.starting.time())
                        .to_zoned(self.starting.time_zone().clone())?;
                    if self.past_until(&start) {
                        break;
                    }
                    self.push_occurrence(start, from, to, &mut out)?;
                    date = date.checked_add(Span::new().days(*interval as i64))?;
                }
            }
            Recurrence::EveryWeeks { interval, weekdays } => {
                let tz = self.starting.time_zone().clone();
                let days: Vec<u8> = if weekdays.is_empty() {
                    vec![self.starting.weekday().to_monday_zero_offset() as u8]
                } else {
                    weekdays.clone()
                };
                let start_date = self.starting.date();
                let start_mon = start_date
                    .checked_sub(Span::new().days(start_date.weekday().to_monday_zero_offset() as i64))?;
                let last = to.to_zoned(tz.clone()).date();
                let mut week_mon = start_mon;
                while week_mon <= last {
                    for off in 0..7i64 {
                        let d = week_mon.checked_add(Span::new().days(off))?;
                        if d > last {
                            break;
                        }
                        if d < start_date || !days.contains(&(d.weekday().to_monday_zero_offset() as u8)) {
                            continue;
                        }
                        let start = d.to_datetime(self.starting.time()).to_zoned(tz.clone())?;
                        if self.past_until(&start) {
                            return Ok(out);
                        }
                        self.push_occurrence(start, from, to, &mut out)?;
                    }
                    week_mon = week_mon.checked_add(Span::new().days((*interval as i64) * 7))?;
                }
            }
            Recurrence::EveryMonths { interval, nth_weekdays } => {
                let tz = self.starting.time_zone().clone();
                let start_date = self.starting.date();
                let last = to.to_zoned(tz.clone()).date();
                let mut month_first = Date::new(start_date.year(), start_date.month(), 1)?;
                while month_first <= last {
                    let mut month_dates: Vec<Date> = Vec::new();
                    if nth_weekdays.is_empty() {
                        let days_in_month = month_first.days_in_month();
                        let day = start_date.day().min(days_in_month);
                        month_dates.push(Date::new(month_first.year(), month_first.month(), day)?);
                    } else {
                        for &(nth, wd) in nth_weekdays {
                            if let Some(d) = nth_weekday_of_month(month_first.year(), month_first.month(), nth, wd)? {
                                if !month_dates.contains(&d) {
                                    month_dates.push(d);
                                }
                            }
                        }
                        month_dates.sort();
                    }
                    for d in month_dates {
                        if d < start_date || d > last {
                            continue;
                        }
                        let start = d.to_datetime(self.starting.time()).to_zoned(tz.clone())?;
                        if self.past_until(&start) {
                            return Ok(out);
                        }
                        self.push_occurrence(start, from, to, &mut out)?;
                    }
                    month_first = month_first.checked_add(Span::new().months(*interval as i64))?;
                }
            }
            Recurrence::EveryYears { interval } => {
                let tz = self.starting.time_zone().clone();
                let start_date = self.starting.date();
                let last_year = to.to_zoned(tz.clone()).year();
                let mut year = start_date.year();
                while year <= last_year {
                    if let Some(d) = yearly_date(year, start_date.month(), start_date.day(), MissingDate::PreviousDay)? {
                        let start = d.to_datetime(self.starting.time()).to_zoned(tz.clone())?;
                        if self.past_until(&start) {
                            break;
                        }
                        self.push_occurrence(start, from, to, &mut out)?;
                    }
                    year = year.saturating_add(*interval as i16);
                }
            }
            Recurrence::YearlyGregorian {
                month,
                day,
                missing,
            } => {
                let last = to.to_zoned(self.starting.time_zone().clone()).year();
                for year in self.starting.year()..=last {
                    let Some(date) = yearly_date(year, *month, *day, *missing)? else {
                        continue;
                    };
                    let start = date
                        .to_datetime(self.starting.time())
                        .to_zoned(self.starting.time_zone().clone())?;
                    if self.past_until(&start) {
                        break;
                    }
                    self.push_occurrence(start, from, to, &mut out)?;
                }
            }
            Recurrence::Easter {
                tradition,
                offset_days,
            } => {
                let last = to.to_zoned(self.starting.time_zone().clone()).year();
                // An offset can place an Easter-relative day in an adjacent
                // Gregorian year, so include the neighboring rule years.
                for year in self.starting.year().saturating_sub(1)..=last.saturating_add(1) {
                    let date = easter_date(year, *tradition)?
                        .checked_add(Span::new().days(*offset_days as i64))?;
                    let start = date
                        .to_datetime(self.starting.time())
                        .to_zoned(self.starting.time_zone().clone())?;
                    if self.past_until(&start) {
                        break;
                    }
                    self.push_occurrence(start, from, to, &mut out)?;
                }
            }
        }
        Ok(out)
    }

    fn past_until(&self, start: &Zoned) -> bool {
        self.until
            .as_ref()
            .is_some_and(|end| start.timestamp() > end.timestamp())
    }

    fn push_occurrence(
        &self,
        start: Zoned,
        from: Timestamp,
        to: Timestamp,
        out: &mut Vec<Occurrence>,
    ) -> Result<()> {
        if start.timestamp() < self.starting.timestamp() || self.past_until(&start) {
            return Ok(());
        }
        let end = start.checked_add(self.duration)?;
        let interval = Interval::new(start.timestamp(), end.timestamp())?;
        if interval.start < to && from < interval.end {
            out.push(Occurrence {
                start,
                end,
                interval,
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Occurrence {
    pub start: Zoned,
    pub end: Zoned,
    pub interval: Interval,
}

/// A proper, half-open interval. Points/deadlines are represented separately;
/// a zero-length interval cannot satisfy Allen's 13 exhaustive relations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interval {
    pub start: Timestamp,
    pub end: Timestamp,
}

impl Interval {
    pub fn new(start: Timestamp, end: Timestamp) -> Result<Self> {
        if start >= end {
            return Err(Error::EmptyInterval);
        }
        Ok(Self { start, end })
    }

    pub fn relation(self, other: Self) -> AllenRelation {
        use AllenRelation::*;
        let (a, b) = (self, other);
        if a.end < b.start {
            Before
        } else if a.end == b.start {
            Meets
        } else if a.start > b.end {
            After
        } else if a.start == b.end {
            MetBy
        } else if a.start == b.start && a.end == b.end {
            Equal
        } else if a.start == b.start {
            if a.end < b.end {
                Starts
            } else {
                StartedBy
            }
        } else if a.end == b.end {
            if a.start > b.start {
                Finishes
            } else {
                FinishedBy
            }
        } else if a.start < b.start {
            if a.end < b.end {
                Overlaps
            } else {
                Contains
            }
        } else if a.end < b.end {
            During
        } else {
            OverlappedBy
        }
    }
}

impl AllenRelation {
    /// The name queries use: lower case, words joined by `_`.
    pub fn name(self) -> &'static str {
        use AllenRelation::*;
        match self {
            Before => "before",
            Meets => "meets",
            Overlaps => "overlaps",
            Starts => "starts",
            During => "during",
            Finishes => "finishes",
            Equal => "equal",
            After => "after",
            MetBy => "met_by",
            OverlappedBy => "overlapped_by",
            StartedBy => "started_by",
            Contains => "contains",
            FinishedBy => "finished_by",
        }
    }
}

/// The relation of two spans given as the UTC text stored in time fields, or
/// None when a bound is missing, is not a time, or a span is empty or backwards.
pub fn relation_of_text(a_start: &str, a_end: &str, b_start: &str, b_end: &str) -> Option<&'static str> {
    let span = |s: &str, e: &str| Interval::new(s.parse().ok()?, e.parse().ok()?).ok();
    Some(span(a_start, a_end)?.relation(span(b_start, b_end)?).name())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AllenRelation {
    Before,
    Meets,
    Overlaps,
    Starts,
    During,
    Finishes,
    Equal,
    After,
    MetBy,
    OverlappedBy,
    StartedBy,
    Contains,
    FinishedBy,
}

fn nth_weekday_of_month(year: i16, month: i8, nth: i8, wd_mon0: u8) -> Result<Option<Date>> {
    let first = Date::new(year, month, 1)?;
    let last_day = first.days_in_month();
    if nth == -1 {
        let last = Date::new(year, month, last_day)?;
        let diff = (last.weekday().to_monday_zero_offset() - wd_mon0 as i8).rem_euclid(7);
        return Ok(Some(last.checked_sub(Span::new().days(diff as i64))?));
    }
    if nth <= 0 || nth > 5 {
        return Ok(None);
    }
    let diff = (wd_mon0 as i8 - first.weekday().to_monday_zero_offset()).rem_euclid(7);
    let day = 1 + diff + (nth - 1) * 7;
    if day > last_day {
        Ok(None)
    } else {
        Ok(Some(Date::new(year, month, day)?))
    }
}

fn parse_weekday(s: &str) -> Option<u8> {
    let wd = match s.trim().trim_start_matches("#:").trim_start_matches(':').to_ascii_lowercase().as_str() {
        "mon" | "monday" => Weekday::Monday,
        "tue" | "tuesday" => Weekday::Tuesday,
        "wed" | "wednesday" => Weekday::Wednesday,
        "thu" | "thursday" => Weekday::Thursday,
        "fri" | "friday" => Weekday::Friday,
        "sat" | "saturday" => Weekday::Saturday,
        "sun" | "sunday" => Weekday::Sunday,
        _ => return None,
    };
    Some(wd.to_monday_zero_offset() as u8)
}

fn tokenize_sexpr(src: &str) -> std::result::Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut chars = src.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '(' || c == ')' {
            tokens.push(c.to_string());
            chars.next();
        } else if c == '\'' {
            chars.next();
        } else {
            let mut word = String::new();
            while let Some(&ch) = chars.peek() {
                if ch.is_whitespace() || ch == '(' || ch == ')' {
                    break;
                }
                word.push(ch);
                chars.next();
            }
            tokens.push(word);
        }
    }
    Ok(tokens)
}

#[derive(Debug)]
enum SExpr {
    Atom(String),
    List(Vec<SExpr>),
}

fn parse_sexpr(tokens: &[String], pos: &mut usize) -> std::result::Result<SExpr, String> {
    let Some(tok) = tokens.get(*pos) else {
        return Err("unexpected end of recurrence rule".into());
    };
    *pos += 1;
    if tok == "(" {
        let mut items = Vec::new();
        while tokens.get(*pos).map(String::as_str) != Some(")") {
            if *pos >= tokens.len() {
                return Err("unclosed `(` in recurrence rule".into());
            }
            items.push(parse_sexpr(tokens, pos)?);
        }
        *pos += 1;
        Ok(SExpr::List(items))
    } else if tok == ")" {
        Err("unexpected `)` in recurrence rule".into())
    } else {
        Ok(SExpr::Atom(tok.clone()))
    }
}

fn parse_every_expr(expr: &SExpr, default_interval: u32) -> std::result::Result<Recurrence, String> {
    match expr {
        SExpr::Atom(a) => {
            let clean = a.trim_start_matches("#:").trim_start_matches(':').to_ascii_lowercase();
            if let Some(wd) = parse_weekday(&clean) {
                return Ok(Recurrence::EveryWeeks { interval: default_interval, weekdays: vec![wd] });
            }
            match clean.as_str() {
                "day" | "daily" => Ok(Recurrence::EveryDays { interval: default_interval }),
                "week" | "weekly" => Ok(Recurrence::EveryWeeks { interval: default_interval, weekdays: vec![] }),
                "month" | "monthly" => Ok(Recurrence::EveryMonths { interval: default_interval, nth_weekdays: vec![] }),
                "year" | "yearly" => Ok(Recurrence::EveryYears { interval: default_interval }),
                _ => Err(format!("unknown recurrence `{a}`")),
            }
        }
        SExpr::List(items) => {
            let Some(first) = items.first() else {
                return Err("empty recurrence list".into());
            };
            let SExpr::Atom(head) = first else {
                return Err("recurrence list must start with a unit or weekday".into());
            };
            let head_clean = head.trim_start_matches("#:").trim_start_matches(':').to_ascii_lowercase();
            if head_clean == "other" {
                if items.len() != 2 {
                    return Err("`other` expects one inner rule, e.g. (other :day) or (other (month (1 :tue)))".into());
                }
                return parse_every_expr(&items[1], 2);
            }
            if parse_weekday(&head_clean).is_some() {
                let mut weekdays = Vec::new();
                for item in items {
                    let SExpr::Atom(w) = item else {
                        return Err("weekday list may only contain weekdays like (:mon :tue :wed)".into());
                    };
                    let Some(wd) = parse_weekday(w) else {
                        return Err(format!("unknown weekday `{w}`"));
                    };
                    weekdays.push(wd);
                }
                return Ok(Recurrence::EveryWeeks { interval: default_interval, weekdays });
            }
            let mut idx = 1;
            let mut interval = default_interval;
            if let Some(SExpr::Atom(n_str)) = items.get(idx) {
                if let Ok(n) = n_str.parse::<u32>() {
                    if n == 0 {
                        return Err("recurrence interval must be > 0".into());
                    }
                    interval = n;
                    idx += 1;
                }
            }
            match head_clean.as_str() {
                "day" | "daily" => {
                    if idx < items.len() {
                        return Err("unexpected extra arguments in `(day ...)`".into());
                    }
                    Ok(Recurrence::EveryDays { interval })
                }
                "year" | "yearly" => {
                    if idx < items.len() {
                        return Err("unexpected extra arguments in `(year ...)`".into());
                    }
                    Ok(Recurrence::EveryYears { interval })
                }
                "week" | "weekly" => {
                    let mut weekdays = Vec::new();
                    for item in &items[idx..] {
                        let SExpr::Atom(w) = item else {
                            return Err("`(week ...)` expects weekdays like :mon :wed".into());
                        };
                        let Some(wd) = parse_weekday(w) else {
                            return Err(format!("unknown weekday `{w}` in `(week ...)`"));
                        };
                        weekdays.push(wd);
                    }
                    Ok(Recurrence::EveryWeeks { interval, weekdays })
                }
                "month" | "monthly" => {
                    let mut nth_weekdays = Vec::new();
                    for item in &items[idx..] {
                        let SExpr::List(pair) = item else {
                            return Err("`(month ...)` expects `(N :weekday)` pairs like `(1 :tue)`".into());
                        };
                        if pair.len() != 2 {
                            return Err("`(month ...)` pair must be `(N :weekday)`".into());
                        }
                        let (SExpr::Atom(n_s), SExpr::Atom(w_s)) = (&pair[0], &pair[1]) else {
                            return Err("`(month ...)` pair must be `(N :weekday)`".into());
                        };
                        let nth: i8 = n_s.parse().map_err(|_| format!("invalid week number `{n_s}`"))?;
                        let Some(wd) = parse_weekday(w_s) else {
                            return Err(format!("unknown weekday `{w_s}`"));
                        };
                        nth_weekdays.push((nth, wd));
                    }
                    Ok(Recurrence::EveryMonths { interval, nth_weekdays })
                }
                _ => Err(format!("unknown recurrence `{head}`")),
            }
        }
    }
}

/// Parse an `every` field value into a `Recurrence`.
pub fn parse_every(raw: &str) -> std::result::Result<Recurrence, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty recurrence rule".into());
    }
    let tokens = tokenize_sexpr(trimmed)?;
    let mut pos = 0;
    let expr = parse_sexpr(&tokens, &mut pos)?;
    if pos < tokens.len() {
        return Err("unexpected trailing tokens in recurrence rule".into());
    }
    parse_every_expr(&expr, 1)
}

fn yearly_date(year: i16, month: i8, day: i8, missing: MissingDate) -> Result<Option<Date>> {
    if let Ok(date) = Date::new(year, month, day) {
        return Ok(Some(date));
    }
    if (month, day) != (2, 29) {
        return Err(Error::InvalidYearlyDate);
    }
    match missing {
        MissingDate::Skip => Ok(None),
        MissingDate::PreviousDay => Ok(Some(Date::new(year, 2, 28)?)),
        MissingDate::NextDay => Ok(Some(Date::new(year, 3, 1)?)),
    }
}

/// Integer Gregorian computus, with an Orthodox Julian result converted to
/// the corresponding civil Gregorian date.
pub fn easter_date(year: i16, tradition: EasterTradition) -> Result<Date> {
    let y = year as i32;
    match tradition {
        EasterTradition::Western => {
            let a = y.rem_euclid(19);
            let b = y.div_euclid(100);
            let c = y.rem_euclid(100);
            let d = b / 4;
            let e = b % 4;
            let f = (b + 8) / 25;
            let g = (b - f + 1) / 3;
            let h = (19 * a + b - d - g + 15).rem_euclid(30);
            let i = c / 4;
            let k = c % 4;
            let l = (32 + 2 * e + 2 * i - h - k).rem_euclid(7);
            let m = (a + 11 * h + 22 * l) / 451;
            let n = h + l - 7 * m + 114;
            Ok(Date::new(year, (n / 31) as i8, (n % 31 + 1) as i8)?)
        }
        EasterTradition::Orthodox => {
            let a = y.rem_euclid(4);
            let b = y.rem_euclid(7);
            let c = y.rem_euclid(19);
            let d = (19 * c + 15).rem_euclid(30);
            let e = (2 * a + 4 * b - d + 34).rem_euclid(7);
            let n = d + e + 114;
            let (month, day) = (n / 31, n % 31 + 1);
            let a = (14 - month) / 12;
            let jy = y + 4800 - a;
            let jm = month + 12 * a - 3;
            let jdn = day + (153 * jm + 2) / 5 + 365 * jy + jy / 4 - 32083;
            let a = jdn + 32044;
            let b = (4 * a + 3) / 146097;
            let c = a - (146097 * b) / 4;
            let d = (4 * c + 3) / 1461;
            let e = c - (1461 * d) / 4;
            let m = (5 * e + 2) / 153;
            Ok(Date::new(
                (100 * b + d - 4800 + m / 10) as i16,
                (m + 3 - 12 * (m / 10)) as i8,
                (e - (153 * m + 2) / 5 + 1) as i8,
            )?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timestamp(hour: u8) -> Timestamp {
        format!("2024-01-01T{hour:02}:00:00Z").parse().unwrap()
    }

    fn interval(start: u8, end: u8) -> Interval {
        Interval::new(timestamp(start), timestamp(end)).unwrap()
    }

    #[test]
    fn relations_have_query_names_and_text_spans_are_read() {
        assert_eq!(relation_of_text("2024-01-01T02:00:00Z", "2024-01-01T05:00:00Z", "2024-01-01T05:00:00Z", "2024-01-01T09:00:00Z"), Some("meets"));
        assert_eq!(relation_of_text("2024-01-01T03:00:00Z", "2024-01-01T04:00:00Z", "2024-01-01T02:00:00Z", "2024-01-01T05:00:00Z"), Some("during"));
        assert_eq!(relation_of_text("2024-01-01T05:00:00Z", "2024-01-01T05:00:00Z", "2024-01-01T02:00:00Z", "2024-01-01T05:00:00Z"), None, "empty");
        assert_eq!(relation_of_text("soon", "2024-01-01T05:00:00Z", "2024-01-01T02:00:00Z", "2024-01-01T05:00:00Z"), None, "not a time");
        let names: std::collections::HashSet<_> = [
            AllenRelation::Before, AllenRelation::Meets, AllenRelation::Overlaps, AllenRelation::Starts, AllenRelation::During,
            AllenRelation::Finishes, AllenRelation::Equal, AllenRelation::After, AllenRelation::MetBy, AllenRelation::OverlappedBy,
            AllenRelation::StartedBy, AllenRelation::Contains, AllenRelation::FinishedBy,
        ]
        .into_iter()
        .map(AllenRelation::name)
        .collect();
        assert_eq!(names.len(), 13);
    }

    #[test]
    fn all_thirteen_allen_relations_are_distinct() {
        use AllenRelation::*;
        let a = interval(2, 5);
        let cases = [
            (interval(7, 9), Before),
            (interval(5, 9), Meets),
            (interval(4, 7), Overlaps),
            (interval(2, 7), Starts),
            (interval(1, 7), During),
            (interval(1, 5), Finishes),
            (interval(2, 5), Equal),
            (interval(0, 1), After),
            (interval(0, 2), MetBy),
            (interval(0, 3), OverlappedBy),
            (interval(2, 4), StartedBy),
            (interval(3, 4), Contains),
            (interval(3, 5), FinishedBy),
        ];
        for (b, expected) in cases {
            assert_eq!(a.relation(b), expected, "{a:?} versus {b:?}");
        }
    }

    #[test]
    fn leap_day_rule_can_skip_or_observe() {
        let starting = "2024-02-29T09:00:00-05:00[America/New_York]"
            .parse::<Zoned>()
            .unwrap();
        let mut point = TimePoint {
            starting,
            every: Recurrence::YearlyGregorian {
                month: 2,
                day: 29,
                missing: MissingDate::Skip,
            },
            until: None,
            duration: Span::new().hours(1),
            all_day: false,
            action: "celebrate",
        };
        let from = "2025-02-27T00:00:00Z".parse().unwrap();
        let to = "2025-03-02T00:00:00Z".parse().unwrap();
        assert!(point.indefinite());
        assert!(point.occurrences_between(from, to).unwrap().is_empty());
        point.every = Recurrence::YearlyGregorian {
            month: 2,
            day: 29,
            missing: MissingDate::PreviousDay,
        };
        let occurrences = point.occurrences_between(from, to).unwrap();
        assert_eq!(occurrences.len(), 1);
        assert_eq!(occurrences[0].start.date(), Date::new(2025, 2, 28).unwrap());
    }

    #[test]
    fn easter_traditions_and_offsets_are_computed() {
        assert_eq!(
            easter_date(2024, EasterTradition::Western).unwrap(),
            Date::new(2024, 3, 31).unwrap()
        );
        assert_eq!(
            easter_date(2024, EasterTradition::Orthodox).unwrap(),
            Date::new(2024, 5, 5).unwrap()
        );
        assert_eq!(
            easter_date(2025, EasterTradition::Orthodox).unwrap(),
            Date::new(2025, 4, 20).unwrap()
        );

        let point = TimePoint {
            starting: "2023-12-01T09:00:00-05:00[America/New_York]"
                .parse::<Zoned>()
                .unwrap(),
            every: Recurrence::Easter {
                tradition: EasterTradition::Western,
                offset_days: -100,
            },
            until: None,
            duration: Span::new().hours(1),
            all_day: false,
            action: (),
        };
        let from = "2023-12-01T00:00:00Z".parse().unwrap();
        let to = "2024-01-01T00:00:00Z".parse().unwrap();
        let dates: Vec<Date> = point
            .occurrences_between(from, to)
            .unwrap()
            .into_iter()
            .map(|o| o.start.date())
            .collect();
        assert_eq!(dates, vec![Date::new(2023, 12, 22).unwrap()]);
    }

    #[test]
    fn until_is_inclusive_for_starts_and_once_is_not_indefinite() {
        let starting = "2024-01-01T09:00:00-05:00[America/New_York]"
            .parse::<Zoned>()
            .unwrap();
        let mut point = TimePoint {
            starting: starting.clone(),
            every: Recurrence::EveryDays { interval: 1 },
            until: Some(starting.checked_add(Span::new().days(1)).unwrap()),
            duration: Span::new().hours(1),
            all_day: false,
            action: (),
        };
        let from = "2024-01-01T00:00:00Z".parse().unwrap();
        let to = "2024-01-04T00:00:00Z".parse().unwrap();
        assert_eq!(point.occurrences_between(from, to).unwrap().len(), 2);
        point.every = Recurrence::Once;
        point.until = None;
        assert!(!point.indefinite());
        assert_eq!(point.occurrences_between(from, to).unwrap().len(), 1);
    }

    #[test]
    fn daily_recurrence_keeps_local_clock_across_dst() {
        let point = TimePoint {
            starting: "2024-03-09T09:00:00-05:00[America/New_York]"
                .parse::<Zoned>()
                .unwrap(),
            every: Recurrence::EveryDays { interval: 1 },
            until: None,
            duration: Span::new().hours(1),
            all_day: false,
            action: (),
        };
        let from = "2024-03-09T00:00:00Z".parse().unwrap();
        let to = "2024-03-12T00:00:00Z".parse().unwrap();
        let starts: Vec<String> = point
            .occurrences_between(from, to)
            .unwrap()
            .into_iter()
            .map(|o| o.start.to_string())
            .collect();
        assert_eq!(starts.len(), 3);
        assert!(starts[0].contains("09:00:00-05:00"));
        assert!(starts[1].contains("09:00:00-04:00"));
    }
}

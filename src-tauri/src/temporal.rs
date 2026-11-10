//! Calendar time: a rule is stored once, occurrences are computed for a bounded
//! window and compared as proper intervals, with Allen's 13 relations.
//!
//! Brought over from teke's `teke-time` crate. Intervals and their relations are
//! what stored time fields use today, through the `allen()` SQL function; the
//! recurrence rules (`TimePoint`) wait for a field type and for queries and
//! scripts to use them.
#![allow(dead_code)]

use jiff::{civil::Date, Span, Timestamp, Zoned};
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
            Recurrence::EveryDays { interval: 0 } => Err(Error::ZeroFrequency),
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
        match self.every {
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
                    date = date.checked_add(Span::new().days(interval as i64))?;
                }
            }
            Recurrence::YearlyGregorian {
                month,
                day,
                missing,
            } => {
                let last = to.to_zoned(self.starting.time_zone().clone()).year();
                for year in self.starting.year()..=last {
                    let Some(date) = yearly_date(year, month, day, missing)? else {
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
                    let date = easter_date(year, tradition)?
                        .checked_add(Span::new().days(offset_days as i64))?;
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

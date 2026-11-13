use jiff::{civil, tz::TimeZone, SignedDuration, Timestamp, Zoned};

#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    Text(String),
    Number(f64),
    Boolean(bool),
    /// A span [start, end). `start` and `end` are UTC, and are what queries compare.
    /// What was written is the wall-clock span `wall_start`..`wall_end` (`2026-11-17T15:00:00`):
    /// with a `zone` (an IANA name) it is one moment, anchored there; with none it is
    /// floating, meaning that reading wherever the reader is, and its UTC is only what that
    /// reading is in this computer's zone now. A bare date is the whole day it names, floating.
    Time { start: String, end: String, zone: Option<String>, wall_start: String, wall_end: String },
}

fn number_text(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 9e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn digits(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_digit())
}

fn parse_clock(s: &str) -> Option<(civil::Time, SignedDuration)> {
    let parts: Vec<&str> = s.split(':').collect();
    if !(parts.len() == 2 || parts.len() == 3) || !parts.iter().all(|p| digits(p, 2)) {
        return None;
    }
    let h: i8 = parts[0].parse().ok()?;
    let m: i8 = parts[1].parse().ok()?;
    let sec: i8 = if parts.len() == 3 { parts[2].parse().ok()? } else { 0 };
    let time = civil::Time::new(h, m, sec, 0).ok()?;
    let precision = SignedDuration::from_secs(if parts.len() == 3 { 1 } else { 60 });
    Some((time, precision))
}

fn parse_date(s: &str) -> Option<civil::Date> {
    let p: Vec<&str> = s.split('-').collect();
    if p.len() != 3 || !digits(p[0], 4) || !digits(p[1], 2) || !digits(p[2], 2) {
        return None;
    }
    civil::Date::new(p[0].parse().ok()?, p[1].parse().ok()?, p[2].parse().ok()?).ok()
}

/// What was written as a time, before it is put on any zone.
struct Wall {
    start: civil::DateTime,
    end: civil::DateTime,
}

impl Wall {
    fn at(date: civil::Date, time: civil::Time, precision: SignedDuration) -> Option<Wall> {
        let start = date.to_datetime(time);
        Some(Wall { start, end: start.checked_add(precision).ok()? })
    }

    /// A date is the whole of the day it names.
    fn whole_day(&self) -> bool {
        self.start.time() == civil::Time::midnight() && self.start.date().tomorrow().ok().map(|d| d.to_datetime(civil::Time::midnight())) == Some(self.end)
    }
}

/// A time as typed: `2026-11-09` (the whole day), `2026-11-09T14:30`,
/// `2026-11-09 14:30:15`, or `T14:30` (on `today`).
fn parse_wall(s: &str, today: civil::Date) -> Option<Wall> {
    if let Some(rest) = s.strip_prefix('T') {
        let (time, precision) = parse_clock(rest)?;
        return Wall::at(today, time, precision);
    }
    if let Some(date) = parse_date(s) {
        let midnight = civil::Time::midnight();
        return Some(Wall { start: date.to_datetime(midnight), end: date.tomorrow().ok()?.to_datetime(midnight) });
    }
    let (d, t) = s.split_once(['T', ' '])?;
    let date = parse_date(d)?;
    let (time, precision) = parse_clock(t)?;
    Wall::at(date, time, precision)
}

/// The value a written span is, on `zone` (this computer's zone when it has none).
fn place(wall: &Wall, zone: Option<(&TimeZone, &str)>) -> Option<FieldValue> {
    let tz = zone.map(|(z, _)| z.clone()).unwrap_or_else(TimeZone::system);
    let start = wall.start.to_zoned(tz.clone()).ok()?.timestamp();
    let end = wall.end.to_zoned(tz).ok()?.timestamp();
    Some(FieldValue::Time {
        start: start.to_string(),
        end: end.to_string(),
        zone: zone.map(|(_, name)| name.to_string()),
        wall_start: wall.start.to_string(),
        wall_end: wall.end.to_string(),
    })
}

fn parse_time(s: &str) -> Option<FieldValue> {
    if let Some((rest, zone, name)) = crate::zones::split_zone(s) {
        // a zone goes with a time of day; a date has none, because it is a day, not a moment
        let today = Timestamp::now().to_zoned(zone.clone()).date();
        let wall = parse_wall(rest, today).filter(|w| !w.whole_day())?;
        return place(&wall, Some((&zone, &name)));
    }
    place(&parse_wall(s, Zoned::now().date())?, None)
}

/// Where a time field is, for the field editor: `floating` or its zone's name. A date, and
/// anything that is not a time, has none.
pub fn when_of(text: &str) -> Option<String> {
    let FieldValue::Time { zone, wall_start, wall_end, .. } = infer(text) else { return None };
    let whole_day = {
        let (s, e): (civil::DateTime, civil::DateTime) = (wall_start.parse().ok()?, wall_end.parse().ok()?);
        Wall { start: s, end: e }.whole_day()
    };
    match zone {
        Some(z) => Some(z),
        None if whole_day => None,
        None => Some("floating".to_string()),
    }
}

/// The value a typed text means: quotes force text; `true`/`false`, a number
/// that prints back exactly as written, and the time forms above are typed;
/// anything else is text.
pub fn infer(raw: &str) -> FieldValue {
    let t = raw.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        return FieldValue::Text(t[1..t.len() - 1].to_string());
    }
    match t.to_ascii_lowercase().as_str() {
        "true" | "#t" => return FieldValue::Boolean(true),
        "false" | "#f" => return FieldValue::Boolean(false),
        _ => {}
    }
    if let Ok(n) = t.parse::<f64>() {
        if n.is_finite() && number_text(n) == t {
            return FieldValue::Number(n);
        }
    }
    parse_time(t).unwrap_or_else(|| FieldValue::Text(raw.to_string()))
}


pub(super) fn kind_name(v: &FieldValue) -> &'static str {
    match v {
        FieldValue::Text(_) => "text",
        FieldValue::Number(_) => "a number",
        FieldValue::Boolean(_) => "true or false",
        FieldValue::Time { .. } => "a date or time",
    }
}

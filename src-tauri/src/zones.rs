//! Time zones as people write them after a time: `15:00 America/New_York`, `15:00 ET`.
//!
//! A time with no zone is floating: it means that wall-clock reading wherever the
//! reader is. A time with a zone is one moment, anchored to that zone. The zone is kept
//! as its IANA name (`America/New_York`), never as an offset, so that daylight saving
//! time is right on both sides of a change.

use jiff::tz::TimeZone;

/// Names people use for the zones they mean, and the IANA zone each is. `EST` means
/// Eastern, with its daylight saving time, as it does in speech; a fixed offset with
/// no daylight saving is never what is meant. Only these US zones and UTC have
/// short names; anything else is written as its IANA name.
const ALIASES: &[(&str, &str)] = &[
    ("ET", "America/New_York"),
    ("EST", "America/New_York"),
    ("EDT", "America/New_York"),
    ("EASTERN", "America/New_York"),
    ("CT", "America/Chicago"),
    ("CST", "America/Chicago"),
    ("CDT", "America/Chicago"),
    ("CENTRAL", "America/Chicago"),
    ("MT", "America/Denver"),
    ("MST", "America/Denver"),
    ("MDT", "America/Denver"),
    ("MOUNTAIN", "America/Denver"),
    ("PT", "America/Los_Angeles"),
    ("PST", "America/Los_Angeles"),
    ("PDT", "America/Los_Angeles"),
    ("PACIFIC", "America/Los_Angeles"),
    ("UTC", "UTC"),
];

/// The zone a word names, and its IANA name. A word with no `/` is a zone only if it is
/// one of the short names, so that ordinary words are not taken for zones.
pub fn resolve(word: &str) -> Option<(TimeZone, String)> {
    let upper = word.to_ascii_uppercase();
    let name = match ALIASES.iter().find(|(a, _)| *a == upper) {
        Some((_, iana)) => iana.to_string(),
        None if word.contains('/') => word.to_string(),
        None => return None,
    };
    let zone = TimeZone::get(&name).ok()?;
    let canonical = zone.iana_name().map(str::to_string).unwrap_or(name);
    Some((zone, canonical))
}

/// `text` with a zone as its last word: what comes before it, and the zone.
pub fn split_zone(text: &str) -> Option<(&str, TimeZone, String)> {
    let text = text.trim();
    let (rest, word) = text.rsplit_once(char::is_whitespace)?;
    let (zone, name) = resolve(word.trim())?;
    Some((rest.trim_end(), zone, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names_and_iana_names_resolve_to_the_iana_zone() {
        for word in ["ET", "est", "Eastern", "America/New_York"] {
            assert_eq!(resolve(word).unwrap().1, "America/New_York", "{word}");
        }
        assert_eq!(resolve("PT").unwrap().1, "America/Los_Angeles");
        assert_eq!(resolve("UTC").unwrap().1, "UTC");
        assert_eq!(resolve("Europe/Paris").unwrap().1, "Europe/Paris");
    }

    #[test]
    fn ordinary_words_and_unknown_names_are_not_zones() {
        for word in ["Monday", "Japan", "noon", "Not/AZone", "IST"] {
            assert!(resolve(word).is_none(), "{word}");
        }
    }

    #[test]
    fn the_zone_is_the_last_word() {
        let (rest, _, name) = split_zone("2026-11-17T15:00 ET").unwrap();
        assert_eq!((rest, name.as_str()), ("2026-11-17T15:00", "America/New_York"));
        assert!(split_zone("2026-11-17T15:00").is_none());
        assert!(split_zone("ET").is_none());
    }
}

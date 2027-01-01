//! Personal names, the one place they are read: BibTeX's `author` list split into people, each person's family and
//! given names (`Family, Given` or `Given Family`, with `van`/`de` particles and `Jr.`), initials, and the turn of a
//! printed name into BibTeX's `Family, Given`. Every style, the cite key and the Library use these.

/// Split BibTeX's `author` (or `editor`) list into people: `" and "` separates them, and so does `;`, which file
/// metadata and older notes use. Inside braces (`{Food and Drug Administration}`) neither does.
pub fn split_authors(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut from, mut depth) = (0, 0i32);
    for (at, c) in raw.char_indices() {
        let apart = match c {
            '{' => { depth += 1; 0 }
            '}' => { depth -= 1; 0 }
            ';' if depth <= 0 => 1,
            ' ' if depth <= 0 && at >= from && raw[at..].starts_with(" and ") => 5,
            _ => 0,
        };
        if apart > 0 {
            out.push(&raw[from..at]);
            // the space after `and` may be the one before the next
            from = at + if apart == 5 { 4 } else { 1 };
        }
    }
    out.push(&raw[from..]);
    out.into_iter().map(str::trim).filter(|s| !s.is_empty()).map(ToString::to_string).collect()
}

/// The family name of one person: everything before the comma of `"Jaynes, E. T."`, or the last word of
/// `"E. T. Jaynes"` with any lowercase particle before it pulled in (`"Johannes van der Waals"` → `van der Waals`).
pub fn family_name(name: &str) -> String {
    parse_name(name).0
}

/// One person's `(family, given)`. `"Family, Given"` and `"Family, Jr., Given"` are read as written; `"Given Family"`
/// takes the last word, with lowercase particles, as the family name. A name in braces, an organization's, is all family name.
pub fn parse_name(raw: &str) -> (String, String) {
    let raw = raw.trim();
    if let Some(one) = raw.strip_prefix('{').and_then(|r| r.strip_suffix('}')) {
        return (one.trim().to_string(), String::new());
    }
    if let Some((family, rest)) = raw.split_once(',') {
        let given = match rest.split_once(',') {
            Some((_suffix, given)) => given,
            None => rest,
        };
        return (family.trim().to_string(), given.trim().to_string());
    }
    let words: Vec<&str> = raw.split_whitespace().collect();
    if words.len() < 2 {
        return (raw.to_string(), String::new());
    }
    let mut first = words.len() - 1;
    while first > 0 && words[first - 1].chars().next().is_some_and(|c| c.is_lowercase()) {
        first -= 1;
    }
    (words[first..].join(" "), words[..first].join(" "))
}

/// Given names as initials: `"Edwin Thompson"` → `"E. T."`, `"E.T."` → `"E. T."`.
pub fn initials(given: &str) -> String {
    let mut out = String::new();
    let mut new_word = true;
    for c in given.chars() {
        if c.is_alphabetic() {
            if new_word {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.extend(c.to_uppercase());
                out.push('.');
                new_word = false;
            }
        } else {
            new_word = true;
        }
    }
    if out.is_empty() { given.to_string() } else { out }
}

/// A printed name in BibTeX's form: `"Ashish Vaswani"` → `"Vaswani, Ashish"`, `"Martin Luther King Jr."` →
/// `"King, Jr., Martin Luther"`. A name already in `Family, Given` form is kept.
pub fn bibtex_name(name: &str) -> String {
    let name = name.trim().trim_matches(|c: char| "*†‡§".contains(c)).trim();
    if name.contains(',') {
        return name.to_string();
    }
    const SUFFIXES: [&str; 5] = ["jr", "jr.", "sr", "sr.", "iii"];
    const PARTICLES: [&str; 8] = ["van", "von", "de", "der", "den", "da", "di", "la"];
    let mut words: Vec<&str> = name.split_whitespace().collect();
    if words.len() < 2 {
        return name.to_string();
    }
    let suffix = words.last().filter(|w| SUFFIXES.contains(&w.to_lowercase().as_str())).copied();
    if suffix.is_some() {
        words.pop();
    }
    let mut start = words.len() - 1;
    while start > 1 && PARTICLES.contains(&words[start - 1].to_lowercase().as_str()) {
        start -= 1;
    }
    let family = words[start..].join(" ");
    let given = words[..start].join(" ");
    match suffix {
        Some(s) => format!("{family}, {s}, {given}"),
        None => format!("{family}, {given}"),
    }
}

/// Whether a file's "author" is a placeholder or a login name rather than a person: `Unknown`, `admin`, `jsmith`.
pub fn is_junk_author(s: &str) -> bool {
    let trimmed = s.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.is_empty()
        || matches!(lower.as_str(), "anonymous" | "unknown" | "user" | "admin" | "owner" | "author" | "calibre" | "adobe")
    {
        return true;
    }
    // a single lowercase token (`jsmith`) is usually the computer's user name, not an author
    !trimmed.contains(' ')
        && !trimmed.contains(',')
        && trimmed.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_are_split_on_and_and_semicolons() {
        assert_eq!(split_authors("Jaynes, E. T. and Bretthorst, G. L."), ["Jaynes, E. T.", "Bretthorst, G. L."]);
        assert_eq!(split_authors("A. One; B. Two"), ["A. One", "B. Two"]);
        assert!(split_authors("  ").is_empty());
        assert_eq!(split_authors("{Food and Drug Administration} and Doe, J."), ["{Food and Drug Administration}", "Doe, J."]);
        assert_eq!(parse_name("{Food and Drug Administration}"), ("Food and Drug Administration".into(), String::new()));
    }

    #[test]
    fn family_and_given_names_are_read_either_way_round() {
        assert_eq!(parse_name("Jaynes, Edwin T."), ("Jaynes".into(), "Edwin T.".into()));
        assert_eq!(parse_name("Edwin T. Jaynes"), ("Jaynes".into(), "Edwin T.".into()));
        assert_eq!(parse_name("Johannes van der Waals"), ("van der Waals".into(), "Johannes".into()));
        assert_eq!(parse_name("King, Jr., Martin Luther"), ("King".into(), "Martin Luther".into()));
        assert_eq!(parse_name("Plato"), ("Plato".into(), String::new()));
        assert_eq!(initials("Edwin Thompson"), "E. T.");
        assert_eq!(initials("E.T."), "E. T.");
    }

    #[test]
    fn printed_names_turn_into_bibtex_form() {
        assert_eq!(bibtex_name("Ashish Vaswani*"), "Vaswani, Ashish", "a footnote mark is not part of a name");
        assert_eq!(bibtex_name("Aidan N. Gomez†"), "Gomez, Aidan N.");
        assert_eq!(bibtex_name("Ludwig van Beethoven"), "van Beethoven, Ludwig");
        assert_eq!(bibtex_name("Martin Luther King Jr."), "King, Jr., Martin Luther");
        assert_eq!(bibtex_name("Vaswani, Ashish"), "Vaswani, Ashish");
    }

    #[test]
    fn placeholders_and_login_names_are_not_authors() {
        assert!(is_junk_author("Unknown"));
        assert!(is_junk_author("jsmith"));
        assert!(!is_junk_author("Smith, J."));
        assert!(!is_junk_author("Plato Aristocles"));
    }
}

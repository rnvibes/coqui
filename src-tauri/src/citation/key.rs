//! The cite key, which is a reference note's title: the first author's family name and the year (`fu2008`,
//! `wiest2020`), made unique in the vault with a letter (`fu2008a`), as BibTeX users write them.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension};
use uuid::Uuid;

use super::names::{family_name, split_authors};
use super::reference::Citation;

/// Letters and digits only, lowercased: what a cite key is made of.
pub(crate) fn clean_ascii_slug(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// The key for `cite`: the first author's family name, else the first real word of the title, else the file's name,
/// else `citation`; then the year, when there is one.
pub fn cite_key(cite: &Citation, fallback_path: &str) -> String {
    let mut base = split_authors(cite.field("author")).first().map(|a| clean_ascii_slug(&family_name(a))).unwrap_or_default();
    if base.is_empty() {
        base = cite
            .field("title")
            .split_whitespace()
            .map(clean_ascii_slug)
            .find(|w| w.len() >= 3 && !matches!(w.as_str(), "the" | "and" | "for" | "with"))
            .unwrap_or_default();
    }
    if base.is_empty() {
        base = clean_ascii_slug(Path::new(fallback_path).file_stem().and_then(|s| s.to_str()).unwrap_or(""));
    }
    if base.is_empty() {
        base = "citation".to_string();
    }
    format!("{base}{}", clean_ascii_slug(cite.field("year")))
}

/// `base`, or the first of `basea`..`basez`, `base-2`.. that no note has as its title.
pub fn unique_title(conn: &Connection, base: &str) -> Result<String, String> {
    let exists = |t: &str| -> Result<bool, String> {
        conn.query_row("SELECT 1 FROM notes WHERE title = ?1", [t], |_| Ok(()))
            .optional()
            .map(|r| r.is_some())
            .map_err(|e| e.to_string())
    };
    if !exists(base)? {
        return Ok(base.to_string());
    }
    for ch in 'a'..='z' {
        let cand = format!("{base}{ch}");
        if !exists(&cand)? {
            return Ok(cand);
        }
    }
    for n in 2..1000 {
        let cand = format!("{base}-{n}");
        if !exists(&cand)? {
            return Ok(cand);
        }
    }
    Ok(format!("{base}-{}", Uuid::new_v4().simple()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cite(pairs: &[(&str, &str)]) -> Citation {
        let mut c = Citation::default();
        for (k, v) in pairs {
            c.set(k, v);
        }
        c
    }

    #[test]
    fn the_key_is_the_family_name_and_the_year() {
        assert_eq!(cite_key(&cite(&[("author", "Yu Lin Fu"), ("year", "2008")]), "/tmp/book.pdf"), "fu2008");
        assert_eq!(cite_key(&cite(&[("author", "Wiest, Brianna"), ("year", "2020")]), "/tmp/x.pdf"), "wiest2020");
        assert_eq!(cite_key(&cite(&[("author", "Johannes van der Waals")]), "/x.pdf"), "vanderwaals");
        assert_eq!(cite_key(&cite(&[("title", "The Mountain Is You"), ("year", "2020")]), "/x.pdf"), "mountain2020");
        assert_eq!(cite_key(&cite(&[]), "/tmp/My Book.pdf"), "mybook");
        assert_eq!(cite_key(&cite(&[]), ""), "citation");
    }
}

#![allow(dead_code)]
//! Bibliographic identity and citation formatting.
//!
//! Ported from suri's `src/suri/rag/citation.{h,cc}`. A citation is stored in
//! `source_meta` as loose key/value pairs, not as a fixed struct: a book has a
//! publisher, an article has a journal, a case has a court. [`Citation`] is
//! the view the formatters need; [`citation_from_meta`] and
//! [`citation_to_meta`] are the storage seam.
//!
//! The reserved keys are `citekey`, `entrytype` and `citesource`. A derived
//! key is deliberately not stored: it is recomputed from the fields, so it
//! cannot disagree with them. `citesource` distinguishes a typed citation
//! from one a machine guessed; [`merge_citation_meta`] never overwrites a
//! manual entry.

use std::collections::BTreeMap;


/// One source's bibliographic identity, in BibTeX's vocabulary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Citation {
    /// The cite key, e.g. `jaynes2003probability`.
    pub key: String,
    /// BibTeX entry type without the `@`: `book`, `article`, ... Empty means
    /// `misc` when formatted.
    pub entry_type: String,
    /// The BibTeX fields, excluding the reserved meta keys.
    pub fields: BTreeMap<String, String>,
    /// What populated this entry: `manual`, `model`, `bookends` or
    /// `metadata`. Never rendered.
    pub source: String,
    /// True once someone set the key by hand. Until then it is derived from
    /// the fields whenever it is read.
    pub key_is_manual: bool,
}

impl Citation {
    /// A field value, or the empty string when absent. Use [`Self::has`] to
    /// distinguish an absent field from one explicitly set empty.
    pub fn field(&self, name: &str) -> &str {
        self.fields.get(name).map(String::as_str).unwrap_or("")
    }

    /// Whether `name` is present and non-empty.
    pub fn has(&self, name: &str) -> bool {
        self.fields.get(name).is_some_and(|value| !value.is_empty())
    }

    /// True when there is enough to cite: an author or a title.
    pub fn usable(&self) -> bool {
        self.has("author") || self.has("title")
    }

    /// Read a citation from ordered key/value storage pairs, the shape a
    /// `teke::Note` carries. Reserved keys are handled exactly as
    /// [`citation_from_meta`] handles them.
    pub fn from_fields(fields: &[(String, String)], fallback_key: &str) -> Self {
        let meta: BTreeMap<String, String> = fields
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        citation_from_meta(&meta, fallback_key)
    }

    /// The citation as ordered storage pairs, including the reserved
    /// `citekey`, `entrytype` and `citesource` keys where they apply.
    pub fn to_fields(&self) -> Vec<(String, String)> {
        citation_to_meta(self).into_iter().collect()
    }
}

/// How a citation sits in a note: the note's title is the cite key, and every BibTeX field is
/// a note field named `bibtex-<field>` (`bibtex-title`, `bibtex-year`, ...). `bibtex-type` is the
/// entry type.
pub const NOTE_FIELD_PREFIX: &str = "bibtex-";

/// Read the citation a note holds from its fields, given as text. Fields without the prefix are
/// ignored. The cite key is the `bibtex-key` field; `fallback_key` (the note's title) stands in for
/// a note that has none. `usable` says whether it can be cited.
pub fn citation_from_note_fields(fields: &[(String, String)], key: &str) -> Citation {
    let mut cite = Citation { key: key.to_string(), key_is_manual: true, ..Citation::default() };
    for (name, value) in fields {
        let Some(field) = name.strip_prefix(NOTE_FIELD_PREFIX) else { continue };
        if field == "type" {
            cite.entry_type = value.clone();
        } else if field == "key" {
            if !value.trim().is_empty() {
                cite.key = value.trim().to_string();
            }
        } else {
            cite.fields.insert(field.to_string(), value.clone());
        }
    }
    if cite.entry_type.is_empty() {
        cite.entry_type = "misc".to_string();
    }
    cite
}

/// The inverse: the note fields (name, text) that hold this citation, `bibtex-type` and
/// `bibtex-key` first.
pub fn note_fields_from_citation(cite: &Citation) -> Vec<(String, String)> {
    let mut out = vec![(format!("{NOTE_FIELD_PREFIX}type"), cite.entry_type.clone())];
    if !cite.key.is_empty() {
        out.push((format!("{NOTE_FIELD_PREFIX}key"), cite.key.clone()));
    }
    out.extend(cite.fields.iter().map(|(k, v)| (format!("{NOTE_FIELD_PREFIX}{k}"), v.clone())));
    out
}

/// Split BibTeX's `author` field on its `" and "` separator.
///
/// `"Jaynes, E. T. and Bretthorst, G. L."` becomes two entries, unchanged.
pub fn split_authors(authors: &str) -> Vec<String> {
    authors
        .split(" and ")
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect()
}

/// The family name of one BibTeX-formatted name.
///
/// `"Jaynes, E. T."` yields `"Jaynes"` (explicit: everything before the
/// comma). `"E. T. Jaynes"` yields `"Jaynes"` (implicit: the trailing word,
/// with any lowercase particle such as `van`, `von` or `de` pulled back in).
pub fn family_name(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        return String::new();
    }

    if let Some((family, _)) = name.split_once(',') {
        return family.trim().to_string();
    }

    let words: Vec<&str> = name.split_whitespace().collect();
    if words.is_empty() {
        return name.to_string();
    }

    let mut first = words.len() - 1;
    while first > 0
        && words[first - 1]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase())
    {
        first -= 1;
    }
    words[first..].join(" ")
}

/// A display slug for a document title: lowercase words joined by single
/// hyphens. Unlike a cite key, this exists to be read, not parsed.
pub fn slug_title(title: &str) -> String {
    let mut out = String::new();
    let mut pending_sep = false;
    for byte in title.bytes() {
        if byte.is_ascii_alphanumeric() {
            if pending_sep && !out.is_empty() {
                out.push('-');
            }
            pending_sep = false;
            out.push(byte.to_ascii_lowercase() as char);
        } else {
            pending_sep = true;
        }
    }
    out
}

/// The cited year, or `n.d.` when it has none.
pub(crate) fn year_or_undated(cite: &Citation) -> &str {
    if cite.has("year") {
        cite.field("year")
    } else {
        "n.d."
    }
}

/// Who an in-text citation names: family names joined by `join` up to
/// `pair_limit` authors (only the first two are named), then `et al.`; the
/// title, then the cite key, when there is no author.
pub(crate) fn short_authors(cite: &Citation, join: &str, pair_limit: usize) -> String {
    let authors = split_authors(cite.field("author"));
    match authors.len() {
        0 if cite.has("title") => cite.field("title").to_string(),
        0 => cite.key.clone(),
        1 => family_name(&authors[0]),
        n if n <= pair_limit => format!(
            "{} {join} {}",
            family_name(&authors[0]),
            family_name(&authors[1])
        ),
        _ => format!("{} et al.", family_name(&authors[0])),
    }
}

/// APA 7 in-text citation: `(Jaynes, 2003)`, `(Jaynes & Bretthorst, 2003)`,
/// `(Jaynes et al., 2003)` at three or more.
///
/// Falls back to the title, then the cite key, when there is no author.
pub fn format_inline_apa(cite: &Citation) -> String {
    let year = year_or_undated(cite);
    let who = short_authors(cite, "&", 2);
    if who.is_empty() {
        return String::new();
    }

    format!("({who}, {year})")
}

/// The complete BibTeX entry, for a `.bib` file or the citation editor.
pub fn format_bibtex(cite: &Citation) -> String {
    let entry_type = if cite.entry_type.is_empty() {
        "misc"
    } else {
        cite.entry_type.as_str()
    };
    let mut out = format!("@{}{{{},\n", entry_type, cite.key);
    let known = citation_field_order(entry_type);
    for name in &known {
        if !cite.has(name) {
            continue;
        }
        out.push_str(&format!("  {} = {{{}}},\n", name, cite.field(name)));
    }

    // Anything the ordered list did not cover, so an edited entry never
    // loses a field just because it is unusual.
    let mut extra: Vec<&String> = cite
        .fields
        .iter()
        .filter(|(name, value)| {
            !value.is_empty() && !known.iter().any(|known_name| known_name == *name)
        })
        .map(|(name, _)| name)
        .collect();
    extra.sort();
    for name in extra {
        out.push_str(&format!("  {} = {{{}}},\n", name, cite.field(name)));
    }
    out.push_str("}\n");
    out
}

/// Derive a stable cite key: first author's family name, lowercased, plus the
/// year, plus the first meaningful word of the title — `jaynes2003probability`.
/// Falls back to the title alone, then to `fallback`, so a key always exists.
pub fn derive_cite_key(fields: &BTreeMap<String, String>, fallback: &str) -> String {
    let authors = split_authors(fields.get("author").map(String::as_str).unwrap_or(""));
    let year = fields.get("year").map(String::as_str).unwrap_or("");
    let title = fields.get("title").map(String::as_str).unwrap_or("");

    let first_word = title
        .split(' ')
        .map(slug)
        .find(|word| !word.is_empty() && !is_noise_word(word))
        .unwrap_or_default();

    let mut key = String::new();
    if let Some(author) = authors.first() {
        key.push_str(&slug(&family_name(author)));
    }
    key.push_str(&slug(year));
    key.push_str(&first_word);

    if key.is_empty() {
        key = slug(title);
    }
    if key.is_empty() {
        key = slug(fallback);
    }
    key
}

/// Read a [`Citation`] out of the loose pairs `source_meta` stores.
///
/// Reserved keys are `citekey`, `entrytype` and `citesource`; everything else
/// becomes a field.
pub fn citation_from_meta(meta: &BTreeMap<String, String>, fallback_key: &str) -> Citation {
    let mut cite = Citation::default();
    for (key, value) in meta {
        match key.as_str() {
            "citekey" => {
                cite.key = value.clone();
                cite.key_is_manual = !value.is_empty();
            }
            "entrytype" => cite.entry_type = value.clone(),
            "citesource" => cite.source = value.clone(),
            _ => {
                cite.fields.insert(key.clone(), value.clone());
            }
        }
    }
    if cite.key.is_empty() {
        cite.key = derive_cite_key(&cite.fields, fallback_key);
    }
    if cite.entry_type.is_empty() {
        cite.entry_type = "misc".to_string();
    }
    cite
}

/// The inverse of [`citation_from_meta`], for writing an edited citation back.
///
/// A derived key is not stored; `citesource` is preserved, because which
/// mechanism populated an entry is not a property of its fields.
pub fn citation_to_meta(cite: &Citation) -> BTreeMap<String, String> {
    let mut meta = cite.fields.clone();
    if cite.key_is_manual && !cite.key.is_empty() {
        meta.insert("citekey".to_string(), cite.key.clone());
    }
    if !cite.entry_type.is_empty() {
        meta.insert("entrytype".to_string(), cite.entry_type.clone());
    }
    if !cite.source.is_empty() {
        meta.insert("citesource".to_string(), cite.source.clone());
    }
    meta
}

/// Merge freshly extracted `source_meta` over what a source already holds,
/// provenance-aware.
///
/// A manual citation is never overwritten: `incoming` fills only the keys it
/// does not have. A machine-derived entry refreshes: `incoming` replaces the
/// values it names, while a key it does not mention survives.
pub fn merge_citation_meta(
    stored: &BTreeMap<String, String>,
    mut incoming: BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    if stored.is_empty() {
        return incoming;
    }

    let manual = stored
        .get("citesource")
        .is_some_and(|source| source == "manual");
    let mut out = stored.clone();
    for (key, value) in std::mem::take(&mut incoming) {
        if manual && out.contains_key(&key) {
            continue;
        }
        out.insert(key, value);
    }
    if manual {
        out.insert("citesource".to_string(), "manual".to_string());
    }
    out
}

/// The BibTeX fields worth showing in an editor, in a sensible order.
/// Entry-type aware: a book is asked for a publisher, an article for a
/// journal.
pub fn citation_field_order(entry_type: &str) -> Vec<String> {
    let mut out = vec!["author", "title", "year"];
    match entry_type {
        "article" => out.extend(["journal", "volume", "number", "pages", "doi"]),
        "incollection" | "inproceedings" => {
            out.extend(["booktitle", "editor", "publisher", "pages", "doi"])
        }
        "book" => out.extend(["publisher", "address", "edition", "isbn", "doi"]),
        _ => out.extend(["publisher", "howpublished", "url", "doi"]),
    }
    out.push("note");
    out.into_iter().map(str::to_string).collect()
}

/// Merge two citations, with the stored entry as the authority.
///
/// `incoming` fills only the fields `stored` lacks. The union, not the
/// replacement: a reader's typed publisher lives in `stored`, a scanned ISBN
/// only in `incoming`, and dropping either would make the result worse than
/// both inputs. `misc` never outranks a real entry type.
pub fn merge_citation(stored: &Citation, incoming: &Citation) -> Citation {
    if stored.fields.is_empty() {
        return incoming.clone();
    }

    let mut out = stored.clone();
    for (key, value) in &incoming.fields {
        out.fields
            .entry(key.clone())
            .or_insert_with(|| value.clone());
    }
    if (out.entry_type.is_empty() || out.entry_type == "misc") && !incoming.entry_type.is_empty() {
        out.entry_type = incoming.entry_type.clone();
    }
    if out.source.is_empty() {
        out.source = incoming.source.clone();
    }
    if out.key.is_empty() {
        out.key = incoming.key.clone();
    }
    out
}

fn slug(value: &str) -> String {
    value
        .bytes()
        .filter(|byte| byte.is_ascii_alphanumeric())
        .map(|byte| byte.to_ascii_lowercase() as char)
        .collect()
}

fn is_noise_word(word: &str) -> bool {
    matches!(
        word,
        "a" | "an" | "the" | "on" | "of" | "in" | "and" | "for" | "to"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn a_citation_round_trips_through_note_fields() {
        let pairs = vec![
            ("bibtex-type".to_string(), "article".to_string()),
            ("bibtex-title".to_string(), "Wiki".to_string()),
            ("bibtex-year".to_string(), "2016".to_string()),
            ("rating".to_string(), "5".to_string()),
        ];
        let cite = citation_from_note_fields(&pairs, "karnaky_2016");
        assert_eq!((cite.key.as_str(), cite.entry_type.as_str()), ("karnaky_2016", "article"));
        assert_eq!(cite.field("title"), "Wiki");
        assert!(!cite.has("rating"));
        let back = note_fields_from_citation(&cite);
        assert_eq!(back[0], ("bibtex-type".to_string(), "article".to_string()));
        assert!(back.contains(&("bibtex-year".to_string(), "2016".to_string())));
        assert_eq!(citation_from_note_fields(&[], "k").entry_type, "misc");
    }

    #[test]
    fn authors_split_on_the_bibtex_separator() {
        assert_eq!(
            split_authors("Jaynes, E. T. and Bretthorst, G. L."),
            ["Jaynes, E. T.", "Bretthorst, G. L."]
        );
        assert_eq!(split_authors("  "), Vec::<String>::new());
    }

    #[test]
    fn family_names_keep_lowercase_particles() {
        assert_eq!(family_name("Jaynes, Edwin T."), "Jaynes");
        assert_eq!(family_name("Johannes van der Waals"), "van der Waals");
        assert_eq!(family_name("E. T. Jaynes"), "Jaynes");
    }

    #[test]
    fn title_slugs_are_readable() {
        assert_eq!(
            slug_title("Probability Theory: The Logic of Science"),
            "probability-theory-the-logic-of-science"
        );
        assert_eq!(slug_title("  "), "");
    }

    #[test]
    fn cite_keys_skip_articles_and_use_the_family_name() {
        let fields = meta(&[
            ("author", "Jaynes, Edwin T."),
            ("title", "The Theory of Probability"),
            ("year", "2003"),
        ]);
        assert_eq!(derive_cite_key(&fields, "fallback"), "jaynes2003theory");
        assert_eq!(derive_cite_key(&BTreeMap::new(), "a file.pdf"), "afilepdf");
    }

    #[test]
    fn meta_round_trips_without_leaking_reserved_keys_into_fields() {
        let mut cite = Citation {
            key: "reed2003calibration".to_string(),
            key_is_manual: true,
            entry_type: "book".to_string(),
            source: "manual".to_string(),
            ..Citation::default()
        };
        cite.fields
            .insert("title".to_string(), "The Calibration Handbook".to_string());

        let stored = citation_to_meta(&cite);
        assert_eq!(stored.get("citesource").map(String::as_str), Some("manual"));
        assert_eq!(
            stored.get("citekey").map(String::as_str),
            Some("reed2003calibration")
        );

        let back = citation_from_meta(&stored, "fallback");
        assert!(back.key_is_manual);
        assert_eq!(back.source, "manual");
        assert_eq!(back.entry_type, "book");
        assert_eq!(back.field("title"), "The Calibration Handbook");
        assert!(!back.fields.contains_key("citesource"));
        assert!(!format_bibtex(&back).contains("citesource"));
    }

    #[test]
    fn fields_round_trip_through_a_note_style_pair_list() {
        let mut cite = Citation {
            key: "reed2003calibration".to_string(),
            key_is_manual: true,
            entry_type: "book".to_string(),
            source: "manual".to_string(),
            ..Citation::default()
        };
        cite.fields
            .insert("title".to_string(), "The Calibration Handbook".to_string());

        let fields = cite.to_fields();
        let back = Citation::from_fields(&fields, "fallback");
        assert_eq!(back.key, "reed2003calibration");
        assert!(back.key_is_manual);
        assert_eq!(back.entry_type, "book");
        assert_eq!(back.source, "manual");
        assert_eq!(back.field("title"), "The Calibration Handbook");
        assert!(!back.fields.contains_key("citekey"));
        assert!(!back.fields.contains_key("citesource"));
    }

    #[test]
    fn a_derived_key_is_not_written_into_fields() {
        let mut cite = Citation {
            entry_type: "book".to_string(),
            ..Citation::default()
        };
        cite.fields
            .insert("author".to_string(), "Jaynes, Edwin T.".to_string());
        cite.fields
            .insert("title".to_string(), "The Theory of Probability".to_string());
        cite.fields.insert("year".to_string(), "2003".to_string());

        let fields = cite.to_fields();
        assert!(!fields.iter().any(|(key, _)| key == "citekey"));
        let back = Citation::from_fields(&fields, "fallback");
        assert_eq!(back.key, "jaynes2003theory");
        assert!(!back.key_is_manual);
    }

    #[test]
    fn manual_meta_wins_and_machine_meta_refreshes() {
        let stored = meta(&[
            ("title", "The Calibration Handbook"),
            ("year", "1999"),
            ("citesource", "manual"),
            ("note", "signed copy"),
        ]);
        let incoming = meta(&[
            ("year", "2003"),
            ("publisher", "The Institute Press"),
            ("citesource", "bookends"),
        ]);

        let merged = merge_citation_meta(&stored, incoming);
        assert_eq!(merged.get("year").map(String::as_str), Some("1999"));
        assert_eq!(
            merged.get("title").map(String::as_str),
            Some("The Calibration Handbook")
        );
        assert_eq!(merged.get("note").map(String::as_str), Some("signed copy"));
        assert_eq!(
            merged.get("publisher").map(String::as_str),
            Some("The Institute Press")
        );
        assert_eq!(merged.get("citesource").map(String::as_str), Some("manual"));

        let mut machine = stored.clone();
        machine.insert("citesource".to_string(), "bookends".to_string());
        let refreshed = merge_citation_meta(&machine, meta(&[("year", "2003")]));
        assert_eq!(refreshed.get("year").map(String::as_str), Some("2003"));
    }

    #[test]
    fn a_stored_citation_is_the_union_authority() {
        let mut stored = Citation::default();
        stored
            .fields
            .insert("title".to_string(), "The Calibration Handbook".to_string());
        stored.entry_type = "book".to_string();

        let mut incoming = Citation::default();
        incoming
            .fields
            .insert("title".to_string(), "A Different Title".to_string());
        incoming
            .fields
            .insert("year".to_string(), "2003".to_string());
        incoming.entry_type = "misc".to_string();

        let merged = merge_citation(&stored, &incoming);
        assert_eq!(merged.field("title"), "The Calibration Handbook");
        assert_eq!(merged.field("year"), "2003");
        assert_eq!(merged.entry_type, "book");

        let fresh = merge_citation(&Citation::default(), &incoming);
        assert_eq!(fresh.field("title"), "A Different Title");
    }
}

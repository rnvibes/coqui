//! Memoized citation note lookup and extraction (deterministic metadata + local LLM fallback).

mod bookends;
mod identity;
pub mod pdf_scan;
mod style;
#[cfg(test)]
mod api_tests;

use std::path::Path;

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;

use crate::import::CAPTURED_PATH;
use crate::note::{find_note_id, load_note, write_note, FieldIn, NoteIn};
use crate::vault::AppState;

const SYSTEM_PROMPT: &str = "You extract bibliographic citation metadata from the opening and closing pages of a document. Ignore software-generated filenames or PDF creator metadata if the document text shows a real title, author, publication year, publisher, journal/venue, or DOI. Reply with ONLY one JSON object with keys: type (book, article, inproceedings, or misc), title (string or null), authors (array of author name strings formatted as \"Family, Given\", e.g. [\"Bhagat, E.\", \"Floury, J.\"]), year (4-digit publication year string or null), publisher (string or null), venue (journal or conference string or null), doi (DOI string such as \"10.1000/xyz\" or null). Do not wrap in markdown or add commentary.";

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct CitationFields {
    #[serde(rename = "bibtex-type", default)]
    pub entry_type: String,
    #[serde(rename = "bibtex-title", default)]
    pub title: String,
    #[serde(rename = "bibtex-authors", default)]
    pub authors: String,
    #[serde(rename = "bibtex-year", default)]
    pub year: String,
    #[serde(rename = "bibtex-publisher", default)]
    pub publisher: String,
    #[serde(rename = "bibtex-venue", default)]
    pub venue: String,
    #[serde(rename = "bibtex-doi", default)]
    pub doi: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CitationResult {
    pub title: String,
    pub created: bool,
    pub fields: CitationFields,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CitationMeta {
    pub entry_type: String,
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub year: Option<String>,
    pub publisher: Option<String>,
    pub venue: Option<String>,
    pub doi: Option<String>,
}

/// Find an existing citation note for `path` via `coqui:captured-path` and `bibtex-*` fields (or `bibtex` tag).
pub fn find_citation_for_path(conn: &Connection, path: &str) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT n.title
         FROM notes n
         JOIN note_field f ON f.note_id = n.id AND f.name = ?1 AND f.value_text = ?2
         WHERE EXISTS (SELECT 1 FROM note_field b WHERE b.note_id = n.id AND b.name LIKE 'bibtex-%')
            OR EXISTS (SELECT 1 FROM note_tag t WHERE t.note_id = n.id AND t.tag = 'bibtex')
         ORDER BY n.created ASC
         LIMIT 1",
        rusqlite::params![CAPTURED_PATH, path],
        |r| r.get(0),
    )
    .optional()
    .map_err(|e| e.to_string())
}

fn clean_ascii_slug(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn author_surname(author: &str) -> String {
    let trimmed = author.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some((last, _)) = trimmed.split_once(',') {
        return clean_ascii_slug(last);
    }
    let last_word = trimmed.split_whitespace().last().unwrap_or(trimmed);
    clean_ascii_slug(last_word)
}

/// Generate a BibTeX-style slug title such as `yulinfu2008` or `wiest2020`.
pub fn bibtex_slug(meta: &CitationMeta, fallback_path: &str) -> String {
    let mut base = meta
        .authors
        .first()
        .map(|a| author_surname(a))
        .unwrap_or_default();
    if base.is_empty() {
        if let Some(title) = &meta.title {
            base = title
                .split_whitespace()
                .map(clean_ascii_slug)
                .find(|w| w.len() >= 3 && !matches!(w.as_str(), "the" | "and" | "for" | "with"))
                .unwrap_or_default();
        }
    }
    if base.is_empty() {
        let stem = Path::new(fallback_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("citation");
        base = clean_ascii_slug(stem);
    }
    if base.is_empty() {
        base = "citation".to_string();
    }
    if let Some(year) = &meta.year {
        format!("{base}{year}")
    } else {
        base
    }
}

/// Ensure `title` does not collide with an existing note in `notes`.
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

fn find_year(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    for i in 0..bytes.len().saturating_sub(3) {
        let slice = &bytes[i..i + 4];
        if slice.iter().all(|b| b.is_ascii_digit()) {
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_digit();
            let next_ok = i + 4 == bytes.len() || !bytes[i + 4].is_ascii_digit();
            if prev_ok && next_ok {
                if let Ok(y) = std::str::from_utf8(slice).unwrap_or("").parse::<u32>() {
                    if (1400..=2099).contains(&y) {
                        return Some(y.to_string());
                    }
                }
            }
        }
    }
    None
}

fn is_junk_title(s: &str) -> bool {
    let lower = s.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower == "untitled"
        || lower.starts_with("microsoft word")
        || lower.starts_with("powerpoint")
        || lower.starts_with("document") && lower["document".len()..].chars().all(|c| c.is_ascii_digit() || c.is_whitespace())
        || lower.starts_with("slide ")
        || lower.ends_with(".pdf")
        || lower.ends_with(".epub")
        || lower.ends_with(".docx")
        || lower.ends_with(".doc")
        || lower.ends_with(".tex")
}

fn is_junk_author(s: &str) -> bool {
    let trimmed = s.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.is_empty()
        || matches!(
            lower.as_str(),
            "anonymous" | "unknown" | "user" | "admin" | "owner" | "author" | "calibre" | "adobe"
        )
    {
        return true;
    }
    // Single-token lowercase handle (e.g. "jsmith") is usually an OS username, not an author name.
    !trimmed.contains(' ')
        && !trimmed.contains(',')
        && trimmed.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn find_doi(raw: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let mut search_from = 0;
    while let Some(rel) = lower[search_from..].find("10.") {
        let start = search_from + rel;
        let rest = &raw[start..];
        let after_prefix = &rest[3..];
        if let Some(slash_idx) = after_prefix.find('/') {
            let registrant = &after_prefix[..slash_idx];
            if (4..=9).contains(&registrant.len()) && registrant.chars().all(|c| c.is_ascii_digit()) {
                let mut end = 3 + slash_idx + 1;
                for ch in raw[start + end..].chars() {
                    if ch.is_whitespace() || matches!(ch, ']' | ')' | '>' | '"' | '\'' | ';' | '<') {
                        break;
                    }
                    end += ch.len_utf8();
                }
                let candidate = raw[start..start + end].trim_end_matches(|c| matches!(c, '.' | ','));
                if candidate.len() > 3 + slash_idx + 1 {
                    return Some(candidate.to_string());
                }
            }
        }
        search_from = start + 3;
    }
    None
}

/// Split a `bibtex-authors` string into individual author entries.
pub fn split_authors(raw: &str) -> Vec<String> {
    raw.split(';')
        .flat_map(|part| part.split(" and "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

/// Parse an author string into `(family, given_tokens)` handling both `"Family, Given"` and `"Given Middle Family"`.
pub fn parse_author_parts(author: &str) -> (String, Vec<String>) {
    let trimmed = author.trim();
    if trimmed.is_empty() {
        return ("Anonymous".to_string(), Vec::new());
    }
    if let Some((family, given)) = trimmed.split_once(',') {
        let fam = family.trim();
        let givens = given
            .split(|c: char| c.is_whitespace() || c == '.')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        return (
            if fam.is_empty() {
                "Anonymous".to_string()
            } else {
                fam.to_string()
            },
            givens,
        );
    }
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    if parts.len() == 1 {
        return (parts[0].to_string(), Vec::new());
    }
    let family = parts.last().copied().unwrap_or(trimmed).to_string();
    let givens = parts[..parts.len() - 1]
        .iter()
        .flat_map(|p| p.split('.'))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();
    (family, givens)
}

fn format_apa7_single_author(author: &str) -> String {
    let (family, givens) = parse_author_parts(author);
    if givens.is_empty() || family.eq_ignore_ascii_case("anonymous") {
        return family;
    }
    let initials: Vec<String> = givens
        .iter()
        .filter_map(|g| g.chars().next())
        .map(|c| format!("{}.", c.to_uppercase()))
        .collect();
    if initials.is_empty() {
        family
    } else {
        format!("{family}, {}", initials.join(" "))
    }
}

/// Format `bibtex-authors` for an APA 7 reference list entry.
pub fn format_apa7_authors(raw: &str) -> String {
    let authors = split_authors(raw);
    if authors.is_empty() {
        return "Anonymous".to_string();
    }
    let formatted: Vec<String> = authors.iter().map(|a| format_apa7_single_author(a)).collect();
    match formatted.len() {
        1 => formatted[0].clone(),
        2 => format!("{}, & {}", formatted[0], formatted[1]),
        3..=20 => {
            let head = formatted[..formatted.len() - 1].join(", ");
            format!("{head}, & {}", formatted[formatted.len() - 1])
        }
        _ => {
            let first19 = formatted[..19].join(", ");
            format!("{first19}, ... {}", formatted[formatted.len() - 1])
        }
    }
}

/// Format `bibtex-authors` for an APA 7 in-text parenthetical citation (surnames only).
pub fn format_apa7_inline_authors(raw: &str) -> String {
    let authors = split_authors(raw);
    if authors.is_empty() {
        return "Anonymous".to_string();
    }
    let surnames: Vec<String> = authors.iter().map(|a| parse_author_parts(a).0).collect();
    match surnames.len() {
        1 => surnames[0].clone(),
        2 => format!("{} & {}", surnames[0], surnames[1]),
        _ => format!("{} et al.", surnames[0]),
    }
}

/// Normalize a DOI or DOI URL into an `https://doi.org/...` URL when possible.
pub fn normalize_doi_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return Some(trimmed.to_string());
    }
    let stripped = trimmed
        .strip_prefix("doi:")
        .or_else(|| trimmed.strip_prefix("DOI:"))
        .map(str::trim)
        .unwrap_or(trimmed);
    if stripped.starts_with("10.") {
        Some(format!("https://doi.org/{stripped}"))
    } else {
        Some(trimmed.to_string())
    }
}

/// Parse a JSON citation reply from the local LLM (tolerating surrounding prose or code fences).
pub fn parse_llm_citation_json(reply: &str) -> Option<CitationMeta> {
    let start = reply.find('{')?;
    let end = reply.rfind('}')?;
    let val: serde_json::Value = serde_json::from_str(reply.get(start..=end)?).ok()?;
    let text_of = |key: &str| -> Option<String> {
        let s = match val.get(key)? {
            serde_json::Value::String(s) => s.trim().to_string(),
            serde_json::Value::Number(n) => n.to_string(),
            _ => return None,
        };
        (!s.is_empty() && !s.eq_ignore_ascii_case("null")).then_some(s)
    };
    let authors = match val.get("authors") {
        Some(serde_json::Value::Array(arr)) => arr
            .iter()
            .filter_map(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("null") && !is_junk_author(s))
            .map(ToString::to_string)
            .collect(),
        Some(serde_json::Value::String(s)) => split_authors(s)
            .into_iter()
            .filter(|a| !is_junk_author(a))
            .collect(),
        _ => Vec::new(),
    };
    let entry_type = text_of("type")
        .map(|t| t.to_ascii_lowercase())
        .filter(|t| matches!(t.as_str(), "book" | "article" | "inproceedings" | "misc"))
        .unwrap_or_default();
    let year = text_of("year").and_then(|y| find_year(&y));
    let doi = text_of("doi").and_then(|d| find_doi(&d).or(Some(d)));
    Some(CitationMeta {
        entry_type,
        title: text_of("title").filter(|t| !is_junk_title(t)),
        authors,
        year,
        publisher: text_of("publisher"),
        venue: text_of("venue"),
        doi,
    })
}

fn extract_text_bookends(path: &str) -> String {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return String::new();
    };
    let total_chars = raw.chars().count();
    if total_chars <= 6000 {
        return raw;
    }
    let head: String = raw.chars().take(4000).collect();
    let tail: String = raw.chars().skip(total_chars.saturating_sub(2000)).collect();
    format!("{head}\n\n...\n\n{tail}")
}

/// Extract citation metadata deterministically from file headers/bookends, then enrich missing fields via the resident LLM.
pub fn extract_citation_meta(path: &str) -> CitationMeta {
    let mut meta = CitationMeta {
        entry_type: if crate::pdf::is_pdf(path) || crate::epub::is_epub(path) {
            "book".to_string()
        } else {
            "misc".to_string()
        },
        ..Default::default()
    };
    let mut bookends_text = String::new();

    if crate::pdf::is_pdf(path) {
        if let Ok(b) = crate::pdf::extract_bookends(path, 3, 2) {
            if let Some(t) = b.title.filter(|t| !is_junk_title(t)) {
                meta.title = Some(t);
            }
            if let Some(a) = b.author {
                meta.authors = split_authors(&a).into_iter().filter(|x| !is_junk_author(x)).collect();
            }
            if let Some(d) = b.creation_date {
                meta.year = find_year(&d);
            }
            bookends_text = b.text;
        }
        // The rules pass over the first and last pages: DOI, arXiv, ISBN, imprint, copyright year. What the file's own
        // info dictionary already gave stays; the scan fills what is still empty.
        if let Ok(draft) = pdf_scan::scan_pdf(path) {
            let found = &draft.citation;
            if !found.entry_type.is_empty() {
                meta.entry_type = found.entry_type.clone();
            }
            let text = |name: &str| Some(found.field(name).trim().to_string()).filter(|v| !v.is_empty());
            if meta.title.is_none() {
                meta.title = text("title").filter(|t| !is_junk_title(t));
            }
            if meta.authors.is_empty() {
                if let Some(a) = text("author") {
                    meta.authors = split_authors(&a).into_iter().filter(|x| !is_junk_author(x)).collect();
                }
            }
            if meta.year.is_none() {
                meta.year = text("year").and_then(|y| find_year(&y));
            }
            if meta.publisher.is_none() {
                meta.publisher = text("publisher");
            }
            if meta.venue.is_none() {
                meta.venue = text("journal").or_else(|| text("booktitle"));
            }
            if meta.doi.is_none() {
                meta.doi = text("doi").and_then(|d| find_doi(&d));
            }
        }
    } else if crate::epub::is_epub(path) {
        if let Ok(b) = crate::epub::extract_bookends(path, 3, 2) {
            if let Some(t) = b.title.filter(|t| !is_junk_title(t)) {
                meta.title = Some(t);
            }
            if let Some(a) = b.author {
                meta.authors = split_authors(&a).into_iter().filter(|x| !is_junk_author(x)).collect();
            }
            if let Some(d) = b.date {
                meta.year = find_year(&d);
            }
            meta.publisher = b.publisher;
            bookends_text = b.text;
        }
    } else {
        bookends_text = extract_text_bookends(path);
    }

    if !bookends_text.is_empty() {
        meta.doi = find_doi(&bookends_text);
    }

    let needs_llm = meta.title.is_none()
        || meta.authors.is_empty()
        || meta.year.is_none()
        || (meta.publisher.is_none() && meta.venue.is_none());
    if needs_llm && !bookends_text.trim().is_empty() {
        let filename = Path::new(path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(path);
        let prompt = format!(
            "Filename: {filename}\nKnown metadata: title={:?}, authors={:?}, year={:?}, doi={:?}\n\nDocument opening and closing pages:\n{bookends_text}",
            meta.title, meta.authors, meta.year, meta.doi
        );
        if let Ok(reply) = crate::llm::complete_once(SYSTEM_PROMPT, &prompt, 512) {
            if let Some(llm_meta) = parse_llm_citation_json(&reply) {
                if !llm_meta.entry_type.is_empty() {
                    meta.entry_type = llm_meta.entry_type;
                }
                if meta.title.is_none() {
                    meta.title = llm_meta.title;
                }
                if meta.authors.is_empty() {
                    meta.authors = llm_meta.authors;
                }
                if meta.year.is_none() {
                    meta.year = llm_meta.year;
                }
                if meta.publisher.is_none() {
                    meta.publisher = llm_meta.publisher;
                }
                if meta.venue.is_none() {
                    meta.venue = llm_meta.venue;
                }
                if meta.doi.is_none() {
                    meta.doi = llm_meta.doi;
                }
            }
        }
    }

    if meta.title.is_none() {
        meta.title = Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && !is_junk_title(s));
    }
    if meta.year.is_none() && !bookends_text.is_empty() {
        meta.year = find_year(&bookends_text);
    }
    meta
}

fn normalize_fields(meta: &CitationMeta) -> CitationFields {
    CitationFields {
        entry_type: if meta.entry_type.trim().is_empty() {
            "misc".to_string()
        } else {
            meta.entry_type.trim().to_string()
        },
        title: meta
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Untitled")
            .to_string(),
        authors: if meta.authors.is_empty() {
            "Anonymous".to_string()
        } else {
            meta.authors.join(" and ")
        },
        year: meta
            .year
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("n.d.")
            .to_string(),
        publisher: meta.publisher.clone().unwrap_or_default().trim().to_string(),
        venue: meta.venue.clone().unwrap_or_default().trim().to_string(),
        doi: meta.doi.clone().unwrap_or_default().trim().to_string(),
    }
}

fn fields_to_field_ins(path: Option<&str>, f: &CitationFields) -> Vec<FieldIn> {
    let mut out = Vec::new();
    if let Some(p) = path {
        out.push(FieldIn {
            name: CAPTURED_PATH.to_string(),
            text: p.to_string(),
        });
    }
    let pairs = [
        ("bibtex-type", if f.entry_type.trim().is_empty() { "misc" } else { f.entry_type.trim() }),
        ("bibtex-title", if f.title.trim().is_empty() { "Untitled" } else { f.title.trim() }),
        ("bibtex-authors", if f.authors.trim().is_empty() { "Anonymous" } else { f.authors.trim() }),
        ("bibtex-year", if f.year.trim().is_empty() { "n.d." } else { f.year.trim() }),
    ];
    for (name, val) in pairs {
        out.push(FieldIn {
            name: name.to_string(),
            text: val.to_string(),
        });
    }
    for (name, val) in [
        ("bibtex-publisher", f.publisher.trim()),
        ("bibtex-venue", f.venue.trim()),
        ("bibtex-doi", f.doi.trim()),
    ] {
        if !val.is_empty() {
            out.push(FieldIn {
                name: name.to_string(),
                text: val.to_string(),
            });
        }
    }
    out
}

/// Render the BibTeX note body as a Rana table of `<view field="bibtex-..."/>` entries.
pub fn bibtex_table_content(f: &CitationFields) -> String {
    let mut rows = vec![
        "| Field | Value |".to_string(),
        "|---|---|".to_string(),
        "| title | <view field=\"bibtex-title\"/> |".to_string(),
        "| authors | <view field=\"bibtex-authors\"/> |".to_string(),
        "| year | <view field=\"bibtex-year\"/> |".to_string(),
        "| type | <view field=\"bibtex-type\"/> |".to_string(),
    ];
    if !f.publisher.trim().is_empty() {
        rows.push("| publisher | <view field=\"bibtex-publisher\"/> |".to_string());
    }
    if !f.venue.trim().is_empty() {
        rows.push("| venue | <view field=\"bibtex-venue\"/> |".to_string());
    }
    if !f.doi.trim().is_empty() {
        rows.push("| doi | <view field=\"bibtex-doi\"/> |".to_string());
    }
    rows.join("\n")
}

fn load_citation_fields(conn: &Connection, title: &str) -> CitationFields {
    let mut out = CitationFields::default();
    let Ok(id) = find_note_id(conn, title) else {
        return out;
    };
    let Ok(Some(note)) = load_note(conn, &id) else {
        return out;
    };
    for f in note.fields {
        match f.name.as_str() {
            "bibtex-type" => out.entry_type = f.text,
            "bibtex-title" => out.title = f.text,
            "bibtex-authors" => out.authors = f.text,
            "bibtex-year" => out.year = f.text,
            "bibtex-publisher" => out.publisher = f.text,
            "bibtex-venue" => out.venue = f.text,
            "bibtex-doi" => out.doi = f.text,
            _ => {}
        }
    }
    out
}

/// The template a reference note is made from.
pub const REFERENCE_TEMPLATE: &str = "@:/template/reference";

/// Create and persist a BibTeX citation note with `bibtex-*` fields, `bibtex` tag, and field table.
pub fn create_citation_note(conn: &Connection, path: &str, meta: &CitationMeta) -> Result<String, String> {
    let slug = bibtex_slug(meta, path);
    let title = unique_title(conn, &slug)?;
    let norm = normalize_fields(meta);
    let fields = fields_to_field_ins(Some(path), &norm);

    let built_in = NoteIn {
        id: Uuid::new_v4().to_string(),
        title: title.clone(),
        content: bibtex_table_content(&norm),
        content_type: crate::content_type::NOTE.to_string(),
        tags: vec!["bibtex".to_string()],
        fields,
    };
    // `@:/template/reference` says how a reference starts; if it is gone or damaged the built-in layout is used
    let mut vars: crate::template::Vars = built_in.fields.iter().filter_map(|f| f.name.strip_prefix("bibtex-").map(|n| (n.to_string(), f.text.clone()))).collect();
    for key in ["type", "title", "authors", "year", "publisher", "venue", "doi"] {
        vars.entry(key.to_string()).or_default();
    }
    vars.insert("path".into(), path.to_string());
    vars.insert("table".into(), built_in.content.clone());
    let note = crate::template::prefab_in(conn, REFERENCE_TEMPLATE, &title, &vars)
        .map(|mut n| {
            n.fields.retain(|f| !f.text.trim().is_empty());
            n
        })
        .filter(|n| n.tags.iter().any(|t| t == "bibtex") && ["bibtex-type", "bibtex-title", "bibtex-authors", "bibtex-year"].iter().all(|k| n.fields.iter().any(|f| f.name == *k)))
        .unwrap_or(built_in);
    write_note(conn, &note)?;
    Ok(title)
}

/// Update `bibtex-*` fields on an existing BibTeX citation note from the annotation modal.
pub fn apply_citation_fields(conn: &Connection, title: &str, mut updated: CitationFields) -> Result<CitationFields, String> {
    let id = find_note_id(conn, title)?;
    let existing = load_note(conn, &id)?.ok_or_else(|| format!("note `{title}` not found"))?;

    if updated.entry_type.trim().is_empty() {
        updated.entry_type = "misc".to_string();
    }
    if updated.title.trim().is_empty() {
        updated.title = "Untitled".to_string();
    }
    if updated.authors.trim().is_empty() {
        updated.authors = "Anonymous".to_string();
    }
    if updated.year.trim().is_empty() {
        updated.year = "n.d.".to_string();
    }

    let mut fields: Vec<FieldIn> = existing
        .fields
        .into_iter()
        .filter(|f| !f.name.starts_with("bibtex-"))
        .map(|f| FieldIn { name: f.name, text: f.text })
        .collect();
    fields.extend(fields_to_field_ins(None, &updated));

    let mut tags = existing.tags;
    if !tags.iter().any(|t| t == "bibtex") {
        tags.push("bibtex".to_string());
    }

    let content = if existing.content.trim().is_empty() || existing.content.contains("<view field=\"bibtex-") {
        bibtex_table_content(&updated)
    } else {
        existing.content
    };

    write_note(
        conn,
        &NoteIn {
            id,
            title: existing.title,
            content,
            content_type: existing.content_type,
            tags,
            fields,
        },
    )?;
    Ok(updated)
}

/// Memoized citation lookup/creation for `path`.
#[tauri::command]
pub async fn ensure_citation(path: String, state: State<'_, AppState>) -> Result<CitationResult, String> {
    {
        let guard = state.session.lock().map_err(|_| "vault lock poisoned".to_string())?;
        let session = guard.as_ref().ok_or_else(crate::note::no_vault)?;
        if let Some(title) = find_citation_for_path(&session.conn, &path)? {
            let fields = load_citation_fields(&session.conn, &title);
            return Ok(CitationResult { title, created: false, fields });
        }
    }

    let path_for_extract = path.clone();
    let meta = tauri::async_runtime::spawn_blocking(move || extract_citation_meta(&path_for_extract))
        .await
        .map_err(|e| format!("citation extraction failed: {e}"))?;

    let guard = state.session.lock().map_err(|_| "vault lock poisoned".to_string())?;
    let session = guard.as_ref().ok_or_else(crate::note::no_vault)?;
    if let Some(title) = find_citation_for_path(&session.conn, &path)? {
        let fields = load_citation_fields(&session.conn, &title);
        return Ok(CitationResult { title, created: false, fields });
    }
    let title = create_citation_note(&session.conn, &path, &meta)?;
    let fields = load_citation_fields(&session.conn, &title);
    Ok(CitationResult { title, created: true, fields })
}

/// Persist user-reviewed `bibtex-*` fields for a citation note.
#[tauri::command]
pub fn update_citation_fields(
    title: String,
    fields: CitationFields,
    state: State<'_, AppState>,
) -> Result<CitationFields, String> {
    let guard = state.session.lock().map_err(|_| "vault lock poisoned".to_string())?;
    let session = guard.as_ref().ok_or_else(crate::note::no_vault)?;
    apply_citation_fields(&session.conn, &title, fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_bibtex_slugs_from_authors_and_year() {
        let m1 = CitationMeta {
            entry_type: "book".into(),
            title: Some("A Study".into()),
            authors: vec!["Yu Lin Fu".into()],
            year: Some("2008".into()),
            ..Default::default()
        };
        assert_eq!(bibtex_slug(&m1, "/tmp/book.pdf"), "fu2008");

        let m2 = CitationMeta {
            entry_type: "book".into(),
            title: Some("The Mountain Is You".into()),
            authors: vec!["Wiest, Brianna".into()],
            year: Some("2020".into()),
            ..Default::default()
        };
        assert_eq!(bibtex_slug(&m2, "/tmp/mountain.epub"), "wiest2020");

        let m3 = CitationMeta::default();
        assert_eq!(bibtex_slug(&m3, "/tmp/My_Paper.pdf"), "mypaper");
    }

    #[test]
    fn parses_fenced_llm_citation_json() {
        let raw = "```json\n{\"type\":\"book\",\"title\":\"The Mountain Is You\",\"authors\":[\"Wiest, Brianna\"],\"year\":2020,\"publisher\":\"Thought Catalog\",\"venue\":null,\"doi\":\"10.1234/mountain.2020\"}\n```";
        let meta = parse_llm_citation_json(raw).unwrap();
        assert_eq!(meta.entry_type, "book");
        assert_eq!(meta.title.as_deref(), Some("The Mountain Is You"));
        assert_eq!(meta.authors, vec!["Wiest, Brianna"]);
        assert_eq!(meta.year.as_deref(), Some("2020"));
        assert_eq!(meta.publisher.as_deref(), Some("Thought Catalog"));
        assert_eq!(meta.venue, None);
        assert_eq!(meta.doi.as_deref(), Some("10.1234/mountain.2020"));
    }

    #[test]
    fn formats_apa7_authors_and_inline_surnames() {
        assert_eq!(format_apa7_authors("Brianna Wiest"), "Wiest, B.");
        assert_eq!(format_apa7_authors("Bhagat, E. and Floury, J."), "Bhagat, E., & Floury, J.");
        assert_eq!(format_apa7_authors("Yu Lin Fu and Doe, Jane and Smith, A. B."), "Fu, Y. L., Doe, J., & Smith, A. B.");
        assert_eq!(format_apa7_authors(""), "Anonymous");

        assert_eq!(format_apa7_inline_authors("Brianna Wiest"), "Wiest");
        assert_eq!(format_apa7_inline_authors("Bhagat, E. and Floury, J."), "Bhagat & Floury");
        assert_eq!(format_apa7_inline_authors("Bhagat, E. and Floury, J. and Smith, A."), "Bhagat et al.");
        assert_eq!(format_apa7_inline_authors(""), "Anonymous");
    }

    #[test]
    fn memoizes_citation_note_and_ignores_regular_annotations() {
        let conn = crate::db::open_scratch().unwrap();
        let path = "/books/mountain.epub";

        // Regular annotation with coqui:captured-path must not count as a citation note.
        write_note(
            &conn,
            &NoteIn {
                id: "ann-1".into(),
                title: "My Quote".into(),
                content: "> quote".into(),
                content_type: crate::content_type::NOTE.into(),
                tags: vec!["mountain.epub".into()],
                fields: vec![FieldIn {
                    name: CAPTURED_PATH.into(),
                    text: path.into(),
                }],
            },
        )
        .unwrap();
        assert_eq!(find_citation_for_path(&conn, path).unwrap(), None);

        let meta = CitationMeta {
            entry_type: "book".into(),
            title: Some("The Mountain Is You".into()),
            authors: vec!["Brianna Wiest".into()],
            year: Some("2020".into()),
            publisher: None,
            venue: None,
            doi: None,
        };
        let title = create_citation_note(&conn, path, &meta).unwrap();
        assert_eq!(title, "wiest2020");
        assert_eq!(find_citation_for_path(&conn, path).unwrap().as_deref(), Some("wiest2020"));

        let loaded = crate::note::load_note(&conn, &crate::note::find_note_id(&conn, "wiest2020").unwrap())
            .unwrap()
            .unwrap();
        assert!(loaded.content.contains("| title | <view field=\"bibtex-title\"/> |"));
        assert!(loaded.content.contains("| authors | <view field=\"bibtex-authors\"/> |"));
        assert!(loaded.content.contains("| year | <view field=\"bibtex-year\"/> |"));
        assert_eq!(loaded.tags, vec!["bibtex"]);
        assert!(loaded.fields.iter().any(|f| f.name == "bibtex-title" && f.text == "The Mountain Is You"));
        assert!(loaded.fields.iter().any(|f| f.name == "bibtex-authors" && f.text == "Brianna Wiest"));
        assert!(loaded.fields.iter().any(|f| f.name == "bibtex-year" && f.text == "2020"));
    }

    #[test]
    fn defaults_missing_required_fields_to_anonymous_nd_untitled() {
        let conn = crate::db::open_scratch().unwrap();
        let title = create_citation_note(&conn, "/tmp/empty.pdf", &CitationMeta::default()).unwrap();
        let loaded = crate::note::load_note(&conn, &crate::note::find_note_id(&conn, &title).unwrap())
            .unwrap()
            .unwrap();
        assert!(loaded.fields.iter().any(|f| f.name == "bibtex-title" && f.text == "Untitled"));
        assert!(loaded.fields.iter().any(|f| f.name == "bibtex-authors" && f.text == "Anonymous"));
        assert!(loaded.fields.iter().any(|f| f.name == "bibtex-year" && f.text == "n.d."));
    }
}

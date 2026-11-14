//! Memoized citation note lookup and extraction (deterministic metadata + local LLM fallback).

use std::path::Path;

use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use tauri::State;
use uuid::Uuid;

use crate::import::CAPTURED_PATH;
use crate::note::{write_note, FieldIn, NoteIn};
use crate::vault::AppState;

const SYSTEM_PROMPT: &str = "You extract bibliographic citation metadata from the opening and closing pages of a document. Reply with ONLY one JSON object with keys: type (book, article, inproceedings, or misc), title (string or null), authors (array of author name strings), year (4-digit year string or null), publisher (string or null), venue (journal or conference string or null). Do not wrap in markdown or add commentary.";

#[derive(Debug, Clone, Serialize)]
pub struct CitationResult {
    pub title: String,
    pub created: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CitationMeta {
    pub entry_type: String,
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub year: Option<String>,
    pub publisher: Option<String>,
    pub venue: Option<String>,
}

/// Find an existing citation note for `path` via `coqui:captured-path` and `bibtex:*` fields (or `citation` tag).
pub fn find_citation_for_path(conn: &Connection, path: &str) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT n.title
         FROM notes n
         JOIN note_field f ON f.note_id = n.id AND f.name = ?1 AND f.value_text = ?2
         WHERE EXISTS (SELECT 1 FROM note_field b WHERE b.note_id = n.id AND b.name LIKE 'bibtex:%')
            OR EXISTS (SELECT 1 FROM note_tag t WHERE t.note_id = n.id AND t.tag = 'citation')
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
        || lower.ends_with(".pdf")
        || lower.ends_with(".epub")
        || lower.ends_with(".docx")
}

fn split_authors(raw: &str) -> Vec<String> {
    raw.split(';')
        .flat_map(|part| part.split(" and "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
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
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("null"))
            .map(ToString::to_string)
            .collect(),
        Some(serde_json::Value::String(s)) => split_authors(s),
        _ => Vec::new(),
    };
    let entry_type = text_of("type")
        .map(|t| t.to_ascii_lowercase())
        .filter(|t| matches!(t.as_str(), "book" | "article" | "inproceedings" | "misc"))
        .unwrap_or_default();
    let year = text_of("year").and_then(|y| find_year(&y));
    Some(CitationMeta {
        entry_type,
        title: text_of("title").filter(|t| !is_junk_title(t)),
        authors,
        year,
        publisher: text_of("publisher"),
        venue: text_of("venue"),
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
                meta.authors = split_authors(&a);
            }
            if let Some(d) = b.creation_date {
                meta.year = find_year(&d);
            }
            bookends_text = b.text;
        }
    } else if crate::epub::is_epub(path) {
        if let Ok(b) = crate::epub::extract_bookends(path, 3, 2) {
            if let Some(t) = b.title.filter(|t| !is_junk_title(t)) {
                meta.title = Some(t);
            }
            if let Some(a) = b.author {
                meta.authors = split_authors(&a);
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

    let needs_llm = meta.title.is_none() || meta.authors.is_empty() || meta.year.is_none();
    if needs_llm && !bookends_text.trim().is_empty() {
        let filename = Path::new(path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(path);
        let prompt = format!(
            "Filename: {filename}\nKnown metadata: title={:?}, authors={:?}, year={:?}\n\nDocument opening and closing pages:\n{bookends_text}",
            meta.title, meta.authors, meta.year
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
            }
        }
    }

    if meta.title.is_none() {
        meta.title = Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
    }
    if meta.year.is_none() && !bookends_text.is_empty() {
        meta.year = find_year(&bookends_text);
    }
    meta
}

/// Create and persist a blank citation note with `bibtex:*` fields and `coqui:captured-path`.
pub fn create_citation_note(conn: &Connection, path: &str, meta: &CitationMeta) -> Result<String, String> {
    let slug = bibtex_slug(meta, path);
    let title = unique_title(conn, &slug)?;
    let mut fields = vec![
        FieldIn {
            name: CAPTURED_PATH.to_string(),
            text: path.to_string(),
        },
        FieldIn {
            name: "bibtex:type".to_string(),
            text: if meta.entry_type.is_empty() {
                "misc".to_string()
            } else {
                meta.entry_type.clone()
            },
        },
    ];
    if let Some(t) = &meta.title {
        fields.push(FieldIn {
            name: "bibtex:title".to_string(),
            text: t.clone(),
        });
    }
    if !meta.authors.is_empty() {
        fields.push(FieldIn {
            name: "bibtex:authors".to_string(),
            text: meta.authors.join(" and "),
        });
    }
    if let Some(y) = &meta.year {
        fields.push(FieldIn {
            name: "bibtex:year".to_string(),
            text: y.clone(),
        });
    }
    if let Some(p) = &meta.publisher {
        fields.push(FieldIn {
            name: "bibtex:publisher".to_string(),
            text: p.clone(),
        });
    }
    if let Some(v) = &meta.venue {
        fields.push(FieldIn {
            name: "bibtex:venue".to_string(),
            text: v.clone(),
        });
    }

    let note = NoteIn {
        id: Uuid::new_v4().to_string(),
        title: title.clone(),
        content: String::new(),
        content_type: crate::content_type::NOTE.to_string(),
        tags: vec!["citation".to_string()],
        fields,
    };
    write_note(conn, &note)?;
    Ok(title)
}

/// Memoized citation lookup/creation for `path`.
#[tauri::command]
pub async fn ensure_citation(path: String, state: State<'_, AppState>) -> Result<CitationResult, String> {
    {
        let guard = state.session.lock().map_err(|_| "vault lock poisoned".to_string())?;
        let session = guard.as_ref().ok_or_else(crate::note::no_vault)?;
        if let Some(title) = find_citation_for_path(&session.conn, &path)? {
            return Ok(CitationResult { title, created: false });
        }
    }

    let path_for_extract = path.clone();
    let meta = tauri::async_runtime::spawn_blocking(move || extract_citation_meta(&path_for_extract))
        .await
        .map_err(|e| format!("citation extraction failed: {e}"))?;

    let guard = state.session.lock().map_err(|_| "vault lock poisoned".to_string())?;
    let session = guard.as_ref().ok_or_else(crate::note::no_vault)?;
    if let Some(title) = find_citation_for_path(&session.conn, &path)? {
        return Ok(CitationResult { title, created: false });
    }
    let title = create_citation_note(&session.conn, &path, &meta)?;
    Ok(CitationResult { title, created: true })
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
        let raw = "```json\n{\"type\":\"book\",\"title\":\"The Mountain Is You\",\"authors\":[\"Brianna Wiest\"],\"year\":2020,\"publisher\":\"Thought Catalog\",\"venue\":null}\n```";
        let meta = parse_llm_citation_json(raw).unwrap();
        assert_eq!(meta.entry_type, "book");
        assert_eq!(meta.title.as_deref(), Some("The Mountain Is You"));
        assert_eq!(meta.authors, vec!["Brianna Wiest"]);
        assert_eq!(meta.year.as_deref(), Some("2020"));
        assert_eq!(meta.publisher.as_deref(), Some("Thought Catalog"));
        assert_eq!(meta.venue, None);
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
        };
        let title = create_citation_note(&conn, path, &meta).unwrap();
        assert_eq!(title, "wiest2020");
        assert_eq!(find_citation_for_path(&conn, path).unwrap().as_deref(), Some("wiest2020"));

        let loaded = crate::note::load_note(&conn, &crate::note::find_note_id(&conn, "wiest2020").unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(loaded.content, "");
        assert_eq!(loaded.tags, vec!["citation"]);
        assert!(loaded.fields.iter().any(|f| f.name == "bibtex:title" && f.text == "The Mountain Is You"));
        assert!(loaded.fields.iter().any(|f| f.name == "bibtex:authors" && f.text == "Brianna Wiest"));
        assert!(loaded.fields.iter().any(|f| f.name == "bibtex:year" && f.text == "2020"));
    }
}

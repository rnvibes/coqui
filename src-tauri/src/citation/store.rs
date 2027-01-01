//! Reference notes in the vault: finding the one a file already has, making a new one (named by its cite key, from
//! `@:/template/reference`), saving edited fields back, and bringing notes from before the BibTeX naming up to it.

use std::collections::BTreeMap;

use rusqlite::Connection;
use uuid::Uuid;

use super::entries::first_family;
use super::ids::bare_doi;
use super::key::{cite_key, unique_title};
use super::names::split_authors;
use super::reference::{bibtex_name_of, note_field_name, Citation, ENTRY_TYPE_FIELD};
use crate::import::{sha256_hex, CAPTURED_PATH, CAPTURED_SHA256};
use crate::note::{find_note_id, load_note, write_note, FieldIn, NoteIn};

/// The tag that makes a note a reference.
pub const REFERENCE_TAG: &str = "bibtex";

/// The template a reference note is made from.
pub const REFERENCE_TEMPLATE: &str = "@:/template/reference";

/// The first line of the table a reference's body is made with; a body that starts with it is the app's and is made
/// again when the fields change, one written by hand is left alone.
const TABLE_HEAD: &str = "| Field | Value |";

/// The reference note made for the file at `path`, if there is one: a note that names the file in
/// `coqui:captured-path` and is a reference (tagged `bibtex`, or holding an entry type). An annotation names the file
/// too, but is not one.
pub fn find_citation_for_path(conn: &Connection, path: &str) -> Result<Option<String>, String> {
    find_with(conn, CAPTURED_PATH, path)
}

/// The reference for the file at `path`: the one that names it, or one made from the same bytes somewhere else.
pub fn find_citation_for_file(conn: &Connection, path: &str) -> Result<Option<String>, String> {
    if let Some(title) = find_citation_for_path(conn, path)? {
        return Ok(Some(title));
    }
    match file_hash(path) {
        Some(hash) => find_with(conn, CAPTURED_SHA256, &hash),
        None => Ok(None),
    }
}

/// The reference that holds this DOI, whatever the case it was written in.
pub fn find_citation_by_doi(conn: &Connection, doi: &str) -> Result<Option<String>, String> {
    find_with(conn, "doi", doi)
}

fn file_hash(path: &str) -> Option<String> {
    std::fs::read(path).ok().map(|bytes| sha256_hex(&bytes))
}

fn captured(path: &str) -> Vec<FieldIn> {
    if path.is_empty() {
        return Vec::new();
    }
    let mut fields = vec![FieldIn { name: CAPTURED_PATH.into(), text: path.into() }];
    fields.extend(file_hash(path).map(|hash| FieldIn { name: CAPTURED_SHA256.into(), text: hash }));
    fields
}

/// Give the reference titled `title` the file at `path`, when it names no file yet (one made from a DOI).
pub fn attach_file(conn: &Connection, title: &str, path: &str) -> Result<(), String> {
    let note = load_note(conn, &find_note_id(conn, title)?)?.ok_or_else(|| "that note is gone".to_string())?;
    if note.fields.iter().any(|f| f.name == CAPTURED_PATH) {
        return Ok(());
    }
    let mut fields: Vec<FieldIn> = note.fields.into_iter().map(|f| FieldIn { name: f.name, text: f.text }).collect();
    fields.extend(captured(path));
    write_note(conn, &NoteIn { id: note.id, title: note.title, content: note.content, content_type: note.content_type, tags: note.tags, fields })?;
    Ok(())
}

/// The reference that is the work `cite` is: one with its title, first author and year, unless both have a DOI and they
/// differ. A DOI alone does not say so: the chapters of a book may all be given the book's.
pub fn find_same_entry(conn: &Connection, cite: &Citation) -> Result<Option<String>, String> {
    if cite.has("doi") {
        if let Some(kept) = super::same_work(conn, cite)? {
            return Ok(Some(kept.key));
        }
    }
    let same = |kept: &Citation| {
        first_family(kept) == first_family(cite)
            && kept.field("year") == cite.field("year")
            && !(kept.has("doi") && cite.has("doi") && !kept.field("doi").eq_ignore_ascii_case(cite.field("doi")))
    };
    let titled = all_with(conn, &note_field_name("title"), cite.field("title"))?;
    Ok(titled.into_iter().find(|title| load_reference(conn, title).is_some_and(|kept| same(&kept))))
}

/// The oldest reference whose field `name` is `value`.
fn find_with(conn: &Connection, name: &str, value: &str) -> Result<Option<String>, String> {
    Ok(all_with(conn, name, value)?.into_iter().next())
}

/// The references whose field `name` is `value`, the oldest first.
fn all_with(conn: &Connection, name: &str, value: &str) -> Result<Vec<String>, String> {
    let mut found = conn
        .prepare_cached(
        "SELECT n.title
         FROM notes n
         JOIN note_field f ON f.note_id = n.id AND f.name = ?1 AND f.value_text = ?2 COLLATE NOCASE
         WHERE EXISTS (SELECT 1 FROM note_tag t WHERE t.note_id = n.id AND t.tag = ?3)
            OR EXISTS (SELECT 1 FROM note_field b WHERE b.note_id = n.id AND (b.name = ?4 OR b.name LIKE 'bibtex-%'))
         ORDER BY n.created ASC",
        )
        .map_err(|e| e.to_string())?;
    let titles = found.query_map(rusqlite::params![name, value, REFERENCE_TAG, ENTRY_TYPE_FIELD], |r| r.get(0)).map_err(|e| e.to_string())?;
    titles.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

/// The entry the note titled `title` holds, if there is such a note.
pub fn load_reference(conn: &Connection, title: &str) -> Option<Citation> {
    let note = load_note(conn, &find_note_id(conn, title).ok()?).ok()??;
    Some(Citation::from_note_fields(&note.title, note.fields.iter().map(|f| (f.name.as_str(), f.text.as_str()))))
}

/// The body a reference starts with: a table that shows each of its fields where it is kept.
pub fn table_content(cite: &Citation) -> String {
    let mut rows = vec![TABLE_HEAD.to_string(), "|---|---|".to_string(), format!("| type | <view field=\"{ENTRY_TYPE_FIELD}\"/> |")];
    for name in cite.ordered_names() {
        rows.push(format!("| {name} | <view field=\"{}\"/> |", note_field_name(&name)));
    }
    rows.join("\n")
}

/// Whether `content` is a body the app made (and may make again).
fn is_generated(content: &str) -> bool {
    let c = content.trim();
    c.is_empty() || c.starts_with(TABLE_HEAD)
}

/// Whether a note field holds part of an entry: a BibTeX field, the entry type, or a name from before the BibTeX
/// naming (see `migrate`).
fn is_entry_field(name: &str) -> bool {
    name == ENTRY_TYPE_FIELD || bibtex_name_of(name).is_some() || LEGACY.contains(&name)
}

/// `fields` with the entry's own swapped for `cite`'s.
fn with_entry(fields: impl IntoIterator<Item = FieldIn>, cite: &Citation) -> Vec<FieldIn> {
    let mut out: Vec<FieldIn> = fields.into_iter().filter(|f| !is_entry_field(&f.name)).collect();
    out.extend(cite.to_note_fields().into_iter().map(|(name, text)| FieldIn { name, text }));
    out
}

/// Make the reference note for the file at `path` from what was found of it, and return its title (the cite key). An
/// empty `path` is a reference of no file: it names none. An entry that came with a key keeps it.
pub fn create_reference(conn: &Connection, path: &str, found: &Citation) -> Result<String, String> {
    let from = captured(path);
    let key = if found.key.is_empty() { cite_key(found, path) } else { found.key.clone() };
    let title = unique_title(conn, &key)?;
    let cite = Citation { key: title.clone(), ..found.clone() };
    let table = table_content(&cite);
    let built_in = NoteIn {
        id: Uuid::new_v4().to_string(),
        title: title.clone(),
        content: table.clone(),
        content_type: crate::content_type::NOTE.to_string(),
        tags: vec![REFERENCE_TAG.to_string()],
        fields: with_entry(from.iter().map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }), &cite),
    };
    // `@:/template/reference` says how a reference starts (its body, its tags, fields of your own); the entry's own
    // fields are always the ones found. A template gone, or without the `bibtex` tag, leaves the built-in start.
    let mut vars: crate::template::Vars = cite.fields.clone().into_iter().collect();
    vars.insert(ENTRY_TYPE_FIELD.into(), cite.kind().to_string());
    vars.insert("key".into(), title.clone());
    vars.insert("path".into(), path.to_string());
    vars.insert("table".into(), table);
    let note = crate::template::prefab_in(conn, REFERENCE_TEMPLATE, &title, &vars)
        .filter(|n| n.tags.iter().any(|t| t == REFERENCE_TAG))
        .map(|mut n| {
            let mut fields = with_entry(n.fields.drain(..), &cite);
            fields.retain(|f| !f.text.trim().is_empty());
            for (at, f) in from.iter().enumerate() {
                if !fields.iter().any(|have| have.name == f.name) {
                    fields.insert(at, FieldIn { name: f.name.clone(), text: f.text.clone() });
                }
            }
            n.fields = fields;
            n
        })
        .unwrap_or(built_in);
    write_note(conn, &note)?;
    Ok(title)
}

/// Save an edited entry on the reference titled `title`: its entry fields are replaced by `fields` (BibTeX name to
/// value; a blank one is taken away), its other fields kept. A body the app made is made again.
pub fn save_reference(conn: &Connection, title: &str, entry_type: &str, fields: &BTreeMap<String, String>) -> Result<Citation, String> {
    let id = find_note_id(conn, title)?;
    let note = load_note(conn, &id)?.ok_or_else(|| format!("note `{title}` not found"))?;
    let mut cite = Citation { key: note.title.clone(), entry_type: entry_type.trim().to_string(), ..Citation::default() };
    for (name, value) in fields {
        cite.set(name.trim(), value);
    }
    let mut tags = note.tags;
    if !tags.iter().any(|t| t == REFERENCE_TAG) {
        tags.push(REFERENCE_TAG.to_string());
    }
    let content = if is_generated(&note.content) { table_content(&cite) } else { note.content };
    let fields = with_entry(note.fields.into_iter().map(|f| FieldIn { name: f.name, text: f.text }), &cite);
    write_note(conn, &NoteIn { id, title: note.title, content, content_type: note.content_type, tags, fields })?;
    Ok(cite)
}

/// The field names a reference had before it kept BibTeX's own (`bibtex-title` is unchanged).
const LEGACY: &[&str] = &["bibtex-type", "bibtex-authors", "bibtex-year", "bibtex-publisher", "bibtex-venue", "bibtex-doi"];

/// The entry a note from before the BibTeX naming holds, read from its old fields: `bibtex-authors` is `author`,
/// `bibtex-venue` the journal of an article or the book a paper is in, and the placeholders that stood for nothing
/// ("Anonymous", "n.d.", "Untitled") are nothing.
fn legacy_entry(key: &str, fields: &[(String, String)]) -> Citation {
    let get = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, v)| v.trim()).unwrap_or("");
    let mut cite = Citation { key: key.to_string(), entry_type: get("bibtex-type").to_string(), ..Citation::default() };
    let authors = split_authors(get("bibtex-authors"));
    if !(authors.len() == 1 && authors[0].eq_ignore_ascii_case("anonymous")) {
        cite.set("author", &authors.join(" and "));
    }
    if !get("bibtex-title").eq_ignore_ascii_case("untitled") {
        cite.set("title", get("bibtex-title"));
    }
    if get("bibtex-year") != "n.d." {
        cite.set("year", get("bibtex-year"));
    }
    cite.set("publisher", get("bibtex-publisher"));
    cite.set("doi", &bare_doi(get("bibtex-doi")).unwrap_or_else(|| get("bibtex-doi").to_string()));
    let venue_field = match cite.kind() {
        "article" => "journal",
        "inproceedings" | "incollection" | "inbook" => "booktitle",
        _ => "howpublished",
    };
    cite.set(venue_field, get("bibtex-venue"));
    // any other field the note kept under a BibTeX name stays
    for (name, value) in fields {
        if let Some(field) = bibtex_name_of(name).filter(|f| f != "title" && !LEGACY.contains(&name.as_str())) {
            if !cite.has(&field) {
                cite.set(&field, value);
            }
        }
    }
    cite
}

/// Bring every reference from before the BibTeX naming up to it, once: run when a vault is opened, and a no-op when
/// none is left. The shipped reference template gets the new fields; a template of your own is left as it is.
pub fn migrate(conn: &Connection) -> Result<usize, String> {
    let placeholders = LEGACY.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
    let ids: Vec<String> = {
        let mut stmt = conn
            .prepare(&format!("SELECT DISTINCT note_id FROM note_field WHERE name IN ({placeholders})"))
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map(rusqlite::params_from_iter(LEGACY.iter()), |r| r.get(0)).map_err(|e| e.to_string())?;
        rows.flatten().collect()
    };
    let mut changed = 0;
    for id in ids {
        let Some(note) = load_note(conn, &id)? else { continue };
        let fields: Vec<FieldIn> = if note.content_type == crate::content_type::TEMPLATE {
            if id != "builtin:template-reference" {
                continue;
            }
            let mut kept: Vec<FieldIn> = note.fields.into_iter().filter(|f| !is_entry_field(&f.name)).map(|f| FieldIn { name: f.name, text: f.text }).collect();
            kept.push(FieldIn { name: ENTRY_TYPE_FIELD.into(), text: format!("{{{ENTRY_TYPE_FIELD}}}") });
            kept
        } else {
            let pairs: Vec<(String, String)> = note.fields.iter().map(|f| (f.name.clone(), f.text.clone())).collect();
            let cite = legacy_entry(&note.title, &pairs);
            let fields = with_entry(note.fields.into_iter().map(|f| FieldIn { name: f.name, text: f.text }), &cite);
            let content = if note.content.contains("<view field=\"bibtex-") && is_generated(&note.content) { table_content(&cite) } else { note.content.clone() };
            write_note(conn, &NoteIn { id: id.clone(), title: note.title, content, content_type: note.content_type, tags: note.tags, fields })?;
            changed += 1;
            continue;
        };
        write_note(conn, &NoteIn { id, title: note.title, content: note.content, content_type: note.content_type, tags: note.tags, fields })?;
        changed += 1;
    }
    Ok(changed)
}

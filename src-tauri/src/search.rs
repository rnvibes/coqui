//! Full-text search over the vault: titles, text, tags and field values, as the sidebar's search box asks.
//!
//! The index is an FTS5 table that keeps no copy of the text (`contentless_delete`), keyed by a number of its own for
//! each note (`note_search_key`). It is not keyed by the rowid of `notes`: a backup (`VACUUM INTO`) or a scratch vault
//! saved to a file (`sqlcipher_export`) may number those rows again. Triggers only mark a note as changed
//! (`note_search_dirty`); the changed notes are read into the index just before a search, once each however many of
//! its tags and fields a save wrote. A locked note has no text in the vault, so only its title is found. (A trigger
//! marks a note only when it is not marked yet, never with `OR IGNORE`: an outer `INSERT OR REPLACE` would override
//! that, and fail the write on the mark.)

use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS note_search_key (
    n       INTEGER PRIMARY KEY,
    note_id TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS note_search_dirty (
    note_id TEXT PRIMARY KEY
);
CREATE VIRTUAL TABLE IF NOT EXISTS note_search USING fts5(
    title, body, tags, fields,
    content = '', contentless_delete = 1,
    tokenize = 'unicode61 remove_diacritics 2'
);
CREATE TRIGGER IF NOT EXISTS note_search_ins AFTER INSERT ON notes BEGIN
    INSERT INTO note_search_dirty (note_id) SELECT new.id WHERE NOT EXISTS (SELECT 1 FROM note_search_dirty WHERE note_id = new.id);
END;
CREATE TRIGGER IF NOT EXISTS note_search_upd AFTER UPDATE OF title, content, content_type ON notes BEGIN
    INSERT INTO note_search_dirty (note_id) SELECT new.id WHERE NOT EXISTS (SELECT 1 FROM note_search_dirty WHERE note_id = new.id);
END;
CREATE TRIGGER IF NOT EXISTS note_search_del AFTER DELETE ON notes BEGIN
    INSERT INTO note_search_dirty (note_id) SELECT old.id WHERE NOT EXISTS (SELECT 1 FROM note_search_dirty WHERE note_id = old.id);
END;
CREATE TRIGGER IF NOT EXISTS note_search_tag_ins AFTER INSERT ON note_tag BEGIN
    INSERT INTO note_search_dirty (note_id) SELECT new.note_id WHERE NOT EXISTS (SELECT 1 FROM note_search_dirty WHERE note_id = new.note_id);
END;
CREATE TRIGGER IF NOT EXISTS note_search_tag_upd AFTER UPDATE ON note_tag BEGIN
    INSERT INTO note_search_dirty (note_id) SELECT new.note_id WHERE NOT EXISTS (SELECT 1 FROM note_search_dirty WHERE note_id = new.note_id);
END;
CREATE TRIGGER IF NOT EXISTS note_search_tag_del AFTER DELETE ON note_tag BEGIN
    INSERT INTO note_search_dirty (note_id) SELECT old.note_id WHERE NOT EXISTS (SELECT 1 FROM note_search_dirty WHERE note_id = old.note_id);
END;
CREATE TRIGGER IF NOT EXISTS note_search_field_ins AFTER INSERT ON note_field BEGIN
    INSERT INTO note_search_dirty (note_id) SELECT new.note_id WHERE NOT EXISTS (SELECT 1 FROM note_search_dirty WHERE note_id = new.note_id);
END;
CREATE TRIGGER IF NOT EXISTS note_search_field_upd AFTER UPDATE ON note_field BEGIN
    INSERT INTO note_search_dirty (note_id) SELECT new.note_id WHERE NOT EXISTS (SELECT 1 FROM note_search_dirty WHERE note_id = new.note_id);
END;
CREATE TRIGGER IF NOT EXISTS note_search_field_del AFTER DELETE ON note_field BEGIN
    INSERT INTO note_search_dirty (note_id) SELECT old.note_id WHERE NOT EXISTS (SELECT 1 FROM note_search_dirty WHERE note_id = old.note_id);
END;
"#;

/// Where a vault says its index was made: a vault without it has every note marked to be read once.
const INDEXED_KEY: &str = "search_indexed";

/// Set the index up in a vault being opened (`db::init`).
pub fn init(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
    if crate::app_data::get(conn, crate::app_data::VAULT, INDEXED_KEY)?.is_none() {
        conn.execute("INSERT OR IGNORE INTO note_search_dirty (note_id) SELECT id FROM notes", []).map_err(|e| e.to_string())?;
        crate::app_data::set(conn, crate::app_data::VAULT, INDEXED_KEY, "1")?;
    }
    Ok(())
}

/// Read the notes changed since the last search into the index.
pub fn flush(conn: &Connection) -> Result<(), String> {
    let err = |e: rusqlite::Error| e.to_string();
    let dirty: Vec<String> = conn
        .prepare("SELECT note_id FROM note_search_dirty")
        .map_err(err)?
        .query_map([], |r| r.get(0))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    if dirty.is_empty() {
        return Ok(());
    }
    let scope = crate::note::Scope::begin(conn)?;
    for id in &dirty {
        let key: Option<i64> = conn.query_row("SELECT n FROM note_search_key WHERE note_id = ?1", [id], |r| r.get(0)).optional().map_err(err)?;
        if let Some(n) = key {
            conn.execute("DELETE FROM note_search WHERE rowid = ?1", [n]).map_err(err)?;
        }
        let row: Option<(String, String)> =
            conn.query_row("SELECT title, content FROM notes WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(err)?;
        let Some((title, body)) = row else {
            conn.execute("DELETE FROM note_search_key WHERE note_id = ?1", [id]).map_err(err)?;
            continue;
        };
        let n = match key {
            Some(n) => n,
            None => {
                conn.execute("INSERT INTO note_search_key (note_id) VALUES (?1)", [id]).map_err(err)?;
                conn.last_insert_rowid()
            }
        };
        let tags: String = conn
            .query_row("SELECT coalesce(group_concat(tag, ' '), '') FROM note_tag WHERE note_id = ?1", [id], |r| r.get(0))
            .map_err(err)?;
        // a field's value, and its name, so `status` finds the notes that have one; the app's own fields are left out
        let fields: String = conn
            .query_row(
                "SELECT coalesce(group_concat(name || ' ' || coalesce(value_text, ''), ' '), '') FROM note_field \
                 WHERE note_id = ?1 AND name NOT LIKE 'coqui:%'",
                [id],
                |r| r.get(0),
            )
            .map_err(err)?;
        conn.execute("INSERT INTO note_search (rowid, title, body, tags, fields) VALUES (?1, ?2, ?3, ?4, ?5)", rusqlite::params![n, title, body, tags, fields])
            .map_err(err)?;
    }
    conn.execute("DELETE FROM note_search_dirty", []).map_err(err)?;
    scope.commit()
}

/// The words of what was typed, each a prefix: `soup pot` finds a note with words starting `soup` and `pot`.
/// What is typed is never FTS5's own syntax, so a stray `"` or `-` cannot make the search fail.
pub fn match_expr(typed: &str) -> Option<String> {
    let words: Vec<String> = typed
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// A note that matched.
#[derive(Debug, Serialize)]
pub struct Hit {
    pub id: String,
    pub title: String,
    pub label: String,
    /// Some of the note's text around the first word found, with the words found between `\u{2}` and `\u{3}`.
    pub snippet: String,
    pub system: bool,
    /// Locked with a password of its own (see `NoteRef::locked`).
    pub locked: bool,
}

/// Up to `limit` notes matching `typed`, the best first: a word in the title counts most, then tags, fields and text.
/// The notes the app ships (a `builtin:` id) are found only when `system` asks for them: they are left out in the
/// query, so they never take the place of one of the user's. A note the user titled `@:/...` (a library, a journal day) is theirs.
pub fn search_in(conn: &Connection, typed: &str, limit: usize, system: bool) -> Result<Vec<Hit>, String> {
    search_in_columns(conn, typed, &[], limit, system)
}

/// Same as `search_in`, optionally restricted to specific FTS5 columns (`title`, `body`, `tags`, `fields`).
pub fn search_in_columns(conn: &Connection, typed: &str, columns: &[&str], limit: usize, system: bool) -> Result<Vec<Hit>, String> {
    let Some(base_expr) = match_expr(typed) else { return Ok(Vec::new()) };
    let valid_cols: Vec<&str> = columns
        .iter()
        .copied()
        .filter(|c| matches!(*c, "title" | "body" | "tags" | "fields"))
        .collect();
    let expr = if valid_cols.is_empty() || valid_cols.len() == 4 {
        base_expr
    } else {
        format!("{{{}}} : ({base_expr})", valid_cols.join(" "))
    };
    flush(conn)?;
    let err = |e: rusqlite::Error| e.to_string();
    let rows: Vec<(String, String, String, String)> = conn
        .prepare(
            "SELECT k.note_id, n.title, n.content, n.content_type FROM note_search s \
             JOIN note_search_key k ON k.n = s.rowid JOIN notes n ON n.id = k.note_id \
             WHERE note_search MATCH ?1 AND (?3 OR substr(n.id, 1, 8) <> 'builtin:') \
             ORDER BY bm25(note_search, 10.0, 1.0, 5.0, 2.0) LIMIT ?2",
        )
        .map_err(err)?
        .query_map(rusqlite::params![expr, limit as i64, system], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    let words: Vec<String> = typed.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    // what the app keeps for itself (the settings, the models) is never found
    let internal = crate::builtin::internal_ids(conn)?;
    rows.into_iter()
        .filter(|(id, _, _, _)| !internal.contains(id))
        .map(|(id, title, content, ty)| {
            Ok(Hit {
                locked: ty == crate::content_type::ENCRYPTED,
                label: crate::note::label_of(&id, &title),
                system: is_system(conn, &id, &title)?,
                snippet: snippet(&content, &words),
                id,
                title,
            })
        })
        .collect()
}

/// The ids of the notes marked as the app's own by a `coqui:system` field: one query, for a list that asks of every note
/// (`is_system_in` is `is_system` over it).
pub fn system_marked(conn: &Connection) -> Result<std::collections::HashSet<String>, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let mut stmt = conn.prepare("SELECT DISTINCT note_id FROM note_field WHERE name = 'coqui:system'").map_err(err)?;
    let ids = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    Ok(ids)
}

/// `is_system`, with the marked notes already read (`system_marked`).
pub fn is_system_in(marked: &std::collections::HashSet<String>, id: &str, title: &str) -> bool {
    crate::note::is_builtin_id(id) || title.starts_with("@:/") || marked.contains(id)
}

/// Whether a note is one of the app's own: shipped with it, or marked as a part of it, or named under `@:/`.
pub fn is_system(conn: &Connection, id: &str, title: &str) -> Result<bool, String> {
    if crate::note::is_builtin_id(id) || title.starts_with("@:/") {
        return Ok(true);
    }
    conn.query_row("SELECT count(*) > 0 FROM note_field WHERE note_id = ?1 AND name = 'coqui:system'", [id], |r| r.get(0)).map_err(|e| e.to_string())
}

/// About 120 characters of `text` on one line, around the first place a word of `words` starts a word, with each word
/// found there marked. Nothing when the words are only in the title, tags or fields.
pub fn snippet(text: &str, words: &[String]) -> String {
    const SPAN: usize = 120;
    // only the start of a long note is looked through: a snippet is a hint, and a search may find many big notes
    const LOOKED_AT: usize = 20_000;
    let flat: Vec<char> = text.chars().take(LOOKED_AT).map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
    let lower: Vec<char> = flat.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    // where a word of the text starts with one of the words typed
    let starts_at = |i: usize| -> Option<usize> {
        if i > 0 && lower[i - 1].is_alphanumeric() {
            return None;
        }
        words.iter().find_map(|w| {
            let w: Vec<char> = w.chars().collect();
            (lower.len() >= i + w.len() && lower[i..i + w.len()] == w[..]).then_some(w.len())
        })
    };
    let Some(first) = (0..lower.len()).find(|&i| starts_at(i).is_some()) else { return String::new() };
    let from = first.saturating_sub(SPAN / 3);
    let to = (from + SPAN).min(flat.len());
    let mut out = String::new();
    if from > 0 {
        out.push('…');
    }
    let mut i = from;
    while i < to {
        match starts_at(i) {
            Some(len) => {
                let end = (i + len).min(to);
                out.push('\u{2}');
                out.extend(&flat[i..end]);
                out.push('\u{3}');
                i = end;
            }
            None => {
                out.push(flat[i]);
                i += 1;
            }
        }
    }
    if to < flat.len() {
        out.push('…');
    }
    // runs of spaces left by line breaks are one
    let mut squeezed = String::with_capacity(out.len());
    for c in out.chars() {
        if !(c == ' ' && squeezed.ends_with(' ')) {
            squeezed.push(c);
        }
    }
    squeezed.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::{write_note, FieldIn, NoteIn};

    fn put(conn: &Connection, id: &str, title: &str, content: &str, tags: &[&str], fields: &[(&str, &str)]) {
        write_note(
            conn,
            &NoteIn {
                id: id.into(),
                title: title.into(),
                content: content.into(),
                content_type: crate::content_type::NOTE.into(),
                tags: tags.iter().map(|t| t.to_string()).collect(),
                fields: fields.iter().map(|(n, t)| FieldIn { name: n.to_string(), text: t.to_string() }).collect(),
            },
        )
        .unwrap();
    }

    fn found(conn: &Connection, typed: &str) -> Vec<String> {
        search_in(conn, typed, 50, false).unwrap().into_iter().map(|h| h.title).collect()
    }

    #[test]
    fn words_are_found_in_titles_text_tags_and_fields_by_how_they_start() {
        let conn = crate::db::open_scratch().unwrap();
        put(&conn, "a", "Soup", "Serves two. A crème of leeks.", &[], &[]);
        put(&conn, "b", "Dinner plans", "Make soup on Friday", &["Kitchen"], &[]);
        put(&conn, "c", "Dune", "", &["book"], &[("status", "reading")]);
        assert_eq!(found(&conn, "soup"), ["Soup", "Dinner plans"], "a title counts most");
        assert_eq!(found(&conn, "kitch"), ["Dinner plans"]);
        assert_eq!(found(&conn, "read"), ["Dune"]);
        assert_eq!(found(&conn, "creme"), ["Soup"], "accents are not needed");
        assert_eq!(found(&conn, "soup friday"), ["Dinner plans"], "every word must be there");
        assert!(found(&conn, "\"-(*").is_empty(), "what is typed is never search syntax");
    }

    #[test]
    fn the_apps_own_notes_are_found_only_when_asked_for() {
        let conn = crate::db::open_scratch().unwrap();
        put(&conn, "a", "Tables", "my own table of dishes", &[], &[]);
        put(&conn, "builtin:tables", "Tables help", "how to write a table", &[], &[]);
        // titled under `@:/` by the user, as a library or a journal day is: theirs, so found
        put(&conn, "b", "@:/lib/tables", "table helpers", &[], &[]);
        let titles = |system| search_in(&conn, "table", 50, system).unwrap().into_iter().map(|h| h.title).collect::<Vec<_>>();
        assert_eq!(titles(false).len(), 2);
        assert!(!titles(false).contains(&"Tables help".to_string()));
        assert_eq!(titles(true).len(), 3);
        // a limit counts only what is found: the app's notes do not use it up
        for i in 0..5 {
            put(&conn, &format!("builtin:t{i}"), &format!("Table help {i}"), "table table", &[], &[]);
        }
        assert_eq!(search_in(&conn, "table", 1, false).unwrap().len(), 1);
    }

    #[test]
    fn the_index_follows_saves_renames_and_deletes() {
        let conn = crate::db::open_scratch().unwrap();
        put(&conn, "a", "Soup", "leeks", &[], &[]);
        assert_eq!(found(&conn, "leeks"), ["Soup"]);
        put(&conn, "a", "Stew", "carrots", &[], &[]);
        assert!(found(&conn, "leeks").is_empty());
        assert_eq!(found(&conn, "carrots"), ["Stew"]);
        conn.execute("DELETE FROM notes WHERE id = 'a'", []).unwrap();
        assert!(found(&conn, "carrots").is_empty());
    }

    #[test]
    fn a_vault_copied_by_a_backup_is_still_found_by_its_own_keys() {
        let conn = crate::db::open_scratch().unwrap();
        put(&conn, "a", "Alpha", "first", &[], &[]);
        put(&conn, "b", "Beta", "second", &[], &[]);
        assert_eq!(found(&conn, "second"), ["Beta"]);
        // the rows of `notes` numbered again, as a copy may do
        conn.execute_batch("CREATE TEMP TABLE t AS SELECT * FROM notes; DELETE FROM main.notes WHERE 0; ").unwrap();
        conn.execute_batch("PRAGMA foreign_keys = OFF; DELETE FROM notes; INSERT INTO notes SELECT * FROM t ORDER BY id DESC; PRAGMA foreign_keys = ON;").unwrap();
        assert_eq!(found(&conn, "second"), ["Beta"]);
        assert_eq!(found(&conn, "first"), ["Alpha"]);
    }

    #[test]
    fn a_snippet_shows_the_words_found_in_the_text() {
        let s = snippet("Make the\nsoup on Friday, with soupy leeks", &["soup".into()]);
        assert_eq!(s, "Make the \u{2}soup\u{3} on Friday, with \u{2}soup\u{3}y leeks");
        assert_eq!(snippet("nothing here", &["soup".into()]), "");
    }
}

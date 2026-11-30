//! What the sidebar's Notes panel shows: every note in one list, what the search box finds, and the tables of contents
//! (notes tagged `TOC`, whose page is the tree it shows). The panel is drawn by the page (ui/notes-panel.js) from these.

use rusqlite::Connection;
use serde::Serialize;

/// The tag that makes a note a table of contents.
pub const TOC_TAG: &str = "TOC";

/// Notes that have panels of their own, and are not listed here unless searched for.
const OWN_PANEL_TYPES: &[&str] = &[crate::content_type::LLM, crate::content_type::REPL];
const OWN_PANEL_TAGS: &[&str] = &["annotation", "bibtex"];

#[derive(Debug, Serialize)]
pub struct Listed {
    pub id: String,
    pub title: String,
    pub label: String,
    /// The Phosphor icon the note names, if it names one.
    pub icon: Option<String>,
    /// The address of the image note the note shows as its icon, if it shows one.
    pub icon_src: Option<String>,
    pub media: bool,
    /// Locked with a password of its own (see `NoteRef::locked`).
    pub locked: bool,
    pub modified: String,
    /// One of the app's own notes (see `search::is_system`).
    pub system: bool,
}

/// Every note, newest change first (or by label with `by_title`), leaving out what other panels list and, unless
/// `system`, the app's own notes.
pub fn list_in(conn: &Connection, by_title: bool, system: bool) -> Result<Vec<Listed>, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let refs = crate::note::list_notes_in(conn)?;
    let mut modified = std::collections::HashMap::new();
    let mut hidden = std::collections::HashSet::new();
    {
        let mut stmt = conn.prepare("SELECT id, modified, content_type FROM notes").map_err(err)?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).map_err(err)?;
        for row in rows {
            let (id, m, ty) = row.map_err(err)?;
            if OWN_PANEL_TYPES.contains(&ty.as_str()) {
                hidden.insert(id.clone());
            }
            modified.insert(id, m);
        }
        let mut stmt = conn.prepare("SELECT note_id FROM note_tag WHERE tag = ?1").map_err(err)?;
        for tag in OWN_PANEL_TAGS {
            for id in stmt.query_map([tag], |r| r.get::<_, String>(0)).map_err(err)? {
                hidden.insert(id.map_err(err)?);
            }
        }
    }
    let internal = crate::builtin::internal_ids(conn)?;
    let mut out = Vec::new();
    for n in refs {
        if hidden.contains(&n.id) || internal.contains(&n.id) {
            continue;
        }
        let is_system = crate::search::is_system(conn, &n.id, &n.title)?;
        if is_system && !system {
            continue;
        }
        let (icon, icon_src) = match n.icon {
            Some(i) => match i.strip_prefix("icon:") {
                Some(name) => (Some(name.to_string()), None),
                None => (None, Some(crate::media::note_url(&i))),
            },
            None => (None, None),
        };
        out.push(Listed { modified: modified.remove(&n.id).unwrap_or_default(), system: is_system, id: n.id, title: n.title, label: n.label, icon, icon_src, media: n.media, locked: n.locked });
    }
    if !by_title {
        // newest first; `list_notes_in` already ordered by label, which breaks ties
        out.sort_by(|a, b| b.modified.cmp(&a.modified));
    }
    Ok(out)
}

#[derive(Debug, Serialize)]
pub struct Toc {
    pub id: String,
    pub title: String,
    pub label: String,
}

/// The tables of contents, by label.
pub fn tocs_in(conn: &Connection) -> Result<Vec<Toc>, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let mut stmt = conn
        .prepare("SELECT n.id, n.title FROM notes n JOIN note_tag t ON t.note_id = n.id WHERE t.tag = ?1 ORDER BY lower(n.title), n.title")
        .map_err(err)?;
    let rows = stmt.query_map([TOC_TAG], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(err)?;
    let internal = crate::builtin::internal_ids(conn)?;
    rows.filter(|r| !r.as_ref().is_ok_and(|(id, _)| internal.contains(id)))
        .map(|r| {
            let (id, title) = r.map_err(err)?;
            Ok(Toc { label: crate::note::label_of(&id, &title), id, title })
        })
        .collect()
}

#[tauri::command(async)]
pub fn notes_panel_list(state: crate::session::VaultState, by_title: bool, system: bool) -> Result<Vec<Listed>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    crate::perf::daily(&session.conn);
    let _timed = crate::perf::time(&session.conn, "notes panel");
    list_in(&session.conn, by_title, system)
}

#[tauri::command(async)]
pub fn notes_panel_search(state: crate::session::VaultState, text: String) -> Result<Vec<crate::search::Hit>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    let _timed = crate::perf::time(&session.conn, "search");
    crate::search::search_in(&session.conn, &text, 200)
}

#[tauri::command(async)]
pub fn notes_panel_tocs(state: crate::session::VaultState) -> Result<Vec<Toc>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    tocs_in(&session.conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::{write_note, NoteIn};

    fn put(conn: &Connection, id: &str, title: &str, ty: &str, tags: &[&str]) {
        write_note(conn, &NoteIn { id: id.into(), title: title.into(), content: String::new(), content_type: ty.into(), tags: tags.iter().map(|t| t.to_string()).collect(), fields: vec![] })
            .unwrap();
    }

    #[test]
    fn the_list_is_every_note_newest_first_without_the_apps_own_or_those_of_other_panels() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        put(&conn, "a", "Alpha", crate::content_type::NOTE, &[]);
        std::thread::sleep(std::time::Duration::from_millis(5));
        put(&conn, "b", "Beta", crate::content_type::MARKDOWN, &[]);
        put(&conn, "c", "A chat", crate::content_type::LLM, &[]);
        put(&conn, "q", "A quote", crate::content_type::NOTE, &["annotation"]);
        let titles = |by_title, system| list_in(&conn, by_title, system).unwrap().into_iter().map(|n| n.title).collect::<Vec<_>>();
        assert_eq!(titles(false, false), ["Beta", "Alpha"]);
        assert_eq!(titles(true, false), ["Alpha", "Beta"]);
        // the app's own notes show only when asked for, and what it keeps for itself (the settings, the chat defaults) never
        put(&conn, "s", "@:/mine", crate::content_type::NOTE, &[]);
        let all = titles(true, true);
        assert_eq!(all, ["@:/mine", "Alpha", "Beta", "Common gotchas", "How to write a note", "How to write scheme"]);
        assert!(!all.contains(&"A chat".to_string()) && !all.contains(&"A quote".to_string()));
    }

    #[test]
    fn a_locked_note_is_listed_and_found_as_locked() {
        let conn = crate::db::open_scratch().unwrap();
        put(&conn, "o", "Open diary", crate::content_type::NOTE, &[]);
        put(&conn, "l", "Locked diary", crate::content_type::NOTE, &[]);
        conn.execute("UPDATE notes SET content_type = ?1 WHERE id = 'l'", [crate::content_type::ENCRYPTED]).unwrap();
        let listed: Vec<(String, bool)> = list_in(&conn, true, false).unwrap().into_iter().map(|n| (n.title, n.locked)).collect();
        assert_eq!(listed, [("Locked diary".to_string(), true), ("Open diary".to_string(), false)]);
        let found: Vec<(String, bool)> = crate::search::search_in(&conn, "diary", 10).unwrap().into_iter().map(|h| (h.title, h.locked)).collect();
        assert!(found.contains(&("Locked diary".to_string(), true)) && found.contains(&("Open diary".to_string(), false)), "{found:?}");
    }

    #[test]
    fn a_note_tagged_toc_is_a_table_of_contents() {
        let conn = crate::db::open_scratch().unwrap();
        put(&conn, "t", "Kitchen", crate::content_type::NOTE, &[TOC_TAG]);
        put(&conn, "x", "Soup", crate::content_type::NOTE, &[]);
        assert_eq!(tocs_in(&conn).unwrap().into_iter().map(|t| t.title).collect::<Vec<_>>(), ["Kitchen"]);
    }
}

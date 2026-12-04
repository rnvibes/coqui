//! What the sidebar's Notes panel shows:
//! - Notes tab: every note in one flat list, filterable, sortable (modified, title, created), and groupable by a field.
//! - Search tab: backed by `search.rs` and `batch.rs`.
//! - Index tab: recursive tag-hierarchy table of contents starting from a chosen tag.
//! The panel is drawn by the page (`ui/notes-panel.js`) from these.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;
use serde::Serialize;

/// The tag that makes a note a table of contents (legacy helper kept for compatibility).
pub const TOC_TAG: &str = "TOC";

/// Notes that have panels of their own, and are not listed here unless searched for.
pub const OWN_PANEL_TYPES: &[&str] = &[crate::content_type::LLM, crate::content_type::REPL];
pub const OWN_PANEL_TAGS: &[&str] = &["annotation", "bibtex"];

/// Maximum nesting depth when building a tag hierarchy tree.
const MAX_TAG_TREE_DEPTH: usize = 32;

#[derive(Debug, Clone, Serialize)]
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
    pub created: String,
    pub modified: String,
    /// One of the app's own notes (see `search::is_system`).
    pub system: bool,
    /// Value of the requested `group_by` field, if any.
    pub group: Option<String>,
}

/// Collect the notes visible in the Notes/Index tabs, with timestamps and icon URLs resolved.
fn visible_notes(conn: &Connection, system: bool) -> Result<Vec<Listed>, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let refs = crate::note::list_notes_in(conn)?;
    let mut times: HashMap<String, (String, String)> = HashMap::new();
    let mut hidden: HashSet<String> = HashSet::new();
    {
        let mut stmt = conn.prepare("SELECT id, created, modified, content_type FROM notes").map_err(err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))
            .map_err(err)?;
        for row in rows {
            let (id, c, m, ty) = row.map_err(err)?;
            if OWN_PANEL_TYPES.contains(&ty.as_str()) {
                hidden.insert(id.clone());
            }
            times.insert(id, (c, m));
        }
        let mut stmt = conn.prepare("SELECT note_id FROM note_tag WHERE tag = ?1").map_err(err)?;
        for tag in OWN_PANEL_TAGS {
            for id in stmt.query_map([tag], |r| r.get::<_, String>(0)).map_err(err)? {
                hidden.insert(id.map_err(err)?);
            }
        }
    }
    let internal = crate::builtin::internal_ids(conn)?;
    let marked = crate::search::system_marked(conn)?; // one query, not one for each note
    let mut out = Vec::new();
    for n in refs {
        if hidden.contains(&n.id) || internal.contains(&n.id) {
            continue;
        }
        let is_system = crate::search::is_system_in(&marked, &n.id, &n.title);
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
        let (created, modified) = times.remove(&n.id).unwrap_or_default();
        out.push(Listed {
            id: n.id,
            title: n.title,
            label: n.label,
            icon,
            icon_src,
            media: n.media,
            locked: n.locked,
            created,
            modified,
            system: is_system,
            group: None,
        });
    }
    Ok(out)
}

/// Every note, ordered by `sort` (`"modified"`, `"title"`, or `"created"`) and `desc`, leaving out what other panels
/// list and, unless `system`, the app's own notes. If `group_by` names a field, each item carries that field's text value.
pub fn list_in(conn: &Connection, sort: &str, desc: bool, system: bool, group_by: Option<&str>) -> Result<Vec<Listed>, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let mut out = visible_notes(conn, system)?;

    if let Some(field) = group_by.map(str::trim).filter(|f| !f.is_empty()) {
        let mut vals: HashMap<String, String> = HashMap::new();
        let mut stmt = conn.prepare("SELECT note_id, value_text FROM note_field WHERE name = ?1").map_err(err)?;
        let rows = stmt
            .query_map([field], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())))
            .map_err(err)?;
        for row in rows {
            let (id, val) = row.map_err(err)?;
            if !val.trim().is_empty() {
                vals.insert(id, val);
            }
        }
        for item in &mut out {
            item.group = vals.remove(&item.id);
        }
    }

    // `visible_notes` starts in case-insensitive label order (from `list_notes_in`).
    match sort {
        "title" => {
            if desc {
                out.reverse();
            }
        }
        "created" => {
            out.sort_by(|a, b| {
                let ord = a.created.cmp(&b.created);
                let ord = if desc { ord.reverse() } else { ord };
                ord.then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
            });
        }
        _ => {
            // "modified" (default)
            out.sort_by(|a, b| {
                let ord = a.modified.cmp(&b.modified);
                let ord = if desc { ord.reverse() } else { ord };
                ord.then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
            });
        }
    }
    Ok(out)
}

/// Distinct user field names across the vault (excluding `coqui:` internal fields), sorted alphabetically.
pub fn fields_in(conn: &Connection) -> Result<Vec<String>, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let mut stmt = conn
        .prepare("SELECT DISTINCT name FROM note_field WHERE name <> '' AND name NOT LIKE 'coqui:%' ORDER BY lower(name), name")
        .map_err(err)?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(err)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TagCount {
    pub tag: String,
    pub count: usize,
}

/// Every tag carried by visible notes, with how many notes carry it, sorted alphabetically.
pub fn tags_in(conn: &Connection, system: bool) -> Result<Vec<TagCount>, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let visible: HashSet<String> = visible_notes(conn, system)?.into_iter().map(|n| n.id).collect();
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut stmt = conn.prepare("SELECT note_id, tag FROM note_tag").map_err(err)?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(err)?;
    for row in rows {
        let (id, tag) = row.map_err(err)?;
        if visible.contains(&id) {
            *counts.entry(tag).or_insert(0) += 1;
        }
    }
    let mut out: Vec<TagCount> = counts.into_iter().map(|(tag, count)| TagCount { tag, count }).collect();
    out.sort_by(|a, b| a.tag.to_lowercase().cmp(&b.tag.to_lowercase()).then_with(|| a.tag.cmp(&b.tag)));
    Ok(out)
}

#[derive(Debug, Clone, Serialize)]
pub struct TagTreeNode {
    pub id: String,
    pub title: String,
    pub label: String,
    pub icon: Option<String>,
    pub icon_src: Option<String>,
    pub media: bool,
    pub locked: bool,
    pub system: bool,
    pub children: Vec<TagTreeNode>,
}

/// Recursive tag-hierarchy TOC starting from `tag`: notes tagged with `tag`, and under each note `N`, notes tagged with
/// `N.title`, recursively, stopping on cycles or `MAX_TAG_TREE_DEPTH`.
pub fn tag_tree_in(conn: &Connection, tag: &str, system: bool) -> Result<Vec<TagTreeNode>, String> {
    let root_tag = tag.trim();
    if root_tag.is_empty() {
        return Ok(Vec::new());
    }
    let err = |e: rusqlite::Error| e.to_string();
    let notes = visible_notes(conn, system)?;
    let by_id: HashMap<String, Listed> = notes.into_iter().map(|n| (n.id.clone(), n)).collect();
    let mut by_tag: HashMap<String, Vec<String>> = HashMap::new();
    let mut stmt = conn.prepare("SELECT note_id, tag FROM note_tag").map_err(err)?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(err)?;
    for row in rows {
        let (id, t) = row.map_err(err)?;
        if by_id.contains_key(&id) {
            by_tag.entry(t).or_default().push(id);
        }
    }
    for ids in by_tag.values_mut() {
        ids.sort_by(|a, b| {
            let la = by_id[a].label.to_lowercase();
            let lb = by_id[b].label.to_lowercase();
            la.cmp(&lb).then_with(|| by_id[a].label.cmp(&by_id[b].label))
        });
    }

    fn build(
        tag: &str,
        by_id: &HashMap<String, Listed>,
        by_tag: &HashMap<String, Vec<String>>,
        ancestors: &mut HashSet<String>,
        depth: usize,
    ) -> Vec<TagTreeNode> {
        if depth >= MAX_TAG_TREE_DEPTH {
            return Vec::new();
        }
        let Some(ids) = by_tag.get(tag) else {
            return Vec::new();
        };
        let mut nodes = Vec::with_capacity(ids.len());
        for id in ids {
            let n = &by_id[id];
            let children = if !n.title.is_empty() && ancestors.insert(n.title.clone()) {
                let kids = build(&n.title, by_id, by_tag, ancestors, depth + 1);
                ancestors.remove(&n.title);
                kids
            } else {
                Vec::new()
            };
            nodes.push(TagTreeNode {
                id: n.id.clone(),
                title: n.title.clone(),
                label: n.label.clone(),
                icon: n.icon.clone(),
                icon_src: n.icon_src.clone(),
                media: n.media,
                locked: n.locked,
                system: n.system,
                children,
            });
        }
        nodes
    }

    let mut ancestors = HashSet::new();
    ancestors.insert(root_tag.to_string());
    Ok(build(root_tag, &by_id, &by_tag, &mut ancestors, 0))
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
pub fn notes_panel_list(
    state: crate::session::VaultState,
    by_title: Option<bool>,
    sort: Option<String>,
    desc: Option<bool>,
    system: bool,
    group_by: Option<String>,
) -> Result<Vec<Listed>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    crate::perf::daily(&session.conn);
    let _timed = crate::perf::time(&session.conn, "notes panel");
    let sort_key = match sort.as_deref() {
        Some(s) if !s.is_empty() => s,
        _ => if by_title.unwrap_or(false) { "title" } else { "modified" },
    };
    let descending = desc.unwrap_or(sort_key != "title");
    list_in(&session.conn, sort_key, descending, system, group_by.as_deref())
}

#[tauri::command(async)]
pub fn notes_panel_fields(state: crate::session::VaultState) -> Result<Vec<String>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    fields_in(&session.conn)
}

#[tauri::command(async)]
pub fn notes_panel_tags(state: crate::session::VaultState, system: bool) -> Result<Vec<TagCount>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    tags_in(&session.conn, system)
}

#[tauri::command(async)]
pub fn notes_panel_tag_tree(state: crate::session::VaultState, tag: String, system: bool) -> Result<Vec<TagTreeNode>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    tag_tree_in(&session.conn, &tag, system)
}

#[tauri::command(async)]
pub fn notes_panel_search(state: crate::session::VaultState, text: String, system: bool) -> Result<Vec<crate::search::Hit>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    let _timed = crate::perf::time(&session.conn, "search");
    crate::search::search_in(&session.conn, &text, 200, system)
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
    use crate::note::{write_note, FieldIn, NoteIn};

    fn put(conn: &Connection, id: &str, title: &str, ty: &str, tags: &[&str]) {
        put_fields(conn, id, title, ty, tags, &[]);
    }

    fn put_fields(conn: &Connection, id: &str, title: &str, ty: &str, tags: &[&str], fields: &[(&str, &str)]) {
        write_note(
            conn,
            &NoteIn {
                id: id.into(),
                title: title.into(),
                content: String::new(),
                content_type: ty.into(),
                tags: tags.iter().map(|t| t.to_string()).collect(),
                fields: fields.iter().map(|(n, v)| FieldIn { name: n.to_string(), text: v.to_string() }).collect(),
            },
        )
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
        let titles = |sort, desc, system| list_in(&conn, sort, desc, system, None).unwrap().into_iter().map(|n| n.title).collect::<Vec<_>>();
        assert_eq!(titles("modified", true, false), ["Beta", "Alpha"]);
        assert_eq!(titles("title", false, false), ["Alpha", "Beta"]);
        assert_eq!(titles("title", true, false), ["Beta", "Alpha"]);
        // the app's own notes show only when asked for, and what it keeps for itself (the settings, the chat defaults) never
        put(&conn, "s", "@:/mine", crate::content_type::NOTE, &[]);
        let all = titles("title", false, true);
        assert_eq!(all, ["@:/mine", "Alpha", "Beta", "Common gotchas", "How to write a note", "How to write scheme"]);
        assert!(!all.contains(&"A chat".to_string()) && !all.contains(&"A quote".to_string()));
    }

    #[test]
    fn the_list_marks_system_notes_as_is_system_does() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        put(&conn, "a", "Alpha", crate::content_type::NOTE, &[]);
        put(&conn, "u", "Under", crate::content_type::NOTE, &[]);
        put(&conn, "s", "@:/mine", crate::content_type::NOTE, &[]);
        conn.execute(
            "INSERT INTO note_field (note_id, name, ord, value_type, value_text) VALUES ('u', 'coqui:system', 0, 'text', 'x')",
            [],
        )
        .unwrap();
        for n in list_in(&conn, "title", false, true, None).unwrap() {
            assert_eq!(n.system, crate::search::is_system(&conn, &n.id, &n.title).unwrap(), "{}", n.title);
        }
        assert!(list_in(&conn, "title", false, true, None).unwrap().iter().any(|n| n.id == "u" && n.system));
    }

    #[test]
    fn list_can_group_by_a_field_and_fields_in_excludes_internal() {
        let conn = crate::db::open_scratch().unwrap();
        put_fields(&conn, "a", "Alpha", crate::content_type::NOTE, &[], &[("status", "draft")]);
        put_fields(&conn, "b", "Beta", crate::content_type::NOTE, &[], &[("status", "done"), ("priority", "1")]);
        put_fields(&conn, "c", "Gamma", crate::content_type::NOTE, &[], &[]);
        let listed = list_in(&conn, "title", false, false, Some("status")).unwrap();
        let groups: Vec<(&str, Option<&str>)> = listed.iter().map(|n| (n.title.as_str(), n.group.as_deref())).collect();
        assert_eq!(groups, [("Alpha", Some("draft")), ("Beta", Some("done")), ("Gamma", None)]);
        assert_eq!(fields_in(&conn).unwrap(), vec!["priority", "status"]);
    }

    #[test]
    fn tag_tree_builds_recursive_hierarchy_and_stops_on_cycles() {
        let conn = crate::db::open_scratch().unwrap();
        put(&conn, "r1", "Recipes", crate::content_type::NOTE, &["Index"]);
        put(&conn, "s1", "Soups", crate::content_type::NOTE, &["Recipes"]);
        put(&conn, "s2", "Tomato Soup", crate::content_type::NOTE, &["Soups"]);
        // Cycle: Soups -> Tomato Soup -> Recipes (ancestor)
        put(&conn, "r1", "Recipes", crate::content_type::NOTE, &["Index", "Tomato Soup"]);
        let tree = tag_tree_in(&conn, "Index", false).unwrap();
        assert_eq!(tree.len(), 1);
        assert_eq!(tree[0].title, "Recipes");
        assert_eq!(tree[0].children.len(), 1);
        assert_eq!(tree[0].children[0].title, "Soups");
        assert_eq!(tree[0].children[0].children.len(), 1);
        assert_eq!(tree[0].children[0].children[0].title, "Tomato Soup");
        // Cycle back to Recipes is not expanded infinitely
        assert_eq!(tree[0].children[0].children[0].children.len(), 1);
        assert!(tree[0].children[0].children[0].children[0].children.is_empty());
        let tags = tags_in(&conn, false).unwrap();
        assert!(tags.iter().any(|t| t.tag == "Index" && t.count == 1));
    }

    #[test]
    fn a_locked_note_is_listed_and_found_as_locked() {
        let conn = crate::db::open_scratch().unwrap();
        put(&conn, "o", "Open diary", crate::content_type::NOTE, &[]);
        put(&conn, "l", "Locked diary", crate::content_type::NOTE, &[]);
        conn.execute("UPDATE notes SET content_type = ?1 WHERE id = 'l'", [crate::content_type::ENCRYPTED]).unwrap();
        let listed: Vec<(String, bool)> = list_in(&conn, "title", false, false, None).unwrap().into_iter().map(|n| (n.title, n.locked)).collect();
        assert_eq!(listed, [("Locked diary".to_string(), true), ("Open diary".to_string(), false)]);
        let found: Vec<(String, bool)> = crate::search::search_in(&conn, "diary", 10, false).unwrap().into_iter().map(|h| (h.title, h.locked)).collect();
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

//! What a page's scripts depend on, and keeping what is derived from them current.
//!
//! While a page is resolved, the vault records what its scripts read: the notes they
//! looked up by title, and the queries they ran. Saving a note then brings up to
//! date, in the same call, everything derived from scripts that the change could
//! touch: the page's own computed links (edges of kind `script`) and its dependency
//! rows, and those of every page whose scripts read what changed. A page that gains
//! or loses a computed link counts as changed in turn, so the change carries on to
//! whatever depends on that, once per note.
//!
//! Rendering is not stored: a page is built each time it is shown, so it is always
//! current. What is stored, and needs keeping current, is what other things read:
//! edges and the rows that say which pages to redo.

use std::collections::{BTreeSet, HashSet};

use rusqlite::{Connection, OptionalExtension};

use crate::query::Query;

/// The most pages one save will bring up to date, so a change cannot start a long chain.
const MAX_REFRESHES: usize = 100;

/// What one page's scripts read.
#[derive(Default, Debug, Clone)]
pub struct Deps {
    /// Titles looked up, found or not.
    pub titles: BTreeSet<String>,
    /// Queries run, as their conditions.
    pub queries: Vec<Query>,
    /// Note links the scripts' pages hold, as written.
    pub links: BTreeSet<String>,
    /// Whether any script ran. A page that ran none has no rows.
    pub scripts: bool,
}

impl Deps {
    /// Everything `other` read counts as read here too.
    pub fn merge(&mut self, other: &Deps) {
        self.titles.extend(other.titles.iter().cloned());
        for q in &other.queries {
            if !self.queries.contains(q) {
                self.queries.push(q.clone());
            }
        }
        self.links.extend(other.links.iter().cloned());
        self.scripts |= other.scripts;
    }

    pub fn query(&mut self, q: &Query) {
        let d = q.dependency();
        if !self.queries.contains(&d) {
            self.queries.push(d);
        }
    }
}

/// What a note is to the dependency rows at one moment: its title, and which of the
/// recorded queries it meets.
pub struct Touch {
    title: Option<String>,
    queries: BTreeSet<String>,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

fn key(q: &Query) -> String {
    serde_json::to_string(q).expect("a query is JSON")
}

pub fn touch(conn: &Connection, id: &str) -> Result<Touch, String> {
    let title: Option<String> = conn.query_row("SELECT title FROM notes WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(err)?;
    let mut queries = BTreeSet::new();
    let keys: Vec<String> = conn
        .prepare("SELECT DISTINCT key FROM note_dep WHERE kind = 'query'")
        .map_err(err)?
        .query_map([], |r| r.get(0))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    for k in keys {
        let Ok(q) = serde_json::from_str::<Query>(&k) else { continue };
        crate::query::ready(conn, &q)?;
        let (sql, params) = crate::query::compile_member(&q, id);
        if conn.query_row(&sql, rusqlite::params_from_iter(params), |_| Ok(())).optional().map_err(err)?.is_some() {
            queries.insert(k);
        }
    }
    Ok(Touch { title: title.filter(|t| !t.is_empty()), queries })
}

/// The notes whose scripts read any of these: a title looked up, or a query one of them meets.
fn dependents(conn: &Connection, touches: &[&Touch]) -> Result<Vec<String>, String> {
    let mut out: BTreeSet<String> = BTreeSet::new();
    let mut stmt = conn.prepare("SELECT src_id FROM note_dep WHERE kind = ?1 AND key = ?2").map_err(err)?;
    for t in touches {
        let titles = t.title.iter().map(|x| ("title", x));
        let queries = t.queries.iter().map(|x| ("query", x));
        for (kind, k) in titles.chain(queries) {
            for src in stmt.query_map([kind, k.as_str()], |r| r.get::<_, String>(0)).map_err(err)? {
                out.insert(src.map_err(err)?);
            }
        }
    }
    Ok(out.into_iter().collect())
}

/// Replace this note's dependency rows and computed links. Says whether the links changed.
fn store(conn: &Connection, id: &str, deps: &Deps) -> Result<bool, String> {
    conn.execute("DELETE FROM note_dep WHERE src_id = ?1", [id]).map_err(err)?;
    if deps.scripts {
        for t in &deps.titles {
            conn.execute("INSERT OR IGNORE INTO note_dep (src_id, kind, key) VALUES (?1, 'title', ?2)", [id, t]).map_err(err)?;
        }
        for q in &deps.queries {
            conn.execute("INSERT OR IGNORE INTO note_dep (src_id, kind, key) VALUES (?1, 'query', ?2)", [id, &key(q)]).map_err(err)?;
        }
    }

    let old: Vec<(String, Option<String>)> = conn
        .prepare("SELECT written, dst_id FROM note_edge WHERE src_id = ?1 AND kind = 'script' ORDER BY ord")
        .map_err(err)?
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    let mut new: Vec<(String, Option<String>)> = Vec::new();
    if deps.scripts {
        for target in &deps.links {
            let dst: Option<String> =
                conn.query_row("SELECT id FROM notes WHERE title = ?1", [target], |r| r.get(0)).optional().map_err(err)?;
            new.push((target.clone(), dst));
        }
    }
    if old == new {
        return Ok(false);
    }
    conn.execute("DELETE FROM note_edge WHERE src_id = ?1 AND kind = 'script'", [id]).map_err(err)?;
    for (ord, (written, dst)) in new.iter().enumerate() {
        conn.execute(
            "INSERT INTO note_edge (src_id, dst_id, kind, ord, written) VALUES (?1, ?2, 'script', ?3, ?4)",
            rusqlite::params![id, dst, ord as i64, written],
        )
        .map_err(err)?;
    }
    Ok(true)
}

/// Build this note's page, running its scripts, and store what they read and the links
/// they made. Says whether the computed links changed.
pub fn refresh_note(conn: &Connection, id: &str) -> Result<bool, String> {
    let row: Option<(String, String)> = conn
        .query_row("SELECT content, content_type FROM notes WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(err)?;
    let Some((content, content_type)) = row else { return Ok(false) };
    let vault = crate::note::ConnVault::new(conn);
    let mut tree = crate::content_type::page(&content, &content_type);
    // the note being resolved counts as already included, as when it is shown
    let mut stack = crate::markup::root_stack(Some(id));
    crate::markup::resolve(&mut tree, &vault, Some(id), &mut stack);
    let deps = vault.deps.into_inner();
    store(conn, id, &deps)
}

/// After the note `id` was written (`before` is what it was just before): bring up to
/// date this note and, one by one, every note whose scripts depend on what changed.
pub fn refresh_after_write(conn: &Connection, id: &str, before: Touch) -> Result<(), String> {
    // nothing runs in safe mode, so nothing new is known of what scripts read: what was recorded is kept
    if crate::db::safe_mode(conn) {
        return Ok(());
    }
    let mut done: HashSet<String> = HashSet::new();
    done.insert(id.to_string());
    refresh_note(conn, id)?;
    let after = touch(conn, id)?;
    let mut pending = dependents(conn, &[&before, &after])?;
    while let Some(next) = pending.pop() {
        if done.len() > MAX_REFRESHES {
            eprintln!("stopped refreshing after {MAX_REFRESHES} notes");
            break;
        }
        if !done.insert(next.clone()) {
            continue;
        }
        let was = touch(conn, &next)?;
        if refresh_note(conn, &next)? {
            // its computed links changed, which queries about links can see
            let now = touch(conn, &next)?;
            pending.extend(dependents(conn, &[&was, &now])?);
        }
    }
    Ok(())
}

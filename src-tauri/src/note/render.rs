use rusqlite::Connection;
use tauri::State;

use super::{no_vault, NoteIn};
use crate::vault::AppState;

/// The vault, as a page sees it while it is resolved.
pub struct ConnVault<'a> {
    pub conn: &'a Connection,
    /// What the page being resolved has read, for the dependency table.
    pub deps: std::cell::RefCell<crate::deps::Deps>,
    /// Pages of included notes kept from earlier builds, when there is a cache to keep them in.
    pages: Option<&'a crate::pages::PageCache>,
    /// Global script declarations, loaded once per `ConnVault` and backed by `GLOBAL_CACHE`.
    global: std::cell::OnceCell<std::sync::Arc<crate::script::GlobalScripts>>,
    /// When true, scripts do not run.
    safe_mode: bool,
}

impl<'a> ConnVault<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        ConnVault { conn, deps: Default::default(), pages: None, global: std::cell::OnceCell::new(), safe_mode: false }
    }

    pub fn with_pages(conn: &'a Connection, pages: &'a crate::pages::PageCache) -> Self {
        ConnVault { conn, deps: Default::default(), pages: Some(pages), global: std::cell::OnceCell::new(), safe_mode: false }
    }

    pub fn with_safe_mode(mut self, safe_mode: bool) -> Self {
        self.safe_mode = safe_mode;
        self
    }
}

impl crate::markup::Vault for ConnVault<'_> {
    fn load(&self, title: &str) -> Option<crate::markup::Loaded> {
        self.deps.borrow_mut().titles.insert(title.to_string());
        self.conn
            .query_row("SELECT id, content, content_type FROM notes WHERE title = ?1", [title], |r| {
                Ok(crate::markup::Loaded { id: r.get(0)?, content: r.get(1)?, content_type: r.get(2)? })
            })
            .ok()
    }

    fn note_data(&self, id: &str) -> Option<crate::script::NoteData> {
        self.notes_by_id(&[id.to_string()]).ok()?.pop()
    }

    fn kept_page(&self, id: &str, content: &str) -> Option<crate::node::Node> {
        let (page, reads) = self.pages?.get(self.conn, id, content)?;
        self.deps.borrow_mut().merge(&reads);
        Some(page)
    }

    fn keep_page(&self, id: &str, content: &str, page: &crate::node::Node, reads: crate::deps::Deps) {
        if let Some(pages) = self.pages {
            pages.put(self.conn, id, content, page, reads);
        }
    }

    fn reads_of(&self, build: &mut dyn FnMut()) -> crate::deps::Deps {
        let outer = std::mem::take(&mut *self.deps.borrow_mut());
        build();
        let mine = std::mem::replace(&mut *self.deps.borrow_mut(), outer);
        self.deps.borrow_mut().merge(&mine);
        mine
    }

    fn script_ran(&self, links: &[String]) {
        let mut deps = self.deps.borrow_mut();
        deps.scripts = true;
        deps.links.extend(links.iter().cloned());
    }

    fn safe_mode(&self) -> bool {
        self.safe_mode
    }

    fn global_scripts(&self) -> std::sync::Arc<crate::script::GlobalScripts> {
        if self.safe_mode {
            return std::sync::Arc::default();
        }
        std::sync::Arc::clone(self.global.get_or_init(|| {
            let sql = "SELECT n.content, n.content_type
                       FROM notes n
                       JOIN note_field f ON f.note_id = n.id
                       WHERE f.name = 'coqui:global-script-decl'
                         AND ((f.value_type = 'boolean' AND f.value_bool = 1)
                           OR (f.value_type = 'text' AND lower(trim(f.value_text)) = 'true'))
                       ORDER BY n.title ASC, n.id ASC";
            let Ok(mut stmt) = self.conn.prepare(sql) else {
                return std::sync::Arc::default();
            };
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)));
            let mut sources = Vec::new();
            for row in rows.into_iter().flatten().flatten() {
                let (content, content_type) = row;
                if crate::content_type::is_markup(&content_type) {
                    let parsed = crate::markup::parse_full(&content);
                    crate::markup::script_sources(&parsed.tree, &mut sources);
                } else if content_type == crate::content_type::SCRIPT {
                    sources.push(content);
                }
            }
            crate::script::global_scripts_from_sources(sources)
        }))
    }

    fn edges(&self, note_id: &str, back: bool) -> Vec<crate::markup::Edge> {
        let sql = if back {
            "SELECT DISTINCT e.src_id, n.title FROM note_edge e JOIN notes n ON n.id = e.src_id
             WHERE e.dst_id = ?1 AND e.src_id <> ?1 ORDER BY n.title"
        } else {
            "SELECT e.dst_id, COALESCE(n.title, e.written) FROM note_edge e LEFT JOIN notes n ON n.id = e.dst_id
             WHERE e.src_id = ?1 AND COALESCE(e.dst_id, '') <> ?1 ORDER BY e.kind, e.ord"
        };
        let Ok(mut stmt) = self.conn.prepare(sql) else { return vec![] };
        let rows = stmt.query_map([note_id], |r| Ok(crate::markup::Edge { id: r.get(0)?, title: r.get(1)? }));
        let mut out: Vec<crate::markup::Edge> = Vec::new();
        for edge in rows.into_iter().flatten().flatten() {
            if !out.contains(&edge) {
                out.push(edge);
            }
        }
        out
    }

    fn select(&self, q: &crate::query::Query) -> Result<Vec<crate::script::NoteData>, String> {
        self.deps.borrow_mut().query(q);
        let (sql, params) = crate::query::compile(q);
        let mut stmt = self.conn.prepare(&sql).map_err(|e| e.to_string())?;
        let ids = stmt
            .query_map(rusqlite::params_from_iter(params), |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        self.notes_by_id(&ids)
    }

    fn value(&self, note_id: &str, prop: &str) -> Option<String> {
        match prop {
            "title" | "content" | "created" | "modified" | "id" | "content_type" => self
                .conn
                .query_row(&format!("SELECT {prop} FROM notes WHERE id = ?1"), [note_id], |r| r.get::<_, String>(0))
                .ok(),
            _ => {
                let name = prop.strip_prefix("fields.")?;
                self.conn
                    .query_row("SELECT value_text FROM note_field WHERE note_id = ?1 AND name = ?2", [note_id, name], |r| {
                        r.get::<_, Option<String>>(0)
                    })
                    .ok()
                    .flatten()
            }
        }
    }
}

impl ConnVault<'_> {
    /// These notes, whole, in the order of `ids`: three queries however many there are.
    fn notes_by_id(&self, ids: &[String]) -> Result<Vec<crate::script::NoteData>, String> {
        use crate::script::{NoteData, Val};
        use std::collections::HashMap;
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let err = |e: rusqlite::Error| e.to_string();
        let json = serde_json::to_string(ids).map_err(|e| e.to_string())?;

        let mut notes: HashMap<String, NoteData> = HashMap::new();
        let mut stmt = self
            .conn
            .prepare("SELECT id, title, content, content_type, created, modified FROM notes WHERE id IN (SELECT value FROM json_each(?1))")
            .map_err(err)?;
        let rows = stmt
            .query_map([&json], |r| {
                Ok(NoteData {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    content: r.get(2)?,
                    content_type: r.get(3)?,
                    created: r.get(4)?,
                    modified: r.get(5)?,
                    tags: vec![],
                    fields: vec![],
                })
            })
            .map_err(err)?;
        for n in rows {
            let n = n.map_err(err)?;
            notes.insert(n.id.clone(), n);
        }

        let mut stmt = self
            .conn
            .prepare("SELECT note_id, tag FROM note_tag WHERE note_id IN (SELECT value FROM json_each(?1)) ORDER BY note_id, tag")
            .map_err(err)?;
        for row in stmt.query_map([&json], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(err)? {
            let (id, tag) = row.map_err(err)?;
            if let Some(n) = notes.get_mut(&id) {
                n.tags.push(tag);
            }
        }

        let mut stmt = self
            .conn
            .prepare(
                "SELECT note_id, name, value_type, value_text, value_num, value_bool, value_time_start, value_time_end \
                 FROM note_field WHERE note_id IN (SELECT value FROM json_each(?1)) ORDER BY note_id, name, ord",
            )
            .map_err(err)?;
        let rows = stmt
            .query_map([&json], |r| {
                let kind: String = r.get(2)?;
                let val = match kind.as_str() {
                    "number" => Val::Number(r.get::<_, Option<f64>>(4)?.unwrap_or(0.0)),
                    "boolean" => Val::Bool(r.get::<_, Option<i64>>(5)?.unwrap_or(0) != 0),
                    "time" => Val::Time {
                        start: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
                        end: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
                    },
                    _ => Val::Text(r.get::<_, Option<String>>(3)?.unwrap_or_default()),
                };
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, val))
            })
            .map_err(err)?;
        for row in rows {
            let (id, name, val) = row.map_err(err)?;
            let Some(n) = notes.get_mut(&id) else { continue };
            match n.fields.last_mut() {
                Some((last, vals)) if *last == name => vals.push(val),
                _ => n.fields.push((name, vec![val])),
            }
        }
        Ok(ids.iter().filter_map(|id| notes.remove(id)).collect())
    }
}

/// The fully rendered note, as HTML written by the renderer. A link to a note
/// that exists is a link; one to a note that does not is italic with a tooltip.
/// `note_id` is the note being shown, which is what `note` means to its inputs.
pub fn render_sync(session: &AppState, content: &str, content_type: Option<&str>, note_id: Option<&str>) -> String {
    let guard = session.session.lock().unwrap();
    render_page_with(
        guard.as_ref().map(|s| (&s.conn, &s.pages)),
        content,
        content_type.unwrap_or(crate::content_type::NOTE),
        note_id,
    )
}

#[tauri::command]
pub async fn render(state: State<'_, AppState>, content: String, content_type: Option<String>, note_id: Option<String>) -> Result<String, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().unwrap();
        let safe_mode = guard.as_ref().is_some_and(|s| s.safe_mode);
        render_page_with_safe(
            guard.as_ref().map(|s| (&s.conn, &s.pages)),
            &content,
            content_type.as_deref().unwrap_or(crate::content_type::NOTE),
            note_id.as_deref(),
            safe_mode,
        )
    })
    .await
    .map_err(|e| e.to_string())
}

pub const SIDEBAR_NOTES_TITLE: &str = "@:/ui/sidebar/notes";

/// Evaluate `@:/ui/sidebar/notes` if present, or default to `[All]`.
pub fn sidebar_tree_in(conn: &Connection) -> Result<Vec<crate::script::SidebarNode>, String> {
    use rusqlite::OptionalExtension;
    let id: Option<String> = conn
        .query_row("SELECT id FROM notes WHERE title = ?1", [SIDEBAR_NOTES_TITLE], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    let Some(id) = id else {
        return Ok(vec![crate::script::SidebarNode::All]);
    };
    let Some(note) = super::load_note(conn, &id)? else {
        return Ok(vec![crate::script::SidebarNode::All]);
    };
    crate::script::eval_sidebar_tree(&note.content, &ConnVault::new(conn), Some(&note.id))
}

#[tauri::command]
pub async fn sidebar_tree(state: State<'_, AppState>) -> Result<Vec<crate::script::SidebarNode>, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().unwrap();
        let s = guard.as_ref().ok_or_else(no_vault)?;
        if s.safe_mode {
            return Ok(vec![crate::script::SidebarNode::All]);
        }
        sidebar_tree_in(&s.conn)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// What one input of the RANA prompt came to: the value Steel sees, as Steel writes it; the app commands it asked for
/// with `(coqui:command "name" args...)`, for the page to run in order; and how many writes are pending now.
#[derive(serde::Serialize)]
pub struct RanaResult {
    pub value: String,
    pub commands: Vec<(String, Vec<String>)>,
    pub pending: usize,
    /// The value was put at the end of the scratch note.
    pub output: bool,
}

/// One input of the RANA prompt, run by Steel in the dialect. `*self*` is `note`, the note on screen as it is shown
/// (unsaved text and all), or the empty scratch note `@:/tmp/repl` when no note is on screen. The prompt reads the drafts
/// it has written; what it writes is queued, all of the input or none of it, and applied by `:w`.
/// Each input has an engine of its own, so a name defined in one is not there in the next.
#[tauri::command]
pub async fn rana_eval(state: State<'_, AppState>, source: String, note: Option<NoteIn>) -> Result<RanaResult, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut guard = session.lock().unwrap();
        let on_screen = note.as_ref().map(crate::repl::on_screen);
        let Some(s) = guard.as_mut() else {
            let vault = crate::repl::ReplVault::new(&crate::markup::NoVault, on_screen, None);
            let scope = vault.scope();
            let out = crate::script::inspect(&source, &vault, Some(&scope))?;
            if !out.edits.is_empty() {
                return Err(no_vault());
            }
            return Ok(RanaResult { value: out.value, commands: out.commands, pending: 0, output: false });
        };
        let out = {
            let conn_vault = ConnVault::with_pages(&s.conn, &s.pages);
            // with no note on screen, `*self*` is the scratch note as the session holds it
            let vault = crate::repl::ReplVault::new(&conn_vault, on_screen, Some(&s.events)).with_tmp(&s.tmp, note.is_none());
            let scope = vault.scope();
            crate::script::inspect(&source, &vault, Some(&scope))?
        };
        let pending = s.events.enqueue_in(&s.conn, out.edits, note.as_ref(), &s.tmp)?;
        // what the input came to goes to the end of the scratch note, which the page shows under the note on screen
        let output = !out.note.is_empty() && crate::repl::append_output(&mut s.tmp, &out.note);
        if output {
            s.events.tmp_gained(&s.tmp, &out.note);
        }
        Ok(RanaResult { value: out.value, commands: out.commands, pending, output })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The page for `content` of the given type: parse, resolve inclusions and inputs, mark which links resolve.
pub fn render_page(conn: Option<&Connection>, content: &str, content_type: &str, note_id: Option<&str>) -> String {
    // a cache of its own, so a page built once is not kept past the call
    let pages = crate::pages::PageCache::default();
    render_page_with(conn.map(|c| (c, &pages)), content, content_type, note_id)
}

/// As `render_page`, keeping the pages of included notes in `pages` while the vault does not change.
pub fn render_page_with(vault: Option<(&Connection, &crate::pages::PageCache)>, content: &str, content_type: &str, note_id: Option<&str>) -> String {
    render_page_with_safe(vault, content, content_type, note_id, false)
}

pub fn render_page_with_safe(vault: Option<(&Connection, &crate::pages::PageCache)>, content: &str, content_type: &str, note_id: Option<&str>, safe_mode: bool) -> String {
    use crate::markup::{mark_links, resolve, NoVault, Vault};
    // an image kept in the vault is its picture
    if let (true, Some(id)) = (crate::content_type::is_media(content_type), note_id) {
        let img = crate::node::Node::el_attrs("img", vec![("src", crate::media::note_url(id)), ("alt", String::new())], vec![]);
        return crate::node::to_html(&crate::node::Node::el("p", vec![img]));
    }
    let tree = match vault {
        Some((conn, pages)) => {
            let vault = ConnVault::with_pages(conn, pages).with_safe_mode(safe_mode);
            let global = vault.global_scripts();
            let mut tree = crate::content_type::page_with_inline(content, content_type, &global.inline_tags);
            // the note being shown counts as already included, so it cannot include itself
            let mut stack: Vec<String> = note_id.and_then(|id| vault.value(id, "title")).filter(|t| !t.is_empty()).into_iter().collect();
            resolve(&mut tree, &vault, note_id, &mut stack);
            mark_links(&mut tree, &|t| matches!(super::resolve(conn, t), Ok(Some(_))));
            tree
        }
        None => {
            let mut tree = crate::content_type::page(content, content_type);
            resolve(&mut tree, &NoVault, None, &mut Vec::new());
            mark_links(&mut tree, &|_| false);
            tree
        }
    };
    crate::node::to_html(&tree)
}

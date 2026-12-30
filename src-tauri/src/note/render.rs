use rusqlite::Connection;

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
    /// The locked note whose own page this is, open. No other page has it, and what is drawn with it is not kept.
    opened: Option<super::NoteOut>,
}

impl<'a> ConnVault<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        ConnVault { conn, deps: Default::default(), pages: None, global: std::cell::OnceCell::new(), safe_mode: crate::db::safe_mode(conn), opened: None }
    }

    pub fn with_pages(conn: &'a Connection, pages: &'a crate::pages::PageCache) -> Self {
        ConnVault { conn, deps: Default::default(), pages: Some(pages), global: std::cell::OnceCell::new(), safe_mode: crate::db::safe_mode(conn), opened: None }
    }

    pub fn with_safe_mode(mut self, safe_mode: bool) -> Self {
        self.safe_mode |= safe_mode;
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

    fn sealed_image(&self, id: &str) -> bool {
        crate::locked::is_sealed_image(self.conn, id)
    }

    fn note_data(&self, id: &str) -> Option<crate::script::NoteData> {
        let opened = self.opened.as_ref().filter(|n| n.id == id);
        let mut data = self.notes_by_id(&[id.to_string()]).ok()?.pop().or_else(|| opened.map(|n| crate::script::NoteData {
            id: n.id.clone(), title: n.title.clone(), content: n.content.clone(), content_type: n.content_type.clone(),
            created: String::new(), modified: String::new(), tags: n.tags.clone(), fields: vec![],
        }))?;
        if let Some(open) = opened {
            data.title = open.title.clone();
            data.tags = open.tags.clone();
            data.content = open.content.clone();
            data.content_type = open.content_type.clone();
            data.fields = open.fields.iter().map(|f| (f.name.clone(), vec![field_val(&f.text)])).collect();
        }
        Some(data)
    }

    fn kept_page(&self, key: &str, content: &str) -> Option<crate::node::Node> {
        let (page, reads) = self.pages?.get(self.conn, key, content)?;
        self.deps.borrow_mut().merge(&reads);
        Some(page)
    }

    fn keep_page(&self, key: &str, content: &str, page: &crate::node::Node, reads: crate::deps::Deps) {
        if let Some(pages) = self.pages {
            pages.put(self.conn, key, content, page, reads);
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
                } else if content_type == crate::content_type::SCHEME {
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
        crate::query::ready(self.conn, q)?;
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
        if let Some(open) = self.opened.as_ref().filter(|n| n.id == note_id) {
            match prop {
                "content" => return Some(open.content.clone()),
                "content_type" => return Some(open.content_type.clone()),
                _ => {
                    if let Some(name) = prop.strip_prefix("fields.") {
                        return open.fields.iter().find(|f| f.name == name).map(|f| f.text.clone());
                    }
                }
            }
        }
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

    fn import_image(
        &self,
        title_hint: &str,
        mime_hint: Option<&str>,
        source_url: &str,
        page_url: Option<&str>,
        bytes: &[u8],
    ) -> Result<String, String> {
        crate::import::import_web_image_in(
            self.conn,
            title_hint,
            mime_hint,
            source_url,
            page_url,
            bytes,
            crate::import::MAX_IMAGE_BYTES,
        )
    }
}

fn field_val(text: &str) -> crate::script::Val {
    use crate::script::Val;
    match super::infer(text) {
        super::FieldValue::Number(n) => Val::Number(n),
        super::FieldValue::Boolean(b) => Val::Bool(b),
        super::FieldValue::Time { start, end, .. } => Val::Time { start, end },
        super::FieldValue::Text(t) => Val::Text(t),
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
            // as `load_note` has it: only a shipped note is a system note
            if name == crate::note::SYSTEM_FIELD && !crate::note::is_builtin_id(&id) {
                continue;
            }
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
    let guard = crate::vault::hold(&session.session);
    render_page_with(
        guard.as_ref().map(|s| (&s.conn, &s.pages)),
        content,
        content_type.unwrap_or(crate::content_type::NOTE),
        note_id,
    )
}

#[tauri::command]
pub async fn render(state: crate::session::VaultState, content: String, content_type: Option<String>, note_id: Option<String>, draft: Option<super::NoteIn>) -> Result<String, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = crate::vault::hold(&session);
        let _timed = guard.as_ref().map(|s| crate::perf::time(&s.conn, "render"));
        let safe_mode = guard.as_ref().is_some_and(|s| s.safe_mode);
        if let (Some(s), Some(draft)) = (guard.as_ref(), draft) {
            let note = super::NoteOut {
                id: draft.id, title: draft.title, content: content.clone(), content_type: draft.content_type,
                media: false, tags: draft.tags, fields: draft.fields.into_iter().map(|f| super::FieldOut::new(f.name, f.text)).collect(), revision: 0, lock: None, keyring: None,
            };
            return open_page(&s.conn, note, &content, content_type.as_deref().unwrap_or(crate::content_type::NOTE), safe_mode);
        }
        if let Some((s, open)) = guard.as_ref().and_then(|s| Some((s, s.open_note(note_id.as_deref()?)?))) {
            return open_page(&s.conn, open, &content, content_type.as_deref().unwrap_or(crate::content_type::NOTE), safe_mode);
        }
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

/// Where the block still being written at the end of `content` begins, for the editor's WYSIWYG mode (docs/How WYSIWYG mode works.rana):
/// the text before it is drawn as a page, the rest stays text. Nothing is run or kept.
#[tauri::command]
pub async fn open_block(state: crate::session::VaultState, content: String) -> Result<usize, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        use crate::markup::Vault;
        let guard = crate::vault::hold(&session);
        let global = guard.as_ref().map(|s| ConnVault::new(&s.conn).with_safe_mode(s.safe_mode).global_scripts());
        let inline = global.as_ref().map(|g| g.inline_tags.clone()).unwrap_or_default();
        crate::markup::open_block(&content, &inline)
    })
    .await
    .map_err(|e| e.to_string())
}

/// What the `@(...)`, `{{...}}`, tables, maths, code and tags at `parts` of `content` show, for the editor's live mode (docs/How WYSIWYG mode works.rana).
/// The ranges count as the editor does. One that is not there to the parser is null, and stays text.
#[tauri::command]
pub async fn live_parts(state: crate::session::VaultState, content: String, parts: Vec<(usize, usize)>, note_id: Option<String>) -> Result<Vec<Option<crate::markup::LivePart>>, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = crate::vault::hold(&session);
        let id = note_id.as_deref();
        let Some(s) = guard.as_ref() else {
            return crate::markup::live_parts(&content, &parts, &crate::markup::NoVault, None, &|_| false);
        };
        let opened = id.and_then(|id| s.open_note(id));
        // what is drawn with a locked note open is not kept
        let vault = match opened {
            Some(note) => ConnVault { opened: Some(note), ..ConnVault::new(&s.conn) },
            None => ConnVault::with_pages(&s.conn, &s.pages),
        }
        .with_safe_mode(s.safe_mode);
        crate::markup::live_parts(&content, &parts, &vault, id, &|t| matches!(super::resolve(&s.conn, t), Ok(Some(_))))
    })
    .await
    .map_err(|e| e.to_string())
}

/// The page of a locked note that is open. Nothing of it is kept.
fn open_page(conn: &Connection, note: super::NoteOut, content: &str, content_type: &str, safe_mode: bool) -> String {
    use crate::markup::Vault;
    let id = note.id.clone();
    // an image in a keyring, open: its picture, from the address that serves it only while the keyring is unlocked
    if crate::content_type::is_media(content_type) {
        let img = crate::node::Node::el_attrs("img", vec![("src", crate::media::sealed_url(&id)), ("alt", String::new())], vec![]);
        return crate::node::to_html(&crate::node::Node::el("p", vec![img]));
    }
    let vault = ConnVault { opened: Some(note), ..ConnVault::new(conn).with_safe_mode(safe_mode) };
    let global = vault.global_scripts();
    let mut tree = crate::content_type::page_with_inline(content, content_type, &global.inline_tags);
    let mut stack = crate::markup::root_stack(Some(&id));
    crate::markup::resolve(&mut tree, &vault, Some(&id), &mut stack);
    crate::markup::mark_links(&mut tree, &|t| matches!(super::resolve(conn, t), Ok(Some(_))));
    crate::node::to_html(&tree)
}

/// The page of a note with the global scripts it is given and not the vault's own, and the titles drawing it looked up.
pub fn page_and_titles(conn: &Connection, global: &std::sync::Arc<crate::script::GlobalScripts>, content: &str, content_type: &str, note_id: &str) -> (String, std::collections::BTreeSet<String>) {
    let vault = ConnVault::new(conn);
    let _ = vault.global.set(std::sync::Arc::clone(global));
    let mut tree = crate::content_type::page_with_inline(content, content_type, &global.inline_tags);
    let mut stack = crate::markup::root_stack(Some(note_id));
    crate::markup::resolve(&mut tree, &vault, Some(note_id), &mut stack);
    crate::markup::mark_links(&mut tree, &|t| matches!(super::resolve(conn, t), Ok(Some(_))));
    let titles = std::mem::take(&mut vault.deps.borrow_mut().titles);
    (crate::node::to_html(&tree), titles)
}

/// The page for `content` of the given type: parse, resolve inclusions and inputs, mark which links resolve.
#[cfg(test)]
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
    // each part is timed for Settings ▸ Vault ▸ Performance (perf.rs): each timer ends where it is dropped
    let tree = match vault {
        Some((conn, pages)) => {
            let vault = ConnVault::with_pages(conn, pages).with_safe_mode(safe_mode);
            let timed = crate::perf::time(conn, "render: globals");
            let global = vault.global_scripts();
            drop(timed);
            let timed = crate::perf::time(conn, "render: parse");
            let mut tree = if content_type == crate::content_type::REPL {
                // drawn in its session's environment: what the session defined is there for the log (docs/How to use the REPL.rana)
                let sourced = note_id.map(|id| crate::repl_note::page_source(conn, id, content));
                let content = sourced.as_deref().unwrap_or(content);
                // Keep the REPL note clean: route markup diagnostics to `@:/tmp/log/repl` instead of printing them in the page.
                let parsed = crate::markup::parse_full_with_inline(content, &global.inline_tags);
                if !parsed.errors.is_empty() {
                    crate::repl_note::log_repl_errors(conn, note_id, &parsed.errors);
                }
                parsed.tree
            } else {
                crate::content_type::page_with_inline(content, content_type, &global.inline_tags)
            };
            drop(timed);
            // the note being shown counts as already included, so it cannot include itself
            let mut stack = crate::markup::root_stack(note_id);
            let timed = crate::perf::time(conn, "render: scripts");
            resolve(&mut tree, &vault, note_id, &mut stack);
            drop(timed);
            let timed = crate::perf::time(conn, "render: links");
            mark_links(&mut tree, &|t| matches!(super::resolve(conn, t), Ok(Some(_))));
            drop(timed);
            let _timed = crate::perf::time(conn, "render: html");
            return crate::node::to_html(&tree);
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

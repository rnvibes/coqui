//! Notes: typed fields, saving, loading, and rendering.

use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::links::{is_external, rename_in_content, rename_in_field, scan_links, title_problem};

mod render;
pub use rana::fields::*;
pub use render::*;

/// What a note saved with no title is called: `Note`, then `Note/1`, `Note/2`, ... for the next ones.
pub const UNTITLED: &str = "Note";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldIn {
    pub name: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoteIn {
    pub id: String,
    pub title: String,
    pub content: String,
    /// A MIME type from `content_type::ALL`.
    #[serde(default = "default_type")]
    pub content_type: String,
    pub tags: Vec<String>,
    pub fields: Vec<FieldIn>,
}

fn default_type() -> String {
    crate::content_type::NOTE.to_string()
}

#[derive(Debug, Serialize)]
pub struct NoteOut {
    pub id: String,
    pub title: String,
    pub content: String,
    pub content_type: String,
    /// An image kept in the vault: it has no text to edit, and its page is the picture.
    pub media: bool,
    pub tags: Vec<String>,
    pub fields: Vec<FieldOut>,
    /// Which save this is, so that one made from it can tell whether the note has changed since (0: not in the vault).
    pub revision: i64,
    /// For a note locked with a password, or a keyring, `locked` or `open`.
    pub lock: Option<&'static str>,
    /// For a note in a keyring, the keyring's name.
    pub keyring: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct FieldOut {
    pub name: String,
    pub text: String,
    /// For a time of day: `floating`, or the name of the zone it is anchored to.
    pub when: Option<String>,
}

impl FieldOut {
    pub fn new(name: impl Into<String>, text: String) -> FieldOut {
        let when = when_of(&text);
        FieldOut { name: name.into(), text, when }
    }
}

#[derive(Debug, Serialize)]
pub struct Saved {
    pub revision: i64,
    pub modified: String,
    /// The title as saved: a note saved with none is given one (see `UNTITLED`).
    pub title: String,
    /// The text as saved: a rename can rewrite links to the note inside its own text.
    pub content: String,
    /// The fields as saved: a rename can rewrite links in their text too.
    pub fields: Vec<FieldOut>,
}

pub fn no_vault() -> String {
    "no vault is open".to_string()
}

/// The note a written link target means: an exact, case-sensitive title.
fn resolve(conn: &Connection, target: &str) -> Result<Option<String>, String> {
    conn.query_row("SELECT id FROM notes WHERE title = ?1", [target], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())
}

fn type_of(conn: &Connection, id: &str) -> Result<String, String> {
    conn.query_row("SELECT content_type FROM notes WHERE id = ?1", [id], |r| r.get(0)).map_err(|e| e.to_string())
}

/// Rebuild the link edges a note makes: from its text, when that is markup, and
/// from its fields, which are always markup. Links to URLs are not edges.
pub fn reindex_edges(conn: &Connection, src: &str, content: &str) -> Result<(), String> {
    conn.execute("DELETE FROM note_edge WHERE src_id = ?1 AND kind = 'link'", [src]).map_err(|e| e.to_string())?;
    let mut texts: Vec<String> = Vec::new();
    if crate::content_type::is_markup(&type_of(conn, src)?) {
        texts.push(content.to_string());
    }
    let fields: Vec<String> = conn
        .prepare("SELECT value_text FROM note_field WHERE note_id = ?1 ORDER BY name")
        .map_err(|e| e.to_string())?
        .query_map([src], |r| Ok(r.get::<_, Option<String>>(0)?.unwrap_or_default()))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    texts.extend(fields);
    let links = texts.iter().flat_map(|t| scan_links(t)).filter(|l| !is_external(&l.target));
    for (ord, link) in links.enumerate() {
        let dst = resolve(conn, &link.target)?;
        conn.execute(
            "INSERT INTO note_edge (src_id, dst_id, kind, ord, written) VALUES (?1, ?2, 'link', ?3, ?4)",
            rusqlite::params![src, dst, ord as i64, link.target],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Index the links of every note (for vaults that predate edges).
pub fn reindex_all(conn: &Connection) -> Result<(), String> {
    let notes: Vec<(String, String)> = conn
        .prepare("SELECT id, content FROM notes")
        .map_err(|e| e.to_string())?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    for (id, content) in notes {
        reindex_edges(conn, &id, &content)?;
    }
    Ok(())
}

/// Save a note in one transaction: the row, its tags, its fields and its links.
/// Each field keeps the text as typed in `value_text`, plus the typed columns.
///
/// Renaming a note rewrites, in the same transaction, every place that names it:
/// tags, and link tags in other notes' text. Those notes get a new revision but
/// keep their `modified` time. Links to a title nobody has yet are kept and start
/// resolving when a note takes that title.
/// One unit of work in the vault: a transaction, or a savepoint when a transaction is already open (so that a commit of
/// several notes can be one all-or-nothing change). Dropped without `commit`, it rolls back.
pub struct Scope<'a> {
    conn: &'a Connection,
    nested: bool,
    done: bool,
}

impl<'a> Scope<'a> {
    pub fn begin(conn: &'a Connection) -> Result<Self, String> {
        let nested = !conn.is_autocommit();
        conn.execute_batch(if nested { "SAVEPOINT scope" } else { "BEGIN" }).map_err(|e| e.to_string())?;
        Ok(Scope { conn, nested, done: false })
    }

    pub fn commit(mut self) -> Result<(), String> {
        self.done = true;
        self.conn.execute_batch(if self.nested { "RELEASE scope" } else { "COMMIT" }).map_err(|e| e.to_string())
    }
}

impl std::ops::Deref for Scope<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.conn
    }
}

impl Drop for Scope<'_> {
    fn drop(&mut self) {
        if !self.done {
            let _ = self.conn.execute_batch(if self.nested { "ROLLBACK TO scope; RELEASE scope" } else { "ROLLBACK" });
        }
    }
}

pub fn write_note(conn: &Connection, note: &NoteIn) -> Result<Saved, String> {
    if note.content_type == crate::content_type::NOTE_BEFORE {
        return write_note(conn, &NoteIn { content_type: crate::content_type::NOTE.into(), ..note.clone() });
    }
    for f in &note.fields {
        let name = f.name.trim();
        if name == SYSTEM_FIELD && !is_builtin_id(&note.id) {
            return Err(format!("`{SYSTEM_FIELD}` is set by the app on its own notes; name your own field with a prefix, such as book.system"));
        }
        if RESERVED.contains(&name) {
            return Err(format!(
                "`{name}` is a built-in note property; name your own field with a prefix, such as book.{name}"
            ));
        }
    }
    // an image note keeps its type and its bytes: a text note cannot be made into one by saving, and one cannot be turned into text
    let stored: Option<(String, bool)> = conn
        .query_row("SELECT content_type, data IS NOT NULL FROM notes WHERE id = ?1", [&note.id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(|e| e.to_string())?;
    let has_data = stored.as_ref().is_some_and(|(_, d)| *d);
    if crate::content_type::is_media(&note.content_type) {
        if !has_data || stored.as_ref().is_some_and(|(t, _)| *t != note.content_type) {
            return Err("an image note's type can't be set or changed by saving".into());
        }
    } else if note.content_type == crate::content_type::ENCRYPTED || stored.as_ref().is_some_and(|(t, _)| t == crate::content_type::ENCRYPTED) {
        // a locked note has no text, and only `locked.rs` makes one or an ordinary note of one
        if !stored.as_ref().is_some_and(|(t, d)| *d && *t == note.content_type) || !note.content.is_empty() {
            return Err(crate::locked::LOCKED.into());
        }
    } else if note.content_type == crate::content_type::KEYRING || stored.as_ref().is_some_and(|(t, _)| t == crate::content_type::KEYRING) {
        // a keyring holds its key in `data`: only `locked.rs` makes one, and saving keeps it one
        if !stored.as_ref().is_some_and(|(t, d)| *d && *t == note.content_type) {
            return Err(crate::locked::KEYRING_MADE.into());
        }
        crate::locked::may_rename_keyring(conn, &note.id, &note.title)?;
    } else if has_data {
        return Err("an image note can't be turned into text".into());
    } else if !crate::content_type::known(&note.content_type) {
        return Err(format!("`{}` is not a content type this app can show", note.content_type));
    }
    // a note tagged with a keyring's name is one of its members, which is locked: only its page makes one (`locked.rs`)
    if note.content_type != crate::content_type::ENCRYPTED {
        if let Some(ring) = crate::locked::keyring_in(conn, &note.tags)? {
            return Err(format!("a note tagged \"{ring}\" is locked with that keyring: add the tag on the note's page, with the keyring unlocked"));
        }
    }
    // a note with no title is given one, `Note`, `Note/1`, `Note/2`, ..., so that every note can be named. A note that has a
    // title keeps it: blanking it is not a rename (and would rewrite every link to the note), it is refused
    let generated;
    let title = if note.title.trim().is_empty() {
        let has: Option<String> = conn
            .query_row("SELECT title FROM notes WHERE id = ?1", [&note.id], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?
            .filter(|t: &String| !t.is_empty());
        if let Some(has) = has {
            return Err(format!("a note needs a title: \"{has}\" cannot be left blank (give it another name, or leave it as it is)"));
        }
        generated = crate::template::unique_title(conn, UNTITLED)?;
        generated.as_str()
    } else {
        note.title.trim()
    };
    if let Some(problem) = title_problem(title) {
        return Err(problem);
    }
    if !title.is_empty() {
        let clash: Option<String> = conn
            .query_row("SELECT id FROM notes WHERE title = ?1 AND id <> ?2", rusqlite::params![title, note.id], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        if clash.is_some() {
            return Err(format!("a note titled \"{title}\" already exists"));
        }
    }
    let tx = Scope::begin(conn)?;
    let now = Timestamp::now().to_string();
    let old_title: Option<String> = tx
        .query_row("SELECT title FROM notes WHERE id = ?1", [&note.id], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    // the title this note is leaving, if it has one and is changing it
    let renamed_from = old_title.filter(|o| !o.is_empty() && o != title);
    // ...and, when it moves to a real title, the one to rewrite references to
    let renaming = renamed_from.as_ref().filter(|_| !title.is_empty());

    // a link from the note's own text follows the rename
    let content = match renaming {
        _ if has_data => String::new(), // an image has no text
        Some(old) => rename_in_content(&note.content, &note.content_type, old, title),
        _ => note.content.clone(),
    };

    tx.execute(
        "INSERT INTO notes (id, revision, title, content, content_type, created, modified)
         VALUES (?1, 1, ?2, ?3, ?5, ?4, ?4)
         ON CONFLICT(id) DO UPDATE SET revision = revision + 1, title = ?2, content = ?3, content_type = ?5, modified = ?4",
        rusqlite::params![note.id, title, content, now, note.content_type],
    )
    .map_err(|e| e.to_string())?;

    // A tag is the title of a note. Renaming a note renames it wherever it is used as a tag
    // (case-sensitive, like titles). A note already carrying the new title just drops the old tag.
    if let Some(old) = renaming {
        tx.execute("UPDATE OR IGNORE note_tag SET tag = ?1 WHERE tag = ?2", [title, old.as_str()])
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM note_tag WHERE tag = ?1", [old]).map_err(|e| e.to_string())?;
    }

    tx.execute("DELETE FROM note_tag WHERE note_id = ?1", [&note.id]).map_err(|e| e.to_string())?;
    for tag in note.tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
        tx.execute("INSERT OR IGNORE INTO note_tag (note_id, tag) VALUES (?1, ?2)", [&note.id, tag])
            .map_err(|e| e.to_string())?;
    }

    tx.execute("DELETE FROM note_field WHERE note_id = ?1", [&note.id]).map_err(|e| e.to_string())?;
    let mut saved_fields: Vec<FieldOut> = Vec::new();
    for f in note.fields.iter().filter(|f| !f.name.trim().is_empty()) {
        let name = f.name.trim();
        // a link in the note's own fields follows the rename too
        let text = match renaming {
            Some(old) => rename_in_field(&f.text, old, title),
            None => f.text.clone(),
        };
        let text = crate::model_note::straight(&text).into_owned();
        let (kind, num, boolean, time) = match infer(&text) {
            FieldValue::Text(_) => ("text", None, None, None),
            FieldValue::Number(n) => ("number", Some(n), None, None),
            FieldValue::Boolean(b) => ("boolean", None, Some(b as i64), None),
            FieldValue::Time { start, end, zone, wall_start, wall_end } => ("time", None, None, Some((start, end, zone, wall_start, wall_end))),
        };
        let (start, end, zone, wall_start, wall_end) = match time {
            Some((a, b, c, d, e)) => (Some(a), Some(b), c, Some(d), Some(e)),
            None => (None, None, None, None, None),
        };
        tx.execute(
            "INSERT OR REPLACE INTO note_field
             (note_id, name, ord, value_type, value_text, value_num, value_bool, value_time_start, value_time_end, value_zone, value_wall_start, value_wall_end)
             VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            rusqlite::params![note.id, name, kind, text, num, boolean, start, end, zone, wall_start, wall_end],
        )
        .map_err(|e| e.to_string())?;
        match saved_fields.iter_mut().find(|x| x.name == name) {
            Some(existing) => *existing = FieldOut::new(name, text),
            None => saved_fields.push(FieldOut::new(name, text)),
        }
    }

    // links: rewrite the other notes that name the old title, in the same transaction
    if let Some(old) = renaming {
        let sources: Vec<String> = tx
            .prepare(
                "SELECT src_id FROM note_edge WHERE dst_id = ?1 AND kind = 'link' AND src_id <> ?1
                 UNION SELECT id FROM notes WHERE instr(content, ?2) AND id <> ?1
                 UNION SELECT note_id FROM note_field WHERE instr(value_text, ?2) AND note_id <> ?1",
            )
            .map_err(|e| e.to_string())?
            // the links are known; a title in Scheme is a string in the text
            .query_map([&note.id, &format!("\"{}\"", crate::scheme_refs::written(old))], |r| r.get(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        for src in sources {
            let (text, ty): (String, String) = tx
                .query_row("SELECT content, content_type FROM notes WHERE id = ?1", [&src], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?;
            let rewritten = rename_in_content(&text, &ty, old, title);
            let mut changed = rewritten != text;
            if changed {
                tx.execute("UPDATE notes SET content = ?1 WHERE id = ?2", [&rewritten, &src]).map_err(|e| e.to_string())?;
            }
            // deep rename: links in the fields of the notes that point here follow it as well
            let fields: Vec<(String, String)> = tx
                .prepare("SELECT name, value_text FROM note_field WHERE note_id = ?1")
                .map_err(|e| e.to_string())?
                .query_map([&src], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())))
                .map_err(|e| e.to_string())?
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?;
            for (name, value) in fields {
                let new = rename_in_field(&value, old, title);
                if new != value {
                    tx.execute("UPDATE note_field SET value_text = ?1 WHERE note_id = ?2 AND name = ?3", [&new, &src, &name])
                        .map_err(|e| e.to_string())?;
                    changed = true;
                }
            }
            if changed {
                tx.execute("UPDATE notes SET revision = revision + 1 WHERE id = ?1", [&src]).map_err(|e| e.to_string())?;
            }
            reindex_edges(&tx, &src, &rewritten)?;
        }
        // referential update for `icon` fields naming the renamed note
        let icon_notes: Vec<String> = tx
            .prepare("SELECT DISTINCT note_id FROM note_field WHERE name = 'icon' AND value_text = ?1")
            .map_err(|e| e.to_string())?
            .query_map([old], |r| r.get(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        if !icon_notes.is_empty() {
            tx.execute("UPDATE note_field SET value_text = ?1 WHERE name = 'icon' AND value_text = ?2", [title, old])
                .map_err(|e| e.to_string())?;
            for id in icon_notes {
                tx.execute("UPDATE notes SET revision = revision + 1 WHERE id = ?1", [&id]).map_err(|e| e.to_string())?;
            }
        }
        // a chat that asks a model names the model's note
        if note.fields.iter().any(|f| f.name.trim() == crate::model_note::FIELD_FILE && !f.text.trim().is_empty()) {
            crate::model_note::rename(&tx, old, title)?;
        }
    } else if renamed_from.is_some() {
        // the title was blanked: links to it keep their text and dangle
        tx.execute("UPDATE note_edge SET dst_id = NULL WHERE dst_id = ?1", [&note.id]).map_err(|e| e.to_string())?;
    }
    reindex_edges(&tx, &note.id, &content)?;
    if !title.is_empty() {
        // links that were waiting for a note with this title
        tx.execute(
            "UPDATE note_edge SET dst_id = ?1 WHERE kind IN ('link', 'script') AND dst_id IS NULL AND written = ?2",
            [&note.id, title],
        )
        .map_err(|e| e.to_string())?;
    }

    let revision: i64 = tx
        .query_row("SELECT revision FROM notes WHERE id = ?1", [&note.id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(Saved { revision, modified: now, title: title.to_string(), content, fields: saved_fields })
}

/// The formatter: the pipes of the tables written at the top of the note are lined up, and the symbols (`lambda` and `λ`,
/// `<=` and `≤`, ...) in the code of every `<script>` are toggled: any plain word left makes them all symbols, and with
/// none left they all go back to words. Prose, strings and comments are never touched, so the text a script shows, and
/// what it means, stay as they were.
pub fn format_note(content: &str, content_type: &str) -> String {
    if !crate::content_type::is_markup(content_type) {
        return content.to_string();
    }
    let parsed = crate::markup::parse_full(content);
    let plain = parsed.scripts.iter().any(|r| crate::dialect::has_plain(&content[r.clone()]));
    let mut changes: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for r in parsed.scripts {
        let body = &content[r.clone()];
        changes.push((r, if plain { crate::dialect::prettify(body) } else { crate::dialect::unprettify(body) }));
    }
    for r in parsed.tables {
        changes.push((r.clone(), crate::markup::align_table(&content[r])));
    }
    changes.sort_by_key(|c| std::cmp::Reverse(c.0.start));
    let mut out = content.to_string();
    for (r, new) in changes {
        out.replace_range(r, &new);
    }
    out
}

#[tauri::command]
pub fn prettify(content: String, content_type: String) -> String {
    format_note(&content, &content_type)
}

/// `write_note`, then bring up to date what is derived from scripts: this note's own,
/// and those of every note whose scripts depend on what changed. The save is already
/// made, so a failure here is reported and never undoes or fails it.
pub fn write_note_refreshing(conn: &Connection, note: &NoteIn) -> Result<Saved, String> {
    let before = crate::deps::touch(conn, &note.id).ok();
    let saved = write_note(conn, note)?;
    if let Some(before) = before {
        if let Err(e) = crate::deps::refresh_after_write(conn, &note.id, before) {
            eprintln!("could not refresh what depends on a note: {e}");
        }
    }
    Ok(saved)
}

/// What a save is told when the note is not the one it was made from. The page knows it by this text (ui/note.js).
pub const CHANGED_SINCE: &str = "this note was changed since it was opened";

/// Refuse a save made from revision `base` of a note that has another by now. A note that is gone is made again.
pub fn unchanged_since(conn: &Connection, id: &str, base: i64) -> Result<(), String> {
    let now: Option<i64> = conn
        .query_row("SELECT revision FROM notes WHERE id = ?1", [id], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    match now {
        Some(now) if now != base => Err(CHANGED_SINCE.into()),
        _ => Ok(()),
    }
}

/// `base`: the revision the page's note was read at; without it, the save is made over whatever is there.
#[tauri::command]
pub async fn save_note(state: crate::session::VaultState, note: NoteIn, base: Option<i64>) -> Result<Saved, String> {
    let session = state.session.clone();
    let refresh_session = session.clone();
    let note_id = note.id.clone();
    let (saved, before) = tauri::async_runtime::spawn_blocking(move || {
        let guard = crate::vault::hold(&session);
        let s = guard.as_ref().ok_or_else(no_vault)?;
        let _timed = crate::perf::time(&s.conn, "save");
        refuse_apps_own(&s.conn, &note.id)?;
        if let Some(base) = base {
            unchanged_since(&s.conn, &note.id, base)?;
        }
        let before = crate::deps::touch(&s.conn, &note.id).ok();
        let saved = s.save(&note)?;
        Ok::<_, String>((saved, before))
    })
    .await
    .map_err(|e| e.to_string())??;
    if let Some(before) = before {
        tauri::async_runtime::spawn_blocking(move || {
            let guard = crate::vault::hold(&refresh_session);
            if let Some(s) = guard.as_ref() {
                if let Err(e) = crate::deps::refresh_after_write(&s.conn, &note_id, before) {
                    eprintln!("could not refresh what depends on a note: {e}");
                }
            }
        });
    }
    Ok(saved)
}

pub fn load_note(conn: &Connection, id: &str) -> Result<Option<NoteOut>, String> {
    let row = conn.query_row("SELECT title, content, content_type, revision FROM notes WHERE id = ?1", [id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?))
    });
    let (title, content, content_type, revision) = match row {
        Ok(v) => v,
        Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let mut stmt = conn.prepare("SELECT tag FROM note_tag WHERE note_id = ?1 ORDER BY tag").map_err(|e| e.to_string())?;
    let tags = stmt
        .query_map([id], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare("SELECT name, value_text FROM note_field WHERE note_id = ?1 ORDER BY name")
        .map_err(|e| e.to_string())?;
    let fields = stmt
        .query_map([id], |r| Ok(FieldOut::new(r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    // the app knows its own system notes: anyone else's claim to be one is dropped
    let fields = fields.into_iter().filter(|f| is_builtin_id(id) || f.name != SYSTEM_FIELD).collect::<Vec<_>>();
    let media = crate::content_type::is_media(&content_type);
    let lock = (content_type == crate::content_type::ENCRYPTED).then_some("locked");
    Ok(Some(NoteOut { id: id.to_string(), title, content, content_type, media, tags, fields, revision, lock, keyring: None }))
}

/// `note.clone`: a new note with the content, type, tags and fields of `src`, every field included, so that a note's
/// `coqui:permissions` are the clone's too. It has an id of its own and the title it is given, which no other note may
/// have. The source is not touched, and nothing of the new note is linked to it.
pub fn clone_note(conn: &Connection, src: &str, title: &str) -> Result<String, String> {
    let from = load_note(conn, src)?.ok_or_else(|| "there is no note to clone".to_string())?;
    if from.media {
        return Err("an image note cannot be cloned".into());
    }
    if from.lock.is_some() {
        return Err("a locked note cannot be cloned".into());
    }
    if title.trim().is_empty() {
        return Err("a clone needs a title".into());
    }
    let note = NoteIn {
        id: uuid::Uuid::new_v4().to_string(),
        title: title.to_string(),
        content: from.content,
        content_type: from.content_type,
        tags: from.tags,
        fields: from.fields.into_iter().filter(|f| f.name != SYSTEM_FIELD).map(|f| FieldIn { name: f.name, text: f.text }).collect(),
    };
    write_note_refreshing(conn, &note)?;
    Ok(note.id)
}

#[tauri::command(async)]
/// The id of the clone.
pub fn clone_note_command(state: crate::session::VaultState, id: String, title: String) -> Result<String, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(no_vault)?;
    clone_note(&session.conn, &id, &title)
}

#[tauri::command(async)]
pub fn get_note(state: crate::session::VaultState, id: String) -> Result<Option<NoteOut>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(no_vault)?;
    let _timed = crate::perf::time(&session.conn, "get note");
    session.note(&id)
}

#[derive(Debug, Serialize)]
pub struct NoteRef {
    pub id: String,
    pub title: String,
    /// What to call the note in a list: its title, or a stand-in for a note with none.
    pub label: String,
    /// An image kept in the vault.
    pub media: bool,
    /// The id of the image note named by this note's `icon` field, if it exists and is an image.
    pub icon: Option<String>,
    /// Locked with a password of its own: a list blurs its title until pointed at.
    pub locked: bool,
}

/// How a note is named where it has no title to show: used for the sidebar and for tags that point back.
#[tauri::command]
pub fn note_label(id: String, title: String) -> String {
    label_of(&id, &title)
}

pub(crate) fn label_of(id: &str, title: &str) -> String {
    let title = title.trim();
    if title.is_empty() {
        format!("Untitled ({})", id.chars().take(8).collect::<String>())
    } else {
        title.to_string()
    }
}


fn display_label(id: &str, title: &str, custom_label: Option<&str>) -> String {
    if let Some(custom) = custom_label.map(str::trim).filter(|s| !s.is_empty()) {
        custom.to_string()
    } else {
        label_of(id, title)
    }
}

/// Every note, titled/labeled ones first by display label (ignoring case), untitled ones last.
pub fn list_notes_in(conn: &Connection) -> Result<Vec<NoteRef>, String> {
    conn.prepare(
        "SELECT n.id, n.title, n.content_type, f.value_text, t.id, t.content_type, lbl.value_text, si.value_text, \
                EXISTS (SELECT 1 FROM note_field k WHERE k.note_id = n.id AND k.name = 'coqui:kind' AND trim(k.value_text) = 'component') \
         FROM notes n \
         LEFT JOIN (SELECT note_id, value_text FROM note_field WHERE name = 'icon' GROUP BY note_id) f ON f.note_id = n.id \
         LEFT JOIN notes t ON t.title = f.value_text AND f.value_text != '' \
         LEFT JOIN (SELECT note_id, value_text FROM note_field WHERE name = 'label' GROUP BY note_id) lbl ON lbl.note_id = n.id \
         LEFT JOIN (SELECT note_id, value_text FROM note_field WHERE name = 'coqui:system-icon' GROUP BY note_id) si ON si.note_id = n.id \
         ORDER BY COALESCE(NULLIF(trim(lbl.value_text), ''), n.title) = '', \
                  lower(COALESCE(NULLIF(trim(lbl.value_text), ''), n.title)), n.title, n.id",
    )
    .map_err(|e| e.to_string())?
    .query_map([], |r| {
        let (id, title, ty): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        // a system note (a shipped one, by id) takes its icon from `coqui:system-icon`; everyone else from `icon`
        let system_icon: Option<String> = r.get(7)?;
        let raw_icon: Option<String> = if id.starts_with("builtin:") && system_icon.is_some() { system_icon } else { r.get(3)? };
        let custom_label: Option<String> = r.get(6)?;
        // a component note is a piece of the interface, marked so in every list; its own `icon` is the icon of what it draws
        let component: bool = r.get(8)?;
        let icon = if component {
            Some("icon:puzzle-piece".to_string())
        } else if ty == crate::content_type::KEYRING {
            // a keyring is marked so in every list (design/KEYRING.design.md)
            Some("icon:keyhole".to_string())
        } else if let Some(name) = raw_icon.as_deref().and_then(|v| v.trim().strip_prefix("icon:")) {
            let name = name.trim();
            if !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
                Some(format!("icon:{name}"))
            } else {
                None
            }
        } else {
            match (r.get::<_, Option<String>>(4)?, r.get::<_, Option<String>>(5)?) {
                (Some(target_id), Some(target_ty)) if crate::content_type::is_media(&target_ty) => Some(target_id),
                _ => None,
            }
        };
        Ok(NoteRef { label: display_label(&id, &title, custom_label.as_deref()), media: crate::content_type::is_media(&ty), locked: ty == crate::content_type::ENCRYPTED, id, title, icon })
    })
    .map_err(|e| e.to_string())?
    .collect::<Result<_, _>>()
    .map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn list_notes(state: crate::session::VaultState) -> Result<Vec<NoteRef>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(no_vault)?;
    let _timed = crate::perf::time(&session.conn, "list notes");
    // what the app keeps for itself (the settings, the chat defaults, the models) is not the page's to list
    let internal = crate::builtin::internal_ids(&session.conn)?;
    Ok(list_notes_in(&session.conn)?.into_iter().filter(|n| !internal.contains(&n.id)).collect())
}

/// A note another one is linked with, for the footer of a page.
#[derive(Debug, Serialize)]
pub struct LinkOut {
    /// The note, or none while no note has the title the link names.
    pub id: Option<String>,
    pub title: String,
}

/// What a note's footer shows beyond what the note carries: when it was made and last saved, what it links to, and what links to it.
#[derive(Debug, Serialize)]
pub struct NoteMeta {
    pub created: String,
    pub modified: String,
    pub links: Vec<LinkOut>,
    pub backlinks: Vec<LinkOut>,
}

fn edges_of(conn: &Connection, id: &str, back: bool) -> Vec<LinkOut> {
    let sql = if back {
        "SELECT DISTINCT e.src_id, n.title FROM note_edge e JOIN notes n ON n.id = e.src_id
         WHERE e.dst_id = ?1 AND e.src_id <> ?1 ORDER BY n.title"
    } else {
        "SELECT e.dst_id, COALESCE(n.title, e.written) FROM note_edge e LEFT JOIN notes n ON n.id = e.dst_id
         WHERE e.src_id = ?1 AND COALESCE(e.dst_id, '') <> ?1 ORDER BY e.kind, e.ord"
    };
    let Ok(mut stmt) = conn.prepare(sql) else { return vec![] };
    let rows = stmt.query_map([id], |r| Ok(LinkOut { id: r.get(0)?, title: r.get(1)? }));
    let mut out: Vec<LinkOut> = Vec::new();
    for edge in rows.into_iter().flatten().flatten() {
        if !out.iter().any(|o| o.id == edge.id && o.title == edge.title) {
            out.push(edge);
        }
    }
    out
}

/// The footer's facts about a note, or nothing for one not in the vault yet.
#[tauri::command(async)]
pub fn note_meta(state: crate::session::VaultState, id: String) -> Result<Option<NoteMeta>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(no_vault)?;
    let times = session
        .conn
        .query_row("SELECT created, modified FROM notes WHERE id = ?1", [&id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(times.map(|(created, modified)| NoteMeta { created, modified, links: edges_of(&session.conn, &id, false), backlinks: edges_of(&session.conn, &id, true) }))
}

/// Marks a note the app ships, with its kind as the value (`setting`, `sidebar`, `font`, `theme`). Only the app sets it,
/// and only on its own notes (a built-in's id starts `builtin:`): a save that carries it from anywhere else is refused,
/// and a note that has it without being one of the app's own is shown without it and is not found by `:system`.
pub const SYSTEM_FIELD: &str = "coqui:system";

pub fn is_builtin_id(id: &str) -> bool {
    id.starts_with("builtin:")
}

/// A note the app ships is the app's to change, not the user's: the guides, and the help to come. Its page is shown with
/// no editor, and what a person does to change it (a save, a ticked box, a bound input) is refused; a copy of it is theirs.
/// A template is the exception: a template is shipped to be edited, and what it makes follows. (The app itself writes
/// these notes as it must, below this: `ui/apps-own.js` says the same for the page.) The settings and the chat defaults
/// are not shipped writing but the app's data, which Settings saves as you change it: they are never read-only.
pub fn is_read_only(id: &str, content_type: &str) -> bool {
    is_builtin_id(id)
        && content_type != crate::content_type::TEMPLATE
        && id != crate::builtin::SETTINGS_ID
        && id != crate::builtin::CHAT_DEFAULTS_ID
}

/// Refuse a change a person makes to a note that `is_read_only`.
fn refuse_apps_own(conn: &Connection, id: &str) -> Result<(), String> {
    let stored: Option<String> = conn.query_row("SELECT content_type FROM notes WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    match stored {
        Some(ty) if is_read_only(id, &ty) => Err("this note is part of Coqui and cannot be changed; clone it to change the copy".into()),
        _ => Ok(()),
    }
}

/// The note with this title, exactly: titles are unique and case-sensitive.
pub fn find_note_id(conn: &Connection, title: &str) -> Result<String, String> {
    let wanted = title.trim();
    if wanted.is_empty() {
        return Err("no title was given".into());
    }
    if let Some(id) = resolve(conn, wanted)? {
        return Ok(id);
    }
    // a title that differs only in case is the likeliest typo: say so
    let near: Vec<String> = conn
        .prepare("SELECT title FROM notes WHERE title = ?1 COLLATE NOCASE ORDER BY title LIMIT 3")
        .map_err(|e| e.to_string())?
        .query_map([wanted], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    if near.is_empty() {
        Err(format!("no note titled \"{wanted}\""))
    } else {
        let names: Vec<String> = near.iter().map(|t| format!("\"{t}\"")).collect();
        Err(format!("no note titled \"{wanted}\"; did you mean {}?", names.join(" or ")))
    }
}

/// The note a person means by what they typed after `:open`: the one with that title, or else the only one whose title
/// starts with it (case-sensitive too). Whether a title is taken, or what a link means, is `find_note_id`'s to say.
pub fn find_note_for_open(conn: &Connection, title: &str) -> Result<String, String> {
    let wanted = title.trim();
    if wanted.is_empty() {
        return Err("say which note: :open title".into());
    }
    let none = match find_note_id(conn, wanted) {
        Ok(id) => return Ok(id),
        Err(e) => e,
    };
    let starts: Vec<(String, String)> = conn
        .prepare("SELECT id, title FROM notes WHERE substr(title, 1, ?2) = ?1 ORDER BY title")
        .map_err(|e| e.to_string())?
        .query_map(rusqlite::params![wanted, wanted.chars().count() as i64], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    match starts.len() {
        1 => Ok(starts[0].0.clone()),
        0 => Err(none),
        _ => {
            let names: Vec<&str> = starts.iter().take(5).map(|(_, t)| t.as_str()).collect();
            Err(format!("several notes start with \"{wanted}\": {}", names.join(", ")))
        }
    }
}

#[tauri::command(async)]
pub fn open_note(state: crate::session::VaultState, title: String) -> Result<NoteOut, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(no_vault)?;
    let _timed = crate::perf::time(&session.conn, "open note");
    let id = find_note_for_open(&session.conn, &title)?;
    session.note(&id)?.ok_or_else(|| "that note is gone".to_string())
}

/// Change one property of a note from a bound input: `title`, `content`, or
/// `fields.NAME`. A note that has not been saved yet is created. A field that
/// already holds a kind of value keeps it: a number field takes only numbers.
pub fn bind_set(conn: &Connection, note_id: &str, prop: &str, value: &str) -> Result<NoteOut, String> {
    let note = bound(load_note(conn, note_id)?, note_id, prop, value)?;
    write_note_refreshing(conn, &note)?;
    load_note(conn, note_id)?.ok_or_else(|| "that note is gone".to_string())
}

fn bound(note: Option<NoteOut>, note_id: &str, prop: &str, value: &str) -> Result<NoteIn, String> {
    let mut note = note.unwrap_or_else(|| NoteOut {
        id: note_id.to_string(),
        title: String::new(),
        content: String::new(),
        content_type: crate::content_type::NOTE.to_string(),
        media: false,
        tags: vec![],
        fields: vec![],
        revision: 0,
        lock: None,
        keyring: None,
    });
    match prop {
        "title" => note.title = value.to_string(),
        "content" => note.content = value.to_string(),
        _ => {
            let name = prop.strip_prefix("fields.").map(str::trim).filter(|n| !n.is_empty());
            let Some(name) = name else {
                return Err(format!("`{prop}` cannot be changed here"));
            };
            if RESERVED.contains(&name) {
                return Err(format!("`{name}` is a built-in note property, not a field"));
            }
            match note.fields.iter_mut().find(|f| f.name == name) {
                Some(f) => {
                    // a box ticked for a field that says `on` or `off` says it so
                    let value = match (f.text.trim(), value) {
                        ("on" | "off", "true") => "on",
                        ("on" | "off", "false") => "off",
                        _ => value,
                    };
                    let (old, new) = (infer(&f.text), infer(value));
                    // an expression has no kind of its own: what it gives does
                    if !crate::model_note::is_expression(&f.text) && !f.text.trim().is_empty() && !value.trim().is_empty() && std::mem::discriminant(&old) != std::mem::discriminant(&new) {
                        return Err(format!("`{name}` holds {}, and \"{value}\" is {}", kind_name(&old), kind_name(&new)));
                    }
                    // a time kept on a zone stays on it when a control changes it: the control shows
                    // and sets the reading in that zone, and cannot say which zone it is
                    let zoned = match (&old, &new) {
                        (FieldValue::Time { zone: Some(z), .. }, FieldValue::Time { zone: None, .. }) if value.contains(':') => Some(z.clone()),
                        _ => None,
                    };
                    f.text = match zoned {
                        Some(z) => format!("{} {z}", value.trim_end()),
                        None => value.to_string(),
                    };
                    f.when = when_of(&f.text);
                }
                None => note.fields.push(FieldOut::new(name, value.to_string())),
            }
        }
    }
    Ok(NoteIn {
        id: note.id,
        title: note.title,
        content: note.content,
        content_type: note.content_type,
        tags: note.tags,
        fields: note.fields.into_iter().map(|f| FieldIn { name: f.name, text: f.text }).collect(),
    })
}

/// Tick or untick a task box in a note's text: change its `[ ]` to `[x]` or back, and
/// save the note like any edit. The position comes from the page the reader was looking
/// at, so it is checked: it must be where the parser now finds a task marker, or the
/// note changed since and nothing is written.
pub fn toggle_task(conn: &Connection, note_id: &str, at: usize, done: bool) -> Result<NoteOut, String> {
    let note = load_note(conn, note_id)?.ok_or_else(|| "that note is gone".to_string())?;
    if let Some(note) = toggled(&note, at, done)? {
        write_note_refreshing(conn, &note)?;
    }
    load_note(conn, note_id)?.ok_or_else(|| "that note is gone".to_string())
}

/// The note with the box ticked or not, if it is not so already.
fn toggled(note: &NoteOut, at: usize, done: bool) -> Result<Option<NoteIn>, String> {
    if !crate::content_type::is_markup(&note.content_type) {
        return Err("this note has no task boxes".into());
    }
    let marks = crate::markup::parse_full(&note.content).tasks;
    let Some(mark) = marks.iter().find(|m| m.at == at) else {
        return Err("that box is no longer there: the note has changed since it was shown".into());
    };
    if mark.done == done {
        return Ok(None);
    }
    let mut content = note.content.clone();
    content.replace_range(at..at + 3, if done { "[x]" } else { "[ ]" });
    Ok(Some(NoteIn {
        id: note.id.clone(),
        title: note.title.clone(),
        content,
        content_type: note.content_type.clone(),
        tags: note.tags.clone(),
        fields: note.fields.iter().map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect(),
    }))
}

/// Delete a note. Its tags, fields, links and dependency rows go with it; links to it from
/// other notes stay as written and dangle, and settle again if a note takes its title. The
/// pages whose scripts looked it up or queried for it are brought up to date. A built-in
/// note that is deleted is not brought back.
/// Delete the note's row, and with it its tags, fields and links; a shipped note is remembered as deleted, so it is not put
/// back. What depends on it is not refreshed here: see `remove_note`, and `writes::apply`, which deletes in its transaction.
pub fn delete_row(conn: &Connection, id: &str) -> Result<(), String> {
    crate::locked::may_delete_keyring(conn, id)?;
    let removed = conn.execute("DELETE FROM notes WHERE id = ?1", [id]).map_err(|e| e.to_string())?;
    if removed == 0 {
        return Err("that note is gone".into());
    }
    if crate::builtin::BUILTINS.iter().chain(crate::builtin::HIDDEN).any(|b| b.id == id) {
        crate::app_data::set(conn, crate::app_data::BUILTIN, &crate::builtin::deleted_key(id), "1")?;
    }
    Ok(())
}

pub fn remove_note(conn: &Connection, id: &str) -> Result<(), String> {
    let before = crate::deps::touch(conn, id).ok();
    delete_row(conn, id)?;
    if let Some(before) = before {
        if let Err(e) = crate::deps::refresh_after_write(conn, id, before) {
            eprintln!("could not refresh what depends on a note: {e}");
        }
    }
    Ok(())
}

/// Delete a note. A REPL session takes the chats it owns with it (docs/How to use the REPL.rana), as a working directory its files: they
/// are its, and listed nowhere else.
#[tauri::command(async)]
pub fn delete_note(state: crate::session::VaultState, note_id: String) -> Result<(), String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(no_vault)?;
    delete_with_owned(&session.conn, &note_id)
}

pub fn delete_with_owned(conn: &Connection, id: &str) -> Result<(), String> {
    let owned = match load_note(conn, id)? {
        Some(n) if crate::content_type::is_repl(&n.content_type) => crate::repl_note::owned_chats(conn, id)?,
        _ => Vec::new(),
    };
    remove_note(conn, id)?;
    for (chat, _) in owned {
        remove_note(conn, &chat)?;
    }
    Ok(())
}

#[tauri::command(async)]
pub fn set_task(state: crate::session::VaultState, note_id: String, at: usize, done: bool) -> Result<NoteOut, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(no_vault)?;
    refuse_apps_own(&session.conn, &note_id)?;
    if let Some(note) = session.open_note(&note_id) {
        if let Some(note) = toggled(&note, at, done)? {
            session.save(&note)?;
        }
        return session.note(&note_id)?.ok_or_else(|| "that note is gone".to_string());
    }
    toggle_task(&session.conn, &note_id, at, done)
}

/// What a bound control in the page says it holds, as the page read it from the control.
#[derive(serde::Deserialize)]
pub struct Control {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    checked: bool,
    #[serde(default)]
    value: String,
}

/// The text a control's state is stored as. A checkbox is `true` or `false`; a bare `time` is a time
/// today (`T09:15`, which `infer` reads back); every other control is its own value.
fn control_text(c: &Control) -> String {
    match c.kind.as_str() {
        "checkbox" => c.checked.to_string(),
        "time" if !c.value.is_empty() => format!("T{}", c.value),
        _ => c.value.clone(),
    }
}

#[tauri::command(async)]
pub fn set_bound(state: crate::session::VaultState, note_id: String, prop: String, control: Control) -> Result<NoteOut, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(no_vault)?;
    refuse_apps_own(&session.conn, &note_id)?;
    if let Some(note) = session.open_note(&note_id) {
        session.save(&bound(Some(note), &note_id, &prop, &control_text(&control))?)?;
        return session.note(&note_id)?.ok_or_else(|| "that note is gone".to_string());
    }
    bind_set(&session.conn, &note_id, &prop, &control_text(&control))
}


#[cfg(test)]
mod tests;

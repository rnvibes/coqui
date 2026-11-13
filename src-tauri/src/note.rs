//! Notes: typed fields, saving, loading, and rendering.

use rusqlite::{Connection, OptionalExtension};
use jiff::{civil, tz::TimeZone, SignedDuration, Timestamp, Zoned};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::links::{is_external, rename_target, scan_links, title_problem};
use crate::vault::AppState;

/// Names a note's own fields cannot take.
pub const RESERVED: [&str; 8] = ["title", "created", "modified", "tags", "id", "size", "type", "content"];

#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    Text(String),
    Number(f64),
    Boolean(bool),
    /// A span [start, end). `start` and `end` are UTC, and are what queries compare.
    /// What was written is the wall-clock span `wall_start`..`wall_end` (`2026-11-17T15:00:00`):
    /// with a `zone` (an IANA name) it is one moment, anchored there; with none it is
    /// floating, meaning that reading wherever the reader is, and its UTC is only what that
    /// reading is in this computer's zone now. A bare date is the whole day it names, floating.
    Time { start: String, end: String, zone: Option<String>, wall_start: String, wall_end: String },
}

fn number_text(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 9e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn digits(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_digit())
}

fn parse_clock(s: &str) -> Option<(civil::Time, SignedDuration)> {
    let parts: Vec<&str> = s.split(':').collect();
    if !(parts.len() == 2 || parts.len() == 3) || !parts.iter().all(|p| digits(p, 2)) {
        return None;
    }
    let h: i8 = parts[0].parse().ok()?;
    let m: i8 = parts[1].parse().ok()?;
    let sec: i8 = if parts.len() == 3 { parts[2].parse().ok()? } else { 0 };
    let time = civil::Time::new(h, m, sec, 0).ok()?;
    let precision = SignedDuration::from_secs(if parts.len() == 3 { 1 } else { 60 });
    Some((time, precision))
}

fn parse_date(s: &str) -> Option<civil::Date> {
    let p: Vec<&str> = s.split('-').collect();
    if p.len() != 3 || !digits(p[0], 4) || !digits(p[1], 2) || !digits(p[2], 2) {
        return None;
    }
    civil::Date::new(p[0].parse().ok()?, p[1].parse().ok()?, p[2].parse().ok()?).ok()
}

/// What was written as a time, before it is put on any zone.
struct Wall {
    start: civil::DateTime,
    end: civil::DateTime,
}

impl Wall {
    fn at(date: civil::Date, time: civil::Time, precision: SignedDuration) -> Option<Wall> {
        let start = date.to_datetime(time);
        Some(Wall { start, end: start.checked_add(precision).ok()? })
    }

    /// A date is the whole of the day it names.
    fn whole_day(&self) -> bool {
        self.start.time() == civil::Time::midnight() && self.start.date().tomorrow().ok().map(|d| d.to_datetime(civil::Time::midnight())) == Some(self.end)
    }
}

/// A time as typed: `2026-11-09` (the whole day), `2026-11-09T14:30`,
/// `2026-11-09 14:30:15`, or `T14:30` (on `today`).
fn parse_wall(s: &str, today: civil::Date) -> Option<Wall> {
    if let Some(rest) = s.strip_prefix('T') {
        let (time, precision) = parse_clock(rest)?;
        return Wall::at(today, time, precision);
    }
    if let Some(date) = parse_date(s) {
        let midnight = civil::Time::midnight();
        return Some(Wall { start: date.to_datetime(midnight), end: date.tomorrow().ok()?.to_datetime(midnight) });
    }
    let (d, t) = s.split_once(['T', ' '])?;
    let date = parse_date(d)?;
    let (time, precision) = parse_clock(t)?;
    Wall::at(date, time, precision)
}

/// The value a written span is, on `zone` (this computer's zone when it has none).
fn place(wall: &Wall, zone: Option<(&TimeZone, &str)>) -> Option<FieldValue> {
    let tz = zone.map(|(z, _)| z.clone()).unwrap_or_else(TimeZone::system);
    let start = wall.start.to_zoned(tz.clone()).ok()?.timestamp();
    let end = wall.end.to_zoned(tz).ok()?.timestamp();
    Some(FieldValue::Time {
        start: start.to_string(),
        end: end.to_string(),
        zone: zone.map(|(_, name)| name.to_string()),
        wall_start: wall.start.to_string(),
        wall_end: wall.end.to_string(),
    })
}

fn parse_time(s: &str) -> Option<FieldValue> {
    if let Some((rest, zone, name)) = crate::zones::split_zone(s) {
        // a zone goes with a time of day; a date has none, because it is a day, not a moment
        let today = Timestamp::now().to_zoned(zone.clone()).date();
        let wall = parse_wall(rest, today).filter(|w| !w.whole_day())?;
        return place(&wall, Some((&zone, &name)));
    }
    place(&parse_wall(s, Zoned::now().date())?, None)
}

/// Where a time field is, for the field editor: `floating` or its zone's name. A date, and
/// anything that is not a time, has none.
pub fn when_of(text: &str) -> Option<String> {
    let FieldValue::Time { zone, wall_start, wall_end, .. } = infer(text) else { return None };
    let whole_day = {
        let (s, e): (civil::DateTime, civil::DateTime) = (wall_start.parse().ok()?, wall_end.parse().ok()?);
        Wall { start: s, end: e }.whole_day()
    };
    match zone {
        Some(z) => Some(z),
        None if whole_day => None,
        None => Some("floating".to_string()),
    }
}

/// The value a typed text means: quotes force text; `true`/`false`, a number
/// that prints back exactly as written, and the time forms above are typed;
/// anything else is text.
pub fn infer(raw: &str) -> FieldValue {
    let t = raw.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        return FieldValue::Text(t[1..t.len() - 1].to_string());
    }
    match t.to_ascii_lowercase().as_str() {
        "true" | "#t" => return FieldValue::Boolean(true),
        "false" | "#f" => return FieldValue::Boolean(false),
        _ => {}
    }
    if let Ok(n) = t.parse::<f64>() {
        if n.is_finite() && number_text(n) == t {
            return FieldValue::Number(n);
        }
    }
    parse_time(t).unwrap_or_else(|| FieldValue::Text(raw.to_string()))
}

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
    if crate::repl::is_reserved(note.title.trim()) {
        return Err(format!("titles that start with {} are kept for the app", crate::repl::RESERVED_PREFIX));
    }
    for f in &note.fields {
        let name = f.name.trim();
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
    } else if has_data {
        return Err("an image note can't be turned into text".into());
    } else if !crate::content_type::known(&note.content_type) {
        return Err(format!("`{}` is not a content type this app can show", note.content_type));
    }
    let title = note.title.trim();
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
        Some(old) if crate::content_type::is_markup(&note.content_type) => rename_target(&note.content, old, title),
        _ if has_data => String::new(), // an image has no text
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
            Some(old) => rename_target(&f.text, old, title),
            None => f.text.clone(),
        };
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
            .prepare("SELECT DISTINCT src_id FROM note_edge WHERE dst_id = ?1 AND kind = 'link' AND src_id <> ?1")
            .map_err(|e| e.to_string())?
            .query_map([&note.id], |r| r.get(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        for src in sources {
            let (text, ty): (String, String) = tx
                .query_row("SELECT content, content_type FROM notes WHERE id = ?1", [&src], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| e.to_string())?;
            let rewritten = if crate::content_type::is_markup(&ty) { rename_target(&text, old, title) } else { text.clone() };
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
                let new = rename_target(&value, old, title);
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
    Ok(Saved { revision, modified: now, content, fields: saved_fields })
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

#[tauri::command]
pub async fn save_note(state: State<'_, AppState>, note: NoteIn) -> Result<Saved, String> {
    let session = state.session.clone();
    let refresh_session = session.clone();
    let note_id = note.id.clone();
    let (saved, before) = tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().unwrap();
        let s = guard.as_ref().ok_or_else(no_vault)?;
        let before = crate::deps::touch(&s.conn, &note.id).ok();
        let saved = write_note(&s.conn, &note)?;
        Ok::<_, String>((saved, before))
    })
    .await
    .map_err(|e| e.to_string())??;
    if let Some(before) = before {
        tauri::async_runtime::spawn_blocking(move || {
            let guard = refresh_session.lock().unwrap();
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
    let row = conn.query_row("SELECT title, content, content_type FROM notes WHERE id = ?1", [id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
    });
    let (title, content, content_type) = match row {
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
    let media = crate::content_type::is_media(&content_type);
    Ok(Some(NoteOut { id: id.to_string(), title, content, content_type, media, tags, fields }))
}

/// `note.clone`: a new note with the content, type, tags and fields of `src`, every field included, so that a note's
/// `coqui:permissions` are the clone's too. It has an id of its own and the title it is given, which no other note may
/// have. The source is not touched, and nothing of the new note is linked to it.
pub fn clone_note(conn: &Connection, src: &str, title: &str) -> Result<String, String> {
    let from = load_note(conn, src)?.ok_or_else(|| "there is no note to clone".to_string())?;
    if from.media {
        return Err("an image note cannot be cloned".into());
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
        fields: from.fields.into_iter().map(|f| FieldIn { name: f.name, text: f.text }).collect(),
    };
    write_note_refreshing(conn, &note)?;
    Ok(note.id)
}

#[tauri::command]
/// The id of the clone.
pub fn clone_note_command(state: State<AppState>, id: String, title: String) -> Result<String, String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(no_vault)?;
    clone_note(&session.conn, &id, &title)
}

#[tauri::command]
pub fn get_note(state: State<AppState>, id: String) -> Result<Option<NoteOut>, String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(no_vault)?;
    load_note(&session.conn, &id)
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
}

/// How a note is named where it has no title to show: used for the sidebar and for tags that point back.
#[tauri::command]
pub fn note_label(id: String, title: String) -> String {
    label_of(&id, &title)
}

fn label_of(id: &str, title: &str) -> String {
    let title = title.trim();
    if title.is_empty() {
        format!("Untitled ({})", id.chars().take(8).collect::<String>())
    } else {
        title.to_string()
    }
}

/// Every note, titled ones first by title (ignoring case), untitled ones last.
pub fn list_notes_in(conn: &Connection) -> Result<Vec<NoteRef>, String> {
    conn.prepare(
        "SELECT n.id, n.title, n.content_type, f.value_text, t.id, t.content_type \
         FROM notes n \
         LEFT JOIN (SELECT note_id, value_text FROM note_field WHERE name = 'icon' GROUP BY note_id) f ON f.note_id = n.id \
         LEFT JOIN notes t ON t.title = f.value_text AND f.value_text != '' \
         ORDER BY n.title = '', lower(n.title), n.title, n.id",
    )
    .map_err(|e| e.to_string())?
    .query_map([], |r| {
        let (id, title, ty): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        let raw_icon: Option<String> = r.get(3)?;
        let icon = if let Some(name) = raw_icon.as_deref().and_then(|v| v.trim().strip_prefix("icon:")) {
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
        Ok(NoteRef { label: label_of(&id, &title), media: crate::content_type::is_media(&ty), id, title, icon })
    })
    .map_err(|e| e.to_string())?
    .collect::<Result<_, _>>()
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_notes(state: State<AppState>) -> Result<Vec<NoteRef>, String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(no_vault)?;
    list_notes_in(&session.conn)
}

/// The note `:open` means. Titles are unique and case-sensitive, so an exact
/// title is one note; failing that, a title prefix (also case-sensitive) that
/// picks exactly one.
pub fn find_note_id(conn: &Connection, title: &str) -> Result<String, String> {
    let wanted = title.trim();
    if wanted.is_empty() {
        return Err("say which note: :open title".into());
    }
    let exact: Option<String> = conn
        .query_row("SELECT id FROM notes WHERE title = ?1", [wanted], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some(id) = exact {
        return Ok(id);
    }
    let starts: Vec<(String, String)> = conn
        .prepare("SELECT id, title FROM notes WHERE substr(title, 1, ?2) = ?1 ORDER BY title")
        .map_err(|e| e.to_string())?
        .query_map(rusqlite::params![wanted, wanted.chars().count() as i64], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    match starts.len() {
        1 => Ok(starts[0].0.clone()),
        0 => {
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
        _ => {
            let names: Vec<&str> = starts.iter().take(5).map(|(_, t)| t.as_str()).collect();
            Err(format!("several notes start with \"{wanted}\": {}", names.join(", ")))
        }
    }
}

#[tauri::command]
pub fn open_note(state: State<AppState>, title: String) -> Result<NoteOut, String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(no_vault)?;
    let id = find_note_id(&session.conn, &title)?;
    load_note(&session.conn, &id)?.ok_or_else(|| "that note is gone".to_string())
}

/// The vault, as a page sees it while it is resolved.
pub struct ConnVault<'a> {
    pub conn: &'a Connection,
    /// What the page being resolved has read, for the dependency table.
    pub deps: std::cell::RefCell<crate::deps::Deps>,
    /// Pages of included notes kept from earlier builds, when there is a cache to keep them in.
    pages: Option<&'a crate::pages::PageCache>,
}

impl<'a> ConnVault<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        ConnVault { conn, deps: Default::default(), pages: None }
    }

    pub fn with_pages(conn: &'a Connection, pages: &'a crate::pages::PageCache) -> Self {
        ConnVault { conn, deps: Default::default(), pages: Some(pages) }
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
        render_page_with(
            guard.as_ref().map(|s| (&s.conn, &s.pages)),
            &content,
            content_type.as_deref().unwrap_or(crate::content_type::NOTE),
            note_id.as_deref(),
        )
    })
    .await
    .map_err(|e| e.to_string())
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
    use crate::markup::{mark_links, resolve, NoVault, Vault};
    // an image kept in the vault is its picture
    if let (true, Some(id)) = (crate::content_type::is_media(content_type), note_id) {
        let img = crate::node::Node::el_attrs("img", vec![("src", crate::media::note_url(id)), ("alt", String::new())], vec![]);
        return crate::node::to_html(&crate::node::Node::el("p", vec![img]));
    }
    let mut tree = crate::content_type::page(content, content_type);
    match vault {
        Some((conn, pages)) => {
            let vault = ConnVault::with_pages(conn, pages);
            // the note being shown counts as already included, so it cannot include itself
            let mut stack: Vec<String> = note_id.and_then(|id| vault.value(id, "title")).filter(|t| !t.is_empty()).into_iter().collect();
            resolve(&mut tree, &vault, note_id, &mut stack);
            mark_links(&mut tree, &|t| matches!(self::resolve(conn, t), Ok(Some(_))));
        }
        None => {
            resolve(&mut tree, &NoVault, None, &mut Vec::new());
            mark_links(&mut tree, &|_| false);
        }
    }
    crate::node::to_html(&tree)
}

fn kind_name(v: &FieldValue) -> &'static str {
    match v {
        FieldValue::Text(_) => "text",
        FieldValue::Number(_) => "a number",
        FieldValue::Boolean(_) => "true or false",
        FieldValue::Time { .. } => "a date or time",
    }
}

/// Change one property of a note from a bound input: `title`, `content`, or
/// `fields.NAME`. A note that has not been saved yet is created. A field that
/// already holds a kind of value keeps it: a number field takes only numbers.
pub fn bind_set(conn: &Connection, note_id: &str, prop: &str, value: &str) -> Result<NoteOut, String> {
    let mut note = load_note(conn, note_id)?.unwrap_or_else(|| NoteOut {
        id: note_id.to_string(),
        title: String::new(),
        content: String::new(),
        content_type: crate::content_type::NOTE.to_string(),
        media: false,
        tags: vec![],
        fields: vec![],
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
                    let (old, new) = (infer(&f.text), infer(value));
                    if !f.text.trim().is_empty() && !value.trim().is_empty() && std::mem::discriminant(&old) != std::mem::discriminant(&new) {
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
    write_note_refreshing(
        conn,
        &NoteIn {
            id: note.id.clone(),
            title: note.title.clone(),
            content: note.content.clone(),
            content_type: note.content_type.clone(),
            tags: note.tags.clone(),
            fields: note.fields.iter().map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect(),
        },
    )?;
    load_note(conn, note_id)?.ok_or_else(|| "that note is gone".to_string())
}

/// Tick or untick a task box in a note's text: change its `[ ]` to `[x]` or back, and
/// save the note like any edit. The position comes from the page the reader was looking
/// at, so it is checked: it must be where the parser now finds a task marker, or the
/// note changed since and nothing is written.
pub fn toggle_task(conn: &Connection, note_id: &str, at: usize, done: bool) -> Result<NoteOut, String> {
    let note = load_note(conn, note_id)?.ok_or_else(|| "that note is gone".to_string())?;
    if !crate::content_type::is_markup(&note.content_type) {
        return Err("this note has no task boxes".into());
    }
    let marks = crate::markup::parse_full(&note.content).tasks;
    let Some(mark) = marks.iter().find(|m| m.at == at) else {
        return Err("that box is no longer there: the note has changed since it was shown".into());
    };
    if mark.done == done {
        return Ok(note);
    }
    let mut content = note.content.clone();
    content.replace_range(at..at + 3, if done { "[x]" } else { "[ ]" });
    write_note_refreshing(
        conn,
        &NoteIn {
            id: note.id.clone(),
            title: note.title.clone(),
            content,
            content_type: note.content_type.clone(),
            tags: note.tags.clone(),
            fields: note.fields.iter().map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect(),
        },
    )?;
    load_note(conn, note_id)?.ok_or_else(|| "that note is gone".to_string())
}

/// Delete a note. Its tags, fields, links and dependency rows go with it; links to it from
/// other notes stay as written and dangle, and settle again if a note takes its title. The
/// pages whose scripts looked it up or queried for it are brought up to date. A built-in
/// note that is deleted is not brought back.
pub fn remove_note(conn: &Connection, id: &str) -> Result<(), String> {
    let before = crate::deps::touch(conn, id).ok();
    let removed = conn.execute("DELETE FROM notes WHERE id = ?1", [id]).map_err(|e| e.to_string())?;
    if removed == 0 {
        return Err("that note is gone".into());
    }
    if crate::builtin::BUILTINS.iter().any(|b| b.id == id) {
        conn.execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, '1')", [crate::builtin::deleted_key(id)])
            .map_err(|e| e.to_string())?;
    }
    if let Some(before) = before {
        if let Err(e) = crate::deps::refresh_after_write(conn, id, before) {
            eprintln!("could not refresh what depends on a note: {e}");
        }
    }
    Ok(())
}

#[tauri::command]
pub fn delete_note(state: State<AppState>, note_id: String) -> Result<(), String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(no_vault)?;
    remove_note(&session.conn, &note_id)
}

#[tauri::command]
pub fn set_task(state: State<AppState>, note_id: String, at: usize, done: bool) -> Result<NoteOut, String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(no_vault)?;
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

#[tauri::command]
pub fn set_bound(state: State<AppState>, note_id: String, prop: String, control: Control) -> Result<NoteOut, String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(no_vault)?;
    bind_set(&session.conn, &note_id, &prop, &control_text(&control))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clone_has_everything_of_the_note_including_its_permissions_and_an_id_of_its_own() {
        let conn = crate::db::open_scratch().unwrap();
        let field = |n: &str, t: &str| FieldIn { name: n.into(), text: t.into() };
        let src = NoteIn {
            id: "a".into(),
            title: "Gohan".into(),
            content: "body".into(),
            content_type: default_type(),
            tags: vec![],
            fields: vec![field("coqui:permissions", "mcp, index"), field("book.dose", "5")],
        };
        write_note(&conn, &src).unwrap();
        let id = clone_note(&conn, "a", "Gohan copy").unwrap();
        let copy = load_note(&conn, &id).unwrap().unwrap();
        assert_ne!(id, "a");
        assert_eq!(copy.title, "Gohan copy");
        assert_eq!(copy.content, "body");
        let texts: Vec<_> = copy.fields.iter().map(|f| (f.name.as_str(), f.text.as_str())).collect();
        assert!(texts.contains(&("coqui:permissions", "mcp, index")), "{texts:?}");
        assert!(texts.contains(&("book.dose", "5")));
        // the source is as it was, and the title is not shared
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().title, "Gohan");
        assert!(clone_note(&conn, "a", "Gohan").is_err());
        assert!(clone_note(&conn, "a", "  ").is_err());
        assert!(clone_note(&conn, "missing", "X").is_err());
        assert!(clone_note(&conn, "a", "@:/tmp/x").is_err(), "a reserved title");
    }

    /// HTML's formatting tags written in a note are the elements a script builds with `(tag ...)`: the same page.
    #[test]
    fn a_formatting_tag_in_a_note_is_what_the_script_constructor_builds() {
        let page = |content: &str| render_page(None, content, crate::content_type::NOTE, None);
        let same = |markup: &str, script: &str| {
            assert_eq!(page(markup), page(&format!("<script>{script}</script>")), "{markup}  vs  {script}");
        };
        for tag in ["h1", "h2", "h3", "h4", "h5", "h6", "p", "summary", "figcaption"] {
            same(&format!("<{tag}>hi</{tag}>"), &format!("({tag} \"hi\")"));
            same(&format!("<{tag} class=\"x\" id=\"y\">hi</{tag}>"), &format!("({tag} \"hi\" :class \"x\" :id \"y\")"));
        }
        for tag in ["div", "section", "article", "aside", "header", "footer", "main", "blockquote", "details", "figure"] {
            same(&format!("<{tag}>hi</{tag}>"), &format!("({tag} \"hi\")"));
            same(&format!("<{tag}>\n<h1>t</h1>\n<p>b</p>\n</{tag}>"), &format!("({tag} (h1 \"t\") (p \"b\"))"));
        }
        for tag in ["ul", "ol"] {
            same(&format!("<{tag}>\n<li>a</li>\n<li>b</li>\n</{tag}>"), &format!("({tag} (li \"a\") (li \"b\"))"));
            same(&format!("<{tag}><li>a</li><li>b</li></{tag}>"), &format!("({tag} (li \"a\") (li \"b\"))"));
        }
        same("<ul>\n<li>a <em>b</em></li>\n</ul>", "(ul (li \"a \" (em \"b\")))");
        same("<ul>\n<li>x\n<ol>\n<li>y</li>\n</ol>\n</li>\n</ul>", "(ul (li \"x\" (ol (li \"y\"))))");
        same("<pre>x  y &lt;z</pre>", "(pre \"x  y &lt;z\")");
        same("<pre>\nline 1\nline 2\n</pre>", "(pre \"line 1\\nline 2\")");
        same("<hr/>", "(hr)");
        same("<hr class=\"x\"/>", "(hr :class \"x\")");
        // inline tags flow in a paragraph, as a script's do when they are put in one
        same("<p>a<br/>b</p>", "(p \"a\" (br) \"b\")");
        same("<p>x <span class=\"x\">hi</span> y</p>", "(p \"x \" (span \"hi\" :class \"x\") \" y\")");
        // an attribute a page may not have is dropped, as for a script's node
        assert!(!page("<h1 onclick=\"x()\">hi</h1>").contains("onclick"));
    }

    #[test]
    fn a_note_is_labelled_by_its_title_or_a_stand_in() {
        assert_eq!(label_of("abcdef123456", "Dune"), "Dune");
        assert_eq!(label_of("abcdef123456", "  Dune  "), "Dune");
        assert_eq!(label_of("abcdef123456", ""), "Untitled (abcdef12)");
        assert_eq!(label_of("abcdef123456", "   "), "Untitled (abcdef12)");
    }

    #[test]
    fn a_control_is_stored_as_the_text_that_reads_back_as_what_it_holds() {
        let text = |kind: &str, checked: bool, value: &str| control_text(&Control { kind: kind.into(), checked, value: value.into() });
        assert_eq!(text("checkbox", true, "on"), "true");
        assert_eq!(text("checkbox", false, "on"), "false");
        assert_eq!(text("range", false, "7"), "7");
        assert_eq!(text("time", false, "09:15"), "T09:15");
        assert_eq!(text("time", false, ""), "");
        assert_eq!(text("datetime-local", false, "2026-11-09T14:30"), "2026-11-09T14:30");
        assert_eq!(text("select-one", false, "done"), "done");
        // the shape the page sends: a control's own type, checked and value, any of the last two missing
        let sent: Control = serde_json::from_str(r#"{"type":"checkbox","checked":true,"value":"on"}"#).unwrap();
        assert_eq!(control_text(&sent), "true");
        let sent: Control = serde_json::from_str(r#"{"type":"text"}"#).unwrap();
        assert_eq!(control_text(&sent), "");
        assert_eq!(infer(&text("checkbox", true, "on")), FieldValue::Boolean(true));
        assert!(matches!(infer(&text("time", false, "09:15")), FieldValue::Time { .. }));
    }

    #[test]
    fn text_is_typed_by_what_it_says() {
        assert_eq!(infer("true"), FieldValue::Boolean(true));
        assert_eq!(infer("False"), FieldValue::Boolean(false));
        assert_eq!(infer("5"), FieldValue::Number(5.0));
        assert_eq!(infer("-3"), FieldValue::Number(-3.0));
        assert_eq!(infer("2.5"), FieldValue::Number(2.5));
        assert_eq!(infer("\"007\""), FieldValue::Text("007".into()));
        assert_eq!(infer("\"5\""), FieldValue::Text("5".into()));
        for s in ["007", "1e3", "+5", ".5", "yes", "hello", "", "1:10", "1:1000", "14:30"] {
            assert_eq!(infer(s), FieldValue::Text(s.into()), "{s:?}");
        }
    }

    #[test]
    fn a_date_is_the_whole_day() {
        let FieldValue::Time { start, end, .. } = infer("2026-11-09") else { panic!("not a time") };
        let (s, e) = (start.parse::<Timestamp>().unwrap(), end.parse::<Timestamp>().unwrap());
        let hours = e.duration_since(s).as_secs() / 3600;
        assert!((23..=25).contains(&hours), "{hours} hours");
    }

    #[test]
    fn a_datetime_is_a_span_of_its_precision() {
        for (text, secs) in [("2026-11-09T14:30", 60), ("2026-11-09 14:30", 60), ("2026-11-09T14:30:15", 1)] {
            let FieldValue::Time { start, end, .. } = infer(text) else { panic!("{text} is not a time") };
            let d = end.parse::<Timestamp>().unwrap().duration_since(start.parse::<Timestamp>().unwrap());
            assert_eq!(d.as_secs(), secs, "{text}");
        }
    }

    #[test]
    fn a_time_with_a_t_is_today() {
        let FieldValue::Time { start, .. } = infer("T14:30") else { panic!("not a time") };
        let local = start.parse::<Timestamp>().unwrap().to_zoned(TimeZone::system());
        assert_eq!(local.date(), Zoned::now().date());
        assert_eq!((local.hour(), local.minute()), (14, 30));
    }

    #[test]
    fn bad_dates_stay_text() {
        for s in ["2026-13-09", "2026-11-31", "2026-11-09T25:00", "2026-1-9", "T9:30"] {
            assert_eq!(infer(s), FieldValue::Text(s.into()), "{s:?}");
        }
    }

    fn time_of(text: &str) -> (String, String, Option<String>, String, String) {
        let FieldValue::Time { start, end, zone, wall_start, wall_end } = infer(text) else { panic!("{text:?} is not a time") };
        (start, end, zone, wall_start, wall_end)
    }

    #[test]
    fn a_time_with_a_zone_is_one_moment_there_and_one_without_is_floating() {
        let (start, end, zone, ws, we) = time_of("2026-11-17T15:00 America/New_York");
        assert_eq!(zone.as_deref(), Some("America/New_York"));
        assert_eq!((ws.as_str(), we.as_str()), ("2026-11-17T15:00:00", "2026-11-17T15:01:00"));
        // 15:00 in New York in November is 20:00 UTC (EST, UTC-5)
        assert_eq!((start.as_str(), end.as_str()), ("2026-11-17T20:00:00Z", "2026-11-17T20:01:00Z"));
        // the short names are the same zone, with its daylight saving time: in July it is UTC-4
        let (july, _, zone, ..) = time_of("2026-07-17 15:00 ET");
        assert_eq!(zone.as_deref(), Some("America/New_York"));
        assert_eq!(july, "2026-07-17T19:00:00Z");
        // no zone: floating, with the reading kept as written
        let (_, _, zone, ws, _) = time_of("2026-11-17T09:00");
        assert_eq!(zone, None);
        assert_eq!(ws, "2026-11-17T09:00:00");
    }

    #[test]
    fn a_date_is_a_floating_whole_day_and_takes_no_zone() {
        let (_, _, zone, ws, we) = time_of("2026-11-17");
        assert_eq!((zone, ws.as_str(), we.as_str()), (None, "2026-11-17T00:00:00", "2026-11-18T00:00:00"));
        // a zone on a bare date means nothing, so it stays text
        assert_eq!(infer("2026-11-17 ET"), FieldValue::Text("2026-11-17 ET".into()));
        assert_eq!(infer("2026-11-17T15:00 Monday"), FieldValue::Text("2026-11-17T15:00 Monday".into()));
    }

    #[test]
    fn a_clock_with_a_zone_is_today_there() {
        let (_, _, zone, ws, _) = time_of("T15:00 America/Los_Angeles");
        assert_eq!(zone.as_deref(), Some("America/Los_Angeles"));
        let today = Timestamp::now().to_zoned(TimeZone::get("America/Los_Angeles").unwrap()).date();
        assert_eq!(ws, format!("{today}T15:00:00"));
    }

    #[test]
    fn the_field_editor_is_told_floating_zoned_or_neither() {
        assert_eq!(when_of("09:00"), None, "a bare clock is text; a time of day is T09:00");
        assert_eq!(when_of("T09:00").as_deref(), Some("floating"));
        assert_eq!(when_of("2026-11-17T09:00").as_deref(), Some("floating"));
        assert_eq!(when_of("2026-11-17T15:00 ET").as_deref(), Some("America/New_York"));
        assert_eq!(when_of("2026-11-17"), None, "a date has no zone to add");
        assert_eq!(when_of("five"), None);
        assert_eq!(when_of("5"), None);
    }

    #[test]
    fn a_time_is_stored_with_what_was_written_and_a_control_keeps_its_zone() {
        let conn = crate::db::open_scratch().unwrap();
        let mut n = note_in("a", "Call");
        n.fields = vec![
            FieldIn { name: "scheduled".into(), text: "2026-11-17T15:00 ET".into() },
            FieldIn { name: "routine".into(), text: "2026-11-17T09:00".into() },
        ];
        write_note(&conn, &n).unwrap();
        let row = |name: &str| -> (Option<String>, String, String, String) {
            conn.query_row(
                "SELECT value_zone, value_wall_start, value_time_start, value_text FROM note_field WHERE name = ?1",
                [name],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap()
        };
        let (zone, wall, utc, text) = row("scheduled");
        assert_eq!((zone.as_deref(), wall.as_str(), utc.as_str(), text.as_str()), (Some("America/New_York"), "2026-11-17T15:00:00", "2026-11-17T20:00:00Z", "2026-11-17T15:00 ET"));
        assert_eq!(row("routine").0, None);
        // a datetime control gives a reading with no zone: the zone stays
        let out = bind_set(&conn, "a", "fields.scheduled", "2026-11-17T16:30").unwrap();
        let field = out.fields.iter().find(|f| f.name == "scheduled").unwrap();
        assert_eq!(field.text, "2026-11-17T16:30 America/New_York");
        assert_eq!(field.when.as_deref(), Some("America/New_York"));
        // a floating one stays floating
        let out = bind_set(&conn, "a", "fields.routine", "2026-11-17T10:00").unwrap();
        assert_eq!(out.fields.iter().find(|f| f.name == "routine").unwrap().text, "2026-11-17T10:00");
    }

    fn note_in(id: &str, title: &str) -> NoteIn {
        NoteIn { id: id.into(), title: title.into(), content: format!("body of {title}"), tags: vec![], fields: vec![], content_type: crate::content_type::NOTE.into() }
    }

    #[test]
    fn a_note_round_trips_with_tags_and_fields() {
        let conn = crate::db::open_scratch().unwrap();
        let mut n = note_in("n1", "Diazepam");
        n.tags = vec!["drug".into(), " benzodiazepine ".into(), "drug".into(), "".into()];
        n.fields = vec![
            FieldIn { name: "dose".into(), text: "5".into() },
            FieldIn { name: "seen".into(), text: "2026-11-09".into() },
            FieldIn { name: "".into(), text: "ignored".into() },
        ];
        let first = write_note(&conn, &n).unwrap();
        assert_eq!(first.revision, 1);
        assert_eq!(write_note(&conn, &n).unwrap().revision, 2);

        let back = load_note(&conn, "n1").unwrap().unwrap();
        assert_eq!(back.title, "Diazepam");
        assert_eq!(back.content, "body of Diazepam");
        assert_eq!(back.tags, ["benzodiazepine", "drug"]);
        let fields: Vec<(String, String)> = back.fields.iter().map(|f| (f.name.clone(), f.text.clone())).collect();
        assert_eq!(fields, [("dose".into(), "5".into()), ("seen".into(), "2026-11-09".into())]);
        // typed columns hold the types
        let kinds: Vec<String> = conn
            .prepare("SELECT value_type FROM note_field WHERE note_id = 'n1' ORDER BY name").unwrap()
            .query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(kinds, ["number", "time"]);
        assert!(load_note(&conn, "nope").unwrap().is_none());
    }

    #[test]
    fn reserved_field_names_are_refused() {
        let conn = crate::db::open_scratch().unwrap();
        let mut n = note_in("n1", "T");
        n.fields = vec![FieldIn { name: "title".into(), text: "x".into() }];
        assert!(write_note(&conn, &n).unwrap_err().contains("built-in note property"));
        assert!(load_note(&conn, "n1").unwrap().is_none(), "nothing was written");
    }

    #[test]
    fn open_is_case_sensitive_and_hints_at_a_case_typo() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &note_in("n1", "Metoprolol")).unwrap();
        assert_eq!(find_note_id(&conn, "Metoprolol").unwrap(), "n1");
        assert_eq!(find_note_id(&conn, "  Metoprolol ").unwrap(), "n1");
        let err = find_note_id(&conn, "metoprolol").unwrap_err();
        assert!(err.contains("no note titled") && err.contains("did you mean \"Metoprolol\""), "{err}");
        assert!(find_note_id(&conn, "Zzz").unwrap_err().ends_with("\"Zzz\""));
    }

    #[test]
    fn open_takes_a_unique_prefix_but_not_an_ambiguous_one() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &note_in("n1", "Metoprolol")).unwrap();
        write_note(&conn, &note_in("n2", "Metformin")).unwrap();
        write_note(&conn, &note_in("n3", "Diazepam")).unwrap();
        assert_eq!(find_note_id(&conn, "Dia").unwrap(), "n3");
        assert!(find_note_id(&conn, "dia").is_err(), "a prefix is case-sensitive too");
        let err = find_note_id(&conn, "Met").unwrap_err();
        assert!(err.contains("several notes") && err.contains("Metformin") && err.contains("Metoprolol"), "{err}");
        assert!(find_note_id(&conn, "   ").is_err());
    }

    #[test]
    fn open_does_not_treat_percent_or_underscore_as_wildcards() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &note_in("n1", "100% done")).unwrap();
        write_note(&conn, &note_in("n2", "other")).unwrap();
        assert!(find_note_id(&conn, "%").unwrap_err().contains("no note titled"));
        assert!(find_note_id(&conn, "_ther").unwrap_err().contains("no note titled"));
        assert_eq!(find_note_id(&conn, "100%").unwrap(), "n1");
    }

    #[test]
    fn titles_are_unique_and_case_sensitive() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &note_in("n1", "Title")).unwrap();
        // the same title on another note is refused, and nothing is written
        let err = write_note(&conn, &note_in("n2", "Title")).unwrap_err();
        assert_eq!(err, "a note titled \"Title\" already exists");
        assert!(load_note(&conn, "n2").unwrap().is_none());
        // surrounding spaces do not make a different title
        assert!(write_note(&conn, &note_in("n2", "  Title ")).is_err());
        // but a different case is a different note
        write_note(&conn, &note_in("n3", "title")).unwrap();
        assert_eq!(find_note_id(&conn, "Title").unwrap(), "n1");
        assert_eq!(find_note_id(&conn, "title").unwrap(), "n3");
        // a note can be saved again under its own title
        assert_eq!(write_note(&conn, &note_in("n1", "Title")).unwrap().revision, 2);
    }

    #[test]
    fn untitled_notes_are_exempt() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &note_in("a", "")).unwrap();
        write_note(&conn, &note_in("b", "   ")).unwrap();
        write_note(&conn, &note_in("c", "")).unwrap();
    }

    #[test]
    fn the_database_itself_refuses_duplicate_titles() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &note_in("n1", "Title")).unwrap();
        let direct = conn.execute(
            "INSERT INTO notes (id, title, content, created, modified) VALUES ('x', 'Title', '', 'a', 'a')",
            [],
        );
        assert!(direct.is_err(), "the index backs up the check in write_note");
    }

    fn tags_of(conn: &Connection, id: &str) -> Vec<String> {
        load_note(conn, id).unwrap().unwrap().tags
    }

    #[test]
    fn renaming_a_note_renames_the_tags_that_name_it() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &note_in("drug", "Drugs")).unwrap();
        let mut a = note_in("a", "Diazepam");
        a.tags = vec!["Drugs".into(), "sedative".into()];
        write_note(&conn, &a).unwrap();
        let mut b = note_in("b", "Metoprolol");
        b.tags = vec!["Drugs".into()];
        write_note(&conn, &b).unwrap();

        write_note(&conn, &note_in("drug", "Medications")).unwrap();
        assert_eq!(tags_of(&conn, "a"), ["Medications", "sedative"]);
        assert_eq!(tags_of(&conn, "b"), ["Medications"]);
    }

    #[test]
    fn a_rename_is_case_sensitive_and_leaves_other_tags_alone() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &note_in("d", "Diazepam")).unwrap();
        let mut a = note_in("a", "Alcohol Withdrawal");
        a.tags = vec!["diazepam".into(), "Diazepam".into()];
        write_note(&conn, &a).unwrap();
        write_note(&conn, &note_in("d", "Valium")).unwrap();
        assert_eq!(tags_of(&conn, "a"), ["Valium", "diazepam"]);
    }

    #[test]
    fn renaming_onto_a_tag_a_note_already_has_does_not_duplicate_it() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &note_in("d", "Old")).unwrap();
        let mut a = note_in("a", "A");
        a.tags = vec!["Old".into(), "New".into()];
        write_note(&conn, &a).unwrap();
        write_note(&conn, &note_in("d", "New")).unwrap();
        assert_eq!(tags_of(&conn, "a"), ["New"]);
    }

    #[test]
    fn blanking_a_title_leaves_tags_that_named_it() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &note_in("d", "Drugs")).unwrap();
        let mut a = note_in("a", "A");
        a.tags = vec!["Drugs".into()];
        write_note(&conn, &a).unwrap();
        write_note(&conn, &note_in("d", "")).unwrap();
        assert_eq!(tags_of(&conn, "a"), ["Drugs"]);
    }

    fn with_content(id: &str, title: &str, content: &str) -> NoteIn {
        NoteIn { id: id.into(), title: title.into(), content: content.into(), tags: vec![], fields: vec![], content_type: crate::content_type::NOTE.into() }
    }

    fn edges_of(conn: &Connection, src: &str) -> Vec<(String, Option<String>)> {
        conn.prepare("SELECT written, dst_id FROM note_edge WHERE src_id = ?1 ORDER BY ord").unwrap()
            .query_map([src], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
            .collect::<Result<_, _>>().unwrap()
    }

    fn content_of(conn: &Connection, id: &str) -> String {
        load_note(conn, id).unwrap().unwrap().content
    }

    fn column(conn: &Connection, col: &str, id: &str) -> String {
        conn.query_row(&format!("SELECT {col} FROM notes WHERE id = ?1"), [id], |r| r.get::<_, String>(0)).unwrap_or_default()
    }

    #[test]
    fn links_become_edges_and_wait_for_a_note_that_does_not_exist_yet() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("a", "A", "<link to=\"B\"/> and <link to=\"Missing\"/> and <link to=\"https://x.com\">x</link>")).unwrap();
        assert_eq!(edges_of(&conn, "a"), [("B".into(), None), ("Missing".into(), None)]);
        write_note(&conn, &with_content("b", "B", "")).unwrap();
        assert_eq!(edges_of(&conn, "a"), [("B".into(), Some("b".into())), ("Missing".into(), None)]);
    }

    #[test]
    fn what_points_at_a_note_is_one_query() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("t", "Target", "")).unwrap();
        write_note(&conn, &with_content("a", "A", "<link to=\"Target\"/>")).unwrap();
        write_note(&conn, &with_content("b", "B", "x <link to=\"Target\">t</link> y")).unwrap();
        let srcs: Vec<String> = conn.prepare("SELECT src_id FROM note_edge WHERE dst_id = 't' ORDER BY src_id").unwrap()
            .query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(srcs, ["a", "b"]);
    }

    #[test]
    fn renaming_a_note_rewrites_links_to_it_in_other_notes() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("t", "Old", "")).unwrap();
        write_note(&conn, &with_content("a", "A", "see <link to=\"Old\"/> and <link to=\"Old\">the old one</link> and <link to=\"old\"/> and `<link to=\"Old\"/>`")).unwrap();
        write_note(&conn, &with_content("b", "B", "<link to=\"Old\"/>")).unwrap();
        write_note(&conn, &with_content("c", "C", "<link to=\"Other\"/>")).unwrap();
        let modified_before = column(&conn, "modified", "a");
        std::thread::sleep(std::time::Duration::from_millis(5));

        write_note(&conn, &with_content("t", "New", "")).unwrap();

        assert_eq!(content_of(&conn, "a"), "see <link to=\"New\"/> and <link to=\"New\">the old one</link> and <link to=\"old\"/> and `<link to=\"Old\"/>`");
        assert_eq!(content_of(&conn, "b"), "<link to=\"New\"/>");
        assert_eq!(content_of(&conn, "c"), "<link to=\"Other\"/>");
        assert_eq!(edges_of(&conn, "a"), [
            ("New".into(), Some("t".into())),
            ("New".into(), Some("t".into())),
            ("old".into(), None),
        ]);
        // rewritten notes get a new revision, not a new modified time
        assert_eq!(column(&conn, "modified", "a"), modified_before);
        let rev = |id: &str| conn.query_row("SELECT revision FROM notes WHERE id = ?1", [id], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!((rev("a"), rev("b"), rev("c")), (2, 2, 1));
    }

    #[test]
    fn a_link_in_the_notes_own_text_follows_its_rename() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("t", "Old", "")).unwrap();
        let saved = write_note(&conn, &with_content("t", "New", "I am <link to=\"Old\"/>")).unwrap();
        assert_eq!(saved.content, "I am <link to=\"New\"/>");
        assert_eq!(content_of(&conn, "t"), "I am <link to=\"New\"/>");
        assert_eq!(edges_of(&conn, "t"), [("New".into(), Some("t".into()))]);
    }

    #[test]
    fn renaming_a_note_to_a_title_a_link_was_waiting_for_connects_it() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("a", "A", "<link to=\"Future\"/>")).unwrap();
        write_note(&conn, &with_content("n", "Draft", "")).unwrap();
        assert_eq!(edges_of(&conn, "a"), [("Future".into(), None)]);
        write_note(&conn, &with_content("n", "Future", "")).unwrap();
        assert_eq!(edges_of(&conn, "a"), [("Future".into(), Some("n".into()))]);
        assert_eq!(content_of(&conn, "a"), "<link to=\"Future\"/>", "the text did not change");
    }

    #[test]
    fn blanking_a_title_leaves_the_link_text_and_dangles_the_edge() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("t", "Gone", "")).unwrap();
        write_note(&conn, &with_content("a", "A", "<link to=\"Gone\"/>")).unwrap();
        write_note(&conn, &with_content("t", "", "")).unwrap();
        assert_eq!(content_of(&conn, "a"), "<link to=\"Gone\"/>");
        assert_eq!(edges_of(&conn, "a"), [("Gone".into(), None)]);
        // and it connects again when a note takes the title
        write_note(&conn, &with_content("t", "Gone", "")).unwrap();
        assert_eq!(edges_of(&conn, "a"), [("Gone".into(), Some("t".into()))]);
    }

    #[test]
    fn a_rename_is_atomic() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("t", "Old", "")).unwrap();
        write_note(&conn, &with_content("a", "A", "<link to=\"Old\"/>")).unwrap();
        write_note(&conn, &with_content("x", "Taken", "")).unwrap();
        // the rename is refused (title taken), so nothing else changes
        assert!(write_note(&conn, &with_content("t", "Taken", "")).is_err());
        assert_eq!(content_of(&conn, "a"), "<link to=\"Old\"/>");
        assert_eq!(column(&conn, "title", "t"), "Old");
    }

    #[test]
    fn titles_that_could_not_be_linked_are_refused() {
        let conn = crate::db::open_scratch().unwrap();
        assert!(write_note(&conn, &with_content("a", "a|b", "")).unwrap_err().contains("can't contain"));
        assert!(write_note(&conn, &with_content("a", "a [b]", "")).is_err());
        write_note(&conn, &with_content("a", "C# and Na/K pump", "")).unwrap();
    }

    #[test]
    fn existing_notes_get_their_edges_once() {
        let conn = crate::db::open_scratch().unwrap();
        conn.execute("INSERT INTO notes (id, title, content, created, modified) VALUES ('a', 'A', '<link to=\"B\"/>', 'x', 'x')", []).unwrap();
        conn.execute("INSERT INTO notes (id, title, content, created, modified) VALUES ('b', 'B', '', 'x', 'x')", []).unwrap();
        assert!(edges_of(&conn, "a").is_empty());
        reindex_all(&conn).unwrap();
        assert_eq!(edges_of(&conn, "a"), [("B".into(), Some("b".into()))]);
    }

    #[test]
    fn rendering_resolves_links_includes_notes_and_marks_missing_ones() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("d", "Dose table", "| Drug | mg |\n|---|---|\n| X | 5 |")).unwrap();
        write_note(&conn, &with_content("a", "A", "see <link to=\"Dose table\"/> and <link to=\"Nowhere\"/>")).unwrap();
        let html = render_page(
            Some(&conn),
            "# Page\n\n<link to=\"A\">a</link> <link to=\"Gone\"/>\n\n<transclude note=\"Dose table\"/>\n\n<transclude note=\"Absent\"/>",
            crate::content_type::NOTE,
            None,
        );
        assert!(html.contains("<a data-target=\"A\" href=\"#\">a</a>"), "{html}");
        assert!(html.contains("class=\"missing\""));
        assert!(html.contains("<td>5</td>"), "the included note's table is in the page");
        assert!(html.contains("no note titled &quot;Absent&quot; yet"));
        // links inside an included note are marked too
        let html = render_page(Some(&conn), "<transclude note=\"A\"/>", crate::content_type::NOTE, None);
        assert!(html.contains("<a data-target=\"Dose table\" href=\"#\">Dose table</a>"), "{html}");
        assert!(html.contains("data-target=\"Nowhere\"") && html.contains("class=\"missing\""));
    }

    #[test]
    fn a_note_that_includes_itself_or_loops_renders_with_an_error_not_a_hang() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("a", "A", "a: <transclude note=\"B\"/>")).unwrap();
        write_note(&conn, &with_content("b", "B", "b: <transclude note=\"A\"/>")).unwrap();
        let html = render_page(Some(&conn), "<transclude note=\"A\"/>", crate::content_type::NOTE, None);
        assert!(html.contains("loops or nests too deeply"));
        let own = render_page(Some(&conn), "<transclude note=\"A\"/>\n\n<transclude note=\"A\"/>", crate::content_type::NOTE, None);
        assert_eq!(own.matches("loops or nests too deeply").count(), 2);
    }

    #[test]
    fn an_included_page_is_kept_until_the_vault_changes() {
        let conn = crate::db::open_scratch().unwrap();
        let pages = crate::pages::PageCache::default();
        write_note(&conn, &with_content("x", "X", "one")).unwrap();
        write_note(&conn, &with_content("d", "D", "<script>(note-content (note \"X\"))</script>")).unwrap();
        let host = "<transclude note=\"D\"/>\n\n<transclude note=\"D\"/>\n\n<transclude note=\"D\"/>";
        let show = || render_page_with(Some((&conn, &pages)), host, crate::content_type::NOTE, None);
        let first = show();
        assert_eq!(first.matches("<pre class=\"result\">one</pre>").count(), 3, "{first}");
        assert_eq!(pages.len(), 1, "three inclusions of one note make one entry");
        assert_eq!(show(), first, "shown again from the kept page, the same");
        // a change to a note the included page read shows at once, though the included note is as it was
        write_note(&conn, &with_content("x", "X", "two")).unwrap();
        assert_eq!(show().matches("<pre class=\"result\">two</pre>").count(), 3);
        // a change to the included note itself shows at once
        write_note(&conn, &with_content("d", "D", "now plain")).unwrap();
        let after = show();
        assert!(after.contains("now plain") && !after.contains("two"), "{after}");
    }

    #[test]
    fn a_kept_page_still_counts_what_it_read_for_the_page_that_includes_it() {
        let conn = crate::db::open_scratch().unwrap();
        let pages = crate::pages::PageCache::default();
        write_note(&conn, &with_content("x", "X", "")).unwrap();
        write_note(&conn, &with_content("d", "D", "<script>(note-title (note \"X\"))</script>")).unwrap();
        let reads = || {
            let vault = ConnVault::with_pages(&conn, &pages);
            let mut tree = crate::content_type::page("<transclude note=\"D\"/>", crate::content_type::NOTE);
            crate::markup::resolve(&mut tree, &vault, None, &mut Vec::new());
            let deps = vault.deps.into_inner();
            (deps.titles.into_iter().collect::<Vec<_>>(), deps.scripts)
        };
        let built = reads();
        assert_eq!(pages.len(), 1);
        assert_eq!(built, (vec!["D".to_string(), "X".to_string()], true));
        assert_eq!(reads(), built, "a kept page reports the same reads");
    }

    #[test]
    fn a_page_that_hit_the_loop_limit_is_not_kept() {
        let conn = crate::db::open_scratch().unwrap();
        let pages = crate::pages::PageCache::default();
        write_note(&conn, &with_content("a", "A", "a: <transclude note=\"B\"/>")).unwrap();
        write_note(&conn, &with_content("b", "B", "b: <transclude note=\"A\"/>")).unwrap();
        let html = render_page_with(Some((&conn, &pages)), "<transclude note=\"A\"/>", crate::content_type::NOTE, None);
        assert!(html.contains("loops or nests too deeply"));
        assert_eq!(pages.len(), 0, "a page with a loop error depends on where it was included from");
    }

    #[test]
    fn rendering_without_a_vault_marks_every_link_missing() {
        let html = render_page(None, "<link to=\"A\"/>", crate::content_type::NOTE, None);
        assert!(html.contains("class=\"missing\""));
    }

    #[test]
    fn the_edges_follow_a_transclusion_so_a_rename_rewrites_it() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("t", "Old", "x")).unwrap();
        write_note(&conn, &with_content("a", "A", "<transclude note=\"Old\"/> and <link to=\"Old\"/>")).unwrap();
        write_note(&conn, &with_content("t", "New", "x")).unwrap();
        assert_eq!(content_of(&conn, "a"), "<transclude note=\"New\"/> and <link to=\"New\"/>");
    }

    fn plain(id: &str, title: &str, content: &str) -> NoteIn {
        NoteIn { content_type: crate::content_type::PLAIN.into(), ..with_content(id, title, content) }
    }

    #[test]
    fn a_note_keeps_its_content_type_and_defaults_to_the_note_type() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("a", "A", "x")).unwrap();
        write_note(&conn, &plain("p", "P", "x")).unwrap();
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().content_type, "text/vnd.coqui");
        assert_eq!(load_note(&conn, "p").unwrap().unwrap().content_type, "text/plain");
        // the type can be changed later, and an input without one is a note
        write_note(&conn, &NoteIn { content_type: "text/vnd.coqui".into(), ..plain("p", "P", "x") }).unwrap();
        assert_eq!(load_note(&conn, "p").unwrap().unwrap().content_type, "text/vnd.coqui");
        let input: NoteIn = serde_json::from_str(r#"{"id":"z","title":"","content":"","tags":[],"fields":[]}"#).unwrap();
        assert_eq!(input.content_type, "text/vnd.coqui");
    }

    #[test]
    fn a_type_the_app_cannot_show_is_refused() {
        let conn = crate::db::open_scratch().unwrap();
        let bad = NoteIn { content_type: "text/note".into(), ..with_content("a", "A", "x") };
        assert!(write_note(&conn, &bad).unwrap_err().contains("not a content type"));
        let n: i64 = conn.query_row("SELECT count(*) FROM notes", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn type_is_a_built_in_property_not_a_field_name() {
        let conn = crate::db::open_scratch().unwrap();
        let mut n = with_content("a", "A", "x");
        n.fields = vec![FieldIn { name: "type".into(), text: "book".into() }];
        assert!(write_note(&conn, &n).unwrap_err().contains("built-in note property"));
    }

    #[test]
    fn plain_text_makes_no_edges_and_a_rename_leaves_it_alone() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("t", "Old", "x")).unwrap();
        write_note(&conn, &plain("p", "P", "<link to=\"Old\"/> as typed")).unwrap();
        write_note(&conn, &with_content("n", "N", "<link to=\"Old\"/>")).unwrap();
        let edges: i64 = conn.query_row("SELECT count(*) FROM note_edge WHERE src_id = 'p'", [], |r| r.get(0)).unwrap();
        assert_eq!(edges, 0);
        write_note(&conn, &with_content("t", "New", "x")).unwrap();
        assert_eq!(content_of(&conn, "p"), "<link to=\"Old\"/> as typed", "plain text is never rewritten");
        assert_eq!(content_of(&conn, "n"), "<link to=\"New\"/>");
        // a plain note that names itself keeps its text when it is renamed
        write_note(&conn, &plain("p", "P2", "<link to=\"P\"/>")).unwrap();
        write_note(&conn, &plain("p", "P3", "<link to=\"P2\"/>")).unwrap();
        assert_eq!(content_of(&conn, "p"), "<link to=\"P2\"/>");
    }

    #[test]
    fn plain_text_renders_as_typed_and_is_included_as_typed() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &plain("p", "Log", "**not bold** <link to=\"A\"/>")).unwrap();
        let shown = render_page(Some(&conn), "**not bold** <link to=\"A\"/>", crate::content_type::PLAIN, None);
        assert_eq!(shown, "<pre>**not bold** &lt;link to=&quot;A&quot;/&gt;</pre>");
        let included = render_page(Some(&conn), "<transclude note=\"Log\"/>", crate::content_type::NOTE, None);
        assert_eq!(included, "<pre>**not bold** &lt;link to=&quot;A&quot;/&gt;</pre>");
    }

    #[test]
    fn notes_from_before_the_type_was_settled_are_migrated() {
        let conn = crate::db::open_scratch().unwrap();
        conn.execute("INSERT INTO notes (id, title, content, content_type, created, modified) VALUES ('o', 'O', 'x', 'text/x-creole', 'x', 'x')", []).unwrap();
        crate::db::init(&conn).unwrap();
        assert_eq!(load_note(&conn, "o").unwrap().unwrap().content_type, "text/vnd.coqui");
    }

    fn with_fields(id: &str, title: &str, fields: &[(&str, &str)]) -> NoteIn {
        NoteIn {
            fields: fields.iter().map(|(n, t)| FieldIn { name: n.to_string(), text: t.to_string() }).collect(),
            ..with_content(id, title, "x")
        }
    }

    fn shown(conn: &Connection, id: &str, src: &str) -> String {
        render_page(Some(conn), src, crate::content_type::NOTE, Some(id))
    }

    #[test]
    fn a_number_field_can_be_a_number_box_a_slider_or_a_dropdown_but_not_a_checkbox() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("a", "A", &[("dose", "5")])).unwrap();
        let h = shown(&conn, "a", "<input bind=\"dose\"/>");
        assert!(h.contains("<input data-bind=\"fields.dose\" data-note=\"a\" type=\"number\" step=\"any\" value=\"5\">"), "{h}");
        let h = shown(&conn, "a", "<input bind=\"dose\" type=\"slider\" min=\"0\" max=\"10\"/>");
        assert!(h.contains("type=\"range\" min=\"0\" max=\"10\" step=\"1\" value=\"5\""), "{h}");
        let h = shown(&conn, "a", "<input bind=\"dose\" type=\"dropdown\" options=\"1, 5, 10\"/>");
        assert!(h.contains("<option value=\"5\" selected=\"\">5</option>") && h.contains("<option value=\"1\">1</option>"), "{h}");
        let h = shown(&conn, "a", "<input bind=\"dose\" type=\"checkbox\"/>");
        assert!(h.contains("`checkbox` does not fit dose") && h.contains("holds a number"), "{h}");
        assert!(h.contains("type=\"number\""), "it falls back to the number box");
    }

    #[test]
    fn booleans_text_and_times_get_their_own_controls() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("a", "A", &[("done", "true"), ("note", "hello"), ("when", "2026-11-09T14:30"), ("day", "2026-11-09"), ("at", "T09:15")])).unwrap();
        let h = shown(&conn, "a", "<input bind=\"done\" type=\"switch\"/>");
        assert!(h.contains("type=\"checkbox\" role=\"switch\" checked=\"\""), "{h}");
        let h = shown(&conn, "a", "<input bind=\"done\"/>");
        assert!(h.contains("type=\"checkbox\" checked=\"\"") && !h.contains("role"), "{h}");
        let h = shown(&conn, "a", "<input bind=\"note\" type=\"textarea\"/>");
        assert!(h.contains("<textarea data-bind=\"fields.note\" data-note=\"a\" rows=\"4\">hello</textarea>"), "{h}");
        let h = shown(&conn, "a", "<input bind=\"note\" type=\"slider\" min=\"0\" max=\"1\"/>");
        assert!(h.contains("does not fit") && h.contains("text, textarea, dropdown"), "{h}");
        assert!(shown(&conn, "a", "<input bind=\"when\"/>").contains("type=\"datetime-local\" value=\"2026-11-09T14:30\""));
        assert!(shown(&conn, "a", "<input bind=\"day\"/>").contains("type=\"date\" value=\"2026-11-09\""));
        assert!(shown(&conn, "a", "<input bind=\"at\"/>").contains("type=\"time\" value=\"09:15\""));
        assert!(shown(&conn, "a", "<input bind=\"when\" type=\"date\"/>").contains("type=\"date\" value=\"2026-11-09\""));
        assert!(shown(&conn, "a", "<input bind=\"day\" type=\"datetime\"/>").contains("value=\"2026-11-09T00:00\""));
    }

    #[test]
    fn a_missing_field_takes_its_kind_from_the_control_you_chose() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("a", "A", &[])).unwrap();
        let h = shown(&conn, "a", "<input bind=\"level\" type=\"slider\" min=\"0\" max=\"9\"/>");
        assert!(h.contains("type=\"range\"") && !h.contains("class=\"error\""), "{h}");
        assert!(shown(&conn, "a", "<input bind=\"flag\" type=\"switch\"/>").contains("role=\"switch\""));
        assert!(shown(&conn, "a", "<input bind=\"plain\"/>").contains("type=\"text\""));
        let h = shown(&conn, "a", "<input bind=\"pick\" type=\"dropdown\" options=\"a,b\"/>");
        assert!(h.contains("<option value=\"\" selected=\"\"></option>"), "an empty choice comes first: {h}");
    }

    #[test]
    fn title_and_content_are_text_and_the_rest_are_read_only() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("a", "A <b>", "the body")).unwrap();
        assert!(shown(&conn, "a", "<input bind=\"title\"/>").contains("type=\"text\" value=\"A &lt;b&gt;\""));
        assert!(shown(&conn, "a", "<input bind=\"content\"/>").contains("<textarea data-bind=\"content\" data-note=\"a\" rows=\"10\">the body</textarea>"));
        let h = shown(&conn, "a", "<input bind=\"modified\"/>");
        assert!(h.contains("readonly=\"\"") && h.contains("value=\"20"), "{h}");
        assert!(shown(&conn, "a", "<input bind=\"id\"/>").contains("value=\"a\""));
    }

    #[test]
    fn a_page_with_no_note_or_no_vault_shows_disabled_controls() {
        let conn = crate::db::open_scratch().unwrap();
        let h = render_page(Some(&conn), "<input bind=\"title\"/>", crate::content_type::NOTE, None);
        assert!(h.contains("disabled=\"\""), "{h}");
        let h = render_page(None, "<input bind=\"title\"/>", crate::content_type::NOTE, None);
        assert!(h.contains("disabled=\"\""), "{h}");
        // an unsaved note is in scope, with nothing yet to show
        let h = shown(&conn, "draft", "<input bind=\"x\"/>");
        assert!(h.contains("data-note=\"draft\"") && !h.contains("disabled"), "{h}");
    }

    #[test]
    fn a_note_cannot_include_itself_and_inputs_in_an_included_note_bind_to_it() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("m", "Me", "self <transclude note=\"Me\"/>")).unwrap();
        let h = shown(&conn, "m", "<transclude note=\"Me\"/>");
        assert_eq!(h.matches("loops or nests too deeply").count(), 1, "{h}");
        assert!(!h.contains("self"), "no copy of the note inside itself");
        write_note(&conn, &with_fields("w", "Widget", &[("qty", "3")])).unwrap();
        write_note(&conn, &NoteIn { content: "<input bind=\"qty\"/>".into(), ..with_fields("w", "Widget", &[("qty", "3")]) }).unwrap();
        let h = shown(&conn, "other", "<transclude note=\"Widget\"/>");
        assert!(h.contains("data-note=\"w\"") && h.contains("value=\"3\""), "{h}");
    }

    #[test]
    fn setting_a_bound_value_saves_it_and_keeps_the_rest_of_the_note() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &NoteIn { tags: vec!["t".into()], ..with_fields("a", "A", &[("dose", "5"), ("done", "false")]) }).unwrap();
        let n = bind_set(&conn, "a", "fields.dose", "8").unwrap();
        assert_eq!(n.fields.iter().find(|f| f.name == "dose").unwrap().text, "8");
        assert_eq!(n.fields.iter().find(|f| f.name == "done").unwrap().text, "false");
        assert_eq!(n.tags, ["t"]);
        let (rev, ty): (i64, String) = conn
            .query_row("SELECT revision, value_type FROM notes JOIN note_field ON note_id = id WHERE name = 'dose'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((rev, ty.as_str()), (2, "number"));
        assert_eq!(bind_set(&conn, "a", "fields.done", "true").unwrap().fields.len(), 2);
        assert_eq!(bind_set(&conn, "a", "content", "new body").unwrap().content, "new body");
    }

    #[test]
    fn a_field_keeps_its_kind_and_read_only_things_refuse() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("a", "A", &[("dose", "5")])).unwrap();
        let e = bind_set(&conn, "a", "fields.dose", "lots").unwrap_err();
        assert!(e.contains("holds a number"), "{e}");
        assert!(bind_set(&conn, "a", "fields.dose", "").is_ok(), "clearing is allowed");
        assert!(bind_set(&conn, "a", "fields.dose", "lots").is_ok(), "an empty field holds no kind");
        assert!(bind_set(&conn, "a", "modified", "x").unwrap_err().contains("cannot be changed"));
        assert!(bind_set(&conn, "a", "id", "x").is_err());
        assert!(bind_set(&conn, "a", "fields.title", "x").unwrap_err().contains("built-in"));
        assert!(bind_set(&conn, "a", "fields. ", "x").is_err());
    }

    #[test]
    fn setting_a_value_on_an_unsaved_note_creates_it_and_a_new_title_renames_through_links() {
        let conn = crate::db::open_scratch().unwrap();
        let n = bind_set(&conn, "fresh", "fields.level", "3").unwrap();
        assert_eq!(n.id, "fresh");
        assert_eq!(n.content_type, "text/vnd.coqui");
        write_note(&conn, &with_content("t", "Old", "x")).unwrap();
        write_note(&conn, &with_content("l", "L", "<link to=\"Old\"/>")).unwrap();
        bind_set(&conn, "t", "title", "New").unwrap();
        assert_eq!(content_of(&conn, "l"), "<link to=\"New\"/>");
        assert!(bind_set(&conn, "t", "title", "bad|title").is_err());
    }

    #[test]
    fn a_name_that_is_not_a_property_is_a_field() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("a", "A", &[("dose", "5"), ("book.title", "Dune")])).unwrap();
        let h = shown(&conn, "a", "<input bind=\"dose\" type=\"slider\" min=\"0\" max=\"9\"/>");
        assert!(h.contains("data-bind=\"fields.dose\"") && h.contains("value=\"5\""), "{h}");
        assert!(shown(&conn, "a", "<input bind=\"book.title\"/>").contains("value=\"Dune\""));
        // a property wins over a field, which is why a property name cannot be a field
        assert!(shown(&conn, "a", "<input bind=\"title\"/>").contains("value=\"A\""));
        let mut n = with_fields("b", "B", &[("content", "x")]);
        assert!(write_note(&conn, &n).unwrap_err().contains("built-in note property"));
        n.fields.clear();
        assert!(write_note(&conn, &n).is_ok());
    }

    #[test]
    fn an_input_can_name_another_note_and_defaults_to_the_current_one() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("w", "Widget", &[("qty", "3")])).unwrap();
        write_note(&conn, &with_fields("h", "Here", &[("qty", "9")])).unwrap();
        let h = shown(&conn, "h", "<input bind=\"qty\"/> <input note=\"Widget\" bind=\"qty\"/>");
        assert!(h.contains("data-note=\"h\"") && h.contains("value=\"9\""), "{h}");
        assert!(h.contains("data-note=\"w\"") && h.contains("value=\"3\""), "{h}");
        let gone = shown(&conn, "h", "<input note=\"Nowhere\" bind=\"qty\"/>");
        assert!(gone.contains("class=\"missing\"") && gone.contains("no note titled &quot;Nowhere&quot; yet"), "{gone}");
        assert!(!gone.contains("<input"));
        // naming a note is a reference: it is an edge, and a rename rewrites it
        write_note(&conn, &with_content("r", "R", "<input note=\"Widget\" bind=\"qty\"/>")).unwrap();
        let to_widget: i64 = conn.query_row("SELECT count(*) FROM note_edge WHERE src_id = 'r' AND dst_id = 'w'", [], |r| r.get(0)).unwrap();
        assert_eq!(to_widget, 1);
        write_note(&conn, &with_fields("w", "Gadget", &[("qty", "3")])).unwrap();
        assert_eq!(content_of(&conn, "r"), "<input note=\"Gadget\" bind=\"qty\"/>");
    }

    #[test]
    fn every_browser_input_that_holds_a_value_is_available() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("a", "A", &[("who", "ann@example.com"), ("n", "5")])).unwrap();
        // a field that does not exist yet becomes text, and the browser checks its shape
        for kind in ["email", "url", "tel", "search", "password", "month", "week", "color"] {
            let h = shown(&conn, "a", &format!("<input bind=\"new_{kind}\" type=\"{kind}\"/>"));
            assert!(h.contains(&format!("type=\"{kind}\"")) && !h.contains("class=\"error\""), "{kind}: {h}");
        }
        let h = shown(&conn, "a", "<input bind=\"who\" type=\"email\" placeholder=\"you@site\" required maxlength=\"40\" pattern=\".+@.+\"/>");
        assert!(h.contains("type=\"email\"") && h.contains("value=\"ann@example.com\""), "{h}");
        assert!(h.contains("placeholder=\"you@site\"") && h.contains("required=\"\"") && h.contains("maxlength=\"40\"") && h.contains("pattern=\".+@.+\""), "{h}");
        // an email is text, so it does not fit a field that holds a number
        let h = shown(&conn, "a", "<input bind=\"n\" type=\"email\"/>");
        assert!(h.contains("does not fit n") && h.contains("holds a number"), "{h}");
        // the html names work as well as ours
        assert!(shown(&conn, "a", "<input bind=\"n\" type=\"range\" min=\"0\" max=\"9\"/>").contains("type=\"range\""));
        assert!(shown(&conn, "a", "<input bind=\"when\" type=\"datetime-local\"/>").contains("type=\"datetime-local\""));
    }

    #[test]
    fn a_radio_group_marks_the_current_choice_and_is_one_group() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("a", "A", &[("shirt", "m"), ("lvl", "2")])).unwrap();
        let h = shown(&conn, "a", "<input bind=\"shirt\" type=\"radio\" options=\"s, m, l\"/>");
        assert_eq!(h.matches("type=\"radio\"").count(), 3, "{h}");
        assert_eq!(h.matches("name=\"a:fields.shirt\"").count(), 3);
        assert!(h.contains("value=\"m\" checked=\"\""), "{h}");
        assert!(h.contains("data-bind=\"fields.shirt\"") && h.contains("data-note=\"a\""));
        // numbers can be a radio group too
        assert!(shown(&conn, "a", "<input bind=\"lvl\" type=\"radio\" options=\"1,2,3\"/>").contains("value=\"2\" checked=\"\""));
    }

    #[test]
    fn dates_take_any_limits_the_browser_reads_and_numbers_take_numbers() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("a", "A", &[("day", "2026-11-09")])).unwrap();
        let h = shown(&conn, "a", "<input bind=\"day\" min=\"2026-01-01\" max=\"2026-12-31\"/>");
        assert!(h.contains("min=\"2026-01-01\"") && h.contains("max=\"2026-12-31\"") && !h.contains("class=\"error\""), "{h}");
        assert_eq!(crate::markup::parse_full("<input bind=\"x\" type=\"number\" min=\"soon\"/>").errors.len(), 1);
    }

    #[test]
    fn input_types_that_cannot_hold_a_note_value_say_why() {
        for (t, why) in [("file", "no file storage"), ("hidden", "shows nothing"), ("submit", "submits a form"), ("button", "submits a form"), ("image", "submits a form"), ("reset", "submits a form")] {
            let e = crate::markup::parse_full(&format!("<input bind=\"x\" type=\"{t}\"/>")).errors;
            assert_eq!(e.len(), 1, "{t}");
            assert!(e[0].msg.contains(why), "{t}: {}", e[0].msg);
        }
        let e = crate::markup::parse_full("<input bind=\"x\" type=\"knob\"/>").errors;
        assert!(e[0].msg.contains("use one of") && e[0].msg.contains("email") && e[0].msg.contains("datetime-local"));
    }

    fn relation(conn: &Connection, a: &str, b: &str) -> Option<String> {
        conn.query_row(
            "SELECT allen(x.value_time_start, x.value_time_end, y.value_time_start, y.value_time_end)
             FROM note_field x, note_field y WHERE x.name = ?1 AND y.name = ?2",
            [a, b],
            |r| r.get(0),
        )
        .unwrap()
    }

    #[test]
    fn stored_time_fields_are_compared_with_allens_relations_in_sql() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(
            &conn,
            &with_fields(
                "a",
                "A",
                &[("mon", "2026-11-09"), ("tue", "2026-11-10"), ("wed", "2026-11-11"), ("lunch", "2026-11-09T12:00"), ("month", "2026-11-09"), ("note", "hello")],
            ),
        )
        .unwrap();
        assert_eq!(relation(&conn, "mon", "tue").as_deref(), Some("meets"), "a day ends where the next begins");
        assert_eq!(relation(&conn, "tue", "mon").as_deref(), Some("met_by"));
        assert_eq!(relation(&conn, "mon", "wed").as_deref(), Some("before"));
        assert_eq!(relation(&conn, "wed", "mon").as_deref(), Some("after"));
        assert_eq!(relation(&conn, "mon", "month").as_deref(), Some("equal"));
        assert_eq!(relation(&conn, "lunch", "mon").as_deref(), Some("during"), "a minute at noon is during that day");
        assert_eq!(relation(&conn, "mon", "lunch").as_deref(), Some("contains"));
        assert_eq!(relation(&conn, "mon", "note"), None, "a text field is not a span");
    }

    #[test]
    fn notes_whose_time_falls_in_a_window_are_one_query() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("a", "A", &[("when", "2026-11-09T10:00")])).unwrap();
        write_note(&conn, &with_fields("b", "B", &[("when", "2027-03-01")])).unwrap();
        write_note(&conn, &with_fields("c", "C", &[("when", "2026-11-20")])).unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT n.title FROM note_field f JOIN notes n ON n.id = f.note_id
                 WHERE f.name = 'when'
                   AND allen(f.value_time_start, f.value_time_end, ?1, ?2) IN ('during', 'starts', 'finishes', 'equal')
                 ORDER BY n.title",
            )
            .unwrap();
        // November 2026 in UTC, wide enough that the local time zone cannot matter for these days
        let hits: Vec<String> = stmt
            .query_map(["2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z"], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(hits, ["A", "C"]);
    }

    #[test]
    fn allen_is_also_available_in_a_vault_file() {
        let dir = std::env::temp_dir().join(format!("coqui-allen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("v.coqui");
        let scratch = crate::db::open_scratch().unwrap();
        crate::db::export_encrypted(&scratch, &path, "pw").unwrap();
        let conn = crate::db::open_vault(&path, "pw").unwrap();
        let r: Option<String> = conn
            .query_row("SELECT allen('2024-01-01T02:00:00Z','2024-01-01T05:00:00Z','2024-01-01T05:00:00Z','2024-01-01T09:00:00Z')", [], |r| r.get(0))
            .unwrap();
        assert_eq!(r.as_deref(), Some("meets"));
        std::fs::remove_dir_all(&dir).ok();
    }

    fn field_text(conn: &Connection, id: &str, name: &str) -> String {
        conn.query_row("SELECT value_text FROM note_field WHERE note_id = ?1 AND name = ?2", [id, name], |r| r.get(0)).unwrap()
    }

    #[test]
    fn a_link_in_a_field_is_an_edge_and_follows_a_rename() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("t", "Old", "x")).unwrap();
        write_note(&conn, &with_fields("a", "A", &[("author", "by <link to=\"Old\">them</link>"), ("dose", "5"), ("see", "<view note=\"Old\" field=\"f\"/> and <input note=\"Old\" bind=\"q\"/>")])).unwrap();
        let edges: i64 = conn.query_row("SELECT count(*) FROM note_edge WHERE src_id = 'a' AND dst_id = 't'", [], |r| r.get(0)).unwrap();
        assert_eq!(edges, 3, "a field's links, views and inputs that name a note are edges");
        let rev: i64 = conn.query_row("SELECT revision FROM notes WHERE id = 'a'", [], |r| r.get(0)).unwrap();
        write_note(&conn, &with_content("t", "New", "x")).unwrap();
        assert_eq!(field_text(&conn, "a", "author"), "by <link to=\"New\">them</link>");
        assert_eq!(field_text(&conn, "a", "see"), "<view note=\"New\" field=\"f\"/> and <input note=\"New\" bind=\"q\"/>");
        assert_eq!(field_text(&conn, "a", "dose"), "5", "other fields are untouched");
        let (rev2, kind): (i64, String) = conn
            .query_row("SELECT revision, value_type FROM notes JOIN note_field ON note_id = id WHERE id = 'a' AND name = 'dose'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((rev2, kind.as_str()), (rev + 1, "number"), "one new revision, and typed values are still typed");
        let still: i64 = conn.query_row("SELECT count(*) FROM note_edge WHERE src_id = 'a' AND dst_id = 't'", [], |r| r.get(0)).unwrap();
        assert_eq!(still, 3);
    }

    #[test]
    fn a_note_whose_only_link_is_in_a_field_is_still_found_by_the_rename() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("t", "Old", "x")).unwrap();
        write_note(&conn, &NoteIn { content: "no links here".into(), ..with_fields("a", "A", &[("ref", "<link to=\"Old\"/>")]) }).unwrap();
        write_note(&conn, &with_content("t", "New", "x")).unwrap();
        assert_eq!(field_text(&conn, "a", "ref"), "<link to=\"New\"/>");
        assert_eq!(content_of(&conn, "a"), "no links here");
    }

    #[test]
    fn a_link_in_the_notes_own_field_follows_its_own_rename_and_save_says_so() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("t", "Old", &[("me", "I am <link to=\"Old\"/>"), ("n", "1")])).unwrap();
        let saved = write_note(&conn, &with_fields("t", "New", &[("me", "I am <link to=\"Old\"/>"), ("n", "1")])).unwrap();
        let me = saved.fields.iter().find(|f| f.name == "me").unwrap();
        assert_eq!(me.text, "I am <link to=\"New\"/>", "the editor is told the text that was saved");
        assert_eq!(field_text(&conn, "t", "me"), "I am <link to=\"New\"/>");
        assert_eq!(saved.fields.len(), 2);
    }

    #[test]
    fn a_field_link_that_waits_for_a_note_connects_when_it_appears_and_plain_notes_still_have_field_edges() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &NoteIn { content_type: "text/plain".into(), ..with_fields("p", "P", &[("ref", "<link to=\"Future\"/>")]) }).unwrap();
        let dangling: i64 = conn.query_row("SELECT count(*) FROM note_edge WHERE src_id = 'p' AND dst_id IS NULL", [], |r| r.get(0)).unwrap();
        assert_eq!(dangling, 1, "fields are markup even in a plain-text note");
        write_note(&conn, &with_content("f", "Future", "x")).unwrap();
        let linked: i64 = conn.query_row("SELECT count(*) FROM note_edge WHERE src_id = 'p' AND dst_id = 'f'", [], |r| r.get(0)).unwrap();
        assert_eq!(linked, 1);
        // the plain text of that note is still never read as links
        write_note(&conn, &NoteIn { content_type: "text/plain".into(), content: "<link to=\"Future\"/>".into(), ..with_fields("p", "P", &[]) }).unwrap();
        let none: i64 = conn.query_row("SELECT count(*) FROM note_edge WHERE src_id = 'p'", [], |r| r.get(0)).unwrap();
        assert_eq!(none, 0);
    }

    #[test]
    fn what_points_at_a_note_includes_the_fields_that_do() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("t", "Target", "x")).unwrap();
        write_note(&conn, &with_content("c", "InContent", "<link to=\"Target\"/>")).unwrap();
        write_note(&conn, &with_fields("f", "InField", &[("r", "<link to=\"Target\"/>")])).unwrap();
        let mut stmt = conn.prepare("SELECT n.title FROM note_edge e JOIN notes n ON n.id = e.src_id WHERE e.dst_id = 't' ORDER BY n.title").unwrap();
        let who: Vec<String> = stmt.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(who, ["InContent", "InField"]);
    }

    #[test]
    fn a_script_reads_its_own_note_and_others_from_the_vault() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("o", "Other", &[("dose", "5")])).unwrap();
        write_note(&conn, &with_fields("h", "Here", &[("dose", "9")])).unwrap();
        let script = |body: &str| shown(&conn, "h", &format!("<script>\n{body}\n</script>"));
        assert!(script("(note-title)").contains("<pre class=\"result\">Here</pre>"));
        assert!(script("(field #:dose)").contains("<pre class=\"result\">9</pre>"));
        assert!(script("(note-title (note \"Other\"))").contains("<pre class=\"result\">Other</pre>"));
        assert!(script("(note \"Nope\")").contains("#false"));
    }

    #[test]
    fn a_script_builds_a_page_whose_links_are_marked_like_written_ones() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("o", "Other", &[])).unwrap();
        write_note(&conn, &with_fields("h", "Here", &[])).unwrap();
        let page = shown(&conn, "h", "<script>\n(ul (li (link :to \"Other\")) (li (link :to \"Gone\")) (li (field :title)))\n</script>");
        assert!(page.starts_with("<ul>") && page.contains("<a data-target=\"Other\" href=\"#\">Other</a>"), "{page}");
        assert!(page.contains("class=\"missing\"") && page.contains("<li>Here</li>"), "{page}");
    }

    /// Run a script in the note `h` and give what it shows, text as written.
    fn run_script(conn: &Connection, body: &str) -> String {
        let page = shown(conn, "h", &format!("<script>\n{body}\n</script>"));
        page.strip_prefix("<pre class=\"result\">").and_then(|p| p.strip_suffix("</pre>")).map(|p| p.replace("&quot;", "\"")).unwrap_or(page)
    }

    fn select_library() -> Connection {
        let conn = crate::db::open_scratch().unwrap();
        let note = |id: &str, title: &str, content: &str, tags: &[&str], fields: &[(&str, &str)]| {
            write_note(
                &conn,
                &NoteIn { content: content.into(), tags: tags.iter().map(|t| t.to_string()).collect(), ..with_fields(id, title, fields) },
            )
            .unwrap();
        };
        note("h", "Here", "home", &[], &[]);
        note("1", "Akira", "see <link to=\"Ghost\"/> and <link to=\"Here\"/>", &["anime", "classic"], &[("year", "1988"), ("watched", "true"), ("studio", "Tokyo Movie")]);
        note("2", "Ghost", "about Akira", &["anime"], &[("year", "1995"), ("watched", "false")]);
        note("3", "Heat", "no links 100% sure", &["film"], &[("year", "1995")]);
        conn
    }

    #[test]
    fn select_filters_sorts_and_limits_in_the_database() {
        let conn = select_library();
        let titles = |q: &str| run_script(&conn, &format!("(map note-title (select-notes *all-notes* {q}))"));
        assert_eq!(titles(""), "(Akira Ghost Heat Here)".replace("(", "(\"").replace(" ", "\" \"").replace(")", "\")"));
        assert_eq!(titles(":tag \"anime\""), "(\"Akira\" \"Ghost\")");
        assert_eq!(titles(":tag \"anime\" :tag \"classic\""), "(\"Akira\")");
        assert_eq!(titles(":title \"EA\""), "(\"Heat\")", "title contains, any case");
        assert_eq!(titles(":search \"akira\""), "(\"Akira\" \"Ghost\")", "title or content");
        assert_eq!(titles(":search \"100%\""), "(\"Heat\")", "a % in the text is text");
        assert_eq!(titles(":tag \"anime\" :sort :title :desc #t"), "(\"Ghost\" \"Akira\")");
        assert_eq!(titles(":tag \"anime\" :limit 1"), "(\"Akira\")");
        assert_eq!(titles(":tag \"none\""), "()");
    }

    #[test]
    fn select_compares_fields_by_type() {
        let conn = select_library();
        let titles = |q: &str| run_script(&conn, &format!("(map note-title (select-notes *all-notes* {q}))"));
        assert_eq!(titles(":field :year 1995"), "(\"Ghost\" \"Heat\")");
        assert_eq!(titles(":field :watched #t"), "(\"Akira\")");
        assert_eq!(titles(":field :studio \"Tokyo Movie\""), "(\"Akira\")");
        assert_eq!(titles(":above :year 1990"), "(\"Ghost\" \"Heat\")");
        assert_eq!(titles(":below :year 1990"), "(\"Akira\")");
        assert_eq!(titles(":has :studio"), "(\"Akira\")");
        assert_eq!(titles(":field :year \"1995\""), "()", "a number is not the text 1995");
    }

    #[test]
    fn select_follows_links_both_ways() {
        let conn = select_library();
        let titles = |q: &str| run_script(&conn, &format!("(map note-title (select-notes *all-notes* {q}))"));
        assert_eq!(titles(":linked-to \"Ghost\""), "(\"Akira\")");
        assert_eq!(titles(":linked-from \"Akira\""), "(\"Ghost\" \"Here\")");
    }

    #[test]
    fn selected_notes_are_whole_notes() {
        let conn = select_library();
        assert_eq!(run_script(&conn, "(note-tags (car (select-notes *all-notes* :title \"akira\")))"), "(\"anime\" \"classic\")");
        assert_eq!(run_script(&conn, "(+ 1 (field :year :note (car (select-notes *all-notes* :title \"akira\"))))"), "1989");
        assert_eq!(run_script(&conn, "(note-content (car (select-notes *all-notes* :title \"heat\")))"), "no links 100% sure");
        // the page from the idea: a list of notes
        let page = shown(&conn, "h", "<script>\n(ul (map (lambda (n) (li (link :to (note-title n)))) (select-notes *all-notes* :tag \"anime\")))\n</script>");
        assert!(page.starts_with("<ul><li><a data-target=\"Akira\" href=\"#\">Akira</a></li><li><a data-target=\"Ghost\""), "{page}");
    }

    #[test]
    fn one_select_can_follow_another() {
        let conn = select_library();
        let titles = |q: &str| run_script(&conn, &format!("(map note-title {q})"));
        // anime, then those from 1995, then by title descending
        assert_eq!(titles("(select-notes (select-notes *all-notes* :tag \"anime\") :field :year 1995)"), "(\"Ghost\")");
        assert_eq!(titles("(select-notes (select-notes (select-notes *all-notes* :tag \"anime\") :above :year 1980) :has :studio)"), "(\"Akira\")");
        // the first select's own order carries through, and a later :sort replaces it
        assert_eq!(titles("(select-notes (select-notes *all-notes* :sort :title :desc #t) :tag \"anime\")"), "(\"Ghost\" \"Akira\")");
        assert_eq!(titles("(select-notes (select-notes *all-notes* :sort :title :desc #t) :tag \"anime\" :sort :title)"), "(\"Akira\" \"Ghost\")");
        // the limit of the first applies before the second filters: sequential, not merged
        assert_eq!(titles("(select-notes (select-notes *all-notes* :limit 1) :tag \"anime\")"), "(\"Akira\")");
        assert_eq!(titles("(select-notes (select-notes *all-notes* :limit 1 :sort :title :desc #t) :tag \"anime\")"), "()");
        // any list of notes is a source, and nothing selected from nothing is nothing
        assert_eq!(titles("(select-notes (list (note \"Heat\") (note \"Ghost\")) :field :year 1995)"), "(\"Heat\" \"Ghost\")");
        assert_eq!(titles("(select-notes '() :tag \"anime\")"), "()");
        // a source that is not notes says so
        assert!(run_script(&conn, "(select-notes '(1 2) :tag \"x\")").contains("list of notes"));
    }

    #[test]
    fn a_script_builds_a_table_from_a_query() {
        let conn = select_library();
        let page = shown(
            &conn,
            "h",
            "<script>\n(table (thead (tr (th \"Title\") (th \"Year\")))\n  (tbody (map %(tr (td (link :to (note-title _))) (td (field :year :note _))) (select-notes :tag \"anime\"))))\n</script>",
        );
        assert_eq!(
            page,
            "<table><thead><tr><th>Title</th><th>Year</th></tr></thead><tbody>\
             <tr><td><a data-target=\"Akira\" href=\"#\">Akira</a></td><td>1988</td></tr>\
             <tr><td><a data-target=\"Ghost\" href=\"#\">Ghost</a></td><td>1995</td></tr></tbody></table>"
        );
    }

    fn table_of(conn: &Connection, body: &str) -> String {
        shown(conn, "h", &format!("<script>\n{body}\n</script>"))
    }

    #[test]
    fn notes_to_table_builds_a_table_from_fields_and_labels() {
        let conn = select_library();
        assert_eq!(
            table_of(&conn, "(notes->table (select-notes :tag \"anime\") :fields '(:title \"Title\" :year \"Year\"))"),
            "<table><thead><tr><th>Title</th><th>Year</th></tr></thead><tbody>\
             <tr><td>Akira</td><td>1988</td></tr><tr><td>Ghost</td><td>1995</td></tr></tbody></table>"
        );
        // the lazy form: no labels, so each key is Title-cased; a field no note has is a blank column
        let h = table_of(&conn, "(notes->table (select-notes :tag \"anime\") :fields '(:title :year :doesnt-exist :content-type))");
        assert!(h.contains("<th>Title</th><th>Year</th><th>Doesnt Exist</th><th>Content Type</th>"), "{h}");
        assert!(h.contains("<tr><td>Akira</td><td>1988</td><td></td><td>text/vnd.coqui</td></tr>"), "{h}");
        // labels and bare keys mix
        let h = table_of(&conn, "(notes->table (select-notes :tag \"film\") :fields '(:title :doesnt-exist \"Likely Blank?\" :year))");
        assert!(h.contains("<th>Title</th><th>Likely Blank?</th><th>Year</th>") && h.contains("<td>Heat</td><td></td><td>1995</td>"), "{h}");
    }

    #[test]
    fn a_missing_field_is_blank_and_a_false_one_says_false() {
        let conn = select_library();
        let h = table_of(&conn, "(notes->table (list (note \"Akira\") (note \"Ghost\") (note \"Heat\")) :fields '(:title :watched))");
        assert!(h.contains("<td>Akira</td><td>true</td>") && h.contains("<td>Ghost</td><td>false</td>") && h.contains("<td>Heat</td><td></td>"), "{h}");
        let h = table_of(&conn, "(notes->table (select-notes :tag \"anime\") :fields '(:title :tags :created))");
        assert!(h.contains("<td>Akira</td><td>anime, classic</td><td>20"), "{h}");
    }

    #[test]
    fn a_table_can_have_no_header_an_empty_message_and_its_own_cells() {
        let conn = select_library();
        let h = table_of(&conn, "(notes->table (select-notes :tag \"anime\") :fields '(:title) :header #f)");
        assert_eq!(h, "<table><tbody><tr><td>Akira</td></tr><tr><td>Ghost</td></tr></tbody></table>");
        assert_eq!(
            table_of(&conn, "(notes->table (select-notes :tag \"none\") :fields '(:title) :empty-message \"No Anime Found.\")"),
            "<p>No Anime Found.</p>"
        );
        // no message: an empty table, still with its header
        assert_eq!(
            table_of(&conn, "(notes->table (select-notes :tag \"none\") :fields '(:title \"T\"))"),
            "<table><thead><tr><th>T</th></tr></thead><tbody></tbody></table>"
        );
        // :on-cell is told the row (from 1), the column and the raw value, and gives the cell
        let h = table_of(
            &conn,
            "(notes->table (select-notes :tag \"anime\") :fields '(:title :year :doesnt-exist)
               :on-cell (lambda (row col v)
                 (cond [(equal? col :title) (link :to v)]
                       [(equal? col :year) (strong (+ v row))]
                       [else (if v \"?\" \"none\")])))",
        );
        assert!(h.contains("<td><a data-target=\"Akira\" href=\"#\">Akira</a></td><td><strong>1989</strong></td><td>none</td>"), "{h}");
        assert!(h.contains("<td><strong>1997</strong></td>"), "the second row is row 2: {h}");
    }

    #[test]
    fn on_cell_can_write_times_with_time_format() {
        let conn = select_library();
        let h = table_of(
            &conn,
            "(notes->table (select-notes :tag \"anime\") :fields '(:title :created :missing)
               :on-cell (lambda (row col v)
                 (if (or (equal? col :created) (equal? col :missing)) (time-format v \"%Y\") v)))",
        );
        // created is now, so its year is this year's; a note without the field gets a blank
        let year = jiff::Timestamp::now().to_zoned(jiff::tz::TimeZone::system()).strftime("%Y").to_string();
        assert!(h.contains(&format!("<td>Akira</td><td>{year}</td><td></td>")), "{h}");
    }

    #[test]
    fn a_markdown_note_is_shown_and_takes_part_in_nothing() {
        let conn = crate::db::open_scratch().unwrap();
        save(&conn, "t", "Target", "x", &[], &[]);
        let md = "# Hi\n\n[[Target]] [x](Target) <link to=\"Target\"/>\n\n- [ ] box\n\n<script>(link :to \"Target\")</script>";
        write_note_refreshing(
            &conn,
            &NoteIn {
                content: md.into(),
                content_type: crate::content_type::MARKDOWN.into(),
                fields: vec![FieldIn { name: "f".into(), text: "**b** <link to=\"Target\"/>".into() }],
                ..with_fields_titled("m", "Mark", &[])
            },
        )
        .unwrap();
        // shown as Markdown, scripts and tags and wiki links as typed text
        let h = render_page(Some(&conn), md, crate::content_type::MARKDOWN, Some("m"));
        assert!(h.starts_with("<h1>Hi</h1>") && h.contains("&lt;script&gt;") && h.contains("[[Target]]"), "{h}");
        assert!(!h.contains("data-target") && !h.contains("data-task") && h.contains("disabled"), "{h}");
        // no edges from the text (the field is markup as always, so it has the one), and no dependency rows
        let edges: Vec<(String, String)> = conn
            .prepare("SELECT kind, written FROM note_edge WHERE src_id = 'm'")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(edges, [("link".to_string(), "Target".to_string())], "only the field's link: {edges:?}");
        assert!(dep_rows(&conn, "m").is_empty());
        // a rename leaves the Markdown text alone
        save(&conn, "t", "Renamed", "x", &[], &[]);
        assert_eq!(load_note(&conn, "m").unwrap().unwrap().content, md);
        // included in a note, it is shown as typed; its tasks cannot be ticked
        save(&conn, "h2", "Host2", "<transclude note=\"Mark\"/>", &[], &[]);
        let h = shown(&conn, "h2", "<transclude note=\"Mark\"/>");
        assert!(h.starts_with("<pre># Hi") && !h.contains("<h1>"), "{h}");
        assert!(toggle_task(&conn, "m", 0, true).unwrap_err().contains("no task boxes"));
        // its fields are markup as in every note
        let h = shown(&conn, "h2", "<view note=\"Mark\" field=\"f\"/>");
        assert!(h.contains("<strong>b</strong>"), "{h}");
        // and no script of it runs
        assert_eq!(run_script_in(&conn, "m", "(+ 1 2)"), "3", "scripts still run where they are Note text");
        assert!(script_edges(&conn, "m").is_empty());
    }

    #[test]
    fn deleting_a_note_removes_it_and_what_hangs_off_it_and_refreshes_its_readers() {
        let conn = crate::db::open_scratch().unwrap();
        save(&conn, "a", "Alpha", "see <link to=\"Beta\"/>", &["x"], &[("n", "1")]);
        save(&conn, "b", "Beta", "x", &["x"], &[]);
        // Index lists whoever is tagged x and looks Beta up by title
        save(&conn, "i", "Index", "<script>(map (lambda (n) (link :to (note-title n))) (select-notes :tag \"x\"))</script><script>(if (note \"Beta\") \"\" \"\")</script>", &[], &[]);
        assert_eq!(script_edges(&conn, "i").len(), 2);
        remove_note(&conn, "b").unwrap();
        assert!(load_note(&conn, "b").unwrap().is_none());
        // the link to it stays as written and dangles
        let dangling: i64 = conn.query_row("SELECT count(*) FROM note_edge WHERE src_id = 'a' AND written = 'Beta' AND dst_id IS NULL", [], |r| r.get(0)).unwrap();
        assert_eq!(dangling, 1);
        // the page that queried for it no longer lists it
        assert_eq!(script_edges(&conn, "i"), [("Alpha".to_string(), Some("a".to_string()))]);
        // its own rows are gone, and the others' are not
        for table in ["note_tag", "note_field", "note_edge", "note_dep"] {
            let col = if table == "note_tag" || table == "note_field" { "note_id" } else { "src_id" };
            let n: i64 = conn.query_row(&format!("SELECT count(*) FROM {table} WHERE {col} = 'b'"), [], |r| r.get(0)).unwrap();
            assert_eq!(n, 0, "{table}");
        }
        assert!(load_note(&conn, "a").unwrap().is_some());
        // a note that takes the title settles the dangling link again
        save(&conn, "b2", "Beta", "x", &[], &[]);
        let settled: Option<String> = conn.query_row("SELECT dst_id FROM note_edge WHERE src_id = 'a' AND written = 'Beta'", [], |r| r.get(0)).unwrap();
        assert_eq!(settled.as_deref(), Some("b2"));
        // deleting what is not there says so
        assert!(remove_note(&conn, "b").unwrap_err().contains("gone"));
    }

    #[test]
    fn an_on_cell_that_hands_back_the_value_works_for_every_kind_of_value() {
        let conn = select_library();
        write_note(&conn, &NoteIn { content: "x".into(), ..with_fields_titled("w", "Waits", &[("when", "2026-03-01"), ("n", "4")]) }).unwrap();
        // the plainest on-cell there is: show what you were given
        let h = table_of(
            &conn,
            "(notes->table (list (note \"Akira\") (note \"Ghost\") (note \"Heat\") (note \"Waits\"))
               :fields '(:title :year :watched :tags :when :nothing)
               :on-cell (lambda (row col data) data))",
        );
        assert!(!h.contains("class=\"error\""), "{h}");
        // numbers and text as they are; a missing field, and a false one, blank; true as true
        assert!(h.contains("<td>Akira</td><td>1988</td><td>true</td><td>anime, classic</td><td></td><td></td>"), "{h}");
        assert!(h.contains("<td>Ghost</td><td>1995</td><td></td><td>anime</td>"), "false is blank here: {h}");
        assert!(h.contains("<td>Heat</td><td>1995</td><td></td><td>film</td>"), "{h}");
        // a time field is its start, as text
        let waits = h.split("<td>Waits</td>").nth(1).unwrap();
        assert!(waits.contains("Z</td>"), "{waits}");
        // a returned node or a list of nodes is still a node
        let h = table_of(&conn, "(notes->table (list (note \"Akira\")) :fields '(:title) :on-cell (lambda (r c d) (list (strong d) \"!\")))");
        assert!(h.contains("<td><strong>Akira</strong>!</td>"), "{h}");
    }

    #[test]
    fn a_table_starts_in_the_order_asked_with_missing_values_last() {
        let conn = select_library();
        let titles = |opts: &str| {
            let h = table_of(&conn, &format!("(notes->table (list (note \"Here\") (note \"Ghost\") (note \"Akira\")) :fields '(:title :year) {opts})"));
            h.split("<tr><td>").skip(1).map(|r| r.split('<').next().unwrap().to_string()).collect::<Vec<_>>().join(",")
        };
        assert_eq!(titles(""), "Here,Ghost,Akira", "as given");
        assert_eq!(titles(":sort :year"), "Akira,Ghost,Here");
        assert_eq!(titles(":sort '(:year :desc)"), "Ghost,Akira,Here", "a missing value stays last either way");
        assert_eq!(titles(":sort :title"), "Akira,Ghost,Here");
        assert_eq!(titles(":sort '(:title :desc)"), "Here,Ghost,Akira");
    }

    #[test]
    fn notes_to_table_says_what_is_wrong() {
        let conn = select_library();
        for (bad, says) in [
            ("(notes->table (select-notes :tag \"x\"))", "needs :fields"),
            ("(notes->table (select-notes :tag \"x\") :fields '(:title) :colour 1)", "no option :colour"),
            ("(notes->table (select-notes :tag \"x\") :fields '(\"Title\"))", "lists keywords"),
            ("(notes->table '(1 2) :fields '(:title))", "every row must be a note"),
            ("(notes->table 5 :fields '(:title))", "list of notes"),
            ("(notes->table (select-notes) :fields)", "needs a value"),
            ("(notes->table (select-notes) :fields (:title))", "keyword"),
        ] {
            let out = table_of(&conn, bad);
            assert!(out.contains("class=\"error\"") && out.contains(says), "{bad}: {out}");
        }
    }

    #[test]
    fn with_no_source_select_looks_at_every_note() {
        let conn = select_library();
        let titles = |q: &str| run_script(&conn, &format!("(map note-title {q})"));
        assert_eq!(titles("(select-notes :tag \"anime\")"), titles("(select-notes *all-notes* :tag \"anime\")"));
        assert_eq!(titles("(select-notes :tag \"anime\")"), "(\"Akira\" \"Ghost\")");
        assert_eq!(titles("(select-notes)"), "(\"Akira\" \"Ghost\" \"Heat\" \"Here\")");
        assert_eq!(titles("(select-notes (select-notes :tag \"anime\") :field :year 1995)"), "(\"Ghost\")");
    }

    /// Save a note the way the app does: and bring up to date what depends on it.
    fn save(conn: &Connection, id: &str, title: &str, content: &str, tags: &[&str], fields: &[(&str, &str)]) {
        write_note_refreshing(
            conn,
            &NoteIn { content: content.into(), tags: tags.iter().map(|t| t.to_string()).collect(), ..with_fields_titled(id, title, fields) },
        )
        .unwrap();
    }

    fn with_fields_titled(id: &str, title: &str, fields: &[(&str, &str)]) -> NoteIn {
        NoteIn { id: id.into(), title: title.into(), ..with_fields(id, title, fields) }
    }

    /// The links a note's scripts made: what was written, and which note it meant.
    fn script_edges(conn: &Connection, src: &str) -> Vec<(String, Option<String>)> {
        conn.prepare("SELECT written, dst_id FROM note_edge WHERE src_id = ?1 AND kind = 'script' ORDER BY ord")
            .unwrap()
            .query_map([src], |r| Ok((r.get(0).unwrap(), r.get(1).unwrap())))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    }

    fn dep_rows(conn: &Connection, src: &str) -> Vec<(String, String)> {
        conn.prepare("SELECT kind, key FROM note_dep WHERE src_id = ?1 ORDER BY kind, key")
            .unwrap()
            .query_map([src], |r| Ok((r.get(0).unwrap(), r.get(1).unwrap())))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    }

    #[test]
    fn a_link_a_script_makes_is_an_edge_of_its_page() {
        let conn = crate::db::open_scratch().unwrap();
        save(&conn, "t", "Target", "x", &[], &[]);
        save(&conn, "p", "Page", "<script>\n(link :to \"Target\")\n</script> and <script>(link :to \"Later\")</script>", &[], &[]);
        assert_eq!(script_edges(&conn, "p"), [("Later".to_string(), None), ("Target".to_string(), Some("t".to_string()))]);
        // written links are not mixed in, and a query about links sees both kinds
        assert_eq!(run_script_in(&conn, "p", "(map note-title (select-notes :linked-to \"Target\"))"), "(\"Page\")");
        // a note taking the title a script link waits for settles it
        save(&conn, "l", "Later", "x", &[], &[]);
        assert_eq!(script_edges(&conn, "p")[0], ("Later".to_string(), Some("l".to_string())));
        // take the scripts away: the edges and the rows go
        save(&conn, "p", "Page", "no scripts now", &[], &[]);
        assert!(script_edges(&conn, "p").is_empty() && dep_rows(&conn, "p").is_empty());
    }

    fn run_script_in(conn: &Connection, id: &str, body: &str) -> String {
        let page = shown(conn, id, &format!("<script>\n{body}\n</script>"));
        page.strip_prefix("<pre class=\"result\">").and_then(|p| p.strip_suffix("</pre>")).map(|p| p.replace("&quot;", "\"")).unwrap_or(page)
    }

    #[test]
    fn a_page_with_no_script_has_no_dependency_rows() {
        let conn = crate::db::open_scratch().unwrap();
        save(&conn, "p", "Page", "just **text** and <link to=\"X\"/>", &[], &[]);
        assert!(dep_rows(&conn, "p").is_empty());
        save(&conn, "q", "Q", "<script>(+ 1 2)</script>", &[], &[]);
        assert!(script_edges(&conn, "q").is_empty());
    }

    #[test]
    fn a_page_is_redone_when_a_note_it_queried_enters_or_leaves_the_query() {
        let conn = crate::db::open_scratch().unwrap();
        save(&conn, "p", "Index", "<script>(map (lambda (n) (link :to (note-title n))) (select-notes :tag \"x\"))</script>", &[], &[]);
        assert_eq!(dep_rows(&conn, "p").len(), 1, "it ran one query");
        assert!(script_edges(&conn, "p").is_empty());
        save(&conn, "a", "Alpha", "x", &["x"], &[]);
        assert_eq!(script_edges(&conn, "p"), [("Alpha".to_string(), Some("a".to_string()))], "a note entered");
        save(&conn, "b", "Beta", "x", &["x"], &[]);
        assert_eq!(script_edges(&conn, "p").len(), 2);
        save(&conn, "a", "Alpha", "x", &[], &[]);
        assert_eq!(script_edges(&conn, "p"), [("Beta".to_string(), Some("b".to_string()))], "a note left");
        save(&conn, "c", "Gamma", "x", &["y"], &[]);
        assert_eq!(script_edges(&conn, "p").len(), 1, "a note outside the query changes nothing");
    }

    #[test]
    fn a_page_is_redone_when_a_note_it_looked_up_by_title_changes() {
        let conn = crate::db::open_scratch().unwrap();
        let follow = "<script>(if (note \"Pointer\") (link :to (field :target :note (note \"Pointer\"))) \"\")</script>";
        save(&conn, "p", "Page", follow, &[], &[]);
        assert!(script_edges(&conn, "p").is_empty(), "no such note yet");
        assert_eq!(dep_rows(&conn, "p"), [("title".to_string(), "Pointer".to_string())], "a miss is a dependency too");
        save(&conn, "w", "Pointer", "x", &[], &[("target", "Dest")]);
        assert_eq!(script_edges(&conn, "p"), [("Dest".to_string(), None)], "the note appeared");
        save(&conn, "w", "Pointer", "x", &[], &[("target", "Other")]);
        assert_eq!(script_edges(&conn, "p"), [("Other".to_string(), None)], "a field it read changed");
        save(&conn, "w", "Renamed", "x", &[], &[("target", "Other")]);
        assert!(script_edges(&conn, "p").is_empty(), "the note was renamed away");
    }

    #[test]
    fn a_change_carries_on_to_pages_that_ask_about_links() {
        let conn = crate::db::open_scratch().unwrap();
        save(&conn, "d", "Dest", "x", &[], &[]);
        // Q lists whatever links to Dest; P will come to link to it by a script
        save(&conn, "q", "Q", "<script>(map (lambda (n) (link :to (note-title n))) (select-notes :linked-to \"Dest\"))</script>", &[], &[]);
        assert!(script_edges(&conn, "q").is_empty());
        save(&conn, "p", "P", "<script>(link :to \"Dest\")</script>", &[], &[]);
        assert_eq!(script_edges(&conn, "q"), [("P".to_string(), Some("p".to_string()))], "P's new computed link reached Q");
    }

    #[test]
    fn pages_that_ask_about_each_other_settle() {
        let conn = crate::db::open_scratch().unwrap();
        let about = |t: &str| format!("<script>(map (lambda (n) (link :to (note-title n))) (select-notes :linked-to \"{t}\"))</script>");
        save(&conn, "a", "A", &about("B"), &[], &[]);
        save(&conn, "b", "B", &about("A"), &[], &[]);
        save(&conn, "c", "C", "<script>(link :to \"A\")</script><script>(link :to \"B\")</script>", &[], &[]);
        // it ended, and the answers are right: B and A are linked to by C, and each lists the one that links to it
        assert_eq!(script_edges(&conn, "a"), [("C".to_string(), Some("c".to_string()))]);
        assert_eq!(script_edges(&conn, "b").len(), 1);
    }

    /// Not a test: `cargo test --release timing -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn timing() {
        use std::time::Instant;
        let conn = crate::db::open_scratch().unwrap();
        let t = Instant::now();
        crate::script::warm();
        let _ = run_script_in(&conn, "none", "(+ 1 2)");
        println!("first script (engine template + prelude): {:?}", t.elapsed());
        let t = Instant::now();
        for _ in 0..20 {
            run_script_in(&conn, "none", "(+ 1 2)");
        }
        println!("a trivial script: {:?} each", t.elapsed() / 20);
        let t = Instant::now();
        for i in 0..50 {
            save(&conn, &format!("p{i}"), &format!("Page{i}"), "<script>(map (lambda (n) (link :to (note-title n))) (select-notes :tag \"x\"))</script>", &[], &[]);
        }
        println!("50 saves of a page with a script: {:?} each", t.elapsed() / 50);
        let t = Instant::now();
        save(&conn, "a", "Alpha", "x", &["x"], &[]);
        println!("one save that refreshes 50 dependent pages: {:?}", t.elapsed());
        let t = Instant::now();
        for i in 0..50 {
            save(&conn, &format!("n{i}"), &format!("Note{i}"), "plain text", &[], &[]);
        }
        println!("50 saves of a plain note (no dependents match): {:?} each", t.elapsed() / 50);
        let t = Instant::now();
        let _ = shown(&conn, "p0", "<script>(map (lambda (n) (link :to (note-title n))) (select-notes :tag \"x\"))</script>");
        println!("showing one page with a script: {:?}", t.elapsed());
    }

    #[test]
    fn prettify_toggles_only_the_code_of_scripts() {
        let src = "lambda in prose <= here\n\n<script>\n(map (lambda (x) (sqrt x)) '(1 4)) ; lambda\n</script>\n\n`<script>(lambda)</script>`\n\n<code>\n<script>(lambda)</script>\n</code>\n\n<script>(display \"lambda\") (if (<= 1 2) 1 2)</script>";
        let pretty = format_note(src, crate::content_type::NOTE);
        assert!(pretty.starts_with("lambda in prose <= here"), "prose is not code: {pretty}");
        assert!(pretty.contains("(map (λ (x) (√ x)) '(1 4)) ; lambda"), "{pretty}");
        assert!(pretty.contains("(display \"lambda\") (if (≤ 1 2) 1 2)"), "{pretty}");
        assert!(pretty.contains("`<script>(lambda)</script>`") && pretty.contains("<code>\n<script>(lambda)</script>\n</code>"), "not a script: {pretty}");
        // the same chord again goes back, to exactly what was written
        assert_eq!(format_note(&pretty, crate::content_type::NOTE), src);
        // plain text has no scripts
        assert_eq!(format_note("<script>(lambda)</script>", "text/plain"), "<script>(lambda)</script>");
    }

    #[test]
    fn the_formatter_lines_up_tables_of_the_note_and_leaves_the_rest_alone() {
        let src = "intro\n\n| Item | Price | Total |\n|---|---:|---|\n| Pens | 1.5 | = (* B2 2) |\n| Paper | 4 | = (SUM B) |\n\n> | q | r |\n> |---|---|\n> | long cell | x |\n\n<code>\n| code | x |\n|---|---|\n</code>\n\n<script>(lambda (x) x)</script>\n\n| a | b |\n|---|---|\n| 1 | 22 |";
        let out = format_note(src, crate::content_type::NOTE);
        assert!(
            out.contains("| Item  | Price | Total      |\n|-------|------:|------------|\n| Pens  |   1.5 | = (* B2 2) |\n| Paper |     4 | = (SUM B)  |"),
            "{out}"
        );
        // a table in a quote, one in a `<code>` block, and the prose are as they were
        assert!(out.starts_with("intro\n\n") && out.contains("> | q | r |\n> |---|---|\n> | long cell | x |") && out.contains("<code>\n| code | x |\n|---|---|\n</code>"), "{out}");
        // the scripts are toggled in the same press, and the last table has no newline after it
        assert!(out.contains("<script>(λ (x) x)</script>") && out.ends_with("| 1 | 22 |"), "{out}");
        // lined up already: the second press only toggles the symbols back
        assert_eq!(format_note(&out, crate::content_type::NOTE), out.replace("(λ (x) x)", "(lambda (x) x)"));
        // the page is the same, with the formulas giving the same answers
        let page = |t: &str| crate::node::to_html(&{
            let mut tree = crate::markup::parse(t);
            crate::markup::resolve(&mut tree, &crate::markup::NoVault, None, &mut Vec::new());
            tree
        });
        assert_eq!(page(&out.replace("(λ (x) x)", "(lambda (x) x)")), page(src));
        assert_eq!(format_note("| a | b |\n|---|---|\n| 1 | 22 |", "text/plain"), "| a | b |\n|---|---|\n| 1 | 22 |");
    }

    #[test]
    fn a_script_with_symbols_runs_like_one_with_words() {
        let conn = select_library();
        assert_eq!(run_script(&conn, "(map (λ (n) (note-title n)) (select-notes :tag \"film\"))"), "(\"Heat\")");
        assert_eq!(run_script(&conn, "(if (≤ 1 2) \"yes\" \"no\")"), "yes");
        assert_eq!(run_script(&conn, "(√ 16)"), "4");
    }

    const TASKS: &str = "# Todo\n\n* [ ] milk\n* [x] bread\n** [ ] nested\n* plain item";

    fn task_boxes(conn: &Connection, id: &str) -> String {
        shown(conn, id, &load_note(conn, id).unwrap().unwrap().content)
    }

    #[test]
    fn a_task_box_is_a_checkbox_that_knows_where_it_is_in_the_note() {
        let conn = crate::db::open_scratch().unwrap();
        save(&conn, "t", "Todo", TASKS, &[], &[]);
        let h = task_boxes(&conn, "t");
        let at = |needle: &str| TASKS.find(needle).unwrap();
        assert!(h.contains(&format!("<input type=\"checkbox\" data-task-at=\"{}\" data-task-note=\"t\"> milk", at("[ ] milk"))), "{h}");
        assert!(h.contains(&format!("<input type=\"checkbox\" data-task-at=\"{}\" checked=\"\" data-task-note=\"t\"> bread", at("[x] bread"))), "{h}");
        assert!(h.contains("<li>plain item</li>"), "an item with no box has none: {h}");
        assert!(h.contains("<li data-task=\"open\">"), "{h}");
    }

    #[test]
    fn ticking_a_box_changes_the_marker_in_the_note_and_counts_as_an_edit() {
        let conn = crate::db::open_scratch().unwrap();
        save(&conn, "t", "Todo", TASKS, &[], &[("owner", "me")]);
        let before: (i64, String) = conn.query_row("SELECT revision, modified FROM notes WHERE id = 't'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let out = toggle_task(&conn, "t", TASKS.find("[ ] milk").unwrap(), true).unwrap();
        assert_eq!(out.content, TASKS.replace("[ ] milk", "[x] milk"));
        let after: (i64, String) = conn.query_row("SELECT revision, modified FROM notes WHERE id = 't'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert!(after.0 == before.0 + 1 && after.1 > before.1, "a new revision and modified time: {before:?} {after:?}");
        assert_eq!(out.fields.len(), 1, "the rest of the note is kept");
        // and back, including a nested one and an upper-case X
        let out = toggle_task(&conn, "t", TASKS.find("[x] bread").unwrap(), false).unwrap();
        assert!(out.content.contains("* [ ] bread") && out.content.contains("[x] milk"));
        let out = toggle_task(&conn, "t", TASKS.find("[ ] nested").unwrap(), true).unwrap();
        assert!(out.content.contains("** [x] nested"));
        // asking for the state it already has changes nothing
        let rev = conn.query_row("SELECT revision FROM notes WHERE id = 't'", [], |r| r.get::<_, i64>(0)).unwrap();
        toggle_task(&conn, "t", TASKS.find("[ ] milk").unwrap_or(0), true).ok();
        assert_eq!(conn.query_row("SELECT revision FROM notes WHERE id = 't'", [], |r| r.get::<_, i64>(0)).unwrap(), rev);
    }

    #[test]
    fn a_position_that_is_not_a_task_marker_changes_nothing() {
        let conn = crate::db::open_scratch().unwrap();
        save(&conn, "t", "Todo", TASKS, &[], &[]);
        for at in [0, 3, TASKS.find("milk").unwrap(), TASKS.find("plain").unwrap(), 10_000] {
            let e = toggle_task(&conn, "t", at, true).unwrap_err();
            assert!(e.contains("no longer there"), "{at}: {e}");
        }
        assert_eq!(load_note(&conn, "t").unwrap().unwrap().content, TASKS);
        // a note that changed since the page was drawn: the old position now points elsewhere
        let old = TASKS.find("[ ] milk").unwrap();
        save(&conn, "t", "Todo", &format!("an added line first\n\n{TASKS}"), &[], &[]);
        assert!(toggle_task(&conn, "t", old, true).is_err());
        assert!(toggle_task(&conn, "nope", 0, true).unwrap_err().contains("gone"));
        save(&conn, "p", "Plain", "* [ ] x", &[], &[]);
        conn.execute("UPDATE notes SET content_type = 'text/plain' WHERE id = 'p'", []).unwrap();
        assert!(toggle_task(&conn, "p", 2, true).unwrap_err().contains("no task boxes"));
    }

    #[test]
    fn a_box_in_an_included_note_changes_that_note_and_a_box_in_a_field_or_a_script_cannot_be_ticked() {
        let conn = crate::db::open_scratch().unwrap();
        save(&conn, "t", "Todo", TASKS, &[], &[("list", "* [ ] in a field")]);
        save(&conn, "h", "Host", "<transclude note=\"Todo\"/>\n\n<view note=\"Todo\" block/>\n\n<view note=\"Todo\" field=\"list\" block/>", &[], &[]);
        let h = task_boxes(&conn, "h");
        // the included and the viewed content belong to Todo
        assert_eq!(h.matches("data-task-note=\"t\"").count(), 6, "{h}");
        assert!(!h.contains("data-task-note=\"h\""), "{h}");
        // the field's box is shown and disabled
        assert!(h.contains("<input type=\"checkbox\" disabled=\"\"> in a field"), "{h}");
        // a box nobody can change, as no note is in scope
        assert!(render_page(Some(&conn), "* [ ] x", crate::content_type::NOTE, None).contains("<input type=\"checkbox\" disabled=\"\"> x"));
    }

    #[test]
    fn select_says_what_is_wrong() {
        let conn = select_library();
        for (bad, says) in [
            ("(select-notes *all-notes* :tags \"x\")", "no keyword :tags"),
            ("(select-notes *all-notes* \"x\")", "expected a keyword"),
            ("(select-notes 5)", "notes to select from"),
            ("(select-notes *all-notes* :tag)", ":tag needs a value"),
            ("(select-notes *all-notes* :sort :colour)", ":sort must be"),
            ("(select-notes *all-notes* :limit -1)", ":limit needs a count"),
        ] {
            let out = run_script(&conn, bad);
            assert!(out.contains(says), "{bad}: {out}");
        }
    }

    #[test]
    fn select_never_runs_text_as_sql() {
        let conn = select_library();
        assert_eq!(run_script(&conn, "(select-notes *all-notes* :tag \"x'); DROP TABLE notes; --\")"), "()");
        assert_eq!(run_script(&conn, "(length (select-notes *all-notes*))"), "4", "the notes are all still there");
    }

    #[test]
    fn view_defaults_the_field_to_content_and_the_note_to_the_current_one() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &NoteIn { content: "# Big\n\nbody **b**".into(), ..with_fields("o", "Other", &[("dose", "5 mg"), ("rich", "see <link to=\"Here\">here</link> and **bold**")]) }).unwrap();
        write_note(&conn, &with_fields("h", "Here", &[("dose", "9 mg")])).unwrap();
        // the current note's field
        assert_eq!(shown(&conn, "h", "Dose: <view field=\"dose\"/>."), "<p>Dose: 9 mg.</p>");
        // another note's field
        assert_eq!(shown(&conn, "h", "Dose: <view note=\"Other\" field=\"dose\"/>."), "<p>Dose: 5 mg.</p>");
        // another note, no field: its content, flowing in the paragraph, so no block syntax
        let inline = shown(&conn, "h", "<view note=\"Other\"/>");
        assert!(inline.starts_with("<p># Big") && inline.contains("<strong>b</strong>"), "{inline}");
        // ...or as the page with the block flag
        let page = shown(&conn, "h", "<view note=\"Other\" block/>");
        assert!(page.starts_with("<h1>Big</h1><p>body <strong>b</strong></p>"), "{page}");
        // a field is markup: its links resolve and its marks apply
        let rich = shown(&conn, "h", "<view note=\"Other\" field=\"rich\"/>");
        assert!(rich.contains("<a data-target=\"Here\" href=\"#\">here</a>") && rich.contains("<strong>bold</strong>"), "{rich}");
    }

    #[test]
    fn view_shows_properties_and_says_nothing_for_a_missing_field() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_content("a", "A <b>", "x")).unwrap();
        assert_eq!(shown(&conn, "a", "t: <view field=\"title\"/>"), "<p>t: A &lt;b&gt;</p>");
        assert!(shown(&conn, "a", "m: <view field=\"modified\"/>").contains("m: 20"));
        assert_eq!(shown(&conn, "a", "x<view field=\"nope\"/>y"), "<p>xy</p>");
        let gone = shown(&conn, "a", "<view note=\"Nowhere\" field=\"f\"/>");
        assert!(gone.contains("class=\"missing\"") && gone.contains("no note titled &quot;Nowhere&quot; yet"), "{gone}");
    }

    #[test]
    fn view_is_blank_without_a_note_or_a_field() {
        let e = crate::markup::parse_full("<view/>").errors;
        assert_eq!(e.len(), 1);
        assert!(e[0].msg.contains("note=") && e[0].msg.contains("field="));
        assert_eq!(crate::markup::parse_full("<view note=\"\"/>").errors.len(), 1);
        assert_eq!(crate::markup::parse_full("<view field=\"tags\"/>").errors.len(), 1, "a built-in that is not shown");
        assert_eq!(crate::markup::parse_full("<view field=\"dose\"/>").errors.len(), 0);
        assert_eq!(crate::markup::parse_full("<view note=\"X\"/>").errors.len(), 0);
    }

    #[test]
    fn a_field_that_shows_itself_or_loops_stops_with_an_error() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("a", "A", &[("f", "a:<view note=\"B\" field=\"g\"/>")])).unwrap();
        write_note(&conn, &with_fields("b", "B", &[("g", "b:<view note=\"A\" field=\"f\"/>"), ("me", "<view field=\"me\"/>")])).unwrap();
        let h = shown(&conn, "a", "<view field=\"f\"/>");
        assert!(h.contains("loops or nests too deeply") && h.contains("a:") && h.contains("b:"), "{h}");
        let own = shown(&conn, "b", "<view field=\"me\"/>");
        assert_eq!(own.matches("loops or nests too deeply").count(), 1, "{own}");
        // showing the note's own content inside its content is a loop too
        write_note(&conn, &with_content("c", "C", "again <view field=\"content\" block/>")).unwrap();
        let c = shown(&conn, "c", "<view field=\"content\" block/>");
        assert_eq!(c.matches("loops or nests too deeply").count(), 1, "{c}");
    }

    #[test]
    fn inputs_in_a_viewed_field_belong_to_the_note_it_came_from() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("w", "Widget", &[("qty", "3"), ("ui", "Qty <input bind=\"qty\"/>")])).unwrap();
        let h = shown(&conn, "other", "<view note=\"Widget\" field=\"ui\"/>");
        assert!(h.contains("data-note=\"w\"") && h.contains("value=\"3\""), "{h}");
    }

    #[test]
    fn a_plain_text_notes_content_is_shown_as_typed() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &NoteIn { content_type: "text/plain".into(), ..with_content("p", "Log", "**not bold** <b>") }).unwrap();
        assert_eq!(shown(&conn, "x", "<view note=\"Log\"/>"), "<p>**not bold** &lt;b&gt;</p>");
        assert_eq!(shown(&conn, "x", "<view note=\"Log\" block/>"), "<pre>**not bold** &lt;b&gt;</pre>");
    }

    #[test]
    fn view_formats_numbers_booleans_text_and_times_by_what_the_value_is() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(
            &conn,
            &NoteIn {
                content: "line one\n**line** two".into(),
                ..with_fields(
                    "a",
                    "A",
                    &[("pi", "3.14159"), ("ratio", "0.256"), ("done", "true"), ("off", "false"), ("when", "2026-11-09T14:30"), ("old", "2000-01-01"), ("txt", "see **this**")],
                )
            },
        )
        .unwrap();
        let v = |src: &str| shown(&conn, "a", src);
        assert_eq!(v("<view field=\"pi\"/>"), "<p>3.14159</p>");
        assert_eq!(v("<view field=\"pi\" format=\"fixed\"/>"), "<p>3.14</p>");
        assert_eq!(v("<view field=\"pi\" format=\"fixed\" digits=\"4\"/>"), "<p>3.1416</p>");
        assert_eq!(v("<view field=\"ratio\" format=\"percent\"/>"), "<p>26%</p>");
        assert_eq!(v("<view field=\"ratio\" format=\"percent\" digits=\"1\"/>"), "<p>25.6%</p>");
        assert_eq!(v("<view field=\"done\" format=\"yesno\"/> <view field=\"off\" format=\"yesno\"/>"), "<p>yes no</p>");
        assert_eq!(v("<view field=\"done\" format=\"check\"/><view field=\"off\" format=\"check\"/>"), "<p>☑☐</p>");
        assert_eq!(v("<view field=\"when\"/>"), "<p>2026-11-09T14:30</p>");
        assert_eq!(v("<view field=\"when\" format=\"time\"/>"), "<p>14:30</p>");
        assert_eq!(v("<view field=\"when\" format=\"datetime\"/>"), "<p>2026-11-09 14:30</p>");
        assert!(v("<view field=\"old\" format=\"relative\"/>").contains("years ago"));
        assert_eq!(v("<view field=\"old\" format=\"date\"/>"), "<p>2000-01-01</p>");
        // created and modified are times, so they have time formats
        assert!(v("<view field=\"modified\" format=\"relative\"/>").contains("just now"));
        assert_eq!(v("<view field=\"modified\" format=\"date\"/>").len(), "<p>2026-11-09</p>".len());
        // text: markup by default, or exactly as typed
        assert_eq!(v("<view field=\"txt\"/>"), "<p>see <strong>this</strong></p>");
        assert_eq!(v("<view field=\"txt\" format=\"plain\"/>"), "<p>see **this**</p>");
        assert_eq!(v("<view field=\"txt\" format=\"code\"/>"), "<p><code>see **this**</code></p>");
        assert_eq!(v("<view field=\"txt\" format=\"code\" block/>"), "<pre><code>see **this**</code></pre>");
        assert_eq!(v("<view field=\"txt\" format=\"plain\" block/>"), "<div style=\"white-space: pre-wrap\">see **this**</div>");
        assert_eq!(v("<view field=\"content\" format=\"plain\" block/>"), "<div style=\"white-space: pre-wrap\">line one\n**line** two</div>");
        // block puts a formatted value in its own paragraph
        assert_eq!(v("a <view field=\"pi\" format=\"fixed\" block/> b"), "<p>a</p><p>3.14</p><p>b</p>");
    }

    #[test]
    fn a_format_from_the_wrong_kind_is_an_error_beside_the_default() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &with_fields("a", "A", &[("n", "5"), ("t", "hello"), ("b", "true"), ("d", "2026-11-09")])).unwrap();
        let v = |src: &str| shown(&conn, "a", src);
        let h = v("<view field=\"n\" format=\"yesno\"/>");
        assert!(h.starts_with("<p>5<span class=\"error\">") && h.contains("`yesno` does not fit n: this holds a number, so use plain, fixed, percent"), "{h}");
        assert!(v("<view field=\"t\" format=\"fixed\"/>").contains("holds text, so use markup, plain, code"));
        assert!(v("<view field=\"b\" format=\"percent\"/>").contains("holds true or false"));
        assert!(v("<view field=\"d\" format=\"markup\"/>").contains("holds a date or time"));
        assert!(v("<view field=\"title\" format=\"date\"/>").contains("class=\"error\""));
        // a title is a name, so it is plain by default, and may be asked for as markup
        write_note(&conn, &with_content("m", "Mark **me**", "x")).unwrap();
        assert_eq!(shown(&conn, "m", "<view field=\"title\"/>"), "<p>Mark **me**</p>");
        assert_eq!(shown(&conn, "m", "<view field=\"title\" format=\"markup\"/>"), "<p>Mark <strong>me</strong></p>");
        // an empty field shows nothing whatever the format
        write_note(&conn, &with_fields("e", "E", &[("n", "")])).unwrap();
        assert_eq!(shown(&conn, "e", "x<view field=\"n\" format=\"fixed\"/>y"), "<p>xy</p>");
    }

    #[test]
    fn view_checks_its_format_and_digits_when_it_is_read() {
        let errs = |src: &str| crate::markup::parse_full(src).errors;
        assert_eq!(errs("<view field=\"a\" format=\"fixed\" digits=\"3\"/>").len(), 0);
        assert_eq!(errs("<view field=\"a\" format=\"bold\"/>").len(), 1);
        assert!(errs("<view field=\"a\" format=\"bold\"/>")[0].msg.contains("use one of"));
        assert_eq!(errs("<view field=\"a\" format=\"fixed\" digits=\"x\"/>").len(), 1);
        assert_eq!(errs("<view field=\"a\" format=\"fixed\" digits=\"21\"/>").len(), 1);
        assert_eq!(errs("<view field=\"a\" format=\"fixed\" digits=\"-1\"/>").len(), 1);
    }

    #[test]
    fn the_note_list_is_every_note_by_title_with_untitled_ones_last() {
        let conn = crate::db::open_scratch().unwrap();
        assert!(list_notes_in(&conn).unwrap().is_empty());
        write_note(&conn, &with_content("c", "cherry", "x")).unwrap();
        write_note(&conn, &with_content("u", "", "x")).unwrap();
        write_note(&conn, &with_content("b", "Banana", "x")).unwrap();
        write_note(&conn, &with_content("a", "apple", "x")).unwrap();
        let list = list_notes_in(&conn).unwrap();
        let titles: Vec<&str> = list.iter().map(|n| n.title.as_str()).collect();
        assert_eq!(titles, ["apple", "Banana", "cherry", ""]);
        assert_eq!(list[3].id, "u");
        write_note(&conn, &with_content("a", "zebra", "x")).unwrap();
        assert_eq!(list_notes_in(&conn).unwrap().iter().map(|n| n.title.as_str()).collect::<Vec<_>>(), ["Banana", "cherry", "zebra", ""]);
    }

    #[test]
    fn icon_field_resolves_to_an_image_note_and_follows_renames() {
        let conn = crate::db::open_scratch().unwrap();
        conn.execute(
            "INSERT INTO notes (id, title, content, content_type, data, created, modified) VALUES ('img1', 'pic.png', '', 'image/png', X'89504E47', '2026-01-01', '2026-01-01')",
            [],
        )
        .unwrap();
        write_note(&conn, &with_content("plain", "Plain", "text")).unwrap();
        write_note(&conn, &NoteIn {
            id: "n1".into(),
            title: "WithIcon".into(),
            content: "hi".into(),
            content_type: crate::content_type::NOTE.into(),
            tags: vec![],
            fields: vec![FieldIn { name: "icon".into(), text: "pic.png".into() }],
        })
        .unwrap();
        write_note(&conn, &NoteIn {
            id: "n2".into(),
            title: "BadIcon".into(),
            content: "hi".into(),
            content_type: crate::content_type::NOTE.into(),
            tags: vec![],
            fields: vec![FieldIn { name: "icon".into(), text: "Plain".into() }],
        })
        .unwrap();
        write_note(&conn, &NoteIn {
            id: "n3".into(),
            title: "MissingIcon".into(),
            content: "hi".into(),
            content_type: crate::content_type::NOTE.into(),
            tags: vec![],
            fields: vec![FieldIn { name: "icon".into(), text: "nope.png".into() }],
        })
        .unwrap();

        let list = list_notes_in(&conn).unwrap();
        let icon_of = |id: &str| list.iter().find(|n| n.id == id).unwrap().icon.clone();
        assert_eq!(icon_of("n1"), Some("img1".into()));
        assert_eq!(icon_of("n2"), None, "a non-image note falls back");
        assert_eq!(icon_of("n3"), None, "a missing note falls back");

        // renaming the image note updates `icon` fields referentially
        write_note(&conn, &NoteIn {
            id: "img1".into(),
            title: "avatar.png".into(),
            content: String::new(),
            content_type: "image/png".into(),
            tags: vec![],
            fields: vec![],
        })
        .unwrap();
        let reloaded = load_note(&conn, "n1").unwrap().unwrap();
        assert_eq!(reloaded.fields.iter().find(|f| f.name == "icon").unwrap().text, "avatar.png");
        let list = list_notes_in(&conn).unwrap();
        assert_eq!(list.iter().find(|n| n.id == "n1").unwrap().icon, Some("img1".into()));

        // `icon:<name>` passes through when it is a valid icon name
        write_note(&conn, &NoteIn {
            id: "n4".into(),
            title: "PhosphorIcon".into(),
            content: "hi".into(),
            content_type: crate::content_type::NOTE.into(),
            tags: vec![],
            fields: vec![FieldIn { name: "icon".into(), text: "icon:book-open".into() }],
        })
        .unwrap();
        let list = list_notes_in(&conn).unwrap();
        assert_eq!(list.iter().find(|n| n.id == "n4").unwrap().icon, Some("icon:book-open".into()));
    }
}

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
mod tests;

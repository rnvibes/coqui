//! Writes a script asks for: `coqui:write` and its kin in a REPL note, and the tools a chat's scripts define. A write is
//! a `Request` (a note and an `Edit`); `apply` checks every request, then applies them all in one transaction, or none.
//! Nothing is queued: a request is applied when it is made, and the REPL's log is the record of it.
//!
//! Guarantees, each covered by a test:
//! - The requests of one input are applied together or not at all.
//! - A note is written whole: two requests for one note are one write of it.
//! - A field the app relies on (`coqui:`) or a built-in property cannot be renamed, and an image note cannot be written.
//! - The requests are bounded in number and in the text they carry.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::note::{load_note, write_note, FieldIn, NoteIn, RESERVED};

/// The most requests one input may make.
pub const MAX_EVENTS: usize = 10_000;
/// The most text one input's requests may carry.
pub const MAX_BYTES: usize = 10 * 1024 * 1024;
/// The field that says where a note may appear.
pub const PERMISSIONS_FIELD: &str = crate::mcp::PERMISSIONS_FIELD;

/// What a write does. Field values are the text a field is saved from, so they are typed the way saving types them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Edit {
    /// Replace the note's text.
    Write(String),
    /// Add to the end of the note's text.
    Append(String),
    /// Set a field (a note keeps one value for each field name), making it if the note has none.
    WriteField { field: String, value: String },
    /// Give a field of the note's own another name, keeping its value and its place.
    RenameField { from: String, to: String },
}

impl Edit {
    fn field(&self) -> Option<&str> {
        match self {
            Edit::WriteField { field, .. } | Edit::RenameField { from: field, .. } => Some(field),
            _ => None,
        }
    }

    /// How much text it carries.
    fn bytes(&self) -> usize {
        match self {
            Edit::Write(t) | Edit::Append(t) => t.len(),
            Edit::WriteField { field, value } => field.len() + value.len(),
            Edit::RenameField { from, to } => from.len() + to.len(),
        }
    }

    /// Whether it can be done to the note as it is now.
    fn check(&self, work: &NoteIn) -> Result<(), String> {
        let Edit::RenameField { from, to } = self else { return Ok(()) };
        let user_field = |n: &str| !n.trim().is_empty() && !RESERVED.contains(&n.trim()) && !n.trim().starts_with("coqui:");
        if !user_field(from) || !user_field(to) {
            return Err("only a field of your own can be renamed, to a name of your own: not a built-in property (title, id, ...) and not a `coqui:` field, which the app relies on".into());
        }
        let has = |n: &str| work.fields.iter().any(|f| f.name.trim() == n.trim());
        if !has(from) {
            return Err(format!("\"{}\" has no field `{from}` to rename", work.title));
        }
        if from.trim() != to.trim() && has(to) {
            return Err(format!("\"{}\" already has a field `{to}`", work.title));
        }
        Ok(())
    }

    fn apply(&self, work: &mut NoteIn) {
        match self {
            Edit::Write(t) => work.content = t.clone(),
            Edit::Append(t) => work.content.push_str(t),
            Edit::WriteField { field, value } => match work.fields.iter_mut().find(|f| f.name.trim() == field) {
                Some(f) => f.text = value.clone(),
                None => work.fields.push(FieldIn { name: field.clone(), text: value.clone() }),
            },
            Edit::RenameField { from, to } => {
                if let Some(f) = work.fields.iter_mut().find(|f| f.name.trim() == from) {
                    f.name = to.clone();
                }
            }
        }
    }
}

/// The note a request is for: as the script named it.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Id(String),
    Title(String),
}

/// One thing a script asked for, before it is checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub target: Target,
    pub edit: Edit,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

/// A transaction that takes the write lock at once and rolls back unless it is committed.
struct Tx<'a> {
    conn: &'a Connection,
    done: bool,
}

impl<'a> Tx<'a> {
    fn begin(conn: &'a Connection) -> Result<Self, String> {
        conn.execute_batch("BEGIN IMMEDIATE").map_err(err)?;
        Ok(Tx { conn, done: false })
    }

    fn commit(mut self) -> Result<(), String> {
        self.done = true;
        self.conn.execute_batch("COMMIT").map_err(err)
    }
}

impl Drop for Tx<'_> {
    fn drop(&mut self) {
        if !self.done {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
    }
}

/// The id of the note a request names, if it is in the vault.
fn resolve(conn: &Connection, target: Target) -> Result<String, String> {
    match target {
        Target::Id(id) => match conn.query_row("SELECT id FROM notes WHERE id = ?1", [&id], |r| r.get::<_, String>(0)).optional().map_err(err)? {
            Some(id) => Ok(id),
            None => Err("that note is not in the vault".into()),
        },
        Target::Title(t) => conn
            .query_row("SELECT id FROM notes WHERE title = ?1", [&t], |r| r.get::<_, String>(0))
            .optional()
            .map_err(err)?
            .ok_or_else(|| format!("there is no note titled \"{t}\"")),
    }
}

/// Check every request and apply them all in one transaction. Nothing is applied if any one is wrong or a note cannot be
/// saved. Gives how many notes were written.
pub fn apply(conn: &Connection, requests: Vec<Request>) -> Result<usize, String> {
    if requests.len() > MAX_EVENTS {
        return Err(format!("too many writes in one input (at most {MAX_EVENTS})"));
    }
    let mut drafts: HashMap<String, NoteIn> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut bytes = 0usize;
    for Request { target, edit } in requests {
        let id = resolve(conn, target)?;
        if let Some(field) = edit.field() {
            let name = field.trim();
            if name.is_empty() {
                return Err("a field needs a name".into());
            }
            if RESERVED.contains(&name) {
                return Err(format!("`{name}` is a built-in note property and cannot be written as a field"));
            }
        }
        bytes += edit.bytes();
        if bytes > MAX_BYTES {
            return Err(format!("too much text in one input's writes (at most {} MB)", MAX_BYTES / (1024 * 1024)));
        }
        if !drafts.contains_key(&id) {
            let note = load_note(conn, &id)?.ok_or("that note is gone")?;
            if note.media {
                return Err("an image note cannot be written to".into());
            }
            drafts.insert(
                id.clone(),
                NoteIn {
                    id: id.clone(),
                    title: note.title,
                    content: note.content,
                    content_type: note.content_type,
                    tags: note.tags,
                    fields: note.fields.into_iter().map(|f| FieldIn { name: f.name, text: f.text }).collect(),
                },
            );
            order.push(id.clone());
        }
        let draft = drafts.get_mut(&id).expect("just made");
        edit.check(draft)?;
        edit.apply(draft);
    }
    if order.is_empty() {
        return Ok(0);
    }
    let tx = Tx::begin(conn)?;
    let mut touches = Vec::new();
    for id in &order {
        touches.push((id.clone(), crate::deps::touch(conn, id).ok()));
    }
    for id in &order {
        write_note(conn, &drafts[id])?;
    }
    tx.commit()?;
    for (id, touch) in touches {
        if let Some(touch) = touch {
            if let Err(e) = crate::deps::refresh_after_write(conn, &id, touch) {
                eprintln!("could not refresh what depends on a note: {e}");
            }
        }
    }
    Ok(order.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(conn: &Connection, id: &str, title: &str, content: &str, fields: &[(&str, &str)]) {
        let n = NoteIn {
            id: id.into(),
            title: title.into(),
            content: content.into(),
            content_type: crate::content_type::NOTE.into(),
            tags: vec![],
            fields: fields.iter().map(|(n, t)| FieldIn { name: n.to_string(), text: t.to_string() }).collect(),
        };
        write_note(conn, &n).unwrap();
    }

    fn body(conn: &Connection, id: &str) -> String {
        load_note(conn, id).unwrap().unwrap().content
    }

    fn fields(conn: &Connection, id: &str) -> Vec<(String, String)> {
        load_note(conn, id).unwrap().unwrap().fields.into_iter().map(|f| (f.name, f.text)).collect()
    }

    fn req(title: &str, edit: Edit) -> Request {
        Request { target: Target::Title(title.into()), edit }
    }

    fn w(t: &str) -> Edit {
        Edit::Write(t.into())
    }

    fn a(t: &str) -> Edit {
        Edit::Append(t.into())
    }

    fn wf(field: &str, value: &str) -> Edit {
        Edit::WriteField { field: field.into(), value: value.into() }
    }

    #[test]
    fn writes_are_applied_when_they_are_made() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "one", &[]);
        assert_eq!(apply(&conn, vec![req("A", a(" two")), req("A", wf("dose", "5"))]).unwrap(), 1, "one note, written once");
        assert_eq!(body(&conn, "a"), "one two");
        assert_eq!(fields(&conn, "a"), vec![("dose".to_string(), "5".to_string())]);
        assert_eq!(apply(&conn, vec![Request { target: Target::Id("a".into()), edit: w("new") }]).unwrap(), 1);
        assert_eq!(body(&conn, "a"), "new");
        assert_eq!(apply(&conn, vec![]).unwrap(), 0);
    }

    #[test]
    fn two_notes_are_written_together_or_not_at_all() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "a", &[]);
        note(&conn, "b", "B", "b", &[]);
        assert_eq!(apply(&conn, vec![req("A", w("A2")), req("B", w("B2"))]).unwrap(), 2);
        assert_eq!((body(&conn, "a"), body(&conn, "b")), ("A2".into(), "B2".into()));
        let e = apply(&conn, vec![req("A", w("A3")), req("Nowhere", w("x"))]).unwrap_err();
        assert!(e.contains("no note titled \"Nowhere\""), "{e}");
        assert_eq!(body(&conn, "a"), "A2", "the first was not applied either");
        let e = apply(&conn, vec![req("A", w("A3")), req("B", Edit::RenameField { from: "x".into(), to: "y".into() })]).unwrap_err();
        assert!(e.contains("no field `x`"), "{e}");
        assert_eq!(body(&conn, "a"), "A2");
    }

    #[test]
    fn a_field_can_be_renamed_only_if_it_is_yours() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "", &[("dose", "5"), ("mg", "6"), ("coqui:x", "1")]);
        let rename = |from: &str, to: &str| apply(&conn, vec![req("A", Edit::RenameField { from: from.into(), to: to.into() })]);
        assert!(rename("coqui:x", "y").unwrap_err().contains("only a field of your own"));
        assert!(rename("dose", "title").unwrap_err().contains("only a field of your own"));
        assert!(rename("dose", "mg").unwrap_err().contains("already has a field"));
        rename("dose", "amount").unwrap();
        assert!(fields(&conn, "a").contains(&("amount".to_string(), "5".to_string())));
    }

    #[test]
    fn a_built_in_property_is_not_a_field_and_a_field_needs_a_name() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "", &[]);
        assert!(apply(&conn, vec![req("A", wf("title", "x"))]).unwrap_err().contains("built-in note property"));
        assert!(apply(&conn, vec![req("A", wf("  ", "x"))]).unwrap_err().contains("needs a name"));
    }

    #[test]
    fn an_image_note_cannot_be_written_to() {
        let conn = crate::db::open_scratch().unwrap();
        conn.execute("INSERT INTO notes (id, title, content, content_type, created, modified, data) VALUES ('img', 'Pic', '', 'image/png', '2026-01-01', '2026-01-01', x'89504e47')", []).unwrap();
        assert!(apply(&conn, vec![req("Pic", w("x"))]).unwrap_err().contains("image"));
    }

    #[test]
    fn the_requests_of_one_input_are_bounded() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "", &[]);
        let many: Vec<Request> = (0..MAX_EVENTS + 1).map(|_| req("A", a("x"))).collect();
        assert!(apply(&conn, many).unwrap_err().contains("too many writes"));
        let big = "x".repeat(MAX_BYTES / 2 + 1);
        assert!(apply(&conn, vec![req("A", a(&big)), req("A", a(&big))]).unwrap_err().contains("too much text"));
        assert_eq!(body(&conn, "a"), "");
    }
}

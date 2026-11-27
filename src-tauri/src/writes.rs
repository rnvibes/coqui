//! Writes a script asks for: `coqui:write` and its kin in a REPL note, and the tools a chat's scripts define. A write is
//! a `Request` (a note and an `Edit`); `apply` checks every request, then applies them all in one transaction, or none.
//! Nothing is queued: a request is applied when it is made, and the REPL's log is the record of it.
//!
//! Guarantees, each covered by a test:
//! - The requests of one input are applied together or not at all.
//! - A note is written whole: two requests for one note are one write of it.
//! - A field the app relies on (`coqui:`) or a built-in property cannot be renamed, and an image note cannot be written.
//! - The requests are bounded in number and in the text they carry.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::note::{load_note, write_note, FieldIn, NoteIn, RESERVED};

/// The most requests one input may make.
pub const MAX_EVENTS: usize = 10_000;
/// The most text one input's requests may carry.
pub const MAX_BYTES: usize = 10 * 1024 * 1024;
/// The field that says where a note may appear.
pub const PERMISSIONS_FIELD: &str = crate::mcp::PERMISSIONS_FIELD;
/// What a note made with no title is called (the first free of `Note`, `Note/1`, ...).
const UNTITLED: &str = crate::note::UNTITLED;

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
    /// Make a note: `Request::target` is its title. Fields are as `WriteField` takes them. `from` is a template to clone
    /// (its text, tags and fields come first, and what is given here goes over them), and `content_type` a type by name.
    Create { content: String, content_type: Option<String>, from: Option<String>, tags: Vec<String>, fields: Vec<(String, String)> },
    /// Give the note another title. The links to it in other notes follow, as they do when it is renamed in the app.
    Retitle(String),
    /// Replace the note's tags with these.
    SetTags(Vec<String>),
    /// Take a field off the note, if it has one of that name.
    RemoveField(String),
    /// Delete the note, for good: no later request of the same input may name it.
    Delete,
}

impl Edit {
    fn field(&self) -> Option<&str> {
        match self {
            Edit::WriteField { field, .. } | Edit::RenameField { from: field, .. } | Edit::RemoveField(field) => Some(field),
            _ => None,
        }
    }

    /// How much text it carries.
    fn bytes(&self) -> usize {
        match self {
            Edit::Write(t) | Edit::Append(t) => t.len(),
            Edit::WriteField { field, value } => field.len() + value.len(),
            Edit::RenameField { from, to } => from.len() + to.len(),
            Edit::Create { content, tags, fields, .. } => content.len() + tags.iter().map(|t| t.len()).sum::<usize>() + fields.iter().map(|(n, v)| n.len() + v.len()).sum::<usize>(),
            Edit::Retitle(t) | Edit::RemoveField(t) => t.len(),
            Edit::SetTags(tags) => tags.iter().map(|t| t.len()).sum(),
            Edit::Delete => 0,
        }
    }

    /// Whether it can be done to the note as it is now.
    fn check(&self, work: &NoteIn) -> Result<(), String> {
        if let Edit::SetTags(tags) = self {
            return match tags.iter().any(|t| t.trim().is_empty()) {
                true => Err("a tag needs a name".into()),
                false => Ok(()),
            };
        }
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
            Edit::Retitle(t) => work.title = t.trim().to_string(),
            Edit::SetTags(tags) => {
                work.tags.clear();
                for t in tags.iter().map(|t| t.trim()) {
                    if !work.tags.iter().any(|x| x == t) {
                        work.tags.push(t.to_string());
                    }
                }
            }
            Edit::RemoveField(name) => work.fields.retain(|f| f.name.trim() != name.trim()),
            Edit::Create { .. } | Edit::Delete => {} // a note is made or deleted, not changed: see `apply`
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

/// The note a `Create` makes, as a draft: from its template if it names one, then what it gives, over it.
fn create(conn: &Connection, title: &str, edit: &Edit) -> Result<NoteIn, String> {
    let Edit::Create { content, content_type, from, tags, fields } = edit else { return Err("not a creation".into()) };
    let id = uuid::Uuid::new_v4().to_string();
    let mut note = match from {
        Some(t) => {
            let tid = crate::note::find_note_id(conn, t)?;
            let template = load_note(conn, &tid)?.ok_or_else(|| format!("no template titled \"{t}\""))?;
            crate::template::clone_of(&template, &id, title)?
        }
        None => NoteIn { id, title: title.to_string(), content: String::new(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields: vec![] },
    };
    if !content.is_empty() {
        note.content = content.clone();
    }
    if let Some(name) = content_type {
        let t = crate::content_type::by_name(name)?;
        if crate::content_type::is_media(&t) {
            return Err("an image note is made by bringing an image in, not by writing one".into());
        }
        note.content_type = t;
    }
    for tag in tags {
        let tag = tag.trim();
        if tag.is_empty() {
            return Err("a tag needs a name".into());
        }
        if !note.tags.iter().any(|t| t == tag) {
            note.tags.push(tag.to_string());
        }
    }
    for (name, value) in fields {
        let name = name.trim();
        if name.is_empty() {
            return Err("a field needs a name".into());
        }
        if RESERVED.contains(&name) {
            return Err(format!("`{name}` is a built-in note property and cannot be written as a field"));
        }
        match note.fields.iter_mut().find(|f| f.name.trim() == name) {
            Some(f) => f.text = value.clone(),
            None => note.fields.push(FieldIn { name: name.to_string(), text: value.clone() }),
        }
    }
    Ok(note)
}

/// Check every request and apply them all in one transaction. Nothing is applied if any one is wrong or a note cannot be
/// saved. Gives how many notes were written or deleted.
pub fn apply(conn: &Connection, requests: Vec<Request>) -> Result<usize, String> {
    if requests.len() > MAX_EVENTS {
        return Err(format!("too many writes in one input (at most {MAX_EVENTS})"));
    }
    let mut drafts: HashMap<String, NoteIn> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut made: HashMap<String, String> = HashMap::new(); // title -> id, of the notes this input makes
    let mut deleted: HashSet<String> = HashSet::new(); // the notes this input deletes
    let mut gone: Vec<String> = Vec::new(); // ...of them, the ones in the vault before it
    let mut bytes = 0usize;
    for Request { target, edit } in requests {
        if let Edit::Create { .. } = &edit {
            bytes += edit.bytes();
            if bytes > MAX_BYTES {
                return Err(format!("too much text in one input's writes (at most {} MB)", MAX_BYTES / (1024 * 1024)));
            }
            let Target::Title(wanted) = &target else { return Err("a note is made by its title".into()) };
            let mut title = wanted.trim().to_string();
            let taken = |t: &str, made: &HashMap<String, String>| made.contains_key(t) || conn.query_row("SELECT 1 FROM notes WHERE title = ?1", [t], |_| Ok(())).optional().ok().flatten().is_some();
            if title.is_empty() {
                title = UNTITLED.to_string();
                let mut n = 0;
                while taken(&title, &made) {
                    n += 1;
                    title = format!("{UNTITLED}/{n}");
                }
            } else if taken(&title, &made) {
                return Err(format!("a note titled \"{title}\" already exists"));
            }
            let note = create(conn, &title, &edit)?;
            made.insert(title, note.id.clone());
            order.push(note.id.clone());
            drafts.insert(note.id.clone(), note);
            continue;
        }
        let id = match &target {
            Target::Title(t) if made.contains_key(t.as_str()) => made[t.as_str()].clone(),
            _ => resolve(conn, target)?,
        };
        if deleted.contains(&id) {
            return Err("that note is deleted by an earlier write of the same input".into());
        }
        if let Edit::Delete = edit {
            // what was asked of it before is dropped with it; a note this input made is simply not made
            drafts.remove(&id);
            order.retain(|o| o != &id);
            made.retain(|_, m| m != &id);
            if load_note(conn, &id)?.is_some() {
                gone.push(id.clone());
            }
            deleted.insert(id);
            continue;
        }
        if let Edit::Retitle(t) = &edit {
            let t = t.trim();
            if t.is_empty() {
                return Err("a note needs a title".into());
            }
            if let Some(problem) = crate::links::title_problem(t) {
                return Err(problem);
            }
            let other = conn.query_row("SELECT id FROM notes WHERE title = ?1", [t], |r| r.get::<_, String>(0)).optional().map_err(err)?;
            if other.is_some_and(|o| o != id) || made.get(t).is_some_and(|m| m != &id) {
                return Err(format!("a note titled \"{t}\" already exists"));
            }
        }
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
    if order.is_empty() && gone.is_empty() {
        return Ok(0);
    }
    let tx = Tx::begin(conn)?;
    let mut touches = Vec::new();
    for id in order.iter().chain(&gone) {
        touches.push((id.clone(), crate::deps::touch(conn, id).ok()));
    }
    for id in &order {
        write_note(conn, &drafts[id])?;
    }
    for id in &gone {
        crate::note::delete_row(conn, id)?;
    }
    tx.commit()?;
    for (id, touch) in touches {
        if let Some(touch) = touch {
            if let Err(e) = crate::deps::refresh_after_write(conn, &id, touch) {
                eprintln!("could not refresh what depends on a note: {e}");
            }
        }
    }
    Ok(order.len() + gone.len())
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

    fn make(title: &str, content: &str) -> Request {
        Request { target: Target::Title(title.into()), edit: Edit::Create { content: content.into(), content_type: None, from: None, tags: vec![], fields: vec![] } }
    }

    #[test]
    fn a_note_is_made_with_the_other_writes_and_can_be_written_to_by_the_same_batch() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "a", &[]);
        assert_eq!(apply(&conn, vec![make("New", "text"), req("New", a(" more")), req("A", w("A2"))]).unwrap(), 2);
        let id = crate::note::find_note_id(&conn, "New").unwrap();
        assert_eq!(body(&conn, &id), "text more");
        assert_eq!(body(&conn, "a"), "A2");
        // a title that is taken, in the vault or in the batch, refuses the whole batch
        let e = apply(&conn, vec![req("A", w("A3")), make("New", "x")]).unwrap_err();
        assert!(e.contains("already exists"), "{e}");
        assert_eq!(body(&conn, "a"), "A2");
        assert!(apply(&conn, vec![make("Same", "1"), make("Same", "2")]).is_err());
        assert!(crate::note::find_note_id(&conn, "Same").is_err());
        // no title: the first free `Note`, `Note/1`, ...
        apply(&conn, vec![make("", "x"), make(" ", "y")]).unwrap();
        assert!(crate::note::find_note_id(&conn, "Note").is_ok() && crate::note::find_note_id(&conn, "Note/1").is_ok());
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

    #[test]
    fn a_delete_goes_with_the_other_writes_and_nothing_names_the_note_after_it() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "a", &[]);
        note(&conn, "b", "B", "b", &[]);
        // a merge: one note takes the other's text, and the other is deleted, together
        assert_eq!(apply(&conn, vec![req("A", a(" and b")), req("B", Edit::Delete)]).unwrap(), 2);
        assert_eq!(body(&conn, "a"), "a and b");
        assert!(load_note(&conn, "b").unwrap().is_none());
        // a delete that cannot be done with the rest is not done either
        note(&conn, "c", "C", "c", &[]);
        assert!(apply(&conn, vec![req("C", Edit::Delete), req("Nowhere", w("x"))]).is_err());
        assert!(load_note(&conn, "c").unwrap().is_some());
        let e = apply(&conn, vec![req("C", Edit::Delete), req("C", w("x"))]).unwrap_err();
        assert!(e.contains("deleted"), "{e}");
        assert!(load_note(&conn, "c").unwrap().is_some());
        // a note made and deleted by one input is not made
        let make = Edit::Create { content: String::new(), content_type: None, from: None, tags: vec![], fields: vec![] };
        assert_eq!(apply(&conn, vec![req("D", make), req("D", Edit::Delete)]).unwrap(), 0);
        assert!(crate::note::find_note_id(&conn, "D").is_err());
    }

    #[test]
    fn a_note_is_retitled_to_a_free_title_and_its_tags_and_fields_are_set() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "", &[("dose", "5"), ("mg", "6")]);
        note(&conn, "b", "B", "see [[A]]", &[]);
        let e = apply(&conn, vec![req("A", Edit::Retitle("B".into()))]).unwrap_err();
        assert!(e.contains("already exists"), "{e}");
        assert!(apply(&conn, vec![req("A", Edit::Retitle("  ".into()))]).is_err());
        let on_a = |edit| Request { target: Target::Id("a".into()), edit };
        apply(&conn, vec![on_a(Edit::Retitle("Aleph".into())), on_a(Edit::SetTags(vec!["x".into(), " x ".into(), "y".into()])), on_a(Edit::RemoveField("dose".into()))]).unwrap();
        let n = load_note(&conn, "a").unwrap().unwrap();
        assert_eq!((n.title.as_str(), n.tags.clone()), ("Aleph", vec!["x".to_string(), "y".to_string()]));
        assert_eq!(fields(&conn, "a"), vec![("mg".to_string(), "6".to_string())]);
        assert_eq!(body(&conn, "b"), "see [[Aleph]]", "the link followed the rename");
        assert!(apply(&conn, vec![req("Aleph", Edit::SetTags(vec!["".into()]))]).is_err());
        assert!(apply(&conn, vec![req("Aleph", Edit::RemoveField("title".into()))]).is_err());
    }
}

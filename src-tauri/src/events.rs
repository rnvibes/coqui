//! The write queue of the RANA prompt.
//!
//! What the prompt writes (`coqui:write` and its kin) does not touch a note. Each write is an immutable event in an
//! ordered queue, and the queue keeps a working copy of every note it has written to, so that the prompt reads its own
//! drafts. `:w` commits: all the drafts are applied in one transaction, or none are. A commit is a batch in the vault's
//! own tables: its events (the audit trail) and each touched note as it was before (so the batch can be undone). Pending
//! events live in memory only: locking the vault or quitting discards them.
//!
//! Guarantees, each covered by a test:
//! - An input's writes are queued all together or not at all.
//! - A commit is all or nothing, and refuses when a note changed after it was first written to (nothing is overwritten).
//! - Every commit can be undone: one that could not be is refused. An undo refuses when a note changed after the commit.
//! - The queue is bounded in events and bytes, and the undo history in bytes.
//! - Only the prompt can make requests (see `script.rs`); every request is checked when it is queued.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::note::{load_note, write_note, FieldIn, NoteIn, RESERVED};

/// The most events pending at once.
pub const MAX_EVENTS: usize = 10_000;
/// The most text pending at once (what the events carry, not the notes they change).
pub const MAX_BYTES: usize = 10 * 1024 * 1024;
/// The most bytes of before-images kept for undo, across all batches. A commit whose own images are more is refused.
pub const UNDO_BYTES: usize = 10 * 1024 * 1024;
/// How many batches of the audit trail are kept.
pub const KEEP_BATCHES: i64 = 1000;
/// The field that says where a note may appear. Changing it is shown, and asked about, before it is applied.
pub const PERMISSIONS_FIELD: &str = crate::mcp::PERMISSIONS_FIELD;
const ACTOR: &str = "prompt";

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
    /// Empty the note: no text, no fields. Only the scratch note `@:/tmp/repl` can be cleared.
    Clear,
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
            Edit::Clear => 0,
        }
    }

    /// Whether it can be done to the note as the drafts have it now.
    fn check(&self, work: &NoteIn, is_tmp: bool) -> Result<(), String> {
        if matches!(self, Edit::Clear) && !is_tmp {
            return Err(format!("only the scratch note {} can be cleared", crate::repl::TITLE));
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
            Edit::Clear => {
                work.content.clear();
                work.fields.clear();
            }
        }
    }
}

/// The note a request is for: as the prompt named it.
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Id(String),
    Title(String),
}

/// One thing the prompt asked for, before it is checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub target: Target,
    pub edit: Edit,
}

/// A queued write, as it is kept and logged.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Event {
    pub seq: u64,
    pub at: String,
    pub note_id: String,
    pub title: String,
    pub edit: Edit,
}

#[derive(Debug, Clone)]
struct Draft {
    /// What the note said when it was first written to (a hash of its title, text, tags and fields): the commit refuses if it
    /// says something else now. Not its revision, which every save bumps whether or not anything changed.
    base_hash: String,
    work: NoteIn,
    /// For the note on screen when it is not in the vault (the scratch note, or a note not saved yet): the note as it was
    /// first written to. Such a note is not saved by a commit; the page is told what it has become.
    screen: Option<NoteIn>,
    /// This is the scratch note, which the session holds: a commit hands what it became back to the session.
    tmp: bool,
    /// How many characters of text the note had when it was first written to.
    base_chars: usize,
}

/// A write to the note on screen that is not in the vault, for the page to apply to its editor.
#[derive(Debug, Clone, Serialize)]
pub struct ScreenDraft {
    pub id: String,
    pub title: String,
    pub base: NoteIn,
    pub work: NoteIn,
}

#[derive(Debug, Clone, Serialize)]
pub struct NoteChange {
    pub id: String,
    pub title: String,
    pub edits: usize,
    /// Characters of text before and after, so a large change to a note stands out.
    pub before: usize,
    pub after: usize,
}

/// What is pending, for the page to show and to ask about.
#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub count: usize,
    pub notes: Vec<NoteChange>,
    /// Titles of notes whose `coqui:permissions` the pending writes change.
    pub permissions: Vec<String>,
    /// Writes to the note on screen that is not in the vault: the page checks it is as it was, and applies them.
    pub screen: Vec<ScreenDraft>,
}

/// What a commit or an undo did.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub batch: i64,
    pub events: usize,
    pub notes: Vec<NoteChange>,
    /// What the note on screen has become, if it was written to (see `ScreenDraft`).
    pub screen: Vec<ScreenDraft>,
    /// The scratch note as it is now, if it was written to, and as it was: for the session to keep, and for undo to give back.
    pub tmp: Option<NoteIn>,
    pub tmp_before: Option<NoteIn>,
}

#[derive(Default)]
pub struct Queue {
    events: Vec<Event>,
    drafts: HashMap<String, Draft>,
    /// The notes written to, in the order they were first written to.
    order: Vec<String>,
    bytes: usize,
    next_seq: u64,
}

/// Whether two notes have the same text and fields (as name and text).
fn same_text(a: &NoteIn, b: &NoteIn) -> bool {
    let fields = |n: &NoteIn| n.fields.iter().filter(|f| !f.name.trim().is_empty()).map(|f| (f.name.trim().to_string(), f.text.clone())).collect::<Vec<_>>();
    a.content == b.content && fields(a) == fields(b)
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

/// What a note says, as a hash: its title, type, text, tags and fields. Two states of a note have the same hash when they say the same.
fn state_hash(conn: &Connection, id: &str) -> Result<Option<String>, String> {
    use sha2::{Digest, Sha256};
    if revision_of(conn, id)?.is_none() {
        return Ok(None);
    }
    let json = serde_json::to_string(&Image::of(conn, id)?).map_err(|e| e.to_string())?;
    Ok(Some(format!("{:x}", Sha256::digest(json.as_bytes()))))
}

fn revision_of(conn: &Connection, id: &str) -> Result<Option<i64>, String> {
    conn.query_row("SELECT revision FROM notes WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(err)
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

/// A note as it was, to put back.
#[derive(Serialize, Deserialize)]
struct Image {
    title: String,
    content: String,
    content_type: String,
    tags: Vec<String>,
    fields: Vec<(String, String)>,
}

impl Image {
    fn of(conn: &Connection, id: &str) -> Result<Image, String> {
        let n = load_note(conn, id)?.ok_or_else(|| "a note that was written to is gone".to_string())?;
        Ok(Image { title: n.title, content: n.content, content_type: n.content_type, tags: n.tags, fields: n.fields.into_iter().map(|f| (f.name, f.text)).collect() })
    }

    fn note(self, id: &str) -> NoteIn {
        NoteIn {
            id: id.to_string(),
            title: self.title,
            content: self.content,
            content_type: self.content_type,
            tags: self.tags,
            fields: self.fields.into_iter().map(|(name, text)| FieldIn { name, text }).collect(),
        }
    }
}

impl Queue {
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// The note as the drafts have it, if the queue has written to it.
    pub fn view(&self, id: &str) -> Option<&NoteIn> {
        self.drafts.get(id).map(|d| &d.work)
    }

    /// The draft of the note with this title, if the queue has written to it.
    pub fn view_titled(&self, title: &str) -> Option<&NoteIn> {
        self.drafts.values().map(|d| &d.work).find(|w| w.title == title)
    }

    /// A value was put at the end of the scratch note (`now` is the note after it) while a write to it is pending: it is in
    /// the note, so it is in what the write started from, and in the draft. (Otherwise the commit would find the note
    /// changed.)
    pub fn tmp_gained(&mut self, now: &NoteIn, value: &str) {
        for d in self.drafts.values_mut().filter(|d| d.tmp) {
            if let Some(base) = d.screen.as_mut() {
                base.content = now.content.clone();
            }
            crate::repl::append_output(&mut d.work, value);
        }
    }

    pub fn discard(&mut self) -> usize {
        let n = self.events.len();
        *self = Queue { next_seq: self.next_seq, ..Queue::default() };
        n
    }

    pub fn summary(&self) -> Summary {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for e in &self.events {
            *counts.entry(e.note_id.as_str()).or_default() += 1;
        }
        let notes = self
            .order
            .iter()
            .filter(|id| !self.drafts[*id].tmp)
            .map(|id| {
                let d = &self.drafts[id];
                NoteChange { id: id.clone(), title: d.work.title.clone(), edits: counts.get(id.as_str()).copied().unwrap_or(0), before: d.base_chars, after: d.work.content.chars().count() }
            })
            .collect();
        let mut permissions: Vec<String> = Vec::new();
        for e in self.events.iter().filter(|e| e.edit.field() == Some(PERMISSIONS_FIELD)) {
            if !permissions.contains(&e.title) {
                permissions.push(e.title.clone());
            }
        }
        Summary { count: self.events.len(), notes, permissions, screen: self.screen_drafts() }
    }

    fn screen_drafts(&self) -> Vec<ScreenDraft> {
        self.order
            .iter()
            .filter_map(|id| {
                let d = &self.drafts[id];
                d.screen.as_ref().filter(|_| !d.tmp).map(|base| ScreenDraft { id: id.clone(), title: d.work.title.clone(), base: base.clone(), work: d.work.clone() })
            })
            .collect()
    }

    /// Queue what one input of the prompt asked for: every request, or none of them. Each is checked here, so a bad one
    /// is an error at the prompt and not a surprise at `:w`. Returns how many events are pending now.
    pub fn enqueue(&mut self, conn: &Connection, requests: Vec<Request>, screen: Option<&NoteIn>) -> Result<usize, String> {
        self.enqueue_in(conn, requests, screen, &crate::repl::fresh_tmp())
    }

    /// As `enqueue`, with the scratch note as the session holds it now.
    pub fn enqueue_in(&mut self, conn: &Connection, requests: Vec<Request>, screen: Option<&NoteIn>, tmp: &NoteIn) -> Result<usize, String> {
        let (events, bytes, seq, order) = (self.events.len(), self.bytes, self.next_seq, self.order.len());
        let mut before: Vec<(String, Option<Draft>)> = Vec::new();
        let result = self.try_enqueue(conn, requests, screen, tmp, &mut before);
        if result.is_err() {
            // put back exactly what was there
            self.events.truncate(events);
            self.bytes = bytes;
            self.next_seq = seq;
            self.order.truncate(order);
            for (id, draft) in before.into_iter().rev() {
                match draft {
                    Some(d) => {
                        self.drafts.insert(id, d);
                    }
                    None => {
                        self.drafts.remove(&id);
                    }
                }
            }
        }
        result.map(|()| self.events.len())
    }

    fn try_enqueue(&mut self, conn: &Connection, requests: Vec<Request>, screen: Option<&NoteIn>, tmp: &NoteIn, before: &mut Vec<(String, Option<Draft>)>) -> Result<(), String> {
        let mut seen: HashSet<String> = HashSet::new();
        for Request { target, edit } in requests {
            // the note: one in the vault, or else the note on screen that is not in it (the scratch note, or one not saved yet)
            let on_screen = |id: &str| screen.filter(|s| s.id == id);
            let id = match target {
                Target::Id(id) => {
                    if id != tmp.id && revision_of(conn, &id)?.is_none() && on_screen(&id).is_none() {
                        return Err("that note is not on screen or in the vault: open a note first".into());
                    }
                    id
                }
                Target::Title(t) if t == tmp.title => tmp.id.clone(),
                Target::Title(t) => match conn.query_row("SELECT id FROM notes WHERE title = ?1", [&t], |r| r.get::<_, String>(0)).optional().map_err(err)? {
                    Some(id) => id,
                    None => screen.filter(|s| s.title.trim() == t).map(|s| s.id.clone()).ok_or_else(|| format!("there is no note titled \"{t}\""))?,
                },
            };
            if let Some(field) = edit.field() {
                let name = field.trim();
                if name.is_empty() {
                    return Err("a field needs a name".into());
                }
                if RESERVED.contains(&name) {
                    return Err(format!("`{name}` is a built-in note property and cannot be written as a field"));
                }
            }
            if self.events.len() >= MAX_EVENTS {
                return Err(format!("too many pending writes (at most {MAX_EVENTS}); :w to apply them or discard"));
            }
            if self.bytes + edit.bytes() > MAX_BYTES {
                return Err(format!("too much pending text (at most {} MB); :w to apply it or discard", MAX_BYTES / (1024 * 1024)));
            }
            if seen.insert(id.clone()) {
                before.push((id.clone(), self.drafts.get(&id).cloned()));
            }
            if !self.drafts.contains_key(&id) {
                let draft = match revision_of(conn, &id)?.filter(|_| id != tmp.id) {
                    Some(_) => {
                        let note = load_note(conn, &id)?.ok_or("that note is gone")?;
                        if note.media {
                            return Err("an image note cannot be written to".into());
                        }
                        let work = NoteIn {
                            id: id.clone(),
                            title: note.title,
                            content: note.content,
                            content_type: note.content_type,
                            tags: note.tags,
                            fields: note.fields.into_iter().map(|f| FieldIn { name: f.name, text: f.text }).collect(),
                        };
                        let base_chars = work.content.chars().count();
                        Draft { base_hash: state_hash(conn, &id)?.ok_or("that note is gone")?, work, screen: None, tmp: false, base_chars }
                    }
                    None if id == tmp.id => Draft { base_hash: String::new(), work: tmp.clone(), screen: Some(tmp.clone()), tmp: true, base_chars: tmp.content.chars().count() },
                    None => {
                        let shown = on_screen(&id).ok_or("that note is gone")?;
                        Draft { base_hash: String::new(), work: shown.clone(), screen: Some(shown.clone()), tmp: false, base_chars: shown.content.chars().count() }
                    }
                };
                self.drafts.insert(id.clone(), draft);
                self.order.push(id.clone());
            }
            let draft = self.drafts.get_mut(&id).expect("just made");
            edit.check(&draft.work, draft.tmp)?;
            edit.apply(&mut draft.work);
            self.bytes += edit.bytes();
            self.events.push(Event { seq: self.next_seq, at: jiff::Timestamp::now().to_string(), note_id: id, title: draft.work.title.clone(), edit });
            self.next_seq += 1;
        }
        Ok(())
    }

    /// Apply every pending write in one transaction, and keep the batch for the audit trail and for undo. Nothing is
    /// applied if any note changed since it was first written to, if a note cannot be saved, or if the batch could not be
    /// undone. The queue is emptied only when the batch is in.
    ///
    /// `tmp_now` is the scratch note as the session holds it: if the queue wrote to it, and it is not as it was when it
    /// was first written to, nothing is applied (what was typed in it since would be overwritten).
    pub fn commit(&mut self, conn: &Connection, tmp_now: &NoteIn) -> Result<Report, String> {
        if self.events.is_empty() {
            return Err("nothing is pending".into());
        }
        let tmp_change: Option<(NoteIn, NoteIn)> = self.order.iter().map(|id| &self.drafts[id]).find(|d| d.tmp).and_then(|d| Some((d.work.clone(), d.screen.clone()?)));
        if let Some((_, base)) = &tmp_change {
            if !same_text(base, tmp_now) {
                return Err(format!("{} is not as it was when it was first written to; nothing was applied. Discard the drafts, or write again", crate::repl::TITLE));
            }
        }
        let (tmp, tmp_before) = match tmp_change {
            Some((work, base)) => (Some(work), Some(base)),
            None => (None, None),
        };
        // what is in the vault is applied here; the scratch note is handed back to the session, and the note on screen
        // that is not in the vault to the page
        let stored: Vec<String> = self.order.iter().filter(|id| self.drafts[*id].screen.is_none()).cloned().collect();
        if stored.is_empty() {
            let report = Report { batch: 0, events: self.events.len(), notes: vec![], screen: self.screen_drafts(), tmp, tmp_before };
            self.discard();
            return Ok(report);
        }
        let tx = Tx::begin(conn)?;
        let mut images: Vec<(String, String)> = Vec::new();
        let mut touches = Vec::new();
        let mut image_bytes = 0usize;
        for id in &stored {
            let draft = &self.drafts[id];
            if state_hash(conn, id)?.as_deref() != Some(draft.base_hash.as_str()) {
                return Err(format!("\"{}\" changed after it was first written to; nothing was applied. Discard the drafts, or write again", draft.work.title));
            }
            let json = serde_json::to_string(&Image::of(conn, id)?).map_err(|e| e.to_string())?;
            image_bytes += json.len();
            images.push((id.clone(), json));
            touches.push((id.clone(), crate::deps::touch(conn, id).ok()));
        }
        if image_bytes > UNDO_BYTES {
            return Err(format!("these writes change more than {} MB of notes, more than can be undone; nothing was applied", UNDO_BYTES / (1024 * 1024)));
        }
        let mut after: HashMap<String, (i64, String)> = HashMap::new();
        for id in &stored {
            write_note(conn, &self.drafts[id].work)?;
            let revision = revision_of(conn, id)?.ok_or("a note was lost while it was saved")?;
            after.insert(id.clone(), (revision, state_hash(conn, id)?.ok_or("a note was lost while it was saved")?));
        }
        conn.execute("INSERT INTO event_batch (committed, actor) VALUES (?1, ?2)", rusqlite::params![jiff::Timestamp::now().to_string(), ACTOR]).map_err(err)?;
        let batch = conn.last_insert_rowid();
        {
            let mut log = conn.prepare("INSERT INTO event_log (batch_id, seq, at, note_id, title, edit_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6)").map_err(err)?;
            for e in self.events.iter().filter(|e| stored.contains(&e.note_id)) {
                let edit = serde_json::to_string(&e.edit).map_err(|x| x.to_string())?;
                log.execute(rusqlite::params![batch, e.seq as i64, e.at, e.note_id, e.title, edit]).map_err(err)?;
            }
            let mut img = conn.prepare("INSERT INTO event_image (batch_id, note_id, image_json, base_revision, after_revision, base_hash, after_hash) VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6)").map_err(err)?;
            for (id, json) in &images {
                img.execute(rusqlite::params![batch, id, json, after[id].0, self.drafts[id].base_hash, after[id].1]).map_err(err)?;
            }
        }
        prune(conn)?;
        tx.commit()?;
        for (id, touch) in touches {
            if let Some(touch) = touch {
                if let Err(e) = crate::deps::refresh_after_write(conn, &id, touch) {
                    eprintln!("could not refresh what depends on a note: {e}");
                }
            }
        }
        let mut summary = self.summary();
        summary.notes.retain(|n| stored.contains(&n.id));
        let report = Report { batch, events: self.events.len(), notes: summary.notes, screen: summary.screen, tmp, tmp_before };
        self.discard();
        Ok(report)
    }
}

/// Keep the audit trail to the newest batches, and the before-images to what fits the undo budget (the newest batch's
/// always stay, since a commit is only made when its own fit).
fn prune(conn: &Connection) -> Result<(), String> {
    conn.execute("DELETE FROM event_batch WHERE id <= (SELECT MAX(id) FROM event_batch) - ?1", [KEEP_BATCHES]).map_err(err)?;
    let sizes: Vec<(i64, i64)> = conn
        .prepare("SELECT batch_id, SUM(LENGTH(image_json)) FROM event_image GROUP BY batch_id ORDER BY batch_id DESC")
        .map_err(err)?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    let mut kept = 0i64;
    for (i, (batch, size)) in sizes.iter().enumerate() {
        kept += size;
        if i > 0 && kept > UNDO_BYTES as i64 {
            conn.execute("DELETE FROM event_image WHERE batch_id <= ?1", [batch]).map_err(err)?;
            break;
        }
    }
    Ok(())
}

/// Undo the newest batch that has not been undone: every note it changed goes back to what it was. Refused when there is
/// nothing to undo within the history that is kept, or when a note changed after the batch.
pub fn undo(conn: &Connection) -> Result<Report, String> {
    let tx = Tx::begin(conn)?;
    let batch: Option<i64> = conn.query_row("SELECT MAX(id) FROM event_batch WHERE undone = 0", [], |r| r.get(0)).map_err(err)?;
    let batch = batch.ok_or("nothing to undo")?;
    let rows: Vec<(String, String, i64, String)> = conn
        .prepare("SELECT note_id, image_json, after_revision, after_hash FROM event_image WHERE batch_id = ?1 ORDER BY rowid")
        .map_err(err)?
        .query_map([batch], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    if rows.is_empty() {
        return Err(format!("the last change is older than the {} MB of history that is kept; it cannot be undone", UNDO_BYTES / (1024 * 1024)));
    }
    let events: i64 = conn.query_row("SELECT COUNT(*) FROM event_log WHERE batch_id = ?1", [batch], |r| r.get(0)).map_err(err)?;
    let mut touches = Vec::new();
    for (id, _, after_revision, after_hash) in &rows {
        let Some(now) = state_hash(conn, id)? else { return Err("a note that write changed is gone; nothing was undone".into()) };
        // by what the note says; a batch made before this was kept (no hash) by its revision
        let unchanged = if after_hash.is_empty() { revision_of(conn, id)? == Some(*after_revision) } else { now == *after_hash };
        if !unchanged {
            let title: String = conn.query_row("SELECT title FROM notes WHERE id = ?1", [id], |r| r.get(0)).map_err(err)?;
            return Err(format!("\"{title}\" changed after that write; nothing was undone"));
        }
        touches.push((id.clone(), crate::deps::touch(conn, id).ok()));
    }
    let mut notes = Vec::new();
    for (id, json, _, _) in rows {
        let image: Image = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        let note = image.note(&id);
        let restored_chars = note.content.chars().count();
        let current_chars: i64 = conn.query_row("SELECT LENGTH(content) FROM notes WHERE id = ?1", [&id], |r| r.get(0)).map_err(err)?;
        write_note(conn, &note)?;
        notes.push(NoteChange { id, title: note.title, edits: 0, before: current_chars as usize, after: restored_chars });
    }
    conn.execute("UPDATE event_batch SET undone = 1 WHERE id = ?1", [batch]).map_err(err)?;
    conn.execute("DELETE FROM event_image WHERE batch_id = ?1", [batch]).map_err(err)?;
    tx.commit()?;
    for (id, touch) in touches {
        if let Some(touch) = touch {
            if let Err(e) = crate::deps::refresh_after_write(conn, &id, touch) {
                eprintln!("could not refresh what depends on a note: {e}");
            }
        }
    }
    Ok(Report { batch, events: events as usize, notes, screen: vec![], tmp: None, tmp_before: None })
}

/// An undo of `batch`: if that `:w` changed the scratch note, give it back as it was (and return it).
pub fn restore_tmp(undo: &mut Option<(i64, NoteIn)>, tmp: &mut NoteIn, batch: i64) -> Option<NoteIn> {
    match undo.take() {
        Some((b, before)) if b == batch => {
            *tmp = before.clone();
            Some(before)
        }
        other => {
            *undo = other;
            None
        }
    }
}

/// What is pending, for `:w` to show and ask about.
#[tauri::command]
pub fn events_summary(state: tauri::State<crate::vault::AppState>) -> Result<Summary, String> {
    let guard = state.session.lock().unwrap();
    Ok(guard.as_ref().ok_or_else(crate::note::no_vault)?.events.summary())
}

/// Apply what is pending, all of it or none.
#[tauri::command]
pub fn events_commit(state: tauri::State<crate::vault::AppState>) -> Result<Report, String> {
    let mut guard = state.session.lock().unwrap();
    let s = guard.as_mut().ok_or_else(crate::note::no_vault)?;
    let report = s.events.commit(&s.conn, &s.tmp)?;
    if let Some(tmp) = &report.tmp {
        s.tmp = tmp.clone();
        // give the scratch note back with the batch, if there is one to undo
        s.tmp_undo = report.tmp_before.clone().filter(|_| report.batch > 0).map(|before| (report.batch, before));
    }
    Ok(report)
}

/// Drop what is pending; returns how many writes it was.
#[tauri::command]
pub fn events_discard(state: tauri::State<crate::vault::AppState>) -> Result<usize, String> {
    let mut guard = state.session.lock().unwrap();
    Ok(guard.as_mut().ok_or_else(crate::note::no_vault)?.events.discard())
}

/// Put back what the last applied batch changed.
#[tauri::command]
pub fn events_undo(state: tauri::State<crate::vault::AppState>) -> Result<Report, String> {
    let mut guard = state.session.lock().unwrap();
    let s = guard.as_mut().ok_or_else(crate::note::no_vault)?;
    let mut report = undo(&s.conn)?;
    report.tmp = restore_tmp(&mut s.tmp_undo, &mut s.tmp, report.batch);
    Ok(report)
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
    fn a_write_changes_nothing_until_the_commit_and_the_prompt_reads_its_own_drafts() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "Aspirin", "old", &[("book.dose", "3")]);
        let mut q = Queue::default();
        q.enqueue(&conn, vec![req("Aspirin", w("new")), req("Aspirin", a(" more")), req("Aspirin", wf("book.dose", "5")), req("Aspirin", wf("book.tag", "x"))], None).unwrap();
        assert_eq!(body(&conn, "a"), "old", "the note is untouched");
        assert_eq!(fields(&conn, "a"), vec![("book.dose".to_string(), "3".to_string())]);
        let draft = q.view("a").unwrap();
        assert_eq!(draft.content, "new more");
        assert_eq!(draft.fields.iter().map(|f| (f.name.as_str(), f.text.as_str())).collect::<Vec<_>>(), vec![("book.dose", "5"), ("book.tag", "x")]);
        assert_eq!(q.view_titled("Aspirin").unwrap().id, "a");
        let report = q.commit(&conn, &crate::repl::fresh_tmp()).unwrap();
        assert_eq!((report.events, report.notes.len()), (4, 1));
        assert_eq!(body(&conn, "a"), "new more");
        assert!(q.is_empty());
    }

    #[test]
    fn undoing_a_write_that_emptied_the_scratch_note_fills_it_again() {
        let before = NoteIn { content: "was here".into(), ..crate::repl::fresh_tmp() };
        let mut tmp = crate::repl::fresh_tmp();
        let mut undo = Some((7, before.clone()));
        assert!(restore_tmp(&mut undo, &mut tmp, 6).is_none(), "another batch leaves it alone");
        assert_eq!((tmp.content.as_str(), undo.is_some()), ("", true));
        assert_eq!(restore_tmp(&mut undo, &mut tmp, 7).unwrap().content, "was here");
        assert_eq!((tmp.content.as_str(), undo.is_none()), ("was here", true));
    }

    #[test]
    fn an_input_is_queued_whole_or_not_at_all() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "a", &[]);
        note(&conn, "b", "B", "b", &[]);
        let mut q = Queue::default();
        q.enqueue(&conn, vec![req("A", w("1"))], None).unwrap();
        let before = (q.len(), q.summary().notes.len(), q.view("a").unwrap().content.clone());
        // the second request is bad: neither of this input's writes may stay, not even the first one to a new note
        let bad = q.enqueue(&conn, vec![req("A", a("2")), req("B", w("3")), req("Nope", w("4"))], None);
        assert!(bad.unwrap_err().contains("no note titled"));
        assert_eq!((q.len(), q.summary().notes.len(), q.view("a").unwrap().content.clone()), before);
        assert!(q.view("b").is_none());
        q.commit(&conn, &crate::repl::fresh_tmp()).unwrap();
        assert_eq!((body(&conn, "a"), body(&conn, "b")), ("1".to_string(), "b".to_string()));
    }

    #[test]
    fn a_write_is_checked_when_it_is_queued() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "a", &[]);
        let mut q = Queue::default();
        assert!(q.enqueue(&conn, vec![req("A", wf("title", "x"))], None).unwrap_err().contains("built-in"));
        assert!(q.enqueue(&conn, vec![req("A", wf("  ", "x"))], None).unwrap_err().contains("needs a name"));
        assert!(q.enqueue(&conn, vec![Request { target: Target::Id("no-such-note".into()), edit: w("x") }], None).unwrap_err().contains("not on screen"));
        assert!(q.is_empty());
    }

    #[test]
    fn the_queue_is_bounded() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "", &[]);
        let mut q = Queue::default();
        let many: Vec<Request> = (0..MAX_EVENTS).map(|_| req("A", a("x"))).collect();
        q.enqueue(&conn, many, None).unwrap();
        assert!(q.enqueue(&conn, vec![req("A", a("x"))], None).unwrap_err().contains("too many"));
        assert_eq!(q.len(), MAX_EVENTS);
        q.discard();
        let big = "x".repeat(MAX_BYTES / 2 + 1);
        q.enqueue(&conn, vec![req("A", a(&big))], None).unwrap();
        assert!(q.enqueue(&conn, vec![req("A", a(&big))], None).unwrap_err().contains("too much"));
        assert_eq!(q.len(), 1, "the refused input left nothing behind");
    }

    #[test]
    fn a_commit_is_all_or_nothing() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "a", &[]);
        note(&conn, "b", "B", "b", &[]);
        let mut q = Queue::default();
        q.enqueue(&conn, vec![req("A", w("1")), req("B", w("2"))], None).unwrap();
        // the second note cannot be saved: the first must not stay written
        conn.execute_batch("CREATE TRIGGER boom BEFORE UPDATE ON notes WHEN NEW.id = 'b' BEGIN SELECT RAISE(ABORT, 'boom'); END;").unwrap();
        assert!(q.commit(&conn, &crate::repl::fresh_tmp()).is_err());
        assert_eq!((body(&conn, "a"), body(&conn, "b")), ("a".to_string(), "b".to_string()));
        assert!(conn.is_autocommit(), "the transaction was rolled back");
        assert_eq!(q.len(), 2, "the drafts are still pending");
        let batches: i64 = conn.query_row("SELECT COUNT(*) FROM event_batch", [], |r| r.get(0)).unwrap();
        assert_eq!(batches, 0);
        conn.execute_batch("DROP TRIGGER boom").unwrap();
        q.commit(&conn, &crate::repl::fresh_tmp()).unwrap();
        assert_eq!((body(&conn, "a"), body(&conn, "b")), ("1".to_string(), "2".to_string()));
    }

    #[test]
    fn a_note_that_changed_after_it_was_written_to_is_never_overwritten() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "a", &[]);
        note(&conn, "b", "B", "b", &[]);
        let mut q = Queue::default();
        q.enqueue(&conn, vec![req("A", w("mine")), req("B", w("mine"))], None).unwrap();
        note(&conn, "b", "B", "someone else", &[]);
        let e = q.commit(&conn, &crate::repl::fresh_tmp()).unwrap_err();
        assert!(e.contains("\"B\"") && e.contains("nothing was applied"), "{e}");
        assert_eq!((body(&conn, "a"), body(&conn, "b")), ("a".to_string(), "someone else".to_string()));
        assert_eq!(q.discard(), 2);
        assert!(q.commit(&conn, &crate::repl::fresh_tmp()).unwrap_err().contains("nothing is pending"));
    }

    /// Saving a note bumps its revision whether or not anything in it changed (leaving the editor, `:o`, `:c`, Ctrl+S all save).
    /// That must not make a draft, or an undo, refuse: only a change to what the note says does.
    #[test]
    fn a_save_that_changes_nothing_does_not_make_a_draft_or_an_undo_stale() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "old", &[("book.dose", "3")]);
        let mut q = Queue::default();
        q.enqueue(&conn, vec![req("A", w("new"))], None).unwrap();
        note(&conn, "a", "A", "old", &[("book.dose", "3")]);
        note(&conn, "a", "A", "old", &[("book.dose", "3")]);
        q.commit(&conn, &crate::repl::fresh_tmp()).expect("nothing in the note changed");
        assert_eq!(body(&conn, "a"), "new");
        note(&conn, "a", "A", "new", &[("book.dose", "3")]);
        undo(&conn).expect("saved again with nothing changed");
        assert_eq!(body(&conn, "a"), "old");
        // a change to what it says still does
        q.enqueue(&conn, vec![req("A", w("mine"))], None).unwrap();
        note(&conn, "a", "A", "old", &[("book.dose", "4")]);
        assert!(q.commit(&conn, &crate::repl::fresh_tmp()).unwrap_err().contains("changed after"));
    }

    #[test]
    fn a_commit_can_be_undone_exactly_and_not_after_the_note_changed() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "old", &[("book.dose", "3"), ("book.tag", "x")]);
        let before = (body(&conn, "a"), fields(&conn, "a"));
        let mut q = Queue::default();
        q.enqueue(&conn, vec![req("A", w("new")), req("A", wf("book.dose", "9")), req("A", wf("book.more", "1"))], None).unwrap();
        q.commit(&conn, &crate::repl::fresh_tmp()).unwrap();
        assert_ne!((body(&conn, "a"), fields(&conn, "a")), before);
        let undone = undo(&conn).unwrap();
        assert_eq!((undone.events, undone.notes.len()), (3, 1));
        assert_eq!((body(&conn, "a"), fields(&conn, "a")), before);
        assert!(undo(&conn).unwrap_err().contains("nothing to undo"), "the same batch is not undone twice");

        q.enqueue(&conn, vec![req("A", w("again"))], None).unwrap();
        q.commit(&conn, &crate::repl::fresh_tmp()).unwrap();
        note(&conn, "a", "A", "edited by hand", &[]);
        assert!(undo(&conn).unwrap_err().contains("changed after that write"));
        assert_eq!(body(&conn, "a"), "edited by hand");
    }

    #[test]
    fn undo_goes_back_one_commit_at_a_time_and_the_log_keeps_what_was_asked() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "0", &[]);
        let mut q = Queue::default();
        for text in ["1", "2", "3"] {
            q.enqueue(&conn, vec![req("A", w(text))], None).unwrap();
            q.commit(&conn, &crate::repl::fresh_tmp()).unwrap();
        }
        undo(&conn).unwrap();
        assert_eq!(body(&conn, "a"), "2");
        undo(&conn).unwrap();
        assert_eq!(body(&conn, "a"), "1");
        let logged: i64 = conn.query_row("SELECT COUNT(*) FROM event_log", [], |r| r.get(0)).unwrap();
        assert_eq!(logged, 3, "undoing does not erase the audit trail");
    }

    #[test]
    fn an_earlier_commit_is_not_undone_over_a_hand_edit_made_after_it() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "0", &[]);
        let mut q = Queue::default();
        q.enqueue(&conn, vec![req("A", w("1"))], None).unwrap();
        q.commit(&conn, &crate::repl::fresh_tmp()).unwrap();
        note(&conn, "a", "A", "1 and a hand edit", &[]);
        q.enqueue(&conn, vec![req("A", w("2"))], None).unwrap();
        q.commit(&conn, &crate::repl::fresh_tmp()).unwrap();
        undo(&conn).unwrap();
        assert_eq!(body(&conn, "a"), "1 and a hand edit");
        assert!(undo(&conn).unwrap_err().contains("changed after that write"), "undoing the first would lose the hand edit");
        assert_eq!(body(&conn, "a"), "1 and a hand edit");
    }

    #[test]
    fn a_commit_that_could_not_be_undone_is_refused_and_old_images_are_let_go_within_the_budget() {
        let conn = crate::db::open_scratch().unwrap();
        let big = "x".repeat(UNDO_BYTES / 2 + 1024);
        note(&conn, "a", "A", &big, &[]);
        note(&conn, "b", "B", &big, &[]);
        let mut q = Queue::default();
        // two notes of this size together are more than one undo can hold
        q.enqueue(&conn, vec![req("A", a("1")), req("B", a("1"))], None).unwrap();
        assert!(q.commit(&conn, &crate::repl::fresh_tmp()).unwrap_err().contains("more than can be undone"));
        assert_eq!(body(&conn, "a"), big);
        q.discard();
        // one at a time they fit, but only the newest image stays when both together would not
        q.enqueue(&conn, vec![req("A", a("1"))], None).unwrap();
        q.commit(&conn, &crate::repl::fresh_tmp()).unwrap();
        q.enqueue(&conn, vec![req("B", a("1"))], None).unwrap();
        q.commit(&conn, &crate::repl::fresh_tmp()).unwrap();
        let images: i64 = conn.query_row("SELECT COUNT(*) FROM event_image", [], |r| r.get(0)).unwrap();
        assert_eq!(images, 1);
        undo(&conn).unwrap();
        assert_eq!(body(&conn, "b"), big);
        assert!(undo(&conn).unwrap_err().contains("cannot be undone"), "the older batch is past the history that is kept");
    }

    #[test]
    fn a_change_to_permissions_is_listed() {
        let conn = crate::db::open_scratch().unwrap();
        note(&conn, "a", "A", "", &[]);
        note(&conn, "b", "B", "", &[]);
        let mut q = Queue::default();
        q.enqueue(&conn, vec![req("A", w("x")), req("B", wf(PERMISSIONS_FIELD, "mcp"))], None).unwrap();
        let s = q.summary();
        assert_eq!((s.count, s.notes.len(), s.permissions), (2, 2, vec!["B".to_string()]));
    }

    /// Random edits over three notes: what the queue says a note is must be what the same edits give when applied one by
    /// one to plain strings, and what the commit stores must be that; and undo must give back the start.
    #[test]
    fn random_edits_fold_to_the_same_result_as_applying_them_one_by_one() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for round in 0..40 {
            let conn = crate::db::open_scratch().unwrap();
            let titles = ["A", "B", "C"];
            for (i, t) in titles.iter().enumerate() {
                note(&conn, &format!("id{i}"), t, &format!("start {t}"), &[("book.x", "1")]);
            }
            let start: Vec<_> = (0..3).map(|i| (body(&conn, &format!("id{i}")), fields(&conn, &format!("id{i}")))).collect();
            let mut model: Vec<(String, Vec<(String, String)>)> = start.clone();
            let mut q = Queue::default();
            for _ in 0..(1 + next(30)) {
                let i = next(3) as usize;
                let text = format!("t{}", next(1000));
                let edit = match next(3) {
                    0 => Edit::Write(text.clone()),
                    1 => Edit::Append(text.clone()),
                    _ => Edit::WriteField { field: if next(2) == 0 { "book.x".into() } else { "book.y".into() }, value: text.clone() },
                };
                q.enqueue(&conn, vec![req(titles[i], edit.clone())], None).unwrap();
                let (content, fs) = &mut model[i];
                match edit {
                    Edit::Write(t) => *content = t,
                    Edit::Append(t) => content.push_str(&t),
                    Edit::WriteField { field, value } => match fs.iter_mut().find(|(n, _)| *n == field) {
                        Some(f) => f.1 = value,
                        None => fs.push((field, value)),
                    },
                    Edit::RenameField { .. } | Edit::Clear => unreachable!("not made here"),
                }
            }
            for i in 0..3 {
                if let Some(d) = q.view(&format!("id{i}")) {
                    assert_eq!(d.content, model[i].0, "round {round}");
                }
            }
            q.commit(&conn, &crate::repl::fresh_tmp()).unwrap();
            for i in 0..3 {
                let id = format!("id{i}");
                assert_eq!(body(&conn, &id), model[i].0, "round {round}");
                let mut got = fields(&conn, &id);
                let mut want = model[i].1.clone();
                got.sort();
                want.sort();
                assert_eq!(got, want, "round {round}");
            }
            undo(&conn).unwrap();
            for i in 0..3 {
                let id = format!("id{i}");
                assert_eq!((body(&conn, &id), fields(&conn, &id)), start[i], "round {round}");
            }
        }
    }

    /// The speed claim, measured: 10,000 events queued and applied. Run with `cargo test --release -- --ignored speed`.
    #[test]
    #[ignore]
    fn speed_of_ten_thousand_events() {
        let conn = crate::db::open_scratch().unwrap();
        for i in 0..100 {
            note(&conn, &format!("id{i}"), &format!("N{i}"), "", &[]);
        }
        let mut q = Queue::default();
        let t = std::time::Instant::now();
        for chunk in 0..100 {
            let reqs: Vec<Request> = (0..100).map(|i| req(&format!("N{i}"), if chunk % 2 == 0 { a("line\n") } else { wf("book.n", &chunk.to_string()) })).collect();
            q.enqueue(&conn, reqs, None).unwrap();
        }
        let queued = t.elapsed();
        let t = std::time::Instant::now();
        q.commit(&conn, &crate::repl::fresh_tmp()).unwrap();
        let committed = t.elapsed();
        let t = std::time::Instant::now();
        undo(&conn).unwrap();
        println!("queue 10000 events: {queued:?}; commit: {committed:?}; undo: {:?}", t.elapsed());
        assert!(queued.as_millis() < 2000 && committed.as_millis() < 5000);
    }
}

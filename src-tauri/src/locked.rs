//! Notes locked with a password of their own.
//!
//! A locked note has the type `vnd.note-encrypted` and no text: what it says, its type and its fields are in a block in the
//! row's `data`, encrypted with a key made from the password. So whatever reads a note's text (a search, a query, a script,
//! a transclusion, MCP, a chat) finds none, locked or open. Its title, tags and `coqui:` fields stay as they are.
//!
//! Only the page's own commands lock and open a note. The password is never kept. The key is, in the session, from when
//! the note is opened until it is locked again (or the vault is closed); nothing else here reads it.
//!
//! The block has two parts, encrypted apart: `source`, the note, and `page`, the note as it is drawn, which is what an export
//! carries. Both are opened in a browser by `html_export/reader.js`, so what makes and reads them is what a browser has.

use std::collections::HashMap;

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use ring::{aead, pbkdf2, rand::{SecureRandom, SystemRandom}};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::content_type as types;
use crate::note::{load_note, no_vault, write_note, FieldIn, FieldOut, NoteIn, NoteOut, Saved, Scope};
use crate::vault::Session;

/// The only format so far: PBKDF2-HMAC-SHA-256 and AES-256-GCM. Another way of doing it is another version.
const VERSION: u32 = 1;
const ROUNDS: u32 = 600_000;
const SALT: usize = 16;
/// The shortest password a note is locked with. Opening asks for no length.
const SHORTEST: usize = 8;
/// Most bytes of images kept with the drawn page.
const IMAGES: usize = 16 * 1024 * 1024;

pub const WRONG: &str = "that is not the password of this note";
/// What a save of a note that is locked is told. The page knows it by this text (ui/note.js).
pub const LOCKED: &str = "this note is locked: unlock it first";

/// What is written of a note in a page that is not its own.
pub fn stand_in() -> crate::node::Node {
    crate::node::Node::el("em", vec![crate::node::Node::text("Locked note")])
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Sealed {
    nonce: String,
    data: String,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Block {
    v: u32,
    salt: String,
    source: Sealed,
    /// None until the note is drawn.
    page: Option<Sealed>,
}

impl Block {
    /// What an export carries, which is not opened for it. None if the note was not drawn.
    pub fn exported(&self, source: bool) -> Option<serde_json::Value> {
        let page = self.page.as_ref()?;
        let mut out = serde_json::json!({ "v": self.v, "salt": self.salt, "page": page });
        if source {
            out["source"] = serde_json::json!(self.source);
        }
        Some(out)
    }
}

/// What is encrypted of a note.
#[derive(Serialize, Deserialize)]
struct Inner {
    content_type: String,
    content: String,
    fields: Vec<FieldIn>,
}

#[derive(Serialize)]
struct Page<'a> {
    html: &'a str,
    text: &'a str,
    images: serde_json::Map<String, serde_json::Value>,
}

pub struct Key {
    salt: String,
    bytes: Zeroizing<[u8; 32]>,
}

/// The keys of the notes that are open, by note.
#[derive(Default)]
pub struct Open(HashMap<String, Key>);

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut out = [0; N];
    SystemRandom::new().fill(&mut out).map_err(|_| "no random numbers could be had".to_string())?;
    Ok(out)
}

impl Key {
    fn of(password: &str, salt: &str) -> Result<Key, String> {
        let raw = B64.decode(salt).ok().filter(|s| s.len() == SALT).ok_or("this note's lock is damaged")?;
        let mut bytes = Zeroizing::new([0; 32]);
        let rounds = std::num::NonZeroU32::new(ROUNDS).expect("not zero");
        pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, rounds, &raw, password.as_bytes(), &mut *bytes);
        Ok(Key { salt: salt.to_string(), bytes })
    }

    fn new(password: &str) -> Result<Key, String> {
        Key::of(password, &B64.encode(random::<SALT>()?))
    }

    fn cipher(&self) -> aead::LessSafeKey {
        aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM, &*self.bytes).expect("32 bytes"))
    }

    /// A part cannot be put in the place of the other, or of one locked with another salt.
    fn about(&self, part: &str) -> String {
        format!("coqui-note/{VERSION}/{part}/{}", self.salt)
    }

    fn seal(&self, part: &str, text: Vec<u8>) -> Result<Sealed, String> {
        let nonce = random::<12>()?;
        let mut data = text;
        self.cipher()
            .seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::from(self.about(part)), &mut data)
            .map_err(|_| "the note could not be encrypted")?;
        Ok(Sealed { nonce: B64.encode(nonce), data: B64.encode(data) })
    }

    fn unseal(&self, part: &str, sealed: &Sealed) -> Option<Zeroizing<Vec<u8>>> {
        let nonce: [u8; 12] = B64.decode(&sealed.nonce).ok()?.try_into().ok()?;
        let mut data = Zeroizing::new(B64.decode(&sealed.data).ok()?);
        let text = self.cipher().open_in_place(aead::Nonce::assume_unique_for_key(nonce), aead::Aad::from(self.about(part)), &mut data).ok()?.len();
        data.truncate(text);
        Some(data)
    }

    fn inner(&self, block: &Block) -> Option<Inner> {
        serde_json::from_slice(&self.unseal("source", &block.source)?).ok()
    }
}

/// The type a note has in the vault, if it is there.
fn stored_type(conn: &Connection, id: &str) -> Result<Option<String>, String> {
    conn.query_row("SELECT content_type FROM notes WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(|e| e.to_string())
}

pub fn is_locked(conn: &Connection, id: &str) -> Result<bool, String> {
    Ok(stored_type(conn, id)?.as_deref() == Some(types::ENCRYPTED))
}

pub fn block(conn: &Connection, id: &str) -> Result<Block, String> {
    let data: Option<Option<Vec<u8>>> = conn
        .query_row("SELECT data FROM notes WHERE id = ?1 AND content_type = ?2", [id, types::ENCRYPTED], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    let block: Block = data.flatten().and_then(|d| serde_json::from_slice(&d).ok()).ok_or("this is not a locked note, or its lock is damaged")?;
    if block.v != VERSION {
        return Err("this note was locked by a newer version of Coqui".into());
    }
    Ok(block)
}

fn put_block(conn: &Connection, id: &str, block: &Block) -> Result<(), String> {
    let data = serde_json::to_vec(block).map_err(|e| e.to_string())?;
    conn.execute("UPDATE notes SET data = ?1 WHERE id = ?2 AND content_type = ?3", rusqlite::params![data, id, types::ENCRYPTED]).map(|_| ()).map_err(|e| e.to_string())
}

/// `note`, which is locked, as the key opens it.
fn opened(mut note: NoteOut, block: &Block, key: &Key) -> Option<NoteOut> {
    let inner = key.inner(block)?;
    note.content = inner.content;
    note.content_type = inner.content_type;
    note.fields.extend(inner.fields.into_iter().map(|f| FieldOut::new(f.name, f.text)));
    note.fields.sort_by(|a, b| a.name.cmp(&b.name));
    note.lock = Some("open");
    Some(note)
}

impl Session {
    fn open_key(&self, id: &str, block: &Block) -> Option<&Key> {
        self.open.0.get(id).filter(|k| k.salt == block.salt)
    }

    /// A note for the page, which alone is shown one that is open.
    pub fn note(&self, id: &str) -> Result<Option<NoteOut>, String> {
        let Some(note) = load_note(&self.conn, id)? else { return Ok(None) };
        if note.lock.is_none() {
            return Ok(Some(note));
        }
        // one whose lock cannot be read is shown as locked, so that it can be looked at and deleted
        let Ok(block) = block(&self.conn, id) else { return Ok(Some(note)) };
        match self.open_key(id, &block) {
            Some(key) => opened(note, &block, key).map(Some).ok_or_else(|| "this note's lock is damaged".to_string()),
            None => Ok(Some(note)),
        }
    }

    /// The note that is open, if this is one.
    pub fn open_note(&self, id: &str) -> Option<NoteOut> {
        self.note(id).ok().flatten().filter(|n| n.lock == Some("open"))
    }

    /// What was saved of a note, as `write_note` has it: one that is locked is encrypted.
    pub fn save(&self, note: &NoteIn) -> Result<Saved, String> {
        if !is_locked(&self.conn, &note.id)? || note.content_type == types::ENCRYPTED {
            return write_note(&self.conn, note); // which changes no text of a locked one
        }
        let block = block(&self.conn, &note.id)?;
        let key = self.open_key(&note.id, &block).ok_or(LOCKED)?;
        seal(&self.conn, note, key)
    }
}

fn may_lock(id: &str, title: &str, content_type: &str, fields: &[FieldIn]) -> Result<(), String> {
    if ![types::NOTE, types::MARKDOWN, types::PLAIN].contains(&content_type) {
        return Err("only a Rana, Markdown or plain text note can be locked".into());
    }
    if crate::note::is_builtin_id(id) || title.starts_with("@:/") {
        return Err("a note of the app's cannot be locked".into());
    }
    if let Some(f) = fields.iter().find(|f| crate::mcp::is_app_field(&f.name) && !crate::mcp::is_about_the_note(&f.name)) {
        return Err(format!("a note with the field {} has a part in how the app works, and cannot be locked", f.name.trim()));
    }
    Ok(())
}

/// Write a note as a locked one. The drawn page it had is of what it said before, so it goes.
fn seal(conn: &Connection, note: &NoteIn, key: &Key) -> Result<Saved, String> {
    may_lock(&note.id, &note.title, &note.content_type, &note.fields)?;
    let (outer, inner): (Vec<FieldIn>, Vec<FieldIn>) = note.fields.iter().filter(|f| !f.name.trim().is_empty()).cloned().partition(|f| crate::mcp::is_app_field(&f.name));
    // a name that is a note's own property is refused in a locked note too
    if let Some(f) = inner.iter().find(|f| crate::note::RESERVED.contains(&f.name.trim())) {
        return Err(format!("`{0}` is a built-in note property; name your own field with a prefix, such as book.{0}", f.name.trim()));
    }
    let scope = Scope::begin(conn)?;
    let was: Option<String> = scope.query_row("SELECT title FROM notes WHERE id = ?1", [&note.id], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    let shell = NoteIn { content: String::new(), content_type: types::ENCRYPTED.into(), fields: outer, ..note.clone() };
    let saved = write_note(&scope, &shell)?;
    // a link to itself follows its new name, as in any note
    let (mut content, mut inner) = (note.content.clone(), inner);
    if let Some(old) = was.filter(|old| !old.is_empty() && *old != saved.title) {
        content = crate::links::rename_in_content(&content, &note.content_type, &old, &saved.title);
        inner.iter_mut().for_each(|f| f.text = crate::links::rename_in_field(&f.text, &old, &saved.title));
    }
    let inner = Inner { content_type: note.content_type.clone(), content, fields: inner };
    let text = serde_json::to_vec(&inner).map_err(|e| e.to_string())?;
    put_block(&scope, &note.id, &Block { v: VERSION, salt: key.salt.clone(), source: key.seal("source", text)?, page: None })?;
    scope.commit()?;
    let mut fields = saved.fields;
    fields.extend(inner.fields.into_iter().map(|f| FieldOut::new(f.name.trim(), f.text)));
    fields.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Saved { content: inner.content, fields, ..saved })
}

/// Lock a note that is in the vault.
fn lock(conn: &Connection, id: &str, base: i64, key: &Key) -> Result<(), String> {
    crate::note::unchanged_since(conn, id, base)?;
    let note = load_note(conn, id)?.ok_or("save the note before locking it")?;
    if note.lock.is_some() {
        return Err("this note is locked already".into());
    }
    let note = NoteIn { id: note.id, title: note.title, content: note.content, content_type: note.content_type, tags: note.tags, fields: fields_in(note.fields) };
    may_lock(id, &note.title, &note.content_type, &note.fields)?;
    // what was written is written over in the file, and not only let go
    conn.execute_batch("PRAGMA secure_delete = ON").map_err(|e| e.to_string())?;
    let before = crate::deps::touch(conn, id)?;
    let scope = Scope::begin(conn)?;
    scope.execute("UPDATE notes SET content = '', content_type = ?1, data = x'' WHERE id = ?2", [types::ENCRYPTED, id]).map_err(|e| e.to_string())?;
    // what its scripts read and linked to
    scope.execute("DELETE FROM note_dep WHERE src_id = ?1", [id]).map_err(|e| e.to_string())?;
    scope.execute("DELETE FROM note_edge WHERE src_id = ?1", [id]).map_err(|e| e.to_string())?;
    seal(&scope, &note, key)?;
    scope.commit()?;
    refreshed(conn, id, before);
    Ok(())
}

/// Make a locked note an ordinary one again.
fn unlock(conn: &Connection, id: &str, key: &Key) -> Result<(), String> {
    let block = block(conn, id)?;
    let note = load_note(conn, id)?.and_then(|n| opened(n, &block, key)).ok_or(WRONG)?;
    let before = crate::deps::touch(conn, id)?;
    let scope = Scope::begin(conn)?;
    scope.execute("UPDATE notes SET content_type = ?1, data = NULL WHERE id = ?2", [&note.content_type, id]).map_err(|e| e.to_string())?;
    write_note(&scope, &NoteIn { id: note.id, title: note.title, content: note.content, content_type: note.content_type, tags: note.tags, fields: fields_in(note.fields) })?;
    scope.commit()?;
    refreshed(conn, id, before);
    Ok(())
}

/// Lock a locked note with another key: the old password opens neither part.
fn rekey(conn: &Connection, id: &str, old: &Key, new: &Key) -> Result<(), String> {
    let was = block(conn, id)?;
    let source = old.unseal("source", &was.source).ok_or(WRONG)?;
    let page = match &was.page {
        Some(p) => Some(new.seal("page", old.unseal("page", p).ok_or("this note's lock is damaged")?.to_vec())?),
        None => None,
    };
    put_block(conn, id, &Block { v: VERSION, salt: new.salt.clone(), source: new.seal("source", source.to_vec())?, page })
}

fn fields_in(fields: Vec<FieldOut>) -> Vec<FieldIn> {
    fields.into_iter().filter(|f| f.name != crate::note::SYSTEM_FIELD).map(|f| FieldIn { name: f.name, text: f.text }).collect()
}

fn refreshed(conn: &Connection, id: &str, before: crate::deps::Touch) {
    if let Err(e) = crate::deps::refresh_after_write(conn, id, before) {
        eprintln!("could not refresh what depends on a note: {e}");
    }
}

/// Keep the note's page as the app's page made it, with the images it shows. Says whether it did: not if the note was saved
/// since it was drawn.
fn keep_page(session: &Session, id: &str, revision: i64, html: &str, text: &str, images: &[String]) -> Result<bool, String> {
    let conn = &session.conn;
    if crate::note::unchanged_since(conn, id, revision).is_err() || !is_locked(conn, id)? {
        return Ok(false);
    }
    let mut block = block(conn, id)?;
    let key = session.open_key(id, &block).ok_or(LOCKED)?;
    let (mut kept, mut size) = (serde_json::Map::new(), 0);
    for image in images {
        let Some((t, data)) = crate::import::image_of(conn, image)?.filter(|(_, d)| size + d.len() <= IMAGES) else { continue };
        if !crate::html_export::may_show(conn, image)? {
            continue;
        }
        size += data.len();
        kept.insert(image.clone(), format!("data:{t};base64,{}", B64.encode(data)).into());
    }
    let page = serde_json::to_vec(&Page { html, text, images: kept }).map_err(|e| e.to_string())?;
    block.page = Some(key.seal("page", page)?);
    put_block(conn, id, &block)?;
    Ok(true)
}

// ---- the page's commands ----

/// The work of a command, off the main thread. A key takes a moment to make, which is done before the vault is held.
async fn with_session<T: Send + 'static>(state: &crate::session::VaultState, work: impl FnOnce(&mut Session) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || work(crate::vault::hold(&session).as_mut().ok_or_else(no_vault)?)).await.map_err(|e| e.to_string())?
}

async fn key(password: Zeroizing<String>, salt: Option<String>) -> Result<Key, String> {
    tauri::async_runtime::spawn_blocking(move || match salt {
        Some(salt) => Key::of(&password, &salt),
        None => Key::new(&password),
    })
    .await
    .map_err(|e| e.to_string())?
}

fn long_enough(password: &str) -> Result<(), String> {
    if password.chars().count() < SHORTEST {
        return Err(format!("a password needs at least {SHORTEST} characters"));
    }
    Ok(())
}

async fn salt(state: &crate::session::VaultState, id: &str) -> Result<String, String> {
    let id = id.to_string();
    with_session(state, move |s| block(&s.conn, &id).map(|b| b.salt)).await
}

fn shown(s: &Session, id: &str) -> Result<NoteOut, String> {
    s.note(id)?.ok_or_else(|| "that note is gone".to_string())
}

/// Lock a note, as it was saved at revision `base`, with a password it has from now on. It stays open.
#[tauri::command]
pub async fn lock_note(state: crate::session::VaultState, note_id: String, base: i64, password: String) -> Result<NoteOut, String> {
    let password = Zeroizing::new(password);
    long_enough(&password)?;
    let key = key(password, None).await?;
    with_session(&state, move |s| {
        lock(&s.conn, &note_id, base, &key)?;
        s.open.0.insert(note_id.clone(), key);
        crate::script::forget_vault(); // a worker may hold what its scripts made of it
        shown(s, &note_id)
    })
    .await
}

/// Open a locked note, until it is locked again.
#[tauri::command]
pub async fn lock_open(state: crate::session::VaultState, note_id: String, password: String) -> Result<NoteOut, String> {
    let salt = salt(&state, &note_id).await?;
    let key = key(Zeroizing::new(password), Some(salt)).await?;
    with_session(&state, move |s| {
        let _timed = crate::perf::time(&s.conn, "open locked note");
        let block = block(&s.conn, &note_id)?;
        if key.salt != block.salt || key.inner(&block).is_none() {
            return Err(WRONG.into());
        }
        s.open.0.insert(note_id.clone(), key);
        shown(s, &note_id)
    })
    .await
}

/// Lock an open note again, or every one.
#[tauri::command]
pub async fn lock_close(state: crate::session::VaultState, note_id: Option<String>) -> Result<(), String> {
    with_session(&state, move |s| {
        match note_id {
            Some(id) => drop(s.open.0.remove(&id)),
            None => s.open.0.clear(),
        }
        crate::script::forget_vault();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn lock_change(state: crate::session::VaultState, note_id: String, password: String, new_password: String) -> Result<NoteOut, String> {
    let (password, new_password) = (Zeroizing::new(password), Zeroizing::new(new_password));
    long_enough(&new_password)?;
    let old = key(password, Some(salt(&state, &note_id).await?)).await?;
    let new = key(new_password, None).await?;
    with_session(&state, move |s| {
        if old.salt != block(&s.conn, &note_id)?.salt {
            return Err(WRONG.into());
        }
        rekey(&s.conn, &note_id, &old, &new)?;
        s.open.0.insert(note_id.clone(), new);
        shown(s, &note_id)
    })
    .await
}

/// Take a note's lock off, which asks for its password even when it is open.
#[tauri::command]
pub async fn lock_remove(state: crate::session::VaultState, note_id: String, password: String) -> Result<NoteOut, String> {
    let key = key(Zeroizing::new(password), Some(salt(&state, &note_id).await?)).await?;
    with_session(&state, move |s| {
        unlock(&s.conn, &note_id, &key)?;
        s.open.0.remove(&note_id);
        shown(s, &note_id)
    })
    .await
}

#[derive(Serialize)]
pub struct Drawn {
    html: String,
    revision: i64,
}

/// An open note's page, for `lock_keep_page`: drawn as if no other note existed, or what they say would be kept with it.
#[tauri::command]
pub async fn lock_draw(state: crate::session::VaultState, note_id: String) -> Result<Drawn, String> {
    with_session(&state, move |s| {
        let note = s.open_note(&note_id).ok_or(LOCKED)?;
        crate::script::forget_vault();
        let html = crate::html_export::page_alone(&s.conn, &note, s.safe_mode);
        crate::script::forget_vault();
        Ok(Drawn { html: html?, revision: note.revision })
    })
    .await
}

#[tauri::command]
pub async fn lock_keep_page(state: crate::session::VaultState, note_id: String, revision: i64, html: String, text: String, images: Vec<String>) -> Result<bool, String> {
    with_session(&state, move |s| keep_page(s, &note_id, revision, &html, &text, &images)).await
}

#[cfg(test)]
impl Open {
    pub fn add(&mut self, id: &str, key: Key) {
        self.0.insert(id.into(), key);
    }
}

#[cfg(test)]
pub fn test_lock(conn: &Connection, id: &str, password: &str) -> Key {
    let key = Key::new(password).unwrap();
    let base = load_note(conn, id).unwrap().unwrap().revision;
    lock(conn, id, base, &key).unwrap();
    key
}

/// Keep a page with one image, `pic.png`.
#[cfg(test)]
pub fn test_keep(conn: &Connection, id: &str, key: &Key, html: &str) {
    let mut block = block(conn, id).unwrap();
    let page = Page { html, text: "hidden words", images: [("pic.png".to_string(), "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==".into())].into_iter().collect() };
    block.page = Some(key.seal("page", serde_json::to_vec(&page).unwrap()).unwrap());
    put_block(conn, id, &block).unwrap();
}

#[cfg(test)]
mod tests;

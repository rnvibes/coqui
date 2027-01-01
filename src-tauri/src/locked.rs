//! Notes locked with a password of their own.
//!
//! A locked note has the type `vnd.note-encrypted` and no text: what it says, its type and its fields are in a block in the
//! row's `data`, encrypted with a key made from the password. So whatever reads a note's text (a search, a query, a script,
//! a transclusion, MCP, a chat) finds none, locked or open. Outside the block stay its title, its dates and revision, and
//! the names of its `coqui:` fields, with the values of `coqui:keyring` (which keyring locks it), `coqui:permissions`
//! and `coqui:system-icon`. Its tags and every other field, and the other `coqui:` values, are inside. A query or a script
//! does not see a locked note; only a query that asks for its type does.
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
/// A note locked with a keyring's key (design/KEYRING.design.md): the same, and its block says which keyring.
const MEMBER: u32 = 2;
const ROUNDS: u32 = 600_000;
const SALT: usize = 16;
/// The shortest password a note is locked with. Opening asks for no length.
const SHORTEST: usize = 8;
/// Most bytes of images kept with the drawn page.
const IMAGES: usize = 16 * 1024 * 1024;

pub const WRONG: &str = "that is not the password of this note";
/// What a save of a note that is locked is told. The page knows it by this text (ui/note.js).
pub const LOCKED: &str = "this note is locked: unlock it first";
pub const KEYRING_MADE: &str = "a keyring is made with :keyring, and stays one";
const WRONG_RING: &str = "that is not the password of this keyring";
/// What says, outside the lock, which keyring locks a note: its id. The note shows no tags while it is locked.
pub const KEYRING_FIELD: &str = "coqui:keyring";
/// The app's fields whose values stay readable in a locked note, because the app needs them while it is locked. Any other
/// `coqui:` field keeps its name outside the lock and its value inside.
const READABLE: [&str; 3] = [KEYRING_FIELD, "coqui:permissions", "coqui:system-icon"];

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
    /// The id of the keyring whose key locks it, for a member of one; `salt` is then the keyring's key's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ring: Option<String>,
    /// A member that is an image: its bytes are in `source`. It says that it is one, never which.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    image: bool,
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
    /// Its tags, but its keyring's name, which `coqui:keyring` says in its place: a locked note shows no tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    /// An image's bytes, in base64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    data: Option<String>,
}

impl Inner {
    fn image(&self) -> Option<Vec<u8>> {
        B64.decode(self.data.as_ref()?).ok()
    }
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

/// The keys that are open: of notes locked with a password, by note, and of keyrings, by keyring.
#[derive(Default)]
pub struct Open {
    notes: HashMap<String, Key>,
    rings: HashMap<String, Key>,
}

/// What a keyring note keeps in its `data`: its key, wrapped by a key made from its password.
#[derive(Serialize, Deserialize)]
struct RingBlock {
    v: u32,
    /// The salt of the key made from the password.
    salt: String,
    /// The id of the keyring's key, which its members' blocks name as their salt.
    kid: String,
    key: Sealed,
}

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
        let mut inner: Inner = serde_json::from_slice(&self.unseal("source", &block.source)?).ok()?;
        // its type is sealed with it, so bringing the vault up to date could not rename it
        inner.content_type = types::settled(&inner.content_type).to_string();
        Some(inner)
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
    if !(block.v == VERSION && block.ring.is_none() || block.v == MEMBER && block.ring.is_some()) {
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
    note.media = crate::content_type::is_media(&inner.content_type);
    note.content_type = inner.content_type;
    // a value sealed leaves its name in the shell, empty: the sealed value takes its place. The keyring is the note's tag
    note.fields.retain(|f| f.name != KEYRING_FIELD && !inner.fields.iter().any(|i| i.name.trim() == f.name));
    note.fields.extend(inner.fields.into_iter().map(|f| FieldOut::new(f.name.trim(), f.text)));
    note.fields.sort_by(|a, b| a.name.cmp(&b.name));
    note.tags.extend(inner.tags);
    note.tags.sort();
    note.tags.dedup();
    note.lock = Some("open");
    Some(note)
}

impl Session {
    fn open_key(&self, id: &str, block: &Block) -> Option<&Key> {
        match &block.ring {
            Some(ring) => self.open.rings.get(ring),
            None => self.open.notes.get(id),
        }
        .filter(|k| k.salt == block.salt)
    }

    /// The key of a keyring, when it is unlocked.
    fn ring_key(&self, ring: &Ring) -> Result<&Key, String> {
        self.open.rings.get(&ring.id).ok_or_else(|| format!("unlock the keyring \"{}\" first", ring.title))
    }

    /// The image a member of a keyring is, while its keyring is unlocked: its type and its bytes.
    pub fn sealed_image(&self, id: &str) -> Option<(String, Vec<u8>)> {
        let block = block(&self.conn, id).ok().filter(|b| b.image)?;
        let inner = self.open_key(id, &block)?.inner(&block)?;
        let bytes = inner.image()?;
        crate::content_type::is_media(&inner.content_type).then_some((inner.content_type, bytes))
    }

    /// A note for the page, which alone is shown one that is open. A keyring is `locked` or `open` as its key is; a member
    /// says which keyring it is in.
    pub fn note(&self, id: &str) -> Result<Option<NoteOut>, String> {
        let Some(mut note) = load_note(&self.conn, id)? else { return Ok(None) };
        if note.content_type == types::KEYRING {
            note.lock = Some(if self.open.rings.contains_key(id) { "open" } else { "locked" });
            return Ok(Some(note));
        }
        if note.lock.is_none() {
            return Ok(Some(note));
        }
        // one whose lock cannot be read is shown as locked, so that it can be looked at and deleted
        let Ok(block) = block(&self.conn, id) else { return Ok(Some(note)) };
        if let Some(ring) = &block.ring {
            note.keyring = keyring_title(&self.conn, ring)?;
        }
        match self.open_key(id, &block) {
            Some(key) => {
                let mut note = opened(note, &block, key).ok_or_else(|| "this note's lock is damaged".to_string())?;
                // its keyring's name is a tag of it while it is open: that is how the page keeps it in the keyring
                if let Some(title) = note.keyring.clone().filter(|t| !note.tags.contains(t)) {
                    note.tags.push(title);
                    note.tags.sort();
                }
                Ok(Some(note))
            }
            None => Ok(Some(note)),
        }
    }

    /// The note that is open, if this is one.
    pub fn open_note(&self, id: &str) -> Option<NoteOut> {
        self.note(id).ok().flatten().filter(|n| n.lock == Some("open"))
    }

    /// What was saved of a note, as `write_note` has it: one that is locked is encrypted. Its tags say whether it is in a
    /// keyring: a note given a keyring's name joins it (the keyring must be unlocked), and one that loses it leaves it.
    pub fn save(&self, note: &NoteIn) -> Result<Saved, String> {
        let ring = keyring_of(&self.conn, &note.tags)?;
        let locked = is_locked(&self.conn, &note.id)?;
        if note.content_type == types::ENCRYPTED {
            // a note saved as it is shown while locked: its title, and nothing else. It shows no tags and its fields are
            // sealed, so what it keeps is what it has, and its keyring cannot change
            if locked {
                let stored = load_note(&self.conn, &note.id)?.ok_or("this note is gone")?;
                return write_note(&self.conn, &NoteIn { tags: stored.tags, fields: fields_in(stored.fields), ..note.clone() });
            }
            return write_note(&self.conn, note);
        }
        if !locked {
            return match ring {
                None => write_note(&self.conn, note),
                Some(ring) => join(&self.conn, note, self.ring_key(&ring)?, &ring.id),
            };
        }
        let block = block(&self.conn, &note.id)?;
        let key = self.open_key(&note.id, &block).ok_or(LOCKED)?;
        // an image's bytes are not what the page saves: they are kept as they were
        let inner = key.inner(&block).ok_or("this note's lock is damaged")?;
        let image = inner.image();
        match (block.ring.as_deref(), ring) {
            (None, None) => seal(&self.conn, note, key, None, image.as_deref()),
            (Some(had), Some(ring)) if had == ring.id => seal(&self.conn, note, key, Some(&ring.id), image.as_deref()),
            // from its own password, or another keyring, to this one
            (_, Some(ring)) => seal(&self.conn, note, self.ring_key(&ring)?, Some(&ring.id), image.as_deref()),
            (Some(_), None) => leave(&self.conn, note, &inner),
        }
    }
}

/// A keyring, as a note's tags name it.
struct Ring {
    id: String,
    title: String,
}

/// The keyring a note's tags put it in, if any. Two are refused: a note is in one keyring at most.
fn keyring_of(conn: &Connection, tags: &[String]) -> Result<Option<Ring>, String> {
    let mut found: Vec<Ring> = Vec::new();
    for tag in tags {
        let id: Option<String> = conn
            .query_row("SELECT id FROM notes WHERE content_type = ?1 AND title = ?2", [types::KEYRING, tag.trim()], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        if let Some(id) = id.filter(|id| !found.iter().any(|f| f.id == *id)) {
            found.push(Ring { id, title: tag.trim().to_string() });
        }
    }
    if found.len() > 1 {
        return Err(format!("a note can be in one keyring only, not \"{}\" and \"{}\"", found[0].title, found[1].title));
    }
    Ok(found.pop())
}

/// Whether a locked note is an image, locked with its own password or in a keyring: so a page can show it in its place,
/// and the media scheme serve it while it is open.
pub fn is_sealed_image(conn: &Connection, id: &str) -> bool {
    block(conn, id).is_ok_and(|b| b.image)
}

/// The name of the first keyring among `tags`, if any.
pub fn keyring_in(conn: &Connection, tags: &[String]) -> Result<Option<String>, String> {
    for tag in tags {
        let is: bool = conn
            .query_row("SELECT count(*) > 0 FROM notes WHERE content_type = ?1 AND title = ?2", [types::KEYRING, tag.trim()], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if is {
            return Ok(Some(tag.trim().to_string()));
        }
    }
    Ok(None)
}

fn keyring_title(conn: &Connection, id: &str) -> Result<Option<String>, String> {
    conn.query_row("SELECT title FROM notes WHERE id = ?1 AND content_type = ?2", [id, types::KEYRING], |r| r.get(0)).optional().map_err(|e| e.to_string())
}

/// How many notes a keyring has: those tagged with its name, which are all its members.
fn members(conn: &Connection, id: &str, title: &str) -> Result<i64, String> {
    // those that say so in a field, and those locked before that, which are tagged with its name
    conn.query_row(
        "SELECT (SELECT count(*) FROM note_field WHERE name = ?1 AND value_text = ?2) + (SELECT count(*) FROM note_tag t WHERE t.tag = ?3 AND NOT EXISTS (SELECT 1 FROM note_field f WHERE f.note_id = t.note_id AND f.name = ?1 AND f.value_text = ?2))",
        [KEYRING_FIELD, id, title],
        |r| r.get(0),
    )
    .map_err(|e| e.to_string())
}

/// A keyring with members keeps its name, which is their tag.
pub fn may_rename_keyring(conn: &Connection, id: &str, title: &str) -> Result<(), String> {
    match keyring_title(conn, id)? {
        Some(had) if had != title.trim() && members(conn, id, &had)? > 0 => Err(format!("the keyring \"{had}\" has notes in it, and keeps its name: take its tag off them first")),
        _ => Ok(()),
    }
}

/// A keyring with members is not deleted: they would be locked for good.
pub fn may_delete_keyring(conn: &Connection, id: &str) -> Result<(), String> {
    match keyring_title(conn, id)? {
        Some(title) if members(conn, id, &title)? > 0 => Err(format!("the keyring \"{title}\" has notes in it: take its tag off them before deleting it")),
        _ => Ok(()),
    }
}

fn ring_block(conn: &Connection, id: &str) -> Result<RingBlock, String> {
    let data: Option<Option<Vec<u8>>> = conn
        .query_row("SELECT data FROM notes WHERE id = ?1 AND content_type = ?2", [id, types::KEYRING], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    let block: RingBlock = data.flatten().and_then(|d| serde_json::from_slice(&d).ok()).ok_or("this keyring is gone, or damaged")?;
    if block.v != VERSION {
        return Err("this keyring was made by a newer version of Coqui".into());
    }
    Ok(block)
}

fn put_ring_block(conn: &Connection, id: &str, block: &RingBlock) -> Result<(), String> {
    let data = serde_json::to_vec(block).map_err(|e| e.to_string())?;
    conn.execute("UPDATE notes SET data = ?1 WHERE id = ?2 AND content_type = ?3", rusqlite::params![data, id, types::KEYRING]).map(|_| ()).map_err(|e| e.to_string())
}

/// The keyring's key, which the key made from its password unwraps.
fn unwrap_ring(block: &RingBlock, by: &Key) -> Result<Key, String> {
    if by.salt != block.salt {
        return Err(WRONG_RING.into());
    }
    let raw = by.unseal("ring", &block.key).ok_or(WRONG_RING)?;
    let bytes: [u8; 32] = raw.as_slice().try_into().map_err(|_| "this keyring is damaged")?;
    Ok(Key { salt: block.kid.clone(), bytes: Zeroizing::new(bytes) })
}

/// Make a keyring named `title`, whose key `by` (made from its password) wraps. Gives its id and its key.
fn make_keyring(conn: &Connection, title: &str, by: &Key) -> Result<(String, Key), String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("a keyring needs a name".into());
    }
    if members(conn, "", title)? > 0 {
        return Err(format!("notes are tagged \"{title}\" already, and would be in the keyring without being locked: choose another name, or take the tag off them"));
    }
    let bytes = Zeroizing::new(random::<32>()?);
    let kid = B64.encode(random::<SALT>()?);
    let block = RingBlock { v: VERSION, salt: by.salt.clone(), kid: kid.clone(), key: by.seal("ring", bytes.to_vec())? };
    let id = uuid::Uuid::new_v4().to_string();
    let scope = Scope::begin(conn)?;
    write_note(&scope, &NoteIn { id: id.clone(), title: title.into(), content: String::new(), content_type: types::NOTE.into(), tags: vec![], fields: vec![] })?;
    let data = serde_json::to_vec(&block).map_err(|e| e.to_string())?;
    scope.execute("UPDATE notes SET content_type = ?1, data = ?2 WHERE id = ?3", rusqlite::params![types::KEYRING, data, id]).map_err(|e| e.to_string())?;
    scope.commit()?;
    Ok((id, Key { salt: kid, bytes }))
}

/// A note that is not locked joins a keyring: it is written locked with the keyring's key, its text never written plain.
fn join(conn: &Connection, note: &NoteIn, key: &Key, ring: &str) -> Result<Saved, String> {
    may_lock(&note.id, &note.title, &note.content_type, &note.fields)?;
    conn.execute_batch("PRAGMA secure_delete = ON").map_err(|e| e.to_string())?;
    let scope = Scope::begin(conn)?;
    // an image's bytes go into the lock with it, and its hash, which would say which image it is, goes
    let image = crate::import::image_of(&scope, &note.id)?.map(|(_, bytes)| bytes);
    if image.is_some() {
        scope.execute("UPDATE notes SET data_hash = NULL WHERE id = ?1", [&note.id]).map_err(|e| e.to_string())?;
    }
    if stored_type(&scope, &note.id)?.is_none() {
        // a note not saved before: a row with its title and nothing else, which is locked at once
        write_note(&scope, &NoteIn { content: String::new(), tags: vec![], fields: vec![], ..note.clone() })?;
    }
    scope.execute("UPDATE notes SET content = '', content_type = ?1, data = x'' WHERE id = ?2", [types::ENCRYPTED, &note.id]).map_err(|e| e.to_string())?;
    scope.execute("DELETE FROM note_dep WHERE src_id = ?1", [&note.id]).map_err(|e| e.to_string())?;
    scope.execute("DELETE FROM note_edge WHERE src_id = ?1", [&note.id]).map_err(|e| e.to_string())?;
    let saved = seal(&scope, note, key, Some(ring), image.as_deref())?;
    scope.commit()?;
    Ok(saved)
}

/// A member that lost its keyring's tag: an ordinary note again, as it was saved. An image is its picture again, with the
/// hash that finds the same bytes when they are imported.
fn leave(conn: &Connection, note: &NoteIn, inner: &Inner) -> Result<Saved, String> {
    let scope = Scope::begin(conn)?;
    match inner.image() {
        Some(bytes) => {
            let hash = crate::import::sha256_hex(&bytes);
            scope
                .execute("UPDATE notes SET content_type = ?1, data = ?2, data_hash = ?3 WHERE id = ?4", rusqlite::params![inner.content_type, bytes, hash, note.id])
                .map_err(|e| e.to_string())?;
        }
        None => {
            scope.execute("UPDATE notes SET content_type = ?1, data = NULL WHERE id = ?2", [&note.content_type, &note.id]).map_err(|e| e.to_string())?;
        }
    }
    let fields = note.fields.iter().filter(|f| f.name.trim() != KEYRING_FIELD).cloned().collect();
    let saved = write_note(&scope, &NoteIn { content_type: inner.content_type.clone(), fields, ..note.clone() })?;
    scope.commit()?;
    Ok(saved)
}

/// What may be locked, with a password of its own or in a keyring: a Rana, Markdown or plain text note, or an image.
fn may_lock(id: &str, title: &str, content_type: &str, fields: &[FieldIn]) -> Result<(), String> {
    if ![types::NOTE, types::MARKDOWN, types::PLAIN].contains(&content_type) && !crate::content_type::is_media(content_type) {
        return Err("only a Rana, Markdown or plain text note, or an image, can be locked".into());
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
fn seal(conn: &Connection, note: &NoteIn, key: &Key, ring: Option<&str>, image: Option<&[u8]>) -> Result<Saved, String> {
    // the keyring is what the tags say, and is written below: a field of it from the page is not taken
    let fields: Vec<FieldIn> = note.fields.iter().filter(|f| f.name.trim().to_lowercase() != KEYRING_FIELD).cloned().collect();
    may_lock(&note.id, &note.title, &note.content_type, &fields)?;
    let ring_title = match ring {
        Some(id) => keyring_title(conn, id)?,
        None => None,
    };
    // outside the lock: the name of each `coqui:` field, and its value only if the app needs it; inside: all else, tags too
    let (app, mut inner): (Vec<FieldIn>, Vec<FieldIn>) = fields.into_iter().filter(|f| !f.name.trim().is_empty()).partition(|f| crate::mcp::is_app_field(&f.name));
    let mut outer: Vec<FieldIn> = Vec::new();
    for f in app {
        if READABLE.contains(&f.name.trim().to_lowercase().as_str()) {
            outer.push(f);
        } else {
            outer.push(FieldIn { name: f.name.clone(), text: String::new() });
            inner.push(f);
        }
    }
    if let Some(id) = ring {
        outer.push(FieldIn { name: KEYRING_FIELD.into(), text: id.to_string() });
    }
    let tags: Vec<String> = note.tags.iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty() && Some(t) != ring_title.as_ref()).collect();
    // a name that is a note's own property is refused in a locked note too
    if let Some(f) = inner.iter().find(|f| crate::note::RESERVED.contains(&f.name.trim())) {
        return Err(format!("`{0}` is a built-in note property; name your own field with a prefix, such as book.{0}", f.name.trim()));
    }
    let scope = Scope::begin(conn)?;
    let was: Option<String> = scope.query_row("SELECT title FROM notes WHERE id = ?1", [&note.id], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    let shell = NoteIn { content: String::new(), content_type: types::ENCRYPTED.into(), tags: vec![], fields: outer, ..note.clone() };
    let saved = write_note(&scope, &shell)?;
    // a link to itself follows its new name, as in any note
    let (mut content, mut inner) = (note.content.clone(), inner);
    if let Some(old) = was.filter(|old| !old.is_empty() && *old != saved.title) {
        content = crate::links::rename_in_content(&content, &note.content_type, &old, &saved.title);
        inner.iter_mut().for_each(|f| f.text = crate::links::rename_in_field(&f.text, &old, &saved.title));
    }
    let inner = Inner { content_type: note.content_type.clone(), content, fields: inner, tags, data: image.map(|b| B64.encode(b)) };
    let text = serde_json::to_vec(&inner).map_err(|e| e.to_string())?;
    let v = if ring.is_some() { MEMBER } else { VERSION };
    put_block(&scope, &note.id, &Block { v, salt: key.salt.clone(), source: key.seal("source", text)?, page: None, ring: ring.map(str::to_string), image: image.is_some() })?;
    scope.commit()?;
    let mut fields = saved.fields;
    fields.retain(|f| f.name != KEYRING_FIELD && !inner.fields.iter().any(|i| i.name.trim() == f.name));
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
    // an image's bytes go into the lock, and its hash, which would say which image it is, goes
    let image = crate::import::image_of(&scope, id)?.map(|(_, bytes)| bytes);
    scope.execute("UPDATE notes SET content = '', content_type = ?1, data = x'', data_hash = NULL WHERE id = ?2", [types::ENCRYPTED, id]).map_err(|e| e.to_string())?;
    // what its scripts read and linked to
    scope.execute("DELETE FROM note_dep WHERE src_id = ?1", [id]).map_err(|e| e.to_string())?;
    scope.execute("DELETE FROM note_edge WHERE src_id = ?1", [id]).map_err(|e| e.to_string())?;
    seal(&scope, &note, key, None, image.as_deref())?;
    scope.commit()?;
    refreshed(conn, id, before);
    Ok(())
}

/// Make a locked note an ordinary one again.
/// An image is its picture again, with its hash, as one that leaves a keyring is.
fn unlock(conn: &Connection, id: &str, key: &Key) -> Result<(), String> {
    let block = block(conn, id)?;
    let inner = key.inner(&block).ok_or(WRONG)?;
    let note = load_note(conn, id)?.and_then(|n| opened(n, &block, key)).ok_or(WRONG)?;
    let before = crate::deps::touch(conn, id)?;
    leave(conn, &NoteIn { id: note.id, title: note.title, content: note.content, content_type: note.content_type, tags: note.tags, fields: fields_in(note.fields) }, &inner)?;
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
    put_block(conn, id, &Block { v: was.v, salt: new.salt.clone(), source: new.seal("source", source.to_vec())?, page, ring: was.ring, image: was.image })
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
    if block.ring.is_some() || block.image {
        // an export's reader opens a note with its own password, which a keyring's member has not; and an image's page is
        // the image, which an export does not carry
        return Ok(false);
    }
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
        s.open.notes.insert(note_id.clone(), key);
        crate::script::forget_vault(); // a worker may hold what its scripts made of it
        shown(s, &note_id)
    })
    .await
}

/// What unlocks a note: its own password (with this salt), or a keyring's (this keyring, with this salt).
enum Opener {
    Note(String),
    Ring(String, String),
}

/// A keyring is unlocked by its password, and so is a member of one.
fn opener(conn: &Connection, id: &str) -> Result<Opener, String> {
    if stored_type(conn, id)?.as_deref() == Some(types::KEYRING) {
        return Ok(Opener::Ring(id.into(), ring_block(conn, id)?.salt));
    }
    let block = block(conn, id)?;
    match block.ring {
        Some(ring) => {
            let salt = ring_block(conn, &ring)?.salt;
            Ok(Opener::Ring(ring, salt))
        }
        None => Ok(Opener::Note(block.salt)),
    }
}

async fn opener_of(state: &crate::session::VaultState, id: &str) -> Result<Opener, String> {
    let id = id.to_string();
    with_session(state, move |s| opener(&s.conn, &id)).await
}

/// Open a locked note, until it is locked again. A keyring, or a member of one, opens the whole keyring.
#[tauri::command]
pub async fn lock_open(state: crate::session::VaultState, note_id: String, password: String) -> Result<NoteOut, String> {
    match opener_of(&state, &note_id).await? {
        Opener::Note(salt) => {
            let key = key(Zeroizing::new(password), Some(salt)).await?;
            with_session(&state, move |s| {
                let _timed = crate::perf::time(&s.conn, "open locked note");
                let block = block(&s.conn, &note_id)?;
                if key.salt != block.salt || key.inner(&block).is_none() {
                    return Err(WRONG.into());
                }
                s.open.notes.insert(note_id.clone(), key);
                shown(s, &note_id)
            })
            .await
        }
        Opener::Ring(ring, salt) => {
            let by = key(Zeroizing::new(password), Some(salt)).await?;
            with_session(&state, move |s| {
                let key = unwrap_ring(&ring_block(&s.conn, &ring)?, &by)?;
                s.open.rings.insert(ring, key);
                crate::script::forget_vault();
                shown(s, &note_id)
            })
            .await
        }
    }
}

/// Lock an open note again, or every one. A keyring, or a member of one, locks the whole keyring.
#[tauri::command]
pub async fn lock_close(state: crate::session::VaultState, note_id: Option<String>) -> Result<(), String> {
    with_session(&state, move |s| {
        close(s, note_id.as_deref())?;
        crate::script::forget_vault();
        Ok(())
    })
    .await
}

/// Let go of a note's key, or a keyring's (for the keyring, or any member of it), or every key.
fn close(s: &mut Session, note_id: Option<&str>) -> Result<(), String> {
    let Some(id) = note_id else {
        s.open.notes.clear();
        s.open.rings.clear();
        return Ok(());
    };
    drop(s.open.notes.remove(id));
    let ring = if stored_type(&s.conn, id)?.as_deref() == Some(types::KEYRING) { Some(id.to_string()) } else { block(&s.conn, id).ok().and_then(|b| b.ring) };
    if let Some(ring) = ring {
        drop(s.open.rings.remove(&ring));
    }
    Ok(())
}

/// Change a note's password, or a keyring's: a keyring's key is wrapped again, and no member is touched.
#[tauri::command]
pub async fn lock_change(state: crate::session::VaultState, note_id: String, password: String, new_password: String) -> Result<NoteOut, String> {
    let (password, new_password) = (Zeroizing::new(password), Zeroizing::new(new_password));
    long_enough(&new_password)?;
    match opener_of(&state, &note_id).await? {
        Opener::Note(salt) => {
            let old = key(password, Some(salt)).await?;
            let new = key(new_password, None).await?;
            with_session(&state, move |s| {
                if old.salt != block(&s.conn, &note_id)?.salt {
                    return Err(WRONG.into());
                }
                rekey(&s.conn, &note_id, &old, &new)?;
                s.open.notes.insert(note_id.clone(), new);
                shown(s, &note_id)
            })
            .await
        }
        Opener::Ring(ring, salt) => {
            let old = key(password, Some(salt)).await?;
            let new = key(new_password, None).await?;
            with_session(&state, move |s| {
                let mut block = ring_block(&s.conn, &ring)?;
                let key = unwrap_ring(&block, &old)?;
                block.salt = new.salt.clone();
                block.key = new.seal("ring", key.bytes.to_vec())?;
                put_ring_block(&s.conn, &ring, &block)?;
                s.open.rings.insert(ring, key);
                shown(s, &note_id)
            })
            .await
        }
    }
}

/// Take a note's lock off, which asks for its password even when it is open. A keyring keeps its lock, and a member
/// leaves its keyring by losing its tag.
#[tauri::command]
pub async fn lock_remove(state: crate::session::VaultState, note_id: String, password: String) -> Result<NoteOut, String> {
    let salt = match opener_of(&state, &note_id).await? {
        Opener::Note(salt) => salt,
        Opener::Ring(ring, _) if ring == note_id => return Err("a keyring keeps its lock".into()),
        Opener::Ring(..) => return Err("a note in a keyring leaves it when its tag is taken off".into()),
    };
    let key = key(Zeroizing::new(password), Some(salt)).await?;
    with_session(&state, move |s| {
        unlock(&s.conn, &note_id, &key)?;
        s.open.notes.remove(&note_id);
        shown(s, &note_id)
    })
    .await
}

/// Make a keyring named `title`, locked by `password`. It is unlocked until it is locked again.
#[tauri::command]
pub async fn keyring_new(state: crate::session::VaultState, title: String, password: String) -> Result<NoteOut, String> {
    let password = Zeroizing::new(password);
    long_enough(&password)?;
    let by = key(password, None).await?;
    with_session(&state, move |s| {
        let (id, key) = make_keyring(&s.conn, &title, &by)?;
        s.open.rings.insert(id.clone(), key);
        shown(s, &id)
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
        self.notes.insert(id.into(), key);
    }
    pub fn clear(&mut self) {
        self.notes.clear();
        self.rings.clear();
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

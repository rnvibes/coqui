//! References: the bibliographic entry of a file you read, kept as a note in BibTeX's own terms (see [`reference`]),
//! found from the file itself (see [`extract`]), and cited in APA 7, MLA 9, Chicago or BibTeX (see [`style`]).
//!
//! - [`reference`]: the entry, and how its fields sit on a note.
//! - [`names`], [`ids`], [`key`]: personal names, identifiers and dates, and the cite key. One of each.
//! - [`bookends`]: the rules scan of a document's first and last pages.
//! - [`extract`]: the order the sources are asked in: the file, the scan, the model, the file's name.
//! - [`entries`]: BibTeX and `.nbib` entries, from a file or pasted.
//! - [`store`]: reference notes in the vault.
//! - [`style`]: the citation styles.

mod bookends;
pub mod doi;
pub mod entries;
mod extract;
mod ids;
mod key;
mod names;
mod reference;
mod store;
mod style;
#[cfg(test)]
mod api_tests;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::sync::{LazyLock, Mutex};

use serde::Serialize;

pub use extract::scan_file;
pub use reference::{field_order, known_note_field_names, Citation, ENTRY_TYPES};
pub use store::{attach_file, create_reference, find_citation_by_doi, find_citation_for_file, load_reference, migrate, save_reference};
#[cfg(test)]
pub use store::find_citation_for_path;
pub use style::{create_renderer, short_label, CitationStyle, Locator};


/// A file's reference, as the page edits it: its title (the cite key), whether it was just made, its entry type and
/// fields by their BibTeX names, and for the editor the types there are and the fields each one asks for.
#[derive(Debug, Clone, Serialize)]
pub struct CitationResult {
    pub title: String,
    pub created: bool,
    pub entry_type: String,
    pub fields: BTreeMap<String, String>,
    pub types: Vec<String>,
    pub orders: BTreeMap<String, Vec<String>>,
}

impl CitationResult {
    fn of(cite: Citation, created: bool) -> Self {
        let EntryTypes { types, orders } = entry_types();
        Self { title: cite.key.clone(), created, entry_type: cite.kind().to_string(), fields: cite.fields, types, orders }
    }
}

/// The entry types there are and the fields each one asks for, in the order a form lays them out.
#[derive(Debug, Clone, Serialize)]
pub struct EntryTypes {
    pub types: Vec<String>,
    pub orders: BTreeMap<String, Vec<String>>,
}

/// The entry types, for the Library's form that makes a reference.
#[tauri::command]
pub fn entry_types() -> EntryTypes {
    EntryTypes {
        types: ENTRY_TYPES.iter().map(|t| t.to_string()).collect(),
        orders: ENTRY_TYPES.iter().map(|t| (t.to_string(), field_order(t).into_iter().map(String::from).collect())).collect(),
    }
}

/// The entry typed in the Library's form: `entry_type` must be one there is, and it must name a title or an author.
fn typed_entry(entry_type: &str, fields: &BTreeMap<String, String>) -> Result<Citation, String> {
    let entry_type = entry_type.trim();
    if !ENTRY_TYPES.contains(&entry_type) {
        return Err(format!("`{entry_type}` is not a BibTeX entry type"));
    }
    let mut cite = Citation { entry_type: entry_type.to_string(), ..Citation::default() };
    for (name, value) in fields {
        cite.set(name.trim(), value);
    }
    if !cite.has("title") && !cite.has("author") {
        return Err("Give the reference a title or an author.".into());
    }
    Ok(cite)
}

/// What the scan found for files opened this session that have no reference yet, by path, so the first quote does not
/// wait for it (see `prepare_citation`).
static SCANNED: LazyLock<Mutex<HashMap<String, Citation>>> = LazyLock::new(Default::default);

fn with_conn<T>(state: &crate::session::VaultState, f: impl FnOnce(&rusqlite::Connection) -> Result<T, String>) -> Result<T, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(crate::note::no_vault)?;
    f(&session.conn)
}

/// The reference with the DOI and the title of what was found in a file. The DOI alone is not enough: the scan reads a
/// file's last pages, where the DOI of a work it cites may be.
fn same_work(conn: &rusqlite::Connection, found: &Citation) -> Result<Option<Citation>, String> {
    if !found.has("doi") {
        return Ok(None);
    }
    let plain = |c: &Citation| c.field("title").chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let kept = find_citation_by_doi(conn, found.field("doi"))?.and_then(|t| load_reference(conn, &t));
    Ok(kept.filter(|kept| {
        let (a, b) = (plain(kept), plain(found));
        let (short, long) = if a.len() < b.len() { (&a, &b) } else { (&b, &a) };
        // a subtitle may be missing from one of them
        !short.is_empty() && (short == long || (short.len() >= 12 && long.starts_with(short.as_str())))
    }))
}

/// The reference the file at `path` already has.
fn existing(state: &crate::session::VaultState, path: &str) -> Result<Option<Citation>, String> {
    with_conn(state, |conn| Ok(find_citation_for_file(conn, path)?.and_then(|title| load_reference(conn, &title))))
}

/// Scan the file at `path` in the background when it is opened, so its reference is ready to be made the moment
/// something is quoted from it. Nothing is written: a file only opened gets no reference.
#[tauri::command]
pub async fn prepare_citation(path: String, state: crate::session::VaultState) -> Result<(), String> {
    if existing(&state, &path)?.is_some() || SCANNED.lock().unwrap().contains_key(&path) {
        return Ok(());
    }
    let p = path.clone();
    let model = with_conn(&state, |conn| Ok(crate::model_note::of_new_chats(conn)))?;
    let found = tauri::async_runtime::spawn_blocking(move || scan_file(&p, model.as_ref())).await.map_err(|e| format!("citation scan failed: {e}"))?;
    SCANNED.lock().unwrap().insert(path, found);
    Ok(())
}

/// The reference for the file at `path`, made the first time something is quoted from it: from what
/// `prepare_citation` found, or by scanning now if it has not.
#[tauri::command]
pub async fn ensure_citation(path: String, state: crate::session::VaultState) -> Result<CitationResult, String> {
    if let Some(cite) = existing(&state, &path)? {
        return Ok(CitationResult::of(cite, false));
    }
    let scanned = SCANNED.lock().unwrap().remove(&path);
    let found = match scanned {
        Some(found) => found,
        None => {
            let p = path.clone();
            let model = with_conn(&state, |conn| Ok(crate::model_note::of_new_chats(conn)))?;
            tauri::async_runtime::spawn_blocking(move || scan_file(&p, model.as_ref())).await.map_err(|e| format!("citation scan failed: {e}"))?
        }
    };
    with_conn(&state, |conn| {
        // made meanwhile (a second quote, another window): that one stands
        if let Some(cite) = find_citation_for_file(conn, &path)?.and_then(|t| load_reference(conn, &t)) {
            return Ok(CitationResult::of(cite, false));
        }
        // the work is in the Library already, by its DOI: the file joins that reference
        if let Some(cite) = same_work(conn, &found)? {
            attach_file(conn, &cite.key, &path)?;
            return Ok(CitationResult::of(cite, false));
        }
        let title = create_reference(conn, &path, &found)?;
        let cite = load_reference(conn, &title).ok_or_else(|| format!("reference `{title}` was not saved"))?;
        Ok(CitationResult::of(cite, true))
    })
}

/// Make a reference note, of no file, from the entry typed in the Library's form (BibTeX names to values).
#[tauri::command(async)]
pub fn new_reference(entry_type: String, fields: BTreeMap<String, String>, state: crate::session::VaultState) -> Result<CitationResult, String> {
    let cite = typed_entry(&entry_type, &fields)?;
    with_conn(&state, |conn| {
        let title = create_reference(conn, "", &cite)?;
        let cite = load_reference(conn, &title).ok_or_else(|| format!("reference `{title}` was not saved"))?;
        Ok(CitationResult::of(cite, true))
    })
}

/// Save the fields edited in the annotate form on the reference titled `title`.
#[tauri::command(async)]
pub fn update_citation_fields(title: String, entry_type: String, fields: BTreeMap<String, String>, state: crate::session::VaultState) -> Result<CitationResult, String> {
    with_conn(&state, |conn| save_reference(conn, &title, &entry_type, &fields).map(|cite| CitationResult::of(cite, false)))
}

//! A file dropped on Coqui or chosen in File ▸ Import. `drop_plan` says where each one goes: a kind with a routine of
//! its own (an image, a model, HTML, `.tid`, an Office file) to `import_file`, a PDF, an EPUB, a `.bib` or a `.nbib` to the Library, and
//! text here. A binary with no routine is refused.
//!
//! Text files become notes, each titled by its file name. A Rana file (`.rana`, what the exporter writes) is a Rana note
//! as it is; plain text, Markdown and Org files are what the Files tab makes of them. Any other text is marked up by the
//! model where it can be (see `refine`), and is otherwise kept verbatim. A folder gives the files of the four kinds.
//!
//! An import is two calls. `import_text_scan` says, for each file, whether it is new, the same as the note of its title
//! (skipped), or different from it; the page asks what to do about each different one, and `import_text_apply` does it:
//! update the note with the file, or keep both as a copy, `Title 1`, `Title 2`, ...

use std::collections::{HashMap, HashSet};
use std::path::Path;

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::content_type;
use crate::import::{sha256_hex, CAPTURED_AT, CAPTURED_BY, CAPTURED_PATH, CAPTURED_SHA256, MAX_TEXT_BYTES};
use crate::note::{load_note, write_note_refreshing, FieldIn, NoteIn};

/// The kinds of file these imports take, by extension.
pub const EXTENSIONS: &[&str] = &["rana", "txt", "text", "md", "markdown", "org"];

/// Whether `path` names a file these imports take.
pub fn is_text_import(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Whether the start of the file reads as text: UTF-8 (a character may be cut at the end) with no NUL.
fn reads_as_text(path: &Path) -> std::io::Result<bool> {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(path)?.take(8192).read_to_end(&mut head)?;
    let utf8 = match std::str::from_utf8(&head) {
        Ok(_) => true,
        Err(e) => head.len() == 8192 && e.error_len().is_none(),
    };
    Ok(utf8 && !head.contains(&0))
}

/// Where a path goes: `folder` and `text` are imported here, `file` by `import_file`, `source` and `entries` by the Library,
/// `recording` is transcribed (see `transcribe`), and `refused` goes nowhere (with why).
fn route_of(path: &Path) -> (&'static str, Option<String>) {
    let name = path.to_string_lossy();
    if path.is_dir() {
        ("folder", None)
    } else if !path.is_file() {
        ("refused", Some("not a file that can be read".to_string()))
    } else if is_text_import(path) {
        ("text", None)
    } else if crate::pdf::is_pdf(&name) || crate::epub::is_epub(&name) {
        ("source", None)
    } else if crate::citation::entries::is_entry_file(path) {
        ("entries", None)
    } else if crate::transcribe::is_recording(path) {
        ("recording", None)
    } else if crate::import::importable(&name) {
        ("file", None)
    } else {
        match reads_as_text(path) {
            Ok(true) => ("text", None),
            Ok(false) => ("refused", Some("a binary file of a kind Coqui does not take yet".to_string())),
            Err(e) => ("refused", Some(format!("can't be read: {e}"))),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Routed {
    pub path: String,
    pub route: &'static str,
    pub reason: Option<String>,
    /// For a recording, the tag that plays it.
    pub tag: Option<String>,
}

/// What becomes of each dropped or chosen path.
#[tauri::command(async)]
pub fn drop_plan(paths: Vec<String>) -> Vec<Routed> {
    paths
        .into_iter()
        .map(|path| {
            let (route, reason) = route_of(Path::new(&path));
            if route != "recording" {
                return Routed { path, route, reason, tag: None };
            }
            match crate::files::viewer_note(&path) {
                Ok(tag) => Routed { path, route, reason, tag },
                Err(e) => Routed { path, route: "refused", reason: Some(e), tag: None },
            }
        })
        .collect()
}

/// A file as the note it would be.
struct Converted {
    title: String,
    content: String,
    content_type: String,
    tags: Vec<String>,
    fields: Vec<FieldIn>,
    /// Text of a kind with no routine: kept verbatim, unless the model marks it up.
    unknown: bool,
}

/// The title a file name gives: its name without the extension, with what a title cannot hold made into `_`.
fn title_of(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let clean: String = stem.chars().map(|c| if matches!(c, '|' | '[' | ']' | '"' | '\n' | '\r') { '_' } else { c }).collect();
    let clean = clean.trim();
    if clean.is_empty() { "Untitled".to_string() } else { clean.to_string() }
}

fn convert(path: &Path) -> Result<Converted, String> {
    let shown = path.display();
    let meta = std::fs::metadata(path).map_err(|e| format!("can't read {shown}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{shown} is not a file"));
    }
    if meta.len() > MAX_TEXT_BYTES {
        return Err(format!("{shown} is over the {} MB a note may be", MAX_TEXT_BYTES / (1024 * 1024)));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("can't read {shown}: {e}"))?;
    let hash = sha256_hex(&bytes);
    let text = String::from_utf8(bytes).map_err(|_| format!("{shown} is not UTF-8 text"))?;
    let text = text.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(text);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let mut tags = Vec::new();
    let mut fields = vec![
        FieldIn { name: CAPTURED_PATH.into(), text: path.to_string_lossy().to_string() },
        FieldIn { name: CAPTURED_SHA256.into(), text: hash },
        FieldIn { name: CAPTURED_AT.into(), text: jiff::Timestamp::now().to_string() },
    ];
    let unknown = !is_text_import(path);
    let (content, content_type) = match ext.as_str() {
        "rana" => (text, content_type::NOTE),
        "md" | "markdown" => (text, content_type::MARKDOWN),
        "org" => {
            let imp = crate::org::to_rana(&text, path.parent());
            tags = imp.tags;
            for (k, v) in imp.fields {
                if !fields.iter().any(|f| f.name == k) {
                    fields.push(FieldIn { name: k, text: v });
                }
            }
            (imp.content, content_type::NOTE)
        }
        "txt" | "text" => (text, content_type::PLAIN),
        _ if route_of(path).0 == "text" && !text.contains('\0') => (text, content_type::PLAIN),
        _ => return Err(format!("{shown} is not a text file this imports")),
    };
    fields.push(FieldIn { name: CAPTURED_BY.into(), text: if unknown { "verbatim" } else { "prefab" }.into() });
    Ok(Converted { title: title_of(path), content, content_type: content_type.to_string(), tags, fields, unknown })
}

/// Whether the note `id` was made from the file of this checksum: it may hold the model's markup and not the file's
/// text, and is still that file.
fn made_from(conn: &Connection, id: &str, fields: &[FieldIn]) -> Result<bool, String> {
    let hash = fields.iter().find(|f| f.name == CAPTURED_SHA256).map(|f| f.text.as_str());
    Ok(load_note(conn, id)?.is_some_and(|n| n.fields.iter().any(|f| f.name == CAPTURED_SHA256 && Some(f.text.as_str()) == hash)))
}

/// The title of a note, other than `but`, made from the file of this checksum: the same file under another name.
pub(crate) fn held_as(conn: &Connection, hash: &str, but: Option<&str>) -> Result<Option<String>, String> {
    conn.query_row(
        "SELECT n.title FROM note_field f JOIN notes n ON n.id = f.note_id WHERE f.name = ?1 AND f.value_text = ?2 AND n.id <> ?3 ORDER BY n.created LIMIT 1",
        [CAPTURED_SHA256, hash, but.unwrap_or("")],
        |r| r.get(0),
    )
    .optional()
    .map_err(|e| e.to_string())
}

fn title_taken(conn: &Connection, title: &str) -> Result<bool, String> {
    conn.query_row("SELECT count(*) > 0 FROM notes WHERE title = ?1", [title], |r| r.get(0)).map_err(|e| e.to_string())
}

/// `base 1`, `base 2`, ...: the first that no note has, and that is not in `also`.
fn numbered_title(conn: &Connection, base: &str, also: &HashSet<String>) -> Result<String, String> {
    for n in 1.. {
        let t = format!("{base} {n}");
        if !also.contains(&t) && !title_taken(conn, &t)? {
            return Ok(t);
        }
    }
    unreachable!()
}

/// The note titled `title`: its id, text and type.
fn note_titled(conn: &Connection, title: &str) -> Result<Option<(String, String, String)>, String> {
    conn.query_row("SELECT id, content, content_type FROM notes WHERE title = ?1", [title], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()
        .map_err(|e| e.to_string())
}

/// Whether the note `id` may have its text replaced by a file's: not an image, a locked note or one of the app's own.
fn updatable(id: &str, content_type: &str) -> bool {
    !crate::note::is_builtin_id(id) && !content_type::is_media(content_type) && content_type != content_type::ENCRYPTED
}

/// Every file `paths` name: a file as it is, a folder as the files these imports take in it and its subfolders
/// (sorted, leaving out hidden ones, and not following links to folders).
fn files_of(paths: &[String]) -> Vec<(std::path::PathBuf, Option<String>)> {
    fn walk(dir: &Path, out: &mut Vec<(std::path::PathBuf, Option<String>)>) {
        let mut entries: Vec<_> = match std::fs::read_dir(dir) {
            Ok(rd) => rd.filter_map(Result::ok).collect(),
            Err(e) => return out.push((dir.to_path_buf(), Some(format!("can't read {}: {e}", dir.display())))),
        };
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            match entry.file_type() {
                Ok(t) if t.is_dir() => walk(&path, out),
                Ok(_) if is_text_import(&path) && path.is_file() => out.push((path, None)),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for p in paths {
        let path = Path::new(p);
        if path.is_dir() {
            walk(path, &mut out);
        } else if route_of(path).0 == "text" {
            out.push((path.to_path_buf(), None));
        } else {
            out.push((path.to_path_buf(), Some(format!("{p} is not a text file this imports"))));
        }
    }
    out
}

/// What importing a file would do.
#[derive(Debug, Serialize)]
pub struct Planned {
    pub path: String,
    /// The note's title: the file's name, or `Name 1`, `Name 2`, ... when another file of this import took it first.
    pub title: String,
    /// `new`, `same` (a note of this title holds exactly this: it is skipped), `changed` (one holds something else), or
    /// `error`.
    pub status: &'static str,
    /// For `changed`: whether that note can be updated with the file, and the title a copy would have.
    pub can_update: bool,
    pub copy_title: Option<String>,
    pub error: Option<String>,
}

pub fn scan_in(conn: &Connection, paths: &[String]) -> Result<Vec<Planned>, String> {
    let mut planned = Vec::new();
    // what this import makes, so two files of one name make `Name` and `Name 1`, and the same file twice is made once
    let mut made: Vec<(String, String, String)> = Vec::new(); // (title, content, type)
    let mut files: HashMap<String, String> = HashMap::new(); // checksum to title, of the files of this import
    for (path, problem) in files_of(paths) {
        let path_text = path.to_string_lossy().to_string();
        let err = |e: String| Planned { path: path_text.clone(), title: title_of(&path), status: "error", can_update: false, copy_title: None, error: Some(e) };
        if let Some(e) = problem {
            planned.push(err(e));
            continue;
        }
        let c = match convert(&path) {
            Ok(c) => c,
            Err(e) => {
                planned.push(err(e));
                continue;
            }
        };
        let same_as = |content: &str, ty: &str| content == c.content && ty == c.content_type;
        // every empty file has one checksum, so an empty file is told apart by its name alone
        let hash = c.fields.iter().find(|f| f.name == CAPTURED_SHA256).map(|f| f.text.clone()).filter(|_| !c.content.trim().is_empty());
        let titled = note_titled(conn, &c.title)?;
        let elsewhere = match &hash {
            Some(h) => match files.get(h) {
                Some(title) => Some(title.clone()),
                None => held_as(conn, h, titled.as_ref().map(|(id, ..)| id.as_str()))?,
            },
            None => None,
        };
        let holds_it = match &titled {
            Some((id, content, ty)) => same_as(content, ty) || (c.unknown && made_from(conn, id, &c.fields)?),
            None => false,
        };
        let plan = if let Some(title) = elsewhere.filter(|_| !holds_it) {
            Planned { path: path_text, title, status: "same", can_update: false, copy_title: None, error: None }
        } else if let Some((id, _, ty)) = titled {
            if holds_it {
                Planned { path: path_text, title: c.title, status: "same", can_update: false, copy_title: None, error: None }
            } else {
                let taken: HashSet<String> = made.iter().map(|(t, ..)| t.clone()).collect();
                let copy = numbered_title(conn, &c.title, &taken)?;
                Planned { path: path_text, title: c.title, status: "changed", can_update: updatable(&id, &ty), copy_title: Some(copy), error: None }
            }
        } else if made.iter().any(|(t, content, ty)| *t == c.title && same_as(content, ty)) {
            Planned { path: path_text, title: c.title, status: "same", can_update: false, copy_title: None, error: None }
        } else {
            let taken: HashSet<String> = made.iter().map(|(t, ..)| t.clone()).collect();
            let title = if taken.contains(&c.title) { numbered_title(conn, &c.title, &taken)? } else { c.title.clone() };
            made.push((title.clone(), c.content.clone(), c.content_type.clone()));
            Planned { path: path_text, title, status: "new", can_update: false, copy_title: None, error: None }
        };
        if let Some(h) = hash {
            let title = if plan.status == "changed" { plan.copy_title.clone().unwrap_or_default() } else { plan.title.clone() };
            files.entry(h).or_insert(title);
        }
        if plan.status == "changed" {
            made.push((plan.copy_title.clone().unwrap_or_default(), c.content, c.content_type));
        }
        planned.push(plan);
    }
    Ok(planned)
}

/// What to do with one file: `new` (with the title the scan gave), `update` the note of its name, or `copy`.
#[derive(Debug, Deserialize)]
pub struct Apply {
    pub path: String,
    pub action: String,
    pub title: String,
}

#[derive(Debug, Serialize)]
pub struct Applied {
    pub path: String,
    pub action: String,
    pub title: String,
    pub id: Option<String>,
    /// How the note's text was made, as `coqui:captured-by` says it; blank when it was not.
    pub by: String,
    pub error: Option<String>,
}

fn apply_one(conn: &Connection, item: &Apply, rana: Option<&String>) -> Result<(String, String, String), String> {
    let mut c = convert(Path::new(&item.path))?;
    if let Some(rana) = rana {
        c.content = rana.clone();
        c.content_type = content_type::NOTE.to_string();
        if let Some(f) = c.fields.iter_mut().find(|f| f.name == CAPTURED_BY) {
            f.text = "model".to_string();
        }
    }
    let by = c.fields.iter().find(|f| f.name == CAPTURED_BY).map(|f| f.text.clone()).unwrap_or_default();
    let fresh = |title: String, c: Converted| -> Result<(String, String, String), String> {
        let id = uuid::Uuid::new_v4().to_string();
        write_note_refreshing(conn, &NoteIn { id: id.clone(), title: title.clone(), content: c.content, content_type: c.content_type, tags: c.tags, fields: c.fields })?;
        Ok((id, title, by.clone()))
    };
    match item.action.as_str() {
        "new" => {
            // a note may have taken the title since the scan: then this is a copy
            let title = if title_taken(conn, &item.title)? { numbered_title(conn, &c.title, &HashSet::new())? } else { item.title.clone() };
            fresh(title, c)
        }
        "copy" => {
            let title = numbered_title(conn, &c.title, &HashSet::new())?;
            fresh(title, c)
        }
        "update" => {
            let Some((id, _, ty)) = note_titled(conn, &c.title)? else {
                return fresh(c.title.clone(), c); // gone since the scan: made again
            };
            if !updatable(&id, &ty) {
                return Err(format!("\"{}\" can't be updated from a file", c.title));
            }
            let old = load_note(conn, &id)?.ok_or_else(|| "that note is gone".to_string())?;
            let mut tags = old.tags;
            for t in c.tags {
                if !tags.contains(&t) {
                    tags.push(t);
                }
            }
            // the note keeps its own fields; where it came from, and the file's checksum, are the file's now
            let mut fields: Vec<FieldIn> = old.fields.into_iter().map(|f| FieldIn { name: f.name, text: f.text }).collect();
            for f in c.fields {
                match fields.iter_mut().find(|o| o.name == f.name) {
                    Some(o) => o.text = f.text,
                    None => fields.push(f),
                }
            }
            write_note_refreshing(conn, &NoteIn { id: id.clone(), title: old.title.clone(), content: c.content, content_type: c.content_type, tags, fields })?;
            Ok((id, old.title, by.clone()))
        }
        other => Err(format!("`{other}` is not something an import does")),
    }
}

/// Do what `items` say. `marked` holds the model's markup, by path, for the files it could mark up.
pub fn apply_in(conn: &Connection, items: &[Apply], marked: &HashMap<String, String>) -> Vec<Applied> {
    items
        .iter()
        .map(|item| {
            let rana = marked.get(&item.path);
            let (path, action) = (item.path.clone(), item.action.clone());
            match apply_one(conn, item, rana) {
                Ok((id, title, by)) => Applied { path, action, title, id: Some(id), by, error: None },
                Err(e) => Applied { path, action, title: item.title.clone(), id: None, by: String::new(), error: Some(e) },
            }
        })
        .collect()
}

/// The model's markup of those of `items` that have no routine, where it can give one. Slow: nothing is locked.
fn mark_up(choice: &crate::model_note::Choice, items: &[Apply]) -> HashMap<String, String> {
    items
        .iter()
        .filter_map(|item| {
            let path = Path::new(&item.path);
            let c = convert(path).ok().filter(|c| c.unknown && crate::refine::offered(path, &c.content))?;
            let rana = crate::refine::to_rana(&c.content, |system, piece| {
                crate::llm::complete_once(choice, system, piece, 4096, Some(false))
            })?;
            Some((item.path.clone(), rana))
        })
        .collect()
}

/// Dropped or chosen text files and folders: what importing these files and folders would do.
#[tauri::command(async)]
pub fn import_text_scan(state: crate::session::VaultState, paths: Vec<String>) -> Result<Vec<Planned>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    scan_in(&session.conn, &paths)
}

/// ...and doing it, once the page has asked about the files that differ from their notes. The model, if it is wanted,
/// runs first with no lock held, so the notes are written once, finished.
#[tauri::command]
pub async fn import_text_apply(state: crate::session::VaultState, items: Vec<Apply>) -> Result<Vec<Applied>, String> {
    let (vault, choice) = {
        let guard = crate::vault::hold(&state.session);
        let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
        (session.path.clone(), crate::model_note::of_new_chats(&session.conn))
    };
    let (items, marked) = tauri::async_runtime::spawn_blocking(move || {
        let marked = choice.map(|c| mark_up(&c, &items)).unwrap_or_default();
        (items, marked)
    })
    .await
    .map_err(|e| format!("import failed: {e}"))?;
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().filter(|s| s.path == vault).ok_or_else(|| "the vault was closed during the import".to_string())?;
    Ok(apply_in(&session.conn, &items, &marked))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("coqui-import-text-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn conn() -> Connection {
        crate::db::open_scratch().unwrap()
    }

    fn content_of(conn: &Connection, title: &str) -> Option<(String, String)> {
        note_titled(conn, title).unwrap().map(|(_, c, t)| (c, t))
    }

    fn apply_all(conn: &Connection, plan: &[Planned], action_for_changed: &str) -> Vec<Applied> {
        let items: Vec<Apply> = plan
            .iter()
            .filter_map(|p| match p.status {
                "new" => Some(Apply { path: p.path.clone(), action: "new".into(), title: p.title.clone() }),
                "changed" => Some(Apply { path: p.path.clone(), action: action_for_changed.into(), title: p.title.clone() }),
                _ => None,
            })
            .collect();
        apply_in(conn, &items, &HashMap::new())
    }

    #[test]
    fn a_folder_imports_its_text_files_and_those_of_its_subfolders_titled_by_file_name() {
        let dir = folder("walk");
        std::fs::write(dir.join("Soup.rana"), "Serves **2**.\n").unwrap();
        std::fs::write(dir.join("plain.txt"), "just text").unwrap();
        std::fs::create_dir(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/Read me.md"), "# Hi\n").unwrap();
        std::fs::write(dir.join("sub/page.html"), "<p>no</p>").unwrap();
        std::fs::write(dir.join("sub/book.pdf"), "%PDF").unwrap();
        std::fs::write(dir.join(".hidden.rana"), "no").unwrap();
        let conn = conn();
        let plan = scan_in(&conn, &[dir.to_string_lossy().to_string()]).unwrap();
        let titles: Vec<_> = plan.iter().map(|p| (p.title.as_str(), p.status)).collect();
        assert_eq!(titles, [("Soup", "new"), ("plain", "new"), ("Read me", "new")]);
        let done = apply_all(&conn, &plan, "update");
        assert!(done.iter().all(|d| d.error.is_none()), "{done:?}");
        assert_eq!(content_of(&conn, "Soup").unwrap(), ("Serves **2**.\n".into(), content_type::NOTE.into()));
        assert_eq!(content_of(&conn, "plain").unwrap().1, content_type::PLAIN);
        assert_eq!(content_of(&conn, "Read me").unwrap().1, content_type::MARKDOWN);
    }

    #[test]
    fn the_same_file_again_is_skipped_and_a_changed_one_updates_or_is_kept_as_a_numbered_copy() {
        let dir = folder("again");
        let file = dir.join("Soup.rana");
        std::fs::write(&file, "one").unwrap();
        let paths = [file.to_string_lossy().to_string()];
        let conn = conn();
        apply_all(&conn, &scan_in(&conn, &paths).unwrap(), "update");
        assert_eq!(scan_in(&conn, &paths).unwrap()[0].status, "same");

        std::fs::write(&file, "two").unwrap();
        let plan = scan_in(&conn, &paths).unwrap();
        assert_eq!((plan[0].status, plan[0].can_update, plan[0].copy_title.as_deref()), ("changed", true, Some("Soup 1")));
        apply_all(&conn, &plan, "copy");
        assert_eq!(content_of(&conn, "Soup").unwrap().0, "one");
        assert_eq!(content_of(&conn, "Soup 1").unwrap().0, "two");

        std::fs::write(&file, "three").unwrap();
        let plan = scan_in(&conn, &paths).unwrap();
        assert_eq!(plan[0].copy_title.as_deref(), Some("Soup 2"));
        apply_all(&conn, &plan, "update");
        assert_eq!(content_of(&conn, "Soup").unwrap().0, "three");
        assert!(content_of(&conn, "Soup 2").is_none());
    }

    #[test]
    fn two_files_of_one_name_in_a_folder_are_name_and_name_1() {
        let dir = folder("twins");
        std::fs::create_dir(dir.join("a")).unwrap();
        std::fs::create_dir(dir.join("b")).unwrap();
        std::fs::write(dir.join("a/Soup.rana"), "a").unwrap();
        std::fs::write(dir.join("b/Soup.rana"), "b").unwrap();
        let conn = conn();
        let plan = scan_in(&conn, &[dir.to_string_lossy().to_string()]).unwrap();
        assert_eq!(plan.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["Soup", "Soup 1"]);
        apply_all(&conn, &plan, "update");
        assert_eq!(content_of(&conn, "Soup").unwrap().0, "a");
        assert_eq!(content_of(&conn, "Soup 1").unwrap().0, "b");
    }

    #[test]
    fn a_file_of_another_kind_or_not_utf8_is_an_error_and_nothing_is_made() {
        let dir = folder("bad");
        std::fs::write(dir.join("x.pdf"), "%PDF").unwrap();
        std::fs::write(dir.join("y.txt"), [0xff, 0xfe, 0x00]).unwrap();
        let conn = conn();
        let plan = scan_in(&conn, &[dir.join("x.pdf").to_string_lossy().to_string(), dir.join("y.txt").to_string_lossy().to_string()]).unwrap();
        assert!(plan.iter().all(|p| p.status == "error"), "{plan:?}");
    }

    #[test]
    fn a_file_the_vault_holds_under_another_name_is_not_made_again() {
        let dir = folder("renamed");
        std::fs::write(dir.join("Soup.md"), "# Soup").unwrap();
        let conn = conn();
        apply_all(&conn, &scan_in(&conn, &[dir.join("Soup.md").to_string_lossy().to_string()]).unwrap(), "update");
        std::fs::rename(dir.join("Soup.md"), dir.join("Broth.md")).unwrap();
        std::fs::write(dir.join("Stock.md"), "# Soup").unwrap();
        std::fs::write(dir.join("a.txt"), "").unwrap();
        std::fs::write(dir.join("b.txt"), "").unwrap();
        let plan = scan_in(&conn, &[dir.to_string_lossy().to_string()]).unwrap();
        let got: Vec<_> = plan.iter().map(|p| (p.title.as_str(), p.status)).collect();
        assert_eq!(got, [("Soup", "same"), ("Soup", "same"), ("a", "new"), ("b", "new")]);
    }

    #[test]
    fn each_dropped_path_goes_to_its_routine_and_only_an_unknown_binary_is_refused() {
        let dir = folder("route");
        let files: [(&str, &[u8], &str); 10] = [
            ("a.md", b"# a", "text"),
            ("a.rst", b"a\n=\n", "text"),
            ("README", b"hello", "text"),
            ("a.pdf", b"%PDF", "source"),
            ("a.bib", b"@book{a}", "entries"),
            ("a.nbib", b"PMID- 1", "entries"),
            ("a.html", b"<p>a</p>", "file"),
            ("a.png", b"\x89PNG\0", "file"),
            ("a.docx", b"PK\x03\x04\0", "file"),
            ("a.zip", b"PK\x03\x04\0", "refused"),
        ];
        for (name, bytes, route) in files {
            std::fs::write(dir.join(name), bytes).unwrap();
            assert_eq!(route_of(&dir.join(name)).0, route, "{name}");
        }
        assert_eq!(route_of(&dir).0, "folder");
    }

    #[test]
    fn unknown_text_is_kept_verbatim_or_as_the_models_markup_and_is_the_same_file_again() {
        let dir = folder("unknown");
        let file = dir.join("Soup.rst");
        std::fs::write(&file, "Soup\n====\n").unwrap();
        let paths = [file.to_string_lossy().to_string()];
        let (plain, marked) = (conn(), conn());

        apply_all(&plain, &scan_in(&plain, &paths).unwrap(), "update");
        assert_eq!(content_of(&plain, "Soup").unwrap(), ("Soup\n====\n".into(), content_type::PLAIN.into()));

        let items = [Apply { path: paths[0].clone(), action: "new".into(), title: "Soup".into() }];
        let done = apply_in(&marked, &items, &HashMap::from([(paths[0].clone(), "# Soup\n".to_string())]));
        assert!(done[0].by == "model" && done[0].error.is_none(), "{done:?}");
        assert_eq!(content_of(&marked, "Soup").unwrap(), ("# Soup\n".into(), content_type::NOTE.into()));
        let note = load_note(&marked, done[0].id.as_deref().unwrap()).unwrap().unwrap();
        let field = |name: &str| note.fields.iter().find(|f| f.name == name).map(|f| f.text.clone());
        assert_eq!(field(CAPTURED_BY).as_deref(), Some("model"));
        assert!(field(CAPTURED_AT).is_some() && field(CAPTURED_PATH).is_some());
        assert_eq!(scan_in(&marked, &paths).unwrap()[0].status, "same");
    }
}

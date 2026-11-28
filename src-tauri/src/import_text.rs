//! File ▸ Import File and File ▸ Import Folder: text files become notes, each titled by its file name. A Rana file
//! (`.rana`, what the exporter writes) is a Rana note as it is; plain text, Markdown and Org files are what the Files tab
//! makes of them. PDF, EPUB and HTML are left to the Files tab viewer.
//!
//! An import is two calls. `import_text_scan` says, for each file, whether it is new, the same as the note of its title
//! (skipped), or different from it; the page asks what to do about each different one, and `import_text_apply` does it:
//! update the note with the file, or keep both as a copy, `Title 1`, `Title 2`, ...

use std::collections::HashSet;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::content_type;
use crate::import::{sha256_hex, CAPTURED_PATH, CAPTURED_SHA256, MAX_TEXT_BYTES};
use crate::note::{load_note, write_note_refreshing, FieldIn, NoteIn};
use crate::vault::AppState;

/// The kinds of file these imports take, by extension.
pub const EXTENSIONS: &[&str] = &["rana", "txt", "text", "md", "markdown", "org"];

/// Whether `path` names a file these imports take.
pub fn is_text_import(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// A file as the note it would be.
struct Converted {
    title: String,
    content: String,
    content_type: String,
    tags: Vec<String>,
    fields: Vec<FieldIn>,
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
    ];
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
        _ => return Err(format!("{shown} is not a kind of file this imports ({})", EXTENSIONS.join(", "))),
    };
    Ok(Converted { title: title_of(path), content, content_type: content_type.to_string(), tags, fields })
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
        } else if is_text_import(path) {
            out.push((path.to_path_buf(), None));
        } else {
            out.push((path.to_path_buf(), Some(format!("{p} is not a kind of file this imports ({})", EXTENSIONS.join(", ")))));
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
        let plan = if let Some((id, content, ty)) = note_titled(conn, &c.title)? {
            if same_as(&content, &ty) {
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
    pub error: Option<String>,
}

fn apply_one(conn: &Connection, item: &Apply) -> Result<(String, String), String> {
    let c = convert(Path::new(&item.path))?;
    let fresh = |title: String, c: Converted| -> Result<(String, String), String> {
        let id = uuid::Uuid::new_v4().to_string();
        write_note_refreshing(conn, &NoteIn { id: id.clone(), title: title.clone(), content: c.content, content_type: c.content_type, tags: c.tags, fields: c.fields })?;
        Ok((id, title))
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
            Ok((id, old.title))
        }
        other => Err(format!("`{other}` is not something an import does")),
    }
}

pub fn apply_in(conn: &Connection, items: &[Apply]) -> Vec<Applied> {
    items
        .iter()
        .map(|item| match apply_one(conn, item) {
            Ok((id, title)) => Applied { path: item.path.clone(), action: item.action.clone(), title, id: Some(id), error: None },
            Err(e) => Applied { path: item.path.clone(), action: item.action.clone(), title: item.title.clone(), id: None, error: Some(e) },
        })
        .collect()
}

/// File ▸ Import File / Import Folder: what importing these files and folders would do.
#[tauri::command(async)]
pub fn import_text_scan(state: State<AppState>, paths: Vec<String>) -> Result<Vec<Planned>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    scan_in(&session.conn, &paths)
}

/// ...and doing it, once the page has asked about the files that differ from their notes.
#[tauri::command(async)]
pub fn import_text_apply(state: State<AppState>, items: Vec<Apply>) -> Result<Vec<Applied>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    Ok(apply_in(&session.conn, &items))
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
        apply_in(conn, &items)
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
}

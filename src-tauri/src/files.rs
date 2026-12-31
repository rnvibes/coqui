//! A bare directory listing for the file explorer in the aside.

use serde::Serialize;

#[derive(Serialize)]
pub struct DirEntry {
    name: String,
    path: String,
    is_dir: bool,
}

/// A folder: where it is, the folder above it (none at the top), and what is in it.
#[derive(Serialize)]
pub struct Listing {
    path: String,
    parent: Option<String>,
    entries: Vec<DirEntry>,
}

/// The entries of `path` (the current working directory when none), folders first, then by name.
#[tauri::command]
pub fn list_dir(path: Option<String>) -> Result<Listing, String> {
    let dir = match path {
        Some(p) => std::path::PathBuf::from(p),
        None => std::env::current_dir().map_err(|e| e.to_string())?,
    };
    let mut entries: Vec<DirEntry> = std::fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok())
        .map(|e| DirEntry {
            name: e.file_name().to_string_lossy().to_string(),
            path: e.path().to_string_lossy().to_string(),
            is_dir: e.path().is_dir(),
        })
        .collect();
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(Listing { path: dir.to_string_lossy().to_string(), parent: dir.parent().map(|p| p.to_string_lossy().to_string()), entries })
}

/// One way to finish a path being typed: the name to put after what is typed, and whether it is a folder.
#[derive(Serialize, Debug, PartialEq)]
pub struct PathChoice {
    name: String,
    is_dir: bool,
}

/// The names that could finish `typed`, an absolute path or one under `~/`: everything in its folder that
/// starts with what follows the last `/`, folders first. Hidden names only when a dot was typed. Nothing for
/// a path that is neither absolute nor under `~/`, or a folder that cannot be read.
fn path_choices(typed: &str) -> Vec<PathChoice> {
    let expanded = crate::markup::expand_path(typed);
    if !expanded.starts_with('/') {
        return vec![];
    }
    let cut = expanded.rfind('/').map_or(0, |i| i + 1);
    let (dir, partial) = expanded.split_at(cut);
    let Ok(read) = std::fs::read_dir(dir) else { return vec![] };
    let mut found: Vec<PathChoice> = read
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let wanted = name.starts_with(partial) && (partial.starts_with('.') || !name.starts_with('.'));
            wanted.then(|| PathChoice { is_dir: e.path().is_dir(), name })
        })
        .collect();
    found.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    found.truncate(200);
    found
}

/// Completions for a `path="..."` being typed in the editor.
#[tauri::command]
pub fn complete_path(typed: String) -> Vec<PathChoice> {
    path_choices(&typed)
}

/// The note that is only the file `path`, as an `<image>`, `<audio>`, or `<video>` tag. None when the viewer has no tag for it.
pub(crate) fn viewer_note(path: &str) -> Result<Option<String>, String> {
    let mime = crate::media::mime_of(path);
    let (tag, label_attr) = if mime.starts_with("image/") {
        ("image", "alt")
    } else if mime.starts_with("audio/") {
        ("audio", "title")
    } else if mime.starts_with("video/") {
        ("video", "title")
    } else {
        return Ok(None);
    };
    let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    // the tag has no way to escape a quote, so use the one the path does not hold
    let quote = if !path.contains('"') && !name.contains('"') {
        '"'
    } else if !path.contains('\'') && !name.contains('\'') {
        '\''
    } else {
        return Err("this file's name holds both kinds of quote, which a tag cannot say".into());
    };
    Ok(Some(format!("<{tag} path={quote}{path}{quote} {label_attr}={quote}{name}{quote}/>")))
}

/// A file in the viewer: the page for it, and for a long one the number to ask for the rest by.
#[derive(serde::Serialize)]
pub struct Viewed {
    pub html: String,
    /// Set while more of the file follows: `view_more` gives the next piece, `view_close` lets it go.
    pub session: Option<u64>,
    /// Whether a selection in it can be kept as a quote in a note of its own: the text files, not the pictures.
    pub quotable: bool,
    /// Whether the file can be brought into the vault from the viewer: `import_file` takes it.
    pub importable: bool,
    /// The note this file was already kept as, if it was: the button then opens that note instead of making another.
    pub kept: Option<crate::import::KeptNote>,
}

/// A file as a temporary page: an image as a note, drawn like any note, a Markdown file as Markdown, a piece at a
/// time. None when it is not a kind of file the viewer opens. Nothing is saved.
#[tauri::command(async)]
pub fn view_file(state: crate::session::VaultState, path: String) -> Result<Option<Viewed>, String> {
    // one check for both kinds of file: is it in the vault already (None with no vault open, or a file that cannot be kept)
    let kept = || {
        let guard = crate::vault::hold(&state.session);
        guard.as_ref().and_then(|s| crate::import::kept_of(&s.conn, &path, crate::import::MAX_IMAGE_BYTES, crate::import::MAX_TEXT_BYTES).ok().flatten())
    };
    if crate::mdview::is_viewed_text(&path) {
        let piece = crate::mdview::open(&path)?;
        return Ok(Some(Viewed { html: piece.html, session: piece.more.then_some(piece.id), quotable: true, importable: true, kept: kept() }));
    }
    if crate::gguf::is_gguf(&path) {
        return Ok(Some(Viewed { html: crate::model_note::view(&path)?, session: None, quotable: false, importable: true, kept: kept() }));
    }
    let Some(content) = viewer_note(&path)? else { return Ok(None) };
    Ok(Some(Viewed { html: crate::note::render_sync(&state, &content, None, None), session: None, quotable: false, importable: crate::import::importable(&path), kept: kept() }))
}

/// Try a password on a locked PDF; when it opens, the viewer can be asked for the file again.
#[tauri::command]
pub fn pdf_unlock(path: String, password: String) -> Result<(), String> {
    crate::pdf::unlock(&path, &password)
}

/// The next piece of a long file being viewed, and whether another follows after it.
#[tauri::command]
pub fn view_more(session: u64) -> (String, bool) {
    crate::mdview::more(session)
}

/// The viewer is done with a long file.
#[tauri::command]
pub fn view_close(session: u64) {
    crate::mdview::close(session)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_knows_the_one_above_it_until_the_top() {
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(list_dir(Some(here.to_string_lossy().to_string())).unwrap().parent, Some(here.parent().unwrap().to_string_lossy().to_string()));
        assert_eq!(list_dir(Some("/".into())).unwrap().parent, None);
        assert!(list_dir(Some("/no/such/folder".into())).is_err());
    }

    #[test]
    fn a_path_being_typed_is_finished_from_its_folder() {
        let dir = std::env::temp_dir().join(format!("coqui-complete-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Pics")).unwrap();
        std::fs::write(dir.join("pic1.png"), b"").unwrap();
        std::fs::write(dir.join("pic2.png"), b"").unwrap();
        std::fs::write(dir.join("other.txt"), b"").unwrap();
        std::fs::write(dir.join(".hidden"), b"").unwrap();
        let at = |t: &str| path_choices(&format!("{}/{t}", dir.display())).into_iter().map(|c| format!("{}{}", c.name, if c.is_dir { "/" } else { "" })).collect::<Vec<_>>();
        assert_eq!(at("pi"), ["pic1.png", "pic2.png"]);
        assert_eq!(at("P"), ["Pics/"]);
        assert_eq!(at(""), ["Pics/", "other.txt", "pic1.png", "pic2.png"], "folders first, nothing hidden");
        assert_eq!(at("."), [".hidden"]);
        assert!(at("zzz").is_empty());
        assert!(path_choices("relative/pi").is_empty() && path_choices("").is_empty());
        assert!(path_choices("/no/such/folder/x").is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn media_files_become_their_xml_tag_note() {
        assert_eq!(viewer_note("/a/b.txt"), Ok(None));
        assert_eq!(viewer_note("/a/B.PNG"), Ok(Some("<image path=\"/a/B.PNG\" alt=\"B.PNG\"/>".into())));
        assert_eq!(viewer_note("/a/it's.png"), Ok(Some("<image path=\"/a/it's.png\" alt=\"it's.png\"/>".into())));
        assert_eq!(viewer_note("/a/q\".png"), Ok(Some("<image path='/a/q\".png' alt='q\".png'/>".into())));
        assert!(viewer_note("/a/q\"'.png").is_err());
        assert_eq!(viewer_note("/a/song.mp3"), Ok(Some("<audio path=\"/a/song.mp3\" title=\"song.mp3\"/>".into())));
        assert_eq!(viewer_note("/a/clip.mp4"), Ok(Some("<video path=\"/a/clip.mp4\" title=\"clip.mp4\"/>".into())));
    }

    #[test]
    fn directory_listing_puts_folders_first() {
        let listing = list_dir(Some(env!("CARGO_MANIFEST_DIR").to_string())).unwrap();
        let entries = listing.entries;
        assert_eq!(listing.path, env!("CARGO_MANIFEST_DIR"));
        let first_file = entries.iter().position(|e| !e.is_dir).unwrap();
        assert!(entries[..first_file].iter().all(|e| e.is_dir) && entries[first_file..].iter().all(|e| !e.is_dir));
    }
}

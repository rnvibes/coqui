//! A bare directory listing for the file explorer in the aside.

use serde::Serialize;

#[derive(Serialize)]
pub struct DirEntry {
    name: String,
    path: String,
    is_dir: bool,
}

/// The entries of `path` (the current working directory when none), folders first, then by name.
#[tauri::command]
pub fn list_dir(path: Option<String>) -> Result<Vec<DirEntry>, String> {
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
    Ok(entries)
}

/// The image types the viewer opens, by file extension.
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "svg"];

fn is_image(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// The note that is only the file `path`, as an `<image>` tag. None when the viewer has no tag for it.
fn viewer_note(path: &str) -> Result<Option<String>, String> {
    if !is_image(path) {
        return Ok(None);
    }
    let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    // the tag has no way to escape a quote, so use the one the path does not hold
    let quote = if !path.contains('"') && !name.contains('"') {
        '"'
    } else if !path.contains('\'') && !name.contains('\'') {
        '\''
    } else {
        return Err("this file's name holds both kinds of quote, which a tag cannot say".into());
    };
    Ok(Some(format!("<image path={quote}{path}{quote} alt={quote}{name}{quote}/>")))
}

/// A file as a temporary note, drawn like any note: the page for it, or None when it is not a
/// kind of file the viewer opens. Nothing is saved.
#[tauri::command]
pub fn view_file(state: tauri::State<crate::vault::AppState>, path: String) -> Result<Option<String>, String> {
    Ok(viewer_note(&path)?.map(|content| crate::note::render(state, content, None, None)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_images_become_a_note() {
        assert_eq!(viewer_note("/a/b.txt"), Ok(None));
        assert_eq!(viewer_note("/a/B.PNG"), Ok(Some("<image path=\"/a/B.PNG\" alt=\"B.PNG\"/>".into())));
        assert_eq!(viewer_note("/a/it's.png"), Ok(Some("<image path=\"/a/it's.png\" alt=\"it's.png\"/>".into())));
        assert_eq!(viewer_note("/a/q\".png"), Ok(Some("<image path='/a/q\".png' alt='q\".png'/>".into())));
        assert!(viewer_note("/a/q\"'.png").is_err());
    }

    #[test]
    fn directory_listing_puts_folders_first() {
        let entries = list_dir(Some(env!("CARGO_MANIFEST_DIR").to_string())).unwrap();
        let first_file = entries.iter().position(|e| !e.is_dir).unwrap();
        assert!(entries[..first_file].iter().all(|e| e.is_dir) && entries[first_file..].iter().all(|e| !e.is_dir));
    }
}

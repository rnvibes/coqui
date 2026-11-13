//! Bringing an image into the vault. An `<image path="...">` shows a file on disk, which can change or go away.
//! Importing it makes the picture a note of its own (its type is the image's, its bytes are kept in the note's
//! `data`, and the note records where it came from), and the tag in the note it was written in becomes
//! `<image note="Title">`, which shows the vault's copy. The file on disk is not touched. A file shown in the Files tab
//! viewer can be brought in too (an image, or a Markdown file, which becomes a text note).

use rusqlite::{Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use tauri::State;

use crate::note::{load_note, write_note, write_note_refreshing, FieldIn, NoteIn, NoteOut};
use crate::vault::AppState;

/// The largest image kept in a vault. Bigger ones are refused, with their size.
pub const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;

/// The largest Markdown file made into a note. A bigger one can be read in the viewer, but is not a sensible note.
pub const MAX_TEXT_BYTES: u64 = 2 * 1024 * 1024;

/// Where the content was captured from (a file on disk), on the note made for it. With the note's `created`, it says what
/// was captured and when. An image brought into the vault and a quote taken from a viewed file both carry it.
pub const CAPTURED_PATH: &str = "coqui:captured-path";

/// The SHA-256 of the file a Markdown note was made from, as it was then: the note may be edited, the file's checksum
/// says whether the file is the one already kept. (An image note's bytes are kept, and hashed, in the row itself.)
pub const CAPTURED_SHA256: &str = "coqui:captured-sha256";

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

/// A title for a file name: the name, with what a title cannot hold made into `_`, and ` (2)`, ` (3)` ... until no note has it.
fn free_title(conn: &Connection, file_name: &str) -> Result<String, String> {
    let clean: String = file_name.chars().map(|c| if matches!(c, '|' | '[' | ']' | '"' | '\n' | '\r') { '_' } else { c }).collect();
    let base = if clean.trim().is_empty() { "image".to_string() } else { clean.trim().to_string() };
    let taken = |t: &str| -> Result<bool, String> {
        conn.query_row("SELECT count(*) > 0 FROM notes WHERE title = ?1", [t], |r| r.get(0)).map_err(|e| e.to_string())
    };
    if !taken(&base)? {
        return Ok(base);
    }
    (2..).map(|n| format!("{base} ({n})")).find_map(|t| match taken(&t) {
        Ok(false) => Some(Ok(t)),
        Ok(true) => None,
        Err(e) => Some(Err(e)),
    }).unwrap()
}

/// The title of the note that already keeps exactly these bytes, if there is one with a title to name it by.
fn existing(conn: &Connection, hash: &str, bytes: &[u8]) -> Result<Option<String>, String> {
    let mut stmt = conn
        .prepare("SELECT title, data FROM notes WHERE data_hash = ?1 AND title <> '' AND length(data) = ?2")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![hash, bytes.len() as i64], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)))
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(rows.into_iter().find(|(_, data)| data == bytes).map(|(title, _)| title))
}

/// Make the note for an image, returning its title. The row is made first, with its bytes, so the note can be
/// saved as an image; if saving it fails the row is taken away again.
fn make_note(conn: &Connection, file: &str, mime: &str, bytes: &[u8], hash: &str) -> Result<String, String> {
    let name = std::path::Path::new(file).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let title = free_title(conn, &name)?;
    let id = uuid::Uuid::new_v4().to_string();
    let now = jiff::Timestamp::now().to_string();
    conn.execute(
        "INSERT INTO notes (id, revision, title, content, content_type, created, modified, data, data_hash) VALUES (?1, 0, '', '', ?2, ?3, ?3, ?4, ?5)",
        rusqlite::params![id, mime, now, bytes, hash],
    )
    .map_err(|e| e.to_string())?;
    // tagged with its kind of file (png, gif, bmp...), and saying what it is: the size, the colour, and what a camera wrote
    let extension = std::path::Path::new(file).extension().map(|e| e.to_string_lossy().to_lowercase()).filter(|e| !e.is_empty());
    let mut fields = vec![FieldIn { name: CAPTURED_PATH.into(), text: file.to_string() }];
    fields.extend(crate::image_meta::fields(bytes).into_iter().map(|(name, text)| FieldIn { name, text }));
    let note = NoteIn { id: id.clone(), title: title.clone(), content: String::new(), content_type: mime.to_string(), tags: extension.into_iter().collect(), fields };
    if let Err(e) = write_note(conn, &note) {
        let _ = conn.execute("DELETE FROM notes WHERE id = ?1", [&id]);
        return Err(e);
    }
    Ok(title)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// What kind of note a file becomes: the kind decides which of the notes that name a path or a checksum count as a copy
/// of it (an annotation of a file also names its path, and is not a copy).
#[derive(Clone, Copy)]
enum Kept {
    Image,
    Text,
}

/// The id and title of the oldest copy whose field `name` is `text`.
fn note_with_field(conn: &Connection, name: &str, text: &str, kind: Kept) -> Result<Option<(String, String)>, String> {
    let copy = match kind {
        Kept::Image => "n.data IS NOT NULL".to_string(),
        Kept::Text => format!("EXISTS (SELECT 1 FROM note_field s WHERE s.note_id = n.id AND s.name = '{CAPTURED_SHA256}')"),
    };
    conn.query_row(
        &format!("SELECT n.id, n.title FROM note_field f JOIN notes n ON n.id = f.note_id WHERE f.name = ?1 AND f.value_text = ?2 AND {copy} ORDER BY n.created LIMIT 1"),
        [name, text],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .map_err(|e| e.to_string())
}

/// Whether a file is in the vault already, for the viewer to say so before anything is pressed.
#[derive(serde::Serialize, PartialEq, Debug)]
pub struct KeptNote {
    pub id: String,
    pub title: String,
    /// True when this very file (the same bytes) is what the note was made from; false when only its path is, so the
    /// file has changed since.
    pub same: bool,
}

/// The note this file was kept as, if any. The path is the quick answer (it says which note to name when the file has
/// changed); the checksum is the answer that decides, and also finds a copy kept from another path. A file over the
/// limit is not hashed: it could not have been kept.
pub fn kept_of(conn: &Connection, path: &str, max_image: u64, max_text: u64) -> Result<Option<KeptNote>, String> {
    if !importable(path) {
        return Ok(None);
    }
    let (kind, max) = if crate::mdview::is_viewed_text(path) { (Kept::Text, max_text) } else { (Kept::Image, max_image) };
    let small = std::fs::metadata(path).map(|m| m.is_file() && m.len() <= max).unwrap_or(false);
    if small {
        if let Ok(bytes) = std::fs::read(path) {
            let hash = sha256_hex(&bytes);
            let found = match kind {
                Kept::Text => note_with_field(conn, CAPTURED_SHA256, &hash, kind)?,
                Kept::Image => match existing(conn, &hash, &bytes)? {
                    Some(title) => Some((crate::note::find_note_id(conn, &title)?, title)),
                    None => None,
                },
            };
            if let Some((id, title)) = found {
                return Ok(Some(KeptNote { id, title, same: true }));
            }
        }
    }
    Ok(note_with_field(conn, CAPTURED_PATH, path, kind)?.map(|(id, title)| KeptNote { id, title, same: false }))
}

fn file_name(file: &str) -> String {
    std::path::Path::new(file).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| file.to_string())
}

/// The title of the note that keeps the image `file`: the one that already has these bytes, or a new one.
fn keep_image(conn: &Connection, file: &str, max: u64) -> Result<String, String> {
    let name = file_name(file);
    let mime = crate::media::mime_of(file);
    if !crate::content_type::is_media(mime) {
        return Err(format!("{name} is not an image this app keeps"));
    }
    let meta = std::fs::metadata(file).map_err(|e| format!("can't read {file}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{file} is not a file"));
    }
    if meta.len() > max {
        return Err(format!("{name} is {}, over the {} an image kept in the vault may be", megabytes(meta.len()), megabytes(max)));
    }
    let bytes = std::fs::read(file).map_err(|e| format!("can't read {file}: {e}"))?;
    let hash = sha256_hex(&bytes);
    match existing(conn, &hash, &bytes)? {
        Some(title) => Ok(title),
        None => make_note(conn, file, mime, &bytes, &hash),
    }
}

/// The kinds of file the Files tab viewer can bring into the vault: the images, and viewed text formats (Markdown, Org, Tid, HTML).
pub fn importable(path: &str) -> bool {
    crate::content_type::is_media(crate::media::mime_of(path)) || crate::mdview::is_viewed_text(path)
}

/// Bring the file `path` into the vault as a note and return it. An image is the same note as it would be from a tag
/// (the same bytes are one note); a Markdown file is a new `text/markdown` note holding its text, and `.org`, `.tid`,
/// and `.html` files are converted to Rana (`text/vnd.coqui`, or native type for `.tid`) with extracted metadata.
/// The file on disk is not touched.
pub fn import_file_in(conn: &Connection, path: &str, max_image: u64, max_text: u64) -> Result<NoteOut, String> {
    let name = file_name(path);
    let id = if crate::mdview::is_viewed_text(path) {
        let meta = std::fs::metadata(path).map_err(|e| format!("can't read {path}: {e}"))?;
        if !meta.is_file() {
            return Err(format!("{path} is not a file"));
        }
        if meta.len() > max_text {
            return Err(format!("{name} is {}, over the {} a note may be", megabytes(meta.len()), megabytes(max_text)));
        }
        let bytes = std::fs::read(path).map_err(|e| format!("can't read {path}: {e}"))?;
        let hash = sha256_hex(&bytes);
        // the same file again is the note already made from it, however it was found
        if let Some((id, _)) = note_with_field(conn, CAPTURED_SHA256, &hash, Kept::Text)? {
            return load_note(conn, &id)?.ok_or_else(|| "that note is gone".to_string());
        }
        let raw_text = String::from_utf8(bytes).map_err(|e| format!("can't read {path} as text: {e}"))?;
        let id = uuid::Uuid::new_v4().to_string();
        let base = std::path::Path::new(path).parent();
        let mut tags: Vec<String> = std::path::Path::new(path)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .into_iter()
            .collect();
        let mut fields = vec![
            FieldIn { name: CAPTURED_PATH.into(), text: path.to_string() },
            FieldIn { name: CAPTURED_SHA256.into(), text: hash },
        ];

        let (title_hint, content, content_type) = if crate::org::is_org(path) {
            let imp = crate::org::to_rana(&raw_text, base);
            for t in imp.tags {
                if !tags.contains(&t) {
                    tags.push(t);
                }
            }
            for (k, v) in imp.fields {
                if k != CAPTURED_PATH && k != CAPTURED_SHA256 && !fields.iter().any(|f| f.name == k) {
                    fields.push(FieldIn { name: k, text: v });
                }
            }
            (imp.title, imp.content, crate::content_type::NOTE.to_string())
        } else if crate::tid::is_tid(path) {
            let imp = crate::tid::to_import(&raw_text, base);
            for t in imp.tags {
                if !tags.contains(&t) {
                    tags.push(t);
                }
            }
            for (k, v) in imp.fields {
                if k != CAPTURED_PATH && k != CAPTURED_SHA256 && !fields.iter().any(|f| f.name == k) {
                    fields.push(FieldIn { name: k, text: v });
                }
            }
            (imp.title, imp.content, imp.content_type)
        } else if crate::htmlview::is_html(path) {
            let imp = crate::htmlview::to_rana(&raw_text, base);
            (imp.title, imp.content, crate::content_type::NOTE.to_string())
        } else {
            (None, raw_text, crate::content_type::MARKDOWN.to_string())
        };

        let preferred_title = title_hint.as_deref().filter(|t| !t.trim().is_empty()).unwrap_or(&name);
        write_note(
            conn,
            &NoteIn {
                id: id.clone(),
                title: free_title(conn, preferred_title)?,
                content,
                content_type,
                tags,
                fields,
            },
        )?;
        id
    } else {
        let title = keep_image(conn, path, max_image)?;
        crate::note::find_note_id(conn, &title)?
    };
    load_note(conn, &id)?.ok_or_else(|| "that note is gone".to_string())
}

/// The button on a file in the viewer: bring it into the vault.
#[tauri::command]
pub fn import_file(state: State<AppState>, path: String) -> Result<NoteOut, String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    import_file_in(&session.conn, &path, MAX_IMAGE_BYTES, MAX_TEXT_BYTES)
}

/// Bring the image at `at` in the note `note_id` into the vault, and make the tag show it from there. `at` comes from
/// the page the reader was looking at, so it is checked: the parser must find an image of a file there now.
pub fn import_image_in(conn: &Connection, note_id: &str, at: usize, max: u64) -> Result<NoteOut, String> {
    let note = load_note(conn, note_id)?.ok_or_else(|| "that note is gone".to_string())?;
    if !crate::content_type::is_markup(&note.content_type) {
        return Err("this note has no images to bring in".into());
    }
    let Some(image) = crate::markup::image_path_at(&note.content, at) else {
        return Err("that image is no longer there: the note has changed since it was shown".into());
    };
    let title = keep_image(conn, &crate::markup::expand_path(&image.path), max)?;
    let mut content = note.content.clone();
    content.replace_range(image.attr, &format!("note=\"{title}\""));
    write_note_refreshing(
        conn,
        &NoteIn {
            id: note.id.clone(),
            title: note.title.clone(),
            content,
            content_type: note.content_type.clone(),
            tags: note.tags.clone(),
            fields: note.fields.iter().map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect(),
        },
    )?;
    load_note(conn, note_id)?.ok_or_else(|| "that note is gone".to_string())
}

/// The button on an image of a file: bring it into the vault.
#[tauri::command]
pub fn import_image(state: State<AppState>, note_id: String, at: usize) -> Result<NoteOut, String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    import_image_in(&session.conn, &note_id, at, MAX_IMAGE_BYTES)
}

/// The bytes and type of the image kept in a note, if it is one.
pub fn image_of(conn: &Connection, id: &str) -> Result<Option<(String, Vec<u8>)>, String> {
    conn.query_row("SELECT content_type, data FROM notes WHERE id = ?1 AND data IS NOT NULL", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(|e| e.to_string())
        .map(|o| o.filter(|(t, _): &(String, Vec<u8>)| crate::content_type::is_media(t)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::{render_page, NoteIn};

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake image bytes";

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("coqui-import-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn save(conn: &Connection, id: &str, title: &str, content: &str) {
        write_note(conn, &NoteIn { id: id.into(), title: title.into(), content: content.into(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields: vec![] }).unwrap();
    }

    fn at(content: &str) -> usize {
        content.find("<image").unwrap()
    }

    fn media_notes(conn: &Connection) -> Vec<(String, String, Vec<u8>)> {
        conn.prepare("SELECT title, content_type, data FROM notes WHERE data IS NOT NULL ORDER BY title")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn an_image_of_a_file_becomes_a_note_and_the_tag_shows_it_from_the_vault() {
        let dir = folder("basic");
        let file = dir.join("pic.png");
        std::fs::write(&file, PNG).unwrap();
        let conn = crate::db::open_scratch().unwrap();
        let text = format!("Look <image path=\"{}\" alt=\"a pic\"/> here", file.display());
        save(&conn, "src", "Source", &text);

        // before: the image offers to be imported, and says which note and where
        let before = render_page(Some(&conn), &text, crate::content_type::NOTE, Some("src"));
        assert!(before.contains(&format!("data-import-at=\"{}\"", at(&text))) && before.contains("data-import-note=\"src\""), "{before}");

        let out = import_image_in(&conn, "src", at(&text), MAX_IMAGE_BYTES).unwrap();
        assert_eq!(out.content, "Look <image note=\"pic.png\" alt=\"a pic\"/> here");

        let notes = media_notes(&conn);
        assert_eq!(notes, [("pic.png".to_string(), "image/png".to_string(), PNG.to_vec())]);
        let media = load_note(&conn, &crate::note::find_note_id(&conn, "pic.png").unwrap()).unwrap().unwrap();
        assert!(media.media && media.content.is_empty());
        assert_eq!(media.fields.iter().find(|f| f.name == CAPTURED_PATH).map(|f| f.text.as_str()), file.to_str());
        assert_eq!(media.tags, ["png"], "tagged with the extension of the file");

        // after: shown from the vault, with no button; and the tag is an edge, so the media note knows where it is used
        let after = render_page(Some(&conn), &out.content, crate::content_type::NOTE, Some("src"));
        assert!(after.contains(&format!("src=\"{}\"", crate::media::note_url(&media.id))) && after.contains("alt=\"a pic\"") && !after.contains("data-import"), "{after}");
        let used_by: i64 = conn.query_row("SELECT count(*) FROM note_edge WHERE src_id = 'src' AND dst_id = ?1", [&media.id], |r| r.get(0)).unwrap();
        assert_eq!(used_by, 1);
        // the file on disk is untouched
        assert_eq!(std::fs::read(&file).unwrap(), PNG);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_new_note_is_tagged_with_its_extension_and_says_what_the_image_is() {
        let dir = folder("meta");
        // a PNG header: 300 x 200, 8-bit RGBA
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
        png.extend(300u32.to_be_bytes());
        png.extend(200u32.to_be_bytes());
        png.extend([8, 6, 0, 0, 0]);
        let file = dir.join("Photo.PNG");
        std::fs::write(&file, &png).unwrap();
        let conn = crate::db::open_scratch().unwrap();
        let text = format!("<image path=\"{}\"/>", file.display());
        save(&conn, "s", "S", &text);
        import_image_in(&conn, "s", 0, MAX_IMAGE_BYTES).unwrap();
        let media = load_note(&conn, &crate::note::find_note_id(&conn, "Photo.PNG").unwrap()).unwrap().unwrap();
        assert_eq!(media.tags, ["png"], "lower case, whatever the file called it");
        let f = |name: &str| media.fields.iter().find(|f| f.name == name).map(|f| f.text.clone());
        assert_eq!((f("width").as_deref(), f("height").as_deref(), f("colorscale").as_deref()), (Some("300"), Some("200"), Some("RGBA 8-bit")));
        // the size is a number the vault can compare, not only text
        let kind: String = conn.query_row("SELECT value_type FROM note_field WHERE note_id = ?1 AND name = 'width'", [&media.id], |r| r.get(0)).unwrap();
        assert_eq!(kind, "number");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_image_note_gives_its_caption_as_alt_and_its_description_as_aria_label() {
        let dir = folder("alt");
        let file = dir.join("k.png");
        std::fs::write(&file, PNG).unwrap();
        let conn = crate::db::open_scratch().unwrap();
        save(&conn, "s", "S", &format!("<image path=\"{}\"/>", file.display()));
        import_image_in(&conn, "s", 0, MAX_IMAGE_BYTES).unwrap();
        let id = crate::note::find_note_id(&conn, "k.png").unwrap();
        let set = |fields: &[(&str, &str)]| {
            write_note(&conn, &NoteIn { id: id.clone(), title: "k.png".into(), content: String::new(), content_type: "image/png".into(), tags: vec![], fields: fields.iter().map(|(n, t)| FieldIn { name: n.to_string(), text: t.to_string() }).collect() }).unwrap();
        };
        let page = |tag: &str| render_page(Some(&conn), tag, crate::content_type::NOTE, Some("s"));

        // nothing said: the title is the alt, and there is no label
        let none = page("<image note=\"k.png\"/>");
        assert!(none.contains("alt=\"k.png\"") && !none.contains("aria-label"), "{none}");
        // caption is the alt, description the label, both as plain text
        set(&[("caption", "A **bold** claim"), ("description", "A longer\n\ntext, with _marks_ in it")]);
        let said = page("<image note=\"k.png\"/>");
        assert!(said.contains("alt=\"A bold claim\"") && said.contains("aria-label=\"A longer text, with marks in it\"") && said.contains("title=\"A bold claim\""), "{said}");
        assert!(!none.contains("title="), "no caption, no tooltip: {none}");
        assert!(page("<image note=\"k.png\" title=\"mine\"/>").contains("title=\"mine\""), "a title on the tag is the tooltip");
        // a description alone leaves the alt as the title; an alt on the tag is the more specific
        set(&[("description", "only this")]);
        let only = page("<image note=\"k.png\"/>");
        assert!(only.contains("alt=\"k.png\"") && only.contains("aria-label=\"only this\""), "{only}");
        set(&[("caption", "from the note"), ("description", "d")]);
        assert!(page("<image note=\"k.png\" alt=\"from the tag\"/>").contains("alt=\"from the tag\""));

        // a page that includes another note keeps its page while nothing changes, and a changed caption is seen
        save(&conn, "in", "Inner", "<image note=\"k.png\"/>");
        let pages = crate::pages::PageCache::default();
        let host = |c: &str| crate::note::render_page_with(Some((&conn, &pages)), c, crate::content_type::NOTE, Some("h"));
        let first = host("<transclude note=\"Inner\"/>");
        assert!(first.contains("alt=\"from the note\""), "{first}");
        set(&[("caption", "changed")]);
        let second = host("<transclude note=\"Inner\"/>");
        assert!(second.contains("alt=\"changed\""), "a kept page must not outlive a caption: {second}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_same_bytes_are_one_note_and_the_same_name_with_other_bytes_is_another() {
        let dir = folder("dupes");
        let (a, b, c) = (dir.join("pic.png"), dir.join("copy.png"), dir.join("sub-pic.png"));
        std::fs::write(&a, PNG).unwrap();
        std::fs::write(&b, PNG).unwrap();
        std::fs::write(&c, b"other bytes").unwrap();
        let conn = crate::db::open_scratch().unwrap();
        let text = format!("<image path=\"{}\"/>\n\n<image path=\"{}\"/>\n\n<image path=\"{}\"/>", a.display(), b.display(), c.display());
        save(&conn, "s", "S", &text);
        let mut content = text.clone();
        for _ in 0..3 {
            let next = content.find("<image path").unwrap();
            content = import_image_in(&conn, "s", next, MAX_IMAGE_BYTES).unwrap().content;
        }
        assert_eq!(content, "<image note=\"pic.png\"/>\n\n<image note=\"pic.png\"/>\n\n<image note=\"sub-pic.png\"/>", "{content}");
        assert_eq!(media_notes(&conn).len(), 2, "identical bytes are kept once");

        // a different file with a name already taken gets a number, and a number already taken is skipped
        save(&conn, "u", "pic.png (2)", "");
        let e = dir.join("pic.png");
        std::fs::write(&e, b"changed").unwrap(); // the name is taken, and the bytes are new
        save(&conn, "v", "V", &format!("<image path=\"{}\"/>", e.display()));
        let out = import_image_in(&conn, "v", 0, MAX_IMAGE_BYTES).unwrap();
        assert_eq!(out.content, "<image note=\"pic.png (3)\"/>", "(2) was taken too");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_cannot_be_imported_is_refused_and_nothing_changes() {
        let dir = folder("refused");
        let big = dir.join("big.png");
        std::fs::write(&big, vec![0u8; 3000]).unwrap();
        let text = std::fs::write(dir.join("a.txt"), b"x").map(|_| format!("<image path=\"{}\"/>", dir.join("a.txt").display())).unwrap();
        let conn = crate::db::open_scratch().unwrap();
        let tag = format!("<image path=\"{}\"/>", big.display());
        save(&conn, "s", "S", &tag);
        save(&conn, "t", "T", &text);

        let err = import_image_in(&conn, "s", 0, 2048).unwrap_err();
        assert!(err.contains("big.png is 0.0 MB, over the 0.0 MB"), "{err}");
        assert!(import_image_in(&conn, "t", 0, MAX_IMAGE_BYTES).unwrap_err().contains("not an image"));
        assert!(import_image_in(&conn, "s", 5, MAX_IMAGE_BYTES).unwrap_err().contains("no longer there"), "a position that is not an image tag");
        assert!(import_image_in(&conn, "gone", 0, MAX_IMAGE_BYTES).unwrap_err().contains("gone"));
        std::fs::remove_file(&big).unwrap();
        save(&conn, "m", "M", &format!("<image path=\"{}\"/>", big.display()));
        assert!(import_image_in(&conn, "m", 0, MAX_IMAGE_BYTES).is_err(), "a file that is gone");
        // an image that is not in the note's text, but in code, is not one
        save(&conn, "c", "C", "<code><image path=\"/x.png\"/></code>");
        assert!(import_image_in(&conn, "c", 6, MAX_IMAGE_BYTES).is_err());
        assert!(media_notes(&conn).is_empty());
        for (id, content) in [("s", tag.as_str()), ("t", text.as_str())] {
            assert_eq!(load_note(&conn, id).unwrap().unwrap().content, content);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn images_and_markdown_are_importable_and_nothing_else() {
        for yes in ["/a/pic.png", "/a/PIC.JPG", "/a/notes.md", "/a/notes.markdown"] {
            assert!(importable(yes), "{yes}");
        }
        for no in ["/a/a.txt", "/a/song.mp3", "/a/movie.mp4", "/a/noextension"] {
            assert!(!importable(no), "{no}");
        }
    }

    #[test]
    fn a_viewed_image_becomes_a_note_and_the_same_bytes_are_one_note() {
        let dir = folder("file-image");
        let file = dir.join("pic.png");
        std::fs::write(&file, PNG).unwrap();
        std::fs::write(dir.join("copy.png"), PNG).unwrap();
        let conn = crate::db::open_scratch().unwrap();
        let first = import_file_in(&conn, file.to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).unwrap();
        assert_eq!(first.title, "pic.png");
        assert_eq!(first.content_type, "image/png");
        assert!(first.fields.iter().any(|f| f.name == CAPTURED_PATH && f.text == file.to_str().unwrap()));
        let again = import_file_in(&conn, dir.join("copy.png").to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).unwrap();
        assert_eq!(again.id, first.id, "the same bytes are the note already there");
        assert_eq!(media_notes(&conn).len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_viewed_markdown_file_becomes_a_markdown_note_with_its_text_and_its_path() {
        let dir = folder("file-md");
        let file = dir.join("Read.MD");
        std::fs::write(&file, "# Spike\n\nA [link](https://example.org).\n").unwrap();
        let conn = crate::db::open_scratch().unwrap();
        let note = import_file_in(&conn, file.to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).unwrap();
        assert_eq!(note.title, "Read.MD");
        assert_eq!(note.content, "# Spike\n\nA [link](https://example.org).\n");
        assert_eq!(note.content_type, crate::content_type::MARKDOWN);
        assert_eq!(note.tags, ["md"], "tagged with the extension, in lower case");
        assert!(note.fields.iter().any(|f| f.name == CAPTURED_PATH && f.text == file.to_str().unwrap()));
        assert!(note.fields.iter().any(|f| f.name == CAPTURED_SHA256 && f.text.len() == 64), "the checksum of the file as it was");
        // the same file again is the note already made, even after the note is edited, or from a copy somewhere else
        let again = import_file_in(&conn, file.to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).unwrap();
        assert_eq!(again.id, note.id);
        std::fs::write(dir.join("copy.md"), "# Spike\n\nA [link](https://example.org).\n").unwrap();
        let copy = import_file_in(&conn, dir.join("copy.md").to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).unwrap();
        assert_eq!(copy.id, note.id, "the same text is the same note, whatever the path");
        // a changed file is another note, with a title of its own
        std::fs::write(&file, "# Spike, rewritten\n").unwrap();
        let second = import_file_in(&conn, file.to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).unwrap();
        assert_ne!(second.id, note.id);
        assert_eq!(second.title, "Read.MD (2)");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_viewer_knows_a_file_is_kept_by_its_checksum_and_names_the_note_when_only_its_path_is() {
        let dir = folder("kept");
        let md = dir.join("Read.md");
        std::fs::write(&md, "# One\n").unwrap();
        let png = dir.join("icon.png");
        std::fs::write(&png, PNG).unwrap();
        let conn = crate::db::open_scratch().unwrap();
        let kept = |p: &std::path::Path| kept_of(&conn, p.to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).unwrap();
        assert_eq!(kept(&md), None, "nothing kept yet");
        assert_eq!(kept(&png), None);
        assert_eq!(kept(&dir.join("a.txt")), None, "not a kind of file that is kept");

        let note = import_file_in(&conn, md.to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).unwrap();
        let image = import_file_in(&conn, png.to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).unwrap();
        assert_eq!(kept(&md), Some(KeptNote { id: note.id.clone(), title: "Read.md".into(), same: true }));
        assert_eq!(kept(&png), Some(KeptNote { id: image.id.clone(), title: "icon.png".into(), same: true }));

        // the same bytes under another name or folder are kept too
        std::fs::write(dir.join("elsewhere.png"), PNG).unwrap();
        std::fs::write(dir.join("elsewhere.md"), "# One\n").unwrap();
        assert_eq!(kept(&dir.join("elsewhere.png")).map(|k| (k.id, k.same)), Some((image.id.clone(), true)));
        assert_eq!(kept(&dir.join("elsewhere.md")).map(|k| (k.id, k.same)), Some((note.id.clone(), true)));

        // the file changed: only its path matches, and the note it was kept as is named
        std::fs::write(&md, "# Two\n").unwrap();
        std::fs::write(&png, b"\x89PNG\r\n\x1a\nother bytes").unwrap();
        assert_eq!(kept(&md), Some(KeptNote { id: note.id.clone(), title: "Read.md".into(), same: false }));
        assert_eq!(kept(&png).map(|k| (k.id, k.same)), Some((image.id, false)));

        // an annotation of a file names its path too, and is not a copy of it
        write_note(
            &conn,
            &NoteIn {
                id: "q".into(),
                title: "My thoughts".into(),
                content: "> quote".into(),
                content_type: crate::content_type::NOTE.into(),
                tags: vec![],
                fields: vec![FieldIn { name: CAPTURED_PATH.into(), text: dir.join("Other.md").to_str().unwrap().into() }],
            },
        )
        .unwrap();
        std::fs::write(dir.join("Other.md"), "# Other\n").unwrap();
        assert_eq!(kept(&dir.join("Other.md")), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_that_is_too_big_or_not_text_or_not_importable_is_refused_and_nothing_is_made() {
        let dir = folder("file-refused");
        let big = dir.join("big.md");
        std::fs::write(&big, vec![b'x'; 3000]).unwrap();
        let binary = dir.join("bin.md");
        std::fs::write(&binary, [0xff, 0xfe, 0x00, 0x80]).unwrap();
        std::fs::write(dir.join("a.txt"), b"x").unwrap();
        let conn = crate::db::open_scratch().unwrap();
        let err = import_file_in(&conn, big.to_str().unwrap(), MAX_IMAGE_BYTES, 2048).unwrap_err();
        assert!(err.contains("big.md is 0.0 MB, over the 0.0 MB"), "{err}");
        assert!(import_file_in(&conn, binary.to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).unwrap_err().contains("as text"));
        assert!(import_file_in(&conn, dir.join("a.txt").to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).unwrap_err().contains("not an image"));
        assert!(import_file_in(&conn, dir.join("gone.md").to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).is_err());
        let count: i64 = conn.query_row("SELECT count(*) FROM notes", [], |r| r.get(0)).unwrap();
        assert_eq!(count, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_image_in_an_included_note_is_changed_in_that_note() {
        let dir = folder("included");
        let file = dir.join("deep.png");
        std::fs::write(&file, PNG).unwrap();
        let conn = crate::db::open_scratch().unwrap();
        let inner = format!("<image path=\"{}\"/>", file.display());
        save(&conn, "in", "Inner", &inner);
        save(&conn, "out", "Outer", "<transclude note=\"Inner\"/>");
        let page = render_page(Some(&conn), "<transclude note=\"Inner\"/>", crate::content_type::NOTE, Some("out"));
        assert!(page.contains("data-import-note=\"in\""), "the button belongs to the note the tag is written in: {page}");
        let done = import_image_in(&conn, "in", 0, MAX_IMAGE_BYTES).unwrap();
        assert_eq!(done.content, "<image note=\"deep.png\"/>");
        assert_eq!(load_note(&conn, "out").unwrap().unwrap().content, "<transclude note=\"Inner\"/>");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_image_in_the_viewer_or_a_field_has_no_button() {
        let dir = folder("nobutton");
        let file = dir.join("v.png");
        std::fs::write(&file, PNG).unwrap();
        let tag = format!("<image path=\"{}\" alt=\"v\"/>", file.display());
        let conn = crate::db::open_scratch().unwrap();
        // the viewer shows a file as a note with no id
        assert!(!render_page(Some(&conn), &tag, crate::content_type::NOTE, None).contains("data-import"));
        // a field is not the note's text
        write_note(&conn, &NoteIn { id: "f".into(), title: "F".into(), content: String::new(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields: vec![FieldIn { name: "pic".into(), text: tag.clone() }] }).unwrap();
        let shown = render_page(Some(&conn), "<view note=\"F\" field=\"pic\" block/>", crate::content_type::NOTE, Some("h"));
        assert!(shown.contains("<img src=") && !shown.contains("data-import"), "{shown}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_image_note_keeps_its_bytes_and_its_type() {
        let dir = folder("keep");
        let file = dir.join("k.png");
        std::fs::write(&file, PNG).unwrap();
        let conn = crate::db::open_scratch().unwrap();
        save(&conn, "s", "S", &format!("<image path=\"{}\"/> and <link to=\"k.png\"/>", file.display()));
        import_image_in(&conn, "s", 0, MAX_IMAGE_BYTES).unwrap();
        let id = crate::note::find_note_id(&conn, "k.png").unwrap();
        let note = |title: &str, content: &str, ty: &str| NoteIn { id: id.clone(), title: title.into(), content: content.into(), content_type: ty.into(), tags: vec!["t".into()], fields: vec![] };
        // a title, tags and fields can change; the text stays empty and the bytes stay
        write_note(&conn, &note("Renamed", "ignored text", "image/png")).unwrap();
        assert_eq!(media_notes(&conn), [("Renamed".to_string(), "image/png".to_string(), PNG.to_vec())]);
        assert_eq!(load_note(&conn, &id).unwrap().unwrap().content, "");
        // it cannot become text, or another kind of image, and a text note cannot be made an image
        assert!(write_note(&conn, &note("Renamed", "", "text/plain")).unwrap_err().contains("can't be turned into text"));
        assert!(write_note(&conn, &note("Renamed", "", "image/jpeg")).unwrap_err().contains("can't be set or changed"));
        assert!(write_note(&conn, &NoteIn { id: "s".into(), title: "S".into(), content: "x".into(), content_type: "image/png".into(), tags: vec![], fields: vec![] }).is_err());
        // renaming it rewrites the tags that name it, like a link
        assert_eq!(load_note(&conn, "s").unwrap().unwrap().content, "<image note=\"Renamed\"/> and <link to=\"Renamed\"/>");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn org_tid_and_html_files_import_as_expected() {
        let dir = folder("multi");
        let org_file = dir.join("doc.org");
        let tid_file = dir.join("note.tid");
        let html_file = dir.join("page.html");
        std::fs::write(&org_file, "#+TITLE: Org Doc\n#+FILETAGS: :proj:\n:PROPERTIES:\n:STATUS: active\n:END:\n\n* Hello\n*bold* text\n").unwrap();
        std::fs::write(&tid_file, "title: Tid Doc\ntags: alpha [[two words]]\ncaption: Cap\n\n! Hi\n''strong''\n").unwrap();
        std::fs::write(&html_file, "<html><head><title>HTML Doc</title><script>bad()</script></head><body><h1>Head</h1><p><b>ok</b></p></body></html>").unwrap();

        let conn = crate::db::open_scratch().unwrap();

        let org_note = import_file_in(&conn, org_file.to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).unwrap();
        assert_eq!(org_note.title, "Org Doc");
        assert_eq!(org_note.content_type, crate::content_type::NOTE);
        assert!(org_note.tags.contains(&"org".to_string()) && org_note.tags.contains(&"proj".to_string()));
        assert!(org_note.fields.iter().any(|f| f.name == "STATUS" && f.text == "active"));
        assert!(org_note.content.contains("# Hello") && org_note.content.contains("**bold**"));
        // dedup on re-import
        let org_again = import_file_in(&conn, org_file.to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).unwrap();
        assert_eq!(org_note.id, org_again.id);

        let tid_note = import_file_in(&conn, tid_file.to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).unwrap();
        assert_eq!(tid_note.title, "Tid Doc");
        assert_eq!(tid_note.content_type, crate::content_type::NOTE);
        assert!(tid_note.tags.contains(&"tid".to_string()) && tid_note.tags.contains(&"two words".to_string()));
        assert!(tid_note.fields.iter().any(|f| f.name == "caption" && f.text == "Cap"));
        assert!(tid_note.content.contains("# Hi") && tid_note.content.contains("**strong**"));

        let html_note = import_file_in(&conn, html_file.to_str().unwrap(), MAX_IMAGE_BYTES, MAX_TEXT_BYTES).unwrap();
        assert_eq!(html_note.title, "HTML Doc");
        assert_eq!(html_note.content_type, crate::content_type::NOTE);
        assert!(html_note.tags.contains(&"html".to_string()));
        assert!(html_note.content.contains("# Head") && html_note.content.contains("**ok**"));
        assert!(!html_note.content.contains("bad()"));

        let _ = std::fs::remove_dir_all(dir);
    }
}

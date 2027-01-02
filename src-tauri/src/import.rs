//! Bringing an image into the vault. An `<image path="...">` shows a file on disk, which can change or go away.
//! Importing it makes the picture a note of its own (its type is the image's, its bytes are kept in the note's
//! `data`, and the note records where it came from), and the tag in the note it was written in becomes
//! `<image note="Title">`, which shows the vault's copy. The file on disk is not touched. A file shown in the Files tab
//! viewer can be brought in too (an image, or a Markdown file, which becomes a text note).

use rusqlite::{Connection, OptionalExtension};
use sha2::{Digest, Sha256};

use crate::note::{load_note, write_note, write_note_refreshing, FieldIn, NoteIn, NoteOut};

/// The largest image kept in a vault. Bigger ones are refused, with their size.
pub const MAX_IMAGE_BYTES: u64 = 15 * 1024 * 1024;

/// The largest text file or extracted PDF text made into a note. A bigger one can be read in the viewer, but is not a sensible note.
pub const MAX_TEXT_BYTES: u64 = 5 * 1024 * 1024;

/// The largest PDF file read for import. Its extracted Rana text must still fit `MAX_TEXT_BYTES`.
pub const MAX_PDF_BYTES: u64 = 100 * 1024 * 1024;

/// The largest EPUB file read for import. Its extracted chapter Rana text must still fit `MAX_TEXT_BYTES`.
pub const MAX_EPUB_BYTES: u64 = 100 * 1024 * 1024;

/// Where the content was captured from (a file on disk), on the note made for it. With the note's `created`, it says what
/// was captured and when. An image brought into the vault and a quote taken from a viewed file both carry it.
pub const CAPTURED_PATH: &str = "coqui:captured-path";

/// The SHA-256 of the file a note was made from, as it was then: the note may be edited, the file's checksum
/// says whether the file is the one already kept. (An image note's bytes are kept, and hashed, in the row itself.)
pub const CAPTURED_SHA256: &str = "coqui:captured-sha256";

/// When a file was brought in, and how its text was made: `prefab` (a routine for its kind), `model` (marked up by the
/// model) or `verbatim` (as it was).
pub const CAPTURED_AT: &str = "coqui:captured-at";
pub const CAPTURED_BY: &str = "coqui:captured-by";

/// The 1-based page number of a PDF soft-imported via the viewer.
pub const CAPTURED_PAGE: &str = "coqui:captured-page";

/// The 1-based chapter number of an EPUB soft-imported via the viewer.
pub const CAPTURED_CHAPTER: &str = "coqui:captured-chapter";

/// The image URL captured from a browser via CDP.
pub const CAPTURED_URL: &str = "coqui:captured-url";

/// The page URL an image or clipping was captured from via CDP.
pub const CAPTURED_PAGE_URL: &str = "coqui:captured-page-url";

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

/// A title for a file name: the name, with what a title cannot hold made into `_`, and ` (2)`, ` (3)` ... until no note has it.
pub(crate) fn free_title(conn: &Connection, file_name: &str) -> Result<String, String> {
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

fn make_note_with_source(
    conn: &Connection,
    title_hint: &str,
    captured_path: &str,
    mime: &str,
    bytes: &[u8],
    hash: &str,
) -> Result<String, String> {
    let title = free_title(conn, title_hint)?;
    let id = uuid::Uuid::new_v4().to_string();
    let now = jiff::Timestamp::now().to_string();
    conn.execute(
        "INSERT INTO notes (id, revision, title, content, content_type, created, modified, data, data_hash) VALUES (?1, 0, '', '', ?2, ?3, ?3, ?4, ?5)",
        rusqlite::params![id, mime, now, bytes, hash],
    )
    .map_err(|e| e.to_string())?;
    // tagged with its kind of file (png, gif, bmp...), and saying what it is: the size, the colour, and what a camera wrote
    let extension = std::path::Path::new(title_hint)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .filter(|e| !e.is_empty());
    let mut fields = vec![FieldIn { name: CAPTURED_PATH.into(), text: captured_path.to_string() }];
    fields.extend(crate::image_meta::fields(bytes).into_iter().map(|(name, text)| FieldIn { name, text }));
    let note = NoteIn { id: id.clone(), title: title.clone(), content: String::new(), content_type: mime.to_string(), tags: extension.into_iter().collect(), fields };
    if let Err(e) = write_note(conn, &note) {
        let _ = conn.execute("DELETE FROM notes WHERE id = ?1", [&id]);
        return Err(e);
    }
    Ok(title)
}

/// Make the note for an image, returning its title. The row is made first, with its bytes, so the note can be
/// saved as an image; if saving it fails the row is taken away again.
fn make_note(conn: &Connection, file: &str, mime: &str, bytes: &[u8], hash: &str) -> Result<String, String> {
    let name = std::path::Path::new(file).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    make_note_with_source(conn, &name, file, mime, bytes, hash)
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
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
        Kept::Image => "n.data IS NOT NULL AND n.content_type LIKE 'image/%'".to_string(),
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

/// The id and title of the oldest note kept from the same file hash and 1-based section number (`CAPTURED_PAGE` or `CAPTURED_CHAPTER`).
fn note_with_section(conn: &Connection, hash: &str, field_name: &str, section: &str) -> Result<Option<(String, String)>, String> {
    conn.query_row(
        "SELECT n.id, n.title FROM notes n
         JOIN note_field h ON h.note_id = n.id AND h.name = ?1 AND h.value_text = ?2
         JOIN note_field p ON p.note_id = n.id AND p.name = ?3 AND p.value_text = ?4
         ORDER BY n.created LIMIT 1",
        [CAPTURED_SHA256, hash, field_name, section],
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
    if crate::gguf::is_gguf(path) {
        return Ok(crate::model_note::with_path(conn, path)?.map(|(id, title)| KeptNote { id, title, same: true }));
    }
    if !importable(path) || crate::pdf::is_pdf(path) || crate::epub::is_epub(path) {
        return Ok(None);
    }
    let (kind, max) = if crate::mdview::is_viewed_text(path) {
        (Kept::Text, max_text)
    } else {
        (Kept::Image, max_image)
    };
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

fn keep_image_bytes(conn: &Connection, source: &str, mime: &str, bytes: &[u8], max: u64) -> Result<String, String> {
    let name = file_name(source);
    if !crate::content_type::is_media(mime) {
        return Err(format!("{name} is not an image this app keeps"));
    }
    if bytes.len() as u64 > max {
        return Err(format!("{name} is {}, over the {} an image kept in the vault may be", megabytes(bytes.len() as u64), megabytes(max)));
    }
    let hash = sha256_hex(bytes);
    match existing(conn, &hash, bytes)? {
        Some(title) => Ok(title),
        None => make_note(conn, source, mime, bytes, &hash),
    }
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
    keep_image_bytes(conn, file, mime, &bytes, max)
}

/// Resolve `<image src="..."/>` tags produced by `htmlview::to_rana` from an EPUB chapter into vault image notes.
fn resolve_epub_images(conn: &Connection, epub_path: &str, chapter_path: Option<&std::path::Path>, rana: &str, max_image: u64) -> String {
    let mut out = String::with_capacity(rana.len());
    let mut rest = rana;
    while let Some(start) = rest.find("<image src=\"") {
        out.push_str(&rest[..start]);
        let after_prefix = &rest[start + "<image src=\"".len()..];
        if let Some(end_quote) = after_prefix.find("\"/>") {
            let raw_src = &after_prefix[..end_quote];
            let unescaped = raw_src.replace("&quot;", "\"").replace("&amp;", "&");
            let replaced = crate::epub::read_chapter_resource(epub_path, chapter_path, &unescaped)
                .and_then(|(internal_path, mime, bytes)| {
                    let source = format!("{epub_path}#{internal_path}");
                    keep_image_bytes(conn, &source, &mime, &bytes, max_image).ok()
                })
                .map(|title| format!("<image note=\"{}\"/>", title.replace('"', "&quot;")));
            match replaced {
                Some(tag) => out.push_str(&tag),
                None => out.push_str(&rest[start..start + "<image src=\"".len() + end_quote + "\"/>".len()]),
            }
            rest = &after_prefix[end_quote + "\"/>".len()..];
        } else {
            out.push_str("<image src=\"");
            rest = after_prefix;
        }
    }
    out.push_str(rest);
    out
}

/// The kinds of file the Files tab viewer can bring into the vault: the images, and viewed text formats (Markdown, Org, Tid, HTML).
pub fn importable(path: &str) -> bool {
    crate::gguf::is_gguf(path) || crate::content_type::is_media(crate::media::mime_of(path)) || crate::mdview::is_viewed_text(path)
}

/// Bring the file `path` into the vault as a note and return it. A model (`.gguf`) is a note of what its header says,
/// and stays where it is. An image is the same note as it would be from a tag
/// (the same bytes are one note); a Markdown file is a new `text/markdown` note holding its text, and `.org`, `.tid`,
/// and `.html` files are converted to Rana (`text/vnd.rana`, or native type for `.tid`) with extracted metadata.
/// The file on disk is not touched.
#[cfg(test)]
pub fn import_file_in(conn: &Connection, path: &str, max_image: u64, max_text: u64) -> Result<NoteOut, String> {
    import_file_page_in(conn, path, None, max_image, max_text)
}

pub fn import_file_page_in(conn: &Connection, path: &str, page: Option<usize>, max_image: u64, max_text: u64) -> Result<NoteOut, String> {
    let name = file_name(path);
    let id = if crate::gguf::is_gguf(path) {
        crate::model_note::import(conn, path)?
    } else if crate::mdview::is_viewed_text(path) {
        let meta = std::fs::metadata(path).map_err(|e| format!("can't read {path}: {e}"))?;
        if !meta.is_file() {
            return Err(format!("{path} is not a file"));
        }
        let is_pdf = crate::pdf::is_pdf(path);
        let is_epub = crate::epub::is_epub(path);
        let read_limit = if is_pdf {
            MAX_PDF_BYTES
        } else if is_epub {
            MAX_EPUB_BYTES
        } else {
            max_text
        };
        if meta.len() > read_limit {
            return Err(format!("{name} is {}, over the {} a note may be", megabytes(meta.len()), megabytes(read_limit)));
        }
        let bytes = std::fs::read(path).map_err(|e| format!("can't read {path}: {e}"))?;
        let hash = sha256_hex(&bytes);
        let section = if is_pdf {
            Some((CAPTURED_PAGE, page.unwrap_or(1).max(1)))
        } else if is_epub {
            Some((CAPTURED_CHAPTER, page.unwrap_or(1).max(1)))
        } else {
            None
        };
        if let Some((field_name, num)) = section {
            if let Some((id, _)) = note_with_section(conn, &hash, field_name, &num.to_string())? {
                return load_note(conn, &id)?.ok_or_else(|| "that note is gone".to_string());
            }
        } else if let Some((id, _)) = note_with_field(conn, CAPTURED_SHA256, &hash, Kept::Text)? {
            return load_note(conn, &id)?.ok_or_else(|| "that note is gone".to_string());
        }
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
            FieldIn { name: CAPTURED_AT.into(), text: jiff::Timestamp::now().to_string() },
            FieldIn { name: CAPTURED_BY.into(), text: "prefab".into() },
        ];
        if let Some((field_name, num)) = section {
            fields.push(FieldIn { name: field_name.into(), text: num.to_string() });
        }

        let (title_hint, content, content_type) = if is_pdf {
            let p = page.unwrap_or(1).max(1);
            let imp = crate::pdf::to_rana_page(path, p)?;
            if imp.content.len() as u64 > max_text {
                return Err(format!(
                    "{name}'s extracted text is {}, over the {} a note may be",
                    megabytes(imp.content.len() as u64),
                    megabytes(max_text)
                ));
            }
            let base_title = imp.title.as_deref().filter(|t| !t.trim().is_empty()).unwrap_or(&name);
            (Some(format!("{base_title} (p. {p})")), imp.content, crate::content_type::NOTE.to_string())
        } else if is_epub {
            let ch = page.unwrap_or(1).max(1);
            let imp = crate::epub::to_rana_chapter(path, ch)?;
            let content = resolve_epub_images(conn, path, imp.chapter_path.as_deref(), &imp.content, max_image);
            if content.len() as u64 > max_text {
                return Err(format!(
                    "{name}'s extracted text is {}, over the {} a note may be",
                    megabytes(content.len() as u64),
                    megabytes(max_text)
                ));
            }
            if let Some(author) = imp.author {
                fields.push(FieldIn { name: "author".into(), text: author });
            }
            let base_title = imp.title.as_deref().filter(|t| !t.trim().is_empty()).unwrap_or(&name);
            let title = match imp.chapter_title.as_deref().filter(|t| !t.trim().is_empty()) {
                Some(ct) => format!("{base_title} — {ct}"),
                None => format!("{base_title} (ch. {ch})"),
            };
            (Some(title), content, crate::content_type::NOTE.to_string())
        } else if crate::ooxml::is_ooxml(path) {
            let imp = crate::ooxml::to_rana(path)?;
            if imp.content.len() as u64 > max_text {
                return Err(format!(
                    "{name}'s extracted text is {}, over the {} a note may be",
                    megabytes(imp.content.len() as u64),
                    megabytes(max_text)
                ));
            }
            (imp.title, imp.content, crate::content_type::NOTE.to_string())
        } else {
            let raw_text = String::from_utf8(bytes).map_err(|e| format!("can't read {path} as text: {e}"))?;
            if crate::org::is_org(path) {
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
            }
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
#[tauri::command(async)]
pub fn import_file(state: crate::session::VaultState, path: String, page: Option<usize>) -> Result<NoteOut, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    import_file_page_in(&session.conn, &path, page, MAX_IMAGE_BYTES, MAX_TEXT_BYTES)
}

/// A dropped or chosen file with a routine of its own: its note, and whether it was made now or already held.
#[derive(serde::Serialize)]
pub struct Brought {
    pub id: String,
    pub title: String,
    pub created: bool,
}

fn bring_in(conn: &Connection, path: &str) -> Result<Brought, String> {
    let count = || conn.query_row("SELECT count(*) FROM notes", [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string());
    let before = count()?;
    let note = import_file_page_in(conn, path, None, MAX_IMAGE_BYTES, MAX_TEXT_BYTES)?;
    Ok(Brought { id: note.id, title: note.title, created: count()? > before })
}

#[tauri::command(async)]
pub fn import_dropped(state: crate::session::VaultState, path: String) -> Result<Brought, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    bring_in(&session.conn, &path)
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
#[tauri::command(async)]
pub fn import_image(state: crate::session::VaultState, note_id: String, at: usize) -> Result<NoteOut, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    import_image_in(&session.conn, &note_id, at, MAX_IMAGE_BYTES)
}

fn ext_for_mime(mime: &str) -> &'static str {
    match mime.to_ascii_lowercase().as_str() {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/avif" => "avif",
        "image/bmp" => "bmp",
        "image/svg+xml" => "svg",
        _ => "png",
    }
}

/// Convert non-web image formats (e.g. macOS clipboard TIFF/HEIC) to PNG using macOS `sips`.
pub fn convert_to_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let id = uuid::Uuid::new_v4();
    let tmp_in = std::env::temp_dir().join(format!("coqui-paste-in-{id}.img"));
    let tmp_out = std::env::temp_dir().join(format!("coqui-paste-out-{id}.png"));
    std::fs::write(&tmp_in, bytes).map_err(|e| format!("failed to stage pasted image: {e}"))?;
    let output = std::process::Command::new("/usr/bin/sips")
        .args(["-s", "format", "png"])
        .arg(&tmp_in)
        .arg("--out")
        .arg(&tmp_out)
        .output();
    let _ = std::fs::remove_file(&tmp_in);
    let out = match output {
        Ok(o) if o.status.success() => std::fs::read(&tmp_out).map_err(|e| format!("failed to read converted PNG: {e}")),
        Ok(o) => {
            let msg = String::from_utf8_lossy(&o.stderr).trim().to_string();
            Err(if msg.is_empty() { "image conversion to PNG failed".to_string() } else { msg })
        }
        Err(e) => Err(format!("could not run sips to convert image to PNG: {e}")),
    };
    let _ = std::fs::remove_file(&tmp_out);
    out
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((triple >> 6) & 0x3f) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(triple & 0x3f) as usize] as char } else { '=' });
    }
    out
}

fn normalize_pasted_image(mime: &str, bytes: &[u8], max: u64) -> Result<(String, Vec<u8>), String> {
    let clean_mime = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let (final_mime, final_bytes) = if matches!(
        clean_mime.as_str(),
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/avif" | "image/bmp" | "image/svg+xml"
    ) {
        (clean_mime, bytes.to_vec())
    } else if clean_mime.starts_with("image/") {
        ("image/png".to_string(), convert_to_png(bytes)?)
    } else {
        return Err("clipboard item is not an image".to_string());
    };
    if final_bytes.len() as u64 > max {
        return Err(format!(
            "pasted image is {}, over the {} an image kept in the vault may be",
            megabytes(final_bytes.len() as u64),
            megabytes(max)
        ));
    }
    Ok((final_mime, final_bytes))
}

/// The title of a pasted image, which comes with no name: `Pasted/2027-01-02/14-30-12.png`, so that the Notes tree, split
/// at `/`, keeps them together, a day to a branch.
fn pasted_title(at: &jiff::Zoned, ext: &str) -> String {
    format!("Pasted/{}.{ext}", at.strftime("%Y-%m-%d/%H-%M-%S"))
}

/// Staged clipboard image ready for review/editing before committing to the vault.
#[derive(serde::Serialize)]
pub struct PreparedPastedImage {
    pub title: String,
    pub mime: String,
    pub bytes: Vec<u8>,
    pub data_url: String,
    pub tags: Vec<String>,
    pub fields: Vec<FieldIn>,
    pub existing_title: Option<String>,
}

pub fn prepare_pasted_image_in(
    conn: &Connection,
    mime: &str,
    bytes: &[u8],
    max: u64,
) -> Result<PreparedPastedImage, String> {
    let (final_mime, final_bytes) = normalize_pasted_image(mime, bytes, max)?;
    let hash = sha256_hex(&final_bytes);
    let existing_title = existing(conn, &hash, &final_bytes)?;
    let ext = ext_for_mime(&final_mime);
    let title = free_title(conn, &pasted_title(&jiff::Zoned::now(), ext))?;
    let mut fields = vec![FieldIn {
        name: CAPTURED_PATH.into(),
        text: "clipboard".to_string(),
    }];
    fields.extend(
        crate::image_meta::fields(&final_bytes)
            .into_iter()
            .map(|(name, text)| FieldIn { name, text }),
    );
    let data_url = format!("data:{final_mime};base64,{}", encode_base64(&final_bytes));
    Ok(PreparedPastedImage {
        title,
        mime: final_mime,
        bytes: final_bytes,
        data_url,
        tags: vec![ext.to_string()],
        fields,
        existing_title,
    })
}

pub fn commit_pasted_image_in(
    conn: &Connection,
    title: &str,
    tags: Vec<String>,
    fields: Vec<FieldIn>,
    mime: &str,
    bytes: &[u8],
    max: u64,
) -> Result<NoteOut, String> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err("image note needs a title".to_string());
    }
    let (final_mime, final_bytes) = normalize_pasted_image(mime, bytes, max)?;
    let hash = sha256_hex(&final_bytes);
    let id = uuid::Uuid::new_v4().to_string();
    let now = jiff::Timestamp::now().to_string();
    conn.execute(
        "INSERT INTO notes (id, revision, title, content, content_type, created, modified, data, data_hash) VALUES (?1, 0, '', '', ?2, ?3, ?3, ?4, ?5)",
        rusqlite::params![id, final_mime, now, final_bytes, hash],
    )
    .map_err(|e| e.to_string())?;
    let note = NoteIn {
        id: id.clone(),
        title: trimmed.to_string(),
        content: String::new(),
        content_type: final_mime,
        tags,
        fields,
    };
    if let Err(e) = write_note(conn, &note) {
        let _ = conn.execute("DELETE FROM notes WHERE id = ?1", [&id]);
        return Err(e);
    }
    load_note(conn, &id)?.ok_or_else(|| "image note is gone".to_string())
}

/// Store pasted clipboard image bytes in the vault titled by when it was pasted ([`pasted_title`]), with `coqui:captured-path = clipboard`.
pub fn import_pasted_image_in(conn: &Connection, mime: &str, bytes: &[u8], max: u64) -> Result<String, String> {
    let (final_mime, final_bytes) = normalize_pasted_image(mime, bytes, max)?;
    let hash = sha256_hex(&final_bytes);
    if let Some(title) = existing(conn, &hash, &final_bytes)? {
        return Ok(title);
    }
    let title_hint = pasted_title(&jiff::Zoned::now(), ext_for_mime(&final_mime));
    make_note_with_source(conn, &title_hint, "clipboard", &final_mime, &final_bytes, &hash)
}

/// Sniff a common image MIME type from magic bytes, falling back to `hint`.
pub fn sniff_image_mime(bytes: &[u8], hint: Option<&str>) -> Option<String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png".into());
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg".into());
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif".into());
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp".into());
    }
    if bytes.starts_with(b"BM") {
        return Some("image/bmp".into());
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" && (&bytes[8..12] == b"avif" || &bytes[8..12] == b"avis") {
        return Some("image/avif".into());
    }
    if let Ok(text) = std::str::from_utf8(&bytes[..bytes.len().min(512)]) {
        let trimmed = text.trim_start();
        if trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && trimmed.contains("<svg")) {
            return Some("image/svg+xml".into());
        }
    }
    hint.map(|h| h.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
        .filter(|h| h.starts_with("image/"))
}

/// Import image bytes fetched from Chromium (via CDP) as a regular vault image note, deduplicating by SHA-256.
/// Returns the note title (e.g. `some.jpeg`) so `@(image "some.jpeg")` works anywhere in Coqui afterward.
pub fn import_web_image_in(
    conn: &Connection,
    title_hint: &str,
    mime_hint: Option<&str>,
    source_url: &str,
    page_url: Option<&str>,
    bytes: &[u8],
    max: u64,
) -> Result<String, String> {
    let mime = sniff_image_mime(bytes, mime_hint)
        .ok_or_else(|| "fetched browser resource is not a recognized image".to_string())?;
    let (final_mime, final_bytes) = normalize_pasted_image(&mime, bytes, max)?;
    let hash = sha256_hex(&final_bytes);
    if let Some(title) = existing(conn, &hash, &final_bytes)? {
        return Ok(title);
    }
    let ext = ext_for_mime(&final_mime);
    let hint = if title_hint.trim().is_empty() {
        format!("browser-image.{ext}")
    } else {
        title_hint.trim().to_string()
    };
    let title = free_title(conn, &hint)?;
    let id = uuid::Uuid::new_v4().to_string();
    let now = jiff::Timestamp::now().to_string();
    conn.execute(
        "INSERT INTO notes (id, revision, title, content, content_type, created, modified, data, data_hash) VALUES (?1, 0, '', '', ?2, ?3, ?3, ?4, ?5)",
        rusqlite::params![id, final_mime, now, final_bytes, hash],
    )
    .map_err(|e| e.to_string())?;
    let extension = std::path::Path::new(&hint)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .filter(|e| !e.is_empty())
        .unwrap_or_else(|| ext.to_string());
    let mut fields = vec![
        FieldIn { name: CAPTURED_PATH.into(), text: source_url.to_string() },
        FieldIn { name: CAPTURED_URL.into(), text: source_url.to_string() },
    ];
    if let Some(page) = page_url.filter(|p| !p.trim().is_empty()) {
        fields.push(FieldIn { name: CAPTURED_PAGE_URL.into(), text: page.to_string() });
    }
    fields.extend(crate::image_meta::fields(&final_bytes).into_iter().map(|(name, text)| FieldIn { name, text }));
    let note = NoteIn {
        id: id.clone(),
        title: title.clone(),
        content: String::new(),
        content_type: final_mime,
        tags: vec![extension],
        fields,
    };
    if let Err(e) = write_note(conn, &note) {
        let _ = conn.execute("DELETE FROM notes WHERE id = ?1", [&id]);
        return Err(e);
    }
    Ok(title)
}

#[tauri::command(async)]
pub fn prepare_pasted_image(state: crate::session::VaultState, mime: String, bytes: Vec<u8>) -> Result<PreparedPastedImage, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    prepare_pasted_image_in(&session.conn, &mime, &bytes, MAX_IMAGE_BYTES)
}

#[tauri::command(async)]
pub fn prepare_clipboard_image(state: crate::session::VaultState) -> Result<Option<PreparedPastedImage>, String> {
    let Some(bytes) = read_clipboard_image_png()? else {
        return Ok(None);
    };
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    prepare_pasted_image_in(&session.conn, "image/png", &bytes, MAX_IMAGE_BYTES).map(Some)
}

#[tauri::command(async)]
pub fn commit_pasted_image(
    state: crate::session::VaultState,
    title: String,
    tags: Vec<String>,
    fields: Vec<FieldIn>,
    mime: String,
    bytes: Vec<u8>,
) -> Result<NoteOut, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    commit_pasted_image_in(&session.conn, &title, tags, fields, &mime, &bytes, MAX_IMAGE_BYTES)
}

/// Save a pasted clipboard image into the vault and return its note title.
#[tauri::command(async)]
pub fn import_pasted_image(state: crate::session::VaultState, mime: String, bytes: Vec<u8>) -> Result<String, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    import_pasted_image_in(&session.conn, &mime, &bytes, MAX_IMAGE_BYTES)
}

/// Read PNG image bytes directly from the macOS system pasteboard (`NSPasteboardTypePNG` or `NSPasteboardTypeTIFF`).
pub fn read_clipboard_image_png() -> Result<Option<Vec<u8>>, String> {
    let tmp_out = std::env::temp_dir().join(format!("coqui-cb-{}.png", uuid::Uuid::new_v4()));
    let tmp_str = tmp_out.to_string_lossy().into_owned();
    let script = r#"
ObjC.import("AppKit");
function run(argv) {
  const pb = $.NSPasteboard.generalPasteboard;
  let png = pb.dataForType($.NSPasteboardTypePNG);
  if (png.isNil()) {
    const tiff = pb.dataForType($.NSPasteboardTypeTIFF);
    if (!tiff.isNil()) {
      const rep = $.NSBitmapImageRep.imageRepWithData(tiff);
      if (!rep.isNil()) png = rep.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $({}));
    }
  }
  if (png.isNil()) return "NONE";
  return png.writeToFileAtomically(argv[0], true) ? "OK" : "ERR";
}
"#;
    let output = std::process::Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-e", script, "--", &tmp_str])
        .output();
    let res = match output {
        Ok(o) if o.status.success() => {
            let stdout = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if stdout == "OK" {
                let bytes = std::fs::read(&tmp_out).map_err(|e| format!("failed to read clipboard PNG: {e}"))?;
                Ok(Some(bytes))
            } else if stdout == "NONE" {
                Ok(None)
            } else {
                Err("failed to write clipboard image".to_string())
            }
        }
        Ok(o) => {
            let msg = String::from_utf8_lossy(&o.stderr).trim().to_string();
            Err(if msg.is_empty() { "failed to read macOS pasteboard".to_string() } else { msg })
        }
        Err(e) => Err(format!("could not run osascript for pasteboard: {e}")),
    };
    let _ = std::fs::remove_file(&tmp_out);
    res
}

/// Read an image directly from the macOS pasteboard, store it in the vault, and return its note title (or `None`).
#[tauri::command(async)]
pub fn import_clipboard_image(state: crate::session::VaultState) -> Result<Option<String>, String> {
    let Some(bytes) = read_clipboard_image_png()? else {
        return Ok(None);
    };
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    import_pasted_image_in(&session.conn, "image/png", &bytes, MAX_IMAGE_BYTES).map(Some)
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
        // its size, as CSS, reaches the page
        let sized = render_page(Some(&conn), "<image note=\"pic.png\" width=\"90%\"/>", crate::content_type::NOTE, Some("src"));
        assert!(sized.contains("style=\"width: 90%\""), "{sized}");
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
        let first = host("<view note=\"Inner\"/>");
        assert!(first.contains("alt=\"from the note\""), "{first}");
        set(&[("caption", "changed")]);
        let second = host("<view note=\"Inner\"/>");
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
        save(&conn, "out", "Outer", "<view note=\"Inner\"/>");
        let page = render_page(Some(&conn), "<view note=\"Inner\"/>", crate::content_type::NOTE, Some("out"));
        assert!(page.contains("data-import-note=\"in\""), "the button belongs to the note the tag is written in: {page}");
        let done = import_image_in(&conn, "in", 0, MAX_IMAGE_BYTES).unwrap();
        assert_eq!(done.content, "<image note=\"deep.png\"/>");
        assert_eq!(load_note(&conn, "out").unwrap().unwrap().content, "<view note=\"Inner\"/>");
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

    #[test]
    fn a_pasted_image_is_titled_under_the_day_it_was_pasted() {
        let at = jiff::civil::date(2027, 1, 2).at(14, 30, 12, 0).to_zoned(jiff::tz::TimeZone::UTC).unwrap();
        assert_eq!(pasted_title(&at, "png"), "Pasted/2027-01-02/14-30-12.png");
    }

    #[test]
    fn pasted_image_sets_clipboard_path_and_deduplicates() {
        let conn = crate::db::open_scratch().unwrap();
        let title = import_pasted_image_in(&conn, "image/png", PNG, MAX_IMAGE_BYTES).unwrap();
        assert!(title.starts_with("Pasted/") && title.ends_with(".png"), "{title}");
        let id = crate::note::find_note_id(&conn, &title).unwrap();
        let loaded = load_note(&conn, &id).unwrap().unwrap();
        assert_eq!(loaded.content_type, "image/png");
        assert!(loaded.tags.contains(&"png".to_string()));
        assert!(loaded.fields.iter().any(|f| f.name == CAPTURED_PATH && f.text == "clipboard"));

        let again = import_pasted_image_in(&conn, "image/png", PNG, MAX_IMAGE_BYTES).unwrap();
        assert_eq!(again, title);
    }

    #[test]
    fn a_large_image_is_kept_at_the_size_it_came_in() {
        // a 2560x1440 BMP (a 2K screenshot), every pixel one colour: what the model is given is the model's concern
        let (w, h) = (2560u32, 1440u32);
        let row = (w * 3).div_ceil(4) * 4;
        let size = 54 + row * h;
        let mut bmp = b"BM".to_vec();
        bmp.extend(size.to_le_bytes());
        bmp.extend([0u8; 4]);
        bmp.extend(54u32.to_le_bytes());
        bmp.extend(40u32.to_le_bytes());
        bmp.extend(w.to_le_bytes());
        bmp.extend(h.to_le_bytes());
        bmp.extend(1u16.to_le_bytes());
        bmp.extend(24u16.to_le_bytes());
        bmp.extend([0u8; 24]);
        bmp.resize(size as usize, 0x80);
        let conn = crate::db::open_scratch().unwrap();
        let title = import_pasted_image_in(&conn, "image/bmp", &bmp, MAX_IMAGE_BYTES).unwrap();
        let id = crate::note::find_note_id(&conn, &title).unwrap();
        let loaded = load_note(&conn, &id).unwrap().unwrap();
        let field = |name: &str| loaded.fields.iter().find(|f| f.name == name).map(|f| f.text.clone());
        assert_eq!((field("width").as_deref(), field("height").as_deref()), (Some("2560"), Some("1440")));
        let kept: Vec<u8> = conn.query_row("SELECT data FROM notes WHERE id = ?1", [&id], |r| r.get(0)).unwrap();
        assert_eq!(kept, bmp, "the bytes are kept as they came");
    }

    #[test]
    fn converts_tiff_to_png_via_sips() {
        if !std::path::Path::new("/usr/bin/sips").is_file() {
            return;
        }
        // Minimal 1x1 RGB little-endian TIFF (162 bytes)
        let tiff: Vec<u8> = vec![
            0x49, 0x49, 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00, 0x09, 0x00,
            0x00, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, // Width = 1
            0x01, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, // Length = 1
            0x02, 0x01, 0x03, 0x00, 0x03, 0x00, 0x00, 0x00, 0x7A, 0x00, 0x00, 0x00, // BitsPerSample @ 0x7A
            0x03, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, // Compression = 1
            0x06, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, // Photometric = 2 (RGB)
            0x11, 0x01, 0x04, 0x00, 0x01, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, // StripOffsets = 0x80
            0x15, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, // SamplesPerPixel = 3
            0x16, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, // RowsPerStrip = 1
            0x17, 0x01, 0x04, 0x00, 0x01, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, // StripByteCounts = 3
            0x00, 0x00, 0x00, 0x00, // Next IFD = 0
            0x08, 0x00, 0x08, 0x00, 0x08, 0x00, // BitsPerSample = 8,8,8 (@ 0x7A)
            0xFF, 0x00, 0x00, // 1 red pixel (@ 0x80)
        ];
        let conn = crate::db::open_scratch().unwrap();
        let title = import_pasted_image_in(&conn, "image/tiff", &tiff, MAX_IMAGE_BYTES).unwrap();
        let id = crate::note::find_note_id(&conn, &title).unwrap();
        let loaded = load_note(&conn, &id).unwrap().unwrap();
        assert_eq!(loaded.content_type, "image/png");
        let (_, bytes) = image_of(&conn, &id).unwrap().unwrap();
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn prepares_and_commits_pasted_image_with_edited_metadata() {
        let conn = crate::db::open_scratch().unwrap();
        const PNG: &[u8] = include_bytes!("../icons/32x32.png");
        let prep = prepare_pasted_image_in(&conn, "image/png", PNG, MAX_IMAGE_BYTES).unwrap();
        assert!(prep.title.starts_with("Pasted/") && prep.title.ends_with(".png"));
        assert!(prep.data_url.starts_with("data:image/png;base64,"));
        assert_eq!(prep.tags, vec!["png"]);
        assert!(prep.fields.iter().any(|f| f.name == CAPTURED_PATH && f.text == "clipboard"));
        assert!(prep.fields.iter().any(|f| f.name == "width" && f.text == "32"));
        assert!(prep.existing_title.is_none());

        // Not committed yet
        assert!(crate::note::find_note_id(&conn, &prep.title).is_err());

        let mut fields = prep.fields;
        fields.push(FieldIn { name: "source".into(), text: "news".into() });
        let saved = commit_pasted_image_in(
            &conn,
            "news-screenshots.png",
            vec!["png".into(), "clip".into()],
            fields,
            &prep.mime,
            &prep.bytes,
            MAX_IMAGE_BYTES,
        )
        .unwrap();
        assert_eq!(saved.title, "news-screenshots.png");
        assert!(saved.tags.contains(&"clip".to_string()));
        assert!(saved.fields.iter().any(|f| f.name == "source" && f.text == "news"));

        // Duplicate prepare now sees existing_title
        let prep2 = prepare_pasted_image_in(&conn, "image/png", PNG, MAX_IMAGE_BYTES).unwrap();
        assert_eq!(prep2.existing_title.as_deref(), Some("news-screenshots.png"));
    }
}

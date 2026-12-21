//! Notes as one HTML file, read without Coqui: a list of them beside the one that is open, all of them inside as JSON.
//!
//! A page can hold the text of other notes (a view, a query, a script), so leaving a note out of the list is not enough.
//! The pages are drawn from a copy of the vault, in memory, that has only the notes exported and the images they show: to
//! their scripts nothing else exists. Global scripts are made from notes that may be exported, in a vault with none.
//!
//! The page (`ui/html-export.js`) sets the math, code and charts of what is drawn here, and gives it back to be put in the
//! file. The scripts and styles of the file are from here, and its content policy lets no other script run and nothing load.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use base64::Engine;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Runtime};

use crate::content_type as types;

const READER: &str = include_str!("reader.js");
const STYLE: &str = include_str!("reader.css");

/// A note that may be exported.
#[derive(Serialize, Debug)]
pub struct Offered {
    id: String,
    title: String,
    /// `notes`, `feeds`, `locked`, `chats`, `repl` or `code`.
    group: &'static str,
    tags: Vec<String>,
    /// Whether it is exported unless the user says otherwise.
    ticked: bool,
    /// A locked note that was not drawn since it was saved has nothing to put in the file: it is opened first.
    undrawn: bool,
}

#[derive(Serialize, Debug)]
pub struct Page {
    id: String,
    title: String,
    html: String,
    /// A locked note goes as it is, not drawn.
    locked: bool,
}

/// What the page made of a drawn note.
#[derive(Deserialize)]
pub struct Made {
    id: String,
    html: String,
    text: String,
    /// The ids of the images it shows.
    #[serde(default)]
    images: Vec<String>,
}

#[derive(Serialize)]
pub struct Written {
    pub(crate) path: String,
    pub(crate) bytes: usize,
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

fn rows<T>(conn: &Connection, sql: &str, args: impl rusqlite::Params, read: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>) -> Result<Vec<T>, String> {
    conn.prepare(sql).map_err(err)?.query_map(args, read).map_err(err)?.collect::<Result<_, _>>().map_err(err)
}

/// The words of every note's permissions.
fn permissions(conn: &Connection) -> Result<HashMap<String, Vec<String>>, String> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    for (id, text) in rows(conn, "SELECT note_id, COALESCE(value_text, '') FROM note_field WHERE lower(trim(name)) = ?1", [crate::mcp::PERMISSIONS_FIELD], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let words = text.split(|c: char| c == ',' || c.is_whitespace()).filter(|w| !w.is_empty()).map(str::to_lowercase);
        out.entry(id).or_default().extend(words);
    }
    Ok(out)
}

/// A note that says so leaves the app by no way, this one too.
fn forbidden(words: Option<&Vec<String>>) -> bool {
    words.is_some_and(|w| w.iter().any(|w| w == "none" || w == "private"))
}

/// The notes a user wrote: not the app's own, nor those that have a part in how it works.
fn offered(conn: &Connection) -> Result<Vec<Offered>, String> {
    let words = permissions(conn)?;
    let mut fields: HashMap<String, Vec<String>> = HashMap::new();
    for (id, name) in rows(conn, "SELECT note_id, name FROM note_field", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        fields.entry(id).or_default().push(name);
    }
    let mut tags: HashMap<String, Vec<String>> = HashMap::new();
    for (id, tag) in rows(conn, "SELECT note_id, tag FROM note_tag ORDER BY tag", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        tags.entry(id).or_default().push(tag);
    }
    let notes = rows(conn, "SELECT id, title, content_type FROM notes ORDER BY lower(title), id", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
    let mut out = Vec::new();
    for (id, title, t) in notes {
        let said = words.get(&id);
        if crate::note::is_builtin_id(&id) || title.starts_with("@:/") || forbidden(said) {
            continue;
        }
        let names = fields.get(&id).map(Vec::as_slice).unwrap_or_default();
        let has = |name: &str| names.iter().any(|n| n.trim().eq_ignore_ascii_case(name));
        let group = match t.as_str() {
            types::LLM => "chats",
            types::REPL => "repl",
            types::ENCRYPTED => "locked",
            types::SCHEME | types::CSS => "code",
            types::NOTE | types::MARKDOWN | types::PLAIN | types::CALENDAR if has("coqui:origin") => "feeds",
            types::NOTE | types::MARKDOWN | types::PLAIN | types::CALENDAR => "notes",
            _ => continue, // templates, the sidebar's, and images, which go with the notes that show them
        };
        if matches!(group, "notes" | "code" | "feeds" | "locked") && names.iter().any(|n| crate::mcp::is_app_field(n) && !crate::mcp::is_about_the_note(n)) {
            continue;
        }
        let allowed = said.is_none_or(|w| w.is_empty() || w.iter().any(|w| w == "export" || w == "*"));
        let undrawn = group == "locked" && crate::locked::block(conn, &id).map_or(true, |b| b.exported(false).is_none());
        out.push(Offered { undrawn, ticked: group == "notes" && allowed, group, tags: tags.remove(&id).unwrap_or_default(), id, title });
    }
    Ok(out)
}

/// A vault in memory with these notes of `conn` and no other. An image's bytes are not in it.
fn copy_of(conn: &Connection, ids: &BTreeSet<String>) -> Result<Connection, String> {
    let copy = crate::db::open_scratch()?;
    copy.execute_batch("PRAGMA foreign_keys = OFF").map_err(err)?;
    let list = serde_json::to_string(ids).map_err(|e| e.to_string())?;
    const COLUMNS: &[(&str, &str, &str)] = &[
        ("notes", "id", "id, revision, title, content, content_type, created, modified"),
        ("note_tag", "note_id", "note_id, tag"),
        ("note_field", "note_id", "note_id, name, ord, value_type, value_text, value_num, value_bool, value_time_start, value_time_end, value_zone, value_wall_start, value_wall_end"),
        ("note_edge", "src_id", "src_id, dst_id, kind, ord, written"),
    ];
    for (table, key, columns) in COLUMNS {
        let count = columns.split(',').count();
        // an edge to a note that is not here would say its title
        let also = if *table == "note_edge" { " AND dst_id IN (SELECT value FROM json_each(?1))" } else { "" };
        let found = rows(conn, &format!("SELECT {columns} FROM {table} WHERE {key} IN (SELECT value FROM json_each(?1)){also}"), [&list], |r| {
            (0..count).map(|i| r.get::<_, rusqlite::types::Value>(i)).collect::<Result<Vec<_>, _>>()
        })?;
        let marks = vec!["?"; count].join(", ");
        let mut put = copy.prepare(&format!("INSERT INTO {table} ({columns}) VALUES ({marks})")).map_err(err)?;
        for row in found {
            put.execute(rusqlite::params_from_iter(row)).map_err(err)?;
        }
    }
    Ok(copy)
}

/// The global scripts of the notes that may be exported, whichever are.
fn global_scripts(conn: &Connection) -> Result<std::sync::Arc<crate::script::GlobalScripts>, String> {
    let words = permissions(conn)?;
    let ids = rows(conn, "SELECT DISTINCT note_id FROM note_field WHERE name = 'coqui:global-script-decl'", [], |r| r.get::<_, String>(0))?;
    let copy = copy_of(conn, &ids.into_iter().filter(|id| !forbidden(words.get(id))).collect())?;
    let vault = crate::note::ConnVault::new(&copy);
    Ok(crate::markup::Vault::global_scripts(&vault))
}

/// Of these, the ones that may be exported. One that may not is an error: the page offers none.
fn checked(conn: &Connection, ids: &[String]) -> Result<BTreeSet<String>, String> {
    let may: HashSet<String> = offered(conn)?.into_iter().map(|o| o.id).collect();
    let ids: BTreeSet<String> = ids.iter().cloned().collect();
    match ids.iter().find(|id| !may.contains(*id)) {
        Some(id) => Err(format!("a note that may not be exported was asked for ({id})")),
        None => Ok(ids),
    }
}

/// The address of something served by the app, in an attribute, as what it is: an image of the vault by its id, a file
/// that is not in the vault by its name alone (its folders are the user's own).
fn without_addresses(html: &str) -> String {
    let unescaped = |s: &str| percent_encoding::percent_decode_str(&s.replace("&amp;", "&")).decode_utf8_lossy().into_owned();
    let escaped = |s: &str| s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
    let opener = format!(" src=\"{}/", crate::media::BASE);
    let (mut out, mut rest) = (String::with_capacity(html.len()), html);
    while let Some(at) = rest.find(&opener) {
        out.push_str(&rest[..at]);
        rest = &rest[at + opener.len()..];
        let end = rest.find('"').unwrap_or(rest.len());
        let (address, after) = (&rest[..end], rest.get(end + 1..).unwrap_or(""));
        match address.split_once('/') {
            Some(("note", id)) => out.push_str(&format!(" data-image=\"{}\"", escaped(&unescaped(id)))),
            Some((_, path)) => {
                let path = unescaped(path);
                out.push_str(&format!(" data-file=\"{}\"", escaped(path.rsplit(['/', '\\']).next().unwrap_or(""))));
            }
            None => {}
        }
        rest = after;
    }
    out + rest
}

/// The pages of these notes, and of no more than these and the images they show.
fn pages(conn: &Connection, ids: &[String], safe_mode: bool) -> Result<Vec<Page>, String> {
    let wanted = checked(conn, ids)?;
    let words = permissions(conn)?;
    let images: HashMap<String, String> = rows(conn, "SELECT title, id FROM notes WHERE content_type LIKE 'image/%'", [], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?
        .into_iter()
        .filter(|(_, id)| !forbidden(words.get(id)))
        .collect();
    let global = if safe_mode { Default::default() } else { global_scripts(conn)? };
    let notes = rows(conn, "SELECT id, title, content, content_type FROM notes ORDER BY lower(title), id", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))?;
    let notes: Vec<_> = notes.into_iter().filter(|(id, ..)| wanted.contains(id)).collect();
    let mut here = wanted.clone();
    loop {
        let copy = copy_of(conn, &here)?;
        if safe_mode {
            crate::db::set_safe_mode(&copy)?;
        }
        let (mut out, mut shown) = (Vec::new(), BTreeSet::new());
        for (id, title, content, t) in &notes {
            if t == types::ENCRYPTED {
                out.push(Page { id: id.clone(), title: title.clone(), html: String::new(), locked: true });
                continue;
            }
            let (html, titles) = crate::note::page_and_titles(&copy, &global, content, t, id);
            shown.extend(titles.iter().filter_map(|title| images.get(title)).cloned());
            out.push(Page { id: id.clone(), title: title.clone(), html: without_addresses(&html), locked: false });
        }
        // an image a page asked for is put in, and the pages drawn again
        let before = here.len();
        here.extend(shown);
        if here.len() == before {
            return Ok(out);
        }
    }
}

/// Whether an image may be in a file that leaves the app.
pub fn may_show(conn: &Connection, id: &str) -> Result<bool, String> {
    Ok(!forbidden(permissions(conn)?.get(id)))
}

/// The page of a locked note that is open, drawn as if it and the images it shows were all there is.
pub fn page_alone(conn: &Connection, note: &crate::note::NoteOut, safe_mode: bool) -> Result<String, String> {
    let words = permissions(conn)?;
    let images: HashMap<String, String> = rows(conn, "SELECT title, id FROM notes WHERE content_type LIKE 'image/%'", [], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?
        .into_iter()
        .filter(|(_, id)| !forbidden(words.get(id)))
        .collect();
    let global = if safe_mode { Default::default() } else { global_scripts(conn)? };
    let mut here = BTreeSet::new();
    loop {
        let copy = copy_of(conn, &here)?;
        let fields = note.fields.iter().map(|f| crate::note::FieldIn { name: f.name.clone(), text: f.text.clone() }).collect();
        crate::note::write_note(&copy, &crate::note::NoteIn { id: note.id.clone(), title: note.title.clone(), content: note.content.clone(), content_type: note.content_type.clone(), tags: note.tags.clone(), fields })?;
        if safe_mode {
            crate::db::set_safe_mode(&copy)?;
        }
        let (html, titles) = crate::note::page_and_titles(&copy, &global, &note.content, &note.content_type, &note.id);
        let before = here.len();
        here.extend(titles.iter().filter_map(|title| images.get(title)).cloned());
        if here.len() == before {
            return Ok(without_addresses(&html));
        }
    }
}

/// JSON that can stand in a `<script>`: nothing in it can end one.
fn in_script(value: &Value) -> String {
    value.to_string().replace('<', "\\u003c")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The file. `code_style` is the colours of code.
fn document(conn: &Connection, title: &str, made: Vec<Made>, source: bool, code_style: &str) -> Result<String, String> {
    let ids: Vec<String> = made.iter().map(|m| m.id.clone()).collect();
    let here = checked(conn, &ids)?;
    let words = permissions(conn)?;
    let mut images = Map::new();
    let mut notes = Vec::new();
    let links = rows(conn, "SELECT DISTINCT dst_id, src_id FROM note_edge WHERE dst_id IS NOT NULL AND dst_id <> src_id", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for m in made {
        let note = crate::note::load_note(conn, &m.id)?.ok_or("a note is gone since it was drawn")?;
        let (created, modified): (String, String) = conn.query_row("SELECT created, modified FROM notes WHERE id = ?1", [&m.id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(err)?;
        let back: Vec<&String> = links.iter().filter(|(to, from)| *to == m.id && here.contains(from)).map(|(_, from)| from).collect();
        let mut entry = json!({ "id": m.id, "title": note.title, "tags": note.tags, "created": created, "modified": modified, "html": m.html, "text": m.text, "back": back });
        if note.lock.is_some() {
            // as it is in the vault, for the password it has there. Nothing the page sent of it is put in
            let block = crate::locked::block(conn, &m.id)?.exported(source);
            entry["lock"] = block.ok_or_else(|| format!("\"{}\" has not been drawn since it was saved: open it, then export", note.title))?;
            entry["html"] = "".into();
            entry["text"] = "".into();
            notes.push(entry);
            continue;
        }
        if source {
            entry["source"] = note.content.into();
        }
        notes.push(entry);
        for id in m.images {
            if images.contains_key(&id) || forbidden(words.get(&id)) {
                continue;
            }
            let found: Option<(String, Vec<u8>)> = conn.query_row("SELECT content_type, data FROM notes WHERE id = ?1 AND data IS NOT NULL", [&id], |r| Ok((r.get(0)?, r.get(1)?))).ok();
            if let Some((t, data)) = found.filter(|(t, _)| types::is_media(t)) {
                images.insert(id, format!("data:{t};base64,{}", base64::engine::general_purpose::STANDARD.encode(data)).into());
            }
        }
    }
    let hash = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(READER));
    let policy = format!("default-src 'none'; script-src 'sha256-{hash}'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'");
    let made_at = jiff::Zoned::now().strftime("%Y-%m-%d").to_string();
    let title_text = escape(title);
    // a style can be ended only by `</`, which no style needs
    let code_style = code_style.replace('<', "");
    Ok(format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta http-equiv=\"Content-Security-Policy\" content=\"{policy}\">\n<meta name=\"referrer\" content=\"no-referrer\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"generator\" content=\"Coqui\">\n<title>{title_text}</title>\n<style>{STYLE}\n{code_style}</style>\n</head>\n<body>\n<nav id=\"list\"><h1><a href=\"#\">{title_text}</a></h1><input id=\"find\" type=\"search\" placeholder=\"Search\" aria-label=\"Search\"><select id=\"tag\" aria-label=\"Tag\"></select><ol id=\"notes\"></ol><footer>Exported {made_at}</footer></nav>\n<main id=\"note\" tabindex=\"-1\"><noscript>This file needs JavaScript to show its notes.</noscript></main>\n<script type=\"application/json\" id=\"images\">{}</script>\n<script type=\"application/json\" id=\"data\">{}</script>\n<script>{READER}</script>\n</body>\n</html>\n",
        in_script(&Value::Object(images)),
        in_script(&Value::Array(notes)),
    ))
}

/// A file name for `title`, with `ext`: what no system allows in a name is a `-`, and an empty one is `notes`.
pub(crate) fn file_name(title: &str, ext: &str) -> String {
    let name: String = title.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '-' } else { c }).take(80).collect();
    let name = name.trim_matches(['.', ' ']);
    format!("{}.{ext}", if name.is_empty() { "notes" } else { name })
}

/// Write the file whole, or leave what was there: it is private, so only its owner may read it.
pub(crate) fn write(path: &Path, text: impl AsRef<[u8]>) -> Result<(), String> {
    let text = text.as_ref();
    use std::io::Write;
    let name = path.file_name().ok_or("that is not the name of a file")?.to_string_lossy();
    let part = path.with_file_name(format!(".{name}.{}", uuid::Uuid::new_v4().simple()));
    let done = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&part)?;
        file.write_all(text)?;
        file.sync_all()?;
        std::fs::rename(&part, path)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done.map_err(|e| format!("could not write {}: {e}", path.display()))
}

/// The notes that may be exported.
#[tauri::command(async)]
pub fn export_list(state: crate::session::VaultState) -> Result<Vec<Offered>, String> {
    let guard = crate::vault::hold(&state.session);
    offered(&guard.as_ref().ok_or_else(crate::note::no_vault)?.conn)
}

/// The notes, drawn. The vault is held meanwhile, and the scripts run in workers that have run nothing of it.
#[tauri::command]
pub async fn export_pages(state: crate::session::VaultState, ids: Vec<String>) -> Result<Vec<Page>, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = crate::vault::hold(&session);
        let session = guard.as_ref().ok_or_else(crate::note::no_vault)?;
        crate::script::forget_vault();
        let drawn = pages(&session.conn, &ids, session.safe_mode);
        crate::script::forget_vault();
        drawn
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Ask where, and write the file there. The place is asked for here, so that nothing in the page can choose it.
#[tauri::command]
pub async fn export_html<R: Runtime>(app: AppHandle<R>, state: crate::session::VaultState, title: String, pages: Vec<Made>, source: bool, code_style: String) -> Result<Option<Written>, String> {
    use tauri_plugin_dialog::DialogExt;
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let text = {
            let guard = crate::vault::hold(&session);
            document(&guard.as_ref().ok_or_else(crate::note::no_vault)?.conn, &title, pages, source, &code_style)?
        };
        let name = file_name(&title, "html");
        let Some(to) = app.dialog().file().set_title("Export as HTML").add_filter("HTML", &["html"]).set_file_name(name).blocking_save_file() else {
            return Ok(None);
        };
        let path = to.into_path().map_err(|e| e.to_string())?;
        write(&path, &text)?;
        Ok(Some(Written { path: path.to_string_lossy().into(), bytes: text.len() }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::{write_note, FieldIn, NoteIn};

    const CANARY: &str = "CANARY-7f3a";

    fn put(conn: &Connection, title: &str, t: &str, content: &str, tags: &[&str], fields: &[(&str, &str)]) {
        let fields = fields.iter().map(|(n, v)| FieldIn { name: n.to_string(), text: v.to_string() }).collect();
        write_note(conn, &NoteIn { id: title.into(), title: title.into(), content: content.into(), content_type: t.into(), tags: tags.iter().map(|t| t.to_string()).collect(), fields }).unwrap();
    }

    fn vault() -> Connection {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        conn
    }

    fn image(conn: &Connection, title: &str) {
        conn.execute("INSERT INTO notes (id, title, content_type, created, modified, data) VALUES (?1, ?1, 'image/png', '', '', x'89504e47')", [title]).unwrap();
    }

    fn html(conn: &Connection, ids: &[&str]) -> String {
        pages(conn, &ids.iter().map(|s| s.to_string()).collect::<Vec<_>>(), false).unwrap().into_iter().map(|p| p.html).collect()
    }

    #[test]
    fn only_what_the_user_wrote_is_offered() {
        let conn = vault();
        put(&conn, "Mine", types::NOTE, "x", &["a"], &[("coqui:captured-path", "/a.pdf")]);
        put(&conn, "Md", types::MARKDOWN, "x", &[], &[]);
        put(&conn, "Talk", types::LLM, "x", &[], &[]);
        put(&conn, "Log", types::REPL, "x", &[], &[]);
        put(&conn, "Code", types::SCHEME, "1", &[], &[]);
        put(&conn, "Item", types::PLAIN, "x", &[], &[("coqui:origin", "\\web:example.org")]);
        put(&conn, "Shared", types::NOTE, "x", &[], &[("coqui:permissions", "mcp")]);
        put(&conn, "Out", types::NOTE, "x", &[], &[("coqui:permissions", "mcp, Export")]);
        put(&conn, "Never", types::NOTE, "x", &[], &[("coqui:permissions", "export none")]);
        put(&conn, "Made", types::TEMPLATE, "x", &[], &[]);
        put(&conn, "Global", types::SCHEME, "1", &[], &[("coqui:global-script-decl", "true")]);
        put(&conn, "@:/mine", types::NOTE, "x", &[], &[]);
        image(&conn, "pic.png");
        let found: Vec<_> = offered(&conn).unwrap().into_iter().map(|o| (o.title, o.group, o.ticked)).collect();
        let want = [("Code", "code", false), ("Item", "feeds", false), ("Log", "repl", false), ("Md", "notes", true), ("Mine", "notes", true), ("Out", "notes", true), ("Shared", "notes", false), ("Talk", "chats", false)];
        assert_eq!(found, want.map(|(t, g, k)| (t.to_string(), g, k)));
        for id in ["Never", "Global", "@:/mine", "pic.png", "nobody", "builtin:template-chat"] {
            assert!(pages(&conn, &[id.to_string()], false).is_err(), "{id}");
        }
    }

    /// Every way a page has of showing another note, at a note that is not exported.
    #[test]
    fn nothing_of_a_note_left_out_is_in_the_pages() {
        let conn = vault();
        put(&conn, "Secret", types::NOTE, CANARY, &["hush"], &[("pass", CANARY)]);
        put(&conn, CANARY, types::NOTE, "its title is the secret; <link to=\"Open\"/>", &["shown"], &[]);
        put(
            &conn,
            "Open",
            types::NOTE,
            "{{Secret}} {{Secret::pass}}\n\n<view note=\"Secret\"/>\n\n<view note=\"Secret\" field=\"pass\"/>\n\n@(note-field \"Secret\" 'pass)\n\n@(note \"Secret\")\n\n<script>(note-field \"Secret\" 'content)</script>\n\n<script>(map note-title (select-notes))</script>\n\n<script>(note-backlinks)</script>\n\n<script>(note-tags \"Secret\")</script>\n\n@(backlinks)\n\n<backlinks/>\n\n{{shown}}",
            &["shown"],
            &[],
        );
        let seen = crate::note::render_page(Some(&conn), &crate::note::load_note(&conn, "Open").unwrap().unwrap().content, types::NOTE, Some("Open"));
        assert!(seen.matches(CANARY).count() > 4, "the app itself shows it: {seen}");
        let out = html(&conn, &["Open"]);
        assert!(!out.contains(CANARY), "{out}");
        let made = vec![Made { id: "Open".into(), html: out, text: String::new(), images: vec!["Secret".into()] }];
        assert!(!document(&conn, "T", made, true, "").unwrap().contains(CANARY));
        // with both, each shows the other
        assert!(html(&conn, &["Open", "Secret"]).contains(CANARY));
    }

    #[test]
    fn global_scripts_are_there_but_not_those_of_a_note_that_never_leaves() {
        let conn = vault();
        put(&conn, "G", types::SCHEME, "(def greeting \"hi there\")", &[], &[("coqui:global-script-decl", "true")]);
        put(&conn, "H", types::SCHEME, &format!("(def hidden \"{CANARY}\")"), &[], &[("coqui:global-script-decl", "true"), ("coqui:permissions", "none")]);
        put(&conn, "A", types::NOTE, "<script>greeting</script>\n\n<script>hidden</script>", &[], &[]);
        let out = html(&conn, &["A"]);
        assert!(out.contains("hi there") && !out.contains(CANARY), "{out}");
    }

    #[test]
    fn an_image_goes_with_a_note_that_shows_it() {
        let conn = vault();
        for title in ["a.png", "b.png", "c.png"] {
            image(&conn, title);
        }
        conn.execute("INSERT INTO note_field (note_id, name, ord, value_type, value_text) VALUES ('c.png', 'coqui:permissions', 0, 'text', 'none')", []).unwrap();
        let folder = std::env::temp_dir().join(format!("coqui hidden folder {}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("z.png"), "png").unwrap();
        let text = format!("<image note=\"a.png\"/> <image note=\"c.png\"/> @(image \"a.png\") <image path=\"{}\"/>", folder.join("z.png").display());
        put(&conn, "A", types::NOTE, &text, &[], &[]);
        let out = html(&conn, &["A"]);
        assert!(out.contains("data-image=\"a.png\"") && !out.contains("b.png") && !out.contains("data-image=\"c.png\"") && !out.contains("media://"), "{out}");
        assert!(out.contains("data-file=\"z.png\"") && !out.contains("hidden"), "{out}");
        std::fs::remove_dir_all(&folder).unwrap();
        let made = vec![Made { id: "A".into(), html: out, text: String::new(), images: vec!["a.png".into(), "c.png".into(), "A".into()] }];
        let file = document(&conn, "T", made, false, "").unwrap();
        assert_eq!(file.matches("data:image/png;base64,iVBORw==").count(), 1);
    }

    #[test]
    fn no_text_ends_the_script_it_is_in() {
        let conn = vault();
        let bad = "</script><script>alert(1)</script><!--<script>";
        put(&conn, "A", types::NOTE, bad, &["</script>"], &[]);
        let made = vec![Made { id: "A".into(), html: bad.into(), text: bad.into(), images: vec![] }];
        let file = document(&conn, "<b>\"T", made, true, "</style><script>x").unwrap();
        assert_eq!((file.matches("</script>").count(), file.matches("<script").count(), file.matches("</style>").count(), file.matches("<!--").count()), (3, 3, 1, 0));
        assert!(file.contains("<title>&lt;b&gt;&quot;T</title>"));
        let start = file.find("id=\"data\">").unwrap() + 10;
        let data: Value = serde_json::from_str(&file[start..start + file[start..].find("</script>").unwrap()]).unwrap();
        assert_eq!((&data[0]["source"], &data[0]["html"], &data[0]["tags"]), (&json!(bad), &json!(bad), &json!(["</script>"])));
        // the policy's hash is of the script as it stands in the file
        let script = &file[file.rfind("<script>").unwrap() + 8..file.rfind("</script>").unwrap()];
        assert!(file.contains(&base64::engine::general_purpose::STANDARD.encode(Sha256::digest(script))));
    }

    #[test]
    fn the_source_is_there_only_if_asked_for_and_links_back_only_from_what_is_there() {
        let conn = vault();
        put(&conn, "A", types::NOTE, "<!-- hush --> text", &[], &[]);
        put(&conn, "B", types::NOTE, "[[A]]", &[], &[]);
        put(&conn, "C", types::NOTE, "[[A]]", &[], &[]);
        let made = || ["A", "B"].map(|id| Made { id: id.into(), html: String::new(), text: String::new(), images: vec![] }).into();
        let plain = document(&conn, "T", made(), false, "").unwrap();
        assert!(!plain.contains("hush") && plain.contains("\"back\":[\"B\"]"));
        assert!(document(&conn, "T", made(), true, "").unwrap().contains("hush"));
    }

    #[test]
    fn a_file_is_written_whole_and_nothing_is_left_of_one_that_fails() {
        let dir = std::env::temp_dir().join(format!("coqui-html-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let to = dir.join("n.html");
        std::fs::write(&to, "old").unwrap();
        write(&to, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "new");
        std::fs::create_dir(dir.join("d")).unwrap();
        std::fs::write(dir.join("d/x"), "").unwrap();
        assert!(write(&dir.join("d"), "x").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_locked_note_goes_as_it_is_in_the_vault() {
        let conn = vault();
        put(&conn, "Diary", types::NOTE, CANARY, &[], &[]);
        put(&conn, "Shows", types::NOTE, "{{Diary}} [[Diary]]", &[], &[]);
        let key = crate::locked::test_lock(&conn, "Diary", "correct horse");
        let of = |id: &str| offered(&conn).unwrap().into_iter().find(|o| o.id == id).unwrap();
        assert!((of("Diary").group, of("Diary").ticked, of("Diary").undrawn) == ("locked", false, true));
        let ids = ["Diary".to_string(), "Shows".to_string()];
        let drawn = pages(&conn, &ids, false).unwrap();
        assert!(drawn.iter().find(|p| p.id == "Diary").unwrap().locked);
        assert!(drawn.iter().any(|p| p.html.contains("Locked note")));
        // whatever the page sends of it, only what is in the vault is put in
        let made = || ids.iter().map(|id| Made { id: id.clone(), html: "<p>sent</p>".into(), text: "sent".into(), images: vec![] }).collect::<Vec<_>>();
        assert!(document(&conn, "x", made(), true, "").unwrap_err().contains("has not been drawn"));
        crate::locked::test_keep(&conn, "Diary", &key, &format!("<p>{CANARY} drawn</p>"));
        assert!(!of("Diary").undrawn);
        let file = document(&conn, "x", made(), false, "").unwrap();
        assert!(!file.contains(CANARY) && file.matches("<p>sent</p>").count() + file.matches("\\u003cp>sent").count() == 1, "{file}");
        assert!(file.contains("\"page\":{") && !file.contains("\"source\":{"));
        assert!(document(&conn, "x", made(), true, "").unwrap().contains("\"source\":{"));
        // a note that never leaves does not, locked either
        conn.execute("INSERT INTO note_field (note_id, name, ord, value_type, value_text) VALUES ('Diary', 'coqui:permissions', 0, 'text', 'none')", []).unwrap();
        assert!(pages(&conn, &ids, false).is_err());
    }

    /// A file to look at: `EXPORT_TO=x.html cargo test an_exported_file -- --ignored`.
    #[test]
    #[ignore]
    fn an_exported_file() {
        let Ok(to) = std::env::var("EXPORT_TO") else { return };
        let conn = vault();
        image(&conn, "pic.png");
        conn.execute("UPDATE notes SET data = ?1 WHERE id = 'pic.png'", [include_bytes!("../../icons/32x32.png").to_vec()]).unwrap();
        put(&conn, "Alpha & <b>", types::NOTE, "# Head\n\nSee [[Beta]]. [[Nobody]] <image note=\"pic.png\"/>\n\n* [ ] task\n* [x] done\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```scheme\n(define x 1)\n```\n\n<callout title=\"T\">text</callout>\n", &["one", "two"], &[]);
        put(&conn, "Beta", types::MARKDOWN, "**bold** `code`", &["one"], &[]);
        put(&conn, "Diary", types::NOTE, "secret", &["one"], &[]);
        put(&conn, "Diary 2", types::NOTE, "secret", &["one"], &[]);
        put(&conn, "Other lock", types::NOTE, "secret", &[], &[]);
        for (id, password) in [("Diary", "correct horsé"), ("Diary 2", "correct horsé"), ("Other lock", "something else")] {
            let key = crate::locked::test_lock(&conn, id, password);
            crate::locked::test_keep(&conn, id, &key, "<h2>Secret</h2><p>See <a data-target=\"Beta\">Beta</a> and <a data-target=\"Gone\">Gone</a> <img data-image=\"pic.png\" alt=\"P\"><img src=\"x\" onerror=\"document.title='ran'\"></p>");
        }
        let ids: Vec<String> = offered(&conn).unwrap().into_iter().filter(|o| o.ticked || o.group == "locked").map(|o| o.id).collect();
        let hostile = "<img src=\"https://example.org/track.png\" onerror=\"document.title='ran'\"><script>document.title='ran'</script><a id=\"js\" href=\"javascript:document.title='ran'\">js</a>";
        let made = pages(&conn, &ids, false).unwrap().into_iter().map(|p| {
            // what the page makes of it, and what it would never let by: the file's own policy must stop that too
            let html = p.html.replace("data-target=\"Beta\" href=\"#\"", "href=\"#/Beta\"");
            let html = if p.id == "Beta" { html } else { format!("{html}{hostile}") };
            Made { id: p.id, html, text: "words".into(), images: vec!["pic.png".into()] }
        });
        let file = document(&conn, "My <notes>", made.collect(), true, "").unwrap();
        std::fs::write(to, file).unwrap();
    }
}

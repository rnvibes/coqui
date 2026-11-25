//! Takes every note out of a Coqui vault, with its file and its passphrase and nothing else: `coqui-export VAULT FOLDER`.
//!
//! It shares no code with the app, so that nothing that breaks the app breaks this. The vault is only read. FOLDER, which
//! must not exist, gets:
//!
//! - `vault.json`: every row of every table, as it is (bytes as `{"hex": ...}`): all there is in the vault;
//! - `notes/`: each note's text, or its bytes, as a file named by its title;
//! - `index.json`: each note's title, type, times, tags, fields and file.
//!
//! What it writes is not encrypted. What cannot be read is named and passed over, and the exit status is then 1.

use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Map, Value};

/// How vaults have been encrypted, newest first. They do not say which themselves, so each is tried. Never take one out.
const CIPHERS: &[&[(&str, &str)]] = &[&[
    ("cipher_page_size", "4096"),
    ("kdf_iter", "256000"),
    ("cipher_hmac_algorithm", "HMAC_SHA512"),
    ("cipher_kdf_algorithm", "PBKDF2_HMAC_SHA512"),
    ("cipher_use_hmac", "ON"),
    ("cipher_plaintext_header_size", "0"),
]];

fn pragma(conn: &Connection, name: &str, value: &str) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare(&format!("PRAGMA {name} = {value}"))?;
    let mut rows = stmt.query([])?;
    while rows.next()?.is_some() {}
    Ok(())
}

fn open(vault: &Path, passphrase: &str) -> Result<Connection, String> {
    if !vault.is_file() {
        return Err(format!("there is no file at {}", vault.display()));
    }
    for cipher in CIPHERS {
        let conn = Connection::open_with_flags(vault, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| e.to_string())?;
        let opened = (|| {
            conn.pragma_update(None, "key", passphrase)?;
            for (name, value) in *cipher {
                pragma(&conn, name, value)?;
            }
            conn.pragma_update(None, "temp_store", "MEMORY")?;
            conn.query_row("SELECT count(*) FROM sqlite_master WHERE name = 'notes'", [], |r| r.get::<_, i64>(0))
        })();
        match opened {
            Ok(1..) => return Ok(conn),
            Err(e) if e.sqlite_error_code() != Some(rusqlite::ErrorCode::NotADatabase) => return Err(format!("could not read the vault: {e}")),
            _ => {}
        }
    }
    Err("could not unlock: the passphrase is wrong, or the file is not a vault or is damaged at its start".into())
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn plain(value: ValueRef) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(n) => n.into(),
        ValueRef::Real(x) => x.into(),
        ValueRef::Text(t) => match std::str::from_utf8(t) {
            Ok(t) => t.into(),
            Err(_) => hex(t),
        },
        ValueRef::Blob(b) => hex(b),
    }
}

fn hex(bytes: &[u8]) -> Value {
    json!({ "hex": bytes.iter().map(|b| format!("{b:02x}")).collect::<String>() })
}

/// The bytes of a value, text or not.
fn bytes(value: &Value) -> Vec<u8> {
    match value {
        Value::String(t) => t.as_bytes().to_vec(),
        Value::Object(o) => {
            let h = o["hex"].as_str().unwrap_or("");
            (0..h.len() / 2).filter_map(|i| u8::from_str_radix(&h[2 * i..2 * i + 2], 16).ok()).collect()
        }
        _ => vec![],
    }
}

fn row_of(row: &rusqlite::Row, names: &[String]) -> rusqlite::Result<Map<String, Value>> {
    names.iter().enumerate().map(|(i, n)| Ok((n.clone(), plain(row.get_ref(i)?)))).collect()
}

fn select(conn: &Connection, sql: &str, id: Option<i64>) -> rusqlite::Result<Vec<Map<String, Value>>> {
    let mut stmt = conn.prepare(sql)?;
    let names: Vec<String> = stmt.column_names().iter().map(|n| n.to_string()).collect();
    let rows = stmt.query_map(rusqlite::params_from_iter(id), |r| row_of(r, &names))?;
    rows.collect()
}

/// The rows of one table. If it is damaged, each row is asked for by its number, and those that cannot be read passed over.
/// SQLCipher reads nothing more on a connection that met a damaged page, so `reopen` gives another.
fn table(conn: &mut Connection, reopen: &dyn Fn() -> Result<Connection, String>, name: &str, wrong: &mut Vec<String>) -> Result<Vec<Map<String, Value>>, String> {
    let table = quoted(name);
    let first = match select(conn, &format!("SELECT * FROM {table}"), None) {
        Ok(rows) => return Ok(rows),
        Err(e) => e,
    };
    wrong.push(format!("{name}: {first}; it was read row by row"));
    // the last number there is, as each end and each index of the table tells it
    let mut last = 0;
    for sql in [format!("SELECT max(rowid) FROM {table}"), format!("SELECT rowid FROM {table}"), format!("SELECT rowid FROM {table} ORDER BY rowid")] {
        *conn = reopen()?;
        let Ok(mut stmt) = conn.prepare(&sql) else { continue };
        let Ok(mut rows) = stmt.query([]) else { continue };
        while let Ok(Some(row)) = rows.next() {
            last = last.max(row.get(0).unwrap_or(0));
        }
    }
    *conn = reopen()?;
    let (mut kept, mut lost) = (Vec::new(), 0);
    for id in 1..=last {
        match select(conn, &format!("SELECT * FROM {table} WHERE rowid = ?1"), Some(id)) {
            Ok(rows) => kept.extend(rows),
            Err(_) => {
                lost += 1;
                *conn = reopen()?;
            }
        }
    }
    wrong.push(format!("{name}: {} rows were read, and up to {lost} could not be", kept.len()));
    Ok(kept)
}

fn ending(content_type: &str) -> &'static str {
    match content_type {
        "text/plain" => "txt",
        "text/markdown" => "md",
        "text/x-scheme" | "vnd.note-system" => "scm",
        "text/css" => "css",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/avif" => "avif",
        "image/bmp" => "bmp",
        "image/svg+xml" => "svg",
        t if t.starts_with("image/") => "img",
        _ => "rana",
    }
}

/// A title as the name of a file: nothing that leaves the folder, and never the same as another, whatever their case.
fn file_name(title: &str, ending: &str, used: &mut HashSet<String>) -> String {
    let mut base = String::new();
    for c in title.trim().chars() {
        let c = if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c };
        if base.len() + c.len_utf8() > 150 {
            break;
        }
        base.push(c);
    }
    let base = base.trim_matches(|c: char| c == '.' || c == ' ');
    let base = if base.is_empty() { "untitled" } else { base };
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("{base}.{ending}") } else { format!("{base} ({n}).{ending}") };
        // the folder may take names that differ only in case, or in how an accent is written, for one
        if used.insert(name.to_lowercase()) {
            return name;
        }
        n += 1;
    }
}

/// A file that was not there, that only its owner may read.
fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn new_folder(path: &Path) -> std::io::Result<()> {
    #[allow(unused_mut)]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// How many notes were written, and what went wrong.
fn export(vault: &Path, passphrase: &str, folder: &Path) -> Result<(usize, Vec<String>), String> {
    let mut conn = open(vault, passphrase)?;
    let reopen = || open(vault, passphrase);
    let err = |e: std::io::Error| e.to_string();
    let mut wrong = Vec::new();
    // one moment of the vault, even while Coqui has it open
    conn.execute_batch("BEGIN").map_err(|e| e.to_string())?;
    let names: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name")
        .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
        .map_err(|e| e.to_string())?;
    let mut tables = Map::new();
    for name in names {
        let rows = table(&mut conn, &reopen, &name, &mut wrong)?;
        tables.insert(name, Value::Array(rows.into_iter().map(Value::Object).collect()));
    }

    new_folder(folder).map_err(|e| format!("could not make {}: {e}", folder.display()))?;
    write(&folder.join("vault.json"), &serde_json::to_vec_pretty(&tables).map_err(|e| e.to_string())?).map_err(err)?;
    let notes = folder.join("notes");
    new_folder(&notes).map_err(err)?;
    let rows = |name: &str| tables.get(name).and_then(Value::as_array).cloned().unwrap_or_default();
    let (tags, fields) = (rows("note_tag"), rows("note_field"));
    let (mut used, mut index) = (HashSet::new(), Vec::new());
    for note in rows("notes") {
        let text = |key: &str| note.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        let data = note.get("data").filter(|d| !d.is_null());
        let body = bytes(data.or(note.get("content")).unwrap_or(&Value::Null));
        let name = file_name(&text("title"), ending(&text("content_type")), &mut used);
        let file = match write(&notes.join(&name), &body) {
            Ok(()) => Value::String(format!("notes/{name}")),
            Err(e) => {
                wrong.push(format!("the note \"{}\" has no file ({e}); it is in vault.json", text("title")));
                Value::Null
            }
        };
        let of = |list: &[Value]| -> Vec<Value> { list.iter().filter(|r| r["note_id"] == note["id"]).cloned().collect() };
        index.push(json!({
            "id": note["id"], "title": note["title"], "content_type": note["content_type"], "created": note["created"], "modified": note["modified"], "file": file,
            "tags": of(&tags).iter().map(|t| t["tag"].clone()).collect::<Vec<_>>(),
            "fields": of(&fields).iter().map(|f| json!({ "name": f["name"], "value": f["value_text"], "type": f["value_type"] })).collect::<Vec<_>>(),
        }));
    }
    write(&folder.join("index.json"), &serde_json::to_vec_pretty(&index).map_err(|e| e.to_string())?).map_err(err)?;
    Ok((index.len(), wrong))
}

/// The passphrase, as typed and not shown, or the first line of what is piped in.
fn passphrase() -> Result<String, String> {
    let stdin = std::io::stdin();
    let typed = stdin.is_terminal();
    let echo = |how: &str| typed && Command::new("stty").arg(how).status().is_ok_and(|s| s.success());
    if typed {
        eprint!("Passphrase: ");
    }
    if typed && !echo("-echo") {
        eprintln!("(it will be seen as you type it)");
    }
    let mut line = String::new();
    let read = stdin.lock().read_line(&mut line);
    if typed {
        echo("echo");
        eprintln!();
    }
    read.map_err(|e| e.to_string())?;
    Ok(line.trim_end_matches(['\n', '\r']).to_string())
}

fn main() -> ExitCode {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [vault, folder] = args.as_slice() else {
        eprintln!("usage: coqui-export VAULT FOLDER\n\nWrites every note of VAULT into FOLDER, a new folder, NOT encrypted. The vault is only read.");
        return ExitCode::from(2);
    };
    if folder.exists() {
        eprintln!("{} is there already", folder.display());
        return ExitCode::from(2);
    }
    match passphrase().and_then(|p| export(vault, &p, folder)) {
        Ok((notes, wrong)) => {
            println!("{notes} notes written to {}, not encrypted", folder.display());
            for w in &wrong {
                eprintln!("{w}");
            }
            ExitCode::from(u8::from(!wrong.is_empty()))
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASS: &str = "fixture passphrase é";

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("fixtures/{name}.vault.db"))
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("coqui-export-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn every_vault_ever_made_comes_out_and_is_not_changed() {
        for name in ["first", "before-formats"] {
            let dir = folder(name);
            fs::create_dir(&dir).unwrap();
            let (vault, out) = (dir.join("v.vault.db"), dir.join("out"));
            fs::copy(fixture(name), &vault).unwrap();
            let (_, wrong) = export(&vault, PASS, &out).unwrap();
            assert!(wrong.is_empty(), "{wrong:?}");
            assert!(fs::read(&vault).unwrap() == fs::read(fixture(name)).unwrap());
            assert_eq!(fs::read_to_string(out.join("notes/Soup _ crème.rana")).unwrap(), "Serves **2**. é 漢\n");
            let index: Value = serde_json::from_slice(&fs::read(out.join("index.json")).unwrap()).unwrap();
            let soup = index.as_array().unwrap().iter().find(|n| n["id"] == "soup").unwrap();
            assert_eq!((&soup["tags"], &soup["fields"]), (&json!(["food"]), &json!([{ "name": "minutes", "value": "20", "type": "number" }])));
            if name != "first" {
                assert_eq!(fs::read(out.join("notes/Pic.png")).unwrap(), b"\x89PNG\x00\x01\xff");
            }
            assert!(export(&vault, PASS, &out).is_err(), "nothing is written over");
            fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn a_wrong_passphrase_and_a_missing_vault_write_nothing() {
        let out = folder("wrong");
        assert!(export(&fixture("first"), "wrong", &out).unwrap_err().contains("could not unlock"));
        assert!(export(Path::new("/nowhere/v.db"), PASS, &out).unwrap_err().contains("no file"));
        assert!(!out.exists());
    }

    #[test]
    fn a_vault_in_use_comes_out_with_what_is_only_in_its_log() {
        let dir = folder("wal");
        fs::create_dir(&dir).unwrap();
        let vault = dir.join("v.vault.db");
        fs::copy(fixture("before-formats"), &vault).unwrap();
        let conn = Connection::open(&vault).unwrap();
        conn.pragma_update(None, "key", PASS).unwrap();
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        conn.execute("UPDATE notes SET content = 'new' WHERE id = 'soup'", []).unwrap();
        export(&vault, PASS, &dir.join("out")).unwrap();
        assert_eq!(fs::read_to_string(dir.join("out/notes/Soup _ crème.rana")).unwrap(), "new");
        // and after a crash: the file and its log, with no one using them
        for end in ["", "-wal"] {
            fs::copy(dir.join(format!("v.vault.db{end}")), dir.join(format!("c.vault.db{end}"))).unwrap();
        }
        export(&dir.join("c.vault.db"), PASS, &dir.join("out2")).unwrap();
        assert_eq!(fs::read_to_string(dir.join("out2/notes/Soup _ crème.rana")).unwrap(), "new");
        drop(conn);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_vault_gives_what_can_be_read() {
        let dir = folder("damaged");
        fs::create_dir(&dir).unwrap();
        let vault = dir.join("v.vault.db");
        fs::copy(fixture("before-formats"), &vault).unwrap();
        let conn = Connection::open(&vault).unwrap();
        conn.pragma_update(None, "key", PASS).unwrap();
        for i in 0..400 {
            conn.execute("INSERT INTO notes (id, title, content, created, modified) VALUES (?1, ?1, ?2, '', '')", rusqlite::params![format!("n{i}"), "text ".repeat(100)]).unwrap();
        }
        let page: i64 = conn.query_row("SELECT pageno FROM dbstat WHERE name = 'notes' AND pagetype = 'leaf' LIMIT 1 OFFSET 20", [], |r| r.get(0)).unwrap_or(40);
        drop(conn);
        let mut raw = fs::read(&vault).unwrap();
        raw[(page as usize - 1) * 4096 + 100] ^= 0xff;
        fs::write(&vault, raw).unwrap();
        let (notes, wrong) = export(&vault, PASS, &dir.join("out")).unwrap();
        assert!(!wrong.is_empty());
        assert!(notes > 300, "{notes} of 402: {wrong:?}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_title_never_leaves_the_folder_or_takes_anothers_name() {
        let mut used = HashSet::new();
        let mut name = |t: &str| file_name(t, "rana", &mut used);
        assert_eq!(name("../../etc/passwd"), "_.._etc_passwd.rana");
        assert_eq!((name("A"), name("a"), name("a")), ("A.rana".into(), "a (2).rana".into(), "a (3).rana".into()));
        assert_eq!((name(""), name("..")), ("untitled.rana".into(), "untitled (2).rana".into()));
        assert!(name(&"漢".repeat(500)).len() < 200);
    }
}

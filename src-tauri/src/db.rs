//! Connections and schema. A scratch vault is an in-memory database; a saved
//! vault is a SQLCipher file opened with a passphrase.

use std::path::Path;

use rusqlite::Connection;

pub const SCHEMA: &str = r#"
-- What the app keeps for itself (see app_data.rs); nothing a user writes can reach it.
CREATE TABLE IF NOT EXISTS app_data (
    namespace TEXT NOT NULL,
    key       TEXT NOT NULL,
    value     TEXT NOT NULL,
    PRIMARY KEY (namespace, key)
);

CREATE TABLE IF NOT EXISTS notes (
    id           TEXT PRIMARY KEY,
    revision     INTEGER NOT NULL DEFAULT 0,
    title        TEXT NOT NULL DEFAULT '',
    content      TEXT NOT NULL DEFAULT '',
    content_type TEXT NOT NULL DEFAULT 'text/vnd.rana',
    created      TEXT NOT NULL,
    modified     TEXT NOT NULL
);
-- Titles are unique and case-sensitive (Title and title differ); untitled notes are exempt.
DROP INDEX IF EXISTS idx_notes_title;
CREATE UNIQUE INDEX IF NOT EXISTS idx_notes_title_unique ON notes(title) WHERE title <> '';

CREATE TABLE IF NOT EXISTS note_tag (
    note_id TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    tag     TEXT NOT NULL,
    PRIMARY KEY (note_id, tag)
);
CREATE INDEX IF NOT EXISTS idx_note_tag_tag ON note_tag(tag);

-- Edges between notes. A link is stored by the target as written; `dst_id` is the
-- note it names now, or NULL while no note has that title. Looking up everything
-- that points at a note is one indexed query on `dst_id`.
CREATE TABLE IF NOT EXISTS note_edge (
    src_id  TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    dst_id  TEXT REFERENCES notes(id) ON DELETE SET NULL,
    kind    TEXT NOT NULL,
    ord     INTEGER NOT NULL,
    written TEXT NOT NULL,
    PRIMARY KEY (src_id, kind, ord)
);
CREATE INDEX IF NOT EXISTS idx_note_edge_dst ON note_edge(dst_id);
CREATE INDEX IF NOT EXISTS idx_note_edge_dangling ON note_edge(kind, written) WHERE dst_id IS NULL;

-- What a note's scripts read, so that what is derived from them can be kept current
-- when those things change. `title`: the script looked a note up by this title (found or
-- not). `query`: it ran a query, `key` being the query's conditions as JSON. Only notes
-- whose pages ran a script have rows.
CREATE TABLE IF NOT EXISTS note_dep (
    src_id TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    kind   TEXT NOT NULL CHECK (kind IN ('title', 'query')),
    key    TEXT NOT NULL,
    PRIMARY KEY (src_id, kind, key)
);
CREATE INDEX IF NOT EXISTS idx_note_dep_key ON note_dep(kind, key);

-- One row per value. Types: text, number, boolean, time. A time is a span
-- [start, end): a bare date is the whole day it names.
CREATE TABLE IF NOT EXISTS note_field (
    note_id          TEXT NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    name             TEXT NOT NULL,
    ord              INTEGER NOT NULL DEFAULT 0,
    value_type       TEXT NOT NULL CHECK (value_type IN ('text', 'number', 'boolean', 'time')),
    value_text       TEXT,
    value_num        REAL,
    value_bool       INTEGER,
    value_time_start TEXT,
    value_time_end   TEXT,
    PRIMARY KEY (note_id, name, ord)
);
CREATE INDEX IF NOT EXISTS idx_note_field_name_text ON note_field(name, value_text);
CREATE INDEX IF NOT EXISTS idx_note_field_name_num  ON note_field(name, value_num);
CREATE INDEX IF NOT EXISTS idx_note_field_name_time ON note_field(name, value_time_start, value_time_end) WHERE value_type = 'time';

-- The prompt's write log and undo history are gone: a vault made while they existed still has these tables.
DROP TABLE IF EXISTS event_image;
DROP TABLE IF EXISTS event_log;
DROP TABLE IF EXISTS event_batch;
"#;

/// The format of the vaults this app writes: one more each time what is in them is changed by a step of its own (`init`).
const FORMAT: i64 = 2;
/// Where a vault says its format. A vault from before formats (they all said `schema_version` 1) has none.
const FORMAT_KEY: &str = "format";

/// The format of a vault, if it says one. Reads only, and a vault of any age.
fn format(conn: &Connection) -> Result<Option<i64>, String> {
    let has: bool = conn
        .query_row("SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'app_data'", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if !has {
        return Ok(None);
    }
    match crate::app_data::get(conn, crate::app_data::VAULT, FORMAT_KEY)? {
        None => Ok(None),
        Some(text) => text.parse().map(Some).map_err(|_| format!("this vault says its format is \"{text}\", which this Coqui does not know; nothing in it was changed")),
    }
}

/// Whether opening this vault changes what is in it to what this app writes.
pub fn needs_upgrade(conn: &Connection) -> Result<bool, String> {
    Ok(format(conn)? != Some(FORMAT))
}

/// A vault from a newer app is not opened: this one would not know what it was writing over.
fn refuse_newer(conn: &Connection) -> Result<(), String> {
    match format(conn)? {
        Some(n) if n > FORMAT => Err(format!("this vault was made by a newer Coqui (its format is {n}, and this one knows up to {FORMAT}); nothing in it was changed")),
        _ => Ok(()),
    }
}

/// Bring a vault up to date, all of it or none. What is done to a vault once is done only to one that has not had it.
pub(crate) fn init(conn: &Connection) -> Result<(), String> {
    conn.pragma_update(None, "foreign_keys", "ON").map_err(|e| e.to_string())?;
    register_functions(conn)?;
    refuse_newer(conn)?;
    let scope = crate::note::Scope::begin(conn)?;
    conn.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
    let from = format(conn)?;
    crate::app_data::migrate_meta(conn)?;
    // an image kept in the vault is a note whose bytes are in `data` (and its text empty); the hash finds the same bytes again
    add_column(conn, "notes", "data", "BLOB")?;
    add_column(conn, "notes", "data_hash", "TEXT")?;
    conn.execute("CREATE INDEX IF NOT EXISTS idx_notes_data_hash ON notes(data_hash) WHERE data_hash IS NOT NULL", [])
        .map_err(|e| e.to_string())?;
    // a time field keeps what was written (its wall-clock span, and the zone if it named one);
    // the UTC columns are what queries compare
    add_column(conn, "note_field", "value_zone", "TEXT")?;
    add_column(conn, "note_field", "value_wall_start", "TEXT")?;
    add_column(conn, "note_field", "value_wall_end", "TEXT")?;
    settle_times(conn)?;
    crate::search::init(conn)?;
    if from.is_none() {
        before_formats(conn)?;
    }
    if from.unwrap_or(0) < 2 {
        name_rana(conn)?;
    }
    // notes written before edges existed get their edges once
    if crate::app_data::get(conn, crate::app_data::VAULT, "edges_indexed")?.is_none() {
        crate::note::reindex_all(conn)?;
        crate::app_data::set(conn, crate::app_data::VAULT, "edges_indexed", "1")?;
    }
    if from != Some(FORMAT) {
        crate::app_data::set(conn, crate::app_data::VAULT, FORMAT_KEY, &FORMAT.to_string())?;
    }
    scope.commit()
}

/// What was done to a vault each time it was opened, before vaults said their format; now once. A vault opened by an app of
/// 24 November 2026 or later has had it, and is let be: a note that only quotes one of these old tags keeps its text.
fn before_formats(conn: &Connection) -> Result<(), String> {
    if crate::model_note::template_migrated(conn)? {
        return Ok(());
    }
    // the journal's log was called `event-log` until it was named for what it is, an interstitial log: a note written then
    // is moved to the new tag (and a vault that has none is left as it is)
    conn.execute("UPDATE notes SET content = replace(content, '<event-log', '<interstitial-log') WHERE content LIKE '%<event-log%'", [])
        .map_err(|e| e.to_string())?;
    // `<transclude>` was merged into `<view>`: rewrite existing notes and fields
    conn.execute(
        "UPDATE notes SET content = replace(replace(content, '<transclude', '<view'), '</transclude>', '</view>') WHERE content LIKE '%<transclude%'",
        [],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE note_field SET value_text = replace(replace(value_text, '<transclude', '<view'), '</transclude>', '</view>') WHERE value_text LIKE '%<transclude%'",
        [],
    )
    .map_err(|e| e.to_string())?;
    // the types this app used before it settled on text/vnd.rana
    conn.execute("UPDATE notes SET content_type = 'text/vnd.rana' WHERE content_type IN ('text/x-creole', 'text/x-coqui')", [])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Format 2: the type of a note in Rana is named for the markup. It is also what a template makes, and in the conditions of
/// the queries scripts ran. A locked note's type is sealed with it, and is renamed as it is opened (`locked.rs`).
fn name_rana(conn: &Connection) -> Result<(), String> {
    use crate::content_type::{NOTE, NOTE_BEFORE};
    for sql in [
        "UPDATE notes SET content_type = ?1 WHERE content_type = ?2",
        "UPDATE note_field SET value_text = ?1 WHERE name = 'coqui:creates' AND trim(value_text) = ?2",
        "UPDATE OR REPLACE note_dep SET key = replace(key, '\"' || ?2 || '\"', '\"' || ?1 || '\"') WHERE kind = 'query' AND instr(key, '\"' || ?2 || '\"') > 0",
    ] {
        conn.execute(sql, [NOTE, NOTE_BEFORE]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Bring the stored times in line with the zone this computer is in.
///
/// A time field written without a zone is floating: it means its wall-clock reading wherever
/// the reader is, so what is stored for it is that reading (`value_wall_*`), and its UTC
/// columns are only that reading in the zone now in force. They are made again when the zone
/// differs from the one they were made for (kept in `meta`). A time written with a zone is
/// one moment, and is never touched. Times from before the wall-clock columns existed were
/// all written in this computer's zone, so their readings come from that.
fn settle_times(conn: &Connection) -> Result<(), String> {
    use jiff::{tz::TimeZone, Timestamp};
    let err = |e: rusqlite::Error| e.to_string();
    let zone = TimeZone::system();

    let old: Vec<(i64, String, String)> = {
        let mut stmt = conn
            .prepare("SELECT rowid, value_time_start, value_time_end FROM note_field WHERE value_type = 'time' AND value_wall_start IS NULL")
            .map_err(err)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default(), r.get::<_, Option<String>>(2)?.unwrap_or_default())))
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)?
    };
    for (rowid, start, end) in old {
        let wall = |t: &str| t.parse::<Timestamp>().ok().map(|t| t.to_zoned(zone.clone()).datetime().to_string());
        if let (Some(ws), Some(we)) = (wall(&start), wall(&end)) {
            conn.execute("UPDATE note_field SET value_wall_start = ?1, value_wall_end = ?2, value_zone = NULL WHERE rowid = ?3", rusqlite::params![ws, we, rowid])
                .map_err(err)?;
        }
    }

    let name = zone.iana_name().unwrap_or("").to_string();
    let made_for: Option<String> = crate::app_data::get(conn, crate::app_data::VAULT, "time_zone")?;
    if name.is_empty() || made_for.as_deref() != Some(name.as_str()) {
        let floating: Vec<(i64, String, String)> = {
            let mut stmt = conn
                .prepare("SELECT rowid, value_wall_start, value_wall_end FROM note_field WHERE value_type = 'time' AND value_zone IS NULL AND value_wall_start IS NOT NULL")
                .map_err(err)?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(err)?;
            rows.collect::<Result<_, _>>().map_err(err)?
        };
        for (rowid, ws, we) in floating {
            let utc = |t: &str| {
                t.parse::<jiff::civil::DateTime>().ok().and_then(|d| d.to_zoned(zone.clone()).ok()).map(|z| z.timestamp().to_string())
            };
            if let (Some(s), Some(e)) = (utc(&ws), utc(&we)) {
                conn.execute("UPDATE note_field SET value_time_start = ?1, value_time_end = ?2 WHERE rowid = ?3", rusqlite::params![s, e, rowid])
                    .map_err(err)?;
            }
        }
        crate::app_data::set(conn, crate::app_data::VAULT, "time_zone", &name)?;
    }
    Ok(())
}

/// Add a column to a table that may have been made before it existed.
fn add_column(conn: &Connection, table: &str, column: &str, decl: &str) -> Result<(), String> {
    let has: bool = conn
        .query_row("SELECT count(*) > 0 FROM pragma_table_info(?1) WHERE name = ?2", [table, column], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if !has {
        conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"), []).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// SQL functions queries can use. `allen(a_start, a_end, b_start, b_end)` is the
/// relation of two stored time spans (`before`, `meets`, `overlaps`, `starts`,
/// `during`, `finishes`, `equal`, `after`, `met_by`, `overlapped_by`, `started_by`,
/// `contains`, `finished_by`), or NULL when either span is missing or empty.
fn register_functions(conn: &Connection) -> Result<(), String> {
    use rusqlite::functions::FunctionFlags;
    conn.create_scalar_function("allen", 4, FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC, |ctx| {
        let arg = |i: usize| ctx.get::<Option<String>>(i);
        let (a_start, a_end, b_start, b_end) = (arg(0)?, arg(1)?, arg(2)?, arg(3)?);
        Ok(match (a_start, a_end, b_start, b_end) {
            (Some(a), Some(b), Some(c), Some(d)) => teke_time::relation_of_text(&a, &b, &c, &d),
            _ => None,
        })
    })
    .map_err(|e| e.to_string())
}

/// A new in-memory vault. Nothing touches the disk.
pub fn open_scratch() -> Result<Connection, String> {
    let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
    init(&conn)?;
    Ok(conn)
}

/// Open an existing vault file. A wrong passphrase, or a file that is not a
/// vault, gives the same error on purpose.
pub fn open_vault(path: &Path, passphrase: &str) -> Result<Connection, String> {
    let conn = open_keyed(path, passphrase)?;
    init(&conn)?;
    Ok(conn)
}

/// How a vault is encrypted: SQLCipher 4's own settings, said here so that a version of it with others still opens every
/// vault. They are not in the file. `export/` has them too. Change them only with a new format, keeping these to read with.
const CIPHER: &[(&str, &str)] = &[
    ("cipher_page_size", "4096"),
    ("kdf_iter", "256000"),
    ("cipher_hmac_algorithm", "HMAC_SHA512"),
    ("cipher_kdf_algorithm", "PBKDF2_HMAC_SHA512"),
    ("cipher_use_hmac", "ON"),
    ("cipher_plaintext_header_size", "0"),
];

/// Say how `schema` is encrypted. After its key is given, and before anything is read from it.
fn pin_cipher(conn: &Connection, schema: &str) -> rusqlite::Result<()> {
    for (name, value) in CIPHER {
        // some of these answer with a row and some do not
        let mut stmt = conn.prepare(&format!("PRAGMA {schema}.{name} = {value}"))?;
        let mut rows = stmt.query([])?;
        while rows.next()?.is_some() {}
    }
    Ok(())
}

/// A vault file opened but not yet brought up to date (`init`): what it holds is as it was left. A file that is not there is
/// never made: an empty vault in its place would look like one that lost its notes.
pub fn open_keyed(path: &Path, passphrase: &str) -> Result<Connection, String> {
    use rusqlite::OpenFlags;
    const FAILED: &str = "could not unlock";
    if !path.is_file() {
        return Err(format!("there is no file at {}", path.display()));
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|_| FAILED.to_string())?;
    conn.pragma_update(None, "key", passphrase).map_err(|_| FAILED.to_string())?;
    pin_cipher(&conn, "main").map_err(|_| FAILED.to_string())?;
    let _ = conn.pragma_update(None, "cipher_memory_security", "ON");
    conn.pragma_update(None, "temp_store", "MEMORY").map_err(|_| FAILED.to_string())?;
    let notes: bool = conn
        .query_row("SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'notes'", [], |r| r.get(0))
        .map_err(|_| FAILED.to_string())?;
    if !notes {
        return Err(FAILED.into()); // an empty file opens with any key
    }
    refuse_newer(&conn)?;
    conn.pragma_update(None, "journal_mode", "WAL").map_err(|_| FAILED.to_string())?;
    // a save is on the disk when it is said to be: on a Mac a plain sync leaves it in the drive's own cache
    conn.execute_batch("PRAGMA synchronous = FULL; PRAGMA fullfsync = ON; PRAGMA checkpoint_fullfsync = ON; PRAGMA foreign_keys = ON").map_err(|_| FAILED.to_string())?;
    Ok(conn)
}

/// Mark an open vault as in safe mode, for as long as it is open. The mark is on the connection itself (its temporary
/// schema, which is never in the file), so that whatever reads the vault knows of it.
pub fn set_safe_mode(conn: &Connection) -> Result<(), String> {
    conn.execute_batch("PRAGMA temp.user_version = 1").map_err(|e| e.to_string())
}

pub fn safe_mode(conn: &Connection) -> bool {
    conn.query_row("PRAGMA temp.user_version", [], |r| r.get::<_, i64>(0)).is_ok_and(|n| n != 0)
}

/// Write the whole of `conn` into a new encrypted vault file. Refuses to
/// overwrite an existing file.
pub fn export_encrypted(conn: &Connection, path: &Path, passphrase: &str) -> Result<(), String> {
    if path.exists() {
        return Err("a file already exists there".into());
    }
    let target = path.to_string_lossy().to_string();
    let result = (|| -> rusqlite::Result<()> {
        conn.execute("ATTACH DATABASE ?1 AS enc KEY ?2", [&target, passphrase])?;
        pin_cipher(conn, "enc")?;
        let exported = conn.query_row("SELECT sqlcipher_export('enc')", [], |_| Ok(()));
        conn.execute_batch("DETACH DATABASE enc")?;
        exported
    })();
    let result = result.map_err(|e| e.to_string()).and_then(|_| std::fs::File::open(path).and_then(|f| f.sync_all()).map_err(|e| e.to_string()));
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As a vault from before vaults said their format.
    fn forget_format(conn: &Connection) {
        crate::app_data::delete(conn, crate::app_data::VAULT, FORMAT_KEY).unwrap();
    }

    #[test]
    fn a_note_written_with_the_old_name_of_the_journal_log_is_moved_to_its_new_one() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        init(&conn).unwrap();
        conn.execute(
            "INSERT INTO notes (id, title, content, created, modified) VALUES ('j', 'J', '# Day\n\n<event-log date=\"2026-11-18\"/>\n', '', '')",
            [],
        )
        .unwrap();
        forget_format(&conn);
        init(&conn).unwrap();
        let text: String = conn.query_row("SELECT content FROM notes WHERE id = 'j'", [], |r| r.get(0)).unwrap();
        assert_eq!(text, "# Day\n\n<interstitial-log date=\"2026-11-18\"/>\n");
        init(&conn).unwrap(); // starting again changes nothing
    }

    #[test]
    fn a_vault_from_before_the_type_was_named_for_rana_is_renamed_once() {
        use crate::content_type::{MARKDOWN, NOTE, NOTE_BEFORE};
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        init(&conn).unwrap();
        for (id, kind) in [("a", NOTE_BEFORE), ("m", MARKDOWN)] {
            conn.execute("INSERT INTO notes (id, title, content, content_type, created, modified) VALUES (?1, ?1, 'says text/vnd.coqui', ?2, '', 'then')", [id, kind]).unwrap();
        }
        conn.execute("INSERT INTO note_field (note_id, name, ord, value_type, value_text) VALUES ('a', 'coqui:creates', 0, 'text', ?1), ('a', 'mine', 0, 'text', ?1)", [NOTE_BEFORE]).unwrap();
        conn.execute("INSERT INTO note_dep (src_id, kind, key) VALUES ('a', 'query', '{\"type\":\"text/vnd.coqui\"}')", []).unwrap();
        crate::app_data::set(&conn, crate::app_data::VAULT, FORMAT_KEY, "1").unwrap();
        assert!(needs_upgrade(&conn).unwrap(), "so it is backed up first");
        init(&conn).unwrap();
        assert!(!needs_upgrade(&conn).unwrap());
        let one = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap();
        assert_eq!(one("SELECT content_type FROM notes WHERE id = 'a'"), NOTE);
        assert_eq!(one("SELECT content_type FROM notes WHERE id = 'm'"), MARKDOWN);
        assert_eq!(one("SELECT content || modified FROM notes WHERE id = 'a'"), "says text/vnd.coquithen", "what was written is let be");
        assert_eq!(one("SELECT value_text FROM note_field WHERE name = 'coqui:creates'"), NOTE);
        assert_eq!(one("SELECT value_text FROM note_field WHERE name = 'mine'"), NOTE_BEFORE);
        assert_eq!(one("SELECT key FROM note_dep"), "{\"type\":\"text/vnd.rana\"}");
    }

    #[test]
    fn a_vault_made_while_the_prompt_kept_an_undo_history_loses_those_tables() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE event_batch (id INTEGER PRIMARY KEY AUTOINCREMENT, committed TEXT NOT NULL, actor TEXT NOT NULL, undone INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE event_log (batch_id INTEGER NOT NULL, seq INTEGER NOT NULL, at TEXT NOT NULL, note_id TEXT NOT NULL, title TEXT NOT NULL, edit_json TEXT NOT NULL, PRIMARY KEY (batch_id, seq));
             CREATE TABLE event_image (batch_id INTEGER NOT NULL, note_id TEXT NOT NULL, image_json TEXT NOT NULL, PRIMARY KEY (batch_id, note_id));",
        )
        .unwrap();
        init(&conn).unwrap();
        let left: i64 = conn.query_row("SELECT count(*) FROM sqlite_master WHERE name LIKE 'event_%'", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
        init(&conn).unwrap(); // starting again changes nothing
    }

    fn temp_vault(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("coqui-test-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("v.vault.db")
    }

    fn put_time(conn: &Connection, id: &str, name: &str, columns: (&str, &str, Option<&str>, Option<(&str, &str)>)) {
        let (start, end, zone, wall) = columns;
        conn.execute("INSERT OR IGNORE INTO notes (id, title, content, created, modified) VALUES (?1, ?1, '', 'x', 'x')", [id]).unwrap();
        conn.execute(
            "INSERT INTO note_field (note_id, name, ord, value_type, value_text, value_time_start, value_time_end, value_zone, value_wall_start, value_wall_end)
             VALUES (?1, ?2, 0, 'time', 'x', ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![id, name, start, end, zone, wall.map(|w| w.0), wall.map(|w| w.1)],
        )
        .unwrap();
    }

    fn time_row(conn: &Connection, name: &str) -> (String, Option<String>, Option<String>) {
        conn.query_row("SELECT value_time_start, value_wall_start, value_zone FROM note_field WHERE name = ?1", [name], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap()
    }

    #[test]
    fn times_from_before_the_wall_clock_columns_get_their_reading_from_this_zone() {
        let conn = open_scratch().unwrap();
        let zone = jiff::tz::TimeZone::system();
        let start: jiff::Timestamp = "2026-11-17T20:00:00Z".parse().unwrap();
        let end = start.checked_add(jiff::SignedDuration::from_secs(60)).unwrap();
        put_time(&conn, "a", "old", (&start.to_string(), &end.to_string(), None, None));
        settle_times(&conn).unwrap();
        let (utc, wall, zone_col) = time_row(&conn, "old");
        assert_eq!(wall.unwrap(), start.to_zoned(zone).datetime().to_string());
        assert_eq!((utc.as_str(), zone_col), ("2026-11-17T20:00:00Z", None));
    }

    #[test]
    fn a_floating_time_follows_a_change_of_zone_and_a_zoned_one_does_not() {
        let conn = open_scratch().unwrap();
        // made for another zone: the UTC is stale for this one
        put_time(&conn, "a", "routine", ("1999-01-01T00:00:00Z", "1999-01-01T00:01:00Z", None, Some(("2026-11-17T09:00:00", "2026-11-17T09:01:00"))));
        put_time(&conn, "b", "call", ("2026-11-17T20:00:00Z", "2026-11-17T20:01:00Z", Some("America/New_York"), Some(("2026-11-17T15:00:00", "2026-11-17T15:01:00"))));
        crate::app_data::set(&conn, crate::app_data::VAULT, "time_zone", "Pacific/Somewhere").unwrap();
        settle_times(&conn).unwrap();
        let expect = "2026-11-17T09:00:00".parse::<jiff::civil::DateTime>().unwrap().to_zoned(jiff::tz::TimeZone::system()).unwrap().timestamp().to_string();
        assert_eq!(time_row(&conn, "routine").0, expect, "the reading is 9:00 here, wherever here is");
        assert_eq!(time_row(&conn, "call").0, "2026-11-17T20:00:00Z", "a moment in New York stays that moment");
        // and with the zone unchanged nothing is made again
        conn.execute("UPDATE note_field SET value_time_start = 'kept' WHERE name = 'routine'", []).unwrap();
        settle_times(&conn).unwrap();
        assert_eq!(time_row(&conn, "routine").0, "kept");
    }

    #[test]
    fn scratch_saves_to_an_encrypted_vault_that_only_the_passphrase_opens() {
        let path = temp_vault("save");
        let scratch = open_scratch().unwrap();
        scratch
            .execute(
                "INSERT INTO notes (id, title, content, created, modified) VALUES ('n1', 'T', 'body', 'x', 'x')",
                [],
            )
            .unwrap();
        export_encrypted(&scratch, &path, "correct horse").unwrap();

        let vault = open_vault(&path, "correct horse").unwrap();
        let title: String = vault.query_row("SELECT title FROM notes WHERE id = 'n1'", [], |r| r.get(0)).unwrap();
        assert_eq!(title, "T");
        drop(vault);

        assert_eq!(open_vault(&path, "wrong").err().as_deref(), Some("could not unlock"));
        // not readable as plain SQLite
        let plain = Connection::open(&path).unwrap();
        assert!(plain.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).is_err());
        // and the note text is not in the file
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.windows(4).any(|w| w == b"body"));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_vault_that_is_not_there_is_never_made() {
        let path = temp_vault("missing");
        assert!(open_vault(&path, "pw").unwrap_err().contains("no file"));
        assert!(!path.exists());
        // nor is one made of an empty file, which any key opens
        std::fs::write(&path, b"").unwrap();
        assert_eq!(open_vault(&path, "pw").err().as_deref(), Some("could not unlock"));
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_newer_vault_is_refused_and_left_as_it_is() {
        let path = temp_vault("newer");
        let scratch = open_scratch().unwrap();
        crate::app_data::set(&scratch, crate::app_data::VAULT, FORMAT_KEY, &(FORMAT + 1).to_string()).unwrap();
        export_encrypted(&scratch, &path, "pw").unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(open_vault(&path, "pw").unwrap_err().contains("newer Coqui"));
        assert!(init(&scratch).is_err());
        crate::app_data::set(&scratch, crate::app_data::VAULT, FORMAT_KEY, "what").unwrap();
        assert!(init(&scratch).is_err());
        assert!(std::fs::read(&path).unwrap() == before);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn text_that_quotes_an_old_tag_is_not_changed_by_opening() {
        const QUOTE: &str = "`<transclude note=\"A\"/>` and `<event-log/>`";
        let conn = open_scratch().unwrap();
        conn.execute("INSERT INTO notes (id, title, content, created, modified) VALUES ('q', 'Q', ?1, '', '')", [QUOTE]).unwrap();
        let text = || conn.query_row("SELECT content FROM notes WHERE id = 'q'", [], |r| r.get::<_, String>(0)).unwrap();
        init(&conn).unwrap();
        assert_eq!(text(), QUOTE);
        // a vault from before formats, that an app which did this has already opened
        forget_format(&conn);
        crate::app_data::set(&conn, crate::app_data::BUILTIN, crate::model_note::TEMPLATE_MIGRATED, "1").unwrap();
        init(&conn).unwrap();
        assert_eq!(text(), QUOTE);
        assert!(!needs_upgrade(&conn).unwrap());
    }

    #[test]
    fn a_vault_is_brought_up_to_date_all_at_once_or_not_at_all() {
        let conn = open_scratch().unwrap();
        conn.execute("INSERT INTO notes (id, title, content, created, modified) VALUES ('o', 'O', '<transclude/>', '', '')", []).unwrap();
        forget_format(&conn);
        crate::app_data::delete(&conn, crate::app_data::VAULT, "edges_indexed").unwrap();
        // the last step fails
        conn.execute_batch("CREATE TRIGGER no BEFORE INSERT ON app_data WHEN new.key = 'format' BEGIN SELECT RAISE(ABORT, 'no'); END").unwrap();
        assert!(init(&conn).is_err());
        assert_eq!(conn.query_row("SELECT content FROM notes WHERE id = 'o'", [], |r| r.get::<_, String>(0)).unwrap(), "<transclude/>");
        assert!(needs_upgrade(&conn).unwrap());
        conn.execute_batch("DROP TRIGGER no").unwrap();
        init(&conn).unwrap();
        assert_eq!(conn.query_row("SELECT content FROM notes WHERE id = 'o'", [], |r| r.get::<_, String>(0)).unwrap(), "<view/>");
    }

    #[test]
    fn a_vault_is_encrypted_as_said_and_its_saves_reach_the_disk() {
        let path = temp_vault("pinned");
        export_encrypted(&open_scratch().unwrap(), &path, "pw").unwrap();
        let conn = open_vault(&path, "pw").unwrap();
        for (name, value) in CIPHER {
            let is: String = conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get(0)).unwrap();
            assert!(is == *value || (*value == "ON" && is == "1"), "{name}: {is}");
        }
        for (name, value) in [("synchronous", 2), ("fullfsync", 1), ("checkpoint_fullfsync", 1)] {
            assert_eq!(conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, i64>(0)).unwrap(), value, "{name}");
        }
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    /// Makes the vaults of `export/fixtures` again: `cargo test make_the_fixtures -- --ignored`. One has the tables of the
    /// first commit, the other those of the last app before vaults said their format; neither says how it is encrypted.
    #[test]
    #[ignore]
    fn make_the_fixtures() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../export/fixtures");
        std::fs::create_dir_all(&dir).unwrap();
        let first = Connection::open_in_memory().unwrap();
        first.execute_batch(include_str!("../../export/fixtures/first.sql")).unwrap();
        let last = open_scratch().unwrap();
        forget_format(&last);
        crate::app_data::set(&last, crate::app_data::VAULT, "schema_version", "1").unwrap();
        for (conn, name) in [(first, "first"), (last, "before-formats")] {
            conn.execute_batch(
                "INSERT INTO notes (id, title, content, created, modified) VALUES ('soup', 'Soup / crème', 'Serves **2**. é 漢' || char(10), '2026-11-10T00:00:00Z', '2026-11-10T00:00:00Z');
                 INSERT INTO note_tag VALUES ('soup', 'food');
                 INSERT INTO note_field (note_id, name, ord, value_type, value_text, value_num) VALUES ('soup', 'minutes', 0, 'number', '20', 20);",
            )
            .unwrap();
            if name != "first" {
                conn.execute("INSERT INTO notes (id, title, content_type, created, modified, data) VALUES ('pic', 'Pic', 'image/png', '', '', x'89504e470001ff')", []).unwrap();
            }
            let file = dir.join(format!("{name}.vault.db"));
            let _ = std::fs::remove_file(&file);
            conn.execute("ATTACH DATABASE ?1 AS enc KEY ?2", [file.to_str().unwrap(), "fixture passphrase é"]).unwrap();
            conn.query_row("SELECT sqlcipher_export('enc')", [], |_| Ok(())).unwrap();
            conn.execute_batch("DETACH DATABASE enc").unwrap();
        }
    }

    /// Vaults as earlier apps made them (`export/fixtures`), which must open for good.
    #[test]
    fn the_vaults_of_earlier_apps_still_open() {
        for name in ["first", "before-formats"] {
            let path = temp_vault(name);
            let kept = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../export/fixtures/{name}.vault.db"));
            std::fs::copy(kept, &path).unwrap();
            let conn = open_vault(&path, "fixture passphrase é").unwrap();
            assert!(!needs_upgrade(&conn).unwrap());
            let note = crate::note::load_note(&conn, "soup").unwrap().unwrap();
            assert_eq!((note.title.as_str(), note.content.as_str()), ("Soup / crème", "Serves **2**. é 漢\n"), "{name}");
            assert_eq!(note.tags, ["food"]);
            assert!(note.fields.iter().any(|f| f.name == "minutes" && f.text == "20"));
            assert_eq!(conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok");
            std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn saving_never_overwrites_an_existing_file() {
        let path = temp_vault("overwrite");
        std::fs::write(&path, b"keep me").unwrap();
        let scratch = open_scratch().unwrap();
        assert!(export_encrypted(&scratch, &path, "pw").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"keep me");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_non_vault_file_gives_the_same_error_as_a_wrong_passphrase() {
        let path = temp_vault("notvault");
        std::fs::write(&path, b"just some text, not a database at all").unwrap();
        assert_eq!(open_vault(&path, "pw").err().as_deref(), Some("could not unlock"));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}

//! Connections and schema. A scratch vault is an in-memory database; a saved
//! vault is a SQLCipher file opened with a passphrase.

use std::path::Path;

use rusqlite::Connection;

pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS notes (
    id           TEXT PRIMARY KEY,
    revision     INTEGER NOT NULL DEFAULT 0,
    title        TEXT NOT NULL DEFAULT '',
    content      TEXT NOT NULL DEFAULT '',
    content_type TEXT NOT NULL DEFAULT 'text/vnd.coqui',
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
"#;

pub(crate) fn init(conn: &Connection) -> Result<(), String> {
    conn.pragma_update(None, "foreign_keys", "ON").map_err(|e| e.to_string())?;
    conn.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
    // an image kept in the vault is a note whose bytes are in `data` (and its text empty); the hash finds the same bytes again
    add_column(conn, "notes", "data", "BLOB")?;
    add_column(conn, "notes", "data_hash", "TEXT")?;
    conn.execute("CREATE INDEX IF NOT EXISTS idx_notes_data_hash ON notes(data_hash) WHERE data_hash IS NOT NULL", [])
        .map_err(|e| e.to_string())?;
    conn.execute("INSERT OR REPLACE INTO meta (key, value) VALUES ('schema_version', '1')", [])
        .map_err(|e| e.to_string())?;
    register_functions(conn)?;
    // the types this app used before it settled on text/vnd.coqui
    conn.execute("UPDATE notes SET content_type = 'text/vnd.coqui' WHERE content_type IN ('text/x-creole', 'text/x-coqui')", [])
        .map_err(|e| e.to_string())?;
    // notes written before edges existed get their edges once
    let indexed: Option<String> =
        conn.query_row("SELECT value FROM meta WHERE key = 'edges_indexed'", [], |r| r.get(0)).ok();
    if indexed.is_none() {
        crate::note::reindex_all(conn)?;
        conn.execute("INSERT OR REPLACE INTO meta (key, value) VALUES ('edges_indexed', '1')", [])
            .map_err(|e| e.to_string())?;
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
            (Some(a), Some(b), Some(c), Some(d)) => crate::temporal::relation_of_text(&a, &b, &c, &d),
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
    const FAILED: &str = "could not unlock";
    let conn = Connection::open(path).map_err(|_| FAILED.to_string())?;
    conn.pragma_update(None, "key", passphrase).map_err(|_| FAILED.to_string())?;
    let _ = conn.pragma_update(None, "cipher_memory_security", "ON");
    conn.pragma_update(None, "temp_store", "MEMORY").map_err(|_| FAILED.to_string())?;
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))
        .map_err(|_| FAILED.to_string())?;
    conn.pragma_update(None, "journal_mode", "WAL").map_err(|_| FAILED.to_string())?;
    init(&conn)?;
    Ok(conn)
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
        let exported = conn.query_row("SELECT sqlcipher_export('enc')", [], |_| Ok(()));
        conn.execute_batch("DETACH DATABASE enc")?;
        exported
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_vault(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("coqui-test-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("v.vault.db")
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

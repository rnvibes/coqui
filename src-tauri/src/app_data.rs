//! A small store for what Coqui keeps for itself in a vault: markers, versions and settings of the app, in one table
//! (`app_data`) that nothing a user writes can reach. Notes, queries, scripts and the MCP server only read the note
//! tables, so this is not a place a note can look at or write to; it is in the vault file so that it travels with the vault.
//!
//! A row is `(namespace, key) -> value`, the value text (JSON when it is structured). Each part of the app has a namespace
//! of its own, so keys never collide and a whole namespace can be listed or cleared. Use this for what must persist per
//! vault and cannot be worked out again. What is the same for every vault, and changes only with the app (such as the
//! meaning of a template's variables), is a constant in the code, which is always the current version.

use rusqlite::{Connection, OptionalExtension};

/// The app's own bookkeeping about the vault: `schema_version`, `edges_indexed`, `time_zone`.
pub const VAULT: &str = "vault";
/// Which shipped notes the user deleted, so they are not put back (`deleted:<note id>`).
pub const BUILTIN: &str = "builtin";

pub fn get(conn: &Connection, namespace: &str, key: &str) -> Result<Option<String>, String> {
    conn.query_row("SELECT value FROM app_data WHERE namespace = ?1 AND key = ?2", [namespace, key], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())
}

pub fn set(conn: &Connection, namespace: &str, key: &str, value: &str) -> Result<(), String> {
    conn.execute("INSERT OR REPLACE INTO app_data (namespace, key, value) VALUES (?1, ?2, ?3)", [namespace, key, value])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn delete(conn: &Connection, namespace: &str, key: &str) -> Result<(), String> {
    conn.execute("DELETE FROM app_data WHERE namespace = ?1 AND key = ?2", [namespace, key]).map(|_| ()).map_err(|e| e.to_string())
}

/// Every `(key, value)` of a namespace, by key.
pub fn list(conn: &Connection, namespace: &str) -> Result<Vec<(String, String)>, String> {
    let mut stmt = conn.prepare("SELECT key, value FROM app_data WHERE namespace = ?1 ORDER BY key").map_err(|e| e.to_string())?;
    let rows = stmt.query_map([namespace], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

/// A vault made before `app_data` kept these in a table called `meta`: move them over, once.
pub(crate) fn migrate_meta(conn: &Connection) -> Result<(), String> {
    let has_meta: bool = conn
        .query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'meta'", [], |r| r.get::<_, i64>(0))
        .map_err(|e| e.to_string())?
        > 0;
    if !has_meta {
        return Ok(());
    }
    conn.execute_batch(
        "INSERT OR IGNORE INTO app_data (namespace, key, value) SELECT 'builtin', 'deleted:' || substr(key, 17), value FROM meta WHERE key LIKE 'builtin_deleted:%';
         INSERT OR IGNORE INTO app_data (namespace, key, value) SELECT 'vault', key, value FROM meta WHERE key NOT LIKE 'builtin_deleted:%';
         DROP TABLE meta;",
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_namespace_keeps_its_own_keys_and_can_be_listed() {
        let conn = crate::db::open_scratch().unwrap();
        set(&conn, "x", "k", "1").unwrap();
        set(&conn, "y", "k", "2").unwrap();
        set(&conn, "x", "k", "3").unwrap();
        set(&conn, "x", "a", "4").unwrap();
        assert_eq!(get(&conn, "x", "k").unwrap().as_deref(), Some("3"));
        assert_eq!(get(&conn, "y", "k").unwrap().as_deref(), Some("2"));
        assert_eq!(list(&conn, "x").unwrap(), [("a".to_string(), "4".to_string()), ("k".to_string(), "3".to_string())]);
        delete(&conn, "x", "k").unwrap();
        assert_eq!(get(&conn, "x", "k").unwrap(), None);
        assert_eq!(get(&conn, VAULT, "schema_version").unwrap().as_deref(), Some("1"), "the app's own bookkeeping is here");
    }

    #[test]
    fn a_vault_with_the_old_meta_table_is_moved_over() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO meta VALUES ('time_zone', 'America/New_York'), ('builtin_deleted:builtin:settings', '1');",
        )
        .unwrap();
        crate::db::init(&conn).unwrap();
        assert_eq!(get(&conn, VAULT, "time_zone").unwrap().as_deref(), Some("America/New_York"));
        assert_eq!(get(&conn, BUILTIN, "deleted:builtin:settings").unwrap().as_deref(), Some("1"));
        let left: i64 = conn.query_row("SELECT count(*) FROM sqlite_master WHERE name = 'meta'", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
    }
}

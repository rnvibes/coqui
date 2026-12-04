//! What the pages remember of how they were left: the tab a panel was on, how it was sorted, what was folded.
//!
//! It is kept in one SQLite database in memory, for the whole app, in one table. Nothing of it touches the disk, and it
//! is not a vault: a vault's notes are the user's, and this is only what the interface wants to find again when a page is
//! drawn again (a vault locked and opened, a note shown after another). Every page of every open vault shares it; a row
//! belongs to the `scope` that wrote it, the id of its vault, or `""` for the app itself.
//!
//! A value is text, the JSON the page wrote: the page says what it means (see `ui/ui-state.js`).
//!
//! What is in memory is kept for the next time the app starts: on quitting it is written to a file of its own, and read
//! back when the app starts. A vault is named there by where its file is (`vault:/path`), because a tab's id is new each
//! time; what is of a tab with no file (a scratch vault) is not kept.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use rusqlite::{Connection, OptionalExtension};

/// The app's one table of state: `(scope, key)` names a value.
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS ui_state (
    scope TEXT NOT NULL,
    key   TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (scope, key)
) WITHOUT ROWID;
";

/// Which rows outlive the app: the app's own, and those of a vault named by its file.
const KEPT: &str = "scope = '' OR scope LIKE 'vault:%'";

pub struct UiState {
    conn: Mutex<Connection>,
    /// The file it is kept in, once the app has said where.
    file: OnceLock<PathBuf>,
}

impl UiState {
    /// A new, empty database in memory.
    pub fn new() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        conn.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
        Ok(Self { conn: Mutex::new(conn), file: OnceLock::new() })
    }

    /// Keep what is in memory in `file` from now on, and take in what an earlier run kept there. A file that cannot be
    /// read is left as it is: the interface starts as new, and the next quit writes it again.
    pub fn attach(&self, file: PathBuf) -> Result<(), String> {
        // said first: a file that cannot be read is still where the next quit writes
        let _ = self.file.set(file.clone());
        if file.exists() {
            let conn = self.conn()?;
            conn.execute("ATTACH DATABASE ?1 AS kept", [file.to_string_lossy().as_ref()]).map_err(|e| e.to_string())?;
            let read = conn.execute_batch("INSERT OR REPLACE INTO main.ui_state SELECT scope, key, value FROM kept.ui_state");
            let _ = conn.execute_batch("DETACH DATABASE kept");
            read.map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Write what is worth keeping to the file it was attached to: to a new file first, so that a write that fails leaves
    /// the old one whole.
    pub fn save(&self) -> Result<(), String> {
        let Some(file) = self.file.get() else { return Ok(()) };
        write_kept(&*self.conn()?, file)
    }

    fn conn(&self) -> Result<std::sync::MutexGuard<'_, Connection>, String> {
        self.conn.lock().map_err(|_| "the interface's state is not available".to_string())
    }

    pub fn get(&self, scope: &str, key: &str) -> Result<Option<String>, String> {
        self.conn()?
            .query_row("SELECT value FROM ui_state WHERE scope = ?1 AND key = ?2", [scope, key], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn set(&self, scope: &str, key: &str, value: &str) -> Result<(), String> {
        self.conn()?
            .execute("INSERT OR REPLACE INTO ui_state (scope, key, value) VALUES (?1, ?2, ?3)", [scope, key, value])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn delete(&self, scope: &str, key: &str) -> Result<(), String> {
        self.conn()?
            .execute("DELETE FROM ui_state WHERE scope = ?1 AND key = ?2", [scope, key])
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Every `(key, value)` of `scope`, by key.
    pub fn list(&self, scope: &str) -> Result<Vec<(String, String)>, String> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare("SELECT key, value FROM ui_state WHERE scope = ?1 ORDER BY key").map_err(|e| e.to_string())?;
        let rows = stmt.query_map([scope], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    }

    /// Forget all of `scope`: a vault that is gone leaves nothing behind.
    pub fn clear(&self, scope: &str) -> Result<(), String> {
        self.conn()?.execute("DELETE FROM ui_state WHERE scope = ?1", [scope]).map(|_| ()).map_err(|e| e.to_string())
    }
}

fn write_kept(conn: &Connection, file: &Path) -> Result<(), String> {
    let err = |e: rusqlite::Error| e.to_string();
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = file.with_extension("sqlite.tmp");
    let _ = std::fs::remove_file(&tmp);
    conn.execute("ATTACH DATABASE ?1 AS out", [tmp.to_string_lossy().as_ref()]).map_err(err)?;
    let wrote = conn.execute_batch(&format!(
        "CREATE TABLE out.ui_state (scope TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY (scope, key)) WITHOUT ROWID;
         INSERT INTO out.ui_state SELECT scope, key, value FROM main.ui_state WHERE {KEPT};"
    ));
    let _ = conn.execute_batch("DETACH DATABASE out");
    wrote.map_err(err)?;
    std::fs::rename(&tmp, file).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn ui_state_list(state: tauri::State<'_, UiState>, scope: Option<String>) -> Result<Vec<(String, String)>, String> {
    state.list(scope.as_deref().unwrap_or(""))
}

#[tauri::command]
pub fn ui_state_get(state: tauri::State<'_, UiState>, scope: Option<String>, key: String) -> Result<Option<String>, String> {
    state.get(scope.as_deref().unwrap_or(""), &key)
}

#[tauri::command]
pub fn ui_state_set(state: tauri::State<'_, UiState>, scope: Option<String>, key: String, value: String) -> Result<(), String> {
    state.set(scope.as_deref().unwrap_or(""), &key, &value)
}

#[tauri::command]
pub fn ui_state_delete(state: tauri::State<'_, UiState>, scope: Option<String>, key: String) -> Result<(), String> {
    state.delete(scope.as_deref().unwrap_or(""), &key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_kept_by_scope_and_key_and_replaced_by_the_next() {
        let s = UiState::new().unwrap();
        assert_eq!(s.get("v1", "sidebar").unwrap(), None);
        s.set("v1", "sidebar", r#"{"tab":"notes"}"#).unwrap();
        s.set("v2", "sidebar", r#"{"tab":"index"}"#).unwrap();
        assert_eq!(s.get("v1", "sidebar").unwrap().as_deref(), Some(r#"{"tab":"notes"}"#));
        s.set("v1", "sidebar", r#"{"tab":"search"}"#).unwrap();
        assert_eq!(s.get("v1", "sidebar").unwrap().as_deref(), Some(r#"{"tab":"search"}"#));
        // the other vault's is its own
        assert_eq!(s.get("v2", "sidebar").unwrap().as_deref(), Some(r#"{"tab":"index"}"#));
    }

    #[test]
    fn what_is_worth_keeping_comes_back_in_the_next_run() {
        let dir = std::env::temp_dir().join(format!("coqui-ui-state-{}", uuid::Uuid::new_v4()));
        let file = dir.join("ui-state.sqlite");
        let first = UiState::new().unwrap();
        first.attach(file.clone()).unwrap(); // nothing there yet
        first.set("", "theme", "\"dark\"").unwrap();
        first.set("vault:/notes/a.vault", "sidebar", "{\"tab\":\"index\"}").unwrap();
        first.set("tab:3f2a", "sidebar", "{}").unwrap(); // a scratch vault: a tab with no file
        first.save().unwrap();

        let second = UiState::new().unwrap();
        second.attach(file.clone()).unwrap();
        assert_eq!(second.get("", "theme").unwrap().as_deref(), Some("\"dark\""));
        assert_eq!(second.get("vault:/notes/a.vault", "sidebar").unwrap().as_deref(), Some("{\"tab\":\"index\"}"));
        assert_eq!(second.get("tab:3f2a", "sidebar").unwrap(), None);
        // saved again, over the old file, and a file that is not one is no reason to fail to start
        second.set("", "theme", "\"light\"").unwrap();
        second.save().unwrap();
        std::fs::write(&file, b"not a database").unwrap();
        let third = UiState::new().unwrap();
        assert!(third.attach(file.clone()).is_err());
        third.set("", "x", "1").unwrap();
        third.save().unwrap(); // and the next quit writes it again
        let fourth = UiState::new().unwrap();
        fourth.attach(file).unwrap();
        assert_eq!(fourth.get("", "x").unwrap().as_deref(), Some("1"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_scope_lists_its_own_in_key_order_and_clears_alone() {
        let s = UiState::new().unwrap();
        s.set("", "theme", "1").unwrap();
        s.set("v1", "b", "2").unwrap();
        s.set("v1", "a", "3").unwrap();
        assert_eq!(s.list("v1").unwrap(), [("a".to_string(), "3".to_string()), ("b".to_string(), "2".to_string())]);
        s.delete("v1", "a").unwrap();
        assert_eq!(s.list("v1").unwrap(), [("b".to_string(), "2".to_string())]);
        s.clear("v1").unwrap();
        assert!(s.list("v1").unwrap().is_empty());
        assert_eq!(s.get("", "theme").unwrap().as_deref(), Some("1"));
    }
}

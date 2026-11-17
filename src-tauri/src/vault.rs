//! The open vault and the list of vaults the app knows about.
//!
//! The list is a plain JSON file of paths in the app data folder. It holds
//! only paths. Removing an entry forgets the vault; the file stays on disk,
//! and "Open file..." adds it back.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime, State};

use crate::db;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LastViewedFile {
    pub path: String,
    pub name: String,
    pub scroll_top: f64,
    pub chunks: usize,
}

pub struct Session {
    pub conn: Connection,
    /// None for the scratch vault.
    pub path: Option<PathBuf>,
    /// The pages of included notes kept while nothing changes.
    pub pages: crate::pages::PageCache,
    /// What the RANA prompt has written and `:w` has not applied. Lost when the vault is locked.
    pub events: crate::events::Queue,
    /// The scratch note `@:/tmp/repl`: held for as long as the vault is open, never in it.
    pub tmp: crate::note::NoteIn,
    /// The scratch note as it was before the last `:w` that changed it, so that `undo` can give it back.
    pub tmp_undo: Option<(i64, crate::note::NoteIn)>,
    /// The last file viewed from the Files tab and its scroll/chunk location.
    pub last_viewed_file: Option<LastViewedFile>,
    /// When true, the vault was opened in safe mode: no scripts or `@:/ui/sidebar/notes` run.
    pub safe_mode: bool,
}

#[derive(Default)]
pub struct AppState {
    pub session: Arc<Mutex<Option<Session>>>,
}

#[derive(Serialize)]
pub struct VaultEntry {
    pub path: String,
    pub name: String,
    pub exists: bool,
}

#[derive(Serialize)]
pub struct Status {
    /// "none", "scratch" or "vault"
    pub mode: &'static str,
    pub path: Option<String>,
    pub safe_mode: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct Registry {
    vaults: Vec<String>,
}

fn registry_path<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("vaults.json"))
}

fn read_registry<R: Runtime>(app: &AppHandle<R>) -> Result<Registry, String> {
    let path = registry_path(app)?;
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(serde_json::from_str(&text).unwrap_or_default()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Registry::default()),
        Err(e) => Err(e.to_string()),
    }
}

fn write_registry<R: Runtime>(app: &AppHandle<R>, reg: &Registry) -> Result<(), String> {
    let text = serde_json::to_string_pretty(reg).map_err(|e| e.to_string())?;
    std::fs::write(registry_path(app)?, text).map_err(|e| e.to_string())
}

fn remember<R: Runtime>(app: &AppHandle<R>, path: &Path) -> Result<(), String> {
    let mut reg = read_registry(app)?;
    let p = path.to_string_lossy().to_string();
    if !reg.vaults.contains(&p) {
        reg.vaults.push(p);
        write_registry(app, &reg)?;
    }
    Ok(())
}

fn status_of(session: &Option<Session>) -> Status {
    match session {
        None => Status { mode: "none", path: None, safe_mode: false },
        Some(Session { path: None, safe_mode, .. }) => Status { mode: "scratch", path: None, safe_mode: *safe_mode },
        Some(Session { path: Some(p), safe_mode, .. }) => Status { mode: "vault", path: Some(p.to_string_lossy().to_string()), safe_mode: *safe_mode },
    }
}

#[tauri::command]
pub fn list_vaults<R: Runtime>(app: AppHandle<R>) -> Result<Vec<VaultEntry>, String> {
    Ok(read_registry(&app)?
        .vaults
        .into_iter()
        .map(|p| {
            let path = PathBuf::from(&p);
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.clone());
            VaultEntry { exists: path.is_file(), name, path: p }
        })
        .collect())
}

/// Add an existing vault file to the list ("Open file...").
#[tauri::command]
pub fn add_vault<R: Runtime>(app: AppHandle<R>, path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Err("that is not a file".into());
    }
    remember(&app, &p)
}

/// Take a vault off the list. The file is left alone.
#[tauri::command]
pub fn forget_vault<R: Runtime>(app: AppHandle<R>, path: String) -> Result<(), String> {
    let mut reg = read_registry(&app)?;
    reg.vaults.retain(|p| p != &path);
    write_registry(&app, &reg)
}

#[tauri::command]
pub fn status(state: State<AppState>) -> Status {
    status_of(&state.session.lock().unwrap())
}

#[tauri::command]
pub fn new_scratch(state: State<AppState>) -> Result<Status, String> {
    let conn = db::open_scratch()?;
    crate::builtin::seed(&conn)?;
    let mut session = state.session.lock().unwrap();
    *session = Some(Session { conn, path: None, pages: Default::default(), events: Default::default(), tmp: crate::repl::fresh_tmp(), tmp_undo: None, last_viewed_file: None, safe_mode: false });
    Ok(status_of(&session))
}

#[tauri::command]
pub fn unlock_vault(state: State<AppState>, path: String, passphrase: String, safe_mode: Option<bool>) -> Result<Status, String> {
    let p = PathBuf::from(&path);
    let conn = db::open_vault(&p, &passphrase)?;
    crate::builtin::seed(&conn)?;
    let mut session = state.session.lock().unwrap();
    *session = Some(Session { conn, path: Some(p), pages: Default::default(), events: Default::default(), tmp: crate::repl::fresh_tmp(), tmp_undo: None, last_viewed_file: None, safe_mode: safe_mode.unwrap_or(false) });
    Ok(status_of(&session))
}

/// Save the scratch vault as an encrypted file and carry on working in it.
#[tauri::command]
pub fn save_scratch<R: Runtime>(app: AppHandle<R>, state: State<AppState>, path: String, passphrase: String) -> Result<Status, String> {
    if passphrase.is_empty() {
        return Err("a passphrase is required".into());
    }
    let p = PathBuf::from(&path);
    let mut session = state.session.lock().unwrap();
    match session.as_ref() {
        Some(Session { path: None, conn, .. }) => db::export_encrypted(conn, &p, &passphrase)?,
        _ => return Err("only a scratch vault can be saved this way".into()),
    }
    let conn = db::open_vault(&p, &passphrase)?;
    // the file is a copy of the same notes, so what is pending still applies
    let (events, tmp, tmp_undo, last_viewed_file) = session
        .as_mut()
        .map(|s| (std::mem::take(&mut s.events), s.tmp.clone(), s.tmp_undo.take(), s.last_viewed_file.take()))
        .unwrap_or_else(|| (Default::default(), crate::repl::fresh_tmp(), None, None));
    *session = Some(Session { conn, path: Some(p.clone()), pages: Default::default(), events, tmp, tmp_undo, last_viewed_file, safe_mode: false });
    remember(&app, &p)?;
    Ok(status_of(&session))
}

#[tauri::command]
pub fn set_last_viewed_file(state: State<AppState>, file: Option<LastViewedFile>) -> Result<(), String> {
    let mut session = state.session.lock().unwrap();
    let s = session.as_mut().ok_or_else(|| "no vault is open".to_string())?;
    s.last_viewed_file = file;
    Ok(())
}

#[tauri::command]
pub fn get_last_viewed_file(state: State<AppState>) -> Result<Option<LastViewedFile>, String> {
    let session = state.session.lock().unwrap();
    let s = session.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    Ok(s.last_viewed_file.clone())
}

/// Delete a vault's file and the files SQLite keeps beside it. Nothing else is touched.
fn remove_vault_files(path: &Path) -> std::io::Result<()> {
    std::fs::remove_file(path)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut side = path.as_os_str().to_owned();
        side.push(suffix);
        match std::fs::remove_file(PathBuf::from(side)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// Delete the open vault. A scratch vault is simply dropped. A saved one is closed, its file
/// deleted, and it is taken off the list. Only the vault that is open can be deleted this way.
#[tauri::command]
pub fn delete_vault<R: Runtime>(app: AppHandle<R>, state: State<AppState>) -> Result<Status, String> {
    let mut session = state.session.lock().unwrap();
    let Some(open) = session.take() else { return Err("no vault is open".into()) };
    let path = open.path.clone();
    drop(open); // close the connection before the file goes
    if let Some(p) = path {
        remove_vault_files(&p).map_err(|e| format!("could not delete {}: {e}", p.display()))?;
        let mut reg = read_registry(&app)?;
        reg.vaults.retain(|v| v != &p.to_string_lossy());
        write_registry(&app, &reg)?;
    }
    Ok(status_of(&session))
}

#[tauri::command]
pub fn lock(state: State<AppState>) -> Status {
    let mut session = state.session.lock().unwrap();
    *session = None;
    status_of(&session)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_a_vault_removes_its_file_and_sqlites_side_files_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("coqui-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let vault = dir.join("notes.vault.db");
        let other = dir.join("notes.vault.db.bak");
        for f in [&vault, &other, &dir.join("notes.vault.db-wal"), &dir.join("notes.vault.db-shm")] {
            std::fs::write(f, "x").unwrap();
        }
        remove_vault_files(&vault).unwrap();
        assert!(!vault.exists() && !dir.join("notes.vault.db-wal").exists() && !dir.join("notes.vault.db-shm").exists());
        assert!(other.exists(), "a neighbour with a longer name is not ours to delete");
        // a file that is not there is an error, not a silent success
        assert!(remove_vault_files(&vault).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

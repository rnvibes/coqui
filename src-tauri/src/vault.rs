//! The open vault and the list of vaults the app knows about.
//!
//! The list is a plain JSON file of paths in the app data folder. It holds
//! only paths. Removing an entry forgets the vault; the file stays on disk,
//! and "Open file..." adds it back.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use crate::db;

pub struct Session {
    pub conn: Connection,
    /// None for the scratch vault.
    pub path: Option<PathBuf>,
}

#[derive(Default)]
pub struct AppState {
    pub session: Mutex<Option<Session>>,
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
}

#[derive(Serialize, Deserialize, Default)]
struct Registry {
    vaults: Vec<String>,
}

fn registry_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("vaults.json"))
}

fn read_registry(app: &AppHandle) -> Result<Registry, String> {
    let path = registry_path(app)?;
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(serde_json::from_str(&text).unwrap_or_default()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Registry::default()),
        Err(e) => Err(e.to_string()),
    }
}

fn write_registry(app: &AppHandle, reg: &Registry) -> Result<(), String> {
    let text = serde_json::to_string_pretty(reg).map_err(|e| e.to_string())?;
    std::fs::write(registry_path(app)?, text).map_err(|e| e.to_string())
}

fn remember(app: &AppHandle, path: &Path) -> Result<(), String> {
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
        None => Status { mode: "none", path: None },
        Some(Session { path: None, .. }) => Status { mode: "scratch", path: None },
        Some(Session { path: Some(p), .. }) => Status { mode: "vault", path: Some(p.to_string_lossy().to_string()) },
    }
}

#[tauri::command]
pub fn list_vaults(app: AppHandle) -> Result<Vec<VaultEntry>, String> {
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
pub fn add_vault(app: AppHandle, path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Err("that is not a file".into());
    }
    remember(&app, &p)
}

/// Take a vault off the list. The file is left alone.
#[tauri::command]
pub fn forget_vault(app: AppHandle, path: String) -> Result<(), String> {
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
    *session = Some(Session { conn, path: None });
    Ok(status_of(&session))
}

#[tauri::command]
pub fn unlock_vault(state: State<AppState>, path: String, passphrase: String) -> Result<Status, String> {
    let p = PathBuf::from(&path);
    let conn = db::open_vault(&p, &passphrase)?;
    crate::builtin::seed(&conn)?;
    let mut session = state.session.lock().unwrap();
    *session = Some(Session { conn, path: Some(p) });
    Ok(status_of(&session))
}

/// Save the scratch vault as an encrypted file and carry on working in it.
#[tauri::command]
pub fn save_scratch(app: AppHandle, state: State<AppState>, path: String, passphrase: String) -> Result<Status, String> {
    if passphrase.is_empty() {
        return Err("a passphrase is required".into());
    }
    let p = PathBuf::from(&path);
    let mut session = state.session.lock().unwrap();
    match session.as_ref() {
        Some(Session { path: None, conn }) => db::export_encrypted(conn, &p, &passphrase)?,
        _ => return Err("only a scratch vault can be saved this way".into()),
    }
    let conn = db::open_vault(&p, &passphrase)?;
    *session = Some(Session { conn, path: Some(p.clone()) });
    remember(&app, &p)?;
    Ok(status_of(&session))
}

#[tauri::command]
pub fn lock(state: State<AppState>) -> Status {
    let mut session = state.session.lock().unwrap();
    *session = None;
    status_of(&session)
}

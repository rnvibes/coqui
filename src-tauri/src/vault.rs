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
    /// The last file viewed from the Files tab and its scroll/chunk location.
    pub last_viewed_file: Option<LastViewedFile>,
    /// When true, the vault was opened in safe mode: no scripts run, the sidebar's lists included.
    pub safe_mode: bool,
    /// The locked notes that are open. They are locked again when the vault is closed.
    pub open: crate::locked::Open,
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
    /// What went wrong with a backup, when one could not be made.
    pub warning: Option<String>,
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

pub(crate) fn remember<R: Runtime>(app: &AppHandle<R>, path: &Path) -> Result<(), String> {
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
        None => Status { mode: "none", path: None, safe_mode: false, warning: None },
        Some(Session { path: None, safe_mode, .. }) => Status { mode: "scratch", path: None, safe_mode: *safe_mode, warning: None },
        Some(Session { path: Some(p), safe_mode, .. }) => Status { mode: "vault", path: Some(p.to_string_lossy().to_string()), safe_mode: *safe_mode, warning: None },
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

/// Every vault Coqui knows of, open or not: what a chat's commands may not read (`shell.rs`).
pub(crate) fn known_vault_paths<R: Runtime>(app: &AppHandle<R>) -> Vec<PathBuf> {
    read_registry(app).map(|r| r.vaults.into_iter().map(PathBuf::from).collect()).unwrap_or_default()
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

/// Open another vault, or none: the only way the open vault changes. What its scripts ran in goes with it.
fn switch(open: &mut Option<Session>, to: Option<Session>) -> Option<Session> {
    let before = std::mem::replace(open, to);
    crate::script::forget_vault();
    crate::model_note::forget();
    before
}

/// Back up a vault, whose connection this is. What went wrong is for the user to read; it never stops what they were doing.
fn back_up<R: Runtime>(app: &AppHandle<R>, conn: &Connection, path: &Path) -> Option<String> {
    let made = crate::backup::root(app).and_then(|root| crate::backup::back_up(conn, path, &root));
    made.err().map(|e| format!("{} was not backed up: {e}", path.display()))
}

/// Back up the open vault, before it closes. A scratch vault has no file, so no backup.
fn back_up_open<R: Runtime>(app: &AppHandle<R>, open: &Option<Session>) -> Option<String> {
    let session = open.as_ref()?;
    back_up(app, &session.conn, session.path.as_ref()?)
}

/// The app is closing. A vault something else is busy with is not waited for long: it is backed up when next opened.
pub fn on_exit<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<AppState>();
    for _ in 0..30 {
        if let Ok(session) = state.session.try_lock() {
            if let Some(warning) = back_up_open(app, &session) {
                eprintln!("{warning}");
            }
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[tauri::command]
pub fn new_scratch<R: Runtime>(app: AppHandle<R>, state: State<AppState>) -> Result<Status, String> {
    let conn = db::open_scratch()?;
    crate::builtin::seed(&conn)?;
    let mut session = state.session.lock().unwrap();
    let warning = back_up_open(&app, &session);
    switch(&mut session, Some(Session { conn, path: None, pages: Default::default(), last_viewed_file: None, safe_mode: false, open: Default::default() }));
    Ok(Status { warning, ..status_of(&session) })
}

/// Bring a vault that was opened up to what this app writes, all of it or none. A vault this changes must have been backed
/// up (`no_backup` is what went wrong if it was not).
fn bring_up_to_date(conn: &Connection, no_backup: Option<&str>) -> Result<(), String> {
    let upgrade = db::needs_upgrade(conn)?;
    if let (true, Some(why)) = (upgrade, no_backup) {
        return Err(format!("this vault must be brought up to date, which is not done without a backup of it: {why}. Nothing in it was changed"));
    }
    let scope = crate::note::Scope::begin(conn)?;
    let cited = crate::model_note::template_migrated(conn)?;
    db::init(conn)?;
    crate::builtin::seed(conn)?;
    if upgrade && !cited {
        // references from before they kept BibTeX's own field names are brought up to them, once
        crate::citation::migrate(conn)?;
    }
    // and the chat template, to saying its model in `model`, once
    crate::model_note::migrate_template(conn)?;
    scope.commit()
}

#[tauri::command]
pub fn unlock_vault<R: Runtime>(app: AppHandle<R>, state: State<AppState>, path: String, passphrase: String, safe_mode: Option<bool>) -> Result<Status, String> {
    let p = PathBuf::from(&path);
    let mut session = state.session.lock().unwrap();
    let closing = back_up_open(&app, &session);
    let conn = db::open_keyed(&p, &passphrase)?;
    if safe_mode == Some(true) {
        db::set_safe_mode(&conn)?;
    }
    // as it was left, before anything below changes it
    let opening = back_up(&app, &conn, &p);
    bring_up_to_date(&conn, opening.as_deref())?;
    switch(&mut session, Some(Session { conn, path: Some(p), pages: Default::default(), last_viewed_file: None, safe_mode: safe_mode.unwrap_or(false), open: Default::default() }));
    Ok(Status { warning: opening.or(closing), ..status_of(&session) })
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
    let last_viewed_file = session.as_mut().and_then(|s| s.last_viewed_file.take());
    switch(&mut session, Some(Session { conn, path: Some(p.clone()), pages: Default::default(), last_viewed_file, safe_mode: false, open: Default::default() }));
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
    let Some(open) = switch(&mut session, None) else { return Err("no vault is open".into()) };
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
pub fn lock<R: Runtime>(app: AppHandle<R>, state: State<AppState>) -> Status {
    let mut session = state.session.lock().unwrap();
    let warning = back_up_open(&app, &session);
    switch(&mut session, None);
    Status { warning, ..status_of(&session) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_or_closing_a_vault_lets_go_of_its_script_engines() {
        let scratch = || Session { conn: db::open_scratch().unwrap(), path: None, pages: Default::default(), last_viewed_file: None, safe_mode: false, open: Default::default() };
        let mut open = None;
        for to in [Some(scratch()), Some(scratch()), None] {
            let models = || crate::model_note::FORGOTTEN.load(std::sync::atomic::Ordering::SeqCst);
            let models_before = models();
            let (before, was_open, opens) = (crate::script::vaults_forgotten(), open.is_some(), to.is_some());
            assert_eq!(switch(&mut open, to).is_some(), was_open);
            assert_eq!(open.is_some(), opens);
            assert!(crate::script::vaults_forgotten() > before);
            assert!(models() > models_before, "and of its models");
        }
    }

    #[test]
    fn a_vault_is_not_brought_up_to_date_without_a_backup() {
        let conn = db::open_scratch().unwrap();
        bring_up_to_date(&conn, Some("disk full")).unwrap(); // nothing to do to it
        crate::app_data::delete(&conn, crate::app_data::VAULT, "format").unwrap();
        conn.execute("INSERT INTO notes (id, title, content, content_type, created, modified) VALUES ('o', 'O', '', 'text/x-creole', '', '')", []).unwrap();
        assert!(bring_up_to_date(&conn, Some("disk full")).unwrap_err().contains("disk full"));
        assert!(db::needs_upgrade(&conn).unwrap());
        bring_up_to_date(&conn, None).unwrap();
        assert!(!db::needs_upgrade(&conn).unwrap());
    }

    #[test]
    fn nothing_else_changes_the_open_vault() {
        let code = include_str!("vault.rs").split("#[cfg(test)]").next().unwrap();
        for other in ["*session =", "session.take()"] {
            assert!(!code.contains(other), "{other}: use `switch`");
        }
    }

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

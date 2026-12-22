//! The Coqui session owns independent vault tabs. Commands carry a tab identity so asynchronous work keeps using
//! the vault it started in. Capture and transfers use these same vaults, without handling passphrases themselves.

use std::sync::{Arc, Mutex};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime, State};
use crate::vault::{AppState, Session};

type Vault = Arc<Mutex<Option<Session>>>;

struct Tab {
    id: String,
    vault: Vault,
}

#[derive(Default)]
struct CoquiSession {
    tabs: Vec<Tab>,
    active: Option<String>,
    capture: Option<String>,
    capture_path: Option<std::path::PathBuf>,
    dirty: bool,
}

#[derive(Default)]
pub struct SessionState {
    inner: Mutex<CoquiSession>,
    pub quitting: std::sync::atomic::AtomicBool,
    pub capture_launch: std::sync::atomic::AtomicBool,
}

fn session(state: &SessionState) -> std::sync::MutexGuard<'_, CoquiSession> {
    state.inner.lock().unwrap_or_else(|p| p.into_inner())
}

/// A command's vault, resolved before the command begins, including before a task is spawned.
pub struct VaultState(AppState);

impl VaultState {
    #[cfg(test)]
    pub fn default_for<R: Runtime>(app: &AppHandle<R>) -> Self {
        Self(AppState { session: app.state::<AppState>().session.clone() })
    }
}

impl std::ops::Deref for VaultState {
    type Target = AppState;
    fn deref(&self) -> &AppState { &self.0 }
}

impl<'de, R: Runtime> tauri::ipc::CommandArg<'de, R> for VaultState {
    fn from_command(command: tauri::ipc::CommandItem<'de, R>) -> Result<Self, tauri::ipc::InvokeError> {
        let app = command.message.webview_ref().app_handle();
        let id = match command.message.payload() {
            tauri::ipc::InvokeBody::Json(args) => args.get("vaultId").and_then(|v| v.as_str()),
            _ => None,
        };
        let vault = match id {
            Some(id) => lookup(app, id).map_err(tauri::ipc::InvokeError::from)?,
            // Legacy callers and the command wiring harness have one default vault.
            None => app.state::<AppState>().session.clone(),
        };
        if command.message.webview_ref().label() == "capture" {
            let state = app.state::<SessionState>();
            if id != session(&state).capture.as_deref() || id.is_none() {
                return Err("capture's destination is no longer available".into());
            }
        }
        Ok(Self(AppState { session: vault }))
    }
}

pub fn lookup<R: Runtime>(app: &AppHandle<R>, id: &str) -> Result<Vault, String> {
    let state = app.try_state::<SessionState>().ok_or("no Coqui session")?;
    let tabs = session(&state);
    tabs.tabs.iter().find(|t| t.id == id).map(|t| t.vault.clone()).ok_or_else(|| "that vault tab is closed".into())
}

/// Services without a page (MCP) use the foreground vault. They resolve it once for each operation.
pub fn active<R: Runtime>(app: &AppHandle<R>) -> AppState {
    if let Some(state) = app.try_state::<SessionState>() {
        let tabs = session(&state);
        if let Some(tab) = tabs.tabs.iter().find(|t| Some(&t.id) == tabs.active.as_ref()) {
            return AppState { session: tab.vault.clone() };
        }
    }
    AppState { session: app.state::<AppState>().session.clone() }
}

#[derive(Serialize)]
pub struct TabInfo {
    pub id: String,
    pub name: String,
    pub mode: &'static str,
    pub path: Option<String>,
    pub active: bool,
    pub notes: usize,
}

#[derive(Serialize)]
pub struct Tabs {
    pub tabs: Vec<TabInfo>,
    pub active: Option<String>,
    pub capture_launch: bool,
}

fn info(tab: &Tab, active: &Option<String>) -> TabInfo {
    let vault = crate::vault::hold(&tab.vault);
    let status = crate::vault::status_of(&vault);
    let name = status.path.as_deref().and_then(|p| std::path::Path::new(p).file_stem()).map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| if status.mode == "scratch" { "Scratch" } else { "Open vault" }.into());
    let notes = vault.as_ref().and_then(|s| s.conn.query_row("SELECT count(*) FROM notes WHERE id NOT LIKE 'builtin:%' OR revision > 1", [], |r| r.get::<_, i64>(0)).ok()).unwrap_or(0) as usize;
    TabInfo { id: tab.id.clone(), name, mode: status.mode, path: status.path, active: active.as_ref() == Some(&tab.id), notes }
}

fn tab_info(tab: &Tab, tabs: &CoquiSession) -> TabInfo {
    let mut out = info(tab, &tabs.active);
    if out.mode == "scratch" {
        let number = tabs.tabs.iter().take_while(|t| t.id != tab.id).filter(|t| crate::vault::hold(&t.vault).as_ref().is_some_and(|s| s.path.is_none())).count() + 1;
        if number > 1 { out.name = format!("Scratch {number}"); }
    }
    out
}

pub(crate) fn notify<R: Runtime>(app: &AppHandle<R>) {
    use tauri::Emitter;
    let _ = app.emit("session:changed", ());
}

#[tauri::command(async)]
pub fn session_tabs(state: State<SessionState>) -> Tabs {
    let tabs = session(&state);
    Tabs { tabs: tabs.tabs.iter().map(|t| tab_info(t, &tabs)).collect(), active: tabs.active.clone(), capture_launch: state.capture_launch.load(std::sync::atomic::Ordering::SeqCst) }
}

#[tauri::command(async)]
pub fn session_new_tab<R: Runtime>(app: AppHandle<R>, window: tauri::Webview<R>, state: State<SessionState>) -> Result<String, String> {
    if window.label() != "main" { return Err("open vault tabs in the main Coqui window".into()); }
    let mut tabs = session(&state);
    let id = uuid::Uuid::new_v4().to_string();
    tabs.tabs.push(Tab { id: id.clone(), vault: Default::default() });
    tabs.active = Some(id.clone());
    drop(tabs);
    notify(&app);
    Ok(id)
}

#[tauri::command(async)]
pub fn session_select<R: Runtime>(app: AppHandle<R>, window: tauri::Webview<R>, state: State<SessionState>, id: String) -> Result<(), String> {
    if window.label() != "main" { return Err("select vault tabs in the main Coqui window".into()); }
    let mut tabs = session(&state);
    if !tabs.tabs.iter().any(|t| t.id == id) { return Err("that vault tab is closed".into()); }
    tabs.active = Some(id);
    drop(tabs);
    notify(&app);
    Ok(())
}

#[tauri::command(async)]
pub fn session_close<R: Runtime>(app: AppHandle<R>, window: tauri::Webview<R>, state: State<SessionState>, id: String, discard: bool) -> Result<(), String> {
    if window.label() != "main" { return Err("close vault tabs in the main Coqui window".into()); }
    let mut tabs = session(&state);
    let at = tabs.tabs.iter().position(|t| t.id == id).ok_or("that vault tab is closed")?;
    let tab = &tabs.tabs[at];
    let mut vault = crate::vault::hold(&tab.vault);
    if vault.as_ref().is_some_and(|s| s.path.is_none()) && info_count(&vault) > 0 && !discard {
        return Err("this scratch vault has notes: save, transfer, or explicitly discard them before closing".into());
    }
    if tabs.capture.as_ref() == Some(&id) && tabs.dirty {
        return Err("this vault is the capture destination: save or discard the capture draft before closing it".into());
    }
    if let Some(warning) = crate::vault::back_up_open(&app, &vault) { return Err(warning); }
    *vault = None;
    drop(vault);
    if tabs.capture.as_ref() == Some(&id) { tabs.capture = None; }
    tabs.tabs.remove(at);
    if tabs.active.as_ref() == Some(&id) {
        tabs.active = tabs.tabs.get(at.min(tabs.tabs.len().saturating_sub(1))).map(|t| t.id.clone());
    }
    drop(tabs);
    notify(&app);
    Ok(())
}

fn info_count(vault: &Option<Session>) -> usize {
    vault.as_ref().and_then(|s| s.conn.query_row("SELECT count(*) FROM notes WHERE id NOT LIKE 'builtin:%' OR revision > 1", [], |r| r.get::<_, i64>(0)).ok()).unwrap_or(0) as usize
}

/// Capture binds to the active open vault. With no open destination, reuse or create an in-memory scratch vault.
#[tauri::command(async)]
pub fn capture_target<R: Runtime>(app: AppHandle<R>, state: State<SessionState>) -> Result<TabInfo, String> {
    let mut tabs = session(&state);
    if let Some(tab) = tabs.tabs.iter().find(|t| Some(&t.id) == tabs.capture.as_ref()) {
        if crate::vault::hold(&tab.vault).is_some() { return Ok(tab_info(tab, &tabs)); }
        return Err("the capture destination was locked; keep the draft or discard it to start another capture".into());
    }
    let target = tabs.tabs.iter().find(|t| Some(&t.id) == tabs.active.as_ref() && crate::vault::hold(&t.vault).is_some())
        .or_else(|| tabs.tabs.iter().find(|t| crate::vault::hold(&t.vault).as_ref().is_some_and(|s| s.path.is_none())))
        .map(|t| t.id.clone());
    let id = match target {
        Some(id) => id,
        None => {
            let conn = crate::db::open_scratch()?;
            crate::builtin::seed(&conn)?;
            let id = uuid::Uuid::new_v4().to_string();
            let vault = Arc::new(Mutex::new(Some(Session { conn, path: None, pages: Default::default(), last_viewed_file: None, safe_mode: false, open: Default::default() })));
            tabs.tabs.push(Tab { id: id.clone(), vault });
            if tabs.active.is_none() { tabs.active = Some(id.clone()); }
            id
        }
    };
    tabs.capture_path = tabs.tabs.iter().find(|t| t.id == id).and_then(|t| crate::vault::hold(&t.vault).as_ref().and_then(|s| s.path.clone()));
    tabs.capture = Some(id.clone());
    let out = tab_info(tabs.tabs.iter().find(|t| t.id == id).unwrap(), &tabs);
    drop(tabs);
    notify(&app);
    Ok(out)
}

#[tauri::command]
pub fn capture_release(state: State<SessionState>) { let mut tabs = session(&state); if !tabs.dirty { tabs.capture = None; tabs.capture_path = None; } }

#[tauri::command]
pub fn capture_dirty(state: State<SessionState>, dirty: bool) { session(&state).dirty = dirty; }

#[tauri::command(async)]
pub fn session_note_changed<R: Runtime>(app: AppHandle<R>, state: VaultState, note_id: String) {
    use tauri::Emitter;
    if let Some(s) = app.try_state::<SessionState>() {
        let tabs = session(&s);
        if let Some(tab) = tabs.tabs.iter().find(|t| Arc::ptr_eq(&t.vault, &state.session)) {
            let _ = app.emit("session:notes-changed", serde_json::json!({ "vaultId": tab.id, "noteId": note_id }));
        }
    }
    notify(&app);
}

#[tauri::command]
pub fn session_show_main<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    let window = app.get_webview_window("main").ok_or("the main window is unavailable")?;
    window.show().and_then(|_| window.set_focus()).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn session_quit<R: Runtime>(app: AppHandle<R>, window: tauri::Webview<R>, state: State<SessionState>, discard: bool) -> Result<(), String> {
    if window.label() != "main" { return Err("quit from the main Coqui window".into()); }
    let tabs = session(&state);
    if !discard && (tabs.dirty || tabs.tabs.iter().any(|t| { let vault = crate::vault::hold(&t.vault); vault.as_ref().is_some_and(|s| s.path.is_none()) && info_count(&vault) > 0 })) {
        return Err("Unsaved scratch notes or a capture draft would be lost.".into());
    }
    state.quitting.store(true, std::sync::atomic::Ordering::SeqCst);
    drop(tabs);
    app.exit(0);
    Ok(())
}

pub fn request_quit<R: Runtime>(app: &AppHandle<R>) { tell_main(app, "session:quit-requested"); }

fn tell_main<R: Runtime>(app: &AppHandle<R>, event: &str) {
    use tauri::Emitter;
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
        let _ = window.emit(event, ());
    }
}

/// What closing does. Quitting is two steps: with a vault open in any tab, the first logs out of every vault, to the login
/// screen; the second, there, quits. Closing the window on the login screen only hides it while Quick Capture keeps running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction { LogOut, Hide, Quit }

pub fn close_action(any_open: bool, window_close: bool, keeps_running: bool) -> CloseAction {
    if any_open { CloseAction::LogOut } else if window_close && keeps_running { CloseAction::Hide } else { CloseAction::Quit }
}

/// Whether a tab has a vault open (not at the login screen). This runs on the main thread, so it does not wait for a vault
/// that is in use: that one is open.
pub fn any_open(state: &SessionState) -> bool {
    session(state).tabs.iter().any(|t| match t.vault.try_lock() {
        Ok(vault) => vault.is_some(),
        Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner().is_some(),
        Err(std::sync::TryLockError::WouldBlock) => true,
    })
}

/// The window's close button (`window_close`), Quit from the menu or the Dock, and `:q`.
pub fn request_close<R: Runtime>(app: &AppHandle<R>, window_close: bool) {
    let open = app.try_state::<SessionState>().is_some_and(|s| any_open(&s));
    let keeps_running = app.try_state::<crate::capture::CaptureState>().is_some_and(|c| c.keeps_running());
    match close_action(open, window_close, keeps_running) {
        CloseAction::LogOut => tell_main(app, "session:logout-requested"),
        CloseAction::Hide => { if let Some(window) = app.get_webview_window("main") { let _ = window.hide(); } }
        CloseAction::Quit => request_quit(app),
    }
}

/// `:q` / `:quit` in a vault's page: the same as Quit from the menu.
#[tauri::command(async)]
pub fn session_request_quit<R: Runtime>(app: AppHandle<R>) { request_close(&app, false); }

/// A locked tab can be unlocked back into its captured vault, but cannot redirect that draft to another vault.
pub fn check_destination<R: Runtime>(app: &AppHandle<R>, own: &Vault, path: Option<&std::path::Path>) -> Result<(), String> {
    let Some(state) = app.try_state::<SessionState>() else { return Ok(()) };
    let tabs = session(&state);
    if tabs.dirty && tabs.tabs.iter().any(|t| Some(&t.id) == tabs.capture.as_ref() && Arc::ptr_eq(own, &t.vault)) {
        let same = match (&tabs.capture_path, path) {
            (Some(a), Some(b)) => a.canonicalize().unwrap_or_else(|_| a.to_owned()) == b.canonicalize().unwrap_or_else(|_| b.to_owned()),
            _ => false,
        };
        if !same { return Err("this tab has a capture draft for another vault; open the new vault in another tab or discard that draft".into()); }
    }
    Ok(())
}

pub fn scratch_saved<R: Runtime>(app: &AppHandle<R>, own: &Vault, path: &std::path::Path) {
    if let Some(state) = app.try_state::<SessionState>() {
        let mut tabs = session(&state);
        if tabs.tabs.iter().any(|t| Some(&t.id) == tabs.capture.as_ref() && Arc::ptr_eq(own, &t.vault)) {
            tabs.capture_path = Some(path.to_owned());
        }
    }
    notify(app);
}

pub fn ensure_unique_path<R: Runtime>(app: &AppHandle<R>, path: &std::path::Path, own: &Vault) -> Result<(), String> {
    let Some(state) = app.try_state::<SessionState>() else { return Ok(()) };
    let tabs = session(&state);
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    for tab in &tabs.tabs {
        if Arc::ptr_eq(own, &tab.vault) { continue; }
        if crate::vault::hold(&tab.vault).as_ref().and_then(|s| s.path.as_ref()).is_some_and(|p| p.canonicalize().unwrap_or_else(|_| p.to_owned()) == path) {
            return Err("this vault is already open in another tab".into());
        }
    }
    Ok(())
}

/// A transfer is available only from the main app UI. Notes and scripts have no Scheme or MCP route to this command.
#[tauri::command(async)]
pub fn session_transfer<R: Runtime>(app: AppHandle<R>, window: tauri::Webview<R>, source: String, destination: String, ids: Vec<String>, move_notes: bool) -> Result<(), String> {
    if window.label() != "main" { return Err("transfer notes from the main Coqui window".into()); }
    if source == destination { return Err("choose another vault".into()); }
    if ids.is_empty() { return Err("select notes to transfer".into()); }
    let a = lookup(&app, &source)?;
    let b = lookup(&app, &destination)?;
    // A consistent lock order prevents opposing transfers from deadlocking.
    let (first, second) = if source < destination { (&a, &b) } else { (&b, &a) };
    let one = crate::vault::hold(first);
    let two = crate::vault::hold(second);
    let (src, dst) = if source < destination { (&one, &two) } else { (&two, &one) };
    let src = src.as_ref().ok_or("unlock the source vault first")?;
    let dst = dst.as_ref().ok_or("unlock the destination vault first")?;
    transfer(&src.conn, &dst.conn, &ids, move_notes)?;
    drop(one);
    drop(two);
    use tauri::Emitter;
    for id in [&source, &destination] {
        let _ = app.emit("session:notes-changed", serde_json::json!({ "vaultId": id }));
    }
    notify(&app);
    Ok(())
}

/// Copy all persisted note data, including typed multi-valued fields, image bytes and sealed note ciphertext.
/// The destination commits before any source rows are removed. A crash between commits leaves a recoverable copy.
fn transfer(source: &Connection, destination: &Connection, ids: &[String], move_notes: bool) -> Result<(), String> {
    let ids: std::collections::BTreeSet<_> = ids.iter().collect();
    let src = crate::note::Scope::begin(source)?;
    let dst = crate::note::Scope::begin(destination)?;
    for id in &ids {
        if id.starts_with("builtin:") { return Err("system notes cannot be transferred".into()); }
        let title: String = src.query_row("SELECT title FROM notes WHERE id = ?1", [id], |r| r.get(0)).map_err(|_| "a selected note is gone")?;
        let conflict: Option<String> = dst.query_row("SELECT title FROM notes WHERE id = ?1 OR title = ?2", rusqlite::params![id, title], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
        if let Some(title) = conflict { return Err(format!("the destination already has “{title}”; rename one of the notes before transferring")); }
        for (table, key) in [("notes", "id"), ("note_tag", "note_id"), ("note_field", "note_id")] {
            let mut query = src.prepare(&format!("SELECT * FROM {table} WHERE {key} = ?1")).map_err(|e| e.to_string())?;
            let columns: Vec<String> = query.column_names().iter().map(|s| s.to_string()).collect();
            let values = query.query_map([id], |row| (0..columns.len()).map(|i| row.get::<_, rusqlite::types::Value>(i)).collect::<Result<Vec<_>, _>>()).map_err(|e| e.to_string())?;
            let placeholders = vec!["?"; columns.len()].join(",");
            for row in values {
                dst.execute(&format!("INSERT INTO {table} ({}) VALUES ({placeholders})", columns.join(",")), rusqlite::params_from_iter(row.map_err(|e| e.to_string())?)).map_err(|e| e.to_string())?;
            }
        }
    }
    for id in &ids {
        let content: String = dst.query_row("SELECT content FROM notes WHERE id = ?1", [id], |r| r.get(0)).map_err(|e| e.to_string())?;
        crate::note::reindex_edges(&dst, id, &content)?;
        dst.execute("UPDATE note_edge SET dst_id = ?1 WHERE dst_id IS NULL AND written = (SELECT title FROM notes WHERE id = ?1)", [id]).map_err(|e| e.to_string())?;
    }
    dst.commit()?;
    if move_notes { for id in &ids { crate::note::remove_note(&src, id)?; } }
    src.commit()
}

pub fn on_exit<R: Runtime>(app: &AppHandle<R>) {
    let Some(state) = app.try_state::<SessionState>() else { return };
    let vaults: Vec<_> = session(&state).tabs.iter().map(|t| t.vault.clone()).collect();
    for vault in vaults {
        if let Ok(vault) = vault.try_lock() {
            if let Some(warning) = crate::vault::back_up_open(app, &vault) { eprintln!("{warning}"); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn note(conn: &Connection, id: &str, title: &str) {
        crate::note::write_note(conn, &crate::note::NoteIn { id: id.into(), title: title.into(), content: "**captured**".into(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields: vec![crate::note::FieldIn { name: "amount".into(), text: "12".into() }] }).unwrap();
    }
    #[test]
    fn closing_logs_out_while_a_vault_is_open_and_quits_from_the_login_screen() {
        use CloseAction::*;
        for (window, keeps) in [(true, false), (true, true), (false, false), (false, true)] {
            assert_eq!(close_action(true, window, keeps), LogOut, "a vault is open: log out first ({window}, {keeps})");
        }
        assert_eq!(close_action(false, true, false), Quit);
        assert_eq!(close_action(false, false, false), Quit);
        assert_eq!(close_action(false, false, true), Quit, "Quit and :q quit even with Quick Capture on");
        assert_eq!(close_action(false, true, true), Hide, "the close button hides the window while Quick Capture keeps running");
    }

    #[test]
    fn a_tab_has_a_vault_open_until_it_is_locked() {
        let state = SessionState::default();
        assert!(!any_open(&state), "no tabs");
        let empty: Vault = Default::default();
        session(&state).tabs.push(Tab { id: "login".into(), vault: empty });
        assert!(!any_open(&state), "a tab at the login screen");
        let conn = crate::db::open_scratch().unwrap();
        let open = Arc::new(Mutex::new(Some(Session { conn, path: None, pages: Default::default(), last_viewed_file: None, safe_mode: false, open: Default::default() })));
        session(&state).tabs.push(Tab { id: "open".into(), vault: open.clone() });
        assert!(any_open(&state), "one tab has a vault open");
        *crate::vault::hold(&open) = None;
        assert!(!any_open(&state), "and once it is locked, none has");
    }

    #[test]
    fn transfer_commits_the_destination_and_preserves_fields_and_source_on_conflict() {
        let a = crate::db::open_scratch().unwrap();
        let b = crate::db::open_scratch().unwrap();
        note(&a, "one", "Idea");
        note(&a, "two", "Other");
        note(&b, "three", "Other");
        assert!(transfer(&a, &b, &["one".into(), "two".into()], true).is_err());
        assert!(crate::note::load_note(&b, "one").unwrap().is_none(), "the whole destination transaction rolls back");
        assert!(crate::note::load_note(&a, "one").unwrap().is_some());
        transfer(&a, &b, &["one".into()], true).unwrap();
        assert!(crate::note::load_note(&a, "one").unwrap().is_none());
        let n = crate::note::load_note(&b, "one").unwrap().unwrap();
        assert_eq!(n.fields[0].text, "12");
        assert_eq!(n.content, "**captured**");
    }
    #[test]
    fn transfer_copies_media_bytes_and_keeps_a_copy_source() {
        let a = crate::db::open_scratch().unwrap();
        let b = crate::db::open_scratch().unwrap();
        note(&a, "pic", "Picture");
        a.execute("UPDATE notes SET content_type = 'image/png', data = x'010203', data_hash = 'hash' WHERE id = 'pic'", []).unwrap();
        transfer(&a, &b, &["pic".into()], false).unwrap();
        let data: Vec<u8> = b.query_row("SELECT data FROM notes WHERE id = 'pic'", [], |r| r.get(0)).unwrap();
        assert_eq!(data, [1, 2, 3]);
        assert!(crate::note::load_note(&a, "pic").unwrap().is_some());
    }
}

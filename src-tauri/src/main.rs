#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod builtin;
mod content_type;
mod db;
mod deps;
mod dialect;
mod html;
mod links;
mod markup;
mod node;
mod script;
mod note;
mod query;
mod temporal;
mod vault;

/// The standard menu plus File ▸ New Note (Cmd+N), which tells the page to start a note.
fn build_menu<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> tauri::Result<tauri::menu::Menu<R>> {
    use tauri::menu::{Menu, MenuItem, Submenu};
    let menu = Menu::default(app)?;
    let new_note = MenuItem::with_id(app, "new-note", "New Note", true, Some("CmdOrCtrl+N"))?;
    let save = MenuItem::with_id(app, "save", "Save", true, Some("CmdOrCtrl+S"))?;
    // Put them at the top of the default File menu, or make a File menu if there is none.
    let mut placed = false;
    for item in menu.items()? {
        if let tauri::menu::MenuItemKind::Submenu(sub) = item {
            if sub.text()? == "File" {
                sub.insert(&new_note, 0)?;
                sub.insert(&save, 1)?;
                placed = true;
            }
        }
    }
    if !placed {
        let file = Submenu::with_items(app, "File", true, &[&new_note, &save])?;
        menu.insert(&file, 1)?;
    }
    Ok(menu)
}

fn main() {
    use tauri::Emitter;
    script::warm(); // build the script engine while the app starts
    tauri::Builder::default()
        .menu(build_menu)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if id == "new-note" || id == "save" {
                let _ = app.emit(id, ());
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .manage(vault::AppState::default())
        .invoke_handler(tauri::generate_handler![
            vault::list_vaults,
            vault::add_vault,
            vault::forget_vault,
            vault::status,
            vault::new_scratch,
            vault::unlock_vault,
            vault::save_scratch,
            vault::lock,
            note::save_note,
            note::get_note,
            note::render,
            note::set_bound,
            note::set_task,
            note::list_notes,
            note::open_note,
            note::prettify,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Coqui");
}

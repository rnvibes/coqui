#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod builtin;
mod content_type;
mod db;
mod links;
mod markup;
mod node;
mod note;
mod temporal;
mod vault;

fn main() {
    tauri::Builder::default()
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
            note::list_notes,
            note::open_note,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Coqui");
}

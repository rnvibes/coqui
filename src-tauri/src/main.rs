#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_data;
mod audience;
mod bake;
mod builtin;
mod calendar;
mod citation;
mod content_type;
mod db;
mod deps;
mod dialect;
mod doc_ir;
mod epub;
mod events;
mod files;
mod fonts;
mod html;
mod htmlview;
mod image_meta;
mod import;
mod journal;
mod links;
mod llm;
mod template;
mod markdown;
mod mcp;
mod mdview;
mod media;
mod markup;
mod node;
mod ooxml;
mod org;
mod script;
mod note;
mod pages;
mod pdf;
mod query;
mod repl;
mod repl_note;
mod tid;
#[cfg(test)]
mod roundtrip;
#[cfg(test)]
mod wiring;
mod temporal;
mod vault;
mod zones;

/// The standard menu plus File ▸ New Note (Cmd+N), which tells the page to start a note.
fn build_menu<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> tauri::Result<tauri::menu::Menu<R>> {
    use tauri::menu::{Menu, MenuItem, Submenu};
    let menu = Menu::default(app)?;
    let new_note = MenuItem::with_id(app, "new-note", "New Note", true, Some("CmdOrCtrl+N"))?;
    let save = MenuItem::with_id(app, "save", "Save", true, Some("CmdOrCtrl+S"))?;
    let delete_note = MenuItem::with_id(app, "delete-note", "Delete Note…", true, Some("CmdOrCtrl+Backspace"))?;
    let delete_vault = MenuItem::with_id(app, "delete-vault", "Delete Vault…", true, Some("CmdOrCtrl+Shift+Backspace"))?;
    let paste_image = MenuItem::with_id(app, "paste-image", "Paste Image", true, Some("CmdOrCtrl+Shift+V"))?;
    let separator = tauri::menu::PredefinedMenuItem::separator(app)?;
    // Put them at the top of the default File menu, or make a File menu if there is none.
    let mut placed = false;
    for item in menu.items()? {
        if let tauri::menu::MenuItemKind::Submenu(sub) = item {
            if sub.text()? == "File" {
                sub.insert(&new_note, 0)?;
                sub.insert(&save, 1)?;
                sub.insert(&separator, 2)?;
                sub.insert(&delete_note, 3)?;
                sub.insert(&delete_vault, 4)?;
                placed = true;
            } else if sub.text()? == "Edit" {
                sub.append(&paste_image)?;
            }
        }
    }
    if !placed {
        let file = Submenu::with_items(app, "File", true, &[&new_note, &save, &separator, &delete_note, &delete_vault])?;
        menu.insert(&file, 1)?;
    }
    Ok(menu)
}

/// Every command the page can call. One list, so the app and the wiring test use the same one.
fn invoke_handler<R: tauri::Runtime>() -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
            content_type::content_types,
            fonts::system_fonts,
            citation::ensure_citation,
            citation::update_citation_fields,
            files::list_dir,
            files::complete_path,
            files::view_file,
            files::view_more,
            files::view_close,
            import::import_image,
            import::import_pasted_image,
            import::import_clipboard_image,
            import::prepare_pasted_image,
            import::prepare_clipboard_image,
            import::commit_pasted_image,
            import::resolve_image_preview,
            bake::bake_script,
            journal::journal,
            journal::log_entry,
            journal::set_field_task,
            calendar::open_calendar,
            calendar::render_calendar,
            llm::open_chat,
            template::new_from_template,
            template::fill_template,
            llm::llm_chat,
            llm::resolve_tool_approval,
            llm::render_chat_markdown,
            llm::resolve_note_command,
            mcp::mcp_status,
            mcp::mcp_enable,
            mcp::mcp_disable,
            import::import_file,
            links::open_external,
            vault::list_vaults,
            vault::add_vault,
            vault::forget_vault,
            vault::status,
            vault::new_scratch,
            vault::unlock_vault,
            vault::save_scratch,
            vault::lock,
            note::save_note,
            builtin::restore_initial_notes,
            builtin::list_font_settings,
            note::get_note,
            note::render,
            note::rana_eval,
            repl::tmp_get,
            repl::tmp_set,
            repl::tmp_clear,
            repl_note::repl_prompt,
            repl_note::repl_run,
            events::events_summary,
            events::events_commit,
            events::events_discard,
            events::events_undo,
            note::clone_note_command,
            note::set_bound,
            note::set_task,
            note::delete_note,
            vault::delete_vault,
            vault::set_last_viewed_file,
            vault::get_last_viewed_file,
            note::list_notes,
            note::list_themes,
            note::sidebar_tree,
            note::note_label,
            note::open_note,
            note::prettify,
    ]
}

fn main() {
    use tauri::Emitter;
    script::warm(); // build the script engine while the app starts
    tauri::Builder::default()
        .menu(build_menu)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if matches!(id, "new-note" | "save" | "delete-note" | "delete-vault" | "paste-image") {
                let _ = app.emit(id, ());
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .register_uri_scheme_protocol("media", |ctx, request| media::serve(ctx.app_handle(), request))
        .manage(vault::AppState::default())
        .manage(mcp::McpState::default())
        .invoke_handler(invoke_handler())
        .run(tauri::generate_context!())
        .expect("error while running Coqui");
}

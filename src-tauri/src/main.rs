#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use teke_select::gguf;

mod app_data;
mod audience;
mod audit;
mod bake;
mod backup;
mod batch;
mod builtin;
mod calendar;
mod chromium;
mod citation;
mod content_type;
mod db;
mod deps;
mod dialect;
mod dialect_template;
mod doc_ir;
mod dictate;
mod epub;
mod events;
mod writes;
mod files;
mod feed;
mod fonts;
mod html;
mod html_export;
mod htmlview;
mod image_meta;
mod import;
mod import_text;
mod refine;
mod journal;
mod links;
mod scheme_refs;
mod llm;
mod locked;
mod template;
mod thumbnail;
mod transcribe;
mod component;
mod markdown;
mod mcp;
mod mdview;
mod media;
mod model_note;
mod model_pool;
mod model_setup;
mod net;
mod news;
mod markup;
use rana::node;
mod ooxml;
mod org;
mod script;
mod search;
mod shell;
mod note;
mod note_export;
mod notes_panel;
mod ui_state;
mod pages;
mod pdf;
mod query;
mod chat_jobs;
mod repl_note;
mod tid;
mod tree;
#[cfg(test)]
mod roundtrip;
#[cfg(test)]
mod snapshot;
#[cfg(test)]
mod wiring;
mod vault;
mod session;
mod capture;
mod perf;
mod instance;

/// The standard menu plus File ▸ New Note (Cmd+N), which tells the page to start a note.
fn build_menu<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> tauri::Result<tauri::menu::Menu<R>> {
    use tauri::menu::{Menu, MenuItem, Submenu};
    let menu = Menu::default(app)?;
    let quick_capture = MenuItem::with_id(app, "quick-capture", "Quick Capture", true, Some("CmdOrCtrl+Shift+Space"))?;
    let new_note = MenuItem::with_id(app, "new-note", "New Note", true, Some("CmdOrCtrl+N"))?;
    let new_chat = MenuItem::with_id(app, "new-chat", "New Chat", true, None::<&str>)?;
    let new_repl = MenuItem::with_id(app, "new-repl", "New Repl", true, None::<&str>)?;
    let save = MenuItem::with_id(app, "save", "Save", true, Some("CmdOrCtrl+S"))?;
    let save_note = MenuItem::with_id(app, "save-note", "Save Note", true, None::<&str>)?;
    let save_note_as = MenuItem::with_id(app, "save-note-as", "Save Note As", true, None::<&str>)?;
    let clone = MenuItem::with_id(app, "clone", "Clone", true, None::<&str>)?;
    let delete_note = MenuItem::with_id(app, "delete-note", "Delete Note…", true, Some("CmdOrCtrl+Backspace"))?;
    let delete_vault = MenuItem::with_id(app, "delete-vault", "Delete Vault…", true, Some("CmdOrCtrl+Shift+Backspace"))?;
    let paste_image = MenuItem::with_id(app, "paste-image", "Paste Image", true, Some("CmdOrCtrl+Shift+V"))?;
    let edit_note = MenuItem::with_id(app, "edit-note", "Edit Note", true, None::<&str>)?;
    let side_by_side = MenuItem::with_id(app, "side-by-side", "Side by Side", true, None::<&str>)?;
    let copy_note = MenuItem::with_id(app, "copy-note", "Copy Note", true, None::<&str>)?;
    let remove_thought_blocks = MenuItem::with_id(app, "remove-thought-blocks", "Remove Thought Blocks", true, None::<&str>)?;
    let extract_transclude = MenuItem::with_id(app, "extract-transclude", "Extract Transclude...", true, None::<&str>)?;
    let extract_link = MenuItem::with_id(app, "extract-link", "Extract Link...", true, None::<&str>)?;
    let export_html = MenuItem::with_id(app, "export-html", "Export as HTML…", true, None::<&str>)?;
    let import_file = MenuItem::with_id(app, "import-file", "Import File…", true, None::<&str>)?;
    let import_folder = MenuItem::with_id(app, "import-folder", "Import Folder…", true, None::<&str>)?;
    let lock_note = MenuItem::with_id(app, "lock-note", "Lock Note…", true, None::<&str>)?;
    let note_password = MenuItem::with_id(app, "note-password", "Change Note Password…", true, None::<&str>)?;
    let remove_lock = MenuItem::with_id(app, "remove-lock", "Remove Note Lock…", true, None::<&str>)?;
    // Edit ▸ Find, as a Mac lays it out: the note's editor searches, and replaces
    let find = MenuItem::with_id(app, "find", "Find…", true, Some("CmdOrCtrl+F"))?;
    let find_replace = MenuItem::with_id(app, "find-replace", "Find and Replace…", true, Some("CmdOrCtrl+Alt+F"))?;
    let find_next = MenuItem::with_id(app, "find-next", "Find Next", true, Some("CmdOrCtrl+G"))?;
    let find_previous = MenuItem::with_id(app, "find-previous", "Find Previous", true, Some("CmdOrCtrl+Shift+G"))?;
    let find_selection = MenuItem::with_id(app, "find-selection", "Use Selection for Find", true, Some("CmdOrCtrl+E"))?;
    let find_menu = Submenu::with_items(app, "Find", true, &[&find, &find_replace, &find_next, &find_previous, &find_selection])?;
    let find_separator = tauri::menu::PredefinedMenuItem::separator(app)?;
    let lock_separator = tauri::menu::PredefinedMenuItem::separator(app)?;
    let separator = tauri::menu::PredefinedMenuItem::separator(app)?;
    // Put them at the top of the default File menu, or make a File menu if there is none.
    let mut placed = false;
    for item in menu.items()? {
        if let tauri::menu::MenuItemKind::Submenu(sub) = item {
            if sub.text()? == "File" {
                sub.append(&quick_capture)?;
                sub.insert(&new_note, 0)?;
                sub.insert(&new_chat, 1)?;
                sub.insert(&new_repl, 2)?;
                sub.insert(&save, 3)?;
                sub.insert(&save_note, 4)?;
                sub.insert(&save_note_as, 5)?;
                sub.insert(&clone, 6)?;
                sub.insert(&export_html, 7)?;
                sub.insert(&import_file, 8)?;
                sub.insert(&import_folder, 9)?;
                sub.insert(&lock_separator, 10)?;
                sub.insert(&lock_note, 11)?;
                sub.insert(&note_password, 12)?;
                sub.insert(&remove_lock, 13)?;
                sub.insert(&separator, 14)?;
                sub.insert(&delete_note, 15)?;
                sub.insert(&delete_vault, 16)?;
                placed = true;
            } else if sub.text()? == "Edit" {
                sub.append(&find_separator)?;
                sub.append(&find_menu)?;
                sub.append(&paste_image)?;
                sub.append(&edit_note)?;
                sub.append(&side_by_side)?;
                sub.append(&copy_note)?;
                sub.append(&remove_thought_blocks)?;
                sub.append(&extract_transclude)?;
                sub.append(&extract_link)?;
            }
        }
    }
    if !placed {
        let file = Submenu::with_items(app, "File", true, &[&new_note, &new_chat, &new_repl, &save, &save_note, &save_note_as, &clone, &export_html, &import_file, &import_folder, &lock_separator, &lock_note, &note_password, &remove_lock, &separator, &delete_note, &delete_vault])?;
        file.append(&quick_capture)?;
        menu.insert(&file, 1)?;
    }
    Ok(menu)
}

/// Every command the page can call. One list, so the app and the wiring test use the same one.
fn invoke_handler<R: tauri::Runtime>() -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
            session::session_tabs,
            session::session_new_tab,
            session::session_select,
            session::session_close,
            session::session_transfer,
            session::session_note_changed,
            session::session_show_main,
            session::session_quit,
            session::session_request_quit,
            session::capture_dirty,
            session::capture_target,
            session::capture_release,
            capture::capture_open,
            capture::capture_hide,
            capture::capture_status,
            capture::capture_shortcut,
            capture::capture_hotkey,
            perf::performance_report,
            perf::performance_shown,
            content_type::content_types,
            content_type::convert_text,
            fonts::system_fonts,
            citation::ensure_citation,
            citation::entry_types,
            citation::new_reference,
            citation::prepare_citation,
            citation::update_citation_fields,
            feed::refresh_feed,
            news::open_news,
            news::headlines,
            news::fetch_headlines,
            news::keep_headline,
            news::news_feed,
            news::set_news_feed,
            files::list_dir,
            files::complete_path,
            files::view_file,
            files::view_more,
            files::view_close,
            files::pdf_unlock,
            import::import_image,
            import::import_pasted_image,
            import::import_clipboard_image,
            import::prepare_pasted_image,
            import::prepare_clipboard_image,
            import::commit_pasted_image,
            bake::bake_script,
            journal::journal,
            journal::log_entry,
            journal::set_log_entry,
            journal::set_field_task,
            calendar::open_calendar,
            calendar::render_calendar,
            llm::open_chat,
            template::new_from_template,
            template::fill_template,
            llm::llm_chat,
            llm::llm_stop,
            llm::llm_pause,
            llm::llm_write_on,
            llm::llm_write_stop,
            llm::chat_title,
            model_note::model_status,
            model_note::model_list,
            model_note::model_load,
            model_note::model_unload,
            model_note::model_prepare,
            model_note::set_chat_model,
            model_note::chat_inherited_settings,
            model_setup::setup_needed,
            model_setup::setup_state,
            model_setup::setup_search,
            model_setup::setup_look,
            model_setup::setup_projector,
            model_setup::setup_save,
            model_setup::setup_download,
            model_setup::setup_download_status,
            model_setup::setup_download_stop,
            model_setup::setup_download_resume,
            model_setup::setup_download_clear,
            llm::resolve_tool_approval,
            llm::render_chat_markdown,
            thumbnail::preview_call,
            mcp::mcp_status,
            mcp::mcp_enable,
            mcp::mcp_disable,
            mcp::mcp_set_write,
            chromium::chromium_status,
            chromium::chromium_connect,
            chromium::chromium_disconnect,
            chromium::chromium_launch,
            chromium::chromium_refresh_tabs,
            chromium::chromium_select_tab,
            chromium::chromium_list_images,
            chromium::chromium_inspect_meta,
            chromium::chromium_view_rana,
            chromium::chromium_view_ast,
            chromium::chromium_view_links,
            chromium::chromium_view_images,
            chromium::chromium_run_select_elements,
            chromium::chromium_clip_note,
            import::import_file,
            import::import_dropped,
            dictate::dictation_start,
            dictate::dictation_next,
            dictate::dictation_stop,
            dictate::dictation_cancel,
            transcribe::transcribe_recording,
            transcribe::import_recording,
            citation::doi::dragged_doi,
            citation::doi::reference_from_doi,
            citation::entries::clipboard_text,
            citation::entries::import_reference_file,
            citation::entries::import_references,
            import_text::drop_plan,
            import_text::import_text_scan,
            import_text::import_text_apply,
            links::open_external,
            vault::list_vaults,
            vault::add_vault,
            vault::forget_vault,
            vault::status,
            vault::new_scratch,
            vault::unlock_vault,
            vault::save_scratch,
            vault::lock,
            backup::list_backups,
            backup::restore_backup,
            backup::delete_backups,
            html_export::export_list,
            html_export::export_pages,
            html_export::export_html,
            note_export::note_as,
            note_export::export_note,
            note_export::copy_view_png,
            note_export::export_view_png,
            note::save_note,
            locked::lock_note,
            locked::lock_open,
            locked::keyring_new,
            locked::lock_close,
            locked::lock_change,
            locked::lock_remove,
            locked::lock_draw,
            locked::lock_keep_page,
            builtin::restore_initial_notes,
            builtin::restore_initial_note,
            builtin::retired_kept,
            note::get_note,
            note::render,
            note::open_block,
            note::live_parts,
            repl_note::repl_prompt,
            repl_note::repl_run,
            repl_note::repl_session,
            repl_note::repl_owned_chats,
            note::clone_note_command,
            note::set_bound,
            note::set_task,
            note::delete_note,
            vault::delete_vault,
            vault::set_last_viewed_file,
            vault::get_last_viewed_file,
            note::list_notes,
            note::note_meta,
            notes_panel::notes_panel_list,
            notes_panel::notes_panel_fields,
            notes_panel::notes_panel_tags,
            notes_panel::notes_panel_tag_tree,
            ui_state::ui_state_list,
            ui_state::ui_state_get,
            ui_state::ui_state_set,
            ui_state::ui_state_delete,
            batch::search_notes,
            batch::saved_searches_list,
            batch::saved_search_save,
            batch::saved_search_delete,
            batch::batch_preview,
            batch::batch_apply,
            batch::batch_logs_list,
            component::draw_component,
            note::note_label,
            note::open_note,
            note::prettify,
    ]
}

/// macOS makes a typed `"` curly where its smart quotes are on, and a curly quote is not one in Scheme or in markup. Off for
/// this app alone: a setting of its own goes over the system's. WebKit reads it when the first page is made.
#[cfg(target_os = "macos")]
fn plain_quotes() {
    use objc2_foundation::{NSString, NSUserDefaults};
    let own = NSUserDefaults::standardUserDefaults();
    for key in ["NSAutomaticQuoteSubstitutionEnabled", "WebAutomaticQuoteSubstitutionEnabled"] {
        own.setBool_forKey(false, &NSString::from_str(key));
    }
}

fn main() {
    use tauri::{Emitter, Manager};
    let context = tauri::generate_context!();
    let quick = std::env::args().any(|a| a == "--capture");
    if instance::forward(&context.config().identifier, quick) { return; }
    #[cfg(target_os = "macos")]
    plain_quotes();
    script::warm(); // build the script engine while the app starts
    tauri::Builder::default()
        .menu(build_menu)
        .on_window_event(|window, event| {
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    session::request_close(window.app_handle(), true);
                }
            }
        })
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if id == "quick-capture" { let _ = capture::open(app); return; }
            if matches!(id, "new-note" | "save" | "delete-note" | "delete-vault" | "paste-image" | "export-html" | "import-file" | "import-folder" | "remove-thought-blocks" | "new-chat" | "new-repl" | "save-note" | "save-note-as" | "clone" | "lock-note" | "note-password" | "remove-lock" | "edit-note" | "side-by-side" | "copy-note" | "extract-transclude" | "extract-link" | "find" | "find-replace" | "find-next" | "find-previous" | "find-selection") {
                let target = if app.get_webview_window("capture").is_some_and(|w| w.is_focused().unwrap_or(false)) { "capture" } else { "main" };
                let _ = app.emit_to(target, id, ());
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().with_handler(|app, _, event| {
            if event.state() == tauri_plugin_global_shortcut::ShortcutState::Pressed { capture::hotkey_pressed(app); }
        }).build())
        // served off the main thread: an image from the vault may wait for it, and the window must not
        .register_asynchronous_uri_scheme_protocol("media", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || responder.respond(media::serve(&app, request)));
        })
        .manage(vault::AppState::default())
        .manage(ui_state::UiState::new().expect("an in-memory database"))
        .manage(session::SessionState::default())
        .manage(capture::CaptureState::default())
        .manage(mcp::McpState::default())
        .setup(|app| {
            let quick = std::env::args().any(|a| a == "--capture");
            app.state::<session::SessionState>().capture_launch.store(quick, std::sync::atomic::Ordering::SeqCst);
            match instance::start(app.handle(), quick) {
                Ok(false) => {
                    app.state::<session::SessionState>().quitting.store(true, std::sync::atomic::Ordering::SeqCst);
                    app.handle().exit(0);
                    return Ok(());
                }
                Err(e) => return Err(std::io::Error::other(e).into()),
                Ok(true) => {}
            }
            if let Ok(dir) = app.path().app_data_dir() {
                // what the pages remembered of how they were left, from the last run (a file that cannot be read starts them as new)
                if let Err(e) = app.state::<ui_state::UiState>().attach(dir.join("ui-state.sqlite")) { eprintln!("could not read the interface's saved state: {e}"); }
                perf::init(dir);
            }
            capture::init(app.handle());
            if quick { capture::open(app.handle()).map_err(std::io::Error::other)?; }
            else if let Some(window) = app.get_webview_window("main") { window.show()?; }
            chromium::init(app.handle().clone());
            model_note::init(app.handle().clone());
            Ok(())
        })
        .invoke_handler(invoke_handler())
        .build(context)
        .expect("error while running Coqui")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = &event {
                if !app.state::<session::SessionState>().quitting.load(std::sync::atomic::Ordering::SeqCst) {
                    api.prevent_exit();
                    session::request_close(app, false);
                }
            }
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = &event { let _ = session::session_show_main(app.clone()); }
            if let tauri::RunEvent::Exit = event {
                session::on_exit(app);
                vault::on_exit(app);
                if let Err(e) = app.state::<ui_state::UiState>().save() { eprintln!("could not keep the interface's state: {e}"); }
            }
        });
}

//! The page and the backend meet at the command names and argument names the page writes. These tests run the real
//! command list through Tauri's test runtime, called as the page calls them, and check that every command the page
//! names is one that exists.

use serde_json::{json, Value};
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::{ipc::InvokeBody, WebviewWindow, WebviewWindowBuilder};

fn app() -> (tauri::App<MockRuntime>, WebviewWindow<MockRuntime>) {
    let app = mock_builder()
        .manage(crate::vault::AppState::default())
        .invoke_handler(crate::invoke_handler())
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
    (app, window)
}

/// One call, as `invoke(cmd, args)` makes it.
fn call(window: &WebviewWindow<MockRuntime>, cmd: &str, args: Value) -> Result<Value, Value> {
    let request = InvokeRequest {
        cmd: cmd.into(),
        callback: tauri::ipc::CallbackFn(0),
        error: tauri::ipc::CallbackFn(1),
        url: "tauri://localhost".parse().unwrap(),
        body: InvokeBody::Json(args),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_string(),
    };
    tauri::test::get_ipc_response(window, request).map(|b| b.deserialize::<Value>().unwrap()).map_err(|e| e)
}

/// Every command name the page's scripts call, from their source.
fn commands_the_page_calls() -> Vec<String> {
    let mut names = Vec::new();
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui");
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "js") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        for opener in ["invoke('", "call('"] {
            for (at, _) in text.match_indices(opener) {
                let rest = &text[at + opener.len()..];
                names.push(rest[..rest.find('\'').unwrap()].to_string());
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

#[test]
fn every_command_the_page_calls_exists() {
    let (_app, window) = app();
    let names = commands_the_page_calls();
    assert!(names.len() >= 20, "found only {names:?}");
    // the ones that would reach the user's disk or browser are only looked up, by name, in the list
    let handlers = include_str!("main.rs");
    let list = &handlers[handlers.find("generate_handler![").unwrap()..];
    let list = &list[..list.find(']').unwrap()];
    for name in &names {
        assert!(list.contains(&format!("::{name},")), "the page calls `{name}`, which is not in the command list");
    }
    // and the safe ones are really called: an unknown command is an error naming it
    let err = call(&window, "no_such_command", json!({})).unwrap_err();
    assert!(err.to_string().contains("no_such_command"), "{err}");
}

#[test]
fn the_page_can_save_open_and_render_a_note_through_the_real_commands() {
    let (_app, window) = app();
    let ok = |cmd: &str, args: Value| call(&window, cmd, args).unwrap_or_else(|e| panic!("{cmd}: {e}"));
    assert_eq!(ok("status", json!({}))["mode"], "none");
    assert_eq!(ok("new_scratch", json!({}))["mode"], "scratch");
    let types = ok("content_types", json!({}));
    assert!(types["types"].as_array().unwrap().len() >= 2 && types["default"] == "text/vnd.coqui");

    // `noteId` and `contentType` are camelCase on the page, snake_case in the command; the note itself is as saved
    let note = json!({ "id": "n1", "title": "Dune", "content": "**bold** [[Other]]", "content_type": "text/vnd.coqui", "tags": ["book"], "fields": [{ "name": "year", "text": "1965" }] });
    let saved = ok("save_note", json!({ "note": note }));
    assert_eq!(saved["content"], "**bold** [[Other]]");
    ok("save_note", json!({ "note": { "id": "n2", "title": "Other", "content": "", "tags": [], "fields": [] } }));

    let listed = ok("list_notes", json!({}));
    let labels: Vec<&str> = listed.as_array().unwrap().iter().map(|n| n["label"].as_str().unwrap()).collect();
    assert_eq!(labels, ["Annotation Template", "Baseline Font", "Chat Template", "Coqui Dark", "Coqui Default", "Dune", "Event Template", "Fixed Width Font", "How to write a note", "Journal Template", "Other", "Raw Telemetry", "Reference Template", "REPL Template", "Settings", "Sidebar", "System Font", "Tomorrow Day", "Tomorrow Night"], "builtins are in every vault");
    assert_eq!(ok("get_note", json!({ "id": "n1" }))["tags"], json!(["book"]));
    assert_eq!(ok("open_note", json!({ "title": "Dun" }))["id"], "n1");
    assert_eq!(ok("note_label", json!({ "id": "abcdef123456", "title": "" })), "Untitled (abcdef12)");

    let html = ok("render", json!({ "content": "**bold** [[Other]]", "contentType": "text/vnd.coqui", "noteId": "n1" }));
    assert!(html.as_str().unwrap().contains("<strong>bold</strong>") && html.as_str().unwrap().contains("data-target=\"Other\""), "{html}");
    assert_eq!(ok("prettify", json!({ "content": "a", "contentType": "text/vnd.coqui" })).as_str().is_some(), true);

    // a bound control and a task, as the page sends them
    ok("save_note", json!({ "note": { "id": "n3", "title": "T", "content": "* [ ] one\n", "tags": [], "fields": [] } }));
    let after = ok("set_task", json!({ "noteId": "n3", "at": 2, "done": true }));
    assert!(after["content"].as_str().unwrap().contains("[x]"), "{after}");

    // the button on an image of a file: `noteId` and `at` as the page sends them, and the image is a note afterwards
    let file = std::env::temp_dir().join(format!("coqui-wiring-{}.png", std::process::id()));
    std::fs::write(&file, b"\x89PNG wiring").unwrap();
    let text = format!("see <image path=\"{}\" alt=\"w\"/>", file.display());
    ok("save_note", json!({ "note": { "id": "n4", "title": "Pics", "content": text, "tags": [], "fields": [] } }));
    let page = ok("render", json!({ "content": text, "contentType": "text/vnd.coqui", "noteId": "n4" }));
    assert!(page.as_str().unwrap().contains("data-import-at=\"4\"") && page.as_str().unwrap().contains("data-import-note=\"n4\""), "{page}");
    let imported = ok("import_image", json!({ "noteId": "n4", "at": 4 }));
    let name = file.file_name().unwrap().to_str().unwrap();
    assert_eq!(imported["content"], format!("see <image note=\"{name}\" alt=\"w\"/>"));
    let media = ok("open_note", json!({ "title": name }));
    assert_eq!((media["media"].clone(), media["content_type"].clone()), (json!(true), json!("image/png")));
    assert_eq!(ok("list_notes", json!({})).as_array().unwrap().iter().filter(|n| n["media"] == true).count(), 1);
    assert!(call(&window, "import_image", json!({ "noteId": "n4", "at": 4 })).unwrap_err().as_str().unwrap().contains("no longer there"), "the tag is no longer an image of a file");
    assert!(call(&window, "import_image", json!({ "note_id": "n4", "at": 4 })).is_err(), "a misspelt argument must fail");
    std::fs::remove_file(&file).ok();

    // the files side, which needs no vault
    let listing = ok("list_dir", json!({ "path": env!("CARGO_MANIFEST_DIR") }));
    assert!(listing["entries"].as_array().unwrap().iter().any(|e| e["name"] == "Cargo.toml") && listing["parent"].is_string());
    let typed = format!("{}/Cargo.t", env!("CARGO_MANIFEST_DIR"));
    assert_eq!(ok("complete_path", json!({ "typed": typed }))[0]["name"], "Cargo.toml");
    assert_eq!(ok("view_file", json!({ "path": "/a/b.txt" })), Value::Null);

    // a failing command gives the page its reason as a string; an argument the page misnames is an error, not a guess
    assert_eq!(call(&window, "delete_note", json!({ "noteId": "gone" })).unwrap_err(), json!("that note is gone"));
    assert!(call(&window, "get_note", json!({ "note_id": "n1" })).is_err(), "a misspelt argument must fail");

    ok("delete_note", json!({ "noteId": "n1" }));
    assert_eq!(ok("get_note", json!({ "id": "n1" })), Value::Null);
    assert_eq!(ok("lock", json!({}))["mode"], "none");
    assert_eq!(call(&window, "list_notes", json!({})).unwrap_err(), json!("no vault is open"));
}

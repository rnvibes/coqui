//! The page and the backend meet at the command names and argument names the page writes. These tests run the real
//! command list through Tauri's test runtime, called as the page calls them, and check that every command the page
//! names is one that exists.

use serde_json::{json, Value};
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::{ipc::InvokeBody, Manager, WebviewWindow, WebviewWindowBuilder};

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
    assert_eq!(labels, ["Annotation Template", "Baseline Font", "Browser", "Calendar", "Calendars", "Catppuccin Latte", "Catppuccin Mocha", "Chat Settings", "Chat Template", "Chats", "Chromium Image List Thumbnail", "Chromium Links Thumbnail", "Chromium Read Site Thumbnail", "Chromium Select Element Thumbnail", "Chromium Select Image Thumbnail", "Components", "Concrete Slab", "Coqui Dark", "Coqui Default", "Day", "Day View", "Dracula", "Dune", "Event Template", "Everforest Dark", "Everforest Light", "Feed Template", "Files", "Fixed Width Font", "Folio", "Folio Night", "Fonts", "Gruvbox Dark", "Gruvbox Light", "Hazard Terminal", "How to write a note", "How to write scheme", "Image Thumbnail", "Journal", "Journal Template", "Kanagawa", "Library", "Media", "Month", "Month View", "Nord", "Note Field Thumbnail", "Note Thumbnail", "Notes", "One Dark", "Other", "Phosphor Bunker", "Pinned", "Raw Telemetry", "Reference Template", "REPL", "REPL Template", "Rosé Pine", "Rosé Pine Dawn", "Settings", "Sidebar Rail", "Solarized Dark", "Solarized Light", "Swiss Grid", "System", "System Font", "Templates", "Themes", "Thumbnails", "Tokyo Night", "Tomorrow Day", "Tomorrow Night", "Week", "Week View"], "builtins are in every vault");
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

/// A note locked with a password, as the page does it.
#[test]
fn a_note_is_locked_opened_saved_and_let_go_through_the_real_commands() {
    let (app, window) = app();
    let ok = |cmd: &str, args: Value| call(&window, cmd, args).unwrap_or_else(|e| panic!("{cmd}: {e}"));
    let why = |cmd: &str, args: Value| call(&window, cmd, args).unwrap_err().as_str().unwrap().to_string();
    ok("new_scratch", json!({}));
    let note = |content: &str| json!({ "id": "d", "title": "Diary", "content": content, "content_type": "text/vnd.coqui", "tags": [], "fields": [{ "name": "mood", "text": "fine" }] });
    let saved = ok("save_note", json!({ "note": note("secret\n\n* [ ] box"), "base": null }));
    assert!(why("lock_note", json!({ "noteId": "d", "base": saved["revision"], "password": "short" })).contains("at least 8"));
    let open = ok("lock_note", json!({ "noteId": "d", "base": saved["revision"], "password": "long enough" }));
    assert_eq!((open["lock"].clone(), open["content_type"].clone()), (json!("open"), json!("text/vnd.coqui")));
    let again = ok("save_note", json!({ "note": note("secret two\n\n* [ ] box"), "base": open["revision"] }));
    let drawn = ok("lock_draw", json!({ "noteId": "d" }));
    assert!(drawn["html"].as_str().unwrap().contains("secret two") && drawn["revision"] == again["revision"], "{drawn}");
    assert_eq!(ok("lock_keep_page", json!({ "noteId": "d", "revision": drawn["revision"], "html": "<p>x</p>", "text": "x", "images": [] })), json!(true));
    // a box ticked, and a field set, in the page of an open note
    assert!(ok("set_task", json!({ "noteId": "d", "at": 14, "done": true }))["content"].as_str().unwrap().contains("[x]"));
    let set = ok("set_bound", json!({ "noteId": "d", "prop": "fields.mood", "control": { "type": "text", "value": "better" } }));
    assert_eq!((set["fields"][0]["text"].clone(), set["lock"].clone()), (json!("better"), json!("open")));

    ok("lock_close", json!({ "noteId": "d" }));
    let shut = ok("get_note", json!({ "id": "d" }));
    assert_eq!((shut["lock"].clone(), shut["content"].clone(), shut["content_type"].clone()), (json!("locked"), json!(""), json!("vnd.note-encrypted")));
    assert!(shut["fields"].as_array().unwrap().is_empty());
    assert_eq!(why("save_note", json!({ "note": note("over"), "base": null })), crate::locked::LOCKED);
    assert!(call(&window, "lock_draw", json!({ "noteId": "d" })).is_err());
    assert_eq!(why("lock_open", json!({ "noteId": "d", "password": "wrong one" })), crate::locked::WRONG);
    let open = ok("lock_open", json!({ "noteId": "d", "password": "long enough" }));
    assert!(open["content"].as_str().unwrap().starts_with("secret two"));

    assert_eq!(why("lock_change", json!({ "noteId": "d", "password": "wrong one", "newPassword": "another one" })), crate::locked::WRONG);
    ok("lock_change", json!({ "noteId": "d", "password": "long enough", "newPassword": "another one" }));
    ok("lock_close", json!({ "noteId": null }));
    assert_eq!(why("lock_open", json!({ "noteId": "d", "password": "long enough" })), crate::locked::WRONG);
    let plain = ok("lock_remove", json!({ "noteId": "d", "password": "another one" }));
    assert_eq!((plain["lock"].clone(), plain["fields"][0]["text"].clone()), (Value::Null, json!("better")));
    // what is open goes with the vault
    ok("lock_note", json!({ "noteId": "d", "base": plain["revision"], "password": "long enough" }));
    ok("lock", json!({}));
    assert!(crate::vault::hold(&app.state::<crate::vault::AppState>().session).is_none());
}

/// A REPL, as the page drives it: made from its template, run with inputs, drawn by the real renderer, and asked for a chat
/// whose model is not there (so no model is loaded): the job runs for real up to the missing file, tells the page, and
/// `get` and `why` say so.
#[test]
fn a_repl_runs_through_the_real_commands_and_a_chat_that_cannot_find_its_model_says_so() {
    use tauri::Listener;
    let (app, window) = app();
    let ok = |cmd: &str, args: Value| call(&window, cmd, args).unwrap_or_else(|e| panic!("{cmd}: {e}"));
    ok("new_scratch", json!({}));
    let (tx, rx) = std::sync::mpsc::channel::<Value>();
    app.listen("repl:chat", move |e| {
        let _ = tx.send(serde_json::from_str(e.payload()).unwrap());
    });

    let made = ok("new_from_template", json!({ "template": "@:/template/repl", "title": "" }));
    let id = made["id"].as_str().unwrap().to_string();
    assert_eq!(made["content_type"], "vnd.note-repl");
    assert_eq!(ok("repl_prompt", json!({ "id": id, "lastNote": null })), "rana> ");

    let run = |input: &str| call(&window, "repl_run", json!({ "id": id, "input": input, "lastNote": null }));
    let drawn = |content: &str| ok("render", json!({ "content": content, "contentType": "vnd.note-repl", "noteId": id })).as_str().unwrap().to_string();

    // a value is a block that shows it as it is; the real renderer draws it as code, and `*` in it is not italics
    let out = run("(+ 1 2 3)").unwrap();
    assert_eq!(out["note"]["content"], "<code>\n6\n</code>");
    assert!(out["notice"].is_null() && out["chat"].is_null());
    let text = run("\"a *star* [[Link]]\"").unwrap()["note"]["content"].as_str().unwrap().to_string();
    let html = drawn(&text);
    assert!(html.contains("<pre><code>6</code></pre>"), "a value is drawn as a code block: {html}");
    assert!(html.contains("a *star* [[Link]]") && !html.contains("<em>") && !html.contains("data-target"), "verbatim, no italics, no link: {html}");

    // a page and Rana are drawn with their formatting
    let text = run("(h1 \"Report\")").unwrap()["note"]["content"].as_str().unwrap().to_string();
    assert!(text.ends_with("\n\n# Report"), "{text}");
    assert!(drawn(&text).contains("<h1>Report</h1>"), "{}", drawn(&text));
    let text = run("**bold** words").unwrap()["note"]["content"].as_str().unwrap().to_string();
    assert!(drawn(&text).contains("<strong>bold</strong>"));

    // a failure is the reason, as a string, and the log is as it was
    let err = run("(car '())").unwrap_err();
    assert!(err.as_str().is_some_and(|e| !e.is_empty()), "{err}");
    assert_eq!(ok("get_note", json!({ "id": id }))["content"], text);

    // a chat whose model is not there: the job runs for real until it looks for the file
    let out = run("(chat \"hello there\" :new-note \"Hi chat\" :model \"/no/such-model.gguf\")").unwrap();
    assert!(out["chat"]["handle"].is_string() && out["chat"]["title"] == "Hi chat", "{out}");
    let asked = format!("{text}\n\n> hello there");
    assert_eq!(out["note"]["content"], asked, "the handle is not logged, the question is");
    let handle = out["chat"]["handle"].as_str().unwrap().to_string();
    let mut told = Vec::new();
    loop {
        let e = rx.recv_timeout(std::time::Duration::from_secs(30)).expect("the page is told how the chat went");
        let status = e["status"].as_str().unwrap().to_string();
        assert_eq!((e["handle"].as_str(), e["replNoteId"].as_str()), (Some(handle.as_str()), Some(id.as_str())));
        told.push(status.clone());
        if status == "not-found" {
            assert!(e["text"].as_str().unwrap().contains("model file not found"), "{e}");
            break;
        }
        assert!(told.len() < 6, "{told:?}");
    }
    assert_eq!(told.first().map(String::as_str), Some("queued"));
    // the chat note is a real chat, with what was asked in it
    let chat = ok("open_note", json!({ "title": "Hi chat" }));
    assert_eq!(chat["content_type"], "vnd.note-chat");
    assert!(chat["content"].as_str().unwrap().contains("hello there"), "{chat}");
    assert!(chat["fields"].as_array().unwrap().iter().any(|f| f["name"] == "model" && f["text"] == "/no/such-model.gguf"));
    // and `get` says what happened, as a notice and not as a log entry; `why` gives the reason
    let got = run("(get *last-chat*)").unwrap();
    assert_eq!(got["notice"], "model-not-found");
    assert_eq!(got["note"]["content"], asked);
    let why = run("(why *last-chat*)").unwrap();
    assert!(why["note"]["content"].as_str().unwrap().contains("model file not found"), "{why}");
}

/// A reference, as the app goes through one: a vault file holding references from before the BibTeX naming is unlocked
/// and they are brought up to it; a real PDF is opened, scanned in the background, quoted (its reference is made),
/// edited in the annotate form, and cited in a note in two styles.
#[test]
fn references_are_migrated_on_unlock_then_made_edited_and_cited_through_the_real_commands() {
    let (_app, window) = app();
    let ok = |cmd: &str, args: Value| call(&window, cmd, args).unwrap_or_else(|e| panic!("{cmd}: {e}"));

    // an encrypted vault file with a reference in the old field names
    let dir = std::env::temp_dir().join(format!("coqui-wiring-cite-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let vault = dir.join("old.coqui");
    {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        let fields = [("coqui:captured-path", "/books/occupy.pdf"), ("bibtex-type", "article"), ("bibtex-title", "On Occupy"), ("bibtex-authors", "Bhagat, E.; Floury, J."), ("bibtex-year", "2003"), ("bibtex-venue", "Social Text"), ("bibtex-doi", "https://doi.org/10.1000/x1")];
        crate::note::write_note(
            &conn,
            &crate::note::NoteIn {
                id: "r1".into(),
                title: "bhagat2003".into(),
                content: "| Field | Value |\n|---|---|\n| title | <view field=\"bibtex-title\"/> |".into(),
                content_type: crate::content_type::NOTE.into(),
                tags: vec!["bibtex".into()],
                fields: fields.iter().map(|(n, t)| crate::note::FieldIn { name: (*n).into(), text: (*t).into() }).collect(),
            },
        )
        .unwrap();
        crate::model_note::tests::make_older(&conn, &[]);
        crate::app_data::delete(&conn, crate::app_data::VAULT, "format").unwrap();
        crate::db::export_encrypted(&conn, &vault, "pass phrase").unwrap();
    }

    assert_eq!(call(&window, "unlock_vault", json!({ "path": vault.to_str().unwrap(), "passphrase": "wrong" })).unwrap_err(), json!("could not unlock"));
    ok("unlock_vault", json!({ "path": vault.to_str().unwrap(), "passphrase": "pass phrase" }));
    let template = ok("get_note", json!({ "id": "builtin:template-chat" })).to_string();
    // the old numbers are let go, to the model's own, and every field a chat reads is there
    assert!(template.contains(r#""name":"model""#) && template.contains(r#""name":"max-tokens","text":"""#) && !template.contains("coqui:llm-model"), "{template}");
    assert!(template.contains(r#""name":"coqui:shell","text":"off""#), "{template}");
    let r1 = ok("get_note", json!({ "id": "r1" }));
    let field = |note: &Value, name: &str| note["fields"].as_array().unwrap().iter().find(|f| f["name"] == name).map(|f| f["text"].as_str().unwrap().to_string());
    assert_eq!(field(&r1, "author").as_deref(), Some("Bhagat, E. and Floury, J."), "{r1}");
    assert_eq!((field(&r1, "journal").as_deref(), field(&r1, "doi").as_deref(), field(&r1, "entrytype").as_deref()), (Some("Social Text"), Some("10.1000/x1"), Some("article")));
    assert_eq!(field(&r1, "bibtex-authors"), None);
    assert!(r1["content"].as_str().unwrap().contains("<view field=\"journal\"/>"), "{r1}");

    // cited in a note, in APA 7 and MLA 9
    let text = "<citation note=\"bhagat2003\" inline page=\"98\"/>\n\n<citation note=\"bhagat2003\"/>\n\n<citation note=\"bhagat2003\" format=\"mla9\"/>";
    ok("save_note", json!({ "note": { "id": "essay", "title": "Essay", "content": text, "tags": [], "fields": [] } }));
    let html = ok("render", json!({ "content": text, "contentType": "text/vnd.coqui", "noteId": "essay" })).as_str().unwrap().to_string();
    for want in ["(Bhagat &amp; Floury, 2003, p. 98)", "Bhagat, E., &amp; Floury, J. (2003).", "<em>Social Text</em>", "https://doi.org/10.1000/x1", "Bhagat, E., and J. Floury."] {
        assert!(html.contains(want), "`{want}` in {html}");
    }

    // a real PDF, named by `COQUI_WIRING_PDF` (the scan may load the local model, so it is not run by default): opened
    // (scanned, nothing written), quoted (its reference made), edited, and found again
    if let Some(pdf) = std::env::var("COQUI_WIRING_PDF").ok().filter(|p| std::path::Path::new(p).is_file()) {
        let refs = |w: &WebviewWindow<MockRuntime>| call(w, "list_notes", json!({})).unwrap().as_array().unwrap().len();
        let before = refs(&window);
        ok("prepare_citation", json!({ "path": pdf }));
        assert_eq!(refs(&window), before, "opening a file writes nothing");
        let made = ok("ensure_citation", json!({ "path": pdf }));
        assert_eq!(made["created"], true, "{made}");
        let title = made["title"].as_str().unwrap().to_string();
        assert!(made["orders"]["article"].as_array().unwrap().iter().any(|f| f == "journal") && made["types"].as_array().unwrap().len() > 5, "{made}");
        eprintln!("reference made for {pdf}: {made}");
        let mut fields: serde_json::Map<String, Value> = made["fields"].as_object().unwrap().clone();
        fields.insert("author".into(), json!("Doe, Jane"));
        fields.insert("publisher".into(), json!("Example Press"));
        let saved = ok("update_citation_fields", json!({ "title": title, "entryType": "book", "fields": fields }));
        assert_eq!((saved["entry_type"].as_str(), saved["fields"]["publisher"].as_str()), (Some("book"), Some("Example Press")), "{saved}");
        let again = ok("ensure_citation", json!({ "path": pdf }));
        assert_eq!((again["created"].as_bool(), again["title"].as_str()), (Some(false), Some(title.as_str())), "a second quote finds the same one");
        let cite = format!("<citation note=\"{title}\" narrative/>");
        let html = ok("render", json!({ "content": cite, "contentType": "text/vnd.coqui", "noteId": "essay" })).as_str().unwrap().to_string();
        assert!(html.contains("Doe"), "{html}");
    }
    ok("lock", json!({}));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_vault_is_backed_up_as_it_is_opened_and_as_it_is_closed_and_comes_back_after_its_file_is_gone() {
    let (_app, window) = app();
    let ok = |cmd: &str, args: Value| call(&window, cmd, args).unwrap_or_else(|e| panic!("{cmd}: {e}"));
    let dir = std::env::temp_dir().join(format!("coqui-wiring-backup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (vault, back) = (dir.join("v.vault.db"), dir.join("back.vault.db"));
    crate::db::export_encrypted(&crate::db::open_scratch().unwrap(), &vault, "pass phrase").unwrap();
    let open = |path: &std::path::Path| ok("unlock_vault", json!({ "path": path.to_str().unwrap(), "passphrase": "pass phrase" }));
    let backups = || {
        let sets = ok("list_backups", json!({}));
        let mine = sets.as_array().unwrap().iter().find(|s| s["vault"] == vault.to_str().unwrap()).cloned();
        mine.map_or(vec![], |s| s["backups"].as_array().unwrap().clone())
    };
    let status = open(&vault);
    assert_eq!((&status["mode"], &status["warning"]), (&json!("vault"), &Value::Null));
    assert_eq!(backups().len(), 1);
    ok("save_note", json!({ "note": { "id": "n1", "title": "Kept", "content": "", "tags": [], "fields": [] } }));
    std::thread::sleep(std::time::Duration::from_millis(1100)); // a backup is named to the second
    assert_eq!(ok("lock", json!({}))["warning"], Value::Null);
    let made = backups();
    assert_eq!(made.len(), 2);

    std::fs::remove_file(&vault).unwrap();
    assert_eq!(backups().len(), 2, "the backups do not go with the vault");
    // not `delete_vault` and `restore_backup` themselves: those also write the user's list of vaults
    let root = crate::backup::root(window.app_handle()).unwrap();
    crate::backup::restore(&root, std::path::Path::new(made[0]["file"].as_str().unwrap()), &back).unwrap();
    assert_eq!(open(&back)["mode"], "vault");
    assert_eq!(ok("get_note", json!({ "id": "n1" }))["title"], "Kept");
    ok("delete_backups", json!({ "vault": vault.to_str().unwrap() }));
    assert!(backups().is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn vault_tabs_scope_commands_and_capture_without_replacing_scratch() {
    let app = mock_builder()
        .manage(crate::vault::AppState::default())
        .manage(crate::session::SessionState::default())
        .invoke_handler(crate::invoke_handler())
        .build(mock_context(noop_assets())).unwrap();
    let main = WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
    let ok = |cmd: &str, args: Value| call(&main, cmd, args).unwrap_or_else(|e| panic!("{cmd}: {e}"));
    let a = ok("session_new_tab", json!({}));
    ok("new_scratch", json!({ "vaultId": a }));
    let note = json!({ "id": "same-id", "title": "Idea", "content": "from A", "tags": [], "fields": [] });
    ok("save_note", json!({ "vaultId": a, "note": note }));
    let b = ok("session_new_tab", json!({}));
    ok("new_scratch", json!({ "vaultId": b }));
    assert!(ok("get_note", json!({ "vaultId": b, "id": "same-id" })).is_null());
    assert_eq!(ok("get_note", json!({ "vaultId": a, "id": "same-id" }))["content"], "from A");
    assert_eq!(ok("capture_target", json!({}))["id"], b);
    ok("capture_dirty", json!({ "dirty": true }));
    ok("session_select", json!({ "id": a }));
    assert_eq!(ok("capture_target", json!({}))["id"], b, "switching tabs never redirects a draft");
    assert!(call(&main, "session_close", json!({ "id": a, "discard": false })).is_err(), "scratch notes require an explicit discard");
    assert!(call(&main, "get_note", json!({ "vaultId": "closed", "id": "same-id" })).is_err(), "an unknown destination never falls back to the active vault");
    let capture = WebviewWindowBuilder::new(&app, "capture", Default::default()).build().unwrap();
    assert!(call(&capture, "get_note", json!({ "vaultId": a, "id": "same-id" })).is_err(), "capture cannot read another tab");
    assert!(call(&capture, "session_transfer", json!({ "source": a, "destination": b, "ids": ["same-id"], "moveNotes": true })).is_err(), "only the main app can transfer");
    ok("session_transfer", json!({ "source": a, "destination": b, "ids": ["same-id"], "moveNotes": true }));
    assert!(ok("get_note", json!({ "vaultId": a, "id": "same-id" })).is_null());
    assert_eq!(ok("get_note", json!({ "vaultId": b, "id": "same-id" }))["content"], "from A");
}

#[test]
fn capture_makes_a_scratch_destination_and_draft_preview_does_not_save() {
    let app = mock_builder()
        .manage(crate::vault::AppState::default())
        .manage(crate::session::SessionState::default())
        .invoke_handler(crate::invoke_handler())
        .build(mock_context(noop_assets())).unwrap();
    let main = WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
    let ok = |cmd: &str, args: Value| call(&main, cmd, args).unwrap_or_else(|e| panic!("{cmd}: {e}"));
    let target = ok("capture_target", json!({}));
    assert_eq!(target["mode"], "scratch");
    let id = &target["id"];
    let draft = json!({ "id": "draft", "title": "Captured", "content": "**preview** <script>(note-title *self*)</script>", "content_type": "text/vnd.coqui", "tags": [], "fields": [] });
    let html = ok("render", json!({ "vaultId": id, "content": draft["content"], "draft": draft, "contentType": "text/vnd.coqui", "noteId": "draft" }));
    assert!(html.as_str().unwrap().contains("<strong>preview</strong>"), "{html}");
    assert!(html.as_str().unwrap().contains("Captured"), "draft scripts see their unsaved note: {html}");
    assert!(ok("get_note", json!({ "vaultId": id, "id": "draft" })).is_null(), "preview never creates a note");
    ok("capture_dirty", json!({ "dirty": true }));
    ok("lock", json!({ "vaultId": id }));
    assert!(call(&main, "new_scratch", json!({ "vaultId": id })).is_err(), "a fresh scratch vault cannot redirect a retained draft");
    assert!(call(&main, "unlock_vault", json!({ "vaultId": id, "path": "/different-vault", "passphrase": "unused" })).unwrap_err().as_str().unwrap().contains("capture draft"));
    assert!(call(&main, "capture_target", json!({})).is_err(), "a locked draft stays bound to its destination");
    ok("capture_dirty", json!({ "dirty": false }));
    ok("capture_release", json!({}));
    let scratch = ok("capture_target", json!({}));
    assert_eq!(scratch["mode"], "scratch");
    assert_ne!(scratch["id"], *id);
}

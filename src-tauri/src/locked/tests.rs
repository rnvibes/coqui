use crate::vault::AppState;
use super::*;
use crate::markup::Vault;
use crate::note::{render_page, ConnVault};

const CANARY: &str = "CANARY-91bd";
const PASSWORD: &str = "correct horse";

fn put(conn: &Connection, title: &str, t: &str, content: &str, fields: &[(&str, &str)]) {
    let fields = fields.iter().map(|(n, v)| FieldIn { name: n.to_string(), text: v.to_string() }).collect();
    write_note(conn, &NoteIn { id: title.into(), title: title.into(), content: content.into(), content_type: t.into(), tags: vec!["t".into()], fields }).unwrap();
}

fn session() -> Session {
    let conn = crate::db::open_scratch().unwrap();
    crate::builtin::seed(&conn).unwrap();
    Session { conn, path: None, pages: Default::default(), last_viewed_file: None, safe_mode: false, open: Default::default() }
}

fn locked(content: &str) -> (Session, Key) {
    let s = session();
    put(&s.conn, "Diary", types::NOTE, content, &[("mood", CANARY), ("coqui:permissions", "mcp chat")]);
    let key = test_lock(&s.conn, "Diary", PASSWORD);
    (s, key)
}

fn again(key: &Key) -> Key {
    Key { salt: key.salt.clone(), bytes: key.bytes.clone() }
}

/// Every value of every row of every table, as text.
fn everything(conn: &Connection) -> String {
    let tables: Vec<String> = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
    let mut out = String::new();
    for table in tables {
        let mut stmt = conn.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let n = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for i in 0..n {
                out.push_str(&match row.get_ref(i).unwrap() {
                    rusqlite::types::ValueRef::Text(t) | rusqlite::types::ValueRef::Blob(t) => String::from_utf8_lossy(t).into_owned(),
                    other => format!("{other:?}"),
                });
                out.push('\n');
            }
        }
    }
    out
}

#[test]
fn nothing_a_note_says_is_in_the_vault_once_it_is_locked() {
    let s = session();
    put(&s.conn, "Other", types::NOTE, "", &[]);
    put(&s.conn, "Diary", types::NOTE, &format!("{CANARY} [[Other]] [[{CANARY}-link]] <script>(note:read \"{CANARY}-dep\" :title) (note-query :has-tag \"{CANARY}\")</script>"), &[("mood", CANARY)]);
    let _ = crate::deps::refresh_note(&s.conn, "Diary");
    assert!(everything(&s.conn).contains(&format!("{CANARY}-link")));
    test_lock(&s.conn, "Diary", PASSWORD);
    let all = everything(&s.conn);
    assert!(!all.contains(CANARY) && !all.contains(PASSWORD), "{all}");
    let n = load_note(&s.conn, "Diary").unwrap().unwrap();
    assert_eq!((n.title.as_str(), n.content.as_str(), n.content_type.as_str(), n.lock), ("Diary", "", types::ENCRYPTED, Some("locked")));
    assert_eq!(n.tags, ["t"]);
}

#[test]
fn only_its_password_opens_it_and_it_comes_back_as_it_was() {
    let text = format!("{CANARY} é 漢\n\n* [ ] box");
    let (mut s, key) = locked(&text);
    let block = block(&s.conn, "Diary").unwrap();
    assert!(Key::of("Correct horse", &block.salt).unwrap().inner(&block).is_none());
    assert!(s.open_note("Diary").is_none());
    s.open.add("Diary", Key::of(PASSWORD, &block.salt).unwrap());
    let n = s.open_note("Diary").unwrap();
    assert_eq!((n.content.as_str(), n.content_type.as_str()), (text.as_str(), types::NOTE));
    assert_eq!(n.fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["coqui:permissions", "mood"]);
    // locking again
    s.open.0.clear();
    assert!(s.open_note("Diary").is_none());
    assert_eq!(unlock(&s.conn, "Diary", &Key::of("nope nope", &block.salt).unwrap()).unwrap_err(), WRONG);
    unlock(&s.conn, "Diary", &key).unwrap();
    let n = load_note(&s.conn, "Diary").unwrap().unwrap();
    assert_eq!((n.content.as_str(), n.content_type.as_str(), n.lock, n.fields.len()), (text.as_str(), types::NOTE, None, 2));
    assert_eq!(s.conn.query_row("SELECT data IS NULL FROM notes WHERE id = 'Diary'", [], |r| r.get::<_, bool>(0)), Ok(true));
}

#[test]
fn a_part_changed_or_put_in_the_place_of_another_does_not_open() {
    let (s, key) = locked("x");
    let good = block(&s.conn, "Diary").unwrap();
    let mut bytes = B64.decode(&good.source.data).unwrap();
    bytes[0] ^= 1;
    assert!(key.inner(&Block { source: Sealed { data: B64.encode(bytes), ..good.source.clone() }, ..good.clone() }).is_none());
    assert!(key.unseal("page", &good.source).is_none());
    assert!(key.unseal("source", &Sealed { nonce: "short".into(), ..good.source.clone() }).is_none());
    // the same text twice is not the same twice
    assert_ne!(key.seal("source", b"x".to_vec()).unwrap(), key.seal("source", b"x".to_vec()).unwrap());
}

#[test]
fn a_save_is_encrypted_and_refused_when_the_note_is_not_open() {
    let (mut s, key) = locked("first");
    let note = |content: &str, title: &str| NoteIn { id: "Diary".into(), title: title.into(), content: content.into(), content_type: types::NOTE.into(), tags: vec![], fields: vec![FieldIn { name: "mood".into(), text: CANARY.into() }] };
    assert_eq!(s.save(&note(CANARY, "Diary")).unwrap_err(), LOCKED);
    s.open.add("Diary", key);
    let saved = s.save(&note(&format!("{CANARY} [[Diary]]"), "Journal of mine")).unwrap();
    assert!(saved.content.contains("[[Journal of mine]]"), "a link to itself follows: {}", saved.content);
    assert_eq!(saved.fields[0].text, CANARY);
    assert!(!everything(&s.conn).contains(CANARY));
    assert_eq!(s.open_note("Diary").unwrap().content, saved.content);
    assert!(s.save(&NoteIn { content_type: types::CSS.into(), ..note("x", "J") }).is_err());
    assert!(s.save(&NoteIn { fields: vec![FieldIn { name: "title".into(), text: "x".into() }], ..note("x", "J") }).is_err());
    assert_eq!(s.open_note("Diary").unwrap().content, saved.content, "what is refused changes nothing");
}

#[test]
fn nothing_else_writes_a_locked_note_or_makes_one() {
    let (s, _) = locked("x");
    let was = block(&s.conn, "Diary").unwrap();
    let with = |content: &str, t: &str| write_note(&s.conn, &NoteIn { id: "Diary".into(), title: "Diary".into(), content: content.into(), content_type: t.into(), tags: vec![], fields: vec![] });
    assert_eq!(with("over", types::NOTE).unwrap_err(), LOCKED);
    assert_eq!(with("over", types::ENCRYPTED).unwrap_err(), LOCKED);
    assert_eq!(with("", types::PLAIN).unwrap_err(), LOCKED);
    assert!(crate::note::bind_set(&s.conn, "Diary", "content", "over").is_err());
    assert!(crate::note::toggle_task(&s.conn, "Diary", 0, true).is_err());
    assert!(crate::note::clone_note(&s.conn, "Diary", "Copy").is_err());
    // its title and tags can be
    with("", types::ENCRYPTED).unwrap();
    assert_eq!(block(&s.conn, "Diary").unwrap(), was);
    let fresh = NoteIn { id: "n".into(), title: "n".into(), content: String::new(), content_type: types::ENCRYPTED.into(), tags: vec![], fields: vec![] };
    assert!(write_note(&s.conn, &fresh).is_err());
    assert!(!types::ALL.iter().any(|(t, _)| *t == types::ENCRYPTED));
}

#[test]
fn no_other_note_sees_it_locked_or_open() {
    let (mut s, key) = locked(&format!("<wbr/>{CANARY}"));
    s.open.add("Diary", key);
    let pages = [
        "{{Diary}} <view note=\"Diary\"/> <view note=\"Diary\" field=\"mood\"/>",
        "<script>(note:read \"Diary\" :content)</script> <script>(note:read \"Diary\" :mood)</script>",
        "<script>(note-search \"CANARY\")</script>",
    ];
    for page in pages {
        put(&s.conn, "Reader", types::NOTE, page, &[]);
        for html in [render_page(Some(&s.conn), page, types::NOTE, Some("Reader")), render_page(Some(&s.conn), page, types::NOTE, Some("Diary"))] {
            assert!(!html.contains(CANARY), "{html}");
        }
    }
    assert!(render_page(Some(&s.conn), "{{Diary}}", types::NOTE, Some("Reader")).contains("Locked note"));
    // nor a chat or an MCP client, though its permissions name them
    let vault = ConnVault::new(&s.conn);
    assert!(!crate::audience::Restricted::new(&vault, "mcp").visible("Diary"));
    assert!(!crate::audience::Restricted::new(&vault, "chat").visible("Diary"));
}

#[test]
fn what_may_not_be_locked_is_not() {
    let s = session();
    put(&s.conn, "css", types::CSS, "x", &[]);
    put(&s.conn, "global", types::NOTE, "x", &[("coqui:global-script-decl", "true")]);
    put(&s.conn, "@:/mine", types::NOTE, "x", &[]);
    let key = Key::new(PASSWORD).unwrap();
    for id in ["css", "global", "@:/mine", "builtin:settings", "nothing"] {
        let base = load_note(&s.conn, id).unwrap().map_or(0, |n| n.revision);
        assert!(lock(&s.conn, id, base, &key).is_err(), "{id}");
    }
    put(&s.conn, "n", types::NOTE, "x", &[]);
    assert_eq!(lock(&s.conn, "n", 99, &key).unwrap_err(), crate::note::CHANGED_SINCE);
    assert!(long_enough("short").is_err());
    assert_eq!(load_note(&s.conn, "n").unwrap().unwrap().content, "x");
}

#[test]
fn another_password_takes_the_place_of_the_first() {
    let (mut s, key) = locked(CANARY);
    s.open.add("Diary", again(&key));
    let revision = load_note(&s.conn, "Diary").unwrap().unwrap().revision;
    assert!(keep_page(&s, "Diary", revision, "<p>drawn</p>", "drawn", &[]).unwrap());
    let new = Key::new("another one").unwrap();
    rekey(&s.conn, "Diary", &key, &new).unwrap();
    let block = block(&s.conn, "Diary").unwrap();
    assert!(Key::of(PASSWORD, &block.salt).unwrap().inner(&block).is_none() && key.inner(&block).is_none());
    assert_eq!(Key::of("another one", &block.salt).unwrap().inner(&block).unwrap().content, CANARY);
    assert!(String::from_utf8(new.unseal("page", block.page.as_ref().unwrap()).unwrap().to_vec()).unwrap().contains("drawn"));
    assert!(s.open_note("Diary").is_none(), "the old key opens it no more");
}

#[test]
fn the_drawn_page_is_of_what_was_saved_last_and_of_no_other_note() {
    let (mut s, key) = locked(&format!("{CANARY} {{{{Other}}}} <image note=\"pic\"/> <image note=\"shy\"/>"));
    put(&s.conn, "Other", types::NOTE, "someone else's words", &[]);
    for (title, words) in [("pic", ""), ("shy", "none")] {
        s.conn.execute("INSERT INTO notes (id, title, content_type, created, modified, data) VALUES (?1, ?1, 'image/png', '', '', x'89504e47')", [title]).unwrap();
        s.conn.execute("INSERT INTO note_field (note_id, name, ord, value_type, value_text) VALUES (?1, 'coqui:permissions', 0, 'text', ?2)", [title, words]).unwrap();
    }
    s.open.add("Diary", again(&key));
    let note = s.open_note("Diary").unwrap();
    let html = crate::html_export::page_alone(&s.conn, &note, false).unwrap();
    assert!(html.contains(CANARY) && html.contains("data-image=\"pic\""), "{html}");
    assert!(!html.contains("someone else"), "{html}");
    let images = ["pic".to_string(), "shy".to_string()];
    assert!(!keep_page(&s, "Diary", note.revision - 1, &html, "", &images).unwrap(), "it was saved since");
    assert!(keep_page(&s, "Diary", note.revision, &html, "", &images).unwrap());
    let kept = block(&s.conn, "Diary").unwrap();
    let page: serde_json::Value = serde_json::from_slice(&key.unseal("page", kept.page.as_ref().unwrap()).unwrap()).unwrap();
    assert!(page["images"]["pic"].as_str().unwrap().starts_with("data:image/png;base64,") && page["images"].get("shy").is_none());
    assert!(!everything(&s.conn).contains(CANARY));
    // a save lets it go; a save that changes nothing of it does not matter here
    s.save(&NoteIn { id: "Diary".into(), title: "Diary".into(), content: "new".into(), content_type: types::NOTE.into(), tags: vec![], fields: vec![] }).unwrap();
    assert!(block(&s.conn, "Diary").unwrap().page.is_none());
}

#[test]
fn its_own_page_shows_it_while_it_is_open() {
    let (mut s, key) = locked("text <view field=\"mood\"/>");
    s.open.add("Diary", key);
    let state = AppState::default();
    *crate::vault::hold(&state.session) = Some(s);
    let app = tauri::test::mock_builder().manage(state).build(tauri::test::mock_context(tauri::test::noop_assets())).unwrap();
    let draw = || tauri::async_runtime::block_on(crate::note::render(crate::session::VaultState::default_for(app.handle()), "text <view field=\"mood\"/>".into(), Some(types::NOTE.into()), Some("Diary".into()), None)).unwrap();
    assert!(draw().contains(CANARY));
    tauri::async_runtime::block_on(lock_close(crate::session::VaultState::default_for(app.handle()), None)).unwrap();
    assert!(!draw().contains(CANARY));
}

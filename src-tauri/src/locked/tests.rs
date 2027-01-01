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
    assert!(n.tags.is_empty(), "a locked note shows no tags: {:?}", n.tags);
    // `mood` is not a `coqui:` field: its name is inside the lock too
    assert!(n.fields.is_empty(), "{:?}", n.fields.iter().map(|f| &f.name).collect::<Vec<_>>());
}

#[test]
fn a_coqui_field_keeps_its_name_outside_the_lock_and_its_value_inside_unless_the_app_needs_it() {
    let s = session();
    put(&s.conn, "Clip", types::NOTE, "x", &[("coqui:origin", CANARY), ("coqui:permissions", "mcp")]);
    test_lock(&s.conn, "Clip", PASSWORD);
    let n = load_note(&s.conn, "Clip").unwrap().unwrap();
    let shown: Vec<_> = n.fields.iter().map(|f| (f.name.as_str(), f.text.as_str())).collect();
    assert_eq!(shown, [("coqui:origin", ""), ("coqui:permissions", "mcp")]);
    assert!(!everything(&s.conn).contains(CANARY));
}

#[test]
fn a_locked_note_is_not_in_the_vault_for_a_query_and_its_tags_come_back_with_the_lock() {
    let (mut s, _) = locked("text");
    put(&s.conn, "Plain", types::NOTE, "x", &[]);
    let found = |conn: &Connection, q: &crate::query::Query| {
        let (sql, params) = crate::query::compile(q);
        let mut stmt = conn.prepare(&sql).unwrap();
        stmt.query_map(rusqlite::params_from_iter(params), |r| r.get::<_, String>(0)).unwrap().map(|r| r.unwrap()).collect::<Vec<_>>()
    };
    let all = found(&s.conn, &crate::query::Query::default());
    assert!(all.contains(&"Plain".to_string()) && !all.contains(&"Diary".to_string()), "{all:?}");
    let asked = crate::query::Query { conds: vec![crate::query::Cond::Type(types::ENCRYPTED.into())], ..Default::default() };
    assert_eq!(found(&s.conn, &asked), ["Diary"]);
    // open, it has its tag again
    let block = block(&s.conn, "Diary").unwrap();
    s.open.add("Diary", Key::of(PASSWORD, &block.salt).unwrap());
    assert_eq!(s.open_note("Diary").unwrap().tags, ["t"]);
}

#[test]
fn a_member_says_its_keyring_in_a_field_and_has_its_tag_back_when_open() {
    let (s, ring) = with_ring();
    s.save(&tagged("Ward", "secret", &[RING, "mine"])).unwrap();
    let shown = load_note(&s.conn, "Ward").unwrap().unwrap();
    assert!(shown.tags.is_empty());
    assert_eq!(shown.fields.iter().map(|f| (f.name.as_str(), f.text.as_str())).collect::<Vec<_>>(), [(KEYRING_FIELD, ring.as_str())]);
    let open = s.open_note("Ward").unwrap();
    assert_eq!(open.tags, ["Clinic", "mine"]);
    assert!(open.fields.is_empty(), "{:?}", open.fields.iter().map(|f| &f.name).collect::<Vec<_>>());
    // saved again with the tags as shown, it is in the keyring still; without the keyring's, it is out
    s.save(&NoteIn { tags: open.tags.clone(), ..tagged("Ward", "more", &[]) }).unwrap();
    assert_eq!(s.open_note("Ward").unwrap().content, "more");
    assert_eq!(members(&s.conn, &ring, RING).unwrap(), 1);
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
    s.open.clear();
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

// ---- keyrings (design/KEYRING.design.md) -------------------------------------------------------------------------------

const RING: &str = "Clinic";

fn tagged(id: &str, content: &str, tags: &[&str]) -> NoteIn {
    NoteIn { id: id.into(), title: id.into(), content: content.into(), content_type: types::NOTE.into(), tags: tags.iter().map(|t| t.to_string()).collect(), fields: vec![] }
}

/// A session with an unlocked keyring, and the id of the keyring note.
fn with_ring() -> (Session, String) {
    let mut s = session();
    let by = Key::new(PASSWORD).unwrap();
    let (id, key) = make_keyring(&s.conn, RING, &by).unwrap();
    s.open.rings.insert(id.clone(), key);
    (s, id)
}

/// The keyring's key, as its password unwraps it.
fn unlock_ring(s: &mut Session, id: &str, password: &str) -> Result<(), String> {
    let block = ring_block(&s.conn, id)?;
    let key = unwrap_ring(&block, &Key::of(password, &block.salt)?)?;
    s.open.rings.insert(id.into(), key);
    Ok(())
}

#[test]
fn a_note_given_a_keyrings_tag_is_locked_with_it_and_nothing_it_says_is_left() {
    let (s, _) = with_ring();
    write_note(&s.conn, &tagged("Ward", "", &[])).unwrap();
    s.save(&tagged("Ward", &format!("{CANARY} [[Other]]"), &[RING])).unwrap();
    // a note never saved before joins too, its text never written plain
    s.save(&tagged("Fresh", &format!("{CANARY}-fresh"), &[RING])).unwrap();
    let all = everything(&s.conn);
    assert!(!all.contains(CANARY) && !all.contains(PASSWORD), "{all}");
    for id in ["Ward", "Fresh"] {
        let n = s.note(id).unwrap().unwrap();
        assert_eq!((n.lock, n.keyring.as_deref()), (Some("open"), Some(RING)), "{id}");
        assert!(n.content.starts_with(CANARY), "{id}: {}", n.content);
        assert_eq!(load_note(&s.conn, id).unwrap().unwrap().content_type, types::ENCRYPTED);
    }
}

#[test]
fn the_tag_is_refused_while_the_keyring_is_locked_and_anywhere_but_the_page() {
    let (mut s, _) = with_ring();
    s.open.clear();
    write_note(&s.conn, &tagged("Ward", "plain", &[])).unwrap();
    assert!(s.save(&tagged("Ward", "plain", &[RING])).unwrap_err().contains("unlock the keyring \"Clinic\""));
    // a script, MCP or an import writes with write_note, which never leaves a plain note with a keyring's tag
    assert!(write_note(&s.conn, &tagged("Ward", "plain", &[RING])).unwrap_err().contains("locked with that keyring"));
    assert!(load_note(&s.conn, "Ward").unwrap().unwrap().tags.is_empty());
}

#[test]
fn a_note_is_in_one_keyring_at_most() {
    let (mut s, _) = with_ring();
    let (other, key) = make_keyring(&s.conn, "Home", &Key::new(PASSWORD).unwrap()).unwrap();
    s.open.rings.insert(other, key);
    assert!(s.save(&tagged("Ward", "x", &[RING, "Home"])).unwrap_err().contains("one keyring only"));
}

#[test]
fn locking_any_member_locks_the_whole_keyring_and_its_password_opens_it_again() {
    let (mut s, ring) = with_ring();
    s.save(&tagged("A", "first", &[RING])).unwrap();
    s.save(&tagged("B", "second", &[RING])).unwrap();
    close(&mut s, Some("A")).unwrap();
    for id in ["A", "B"] {
        let n = s.note(id).unwrap().unwrap();
        assert_eq!((n.lock, n.content.as_str()), (Some("locked"), ""), "{id}");
    }
    assert_eq!(s.note(&ring).unwrap().unwrap().lock, Some("locked"));
    assert!(s.save(&tagged("A", "changed", &[RING])).is_err(), "a locked member cannot be saved");
    assert_eq!(unlock_ring(&mut s, &ring, "not the password").unwrap_err(), WRONG_RING);
    unlock_ring(&mut s, &ring, PASSWORD).unwrap();
    assert_eq!(s.note("B").unwrap().unwrap().content, "second");
    assert_eq!(s.note(&ring).unwrap().unwrap().lock, Some("open"));
}

#[test]
fn removing_the_tag_leaves_the_keyring_and_the_note_is_plain_again() {
    let (s, _) = with_ring();
    s.save(&tagged("Ward", "kept", &[RING, "t"])).unwrap();
    s.save(&tagged("Ward", "kept and changed", &["t"])).unwrap();
    let n = load_note(&s.conn, "Ward").unwrap().unwrap();
    assert_eq!((n.content.as_str(), n.content_type.as_str(), n.lock, n.tags), ("kept and changed", types::NOTE, None, vec!["t".to_string()]));
}

#[test]
fn a_note_locked_with_its_own_password_moves_into_the_keyring() {
    let (mut s, ring) = with_ring();
    put(&s.conn, "Diary", types::NOTE, CANARY, &[]);
    let own = test_lock(&s.conn, "Diary", "its own one");
    s.open.add("Diary", own);
    s.save(&tagged("Diary", CANARY, &["t", RING])).unwrap();
    close(&mut s, Some(&ring)).unwrap();
    s.open.notes.clear();
    unlock_ring(&mut s, &ring, PASSWORD).unwrap();
    assert_eq!(s.note("Diary").unwrap().unwrap().content, CANARY, "the keyring's password opens it now");
}

#[test]
fn a_keyring_with_members_is_not_deleted_or_renamed() {
    let (s, ring) = with_ring();
    s.save(&tagged("Ward", "x", &[RING])).unwrap();
    assert!(crate::note::delete_row(&s.conn, &ring).unwrap_err().contains("has notes in it"));
    let renamed = NoteIn { id: ring.clone(), title: "Elsewhere".into(), content: String::new(), content_type: types::KEYRING.into(), tags: vec![], fields: vec![] };
    assert!(s.save(&renamed).unwrap_err().contains("keeps its name"));
    // its own text can be written, and once it is empty it can go
    s.save(&NoteIn { title: RING.into(), content: "what this keyring is for".into(), ..renamed.clone() }).unwrap();
    s.save(&tagged("Ward", "x", &[])).unwrap();
    crate::note::delete_row(&s.conn, &ring).unwrap();
}

#[test]
fn a_keyring_is_made_only_by_making_one() {
    let s = session();
    write_note(&s.conn, &tagged("Ward", "", &[RING])).unwrap();
    assert!(make_keyring(&s.conn, RING, &Key::new(PASSWORD).unwrap()).err().unwrap().contains("tagged \"Clinic\" already"));
    assert_eq!(write_note(&s.conn, &NoteIn { content_type: types::KEYRING.into(), ..tagged("Other", "", &[]) }).unwrap_err(), KEYRING_MADE);
    let (ring, _) = make_keyring(&s.conn, "Home", &Key::new(PASSWORD).unwrap()).unwrap();
    assert_eq!(write_note(&s.conn, &NoteIn { content_type: types::NOTE.into(), ..tagged(&ring, "", &[]) }).unwrap_err(), KEYRING_MADE, "nor unmade by saving");
}

#[test]
fn changing_the_keyrings_password_wraps_its_key_again_and_touches_no_member() {
    let (mut s, ring) = with_ring();
    s.save(&tagged("Ward", "inside", &[RING])).unwrap();
    let member_before: Vec<u8> = s.conn.query_row("SELECT data FROM notes WHERE id = 'Ward'", [], |r| r.get(0)).unwrap();
    let mut block = ring_block(&s.conn, &ring).unwrap();
    let key = unwrap_ring(&block, &Key::of(PASSWORD, &block.salt).unwrap()).unwrap();
    let new = Key::new("a new password").unwrap();
    block.salt = new.salt.clone();
    block.key = new.seal("ring", key.bytes.to_vec()).unwrap();
    put_ring_block(&s.conn, &ring, &block).unwrap();
    close(&mut s, Some(&ring)).unwrap();
    assert_eq!(unlock_ring(&mut s, &ring, PASSWORD).unwrap_err(), WRONG_RING);
    unlock_ring(&mut s, &ring, "a new password").unwrap();
    assert_eq!(s.note("Ward").unwrap().unwrap().content, "inside");
    let member_after: Vec<u8> = s.conn.query_row("SELECT data FROM notes WHERE id = 'Ward'", [], |r| r.get(0)).unwrap();
    assert_eq!(member_before, member_after);
}

#[test]
fn a_member_is_hidden_as_any_locked_note_is() {
    let (s, _) = with_ring();
    s.save(&tagged("Ward", &format!("{CANARY} secret"), &[RING])).unwrap();
    assert!(crate::search::search_in(&s.conn, CANARY, 10, false).unwrap().is_empty());
    let listed = crate::notes_panel::list_in(&s.conn, "title", false, true).unwrap();
    assert!(listed.iter().any(|n| n.title == "Ward" && n.locked));
    assert!(listed.iter().any(|n| n.title == RING && n.icon.as_deref() == Some("keyhole") && !n.locked), "a keyring is marked by its icon");
}

// ---- images in keyrings -----------------------------------------------------------------------------------------------

const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\nCANARY-picture-bytes";

/// An image kept in the vault, as an import keeps one: its bytes, and their hash.
fn picture(conn: &Connection, title: &str) {
    write_note(conn, &tagged(title, "", &[])).unwrap();
    conn.execute(
        "UPDATE notes SET content_type = 'image/png', data = ?1, data_hash = ?2 WHERE id = ?3",
        rusqlite::params![PICTURE, crate::import::sha256_hex(PICTURE), title],
    )
    .unwrap();
}

fn image_note(title: &str, tags: &[&str], fields: &[(&str, &str)]) -> NoteIn {
    NoteIn {
        id: title.into(),
        title: title.into(),
        content: String::new(),
        content_type: "image/png".into(),
        tags: tags.iter().map(|t| t.to_string()).collect(),
        fields: fields.iter().map(|(n, v)| FieldIn { name: n.to_string(), text: v.to_string() }).collect(),
    }
}

#[test]
fn an_image_given_a_keyrings_tag_is_locked_with_it_bytes_and_hash_and_all() {
    let (mut s, ring) = with_ring();
    picture(&s.conn, "Wound");
    assert!(everything(&s.conn).contains("CANARY-picture-bytes"));
    s.save(&image_note("Wound", &[RING], &[("caption", "left heel, day 3")])).unwrap();
    let all = everything(&s.conn);
    assert!(!all.contains("CANARY-picture-bytes") && !all.contains(&crate::import::sha256_hex(PICTURE)) && !all.contains("left heel"), "{all}");
    assert!(is_sealed_image(&s.conn, "Wound"));
    assert_eq!(crate::import::image_of(&s.conn, "Wound").unwrap(), None, "never served at the address a page keeps for good");
    let n = s.note("Wound").unwrap().unwrap();
    assert_eq!((n.media, n.content_type.as_str(), n.lock), (true, "image/png", Some("open")));
    assert_eq!(s.sealed_image("Wound"), Some(("image/png".to_string(), PICTURE.to_vec())));
    close(&mut s, Some(&ring)).unwrap();
    assert_eq!(s.sealed_image("Wound"), None, "not while its keyring is locked");
}

#[test]
fn a_member_images_caption_can_change_and_its_bytes_stay() {
    let (s, _) = with_ring();
    picture(&s.conn, "Wound");
    s.save(&image_note("Wound", &[RING], &[])).unwrap();
    s.save(&image_note("Wound", &[RING], &[("caption", "day 4")])).unwrap();
    assert_eq!(s.sealed_image("Wound").unwrap().1, PICTURE);
    assert!(s.note("Wound").unwrap().unwrap().fields.iter().any(|f| f.name == "caption" && f.text == "day 4"));
}

#[test]
fn an_image_that_leaves_its_keyring_is_its_picture_again_hash_and_all() {
    let (s, _) = with_ring();
    picture(&s.conn, "Wound");
    s.save(&image_note("Wound", &[RING, "t"], &[])).unwrap();
    s.save(&image_note("Wound", &["t"], &[])).unwrap();
    assert_eq!(crate::import::image_of(&s.conn, "Wound").unwrap(), Some(("image/png".to_string(), PICTURE.to_vec())));
    let hash: Option<String> = s.conn.query_row("SELECT data_hash FROM notes WHERE id = 'Wound'", [], |r| r.get(0)).unwrap();
    assert_eq!(hash.as_deref(), Some(crate::import::sha256_hex(PICTURE).as_str()), "so the same picture imported again is found");
    let n = load_note(&s.conn, "Wound").unwrap().unwrap();
    assert_eq!((n.media, n.lock, n.tags), (true, None, vec!["t".to_string()]));
}

#[test]
fn an_image_can_be_locked_with_a_password_of_its_own_and_unlocked_again() {
    let mut s = session();
    picture(&s.conn, "Wound");
    let base = load_note(&s.conn, "Wound").unwrap().unwrap().revision;
    let key = Key::new(PASSWORD).unwrap();
    lock(&s.conn, "Wound", base, &key).unwrap();
    let all = everything(&s.conn);
    assert!(!all.contains("CANARY-picture-bytes") && !all.contains(&crate::import::sha256_hex(PICTURE)), "{all}");
    assert!(is_sealed_image(&s.conn, "Wound"), "a page shows it from the address that is never kept");
    assert_eq!(s.sealed_image("Wound"), None, "not while it is locked");
    s.open.add("Wound", again(&key));
    assert_eq!(s.sealed_image("Wound"), Some(("image/png".to_string(), PICTURE.to_vec())));
    let page = render_page(Some(&s.conn), "<image note=\"Wound\"/>", types::NOTE, None);
    assert!(page.contains("data-locked-note=\"Wound\"") && !page.contains("/note/"), "{page}");
    unlock(&s.conn, "Wound", &key).unwrap();
    assert_eq!(crate::import::image_of(&s.conn, "Wound").unwrap(), Some(("image/png".to_string(), PICTURE.to_vec())));
    let hash: Option<String> = s.conn.query_row("SELECT data_hash FROM notes WHERE id = 'Wound'", [], |r| r.get(0)).unwrap();
    assert_eq!(hash.as_deref(), Some(crate::import::sha256_hex(PICTURE).as_str()));
}

#[test]
fn a_page_shows_a_member_image_from_the_address_that_is_never_kept() {
    let (s, _) = with_ring();
    picture(&s.conn, "Wound");
    s.save(&image_note("Wound", &[RING], &[])).unwrap();
    let page = render_page(Some(&s.conn), "<image note=\"Wound\"/>", types::NOTE, None);
    assert!(page.contains(&crate::media::sealed_url(&load_note(&s.conn, "Wound").unwrap().unwrap().id)) && !page.contains("/note/"), "{page}");
    assert!(page.contains("data-locked-note=\"Wound\""), "marked, for the page to put the box to unlock it in its place: {page}");
}

#[test]
fn a_note_locked_before_ranas_type_was_renamed_opens_and_unlocks_as_rana() {
    let (s, key) = locked("**x**");
    let mut b = block(&s.conn, "Diary").unwrap();
    let text = String::from_utf8(key.unseal("source", &b.source).unwrap().to_vec()).unwrap();
    assert!(text.contains(types::NOTE));
    b.source = key.seal("source", text.replace(types::NOTE, types::NOTE_BEFORE).into_bytes()).unwrap();
    put_block(&s.conn, "Diary", &b).unwrap();
    let shell = || load_note(&s.conn, "Diary").unwrap().unwrap();
    assert_eq!(opened(shell(), &b, &key).unwrap().content_type, types::NOTE);
    unlock(&s.conn, "Diary", &key).unwrap();
    assert_eq!((shell().content_type.as_str(), shell().content.as_str()), (types::NOTE, "**x**"));
}

//! What Coqui draws, kept as files: the page of every shipped note, and of the documents in `snapshots/inputs`, in a
//! vault with a few notes of its own. Moving the markup and the scripts into the `rana` crate must not change a byte
//! of any of them. `SNAPSHOT_BLESS=1 cargo test snapshot` writes what is drawn now, to be read over before it is kept.

use crate::note::{write_note, NoteIn};
use crate::note::FieldIn;

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/snapshots");

fn put(conn: &rusqlite::Connection, id: &str, title: &str, content: &str, tags: &[&str], fields: &[(&str, &str)]) {
    write_note(
        conn,
        &NoteIn {
            id: id.into(),
            title: title.into(),
            content: content.into(),
            content_type: crate::content_type::NOTE.into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            fields: fields.iter().map(|(n, t)| FieldIn { name: n.to_string(), text: t.to_string() }).collect(),
        },
    )
    .unwrap();
}

/// The shipped notes, and a few of the vault's own for the inputs to link to, include and query.
fn vault() -> rusqlite::Connection {
    let conn = crate::db::open_scratch().unwrap();
    crate::builtin::seed(&conn).unwrap();
    put(&conn, "goku", "Goku", "The **elder** son of nobody in particular.", &["Saiyan"], &[("power-level", "9000")]);
    put(&conn, "gohan", "Gohan", "Links to [[Goku]].", &["Saiyan", "Student"], &[("power-level", "9001"), ("pride", "")]);
    put(&conn, "fan", "Fan", "I like [[Goku]].", &[], &[]);
    conn
}

/// Each page to keep: its file name, and what it is drawn from.
fn pages(conn: &rusqlite::Connection) -> Vec<(String, String, String, Option<String>)> {
    let mut out = Vec::new();
    for b in crate::builtin::BUILTINS {
        let name = format!("pages/builtin/{}.html", b.id.trim_start_matches("builtin:"));
        out.push((name, b.content.to_string(), b.content_type.to_string(), Some(b.id.to_string())));
    }
    let mut inputs: Vec<_> = std::fs::read_dir(format!("{DIR}/inputs"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "rana"))
        .collect();
    inputs.sort();
    for path in inputs {
        let stem = path.file_stem().unwrap().to_string_lossy().to_string();
        let content = std::fs::read_to_string(&path).unwrap();
        // drawn as a note of the vault, so its scripts have a note in scope
        put(conn, &format!("input-{stem}"), &format!("Input {stem}"), &content, &[], &[]);
        out.push((format!("pages/inputs/{stem}.html"), content, crate::content_type::NOTE.to_string(), Some(format!("input-{stem}"))));
    }
    out
}

#[test]
fn snapshot_pages_are_drawn_as_kept() {
    let conn = vault();
    let bless = std::env::var("SNAPSHOT_BLESS").is_ok_and(|v| v == "1");
    let mut wrong = Vec::new();
    for (name, content, content_type, id) in pages(&conn) {
        let html = crate::note::render_page(Some(&conn), &content, &content_type, id.as_deref());
        let path = format!("{DIR}/{name}");
        if bless {
            std::fs::create_dir_all(std::path::Path::new(&path).parent().unwrap()).unwrap();
            std::fs::write(&path, &html).unwrap();
            continue;
        }
        match std::fs::read_to_string(&path) {
            Ok(kept) if kept == html => {}
            Ok(_) => wrong.push(format!("{name} is drawn differently (SNAPSHOT_BLESS=1 to see the difference in git)")),
            Err(_) => wrong.push(format!("{name} has no snapshot yet")),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

//! Notes that ship with the app. Each is seeded into a vault as an ordinary
//! note with a fixed id, only when it is missing: the user's edits are never
//! overwritten, and renaming it does not bring the original back.

use rusqlite::{Connection, OptionalExtension};

use crate::note::{write_note, NoteIn};

pub struct Builtin {
    pub id: &'static str,
    pub title: &'static str,
    pub content: &'static str,
}

pub const BUILTINS: &[Builtin] = &[
    Builtin {
        id: "builtin:how-to-write",
        title: "How to write a note",
        content: include_str!("../../examples/how-to-write.coqui"),
    },
    Builtin {
        id: "builtin:settings",
        title: "@:/settings",
        content: include_str!("../../examples/settings.coqui"),
    },
];

/// The `meta` key that records the user deleted this built-in note.
pub fn deleted_key(id: &str) -> String {
    format!("builtin_deleted:{id}")
}

/// Add any built-in note the vault does not have. A note that already has the
/// id is left alone, and so is a vault where another note holds the title. One the
/// user deleted is not brought back: deleting it left a mark in `meta`.
pub fn seed(conn: &Connection) -> Result<(), String> {
    for b in BUILTINS {
        let have_id: Option<String> = conn
            .query_row("SELECT id FROM notes WHERE id = ?1", [b.id], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        if have_id.is_some() {
            continue;
        }
        let deleted: Option<String> = conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [deleted_key(b.id)], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        if deleted.is_some() {
            continue;
        }
        let title_taken: Option<String> = conn
            .query_row("SELECT id FROM notes WHERE title = ?1", [b.title], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        if title_taken.is_some() {
            continue;
        }
        write_note(
            conn,
            &NoteIn { id: b.id.into(), title: b.title.into(), content: b.content.into(), tags: vec![], fields: vec![], content_type: crate::content_type::NOTE.into() },
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::{find_note_id, load_note};

    fn guide() -> &'static Builtin {
        &BUILTINS[0]
    }

    #[test]
    fn a_new_vault_gets_the_guide_and_can_open_it_by_title() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        let id = find_note_id(&conn, "How to write a note").unwrap();
        assert_eq!(id, guide().id);
        assert_eq!(load_note(&conn, &id).unwrap().unwrap().content, guide().content);
        // a unique prefix works too
        assert_eq!(find_note_id(&conn, "How to").unwrap(), guide().id);
    }

    #[test]
    fn a_deleted_guide_is_not_brought_back() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        crate::note::remove_note(&conn, guide().id).unwrap();
        seed(&conn).unwrap();
        assert!(load_note(&conn, guide().id).unwrap().is_none());
    }

    #[test]
    fn the_guides_own_links_resolve_to_itself() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        let (resolved, dangling): (i64, i64) = conn
            .query_row(
                "SELECT count(dst_id), count(*) - count(dst_id) FROM note_edge WHERE src_id = ?1",
                [guide().id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        // four links name the guide itself (two as tags, two in double brackets) and one names a note that does not exist;
        // the URL is not an edge, and the examples inside code tags are not links
        assert_eq!((resolved, dangling), (4, 1));
    }

    #[test]
    fn seeding_again_changes_nothing_and_keeps_the_users_edits() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        write_note(
            &conn,
            &NoteIn { id: guide().id.into(), title: "How to write a note".into(), content: "my own version".into(), tags: vec![], fields: vec![], content_type: crate::content_type::NOTE.into() },
        )
        .unwrap();
        seed(&conn).unwrap();
        let n: i64 = conn.query_row("SELECT count(*) FROM notes", [], |r| r.get(0)).unwrap();
        assert_eq!(n, BUILTINS.len() as i64);
        assert_eq!(load_note(&conn, guide().id).unwrap().unwrap().content, "my own version");
    }

    #[test]
    fn a_renamed_guide_is_not_brought_back() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        write_note(
            &conn,
            &NoteIn { id: guide().id.into(), title: "Note cheat sheet".into(), content: guide().content.into(), tags: vec![], fields: vec![], content_type: crate::content_type::NOTE.into() },
        )
        .unwrap();
        seed(&conn).unwrap();
        let n: i64 = conn.query_row("SELECT count(*) FROM notes", [], |r| r.get(0)).unwrap();
        assert_eq!(n, BUILTINS.len() as i64);
        assert!(find_note_id(&conn, "How to write a note").is_err());
    }

    #[test]
    fn a_note_that_already_has_the_title_is_left_alone() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(
            &conn,
            &NoteIn { id: "mine".into(), title: "How to write a note".into(), content: "mine".into(), tags: vec![], fields: vec![], content_type: crate::content_type::NOTE.into() },
        )
        .unwrap();
        seed(&conn).unwrap();
        let n: i64 = conn.query_row("SELECT count(*) FROM notes", [], |r| r.get(0)).unwrap();
        assert_eq!(n, BUILTINS.len() as i64);
        assert_eq!(load_note(&conn, "mine").unwrap().unwrap().content, "mine");
    }

    #[test]
    fn the_guide_parses_cleanly_and_shows_its_examples_as_typed() {
        let p = crate::markup::parse_full(guide().content);
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        let html = crate::node::to_html(&p.tree);
        // examples inside code tags and backticks are text, never live tags
        assert!(html.contains("&lt;transclude note=&quot;Dose table&quot;/&gt;"));
        assert!(html.contains("<code>&lt;link to=&quot;No such note yet&quot;/&gt;</code>"));
        assert!(!html.contains("<transclude"));
        // the live examples are real links
        assert!(html.contains("<a data-target=\"How to write a note\">this guide</a>"));
        assert!(html.contains("<a href=\"https://example.com\">a website</a>"));
        assert!(html.contains("<th>You type</th>"));
        assert!(html.contains("<blockquote>"));
        assert!(html.contains("<ol><li>one</li><li>two<ul><li>a bullet inside two</li>"));
        assert!(html.contains("<li data-task=\"done\"><label><input type=\"checkbox\" data-task-at=\"") && html.contains("checked=\"\"") && html.contains("> open the guide</label></li>"));
        assert!(html.contains("user_profile_id, 2 * 3 = 6 and x &lt; y stay exactly as typed"));
    }
}

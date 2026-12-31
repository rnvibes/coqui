//! Baking a draft script: `<script draft>` makes text for the note and shows it in a box with a button. Pressing the
//! button keeps the text: the script stays, now `<script draft disabled>` (it runs no more), and what it made follows it
//! as the note's own text, to be edited like anything written by hand. The note is saved with the change.
//!
//! What is kept is what the box showed: the page is built again the way a reader's is, and the text is taken from the
//! box of that script, not made by another path.

use rusqlite::Connection;

use crate::node::Node;
use crate::note::{load_note, write_note_refreshing, ConnVault, FieldIn, NoteIn, NoteOut};

/// The text in the box of the draft whose opening tag is at `at`, or why there is none.
fn box_text(node: &Node, at: usize) -> Option<Result<String, String>> {
    let Node::Element { tag, attrs, children } = node else {
        return match node {
            Node::Fragment(kids) => kids.iter().find_map(|k| box_text(k, at)),
            Node::Rana(r) => crate::tree::kids(r).find_map(|k| box_text(k, at)),
            _ => None,
        };
    };
    if tag == "div" && attrs.iter().any(|(k, v)| k == "data-draft-at" && *v == at.to_string()) {
        return Some(match children.first() {
            Some(Node::Element { tag, children, .. }) if tag == "pre" => Ok(text_of(children)),
            Some(Node::Element { tag, children, .. }) if tag == "div" => Err(crate::markup::problem::message(children)),
            _ => Err("this draft script made nothing".to_string()),
        });
    }
    children.iter().find_map(|k| box_text(k, at))
}

fn text_of(nodes: &[Node]) -> String {
    nodes
        .iter()
        .map(|n| match n {
            Node::Text(t) => t.clone(),
            Node::Fragment(k) | Node::Element { children: k, .. } => text_of(k),
            Node::Rana(r) => crate::tree::kids(r).map(std::slice::from_ref).map(text_of).collect(),
        })
        .collect()
}

/// Keep what the draft script at `at` in the note made, as the note's text after it.
pub fn bake_in(conn: &Connection, note_id: &str, at: usize) -> Result<NoteOut, String> {
    let note = load_note(conn, note_id)?.ok_or_else(|| "that note is gone".to_string())?;
    if !crate::content_type::is_markup(&note.content_type) {
        return Err("this note has no draft scripts".into());
    }
    let src = &note.content;
    let parsed = crate::markup::parse_full(src);
    let Some(draft) = parsed.drafts.iter().find(|d| d.open.start == at) else {
        return Err("that draft script is no longer there: the note has changed since it was shown".into());
    };
    if draft.disabled {
        return Err("this draft script has been kept already".into());
    }
    // the text goes under the script: it must stand on lines of its own
    let line_start = src[..at].rfind('\n').map_or(0, |i| i + 1);
    let line_end = src[draft.end..].find('\n').map_or(src.len(), |i| draft.end + i);
    if !src[line_start..at].trim().is_empty() || !src[draft.end..line_end].trim().is_empty() {
        return Err("a draft script must stand on lines of its own, so what it makes can go under it".into());
    }

    // built as a reader's page is: the box of this script holds the text
    let mut tree = crate::content_type::page(src, &note.content_type);
    let vault = ConnVault::new(conn);
    let mut stack = crate::markup::root_stack(Some(note_id));
    crate::markup::resolve(&mut tree, &vault, Some(note_id), &mut stack);
    let text = match box_text(&tree, at) {
        Some(Ok(t)) => t,
        Some(Err(why)) => return Err(why),
        None => return Err("that draft script is no longer there: the note has changed since it was shown".into()),
    };
    let text = text.trim_end_matches('\n');
    if text.trim().is_empty() {
        return Err("this draft script made nothing".into());
    }

    // the script stays, with `disabled`; its text follows it
    let open = &src[draft.open.clone()];
    let disabled_open = format!("{} disabled>", open[..open.len() - 1].trim_end());
    let rest = src[draft.end..].trim_start_matches([' ', '\t']);
    let content = format!("{}{}{}\n\n{}{}", &src[..draft.open.start], disabled_open, &src[draft.open.end..draft.end], text, rest);
    write_note_refreshing(
        conn,
        &NoteIn {
            id: note.id.clone(),
            title: note.title.clone(),
            content,
            content_type: note.content_type.clone(),
            tags: note.tags.clone(),
            fields: note.fields.iter().map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect(),
        },
    )?;
    load_note(conn, note_id)?.ok_or_else(|| "that note is gone".to_string())
}

/// The button on a draft script's box.
#[tauri::command(async)]
pub fn bake_script(state: crate::session::VaultState, note_id: String, at: usize) -> Result<NoteOut, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    bake_in(&session.conn, &note_id, at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content_type::NOTE;

    fn save(conn: &Connection, id: &str, content: &str) {
        crate::note::write_note(conn, &NoteIn { id: id.into(), title: id.into(), content: content.into(), content_type: NOTE.into(), tags: vec![], fields: vec![] }).unwrap();
    }

    const TABLE: &str = "<script draft>\n(table (tr (th \"n\") (th \"n x 2\")) (map (lambda (n) (tr (td n) (td (* n 2)))) '(1 2 10)))\n</script>";

    #[test]
    fn a_draft_makes_a_table_that_is_kept_as_text_under_the_script() {
        let conn = crate::db::open_scratch().unwrap();
        save(&conn, "N", &format!("before\n\n{TABLE}\n\nafter"));
        // the page shows the text and the button's data
        let html = crate::note::render_page(Some(&conn), &load_note(&conn, "N").unwrap().unwrap().content, NOTE, Some("N"));
        assert!(html.contains("class=\"draft\"") && html.contains("data-bake-note=\"N\"") && html.contains("| n  | n x 2 |"), "{html}");

        let at = crate::markup::parse_full(&load_note(&conn, "N").unwrap().unwrap().content).drafts[0].open.start;
        let baked = bake_in(&conn, "N", at).unwrap();
        assert_eq!(
            baked.content,
            "before\n\n<script draft disabled>\n(table (tr (th \"n\") (th \"n x 2\")) (map (lambda (n) (tr (td n) (td (* n 2)))) '(1 2 10)))\n</script>\n\n| n  | n x 2 |\n|----|-------|\n| 1  | 2     |\n| 2  | 4     |\n| 10 | 20    |\n\nafter"
        );
        // what is kept is a table of the note's own now, and the script no longer runs or shows
        let html = crate::note::render_page(Some(&conn), &baked.content, NOTE, Some("N"));
        assert!(html.contains("<table>") && !html.contains("class=\"draft\""), "{html}");
        // it cannot be kept twice
        let again = crate::markup::parse_full(&baked.content).drafts[0].open.start;
        assert!(bake_in(&conn, "N", again).unwrap_err().contains("kept already"));
    }

    #[test]
    fn a_draft_that_gives_text_keeps_that_text() {
        let conn = crate::db::open_scratch().unwrap();
        save(&conn, "N", "<script draft>\n(string-join (map (lambda (n) (format :string \"| %d | %d |\" n n)) '(1 2)) \"\\n\")\n</script>");
        let content = load_note(&conn, "N").unwrap().unwrap().content;
        let at = crate::markup::parse_full(&content).drafts[0].open.start;
        let baked = bake_in(&conn, "N", at).unwrap();
        assert!(baked.content.ends_with("</script>\n\n| 1 | 1 |\n| 2 | 2 |"), "{}", baked.content);
    }

    #[test]
    fn what_cannot_be_kept_says_why_and_changes_nothing() {
        let conn = crate::db::open_scratch().unwrap();
        // a page with no spelling in a note
        save(&conn, "A", "<script draft>\n(img :src \"x.png\")\n</script>");
        let content = load_note(&conn, "A").unwrap().unwrap().content;
        let at = crate::markup::parse_full(&content).drafts[0].open.start;
        assert!(bake_in(&conn, "A", at).unwrap_err().contains("`<img>` cannot be written"));
        let html = crate::note::render_page(Some(&conn), &content, NOTE, Some("A"));
        assert!(html.contains("cannot be written") && !html.contains("data-bake-at"), "no button for a draft that cannot be kept: {html}");
        // a script that fails
        save(&conn, "B", "<script draft>\n(nope)\n</script>");
        let content = load_note(&conn, "B").unwrap().unwrap().content;
        let at = crate::markup::parse_full(&content).drafts[0].open.start;
        assert!(bake_in(&conn, "B", at).is_err());
        // not on lines of its own
        save(&conn, "C", "word <script draft>\n\"x\"\n</script>");
        let content = load_note(&conn, "C").unwrap().unwrap().content;
        let at = crate::markup::parse_full(&content).drafts[0].open.start;
        assert!(bake_in(&conn, "C", at).unwrap_err().contains("lines of its own"));
        // a position that is no draft, a note that is gone
        assert!(bake_in(&conn, "C", 1).unwrap_err().contains("no longer there"));
        assert!(bake_in(&conn, "gone", 0).unwrap_err().contains("gone"));
        assert_eq!(load_note(&conn, "C").unwrap().unwrap().content, content);
    }

    #[test]
    fn a_draft_sees_what_the_scripts_above_it_defined() {
        let conn = crate::db::open_scratch().unwrap();
        save(&conn, "N", "<script>\n(define (twice n) (* n 2))\n</script>\n\n<script draft>\n(number->string (twice 21))\n</script>");
        let content = load_note(&conn, "N").unwrap().unwrap().content;
        let at = crate::markup::parse_full(&content).drafts[0].open.start;
        assert!(bake_in(&conn, "N", at).unwrap().content.ends_with("</script>\n\n42"));
    }

    #[test]
    fn a_disabled_script_runs_nothing_and_shows_nothing() {
        let conn = crate::db::open_scratch().unwrap();
        let html = crate::note::render_page(Some(&conn), "a\n\n<script disabled>\n\"shown?\"\n</script>\n\nb", NOTE, Some("N"));
        assert!(!html.contains("shown?"), "{html}");
    }
}

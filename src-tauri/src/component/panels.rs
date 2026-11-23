//! The two top-level sidebar panels that list one kind of note each: Chats (`sidebar.chats`) and the Library
//! (`sidebar.library`: references, each with the annotations made on it).

use rusqlite::params;

use super::{CQComponent, Cx};
use crate::node::Node;

fn icon(name: &str) -> Node {
    Node::el_attrs("span", vec![("class", format!("ph ph-{name}")), ("aria-hidden", "true".into())], vec![])
}

/// A link that opens the note `id`.
fn note_link(label: &str, id: &str) -> Node {
    Node::el_attrs("a", vec![("href", "#".into()), ("data-id", id.to_string())], vec![Node::text(label)])
}

/// What to call note `id` in a list.
fn label_for(cx: &Cx, id: &str, title: &str) -> String {
    cx.scene
        .refs
        .iter()
        .find(|r| r.id == id)
        .map(|r| r.label.clone())
        .unwrap_or_else(|| if title.trim().is_empty() { id.to_string() } else { title.to_string() })
}

fn head(title: &str, button: Option<Node>) -> Node {
    let mut kids = vec![Node::el("strong", vec![Node::text(title)])];
    kids.extend(button);
    Node::el_attrs("div", vec![("class", "side-head".into())], kids)
}

fn empty(text: &str) -> Node {
    Node::el_attrs("li", vec![("class", "side-empty".into())], vec![Node::text(text)])
}

/// The Chats panel: a New chat action and the chats, newest first.
pub struct ChatsPanel;

impl CQComponent for ChatsPanel {
    fn name(&self) -> &'static str {
        "chats-panel"
    }
    fn params(&self) -> &'static [&'static str] {
        &["icon"]
    }
    fn draw(&self, cx: &Cx) -> Result<Node, String> {
        let new_btn = Node::el_attrs(
            "a",
            vec![
                ("href", "#".into()),
                ("role", "button".into()),
                ("class", "side-btn".into()),
                ("data-chat-action", "new".into()),
                ("title", "Start a new chat".into()),
            ],
            vec![icon("plus"), Node::text(" New chat")],
        );
        let mut stmt = cx
            .scene
            .conn
            .prepare("SELECT id, title FROM notes WHERE content_type = ?1 ORDER BY modified DESC, title COLLATE NOCASE ASC")
            .map_err(|e| e.to_string())?;
        let chats: Vec<(String, String)> = stmt
            .query_map(params![crate::content_type::LLM], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?
            .flatten()
            .collect();
        let items: Vec<Node> = if chats.is_empty() {
            vec![empty("No chats yet. Click New chat.")]
        } else {
            chats
                .iter()
                .map(|(id, title)| Node::el("li", vec![icon("chat"), Node::text(" "), note_link(&label_for(cx, id, title), id)]))
                .collect()
        };
        Ok(Node::el_attrs(
            "div",
            vec![("class", "side-panel".into()), ("data-location", cx.location.to_string())],
            vec![head("Chats", Some(new_btn)), Node::el_attrs("ul", vec![("class", "side-list".into())], items)],
        ))
    }
}

/// One reference as the Library lists it: the note, and its entry's author, year and title.
struct Reference {
    id: String,
    title: String,
    cite: crate::citation::Citation,
}

/// The Library panel: every reference, with the annotations made on it under it, and the annotations that name none.
pub struct LibraryPanel;

impl LibraryPanel {
    fn references(cx: &Cx) -> Result<Vec<Reference>, String> {
        let field = |name: &str| format!("(SELECT value_text FROM note_field f WHERE f.note_id = n.id AND f.name = '{name}' ORDER BY f.ord LIMIT 1)");
        let sql = format!(
            "SELECT n.id, n.title, COALESCE({a}, ''), COALESCE({y}, ''), COALESCE({t}, '')
             FROM notes n
             WHERE EXISTS (SELECT 1 FROM note_tag g WHERE g.note_id = n.id AND g.tag = 'bibtex')
               AND NOT EXISTS (SELECT 1 FROM note_tag g WHERE g.note_id = n.id AND g.tag = ?1)
             ORDER BY 3 COLLATE NOCASE, 4, n.title COLLATE NOCASE",
            a = field("author"),
            y = field("year"),
            t = field("bibtex-title"),
        );
        let mut stmt = cx.scene.conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![crate::template::TEMPLATE_TAG], |r| {
                let (id, title, author, year, name): (String, String, String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?);
                let cite = crate::citation::Citation::from_note_fields(&title, [("author", author.as_str()), ("year", year.as_str()), ("bibtex-title", name.as_str())]);
                Ok(Reference { id, title, cite })
            })
            .map_err(|e| e.to_string())?
            .flatten()
            .collect();
        Ok(rows)
    }

    /// The annotations tagged `tag`, newest first, as `(id, title)`.
    fn annotations(cx: &Cx, tag: Option<&str>) -> Result<Vec<(String, String)>, String> {
        let sql = "SELECT n.id, n.title FROM notes n
                   WHERE EXISTS (SELECT 1 FROM note_tag g WHERE g.note_id = n.id AND g.tag = 'annotation')
                     AND (?1 IS NOT NULL AND EXISTS (SELECT 1 FROM note_tag g WHERE g.note_id = n.id AND g.tag = ?1)
                          OR ?1 IS NULL AND NOT EXISTS (SELECT 1 FROM note_tag g JOIN notes r ON r.title = g.tag
                                                        JOIN note_tag b ON b.note_id = r.id AND b.tag = 'bibtex'
                                                        WHERE g.note_id = n.id))
                   ORDER BY n.modified DESC";
        let mut stmt = cx.scene.conn.prepare(sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![tag], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?
            .flatten()
            .collect();
        Ok(rows)
    }
}

fn annotation_list(cx: &Cx, notes: &[(String, String)]) -> Node {
    Node::el_attrs(
        "ul",
        vec![("class", "side-list side-nested".into())],
        notes.iter().map(|(id, title)| Node::el("li", vec![icon("highlighter"), Node::text(" "), note_link(&label_for(cx, id, title), id)])).collect(),
    )
}

impl CQComponent for LibraryPanel {
    fn name(&self) -> &'static str {
        "library-panel"
    }
    fn params(&self) -> &'static [&'static str] {
        &["icon"]
    }
    fn draw(&self, cx: &Cx) -> Result<Node, String> {
        let references = Self::references(cx)?;
        let mut items: Vec<Node> = Vec::new();
        for r in &references {
            // `Fu (2008) — A Study`: who and when, as a citation names them, then the work
            let shown = crate::citation::short_label(&r.cite);
            let title = if r.cite.has("title") { r.cite.field("title") } else { r.title.as_str() };
            let label = if shown.trim().is_empty() { title.to_string() } else { format!("{} — {title}", shown.trim()) };
            let notes = Self::annotations(cx, Some(&r.title))?;
            let entry = if notes.is_empty() {
                Node::el("li", vec![icon("book-bookmark"), Node::text(" "), note_link(&label, &r.id)])
            } else {
                let summary = Node::el(
                    "summary",
                    vec![icon("book-bookmark"), Node::text(" "), note_link(&label, &r.id), Node::el_attrs("span", vec![("class", "side-count".into())], vec![Node::text(notes.len().to_string())])],
                );
                Node::el("li", vec![Node::el_attrs("details", vec![("class", "side-ref".into())], vec![summary, annotation_list(cx, &notes)])])
            };
            items.push(entry);
        }
        if references.is_empty() {
            items.push(empty("No references yet. Annotate a file and its reference is made for you."));
        }
        let mut children = vec![
            head("Library", None),
            Node::el_attrs("ul", vec![("class", "side-list".into())], items),
        ];
        let loose = Self::annotations(cx, None)?;
        if !loose.is_empty() {
            children.push(Node::el_attrs(
                "section",
                vec![("class", "side-section".into())],
                vec![Node::el_attrs("div", vec![("class", "side-title".into())], vec![Node::text("Other annotations")]), annotation_list(cx, &loose)],
            ));
        }
        Ok(Node::el_attrs("div", vec![("class", "side-panel".into()), ("data-location", cx.location.to_string())], children))
    }
}

#[cfg(test)]
mod tests {
    use crate::note::{write_note, FieldIn, NoteIn};

    fn put(conn: &rusqlite::Connection, id: &str, title: &str, tags: &[&str], fields: &[(&str, &str)], ct: &str) {
        write_note(
            conn,
            &NoteIn {
                id: id.into(),
                title: title.into(),
                content: String::new(),
                content_type: ct.into(),
                tags: tags.iter().map(|t| t.to_string()).collect(),
                fields: fields.iter().map(|(n, t)| FieldIn { name: n.to_string(), text: t.to_string() }).collect(),
            },
        )
        .unwrap();
    }

    #[test]
    fn chats_panel_lists_chats_with_a_new_action() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        put(&conn, "c1", "Planning chat", &[], &[], crate::content_type::LLM);
        let scene = crate::component::Scene::new(&conn, false).unwrap();
        let html = crate::node::to_html(&scene.draw("sidebar.chats"));
        assert!(html.contains(r#"data-chat-action="new""#) && html.contains(">Planning chat</a>"), "{html}");
        let notes = crate::node::to_html(&scene.draw("sidebar.notes"));
        assert!(!notes.contains(">Planning chat</a>"), "chats must not be in the Notes panel: {notes}");
    }

    #[test]
    fn library_lists_references_with_their_annotations() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        put(&conn, "r1", "jaynes2003", &["bibtex"], &[("author", "Jaynes, E. T."), ("year", "2003"), ("bibtex-title", "Probability Theory")], crate::content_type::NOTE);
        put(&conn, "a1", "A quote", &["annotation", "jaynes2003"], &[], crate::content_type::NOTE);
        put(&conn, "a2", "A stray quote", &["annotation"], &[], crate::content_type::NOTE);
        let scene = crate::component::Scene::new(&conn, false).unwrap();
        let html = crate::node::to_html(&scene.draw("sidebar.library"));
        assert!(!html.contains("render error") && !html.contains("not allowed"), "{html}");
        assert!(html.contains("Probability Theory") && html.contains("(2003)"), "{html}");
        assert!(html.contains(">A quote</a>") && html.contains(">A stray quote</a>"), "{html}");
        assert!(html.contains("Other annotations"), "{html}");
        // the template reference is not a reference
        assert!(!html.contains("@:/template/reference"), "{html}");
        let notes = crate::node::to_html(&scene.draw("sidebar.notes"));
        assert!(!notes.contains(">A quote</a>"), "annotations must not be in the Notes panel: {notes}");
    }
}

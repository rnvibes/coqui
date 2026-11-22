//! The REPL sidebar panel (`sidebar.repl`).
//!
//! Lists REPL sessions (`text/x-coqui-repl`, newest first), offers a one-click New REPL action
//! (`data-repl-action="new"`), and links to the REPL error log (`@:/tmp/log/repl`) when present.

use rusqlite::params;

use super::{CQComponent, Cx};
use crate::node::Node;

pub struct ReplPanel;

impl CQComponent for ReplPanel {
    fn name(&self) -> &'static str {
        "repl-panel"
    }

    fn params(&self) -> &'static [&'static str] {
        &["icon"]
    }

    fn draw(&self, cx: &Cx) -> Result<Node, String> {
        let mut children: Vec<Node> = Vec::new();

        // Header + New REPL action
        let new_btn = Node::el_attrs(
            "a",
            vec![
                ("href", "#".into()),
                ("role", "button".into()),
                ("class", "repl-btn".into()),
                ("data-repl-action", "new".into()),
                ("title", "Create a new REPL session".into()),
            ],
            vec![
                Node::el_attrs(
                    "span",
                    vec![("class", "ph ph-plus".into()), ("aria-hidden", "true".into())],
                    vec![],
                ),
                Node::text(" New REPL"),
            ],
        );
        children.push(Node::el_attrs(
            "div",
            vec![("class", "repl-head".into())],
            vec![Node::el("strong", vec![Node::text("REPL")]), new_btn],
        ));

        // REPL sessions sorted by most recently updated
        let mut stmt = cx
            .scene
            .conn
            .prepare(
                "SELECT id, title FROM notes
                 WHERE content_type = ?1
                 ORDER BY modified DESC, title COLLATE NOCASE ASC",
            )
            .map_err(|e| e.to_string())?;
        let sessions: Vec<(String, String)> = stmt
            .query_map(params![crate::content_type::REPL], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?
            .flatten()
            .collect();

        let session_items: Vec<Node> = if sessions.is_empty() {
            vec![Node::el_attrs(
                "li",
                vec![("class", "repl-empty".into())],
                vec![Node::text("No REPL sessions yet. Click New REPL or run :repl.")],
            )]
        } else {
            sessions
                .into_iter()
                .map(|(id, title)| {
                    let label = cx
                        .scene
                        .refs
                        .iter()
                        .find(|r| r.id == id)
                        .map(|r| r.label.clone())
                        .unwrap_or_else(|| if title.trim().is_empty() { id.clone() } else { title });
                    let icon = Node::el_attrs(
                        "span",
                        vec![("class", "ph ph-terminal".into()), ("aria-hidden", "true".into())],
                        vec![],
                    );
                    let link = Node::el_attrs(
                        "a",
                        vec![("href", "#".into()), ("data-id", id)],
                        vec![Node::text(label)],
                    );
                    Node::el("li", vec![icon, Node::text(" "), link])
                })
                .collect()
        };

        children.push(Node::el_attrs(
            "section",
            vec![("class", "repl-section".into())],
            vec![
                Node::el_attrs("div", vec![("class", "repl-section-title".into())], vec![Node::text("Sessions")]),
                Node::el_attrs("ul", vec![("class", "repl-sessions".into())], session_items),
            ],
        ));

        // REPL log quick-link if @:/tmp/log/repl exists
        let log_note: Option<(String, String)> = cx
            .scene
            .conn
            .query_row(
                "SELECT id, title FROM notes WHERE title = ?1 LIMIT 1",
                params!["@:/tmp/log/repl"],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .ok();
        if let Some((log_id, log_title)) = log_note {
            let icon = Node::el_attrs(
                "span",
                vec![("class", "ph ph-warning-circle".into()), ("aria-hidden", "true".into())],
                vec![],
            );
            let link = Node::el_attrs(
                "a",
                vec![("href", "#".into()), ("data-id", log_id), ("title", log_title)],
                vec![Node::text("REPL Log")],
            );
            children.push(Node::el_attrs(
                "section",
                vec![("class", "repl-section".into())],
                vec![
                    Node::el_attrs("div", vec![("class", "repl-section-title".into())], vec![Node::text("Logs")]),
                    Node::el_attrs("ul", vec![("class", "repl-sessions".into())], vec![Node::el("li", vec![icon, Node::text(" "), link])]),
                ],
            ));
        }

        Ok(Node::el_attrs(
            "div",
            vec![
                ("class", "repl-panel".into()),
                ("data-location", cx.location.to_string()),
            ],
            children,
        ))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn repl_panel_renders_sessions_and_without_disallowed_tags() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        crate::note::write_note(
            &conn,
            &crate::note::NoteIn {
                id: "repl-1".into(),
                title: "My REPL".into(),
                content: String::new(),
                content_type: crate::content_type::REPL.into(),
                tags: vec![],
                fields: vec![],
            },
        )
        .unwrap();

        let scene = crate::component::Scene::new(&conn, false).unwrap();
        let html = crate::node::to_html(&scene.draw("sidebar.repl"));
        assert!(!html.contains("render error"), "unexpected render error: {html}");
        assert!(!html.contains("not allowed"), "unexpected disallowed tag: {html}");
        assert!(html.contains(r#"data-repl-action="new""#), "{html}");
        assert!(html.contains(">My REPL</a>"), "{html}");

        // REPL note must not spill into loose notes in sidebar.notes
        let notes = crate::node::to_html(&scene.draw("sidebar.notes"));
        assert!(!notes.contains(">My REPL</a>"), "REPL note spilled into sidebar.notes: {notes}");
    }
}

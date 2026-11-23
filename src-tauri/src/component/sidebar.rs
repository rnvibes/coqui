//! The components the sidebar is made of: the rail of panels, the Notes panel, its lists, and the Files panel.
//! Each draws a page; what the user can do with it is said by `data-*` attributes, which ui/sidebar.js acts on.

use super::{CQComponent, Cx};
use crate::node::Node;
use crate::note::NoteRef;
use crate::script::{Given, Shown};

/// An icon by its Phosphor name, or `fallback` when it has none or one that is not a name.
fn icon(name: Option<&str>, fallback: &str) -> Node {
    let name = name.filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')).unwrap_or(fallback);
    Node::el_attrs("span", vec![("class", format!("ph ph-{name}")), ("aria-hidden", "true".into())], vec![])
}

/// What a place is called: its note's `label`, else the note's title.
pub(super) fn label_of(cx: &Cx, location: &str) -> String {
    cx.note_at(location).map(|n| n.param("label").unwrap_or(&n.title).to_string()).unwrap_or_else(|| location.to_string())
}

/// A note in a list: its icon, and a link that opens it.
fn note_item(n: &NoteRef) -> Node {
    let pic = match n.icon.as_deref() {
        Some(i) if i.starts_with("icon:") => icon(Some(&i[5..]), "note"),
        Some(id) => Node::el_attrs("img", vec![("class", "note-icon".into()), ("src", crate::media::note_url(id)), ("alt", String::new())], vec![]),
        None => icon(None, if n.media { "image" } else { "note" }),
    };
    let link = Node::el_attrs("a", vec![("href", "#".into()), ("data-id", n.id.clone())], vec![Node::text(&n.label)]);
    Node::el("li", vec![pic, Node::text(" "), link])
}

/// `node` as an item of a list.
fn as_item(node: Node) -> Node {
    match node {
        Node::Element { ref tag, .. } if tag == "li" => node,
        other => Node::el("li", vec![other]),
    }
}

/// The rail: an icon for each panel beside it, and the control that folds the sidebar.
pub struct Rail;

impl CQComponent for Rail {
    fn name(&self) -> &'static str {
        "rail"
    }
    fn params(&self) -> &'static [&'static str] {
        &["order"]
    }
    fn draw(&self, cx: &Cx) -> Result<Node, String> {
        let panels: Vec<Node> = cx
            .siblings()
            .iter()
            .map(|place| {
                let label = label_of(cx, place);
                let pic = icon(cx.note_at(place).and_then(|n| n.param("icon")), "square");
                Node::el_attrs(
                    "a",
                    vec![("href", "#".into()), ("role", "button".into()), ("class", "rail-panel".into()), ("data-panel", place.clone()), ("title", label.clone()), ("aria-label", label)],
                    vec![pic],
                )
            })
            .collect();
        let fold = Node::el_attrs(
            "a",
            vec![("href", "#".into()), ("role", "button".into()), ("class", "rail-fold".into()), ("data-fold", String::new()), ("title", "Fold the sidebar".into()), ("aria-label", "Fold the sidebar".into())],
            vec![icon(Some("sidebar-simple"), "sidebar-simple")],
        );
        Ok(Node::el_attrs(
            "nav",
            vec![("class", "rail".into()), ("data-location", cx.location.to_string())],
            vec![Node::el_attrs("div", vec![("class", "rail-panels".into())], panels), fold],
        ))
    }
}

/// The Notes panel: its lists, one under another, with the notes none of them lists first.
pub struct NoteSections;

impl CQComponent for NoteSections {
    fn name(&self) -> &'static str {
        "note-sections"
    }
    fn params(&self) -> &'static [&'static str] {
        &["icon", "order", "rest", "exclude-types", "exclude-tags"]
    }
    fn draw(&self, cx: &Cx) -> Result<Node, String> {
        // the lists first, so what they show is known
        let parts: Vec<Node> = cx.parts().iter().map(|place| as_item(cx.draw(place))).collect();
        let rest = !matches!(cx.param("rest").map(str::to_lowercase).as_deref(), Some("false" | "no" | "off" | "#f"));
        let mut items: Vec<Node> = Vec::new();
        if rest {
            let mut excluded = std::collections::HashSet::<String>::new();
            // System notes (carrying `coqui:system`) never spill into the user's loose notes list.
            if let Ok(mut stmt) = cx.scene.conn.prepare("SELECT DISTINCT note_id FROM note_field WHERE name = 'coqui:system'") {
                if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                    for id in rows.flatten() {
                        excluded.insert(id);
                    }
                }
            }
            if let Some(raw) = cx.param("exclude-types") {
                for tok in raw.split_whitespace() {
                    let lower = tok.to_ascii_lowercase();
                    let ct = match lower.as_str() {
                        "repl" => crate::content_type::REPL,
                        "chat" => "vnd.note-chat",
                        other => other,
                    };
                    if let Ok(mut stmt) = cx.scene.conn.prepare("SELECT id FROM notes WHERE content_type = ?1") {
                        if let Ok(rows) = stmt.query_map([ct], |r| r.get::<_, String>(0)) {
                            for id in rows.flatten() {
                                excluded.insert(id);
                            }
                        }
                    }
                }
            }
            // Notes kept by a panel of their own (annotations and references in the Library) are not loose notes.
            if let Some(raw) = cx.param("exclude-tags") {
                for tag in raw.split_whitespace() {
                    if let Ok(mut stmt) = cx.scene.conn.prepare("SELECT note_id FROM note_tag WHERE tag = ?1") {
                        if let Ok(rows) = stmt.query_map([tag], |r| r.get::<_, String>(0)) {
                            for id in rows.flatten() {
                                excluded.insert(id);
                            }
                        }
                    }
                }
            }
            let placed = cx.scene.placed.borrow();
            items.extend(
                cx.scene
                    .refs
                    .iter()
                    .filter(|n| !placed.contains(&n.id) && !excluded.contains(&n.id))
                    .map(note_item),
            );
        }
        items.extend(parts);
        Ok(Node::el_attrs(
            "div",
            vec![("class", "notes-list-aside".into()), ("data-location", cx.location.to_string())],
            vec![Node::el("ul", items)],
        ))
    }
}

/// A list of notes: what the note's script finds, as `(note-query :tag "pinned")`, under a heading that folds. A script
/// that gives a page shows the page. Lists under it come after its notes.
pub struct NoteList;

impl CQComponent for NoteList {
    fn name(&self) -> &'static str {
        "note-list"
    }
    fn params(&self) -> &'static [&'static str] {
        &["icon", "order", "open"]
    }
    fn draw(&self, cx: &Cx) -> Result<Node, String> {
        let mut items: Vec<Node> = Vec::new();
        if !cx.note.content.trim().is_empty() {
            match cx.eval() {
                Ok(Given::Notes(ids)) => {
                    let mut placed = cx.scene.placed.borrow_mut();
                    for id in ids {
                        if let Some(n) = cx.scene.refs.iter().find(|n| n.id == id) {
                            placed.insert(id);
                            items.push(note_item(n));
                        }
                    }
                }
                Ok(Given::Shown(Shown::Text(t))) if t.trim().is_empty() => {}
                Ok(Given::Shown(Shown::Text(t))) => items.push(Node::el("li", vec![Node::text(t)])),
                Ok(Given::Shown(Shown::Page(mut page))) => {
                    let vault = crate::note::ConnVault::new(cx.scene.conn);
                    crate::markup::resolve(&mut page, &vault, Some(&cx.note.id), &mut Vec::new());
                    items.push(Node::el("li", vec![page]));
                }
                Err(e) => items.push(as_item(super::mistake(&format!("\"{}\": {e}", cx.note.title)))),
            }
        }
        items.extend(cx.parts().iter().map(|place| as_item(cx.draw(place))));
        let class = if items.is_empty() { "sidebar-group sidebar-group-empty" } else { "sidebar-group" };
        let label = cx.note.param("label").unwrap_or(&cx.note.title).to_string();
        let summary = Node::el("summary", vec![icon(cx.param("icon"), "folder"), Node::text(format!(" {label}"))]);
        let default_open = !matches!(
            cx.param("open").map(str::to_lowercase).as_deref(),
            Some("false" | "no" | "off" | "#f")
        );
        let mut details_attrs = vec![
            ("class", class.into()),
            ("data-location", cx.location.to_string()),
            ("data-default-open", if default_open { "true" } else { "false" }.into()),
        ];
        if default_open {
            details_attrs.push(("open", String::new()));
        }
        let details = Node::el_attrs("details", details_attrs, vec![summary, Node::el("ul", items)]);
        Ok(Node::el_attrs("li", vec![("class", "sidebar-group-item".into())], vec![details]))
    }
}

/// The Files panel: where the file browser is put (ui/aside.js draws it, from `list_dir`).
pub struct Files;

impl CQComponent for Files {
    fn name(&self) -> &'static str {
        "files"
    }
    fn params(&self) -> &'static [&'static str] {
        &["icon"]
    }
    fn draw(&self, cx: &Cx) -> Result<Node, String> {
        Ok(Node::el_attrs("div", vec![("class", "file-explorer-mount".into()), ("data-mount", "files".into()), ("data-location", cx.location.to_string())], vec![]))
    }
}

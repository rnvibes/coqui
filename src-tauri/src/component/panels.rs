//! The two top-level sidebar panels that list one kind of note each: Chats (`sidebar.chats`) and the Library
//! (`sidebar.library`: references, each with the annotations made on it).

use rusqlite::params;

use super::{CQComponent, Cx};
use crate::node::Node;
use crate::note::NoteOut;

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

/// The place of a chat's settings: the page draws it in the bar beside the chat.
pub const SETTINGS: &str = "sidebar.chats.settings";

/// The Chats panel: a New chat action and the chats, newest first.
pub struct ChatsPanel;

impl CQComponent for ChatsPanel {
    fn name(&self) -> &'static str {
        "chats-panel"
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
            // a chat a REPL owns is listed under its REPL session (component/repl.rs), not here
            .prepare(
                "SELECT id, title FROM notes WHERE content_type = ?1
                   AND id NOT IN (SELECT note_id FROM note_field WHERE name = ?2)
                 ORDER BY modified DESC, title COLLATE NOCASE ASC",
            )
            .map_err(|e| e.to_string())?;
        let chats: Vec<(String, String)> = stmt
            .query_map(params![crate::content_type::LLM, crate::llm::FIELD_OWNER], |r| Ok((r.get(0)?, r.get(1)?)))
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
        let mut kids = vec![head("Chats", Some(new_btn)), Node::el_attrs("ul", vec![("class", "side-list".into())], items)];
        // what is under this place is at the foot of the panel, but the settings, which are beside the chat they are of
        kids.extend(cx.parts().iter().filter(|at| *at != SETTINGS).map(|at| cx.draw(at)));
        Ok(Node::el_attrs("div", vec![("class", "side-panel chats-panel".into()), ("data-location", cx.location.to_string())], kids))
    }
}

/// What the chat on the page is set to, or the chat template, which is what new chats begin with: its title, and controls
/// bound to its fields.
pub struct ChatSettings;

impl ChatSettings {
    fn named(label: &str) -> Node {
        Node::el_attrs("span", vec![("class", "chat-setting-name".into())], vec![Node::text(label)])
    }

    fn row(label: &str, control: Node) -> Node {
        Node::el_attrs("label", vec![("class", "chat-setting".into())], vec![Self::named(label), control])
    }

    /// A setting of the template: what it says, and what it is while it says nothing.
    fn read(cx: &Cx, template: &NoteOut, name: &str, problems: &mut Vec<Node>) -> (String, String) {
        let quiet = cx.scene.safe_mode && crate::model_note::is_expression(crate::model_note::plain(template, name));
        let mut read = |what: fn(&rusqlite::Connection, &NoteOut, &str) -> Result<String, String>| {
            let given = if quiet { Ok(String::new()) } else { what(cx.scene.conn, template, name) };
            given.unwrap_or_else(|e| {
                let said = super::mistake(&e);
                if !problems.contains(&said) {
                    problems.push(said);
                }
                String::new()
            })
        };
        (read(crate::model_note::own), read(crate::model_note::setting))
    }

    fn bound(template: &NoteOut, name: &str) -> Vec<(&'static str, String)> {
        vec![("data-bind", format!("fields.{name}")), ("data-note", template.id.clone())]
    }

    fn title(chat: &NoteOut) -> Node {
        let mut attrs = vec![("type", "text".into()), ("aria-label", "Title of the chat".into()), ("autocomplete", "off".into())];
        attrs.extend([("data-bind", "title".into()), ("data-note", chat.id.clone()), ("value", chat.title.clone())]);
        let sparkle = Node::el_attrs(
            "a",
            vec![
                ("href", "#".into()),
                ("role", "button".into()),
                ("class", "side-btn".into()),
                ("data-chat-action", "title".into()),
                ("data-note", chat.id.clone()),
                ("title", "Have the model title this chat".into()),
                ("aria-label", "Have the model title this chat".into()),
            ],
            vec![icon("sparkle")],
        );
        Node::el_attrs("div", vec![("class", "chat-setting".into())], vec![Self::named("Chat"), Node::el_attrs("span", vec![("class", "chat-title".into())], vec![Node::el_attrs("input", attrs, vec![]), sparkle])])
    }

    /// The system prompt as it is written: an expression in it (`@(note "X")`) is its text, and runs when the model is asked.
    fn system_prompt(note: &NoteOut) -> Node {
        let name = crate::llm::FIELD_SYSTEM_PROMPT;
        let text = note.fields.iter().find(|f| f.name == name).map(|f| f.text.as_str()).unwrap_or("");
        // HTML takes the first newline of a textarea as none of its text
        let text = if text.starts_with('\n') { format!("\n{text}") } else { text.to_string() };
        let mut attrs = Self::bound(note, name);
        attrs.push(("rows", "6".into()));
        Node::el_attrs("label", vec![("class", "chat-system".into())], vec![Self::named("System prompt"), Node::el_attrs("textarea", attrs, vec![Node::text(&text)])])
    }

    fn number(cx: &Cx, template: &NoteOut, name: &str, min: u32, problems: &mut Vec<Node>) -> Node {
        let (value, effective) = Self::read(cx, template, name, problems);
        let mut attrs = vec![("type", "number".into()), ("min", min.to_string()), ("step", "1".into())];
        attrs.extend(Self::bound(template, name));
        attrs.extend([("placeholder", effective), ("value", value)]);
        Node::el_attrs("input", attrs, vec![])
    }

    /// Whether new chats think, and the control that says.
    fn thinking(cx: &Cx, template: &NoteOut, problems: &mut Vec<Node>) -> (bool, Node) {
        let name = crate::llm::FIELD_THINKING;
        let on = crate::llm::says_thinking(&Self::read(cx, template, name, problems).1);
        let mut attrs = vec![("type", "checkbox".into())];
        attrs.extend(Self::bound(template, name));
        if on {
            attrs.push(("checked", String::new()));
        }
        (on, Node::el_attrs("input", attrs, vec![]))
    }

    fn effort(cx: &Cx, template: &NoteOut, problems: &mut Vec<Node>) -> Node {
        let name = crate::llm::FIELD_REASONING_EFFORT;
        let (value, effective) = Self::read(cx, template, name, problems);
        let own = if value.is_empty() && !effective.is_empty() { format!("Default ({effective})") } else { "Default".into() };
        let mut options = vec![("", own.as_str()), ("low", "Low"), ("medium", "Medium"), ("xhigh", "Highest")];
        // one that was written by hand is kept
        if !options.iter().any(|(v, _)| *v == value) {
            options.push((&value, &value));
        }
        let options = options
            .into_iter()
            .map(|(v, label)| {
                let mut attrs = vec![("value", v.to_string())];
                if v == value {
                    attrs.push(("selected", String::new()));
                }
                Node::el_attrs("option", attrs, vec![Node::text(label)])
            })
            .collect();
        Node::el_attrs("select", Self::bound(template, name), options)
    }
}

impl CQComponent for ChatSettings {
    fn name(&self) -> &'static str {
        "chat-settings"
    }
    fn draw(&self, cx: &Cx) -> Result<Node, String> {
        let conn = cx.scene.conn;
        let title = cx.param("template").unwrap_or(crate::llm::CHAT_TEMPLATE);
        let (note, is_chat) = match &cx.scene.about {
            Some(id) => {
                let note = crate::note::load_note(conn, id)?.ok_or("that note is gone")?;
                let is_chat = note.content_type == crate::content_type::LLM;
                if !is_chat && note.title != title {
                    return Err(format!("\"{}\" is not a chat", note.title));
                }
                (note, is_chat)
            }
            None => {
                let template = crate::note::find_note_id(conn, title).ok().and_then(|id| crate::note::load_note(conn, &id).transpose()).transpose()?;
                (template.ok_or_else(|| format!("there is no \"{title}\": run :restore-initial-notes"))?, false)
            }
        };
        let mut problems = Vec::new();
        let safe_expression = cx.scene.safe_mode && crate::model_note::is_expression(crate::model_note::spec_of(&note));
        if !crate::model_note::spec_of(&note).is_empty() && !safe_expression {
            if let Err(e) = crate::model_note::with_settings(conn, &note).and_then(|n| crate::model_note::choose(conn, &n)) {
                problems.push(super::mistake(&e));
            }
        }
        let (thinks, thinking) = Self::thinking(cx, &note, &mut problems);
        let effort = thinks.then(|| Self::effort(cx, &note, &mut problems));
        let tokens = Self::number(cx, &note, crate::llm::FIELD_MAX_TOKENS, 1, &mut problems);
        let window = Self::number(cx, &note, crate::llm::FIELD_CONTEXT_WINDOW, 512, &mut problems);
        let mut kids = vec![if is_chat { Self::title(&note) } else { Node::el_attrs("div", vec![("class", "side-title".into())], vec![Node::text("New chats")]) }];
        kids.push(Self::row("Thinking", thinking));
        kids.extend(effort.map(|e| Self::row("Reasoning effort", e)));
        kids.extend([Self::row("Max tokens", tokens), Self::row("Context window", window)]);
        kids.extend(problems);
        kids.push(Self::system_prompt(&note));
        Ok(Node::el_attrs("div", vec![("class", "side-panel chat-settings".into()), ("data-location", cx.location.to_string())], kids))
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

    /// The annotations tagged `tag`, newest first, as `(id, title)`. The template an annotation is made from is not one.
    fn annotations(cx: &Cx, tag: Option<&str>) -> Result<Vec<(String, String)>, String> {
        let sql = "SELECT n.id, n.title FROM notes n
                   WHERE EXISTS (SELECT 1 FROM note_tag g WHERE g.note_id = n.id AND g.tag = 'annotation')
                     AND NOT EXISTS (SELECT 1 FROM note_tag g WHERE g.note_id = n.id AND g.tag = ?2)
                     AND (?1 IS NOT NULL AND EXISTS (SELECT 1 FROM note_tag g WHERE g.note_id = n.id AND g.tag = ?1)
                          OR ?1 IS NULL AND NOT EXISTS (SELECT 1 FROM note_tag g JOIN notes r ON r.title = g.tag
                                                        JOIN note_tag b ON b.note_id = r.id AND b.tag = 'bibtex'
                                                        WHERE g.note_id = n.id))
                   ORDER BY n.modified DESC";
        let mut stmt = cx.scene.conn.prepare(sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![tag, crate::template::TEMPLATE_TAG], |r| Ok((r.get(0)?, r.get(1)?)))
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
            items.push(empty("No references yet. Add a file or type one in above, or annotate a file and its reference is made for you."));
        }
        // the page puts the form that adds a reference here: a file dropped or chosen, or an entry typed
        let add = Node::el_attrs("div", vec![("class", "library-add".into()), ("data-mount", "library-add".into())], vec![]);
        let mut children = vec![
            head("Library", None),
            add,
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
    fn the_settings_are_those_of_the_chat_on_the_page_or_of_new_chats() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        let of = |note: Option<&str>| crate::node::to_html(&crate::component::Scene::new(&conn, false).unwrap().about(note.map(str::to_string)).draw(super::SETTINGS));
        let drawn = || of(None);
        let html = drawn();
        assert!(!crate::node::to_html(&crate::component::Scene::new(&conn, false).unwrap().draw("sidebar.chats")).contains("chat-settings"), "they are not in the panel");
        assert!(html.contains("New chats") && !html.contains("data-bind=\"title\"") && !html.contains("component-error"), "{html}");
        assert_eq!(of(Some("builtin:template-chat")), html);
        put(&conn, "c1", "Planning <1>", &[], &[("max-tokens", "77")], crate::content_type::LLM);
        let chat = of(Some("c1"));
        assert!(chat.contains(r#"data-bind="title" data-note="c1" value="Planning &lt;1&gt;""#) && chat.contains(r#"data-chat-action="title" data-note="c1""#), "{chat}");
        assert!(chat.contains(r#"data-bind="fields.max-tokens" data-note="c1" placeholder="77" value="77""#) && !chat.contains("template-chat"), "{chat}");
        put(&conn, "c2", "Prompted", &[], &[("system-prompt", "\n@(note \"A\")\nBe <brief>.")], crate::content_type::LLM);
        let prompted = of(Some("c2"));
        assert!(prompted.contains("data-bind=\"fields.system-prompt\" data-note=\"c2\" rows=\"6\">\n\n@(note ") && prompted.contains("Be &lt;brief&gt;.</textarea>"), "{prompted}");
        assert!(of(None).contains("<textarea data-bind=\"fields.system-prompt\" data-note=\"builtin:template-chat\""));
        put(&conn, "n1", "Not a chat", &[], &[], crate::content_type::NOTE);
        assert!(of(Some("n1")).contains("is not a chat") && of(Some("gone")).contains("gone"));
        for (field, value) in [("max-tokens", "8192"), ("context-window", "32768")] {
            assert!(html.contains(&format!(r#"data-bind="fields.{field}" data-note="builtin:template-chat" placeholder="{value}" value="""#)), "{field}: {html}");
        }
        // how hard to reason is asked only of a model that thinks
        let thinking = |on: bool| crate::note::bind_set(&conn, "builtin:template-chat", "fields.thinking", if on { "true" } else { "false" });
        let word = || crate::model_note::plain(&crate::note::load_note(&conn, "builtin:template-chat").unwrap().unwrap(), "thinking").to_string();
        let bound = r#"type="checkbox" data-bind="fields.thinking" data-note="builtin:template-chat" checked"#;
        assert!(html.contains(bound) && html.contains(r#"<select data-bind="fields.reasoning-effort""#), "{html}");
        thinking(false).unwrap();
        assert!(word() == "off" && !drawn().contains(bound) && !drawn().contains("reasoning-effort"), "{}", drawn());
        thinking(true).unwrap();
        assert!(word() == "on" && drawn().contains(bound), "{}", drawn());
        let effort = |e: &str| crate::note::bind_set(&conn, "builtin:template-chat", "fields.reasoning-effort", e).unwrap();
        for e in ["low", "medium", "xhigh", "none"] {
            effort(e);
            assert!(drawn().contains(&format!(r#"<option value="{e}" selected"#)), "{e}: {}", drawn());
        }
        effort("");
        assert!(drawn().contains(r#"<option value="" selected="">Default</option>"#) || drawn().contains(r#"<option value="" selected>Default</option>"#), "{}", drawn());
        // the numbers are the chosen model's own, and so is the effort
        put(&conn, "m1", "Gemma", &[], &[("model-file", "g.gguf"), ("path", "/no/g.gguf"), ("capabilities", "chat tools"), ("context-window", "4096"), ("reasoning-effort", "low")], crate::content_type::NOTE);
        crate::note::bind_set(&conn, "builtin:template-chat", "fields.model", "Gemma").unwrap();
        let html = drawn();
        assert!(html.contains("Default (low)") && html.contains(r#"placeholder="4096" value="""#), "{html}");
        assert!(html.contains("model file not found: /no/g.gguf"), "a file that is gone is said: {html}");
        // a number put in is the chat's, and taken out again it is the model's own
        crate::note::bind_set(&conn, "builtin:template-chat", "fields.context-window", "2048").unwrap();
        assert!(drawn().contains(r#"placeholder="2048" value="2048""#));
        crate::note::bind_set(&conn, "builtin:template-chat", "fields.context-window", "").unwrap();
        assert!(drawn().contains(r#"placeholder="4096" value="""#), "{}", drawn());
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
        // the template reference is not a reference, nor the annotation template an annotation
        assert!(!html.contains("@:/template/reference"), "{html}");
        assert!(!html.contains("builtin:template-annotation") && !html.contains("Annotation Template"), "{html}");
        // where the page puts the form that adds one
        assert!(html.contains(r#"data-mount="library-add""#), "{html}");
        let notes = crate::node::to_html(&scene.draw("sidebar.notes"));
        assert!(!notes.contains(">A quote</a>"), "annotations must not be in the Notes panel: {notes}");
    }
}

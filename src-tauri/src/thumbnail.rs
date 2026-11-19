//! Thumbnails: what a call `@(name ...)` previews as while it is being typed, in the chat box or the note editor.
//!
//! The slot is the app's and a note fills it. A thumbnail is a note with
//! - `coqui:kind` = `thumbnail`,
//! - `coqui:name`, the function whose calls it previews (`note`, `weather`),
//! - `coqui:show`, `hover` (a tooltip, the default) or `inline` (drawn after the call),
//! - `coqui:in`, where it previews: `chat`, `editor` or both (`chat` when it says nothing),
//! - and as its content, a Scheme function. It is given the call's own arguments and what it gives is the preview: text,
//!   or a page such as `(image ...)`. An error is the preview too, shown as a mistake.
//!
//! The function called never runs while it is typed: only its thumbnail does. A call whose function has no thumbnail is
//! not previewed. A note of the user's comes before one of the app's, so a built-in thumbnail is changed by editing it or
//! by making another; two of the user's for one name is a mistake, and the preview says so.

use rusqlite::{params, Connection};

use crate::node::Node;
use crate::note::ConnVault;
use crate::script::Shown;

pub const KIND_FIELD: &str = "coqui:kind";
pub const NAME_FIELD: &str = "coqui:name";
pub const SHOW_FIELD: &str = "coqui:show";
pub const IN_FIELD: &str = "coqui:in";
pub const KIND: &str = "thumbnail";
/// Where a thumbnail note is made by `def-thumbnail`, after its name.
pub const TITLE_PREFIX: &str = "@:/thumbnail/";

/// What a call previews as.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Preview {
    /// False when the preview is a mistake: the thumbnail failed, or its note is not one.
    pub ok: bool,
    /// `hover` or `inline`.
    pub show: String,
    /// The preview as text, for a tooltip.
    pub text: String,
    /// The preview as a page, for drawing inline.
    pub html: String,
}

impl Preview {
    fn mistake(show: &str, msg: String) -> Self {
        Preview { ok: false, show: show.to_string(), html: crate::node::to_html(&Node::text(&msg)), text: msg }
    }
}

/// A thumbnail note as the app reads it.
struct Thumbnail {
    title: String,
    content: String,
    show: String,
    places: Vec<String>,
}

/// The function a call names and the text of its arguments: `(note "Vegeta" :field 'x)` is `note` and
/// `"Vegeta" :field 'x`. None when it does not start with a name.
pub fn call_parts(expr: &str) -> Option<(&str, &str)> {
    let inner = expr.trim().strip_prefix('(')?.strip_suffix(')')?;
    let inner = inner.trim_start();
    let end = inner.find(|c: char| c.is_whitespace() || c == '(' || c == ')' || c == '"').unwrap_or(inner.len());
    let name = &inner[..end];
    if name.is_empty() || name.starts_with(['\'', '#', ';']) {
        return None;
    }
    Some((name, &inner[end..]))
}

fn texts(conn: &Connection, id: &str, field: &str) -> Vec<String> {
    let Ok(mut stmt) = conn.prepare("SELECT value_text FROM note_field WHERE note_id = ?1 AND name = ?2 AND value_type = 'text' ORDER BY ord")
    else {
        return Vec::new();
    };
    stmt.query_map(params![id, field], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().collect()).unwrap_or_default()
}

/// The thumbnail of a function, if one is meant for it: the user's own note, else the app's.
fn find(conn: &Connection, name: &str) -> Result<Option<Thumbnail>, String> {
    let sql = "SELECT n.id, n.title, n.content FROM notes n
               JOIN note_field k ON k.note_id = n.id AND k.name = ?1 AND k.value_type = 'text' AND trim(k.value_text) = ?2
               JOIN note_field m ON m.note_id = n.id AND m.name = ?3 AND m.value_type = 'text' AND trim(m.value_text) = ?4
               ORDER BY n.title, n.id";
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let rows: Vec<(String, String, String)> = stmt
        .query_map(params![KIND_FIELD, KIND, NAME_FIELD, name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(|e| e.to_string())?
        .flatten()
        .collect();
    let (own, app): (Vec<_>, Vec<_>) = rows.into_iter().partition(|(id, _, _)| !crate::note::is_builtin_id(id));
    if own.len() > 1 {
        let titles: Vec<String> = own.iter().map(|(_, t, _)| format!("\"{t}\"")).collect();
        return Err(format!("{} are all thumbnails of `{name}`: keep one", titles.join(" and ")));
    }
    let Some((id, title, content)) = own.into_iter().next().or_else(|| app.into_iter().next()) else { return Ok(None) };
    let show = texts(conn, &id, SHOW_FIELD).into_iter().next().map(|s| s.trim().to_lowercase()).unwrap_or_else(|| "hover".into());
    if show != "hover" && show != "inline" {
        return Err(format!("\"{title}\": `{SHOW_FIELD}` is `hover` or `inline`, not `{show}`"));
    }
    let mut places: Vec<String> = texts(conn, &id, IN_FIELD)
        .iter()
        .flat_map(|t| t.split(|c: char| c == ',' || c.is_whitespace()).map(|w| w.trim_start_matches(':').to_lowercase()).collect::<Vec<_>>())
        .filter(|w| !w.is_empty())
        .collect();
    if places.is_empty() {
        places.push("chat".into());
    }
    if let Some(bad) = places.iter().find(|p| *p != "chat" && *p != "editor") {
        return Err(format!("\"{title}\": `{IN_FIELD}` lists `chat` and `editor`, not `{bad}`"));
    }
    if content.trim().is_empty() {
        return Err(format!("\"{title}\" is a thumbnail with no function in it"));
    }
    Ok(Some(Thumbnail { title, content, show, places }))
}

/// The text a page reads as, for a tooltip.
fn text_of(node: &Node, out: &mut String) {
    match node {
        Node::Text(t) => out.push_str(t),
        Node::Fragment(kids) => kids.iter().for_each(|k| text_of(k, out)),
        Node::Element { tag, children, .. } => {
            if rana::markup::block::is_block(node) && !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            if tag != "script" && tag != "style" {
                children.iter().for_each(|k| text_of(k, out));
            }
        }
    }
}

/// What the call `expr` (from its `(` to its `)`) previews as in `place` (`chat` or `editor`). None when it is not
/// previewed there: its function has no thumbnail, the thumbnail is not for that place, or scripts are off.
pub fn preview(conn: &Connection, safe_mode: bool, expr: &str, place: &str) -> Option<Preview> {
    if safe_mode {
        return None;
    }
    let (name, args) = call_parts(expr)?;
    let thumb = match find(conn, name) {
        Ok(Some(t)) => t,
        Ok(None) => return None,
        Err(msg) => return Some(Preview::mistake("hover", msg)),
    };
    if !thumb.places.iter().any(|p| p == place) {
        return None;
    }
    // the thumbnail's function applied to the call's own arguments. It is named first: Steel loses an empty rest argument
    // of a lambda applied where it is written. A line break, so a comment at its end ends there.
    let source = format!("(let ([__thumbnail {}\n]) (__thumbnail {args}))", thumb.content.trim());
    let vault = ConnVault::new(conn);
    Some(match crate::script::eval(&source, &vault, None) {
        Ok(Shown::Text(text)) => Preview { ok: true, show: thumb.show, html: crate::node::to_html(&Node::text(&text)), text },
        Ok(Shown::Page(mut node)) => {
            crate::markup::resolve(&mut node, &vault, None, &mut Vec::new());
            let mut text = String::new();
            text_of(&node, &mut text);
            Preview { ok: true, show: thumb.show, html: crate::node::to_html(&node), text: text.trim().to_string() }
        }
        Err(err) => {
            let err = err.trim().strip_prefix("Error:").map(str::trim).unwrap_or(err.trim());
            let err = err.strip_prefix("Generic:").map(str::trim).unwrap_or(err);
            Preview::mistake(&thumb.show, format!("{}: {err}", thumb.title))
        }
    })
}

/// The calls the editor or the chat box asks to preview, each from its `(` to its `)`, with where it is typed.
#[tauri::command]
pub fn preview_call(state: tauri::State<crate::vault::AppState>, expr: String, place: String) -> Result<Option<Preview>, String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    Ok(preview(&session.conn, session.safe_mode, &expr, &place))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::{write_note, FieldIn, NoteIn};

    fn put(conn: &Connection, id: &str, title: &str, content: &str, fields: &[(&str, &str)]) {
        let note = NoteIn {
            id: id.into(),
            title: title.into(),
            content: content.into(),
            content_type: crate::content_type::SCHEME.into(),
            tags: vec![],
            fields: fields.iter().map(|(n, t)| FieldIn { name: (*n).into(), text: (*t).into() }).collect(),
        };
        write_note(conn, &note).unwrap();
    }

    #[test]
    fn a_call_is_its_name_and_its_arguments() {
        assert_eq!(call_parts("(note \"Vegeta\" :field 'x)"), Some(("note", " \"Vegeta\" :field 'x")));
        assert_eq!(call_parts("( weather)"), Some(("weather", "")));
        assert_eq!(call_parts("(f(g))"), Some(("f", "(g)")));
        assert_eq!(call_parts("((f) x)"), None);
        assert_eq!(call_parts("x"), None);
    }

    #[test]
    fn a_call_previews_as_its_thumbnail_says_and_the_function_never_runs() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        put(&conn, "v", "Vegeta", "", &[("power-level", "18000")]);
        conn.execute("UPDATE notes SET content = 'The **Saiyan** prince' WHERE id = 'v'", []).unwrap();
        conn.execute("UPDATE notes SET content_type = 'text/vnd.coqui' WHERE id = 'v'", []).unwrap();

        // the app's own: a note is its text, a field its value
        let p = preview(&conn, false, "(note \"Vegeta\")", "chat").unwrap();
        assert!(p.ok && p.show == "hover" && p.text == "The **Saiyan** prince", "{p:?}");
        let p = preview(&conn, false, "(note \"Vegeta\" :field 'power-level)", "editor").unwrap();
        assert_eq!((p.ok, p.text.as_str()), (true, "18000"), "{p:?}");
        let p = preview(&conn, false, "(note-field \"Vegeta\" 'power-level)", "chat").unwrap();
        assert_eq!((p.ok, p.text.as_str()), (true, "18000"), "{p:?}");
        // a missing note is a mistake, shown
        let p = preview(&conn, false, "(note \"Nobody\")", "chat").unwrap();
        assert!(!p.ok && p.text.ends_with("there is no note titled Nobody"), "{p:?}");
        let p = preview(&conn, false, "(note \"Vegeta\" :field 'rank)", "chat").unwrap();
        assert!(!p.ok && p.text.ends_with("Vegeta has no field rank"), "{p:?}");
        let p = preview(&conn, false, "(note-field \"Nobody\" 'rank)", "chat").unwrap();
        assert!(!p.ok && p.text.contains("there is no note"), "{p:?}");

        // a function with no thumbnail is not previewed, and a thumbnail only where it says
        assert_eq!(preview(&conn, false, "(weather :zip \"04462\")", "chat"), None);
        put(&conn, "t1", "Weather preview", "(lambda (#:zip zip) (string-append \"weather for \" zip))", &[
            (KIND_FIELD, KIND),
            (NAME_FIELD, "weather"),
            (SHOW_FIELD, "inline"),
        ]);
        let p = preview(&conn, false, "(weather :zip \"04462\")", "chat").unwrap();
        assert_eq!((p.ok, p.show.as_str(), p.text.as_str()), (true, "inline", "weather for 04462"), "{p:?}");
        assert_eq!(preview(&conn, false, "(weather :zip \"04462\")", "editor"), None);
        // nothing runs in safe mode
        assert_eq!(preview(&conn, true, "(note \"Vegeta\")", "chat"), None);

        // the user's own comes before the app's
        put(&conn, "t2", "My note preview", "(lambda (title . rest) (string-append \"note: \" title))", &[(KIND_FIELD, KIND), (NAME_FIELD, "note")]);
        assert_eq!(preview(&conn, false, "(note \"Vegeta\")", "chat").unwrap().text, "note: Vegeta");
        // two of the user's for one name, or a field the slot does not know, is a mistake that says so
        put(&conn, "t3", "Another note preview", "(lambda (t) t)", &[(KIND_FIELD, KIND), (NAME_FIELD, "note")]);
        let p = preview(&conn, false, "(note \"Vegeta\")", "chat").unwrap();
        assert!(!p.ok && p.text.contains("keep one"), "{p:?}");
        put(&conn, "t4", "Bad", "(lambda (x) x)", &[(KIND_FIELD, KIND), (NAME_FIELD, "bad"), (SHOW_FIELD, "sideways")]);
        let p = preview(&conn, false, "(bad 1)", "chat").unwrap();
        assert!(!p.ok && p.text.contains("`hover` or `inline`"), "{p:?}");
    }
}

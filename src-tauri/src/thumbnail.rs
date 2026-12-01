//! Thumbnails: what a call `@(name ...)` previews as while it is being typed, in the chat box or the note editor.
//!
//! The thumbnails are the app's own (`THUMBNAILS`): for a function, whether its preview is a tooltip or drawn after the
//! call, where it previews, and a Scheme function that is given the call's own arguments and gives the preview: text, or
//! a page such as `(image ...)`. An error is the preview too, shown as a mistake.
//!
//! The function called never runs while it is typed: only its thumbnail does, and only with arguments that are written
//! out (text, numbers, `#t`, keywords, quoted data). An argument that would have to be worked out first, a call or a
//! name, is never run: the call is shown with `<?>` in its place, `(image <?>)`. A call whose function has no thumbnail is
//! not previewed.

use rusqlite::Connection;

use crate::node::Node;
use crate::note::ConnVault;
use crate::script::Shown;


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

/// The length of the bracketed datum `s` starts with (`(...)`, `[...]`), strings, comments and characters in it not
/// counting. None when it is never closed.
fn bracketed(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let (mut depth, mut i) = (0usize, 0);
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b';' => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'#' if b.get(i + 1) == Some(&b'\\') => i += 2,
            b'(' | b'[' => depth += 1,
            b')' | b']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The arguments of a call as they are shown, each as written, or `<?>` where it would have to be worked out (a call,
/// or a name); and whether every one is written out.
pub fn written_args(args: &str) -> (Vec<String>, bool) {
    let delimiter = |c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '"' | ';');
    let (mut shown, mut all) = (Vec::new(), true);
    let mut rest = args;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        if rest.starts_with(';') {
            rest = rest.find('\n').map_or("", |e| &rest[e..]);
            continue;
        }
        if let Some(after) = rest.strip_prefix("#|") {
            rest = after.find("|#").map_or("", |e| &after[e + 2..]);
            continue;
        }
        // the length of the argument, and whether it is written out
        let (len, literal) = if rest.starts_with('"') {
            let b = rest.as_bytes();
            let mut i = 1;
            while i < b.len() && b[i] != b'"' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            ((i + 1).min(rest.len()), true)
        } else if let Some(after) = rest.strip_prefix('\'') {
            let datum = after.trim_start();
            let lead = after.len() - datum.len();
            let n = if datum.starts_with(['(', '[']) { bracketed(datum).unwrap_or(datum.len()) } else { datum.find(delimiter).unwrap_or(datum.len()) };
            (1 + lead + n, true)
        } else if rest.starts_with("#\\") {
            let n = rest[3..].find(delimiter).unwrap_or(rest.len() - 3);
            (3 + n.max(usize::from(rest.len() > 3)), true)
        } else if rest.starts_with("#(") {
            (1 + bracketed(&rest[1..]).unwrap_or(rest.len() - 1), true)
        } else if rest.starts_with(['(', '[']) {
            (bracketed(rest).unwrap_or(rest.len()), false)
        } else if rest.starts_with([')', ']']) {
            (1, false)
        } else {
            let n = rest.find(delimiter).unwrap_or(rest.len());
            let atom = &rest[..n];
            let literal = atom.starts_with(':')
                || atom.starts_with("#:")
                || matches!(atom, "#t" | "#f" | "#true" | "#false")
                || atom.parse::<f64>().is_ok();
            (n, literal)
        };
        let len = len.clamp(1, rest.len());
        shown.push(if literal { rest[..len].to_string() } else { "<?>".to_string() });
        all &= literal;
        rest = &rest[len..];
    }
    (shown, all)
}

/// Every thumbnail: the function whose calls it previews, `hover` (a tooltip) or `inline` (drawn after the call), where it
/// previews (`chat`, `editor`), and the Scheme function that makes the preview.
static THUMBNAILS: &[(&str, &str, &[&str], &str)] = &[
    ("note", "hover", &["chat", "editor"], r#"(lambda (title . rest)
  (let* ([named (member #:field rest)]
         [field (if named (cadr named) 'content)]
         [value (note-field title field)])
    (cond [value value]
          [(note-field title) (error! (string-append title " has no field " (if (symbol? field) (symbol->string field) field)))]
          [else (error! (string-append "there is no note titled " title))])))
"#),
    ("note-field", "hover", &["chat", "editor"], r#"(lambda (title . field)
  (let ([value (apply note-field title field)])
    (cond [value value]
          [(note-field title) (error! (string-append title " has no such field"))]
          [else (error! (string-append "there is no note titled " title))])))
"#),
    ("image", "inline", &["chat", "editor"], r#"image
"#),
    ("chromium:read-site", "hover", &["chat", "editor"], r#"(lambda rest
  (let* ([st (__chromium-status)]
         [conn (cadr (member #:connected st))]
         [title (cadr (member #:title st))]
         [url (cadr (member #:url st))])
    (if conn
        (string-append "Read site as Rana: " (if title title "") (if url (string-append " (" url ")") ""))
        "Chromium CDP not connected (will auto-connect if a debuggable browser is running)")))
"#),
    ("chromium:links", "hover", &["chat", "editor"], r#"(lambda rest
  (let* ([st (__chromium-status)]
         [conn (cadr (member #:connected st))]
         [title (cadr (member #:title st))])
    (if conn
        (string-append "Links on: " (if title title "active tab"))
        "Chromium CDP not connected")))
"#),
    ("chromium:select-element", "hover", &["chat", "editor"], r#"(lambda (selector . rest)
  (let* ([st (__chromium-status)]
         [conn (cadr (member #:connected st))]
         [title (cadr (member #:title st))])
    (if conn
        (string-append "outerHTML of `" selector "` on " (if title title "active tab"))
        (string-append "outerHTML of `" selector "` (Chromium not connected)"))))
"#),
    ("chromium:image-list", "hover", &["chat", "editor"], r#"(lambda ()
  (let* ([imgs (__chromium-cached-images)]
         [names (map (lambda (i) (cadr (member #:name i))) imgs)])
    (if (null? names)
        "List images on the active browser tab"
        (string-append "Cached images: " (string-join names ", ")))))
"#),
    ("chromium:select-image", "inline", &["chat", "editor"], r#"(lambda (name)
  (if (note-get name)
      (image name)
      (string-append "Import browser image `" name "` into vault")))
"#),
];

/// The thumbnail of a function, if it has one.
fn find(name: &str) -> Option<Thumbnail> {
    THUMBNAILS.iter().find(|(n, _, _, _)| *n == name).map(|(n, show, places, content)| Thumbnail {
        title: format!("the {n} thumbnail"),
        content: content.to_string(),
        show: show.to_string(),
        places: places.iter().map(|p| p.to_string()).collect(),
    })
}

/// The text a page reads as, for a tooltip.
fn text_of(node: &Node, out: &mut String) {
    match node {
        Node::Text(t) => out.push_str(t),
        Node::Fragment(kids) => kids.iter().for_each(|k| text_of(k, out)),
        Node::Rana(r) => {
            // a task is a list item: a block
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            crate::tree::kids(r).for_each(|k| text_of(k, out));
        }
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
    let thumb = find(name)?;
    if !thumb.places.iter().any(|p| p == place) {
        return None;
    }
    // what would have to be worked out first is not run: the call is shown with `<?>` in its place
    let (shown, written) = written_args(args);
    if !written {
        let text = format!("({})", std::iter::once(name.to_string()).chain(shown).collect::<Vec<_>>().join(" "));
        let html = crate::node::to_html(&Node::el_attrs("strong", vec![("class", "thumbnail-unknown".to_string())], vec![Node::text(&text)]));
        return Some(Preview { ok: true, show: "inline".into(), text, html });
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
#[tauri::command(async)]
pub fn preview_call(state: crate::session::VaultState, expr: String, place: String) -> Result<Option<Preview>, String> {
    let guard = crate::vault::hold(&state.session);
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
    fn only_arguments_that_are_written_out_are_previewed() {
        let shown = |a: &str| written_args(a);
        let yes = |a: &str| assert!(shown(a).1, "{a} is written out: {:?}", shown(a));
        let no = |a: &str, as_shown: &[&str]| assert_eq!(shown(a), (as_shown.iter().map(|s| s.to_string()).collect(), false), "{a}");
        for a in [" \"diagram.png\"", " \"a \\\" b\" 3 -2.5 #t #false", " :src \"~/x.png\" #:alt \"x\"", " 'power-level '(chat (editor)) #\\a #(1 2)", " \"x\" ; a comment (f)\n", ""] {
            yes(a);
        }
        no(" (note-field \"Vegeta\" 'portrait)", &["<?>"]);
        no(" :src path", &[":src", "<?>"]);
        no(" \"a\" (f (g)) 'b x", &["\"a\"", "<?>", "'b", "<?>"]);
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

        // a function with no thumbnail is not previewed, and a note of the user's never makes one
        assert_eq!(preview(&conn, false, "(weather :zip \"04462\")", "chat"), None);
        put(&conn, "t1", "Weather preview", "(lambda (#:zip zip) (string-append \"weather for \" zip))", &[("name", "weather")]);
        assert_eq!(preview(&conn, false, "(weather :zip \"04462\")", "chat"), None);
        // an image previews as itself, from the note it is kept in
        let p = preview(&conn, false, "(image \"Nobody\")", "editor").unwrap();
        assert_eq!((p.ok, p.show.as_str()), (true, "inline"), "{p:?}");
        assert!(p.html.contains("no image note titled"), "{p:?}");
        // nothing from the web
        let p = preview(&conn, false, "(image :src \"https://example.com/a.png\")", "editor").unwrap();
        assert!(!p.ok && p.text.contains("import it into a note"), "{p:?}");
        // an argument to work out is not run: the call is shown with <?>
        let p = preview(&conn, false, "(note (string-append \"Veg\" \"eta\"))", "chat").unwrap();
        assert_eq!((p.ok, p.show.as_str(), p.text.as_str()), (true, "inline", "(note <?>)"), "{p:?}");
        assert!(p.html.contains("thumbnail-unknown"), "{p:?}");
        // nothing runs in safe mode
        assert_eq!(preview(&conn, true, "(note \"Vegeta\")", "chat"), None);

        // every thumbnail says how and where it previews
        for (name, show, places, _) in THUMBNAILS {
            assert!(matches!(*show, "hover" | "inline") && !places.is_empty() && places.iter().all(|p| matches!(*p, "chat" | "editor")), "{name}");
        }
    }
}

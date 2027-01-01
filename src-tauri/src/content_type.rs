//! What a note's text is, and so how it is read and shown. A type is a MIME
//! type; `text/vnd.rana` is the vendor form for Rana, this app's own markup (the way
//! TiddlyWiki uses `text/vnd.tiddlywiki`), and is the default.

use crate::node::Node;

pub const NOTE: &str = "text/vnd.rana";
/// What `NOTE` was called until the type was named for the markup and not the app. Vaults are brought up to the new name
/// (`db.rs`); a script, or a note locked before then, may still say this one (`settled`).
pub const NOTE_BEFORE: &str = "text/vnd.coqui";
pub const LLM: &str = "vnd.note-chat";
pub const CALENDAR: &str = "vnd.note-calendar";
pub const SCHEME: &str = "text/x-scheme";
pub const REPL: &str = "vnd.note-repl";
pub const TEMPLATE: &str = "vnd.note-template";
pub const SYSTEM: &str = "vnd.note-system";
pub const CSS: &str = "text/css";
pub const PLAIN: &str = "text/plain";
pub const MARKDOWN: &str = "text/markdown";
/// A note locked with a password (see `locked.rs`): it is made by locking one, so it is not a type one chooses.
pub const ENCRYPTED: &str = "vnd.note-encrypted";
/// A keyring: its text is an ordinary note's, and its `data` the key that locks the notes tagged with its title
/// (design/KEYRING.design.md). It is made with `:keyring`, never by saving.
pub const KEYRING: &str = "vnd.note-keyring";

/// The type `t` names now.
pub fn settled(t: &str) -> &str {
    if t == NOTE_BEFORE {
        NOTE
    } else {
        t
    }
}

/// The types a note can have, with the name the editor shows for each.
pub const ALL: &[(&str, &str)] = &[
    (NOTE, "Rana"),
    (LLM, "Chat"),
    (REPL, "REPL"),
    (CALENDAR, "Calendar"),
    (SCHEME, "Scheme"),
    (TEMPLATE, "Template"),
    (SYSTEM, "System"),
    (CSS, "CSS"),
    (MARKDOWN, "Markdown"),
    (PLAIN, "Plain text"),
    (KEYRING, "Keyring"),
];

/// What the editor needs to know about types, for the page to ask once at the start.
#[derive(serde::Serialize)]
pub struct Types {
    default: &'static str,
    types: Vec<(&'static str, &'static str)>,
    markup: Vec<&'static str>,
    /// For a type, the types its text can be converted to (`convert_text`).
    converts: Vec<(&'static str, Vec<&'static str>)>,
}

/// The types a note of type `t` can be converted to, with its text.
fn converts_to(t: &str) -> Vec<&'static str> {
    match t {
        NOTE => vec![MARKDOWN],
        MARKDOWN => vec![NOTE],
        _ => Vec::new(),
    }
}

fn format_of(t: &str) -> Option<rana::convert::Format> {
    match t {
        NOTE => Some(rana::convert::Format::Rana),
        MARKDOWN => Some(rana::convert::Format::Markdown),
        _ => None,
    }
}

/// `content` of type `from` as text of type `to`. Nothing is saved: the page decides. What the target cannot say is lost
/// (see `rana::convert`): a script, an input or a view is dropped, and a transclusion becomes a link.
#[tauri::command]
pub fn convert_text(content: String, from: String, to: String, title: Option<String>) -> Result<String, String> {
    if !converts_to(&from).contains(&to.as_str()) {
        return Err(format!("a {from} note cannot be converted to {to}"));
    }
    let (Some(f), Some(t)) = (format_of(&from), format_of(&to)) else { return Err("unknown type".into()) };
    use rana::convert::Format::{Markdown, Rana};
    match (f, t) {
        (Rana, Markdown) => {
            Ok(rana::convert::export(&content, Markdown, title.as_deref().unwrap_or(""))?.0)
        }
        (Markdown, Rana) => rana::convert::import(&content, Markdown),
        _ => Err("not supported".into()),
    }
}

#[tauri::command]
pub fn content_types() -> Types {
    Types { default: NOTE, types: ALL.to_vec(), markup: ALL.iter().map(|(t, _)| *t).filter(|t| is_markup(t)).collect(), converts: ALL.iter().map(|(t, _)| (*t, converts_to(t))).filter(|(_, c)| !c.is_empty()).collect() }
}

/// The content type a query means by `name`: what the editor calls it (any case: `chat`, `calendar`), its MIME type, or
/// `image` / `media` for every image kept in the vault (a trailing `/` makes the family). The error lists what is known.
pub fn by_name(name: &str) -> Result<String, String> {
    let n = name.trim().to_lowercase();
    let n = settled(&n);
    if n == "encrypted" || n == ENCRYPTED {
        return Ok(ENCRYPTED.to_string());
    }
    if n == "image" || n == "images" || n == "media" {
        return Ok("image/".to_string());
    }
    if let Some((mime, _)) = ALL.iter().find(|(mime, label)| mime.to_lowercase() == n || label.to_lowercase() == n || (n == "plain" && *mime == PLAIN)) {
        return Ok((*mime).to_string());
    }
    let names: Vec<String> = ALL.iter().map(|(_, l)| l.to_lowercase()).collect();
    Err(format!("no note type \"{name}\"; use one of: {}, image", names.join(", ")))
}

/// What the editor calls the type `mime`; one it has no name for is itself.
pub fn label(mime: &str) -> &str {
    if mime == ENCRYPTED {
        return "Encrypted";
    }
    ALL.iter().find(|(m, _)| *m == mime).map_or(mime, |(_, label)| label)
}

pub fn is_llm(t: &str) -> bool {
    t == LLM
}

pub fn is_repl(t: &str) -> bool {
    t == REPL
}

pub fn is_calendar(t: &str) -> bool {
    t == CALENDAR
}

pub fn is_template(t: &str) -> bool {
    t == TEMPLATE
}

pub fn known(t: &str) -> bool {
    ALL.iter().any(|(v, _)| *v == t) || is_llm(t) || is_repl(t) || is_calendar(t)
}

/// A note that is an image kept in the vault: its type is the image's own (`image/png`), its bytes are in the
/// row's `data`, and it has no text. It is not a type one chooses for a note.
pub fn is_media(t: &str) -> bool {
    t.starts_with("image/")
}

/// Notes whose text is this app's markup: links in them are edges, a rename rewrites
/// them, and their scripts run. Markdown is shown and takes part in none of that.
pub fn is_markup(t: &str) -> bool {
    t == NOTE || t == KEYRING || is_llm(t) || is_repl(t) || is_calendar(t) || is_template(t)
}

/// The text as it was written. Code says what language it is in, and the page colours it.
fn shown_as_typed(content: &str, t: &str) -> Node {
    let text = Node::text(content);
    Node::el(
        "pre",
        vec![match t {
            SCHEME => Node::el_attrs("code", vec![("class", "language-scheme".into())], vec![text]),
            CSS => Node::el_attrs("code", vec![("class", "language-css".into())], vec![text]),
            _ => text,
        }],
    )
}

/// The page for a note's text, with any markup errors listed above it. A type
/// this app does not know is shown as typed.
pub fn page(content: &str, t: &str) -> Node {
    let empty = std::collections::HashSet::new();
    page_with_inline(content, t, &empty)
}

/// Like `page`, passing known global `:inline #t` custom tag names so they flow inline.
pub fn page_with_inline(content: &str, t: &str, global_inline: &std::collections::HashSet<String>) -> Node {
    if t == ENCRYPTED {
        crate::locked::stand_in()
    } else if is_calendar(t) {
        let prose = crate::markup::parse_with_inline(content, global_inline);
        Node::Fragment(vec![prose, Node::el("note-calendar", vec![])])
    } else if is_template(t) {
        crate::markup::parse_template_with_inline(content, global_inline)
    } else if is_markup(t) {
        crate::markup::parse_with_inline(content, global_inline)
    } else if t == MARKDOWN {
        crate::markdown::to_node(content)
    } else {
        shown_as_typed(content, t)
    }
}

/// The page's tree for `content` of type `t`, passing known global `:inline #t` custom tag names.
pub fn tree_with_inline(content: &str, t: &str, global_inline: &std::collections::HashSet<String>) -> Node {
    if t == ENCRYPTED {
        crate::locked::stand_in()
    } else if is_calendar(t) {
        let prose = crate::markup::parse_full_with_inline(content, global_inline).tree;
        Node::Fragment(vec![prose, Node::el("note-calendar", vec![])])
    } else if is_markup(t) {
        crate::markup::parse_full_with_inline(content, global_inline).tree
    } else {
        shown_as_typed(content, t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::to_html;

    #[test]
    fn notes_are_markup_and_everything_else_is_shown_as_typed() {
        assert_eq!(to_html(&page("**x**", NOTE)), "<p><strong>x</strong></p>");
        assert_eq!(to_html(&page("**x** <b>", PLAIN)), "<pre>**x** &lt;b&gt;</pre>");
        assert_eq!(to_html(&page("**x**", "application/x-unknown")), "<pre>**x**</pre>");
        assert_eq!(to_html(&tree_with_inline("**x**", PLAIN, &Default::default())), "<pre>**x**</pre>");
        assert!(known(NOTE) && known(PLAIN) && known(MARKDOWN) && !known("text/note"));
        assert!(is_markup(NOTE) && !is_markup(PLAIN));
    }

    #[test]
    fn the_editor_is_told_the_types_the_default_and_which_are_markup() {
        let t = content_types();
        assert_eq!(t.default, NOTE);
        assert_eq!(
            t.types,
            vec![
                (NOTE, "Rana"),
                (LLM, "Chat"),
                (REPL, "REPL"),
                (CALENDAR, "Calendar"),
                (SCHEME, "Scheme"),
                (TEMPLATE, "Template"),
                (SYSTEM, "System"),
                (CSS, "CSS"),
                (MARKDOWN, "Markdown"),
                (PLAIN, "Plain text"),
                (KEYRING, "Keyring")
            ]
        );
        assert_eq!(t.markup, vec![NOTE, LLM, REPL, CALENDAR, TEMPLATE, KEYRING]);
        assert_eq!(to_html(&page("body { color: red; }", CSS)), "<pre><code class=\"language-css\">body { color: red; }</code></pre>");
        assert!(!is_markup(CSS));
        assert!(known(CSS));
    }

    #[test]
    fn markdown_is_shown_when_it_is_the_page_and_as_typed_when_included() {
        assert_eq!(to_html(&page("**x**", MARKDOWN)), "<p><strong>x</strong></p>");
        assert_eq!(to_html(&tree_with_inline("**x**", MARKDOWN, &Default::default())), "<pre>**x**</pre>");
        assert!(!is_markup(MARKDOWN));
    }
}

#[cfg(test)]
mod convert_tests {
    use super::*;

    #[test]
    fn rana_and_markdown_convert_both_ways() {
        let md = convert_text("# Hi\n\nsome **bold** and _it_".into(), NOTE.into(), MARKDOWN.into(), Some("T".into())).unwrap();
        assert!(md.contains("# Hi") && md.contains("**bold**"), "{}", md);
        let back = convert_text(md, MARKDOWN.into(), NOTE.into(), None).unwrap();
        assert!(back.contains("# Hi") && back.contains("**bold**"), "{}", back);
    }

    #[test]
    fn other_types_do_not_convert() {
        assert!(convert_text("x".into(), PLAIN.into(), NOTE.into(), None).is_err());
        assert!(convert_text("x".into(), NOTE.into(), NOTE.into(), None).is_err());
    }
}

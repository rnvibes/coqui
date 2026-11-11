//! The node tree, and the only code that writes HTML.
//!
//! Parsers and scripts produce nodes. This writer escapes every string and
//! emits only the tags and attributes on its allowlists.

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Text(String),
    Element { tag: String, attrs: Vec<(String, String)>, children: Vec<Node> },
    Fragment(Vec<Node>),
}

impl Node {
    pub fn text(s: impl Into<String>) -> Node {
        Node::Text(s.into())
    }

    pub fn el(tag: &str, children: Vec<Node>) -> Node {
        Node::Element { tag: tag.to_string(), attrs: Vec::new(), children }
    }

    pub fn el_attrs(tag: &str, attrs: Vec<(&str, String)>, children: Vec<Node>) -> Node {
        Node::Element {
            tag: tag.to_string(),
            attrs: attrs.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
            children,
        }
    }
}

pub const TAGS: &[&str] = &[
    "h1", "h2", "h3", "h4", "h5", "h6", "p", "div", "span", "section", "article", "ul", "ol", "li", "table", "thead",
    "tbody", "tr", "th", "td", "a", "img", "strong", "em", "code", "pre", "blockquote", "sub", "sup", "small", "mark",
    "del", "ins", "br", "hr", "details", "summary", "figure", "figcaption", "input", "select", "option", "textarea", "label",
];

pub const VOID: &[&str] = &["br", "hr", "img", "input"];

const ATTRS: &[&str] = &[
    "class", "id", "href", "src", "alt", "title", "lang", "colspan", "rowspan", "open", "type", "value", "min", "max", "step",
    "checked", "disabled", "selected", "readonly", "role", "rows", "name", "placeholder", "pattern", "minlength", "maxlength",
    "required", "start",
];

/// The kinds of `<input>` a note can make: every one that holds a value a note can
/// keep. Not files (no file storage yet), hidden fields, or buttons and images
/// (nothing here submits a form).
const INPUT_TYPES: &[&str] = &[
    "text", "search", "email", "url", "tel", "password", "color", "month", "week", "number", "range", "checkbox", "radio", "date",
    "time", "datetime-local",
];

const STYLE_PROPS: &[&str] = &["text-align", "color", "font-weight", "font-style", "text-decoration", "white-space"];

pub fn escape(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

/// `http`, `https`, `mailto` and relative paths. Nothing else (`javascript:`, `data:`).
pub fn url_ok(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    if u.starts_with("http://") || u.starts_with("https://") || u.starts_with("mailto:") {
        return true;
    }
    match u.find(':') {
        None => true,
        Some(colon) => u[..colon].contains(['/', '?', '#']),
    }
}

/// Keep the declarations whose property is on the list and whose value is plain.
fn clean_style(style: &str) -> String {
    style
        .split(';')
        .filter_map(|decl| {
            let (prop, value) = decl.split_once(':')?;
            let (prop, value) = (prop.trim().to_ascii_lowercase(), value.trim());
            let lower = value.to_ascii_lowercase();
            let ok = STYLE_PROPS.contains(&prop.as_str())
                && !value.is_empty()
                && !lower.contains("url(")
                && !lower.contains("expression(")
                && !lower.contains(['\\', '<', '>', '"', '{', '}']);
            ok.then(|| format!("{prop}: {value}"))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn attr_ok(name: &str) -> bool {
    if name.starts_with("on") {
        return false;
    }
    ATTRS.contains(&name) || name.starts_with("data-") || name.starts_with("aria-") || name == "style"
}

pub fn write_html(node: &Node, out: &mut String) {
    match node {
        Node::Text(s) => escape(s, out),
        Node::Fragment(children) => children.iter().for_each(|c| write_html(c, out)),
        Node::Element { tag, attrs, children } => {
            if !TAGS.contains(&tag.as_str()) {
                out.push_str("<span class=\"error\">render error: tag `");
                escape(tag, out);
                out.push_str("` is not allowed</span>");
                return;
            }
            out.push('<');
            out.push_str(tag);
            for (name, value) in attrs {
                if !attr_ok(name) {
                    continue;
                }
                let value = match name.as_str() {
                    "type" if !(tag == "input" && INPUT_TYPES.contains(&value.as_str())) => continue,
                    // `name` on other elements could shadow things on `document`
                    "name" if tag != "input" => continue,
                    "href" | "src" if !url_ok(value) => continue,
                    "style" => {
                        let cleaned = clean_style(value);
                        if cleaned.is_empty() {
                            continue;
                        }
                        cleaned
                    }
                    _ => value.clone(),
                };
                out.push(' ');
                out.push_str(name);
                out.push_str("=\"");
                escape(&value, out);
                out.push('"');
            }
            out.push('>');
            if VOID.contains(&tag.as_str()) {
                return;
            }
            children.iter().for_each(|c| write_html(c, out));
            out.push_str("</");
            out.push_str(tag);
            out.push('>');
        }
    }
}

pub fn to_html(node: &Node) -> String {
    let mut out = String::new();
    write_html(node, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_text_and_attributes() {
        let n = Node::el_attrs("a", vec![("title", "a\"b".into())], vec![Node::text("<x> & y")]);
        assert_eq!(to_html(&n), "<a title=\"a&quot;b\">&lt;x&gt; &amp; y</a>");
    }

    #[test]
    fn unknown_tags_are_errors_not_markup() {
        let n = Node::el("script", vec![Node::text("alert(1)")]);
        let html = to_html(&n);
        assert!(!html.contains("<script"));
        assert!(html.contains("not allowed"));
        assert!(to_html(&Node::el("map", vec![])).contains("not allowed"));
    }

    #[test]
    fn event_handlers_and_bad_urls_are_dropped() {
        let n = Node::el_attrs(
            "a",
            vec![("onclick", "x()".into()), ("href", "javascript:alert(1)".into()), ("class", "k".into())],
            vec![],
        );
        assert_eq!(to_html(&n), "<a class=\"k\"></a>");
        let ok = Node::el_attrs("a", vec![("href", "https://example.com/a?b=c".into())], vec![]);
        assert_eq!(to_html(&ok), "<a href=\"https://example.com/a?b=c\"></a>");
        let rel = Node::el_attrs("img", vec![("src", "files/x.png".into())], vec![]);
        assert_eq!(to_html(&rel), "<img src=\"files/x.png\">");
        let data = Node::el_attrs("img", vec![("src", "data:image/png;base64,AA".into())], vec![]);
        assert_eq!(to_html(&data), "<img>");
    }

    #[test]
    fn inputs_are_limited_to_safe_kinds_and_keep_their_data_attributes() {
        let ok = Node::el_attrs("input", vec![("type", "range".into()), ("min", "0".into()), ("data-bind", "title".into()), ("onchange", "x()".into())], vec![]);
        assert_eq!(to_html(&ok), "<input type=\"range\" min=\"0\" data-bind=\"title\">");
        for bad in ["file", "image", "submit", "hidden", "button", "reset", "javascript"] {
            let n = Node::el_attrs("input", vec![("type", bad.into())], vec![]);
            assert_eq!(to_html(&n), "<input>", "{bad}");
        }
        let a = Node::el_attrs("a", vec![("type", "text".into()), ("name", "x".into())], vec![]);
        assert_eq!(to_html(&a), "<a></a>", "type and name are only for inputs");
        for good in ["email", "url", "tel", "search", "password", "color", "month", "week", "radio"] {
            let n = Node::el_attrs("input", vec![("type", good.into()), ("name", "g".into()), ("pattern", "[a-z]+".into())], vec![]);
            assert_eq!(to_html(&n), format!("<input type=\"{good}\" name=\"g\" pattern=\"[a-z]+\">"), "{good}");
        }
        let sel = Node::el("select", vec![Node::el_attrs("option", vec![("value", "a".into()), ("selected", "".into())], vec![Node::text("a")])]);
        assert_eq!(to_html(&sel), "<select><option value=\"a\" selected=\"\">a</option></select>");
    }

    #[test]
    fn style_keeps_only_listed_properties() {
        let n = Node::el_attrs("td", vec![("style", "text-align: right; background: url(x); position: fixed".into())], vec![]);
        assert_eq!(to_html(&n), "<td style=\"text-align: right\"></td>");
        let all_bad = Node::el_attrs("td", vec![("style", "background: url(x)".into())], vec![]);
        assert_eq!(to_html(&all_bad), "<td></td>");
    }
}

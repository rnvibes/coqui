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

/// Standard CSS properties that style the element and nothing else. Not listed, so refused: vendor
/// prefixes (`-moz-`, `-webkit-`), anything that places an element outside the flow or over the app
/// (`position`, `top`, `z-index`, `float`, `transform`), anything that loads or injects (`content`,
/// `cursor`, `filter`, `mask`, `list-style-image`), and custom properties.
const STYLE_PROPS: &[&str] = &[
    // text
    "color", "font", "font-family", "font-size", "font-style", "font-weight", "font-variant", "font-stretch", "line-height",
    "letter-spacing", "word-spacing", "text-align", "text-decoration", "text-decoration-line", "text-decoration-color",
    "text-decoration-style", "text-decoration-thickness", "text-underline-offset", "text-indent", "text-transform",
    "text-overflow", "text-shadow", "white-space", "word-break", "overflow-wrap", "hyphens", "tab-size", "vertical-align",
    "direction", "writing-mode", "list-style", "list-style-type", "list-style-position",
    // box
    "display", "visibility", "opacity", "box-sizing", "aspect-ratio", "overflow", "overflow-x", "overflow-y",
    "width", "min-width", "max-width", "height", "min-height", "max-height",
    "margin", "margin-top", "margin-right", "margin-bottom", "margin-left",
    "padding", "padding-top", "padding-right", "padding-bottom", "padding-left",
    "border", "border-top", "border-right", "border-bottom", "border-left",
    "border-width", "border-style", "border-color", "border-radius", "border-collapse", "border-spacing",
    "border-top-width", "border-right-width", "border-bottom-width", "border-left-width",
    "border-top-style", "border-right-style", "border-bottom-style", "border-left-style",
    "border-top-color", "border-right-color", "border-bottom-color", "border-left-color",
    "border-top-left-radius", "border-top-right-radius", "border-bottom-left-radius", "border-bottom-right-radius",
    "outline", "outline-color", "outline-style", "outline-width", "outline-offset", "box-shadow",
    "background", "background-color", "background-size", "background-position", "background-repeat", "background-clip",
    // flex, grid, columns, tables
    "flex", "flex-direction", "flex-wrap", "flex-flow", "flex-grow", "flex-shrink", "flex-basis", "order",
    "gap", "row-gap", "column-gap", "justify-content", "justify-items", "justify-self", "align-items", "align-content",
    "align-self", "place-items", "place-content", "place-self",
    "grid", "grid-template", "grid-template-columns", "grid-template-rows", "grid-template-areas", "grid-area",
    "grid-column", "grid-row", "grid-auto-flow", "grid-auto-columns", "grid-auto-rows",
    "columns", "column-count", "column-width", "column-rule", "table-layout", "caption-side", "empty-cells",
];

/// The only functions a value may call: colours, arithmetic, gradients. Everything else is refused,
/// which keeps out `url()`, `image-set()`, `attr()`, `env()` and `var()`.
const STYLE_FUNCTIONS: &[&str] = &[
    "rgb", "rgba", "hsl", "hsla", "hwb", "lab", "lch", "oklab", "oklch", "color", "color-mix",
    "calc", "min", "max", "clamp", "minmax", "repeat", "fit-content",
    "linear-gradient", "radial-gradient", "conic-gradient",
    "repeating-linear-gradient", "repeating-radial-gradient", "repeating-conic-gradient",
];

/// Every `name(` in the value names a function on the list.
fn functions_ok(value: &str) -> bool {
    value.match_indices('(').all(|(i, _)| {
        let name: String = value[..i].chars().rev().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect::<Vec<_>>().into_iter().rev().collect();
        STYLE_FUNCTIONS.contains(&name.as_str())
    })
}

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

/// Whether a value is plain: only listed functions, no `!important`, no `@`, no comments, no escapes.
fn value_ok(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    !value.is_empty() && functions_ok(&lower) && !lower.contains("/*") && !lower.contains(['\\', '<', '>', '"', '{', '}', '@', '!'])
}

/// Why a declaration is refused, if it is: the property is not on the list, or the value is not plain.
pub fn style_problem(prop: &str, value: &str) -> Option<String> {
    let prop = prop.to_ascii_lowercase();
    if !STYLE_PROPS.contains(&prop.as_str()) {
        return Some(format!("`{prop}` is not an allowed style property"));
    }
    if !value_ok(value) {
        return Some(format!("the value of `{prop}` is not allowed: no `url()` or unlisted function, `!important`, `@`, comment or escape"));
    }
    None
}

/// Keep the declarations that pass `style_problem`.
fn clean_style(style: &str) -> String {
    style
        .split(';')
        .filter_map(|decl| {
            let (prop, value) = decl.split_once(':')?;
            let (prop, value) = (prop.trim().to_ascii_lowercase(), value.trim());
            style_problem(&prop, value).is_none().then(|| format!("{prop}: {value}"))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// A name a stylesheet rule may select: lowercase letters, digits and hyphens, starting with a letter.
pub fn css_name_ok(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_ascii_lowercase()) && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The part of a note's id that a scope marker keeps.
pub fn scope_id(id: &str) -> String {
    id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect()
}

/// The tag a note's own rules are written under. Only the code that builds a page makes it, with
/// the `scope` attribute first and then one attribute per rule: the class it selects, and its
/// declarations. It is written as a `<style>` that reaches only inside that note's scope marker
/// (`data-css`), and stops at the marker of any other note inside it. Every part is checked again here.
pub const RULES: &str = "coqui-rules";

fn write_rules(attrs: &[(String, String)], out: &mut String) {
    let scope = attrs.iter().find(|(k, _)| k == "scope").map(|(_, v)| scope_id(v)).unwrap_or_default();
    let rules: Vec<String> = attrs
        .iter()
        .filter(|(k, _)| css_name_ok(k))
        .filter_map(|(class, decls)| {
            let cleaned = clean_style(decls);
            (!cleaned.is_empty()).then(|| format!(".{class} {{ {cleaned} }}"))
        })
        .collect();
    if scope.is_empty() || rules.is_empty() {
        return;
    }
    out.push_str(&format!("<style>@scope ([data-css=\"{scope}\"]) to ([data-css]) {{ {} }}</style>", rules.join(" ")));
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
        Node::Element { tag, attrs, .. } if tag == RULES => write_rules(attrs, out),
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
        let boxed = Node::el_attrs("div", vec![("style", "border: 1px solid blue; padding: 4px; position: fixed".into())], vec![]);
        assert_eq!(to_html(&boxed), "<div style=\"border: 1px solid blue; padding: 4px\"></div>");
        let kept = "background: linear-gradient(to right, rgb(1, 2, 3), #fff); width: calc(100% - 2em); font-family: 'Fira Code', monospace";
        let n = Node::el_attrs("div", vec![("style", kept.into())], vec![]);
        assert_eq!(to_html(&n), format!("<div style=\"{kept}\"></div>"));
        for bad in [
            "background: url(http://x/y.png)", "background-image: url(x)", "color: red !important", "color: var(--x)",
            "-moz-binding: none", "-webkit-box-shadow: 0 0 1px red", "width: attr(x)", "color: red /* c */",
            "transform: rotate(9deg)", "z-index: 9", "content: 'x'", "cursor: pointer", "--x: 1", "width: foo(1)",
        ] {
            let n = Node::el_attrs("div", vec![("style", bad.into())], vec![]);
            assert_eq!(to_html(&n), "<div></div>", "{bad}");
        }
        let all_bad =Node::el_attrs("td", vec![("style", "background: url(x)".into())], vec![]);
        assert_eq!(to_html(&all_bad), "<td></td>");
    }
}

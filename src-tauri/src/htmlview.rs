//! In-house HTML parser and renderer for the file viewer and for importing `.html`/`.htm` files into Rana.

use std::path::Path;

use crate::markdown::{image_node, resolve_disk_image, scheme_ok};
use crate::node::Node;

pub fn is_html(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
}

pub struct HtmlImport {
    pub title: Option<String>,
    pub content: String,
}

#[derive(Debug, Clone)]
enum HtmlNode {
    Text(String),
    El {
        tag: String,
        attrs: Vec<(String, String)>,
        children: Vec<HtmlNode>,
    },
}

struct ParsedHtml {
    title: Option<String>,
    nodes: Vec<HtmlNode>,
}

const VOID_TAGS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr",
];

const RAW_SKIP_TAGS: &[&str] = &["script", "style", "noscript", "template", "svg"];

const BLOCK_TAGS: &[&str] = &[
    "address", "article", "aside", "blockquote", "dd", "details", "dialog", "div", "dl", "dt", "fieldset",
    "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hgroup",
    "hr", "li", "main", "nav", "ol", "p", "pre", "section", "table", "ul",
];

/// Split HTML into ~`piece`-byte chunks at closing block tags so each piece can be parsed as a fragment.
pub fn plan(text: &str, piece: usize) -> Vec<usize> {
    let mut cuts = vec![0usize];
    let bytes = text.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'<' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            if let Some(gt) = text[i..].find('>') {
                let tag = text[i + 2..i + gt].trim().to_ascii_lowercase();
                let end = i + gt + 1;
                let is_cut_tag = matches!(
                    tag.as_str(),
                    "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "table" | "blockquote" | "pre" | "section" | "article" | "div"
                );
                if is_cut_tag && end - cuts[cuts.len() - 1] >= piece && end < text.len() {
                    cuts.push(end);
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }

    if *cuts.last().unwrap() < text.len() {
        cuts.push(text.len());
    }
    cuts
}

pub fn to_node(src: &str, base: Option<&Path>) -> Node {
    let parsed = parse_html(src);
    let body_nodes = find_body_or_all(&parsed.nodes);
    Node::Fragment(body_nodes.iter().filter_map(|n| html_to_node(n, base)).collect())
}

pub fn to_rana(src: &str, base: Option<&Path>) -> HtmlImport {
    let parsed = parse_html(src);
    let body_nodes = find_body_or_all(&parsed.nodes);
    let mut blocks = Vec::new();
    for n in body_nodes {
        let s = html_block_to_rana(n, base);
        let t = s.trim();
        if !t.is_empty() {
            blocks.push(t.to_string());
        }
    }
    HtmlImport {
        title: parsed.title,
        content: blocks.join("\n\n"),
    }
}

fn find_body_or_all(nodes: &[HtmlNode]) -> &[HtmlNode] {
    for n in nodes {
        if let HtmlNode::El { tag, children, .. } = n {
            if tag == "body" {
                return children;
            }
            if tag == "html" {
                let inner = find_body_or_all(children);
                if !std::ptr::eq(inner, children.as_slice()) {
                    return inner;
                }
            }
        }
    }
    nodes
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    while let Some(amp_rel) = s[i..].find('&') {
        out.push_str(&s[i..i + amp_rel]);
        let rest = &s[i + amp_rel..];
        if let Some(semi) = rest[..rest.len().min(12)].find(';') {
            let name = &rest[1..semi];
            let decoded = match name {
                "amp" => Some("&".to_string()),
                "lt" => Some("<".to_string()),
                "gt" => Some(">".to_string()),
                "quot" => Some("\"".to_string()),
                "apos" | "#39" => Some("'".to_string()),
                "nbsp" => Some("\u{00A0}".to_string()),
                "mdash" => Some("—".to_string()),
                "ndash" => Some("–".to_string()),
                "hellip" => Some("…".to_string()),
                "copy" => Some("©".to_string()),
                "reg" => Some("®".to_string()),
                "trade" => Some("™".to_string()),
                _ if name.starts_with("#x") || name.starts_with("#X") => u32::from_str_radix(&name[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
                    .map(|c| c.to_string()),
                _ if name.starts_with('#') => name[1..]
                    .parse::<u32>()
                    .ok()
                    .and_then(char::from_u32)
                    .map(|c| c.to_string()),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push_str(&ch);
                i = i + amp_rel + semi + 1;
                continue;
            }
        }
        out.push('&');
        i += amp_rel + 1;
    }
    out.push_str(&s[i..]);
    out
}

fn parse_attrs(raw: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'/' {
            break;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'/' {
            i += 1;
        }
        let name = raw[name_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let val = if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let v_start = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                let v = decode_entities(&raw[v_start..i]);
                if i < bytes.len() {
                    i += 1;
                }
                v
            } else {
                let v_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                decode_entities(&raw[v_start..i])
            }
        } else {
            String::new()
        };
        if !name.is_empty() {
            attrs.push((name, val));
        }
    }
    attrs
}

fn find_tag_end(s: &str, start: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = start;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        match quote {
            Some(q) if bytes[i] == q => quote = None,
            Some(_) => {}
            None if bytes[i] == b'"' || bytes[i] == b'\'' => quote = Some(bytes[i]),
            None if bytes[i] == b'>' => return Some(i),
            None => {}
        }
        i += 1;
    }
    None
}

struct Frame {
    tag: String,
    attrs: Vec<(String, String)>,
    children: Vec<HtmlNode>,
}

fn close_frame(stack: &mut Vec<Frame>, title: &mut Option<String>) {
    let Some(frame) = stack.pop() else { return };
    if frame.tag == "title" {
        let mut t = String::new();
        collect_text(&frame.children, &mut t);
        let trimmed = t.trim().to_string();
        if !trimmed.is_empty() && title.is_none() {
            *title = Some(trimmed);
        }
        return;
    }
    if frame.tag == "head" {
        return;
    }
    let node = HtmlNode::El {
        tag: frame.tag,
        attrs: frame.attrs,
        children: frame.children,
    };
    stack.last_mut().unwrap().children.push(node);
}

fn collect_text(nodes: &[HtmlNode], out: &mut String) {
    for n in nodes {
        match n {
            HtmlNode::Text(t) => out.push_str(t),
            HtmlNode::El { children, .. } => collect_text(children, out),
        }
    }
}

fn parse_html(src: &str) -> ParsedHtml {
    let mut stack = vec![Frame {
        tag: String::new(),
        attrs: Vec::new(),
        children: Vec::new(),
    }];
    let mut title = None;
    let mut i = 0usize;
    let bytes = src.as_bytes();

    while i < bytes.len() {
        if bytes[i] == b'<' {
            // Comment
            if src[i..].starts_with("<!--") {
                if let Some(end) = src[i + 4..].find("-->") {
                    i = i + 4 + end + 3;
                    continue;
                }
                break;
            }
            // Doctype / declaration / PI
            if src[i..].starts_with("<!") || src[i..].starts_with("<?") {
                if let Some(gt) = src[i..].find('>') {
                    i = i + gt + 1;
                    continue;
                }
                break;
            }
            // Closing tag
            if src[i..].starts_with("</") {
                if let Some(gt) = src[i..].find('>') {
                    let tag = src[i + 2..i + gt].trim().to_ascii_lowercase();
                    if let Some(pos) = stack.iter().rposition(|f| f.tag == tag) {
                        while stack.len() > pos {
                            close_frame(&mut stack, &mut title);
                        }
                    }
                    i = i + gt + 1;
                    continue;
                }
            }
            // Opening tag
            if let Some(gt) = find_tag_end(src, i + 1) {
                let inside = &src[i + 1..gt];
                let self_closing = inside.trim_end().ends_with('/');
                let inside_clean = if self_closing {
                    inside.trim_end().strip_suffix('/').unwrap_or(inside)
                } else {
                    inside
                };
                let mut parts = inside_clean.splitn(2, |c: char| c.is_ascii_whitespace());
                let tag = parts.next().unwrap_or("").to_ascii_lowercase();
                if tag.is_empty() || !tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                    stack.last_mut().unwrap().children.push(HtmlNode::Text("<".into()));
                    i += 1;
                    continue;
                }
                let attr_str = parts.next().unwrap_or("");
                let attrs = parse_attrs(attr_str);

                // Skip raw tags like <script>, <style>, <svg>
                if RAW_SKIP_TAGS.contains(&tag.as_str()) {
                    let close_pat = format!("</{tag}");
                    if !self_closing {
                        let lower_rest = src[gt + 1..].to_ascii_lowercase();
                        if let Some(close_rel) = lower_rest.find(&close_pat) {
                            if let Some(close_gt) = src[gt + 1 + close_rel..].find('>') {
                                i = gt + 1 + close_rel + close_gt + 1;
                                continue;
                            }
                        }
                        break;
                    }
                    i = gt + 1;
                    continue;
                }

                // Auto-close <p> when a block tag opens, or <li> on sibling <li>
                if stack.last().is_some_and(|f| f.tag == "p") && BLOCK_TAGS.contains(&tag.as_str()) {
                    close_frame(&mut stack, &mut title);
                } else if tag == "li" && stack.last().is_some_and(|f| f.tag == "li") {
                    close_frame(&mut stack, &mut title);
                }

                if self_closing || VOID_TAGS.contains(&tag.as_str()) {
                    stack.last_mut().unwrap().children.push(HtmlNode::El {
                        tag,
                        attrs,
                        children: Vec::new(),
                    });
                } else {
                    stack.push(Frame {
                        tag,
                        attrs,
                        children: Vec::new(),
                    });
                }
                i = gt + 1;
                continue;
            }
        }

        // Text run
        let next_lt = src[i..].find('<').map(|rel| i + rel).unwrap_or(bytes.len());
        let text = decode_entities(&src[i..next_lt]);
        if !text.is_empty() {
            stack.last_mut().unwrap().children.push(HtmlNode::Text(text));
        }
        i = next_lt;
    }

    while stack.len() > 1 {
        close_frame(&mut stack, &mut title);
    }

    ParsedHtml {
        title,
        nodes: stack.pop().unwrap().children,
    }
}

fn attr_of<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

fn html_to_node(node: &HtmlNode, base: Option<&Path>) -> Option<Node> {
    match node {
        HtmlNode::Text(t) => Some(Node::text(t)),
        HtmlNode::El { tag, attrs, children } => {
            let kids: Vec<Node> = children.iter().filter_map(|c| html_to_node(c, base)).collect();
            match tag.as_str() {
                "img" => {
                    let src = attr_of(attrs, "src")?;
                    let alt = attr_of(attrs, "alt").unwrap_or("");
                    image_node(src, alt, base)
                }
                "a" => {
                    if let Some(href) = attr_of(attrs, "href") {
                        if scheme_ok(href, &["http://", "https://", "mailto:"]) {
                            return Some(Node::el_attrs("a", vec![("href", href.to_string())], kids));
                        }
                    }
                    Some(Node::Fragment(kids))
                }
                "b" | "strong" => Some(Node::el("strong", kids)),
                "i" | "em" => Some(Node::el("em", kids)),
                "u" => Some(Node::el_attrs("span", vec![("style", "text-decoration: underline".into())], kids)),
                "s" | "strike" | "del" => Some(Node::el("del", kids)),
                "br" | "hr" => Some(Node::el(tag, Vec::new())),
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div" | "span" | "section" | "article"
                | "aside" | "header" | "footer" | "main" | "ul" | "ol" | "li" | "table" | "thead"
                | "tbody" | "tr" | "th" | "td" | "code" | "pre" | "blockquote" | "sub" | "sup"
                | "small" | "mark" | "ins" | "details" | "summary" | "figure" | "figcaption" => {
                    Some(Node::el(tag, kids))
                }
                _ => Some(Node::Fragment(kids)),
            }
        }
    }
}

fn inline_children_to_rana(children: &[HtmlNode], base: Option<&Path>) -> String {
    let mut out = String::new();
    for c in children {
        out.push_str(&html_inline_to_rana(c, base));
    }
    out
}

fn html_inline_to_rana(node: &HtmlNode, base: Option<&Path>) -> String {
    match node {
        HtmlNode::Text(t) => t.clone(),
        HtmlNode::El { tag, attrs, children } => match tag.as_str() {
            "b" | "strong" => format!("**{}**", inline_children_to_rana(children, base).trim()),
            "i" | "em" => format!("_{}_", inline_children_to_rana(children, base).trim()),
            "u" => format!("__{}__", inline_children_to_rana(children, base).trim()),
            "s" | "strike" | "del" => format!("~{}~", inline_children_to_rana(children, base).trim()),
            "code" => {
                let mut t = String::new();
                collect_text(children, &mut t);
                format!("`{t}`")
            }
            "br" => "<br/>".to_string(),
            "img" => {
                let Some(src) = attr_of(attrs, "src") else { return String::new() };
                if scheme_ok(src, &["http://", "https://"]) {
                    format!("<image src=\"{}\"/>", src.replace('"', "&quot;"))
                } else if let Some(full) = resolve_disk_image(src, base) {
                    format!("<image path=\"{}\"/>", full.replace('"', "&quot;"))
                } else {
                    attr_of(attrs, "alt").unwrap_or("").to_string()
                }
            }
            "a" => {
                let label = inline_children_to_rana(children, base);
                if let Some(href) = attr_of(attrs, "href") {
                    if scheme_ok(href, &["http://", "https://", "mailto:"]) {
                        let target = href.replace('"', "&quot;");
                        if label.trim().is_empty() {
                            return format!("<link to=\"{target}\"/>");
                        }
                        return format!("<link to=\"{target}\">{label}</link>");
                    }
                }
                label
            }
            "sub" => format!("<sub>{}</sub>", inline_children_to_rana(children, base)),
            "sup" => format!("<sup>{}</sup>", inline_children_to_rana(children, base)),
            _ => inline_children_to_rana(children, base),
        },
    }
}

fn html_block_to_rana(node: &HtmlNode, base: Option<&Path>) -> String {
    match node {
        HtmlNode::Text(t) => t.split_whitespace().collect::<Vec<_>>().join(" "),
        HtmlNode::El { tag, children, .. } => match tag.as_str() {
            "h1" => format!("# {}", inline_children_to_rana(children, base).trim()),
            "h2" => format!("## {}", inline_children_to_rana(children, base).trim()),
            "h3" => format!("### {}", inline_children_to_rana(children, base).trim()),
            "h4" => format!("#### {}", inline_children_to_rana(children, base).trim()),
            "h5" => format!("##### {}", inline_children_to_rana(children, base).trim()),
            "h6" => format!("###### {}", inline_children_to_rana(children, base).trim()),
            "p" => inline_children_to_rana(children, base).split_whitespace().collect::<Vec<_>>().join(" "),
            "hr" => "<hr/>".to_string(),
            "pre" => {
                let mut body = String::new();
                collect_text(children, &mut body);
                format!("<code>\n{}\n</code>", body.trim_matches('\n'))
            }
            "blockquote" => {
                let inner: Vec<String> = children
                    .iter()
                    .map(|c| html_block_to_rana(c, base))
                    .filter(|s| !s.trim().is_empty())
                    .collect();
                inner
                    .join("\n\n")
                    .lines()
                    .map(|l| if l.trim().is_empty() { ">".to_string() } else { format!("> {l}") })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            "ul" | "ol" => {
                let mut lines = Vec::new();
                list_to_rana(node, "", &mut lines, base);
                lines.join("\n")
            }
            "table" => table_to_rana(node, base),
            "div" | "section" | "article" | "main" | "header" | "footer" | "aside" | "figure" | "details" => children
                .iter()
                .map(|c| html_block_to_rana(c, base))
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n\n"),
            _ => html_inline_to_rana(node, base).split_whitespace().collect::<Vec<_>>().join(" "),
        },
    }
}

fn list_to_rana(node: &HtmlNode, prefix: &str, out: &mut Vec<String>, base: Option<&Path>) {
    let HtmlNode::El { tag, children, .. } = node else { return };
    let mark = if tag == "ol" { '+' } else { '*' };
    let cur = format!("{prefix}{mark}");
    for child in children {
        if let HtmlNode::El { tag: li_tag, children: li_kids, .. } = child {
            if li_tag == "li" {
                let mut inline_parts = Vec::new();
                let mut nested = Vec::new();
                for k in li_kids {
                    match k {
                        HtmlNode::El { tag: t, .. } if t == "ul" || t == "ol" => nested.push(k),
                        _ => inline_parts.push(html_inline_to_rana(k, base)),
                    }
                }
                let text = inline_parts.join("").split_whitespace().collect::<Vec<_>>().join(" ");
                if !text.is_empty() {
                    out.push(format!("{cur} {text}"));
                }
                for sub in nested {
                    list_to_rana(sub, &cur, out, base);
                }
            }
        }
    }
}

fn table_to_rana(node: &HtmlNode, base: Option<&Path>) -> String {
    let mut head_rows: Vec<Vec<String>> = Vec::new();
    let mut body_rows: Vec<Vec<String>> = Vec::new();

    fn collect_rows(n: &HtmlNode, in_thead: bool, head_rows: &mut Vec<Vec<String>>, body_rows: &mut Vec<Vec<String>>, base: Option<&Path>) {
        let HtmlNode::El { tag, children, .. } = n else { return };
        match tag.as_str() {
            "thead" => {
                for c in children {
                    collect_rows(c, true, head_rows, body_rows, base);
                }
            }
            "tbody" | "table" => {
                for c in children {
                    collect_rows(c, in_thead, head_rows, body_rows, base);
                }
            }
            "tr" => {
                let mut cells = Vec::new();
                let mut all_th = !children.is_empty();
                for c in children {
                    if let HtmlNode::El { tag: ct, children: ck, .. } = c {
                        if ct == "th" || ct == "td" {
                            if ct != "th" {
                                all_th = false;
                            }
                            let txt = inline_children_to_rana(ck, base).split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "\\|");
                            cells.push(txt);
                        }
                    }
                }
                if !cells.is_empty() {
                    if (in_thead || all_th) && head_rows.is_empty() {
                        head_rows.push(cells);
                    } else {
                        body_rows.push(cells);
                    }
                }
            }
            _ => {}
        }
    }

    collect_rows(node, false, &mut head_rows, &mut body_rows, base);
    let cols = head_rows
        .first()
        .or_else(|| body_rows.first())
        .map_or(0, |r| r.len());
    if cols == 0 {
        return String::new();
    }
    let mut out = Vec::new();
    if let Some(h) = head_rows.first() {
        out.push(format!("| {} |", h.join(" | ")));
        out.push(format!("|{}|", vec![" --- "; cols].join("|")));
    }
    for r in body_rows {
        out.push(format!("| {} |", r.join(" | ")));
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::to_html;

    #[test]
    fn strips_scripts_and_renders_semantic_html_and_rana() {
        let html_src = "<html><head><title>Web Page</title><style>body{color:red}</style><script>alert(1)</script></head><body><h1>Hello</h1><p>A <b>bold</b> and <i>italic</i> <a href=\"https://example.com\">link</a>.</p><ul><li>One<ul><li>Two</li></ul></li></ul></body></html>";
        let rendered = to_html(&to_node(html_src, None));
        assert!(!rendered.contains("alert"), "{rendered}");
        assert!(!rendered.contains("color:red"), "{rendered}");
        assert!(rendered.contains("<h1>Hello</h1>"), "{rendered}");
        assert!(rendered.contains("<strong>bold</strong>"), "{rendered}");
        assert!(rendered.contains("<em>italic</em>"), "{rendered}");
        assert!(rendered.contains("<a href=\"https://example.com\">link</a>"), "{rendered}");

        let imp = to_rana(html_src, None);
        assert_eq!(imp.title.as_deref(), Some("Web Page"));
        assert!(imp.content.contains("# Hello"), "{}", imp.content);
        assert!(imp.content.contains("**bold**"), "{}", imp.content);
        assert!(imp.content.contains("_italic_"), "{}", imp.content);
        assert!(imp.content.contains("<link to=\"https://example.com\">link</link>"), "{}", imp.content);
        assert!(imp.content.contains("* One\n** Two"), "{}", imp.content);
    }

    #[test]
    fn plan_chunks_at_block_boundaries() {
        let mut s = String::from("<html><body>");
        for i in 0..30 {
            s.push_str(&format!("<p>Paragraph {i} with enough text to matter.</p>"));
        }
        s.push_str("</body></html>");
        let cuts = plan(&s, 200);
        assert!(cuts.len() >= 3);
        let combined: String = cuts.windows(2).map(|w| to_html(&to_node(&s[w[0]..w[1]], None))).collect();
        assert!(combined.contains("Paragraph 0"));
        assert!(combined.contains("Paragraph 29"));
    }
}

//! In-house HTML parser producing the unified `doc_ir` for the file viewer and Rana import.

use std::path::Path;

use crate::doc_ir::{self, DocBlock, DocInline, DocListItem};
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
    let blocks = nodes_to_blocks(body_nodes);
    doc_ir::to_node(&blocks, base)
}

pub fn to_rana(src: &str, base: Option<&Path>) -> HtmlImport {
    let parsed = parse_html(src);
    let body_nodes = find_body_or_all(&parsed.nodes);
    let blocks = nodes_to_blocks(body_nodes);
    HtmlImport {
        title: parsed.title,
        content: doc_ir::to_rana(&blocks, base),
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
            if src[i..].starts_with("<!--") {
                if let Some(end) = src[i + 4..].find("-->") {
                    i = i + 4 + end + 3;
                    continue;
                }
                break;
            }
            if src[i..].starts_with("<!") || src[i..].starts_with("<?") {
                if let Some(gt) = src[i..].find('>') {
                    i = i + gt + 1;
                    continue;
                }
                break;
            }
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

fn nodes_to_blocks(nodes: &[HtmlNode]) -> Vec<DocBlock> {
    let mut out = Vec::new();
    let mut inline_buf = Vec::new();

    let flush_inline = |buf: &mut Vec<DocInline>, out: &mut Vec<DocBlock>| {
        if !buf.is_empty() {
            let only_ws = buf.iter().all(|i| matches!(i, DocInline::Text(t) if t.trim().is_empty()));
            if !only_ws {
                out.push(DocBlock::Paragraph(std::mem::take(buf)));
            } else {
                buf.clear();
            }
        }
    };

    for n in nodes {
        match n {
            HtmlNode::Text(t) => {
                let collapsed = collapse_ws(t);
                if !collapsed.is_empty() {
                    inline_buf.push(DocInline::Text(collapsed));
                }
            }
            HtmlNode::El { tag, .. } if BLOCK_TAGS.contains(&tag.as_str()) => {
                flush_inline(&mut inline_buf, &mut out);
                node_to_blocks(n, &mut out);
            }
            _ => {
                inline_buf.extend(html_to_inlines(n));
            }
        }
    }
    flush_inline(&mut inline_buf, &mut out);
    out
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_ws = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

fn is_pagebreak(attrs: &[(String, String)]) -> bool {
    attr_of(attrs, "epub:type")
        .is_some_and(|v| v.split_whitespace().any(|t| t.eq_ignore_ascii_case("pagebreak")))
        || attr_of(attrs, "role")
            .is_some_and(|v| v.split_whitespace().any(|t| t.eq_ignore_ascii_case("doc-pagebreak")))
        || attr_of(attrs, "class").is_some_and(|v| {
            v.split_whitespace()
                .any(|c| c.eq_ignore_ascii_case("pagebreak") || c.eq_ignore_ascii_case("page-break"))
        })
}

fn node_to_blocks(node: &HtmlNode, out: &mut Vec<DocBlock>) {
    let HtmlNode::El { tag, attrs, children } = node else { return };
    if is_pagebreak(attrs) {
        return;
    }
    match tag.as_str() {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let level = tag[1..].parse::<usize>().unwrap_or(1);
            out.push(DocBlock::Heading {
                level,
                inlines: children_to_inlines(children),
            });
        }
        "p" => {
            let inlines = children_to_inlines(children);
            if !inlines.is_empty() {
                out.push(DocBlock::Paragraph(inlines));
            }
        }
        "hr" => out.push(DocBlock::Hr),
        "pre" => {
            let mut body = String::new();
            collect_text(children, &mut body);
            out.push(DocBlock::Code {
                lang: None,
                body: body.trim_matches('\n').to_string(),
            });
        }
        "blockquote" => out.push(DocBlock::Quote(nodes_to_blocks(children))),
        "ul" | "ol" => {
            let mut items = Vec::new();
            collect_list_items(node, 0, &mut items);
            if !items.is_empty() {
                out.push(DocBlock::List(items));
            }
        }
        "table" => {
            if let Some(tbl) = collect_table(node) {
                out.push(tbl);
            }
        }
        _ => out.extend(nodes_to_blocks(children)),
    }
}

fn collect_list_items(node: &HtmlNode, depth: usize, out: &mut Vec<DocListItem>) {
    let HtmlNode::El { tag, attrs, children } = node else { return };
    let ordered = tag == "ol";
    let ol_start = if ordered {
        attr_of(attrs, "start").and_then(|s| s.trim().parse::<i64>().ok())
    } else {
        None
    };
    let mut first = true;
    for child in children {
        if let HtmlNode::El { tag: li_tag, attrs: li_attrs, children: li_kids } = child {
            if li_tag == "li" {
                let mut inlines = Vec::new();
                let mut nested = Vec::new();
                for k in li_kids {
                    match k {
                        HtmlNode::El { tag: t, .. } if t == "ul" || t == "ol" => nested.push(k),
                        _ => inlines.extend(html_to_inlines(k)),
                    }
                }
                if !inlines.is_empty() {
                    let li_value = if ordered {
                        attr_of(li_attrs, "value").and_then(|s| s.trim().parse::<i64>().ok())
                    } else {
                        None
                    };
                    let value = li_value.or_else(|| if first { ol_start } else { None });
                    first = false;
                    out.push(DocListItem {
                        ordered,
                        depth,
                        checked: None,
                        value,
                        inlines,
                    });
                }
                for sub in nested {
                    collect_list_items(sub, depth + 1, out);
                }
            }
        }
    }
}

fn collect_table(node: &HtmlNode) -> Option<DocBlock> {
    let mut head_rows: Vec<Vec<Vec<DocInline>>> = Vec::new();
    let mut body_rows: Vec<Vec<Vec<DocInline>>> = Vec::new();

    fn walk(
        n: &HtmlNode,
        in_thead: bool,
        head_rows: &mut Vec<Vec<Vec<DocInline>>>,
        body_rows: &mut Vec<Vec<Vec<DocInline>>>,
    ) {
        let HtmlNode::El { tag, children, .. } = n else { return };
        match tag.as_str() {
            "thead" => children.iter().for_each(|c| walk(c, true, head_rows, body_rows)),
            "tbody" | "table" => children.iter().for_each(|c| walk(c, in_thead, head_rows, body_rows)),
            "tr" => {
                let mut cells = Vec::new();
                let mut all_th = !children.is_empty();
                for c in children {
                    if let HtmlNode::El { tag: ct, children: ck, .. } = c {
                        if ct == "th" || ct == "td" {
                            if ct != "th" {
                                all_th = false;
                            }
                            cells.push(children_to_inlines(ck));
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

    walk(node, false, &mut head_rows, &mut body_rows);
    if head_rows.is_empty() && body_rows.is_empty() {
        return None;
    }
    Some(DocBlock::Table {
        head: head_rows.into_iter().next(),
        rows: body_rows,
    })
}

fn children_to_inlines(children: &[HtmlNode]) -> Vec<DocInline> {
    let mut out = Vec::new();
    for c in children {
        out.extend(html_to_inlines(c));
    }
    out
}

fn html_to_inlines(node: &HtmlNode) -> Vec<DocInline> {
    match node {
        HtmlNode::Text(t) => {
            let s = collapse_ws(t);
            if s.is_empty() { Vec::new() } else { vec![DocInline::Text(s)] }
        }
        HtmlNode::El { tag, attrs, children } => {
            if is_pagebreak(attrs) {
                return Vec::new();
            }
            match tag.as_str() {
            "b" | "strong" => vec![DocInline::Bold(children_to_inlines(children))],
            "i" | "em" => vec![DocInline::Italic(children_to_inlines(children))],
            "u" => vec![DocInline::Underline(children_to_inlines(children))],
            "s" | "strike" | "del" => vec![DocInline::Strike(children_to_inlines(children))],
            "sub" => vec![DocInline::Sub(children_to_inlines(children))],
            "sup" => vec![DocInline::Sup(children_to_inlines(children))],
            "code" => {
                let mut t = String::new();
                collect_text(children, &mut t);
                vec![DocInline::Code(t)]
            }
            "br" => vec![DocInline::Break],
            "img" => {
                let Some(src) = attr_of(attrs, "src") else { return Vec::new() };
                let alt = attr_of(attrs, "alt").unwrap_or("");
                vec![DocInline::Image {
                    src: src.to_string(),
                    alt: alt.to_string(),
                }]
            }
            "a" => {
                let label = children_to_inlines(children);
                if let Some(href) = attr_of(attrs, "href") {
                    vec![DocInline::Link {
                        dest: href.to_string(),
                        label: if label.is_empty() { None } else { Some(label) },
                    }]
                } else {
                    label
                }
            }
            _ => children_to_inlines(children),
            }
        }
    }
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

    #[test]
    fn skips_epub_pagebreaks_and_preserves_ol_start() {
        let html_src = "<p>2017). <span epub:type=\"pagebreak\" id=\"p76\">76</span>There is much work where <span role=\"doc-pagebreak\">77</span>the expectation.</p><ol start=\"6\"><li>New Zealand</li><li value=\"9\">France</li></ol>";
        let rendered = to_html(&to_node(html_src, None));
        assert!(!rendered.contains("76There"), "{rendered}");
        assert!(!rendered.contains("77the"), "{rendered}");
        assert!(rendered.contains("2017). There is much work where the expectation."), "{rendered}");
        assert!(rendered.contains("<ol start=\"6\"><li>New Zealand</li><li value=\"9\">France</li></ol>"), "{rendered}");
    }
}

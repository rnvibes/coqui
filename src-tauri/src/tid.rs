//! TiddlyWiki5 `.tid` parser and renderer for the file viewer and for importing `.tid` files.

use std::path::Path;

use crate::content_type::{MARKDOWN, NOTE, PLAIN};
use crate::markdown::{image_node, resolve_disk_image, scheme_ok};
use crate::node::Node;

pub fn is_tid(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("tid"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TidBodyKind {
    WikiText,
    Markdown,
    Plain,
}

pub struct TidImport {
    pub title: Option<String>,
    pub tags: Vec<String>,
    pub fields: Vec<(String, String)>,
    pub content_type: String,
    pub content: String,
}

pub struct TidMeta {
    pub title: Option<String>,
    pub tags: Vec<String>,
    pub fields: Vec<(String, String)>,
    pub kind: TidBodyKind,
}

/// Split a `.tid` file into its header metadata and body slice.
pub fn parse_tid(src: &str) -> (TidMeta, &str) {
    let mut title = None;
    let mut tags = Vec::new();
    let mut fields = Vec::new();
    let mut kind = TidBodyKind::WikiText;

    let mut pos = 0usize;
    let mut body_start = src.len();
    let mut saw_header = false;

    for raw in src.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            body_start = pos + raw.len();
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            if !key.is_empty() && !key.contains(char::is_whitespace) {
                saw_header = true;
                match key {
                    "title" => {
                        if !val.is_empty() {
                            title = Some(val.to_string());
                        }
                    }
                    "tags" => tags = parse_tw_tags(val),
                    "type" => {
                        kind = match val.to_ascii_lowercase().as_str() {
                            "text/markdown" | "text/x-markdown" => TidBodyKind::Markdown,
                            "text/plain" => TidBodyKind::Plain,
                            _ => TidBodyKind::WikiText,
                        };
                    }
                    "created" | "modified" => {}
                    _ => {
                        if !val.is_empty() {
                            fields.push((key.to_string(), val.to_string()));
                        }
                    }
                }
                pos += raw.len();
                continue;
            }
        }
        // Not a valid header line: treat entire text as body if no header was seen yet.
        if !saw_header {
            body_start = 0;
        } else {
            body_start = pos;
        }
        break;
    }

    let body = if body_start <= src.len() { &src[body_start..] } else { "" };
    (TidMeta { title, tags, fields, kind }, body)
}

/// Parse TiddlyWiki5's space-separated tag list, supporting `[[multi word tag]]`.
pub fn parse_tw_tags(s: &str) -> Vec<String> {
    let mut tags = Vec::new();
    let mut i = 0usize;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if s[i..].starts_with("[[") {
            if let Some(end) = s[i + 2..].find("]]") {
                let tag = s[i + 2..i + 2 + end].trim();
                if !tag.is_empty() && !tags.iter().any(|t| t == tag) {
                    tags.push(tag.to_string());
                }
                i = i + 2 + end + 2;
                continue;
            }
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let tag = &s[start..i];
        if !tag.is_empty() && !tags.iter().any(|t| t == tag) {
            tags.push(tag.to_string());
        }
    }
    tags
}

pub fn body_start_offset(src: &str) -> usize {
    let (_, body) = parse_tid(src);
    src.len() - body.len()
}

pub fn plan_body(body: &str, base_offset: usize, piece: usize) -> Vec<usize> {
    let mut cuts = vec![0usize];
    let mut pos = 0usize;
    let mut in_fence = false;

    for raw in body.split_inclusive('\n') {
        let trimmed = raw.trim();
        if trimmed.starts_with("```") {
            if !in_fence && pos > 0 && pos - cuts[cuts.len() - 1] >= piece {
                cuts.push(pos);
            }
            in_fence = !in_fence;
            pos += raw.len();
            continue;
        }
        if !in_fence {
            let is_boundary = trimmed.is_empty() || trimmed.starts_with('!') || trimmed.starts_with('#');
            if is_boundary && pos > 0 && pos - cuts[cuts.len() - 1] >= piece {
                let cut_at = if trimmed.is_empty() { pos + raw.len() } else { pos };
                if cut_at < body.len() && cut_at > *cuts.last().unwrap() {
                    cuts.push(cut_at);
                }
            }
        }
        pos += raw.len();
    }

    if *cuts.last().unwrap() < body.len() {
        cuts.push(body.len());
    }
    cuts.into_iter().map(|c| base_offset + c).collect()
}

pub fn to_node(src: &str, base: Option<&Path>) -> Node {
    let (meta, body) = parse_tid(src);
    let mut kids = Vec::new();
    if let Some(title) = meta.title {
        kids.push(Node::el("h1", vec![Node::text(title)]));
    }
    kids.push(body_to_node(body, meta.kind, base));
    Node::Fragment(kids)
}

pub fn body_to_node(body: &str, kind: TidBodyKind, base: Option<&Path>) -> Node {
    match kind {
        TidBodyKind::Markdown => crate::markdown::to_node_with(body, base, None),
        TidBodyKind::Plain => Node::el("pre", vec![Node::text(body)]),
        TidBodyKind::WikiText => {
            let blocks = parse_wikitext(body);
            Node::Fragment(blocks.iter().map(|b| block_to_node(b, base)).collect())
        }
    }
}

pub fn to_import(src: &str, base: Option<&Path>) -> TidImport {
    let (meta, body) = parse_tid(src);
    let (content_type, content) = match meta.kind {
        TidBodyKind::Markdown => (MARKDOWN.to_string(), body.to_string()),
        TidBodyKind::Plain => (PLAIN.to_string(), body.to_string()),
        TidBodyKind::WikiText => {
            let blocks = parse_wikitext(body);
            let parts: Vec<String> = blocks
                .iter()
                .map(|b| block_to_rana(b, base))
                .filter(|s| !s.is_empty())
                .collect();
            (NOTE.to_string(), parts.join("\n\n"))
        }
    };
    TidImport {
        title: meta.title,
        tags: meta.tags,
        fields: meta.fields,
        content_type,
        content,
    }
}

#[derive(Debug, Clone)]
enum Block {
    Heading { level: usize, text: String },
    Paragraph(String),
    List(Vec<ListItem>),
    Quote(Vec<Block>),
    Code { lang: Option<String>, body: String },
    Table { head: Option<Vec<String>>, rows: Vec<Vec<String>> },
    Hr,
}

#[derive(Debug, Clone)]
struct ListItem {
    ordered: bool,
    depth: usize,
    text: String,
}

fn parse_tw_heading(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_start();
    let bangs = trimmed.bytes().take_while(|&b| b == b'!').count();
    if bangs == 0 || bangs > 6 {
        return None;
    }
    Some((bangs, trimmed[bangs..].trim()))
}

fn parse_tw_list(line: &str) -> Option<(bool, usize, &str)> {
    let trimmed = line.trim_start();
    let marks = trimmed.bytes().take_while(|&b| b == b'*' || b == b'#').count();
    if marks == 0 {
        return None;
    }
    let after = &trimmed[marks..];
    if !after.is_empty() && !after.starts_with(' ') && !after.starts_with('\t') {
        return None;
    }
    let ordered = trimmed.as_bytes()[marks - 1] == b'#';
    Some((ordered, marks - 1, after.trim_start()))
}

fn is_tw_hr(trimmed: &str) -> bool {
    trimmed.len() >= 3 && trimmed.bytes().all(|b| b == b'-')
}

fn parse_wikitext(src: &str) -> Vec<Block> {
    let lines: Vec<&str> = src.lines().collect();
    let mut i = 0usize;
    let mut blocks = Vec::new();

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Fenced code block
        if let Some(rest) = trimmed.strip_prefix("```") {
            let lang = rest.trim();
            let lang = if lang.is_empty() { None } else { Some(lang.to_string()) };
            i += 1;
            let mut body = Vec::new();
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                body.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            blocks.push(Block::Code { lang, body: body.join("\n") });
            continue;
        }

        // Heading
        if let Some((level, text)) = parse_tw_heading(line) {
            blocks.push(Block::Heading { level, text: text.to_string() });
            i += 1;
            continue;
        }

        // Horizontal rule
        if is_tw_hr(trimmed) {
            blocks.push(Block::Hr);
            i += 1;
            continue;
        }

        // Blockquote
        if trimmed.starts_with('>') {
            let mut inner = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim_start();
                if let Some(rest) = t.strip_prefix('>') {
                    inner.push(rest.strip_prefix(' ').unwrap_or(rest));
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(Block::Quote(parse_wikitext(&inner.join("\n"))));
            continue;
        }

        // Table
        if trimmed.starts_with('|') {
            let mut head = None;
            let mut rows = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim();
                if !t.starts_with('|') {
                    break;
                }
                if t.ends_with("|h") || t.ends_with("|H") {
                    let inner = &t[1..t.len() - 2];
                    let cells: Vec<String> = inner.split('|').map(|c| c.trim().to_string()).collect();
                    if head.is_none() {
                        head = Some(cells);
                    } else {
                        rows.push(cells);
                    }
                } else {
                    let inner = t.strip_prefix('|').unwrap_or(t);
                    let inner = inner.strip_suffix('|').unwrap_or(inner);
                    let cells: Vec<String> = inner.split('|').map(|c| c.trim().to_string()).collect();
                    rows.push(cells);
                }
                i += 1;
            }
            blocks.push(Block::Table { head, rows });
            continue;
        }

        // List
        if parse_tw_list(line).is_some() {
            let mut items = Vec::new();
            while i < lines.len() {
                if let Some((ordered, depth, text)) = parse_tw_list(lines[i]) {
                    items.push(ListItem { ordered, depth, text: text.to_string() });
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(Block::List(items));
            continue;
        }

        // Paragraph
        let mut para = Vec::new();
        while i < lines.len() {
            let l = lines[i];
            let t = l.trim();
            if t.is_empty()
                || t.starts_with("```")
                || parse_tw_heading(l).is_some()
                || is_tw_hr(t)
                || t.starts_with('>')
                || t.starts_with('|')
                || parse_tw_list(l).is_some()
            {
                break;
            }
            para.push(t);
            i += 1;
        }
        if !para.is_empty() {
            blocks.push(Block::Paragraph(para.join(" ")));
        }
    }

    blocks
}

fn block_to_node(block: &Block, base: Option<&Path>) -> Node {
    match block {
        Block::Heading { level, text } => {
            let tag = match level {
                1 => "h1",
                2 => "h2",
                3 => "h3",
                4 => "h4",
                5 => "h5",
                _ => "h6",
            };
            Node::el(tag, parse_inline_nodes(text, base))
        }
        Block::Paragraph(text) => Node::el("p", parse_inline_nodes(text, base)),
        Block::Hr => Node::el("hr", Vec::new()),
        Block::Code { lang, body } => {
            let attrs = lang.as_ref().map(|l| vec![("class", format!("language-{l}"))]).unwrap_or_default();
            Node::el("pre", vec![Node::el_attrs("code", attrs, vec![Node::text(body)])])
        }
        Block::Quote(inner) => Node::el("blockquote", inner.iter().map(|b| block_to_node(b, base)).collect()),
        Block::Table { head, rows } => {
            let mut parts = Vec::new();
            if let Some(h) = head {
                let cells = h.iter().map(|c| Node::el("th", parse_inline_nodes(c, base))).collect();
                parts.push(Node::el("thead", vec![Node::el("tr", cells)]));
            }
            if !rows.is_empty() {
                let trs = rows
                    .iter()
                    .map(|r| Node::el("tr", r.iter().map(|c| Node::el("td", parse_inline_nodes(c, base))).collect()))
                    .collect();
                parts.push(Node::el("tbody", trs));
            }
            Node::el("table", parts)
        }
        Block::List(items) => {
            fn render_slice(items: &[ListItem], start: &mut usize, target_depth: usize, base: Option<&Path>) -> Node {
                let ordered = items[*start].ordered;
                let tag = if ordered { "ol" } else { "ul" };
                let mut lis = Vec::new();
                while *start < items.len() {
                    let d = items[*start].depth;
                    if d < target_depth || (d == target_depth && items[*start].ordered != ordered) {
                        break;
                    }
                    let mut kids = parse_inline_nodes(&items[*start].text, base);
                    *start += 1;
                    while *start < items.len() && items[*start].depth > target_depth {
                        let next_d = items[*start].depth;
                        kids.push(render_slice(items, start, next_d, base));
                    }
                    lis.push(Node::el("li", kids));
                }
                Node::el(tag, lis)
            }
            let mut idx = 0;
            let mut out = Vec::new();
            while idx < items.len() {
                let d = items[idx].depth;
                out.push(render_slice(items, &mut idx, d, base));
            }
            if out.len() == 1 { out.pop().unwrap() } else { Node::Fragment(out) }
        }
    }
}

fn parse_inline_nodes(s: &str, base: Option<&Path>) -> Vec<Node> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut text_start = 0usize;

    let flush = |start: usize, end: usize, out: &mut Vec<Node>| {
        if end > start {
            out.push(Node::text(&s[start..end]));
        }
    };

    while i < bytes.len() {
        // [img[src]] or [img[alt|src]]
        if s[i..].starts_with("[img[") {
            if let Some(end_rel) = s[i + 5..].find("]]") {
                let inner = &s[i + 5..i + 5 + end_rel];
                if !inner.contains('\n') {
                    flush(text_start, i, &mut out);
                    let (alt, src) = inner.split_once('|').map(|(a, u)| (a.trim(), u.trim())).unwrap_or(("", inner.trim()));
                    if let Some(n) = image_node(src, alt, base) {
                        out.push(n);
                    } else {
                        out.push(Node::text(if alt.is_empty() { src } else { alt }));
                    }
                    i = i + 5 + end_rel + 2;
                    text_start = i;
                    continue;
                }
            }
        }

        // [[target]] or [[label|target]]
        if s[i..].starts_with("[[") {
            if let Some(end_rel) = s[i + 2..].find("]]") {
                let inner = &s[i + 2..i + 2 + end_rel];
                if !inner.contains('\n') {
                    flush(text_start, i, &mut out);
                    let (label, target) = inner.split_once('|').map(|(l, t)| (l.trim(), t.trim())).unwrap_or((inner.trim(), inner.trim()));
                    if scheme_ok(target, &["http://", "https://", "mailto:"]) {
                        out.push(Node::el_attrs("a", vec![("href", target.to_string())], parse_inline_nodes(label, base)));
                    } else {
                        out.push(Node::text(label));
                    }
                    i = i + 2 + end_rel + 2;
                    text_start = i;
                    continue;
                }
            }
        }

        // Inline code: `code`
        if bytes[i] == b'`' {
            if let Some(end_rel) = s[i + 1..].find('`') {
                flush(text_start, i, &mut out);
                out.push(Node::el("code", vec![Node::text(&s[i + 1..i + 1 + end_rel])]));
                i = i + 1 + end_rel + 1;
                text_start = i;
                continue;
            }
        }

        // Double-character formatting: ''bold'', //italic//, __underline__, ~~strike~~, ^^sup^^, ,,sub,,
        let rest = &s[i..];
        let matched = [
            ("''", "strong"),
            ("//", "em"),
            ("~~", "del"),
            ("^^", "sup"),
            (",,", "sub"),
        ]
        .into_iter()
        .find(|(delim, _)| rest.starts_with(delim));

        if let Some((delim, tag)) = matched {
            if let Some(end_rel) = s[i + 2..].find(delim) {
                if end_rel > 0 {
                    flush(text_start, i, &mut out);
                    out.push(Node::el(tag, parse_inline_nodes(&s[i + 2..i + 2 + end_rel], base)));
                    i = i + 2 + end_rel + 2;
                    text_start = i;
                    continue;
                }
            }
        }
        if rest.starts_with("__") {
            if let Some(end_rel) = s[i + 2..].find("__") {
                if end_rel > 0 {
                    flush(text_start, i, &mut out);
                    out.push(Node::el_attrs(
                        "span",
                        vec![("style", "text-decoration: underline".into())],
                        parse_inline_nodes(&s[i + 2..i + 2 + end_rel], base),
                    ));
                    i = i + 2 + end_rel + 2;
                    text_start = i;
                    continue;
                }
            }
        }

        let ch_len = s[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }

    flush(text_start, bytes.len(), &mut out);
    out
}

fn block_to_rana(block: &Block, base: Option<&Path>) -> String {
    match block {
        Block::Heading { level, text } => format!("{} {}", "#".repeat((*level).clamp(1, 6)), inline_to_rana(text, base)),
        Block::Paragraph(text) => inline_to_rana(text, base),
        Block::Hr => "<hr/>".to_string(),
        Block::Code { lang, body } => match lang {
            Some(l) if !l.is_empty() => format!("<code lang=\"{l}\">\n{body}\n</code>"),
            _ => format!("<code>\n{body}\n</code>"),
        },
        Block::Quote(inner) => {
            let joined = inner.iter().map(|b| block_to_rana(b, base)).collect::<Vec<_>>().join("\n\n");
            joined.lines().map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n")
        }
        Block::Table { head, rows } => {
            let mut out = Vec::new();
            let cols = head.as_ref().map(|h| h.len()).or_else(|| rows.first().map(|r| r.len())).unwrap_or(0);
            if let Some(h) = head {
                let cells: Vec<String> = h.iter().map(|c| inline_to_rana(c, base).replace('|', "\\|")).collect();
                out.push(format!("| {} |", cells.join(" | ")));
                out.push(format!("|{}|", vec![" --- "; cols].join("|")));
            }
            for r in rows {
                let cells: Vec<String> = r.iter().map(|c| inline_to_rana(c, base).replace('|', "\\|")).collect();
                out.push(format!("| {} |", cells.join(" | ")));
            }
            out.join("\n")
        }
        Block::List(items) => {
            let mut stack: Vec<char> = Vec::new();
            let mut out = Vec::new();
            for item in items {
                let mark = if item.ordered { '+' } else { '*' };
                stack.truncate(item.depth);
                while stack.len() <= item.depth {
                    stack.push(mark);
                }
                stack[item.depth] = mark;
                let prefix: String = stack.iter().collect();
                out.push(format!("{prefix} {}", inline_to_rana(&item.text, base)));
            }
            out.join("\n")
        }
    }
}

fn inline_to_rana(s: &str, base: Option<&Path>) -> String {
    let mut out = String::new();
    let bytes = s.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if s[i..].starts_with("[img[") {
            if let Some(end_rel) = s[i + 5..].find("]]") {
                let inner = &s[i + 5..i + 5 + end_rel];
                if !inner.contains('\n') {
                    let (alt, src) = inner.split_once('|').map(|(a, u)| (a.trim(), u.trim())).unwrap_or(("", inner.trim()));
                    if scheme_ok(src, &["http://", "https://"]) {
                        out.push_str(&format!("<image src=\"{}\"/>", src.replace('"', "&quot;")));
                    } else if let Some(full) = resolve_disk_image(src, base) {
                        out.push_str(&format!("<image path=\"{}\"/>", full.replace('"', "&quot;")));
                    } else {
                        out.push_str(if alt.is_empty() { src } else { alt });
                    }
                    i = i + 5 + end_rel + 2;
                    continue;
                }
            }
        }

        if s[i..].starts_with("[[") {
            if let Some(end_rel) = s[i + 2..].find("]]") {
                let inner = &s[i + 2..i + 2 + end_rel];
                if !inner.contains('\n') {
                    let (label, target) = inner.split_once('|').map(|(l, t)| (l.trim(), t.trim())).unwrap_or((inner.trim(), inner.trim()));
                    if scheme_ok(target, &["http://", "https://", "mailto:"]) {
                        let t = target.replace('"', "&quot;");
                        out.push_str(&format!("<link to=\"{t}\">{}</link>", inline_to_rana(label, base)));
                    } else if label == target {
                        out.push_str(&format!("[[{target}]]"));
                    } else {
                        out.push_str(&format!("[[{}|{target}]]", inline_to_rana(label, base)));
                    }
                    i = i + 2 + end_rel + 2;
                    continue;
                }
            }
        }

        if bytes[i] == b'`' {
            if let Some(end_rel) = s[i + 1..].find('`') {
                out.push_str(&s[i..=i + 1 + end_rel]);
                i = i + 1 + end_rel + 1;
                continue;
            }
        }

        let rest = &s[i..];
        let matched = [
            ("''", "**", "**"),
            ("//", "_", "_"),
            ("__", "__", "__"),
            ("~~", "~", "~"),
            ("^^", "<sup>", "</sup>"),
            (",,", "<sub>", "</sub>"),
        ]
        .into_iter()
        .find(|(d, _, _)| rest.starts_with(d));

        if let Some((delim, open, close)) = matched {
            if let Some(end_rel) = s[i + 2..].find(delim) {
                if end_rel > 0 {
                    out.push_str(open);
                    out.push_str(&inline_to_rana(&s[i + 2..i + 2 + end_rel], base));
                    out.push_str(close);
                    i = i + 2 + end_rel + 2;
                    continue;
                }
            }
        }

        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::to_html;

    #[test]
    fn parses_tid_headers_tags_fields_and_wikitext() {
        let tid = "created: 20260101000000000\ntitle: My Tiddler\ntags: alpha [[two words]] beta\ncaption: Short cap\ntype: text/vnd.tiddlywiki\n\n! Heading\nHello ''bold'' //italic// __under__ ~~strike~~ `code`.\n\n* one\n*# sub\n";
        let html = to_html(&to_node(tid, None));
        assert!(html.contains("<h1>My Tiddler</h1>"), "{html}");
        assert!(html.contains("<h1>Heading</h1>"), "{html}");
        assert!(html.contains("<strong>bold</strong>"), "{html}");
        assert!(html.contains("<em>italic</em>"), "{html}");
        assert!(html.contains("text-decoration: underline"), "{html}");
        assert!(html.contains("<del>strike</del>"), "{html}");
        assert!(html.contains("<code>code</code>"), "{html}");
        assert!(html.contains("<ul><li>one<ol><li>sub</li></ol></li></ul>"), "{html}");

        let imp = to_import(tid, None);
        assert_eq!(imp.title.as_deref(), Some("My Tiddler"));
        assert_eq!(imp.tags, vec!["alpha", "two words", "beta"]);
        assert_eq!(imp.fields, vec![("caption".into(), "Short cap".into())]);
        assert_eq!(imp.content_type, NOTE);
        assert!(imp.content.contains("# Heading"), "{}", imp.content);
        assert!(imp.content.contains("**bold** _italic_ __under__ ~strike~ `code`"), "{}", imp.content);
        assert!(imp.content.contains("* one\n*+ sub"), "{}", imp.content);
    }

    #[test]
    fn preserves_markdown_and_plain_tid_types() {
        let md_tid = "title: MD Note\ntype: text/markdown\n\n# Hi\n**there**\n";
        let imp = to_import(md_tid, None);
        assert_eq!(imp.content_type, MARKDOWN);
        assert_eq!(imp.content, "# Hi\n**there**\n");

        let plain_tid = "title: Plain Note\ntype: text/plain\n\nhello\n";
        let html = to_html(&to_node(plain_tid, None));
        assert!(html.contains("<pre>hello\n</pre>"), "{html}");
    }
}

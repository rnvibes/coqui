//! TiddlyWiki5 `.tid` parser producing the unified `doc_ir` for the file viewer and Rana import.

use std::path::Path;

use crate::content_type::{MARKDOWN, NOTE, PLAIN};
use crate::doc_ir::{self, DocBlock, DocInline, DocListItem};
use crate::markdown::scheme_ok;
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
        body_start = if !saw_header { 0 } else { pos };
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

#[cfg(test)]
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
        TidBodyKind::WikiText => doc_ir::to_node(&parse_wikitext(body), base),
    }
}

pub fn to_import(src: &str, base: Option<&Path>) -> TidImport {
    let (meta, body) = parse_tid(src);
    let (content_type, content) = match meta.kind {
        TidBodyKind::Markdown => (MARKDOWN.to_string(), body.to_string()),
        TidBodyKind::Plain => (PLAIN.to_string(), body.to_string()),
        TidBodyKind::WikiText => (NOTE.to_string(), doc_ir::to_rana(&parse_wikitext(body), base)),
    };
    TidImport {
        title: meta.title,
        tags: meta.tags,
        fields: meta.fields,
        content_type,
        content,
    }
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

fn parse_wikitext(src: &str) -> Vec<DocBlock> {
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
            blocks.push(DocBlock::Code { lang, body: body.join("\n") });
            continue;
        }

        if let Some((level, text)) = parse_tw_heading(line) {
            blocks.push(DocBlock::Heading {
                level,
                inlines: parse_inline(text),
            });
            i += 1;
            continue;
        }

        if is_tw_hr(trimmed) {
            blocks.push(DocBlock::Hr);
            i += 1;
            continue;
        }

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
            blocks.push(DocBlock::Quote(parse_wikitext(&inner.join("\n"))));
            continue;
        }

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
                    let cells: Vec<Vec<DocInline>> = inner.split('|').map(|c| parse_inline(c.trim())).collect();
                    if head.is_none() {
                        head = Some(cells);
                    } else {
                        rows.push(cells);
                    }
                } else {
                    let inner = t.strip_prefix('|').unwrap_or(t);
                    let inner = inner.strip_suffix('|').unwrap_or(inner);
                    let cells: Vec<Vec<DocInline>> = inner.split('|').map(|c| parse_inline(c.trim())).collect();
                    rows.push(cells);
                }
                i += 1;
            }
            blocks.push(DocBlock::Table { head, rows });
            continue;
        }

        if parse_tw_list(line).is_some() {
            let mut items = Vec::new();
            while i < lines.len() {
                if let Some((ordered, depth, text)) = parse_tw_list(lines[i]) {
                    items.push(DocListItem {
                        ordered,
                        depth,
                        checked: None,
                        value: None,
                        inlines: parse_inline(text),
                    });
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(DocBlock::List(items));
            continue;
        }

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
            blocks.push(DocBlock::Paragraph(parse_inline(&para.join(" "))));
        }
    }

    blocks
}

fn parse_inline(s: &str) -> Vec<DocInline> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut text_start = 0usize;

    let flush = |start: usize, end: usize, out: &mut Vec<DocInline>| {
        if end > start {
            out.push(DocInline::Text(s[start..end].to_string()));
        }
    };

    while i < bytes.len() {
        if s[i..].starts_with("[img[") {
            if let Some(end_rel) = s[i + 5..].find("]]") {
                let inner = &s[i + 5..i + 5 + end_rel];
                if !inner.contains('\n') {
                    flush(text_start, i, &mut out);
                    let (alt, src) = inner
                        .split_once('|')
                        .map(|(a, u)| (a.trim(), u.trim()))
                        .unwrap_or(("", inner.trim()));
                    out.push(DocInline::Image {
                        src: src.to_string(),
                        alt: alt.to_string(),
                    });
                    i = i + 5 + end_rel + 2;
                    text_start = i;
                    continue;
                }
            }
        }

        if s[i..].starts_with("[[") {
            if let Some(end_rel) = s[i + 2..].find("]]") {
                let inner = &s[i + 2..i + 2 + end_rel];
                if !inner.contains('\n') {
                    flush(text_start, i, &mut out);
                    let (label, target) = inner
                        .split_once('|')
                        .map(|(l, t)| (Some(l.trim()), t.trim()))
                        .unwrap_or((None, inner.trim()));
                    if scheme_ok(target, &["http://", "https://", "mailto:"]) {
                        out.push(DocInline::Link {
                            dest: target.to_string(),
                            label: label.map(parse_inline),
                        });
                    } else {
                        out.push(DocInline::NoteLink {
                            target: target.to_string(),
                            label: label.map(parse_inline),
                        });
                    }
                    i = i + 2 + end_rel + 2;
                    text_start = i;
                    continue;
                }
            }
        }

        if bytes[i] == b'`' {
            if let Some(end_rel) = s[i + 1..].find('`') {
                flush(text_start, i, &mut out);
                out.push(DocInline::Code(s[i + 1..i + 1 + end_rel].to_string()));
                i = i + 1 + end_rel + 1;
                text_start = i;
                continue;
            }
        }

        let rest = &s[i..];
        let matched: Option<(&str, fn(Vec<DocInline>) -> DocInline)> = if rest.starts_with("''") {
            Some(("''", DocInline::Bold))
        } else if rest.starts_with("//") {
            Some(("//", DocInline::Italic))
        } else if rest.starts_with("__") {
            Some(("__", DocInline::Underline))
        } else if rest.starts_with("~~") {
            Some(("~~", DocInline::Strike))
        } else if rest.starts_with("^^") {
            Some(("^^", DocInline::Sup))
        } else if rest.starts_with(",,") {
            Some((",,", DocInline::Sub))
        } else {
            None
        };

        if let Some((delim, wrap)) = matched {
            if let Some(end_rel) = s[i + 2..].find(delim) {
                if end_rel > 0 {
                    flush(text_start, i, &mut out);
                    out.push(wrap(parse_inline(&s[i + 2..i + 2 + end_rel])));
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

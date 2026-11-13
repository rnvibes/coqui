//! Org-mode parser and renderer for the file viewer and for importing `.org` files into Rana.

use std::path::Path;

use crate::markdown::{image_node, resolve_disk_image, scheme_ok};
use crate::node::Node;

pub fn is_org(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("org"))
}

pub struct OrgImport {
    pub title: Option<String>,
    pub tags: Vec<String>,
    pub fields: Vec<(String, String)>,
    pub content: String,
}

#[derive(Debug, Clone)]
enum Block {
    Heading { level: usize, text: String, tags: Vec<String> },
    Paragraph(String),
    List(Vec<ListItem>),
    Quote(Vec<Block>),
    Code { lang: Option<String>, body: String },
    Example(String),
    Table { head: Option<Vec<String>>, rows: Vec<Vec<String>> },
    Hr,
}

#[derive(Debug, Clone)]
struct ListItem {
    ordered: bool,
    depth: usize,
    checked: Option<bool>,
    text: String,
}

/// Split `text` into byte-offset chunk boundaries of roughly `piece` bytes at top-level
/// block/heading boundaries, never splitting inside `#+BEGIN_...#+END_` or `:DRAWER:...:END:`.
pub fn plan(text: &str, piece: usize) -> Vec<usize> {
    let mut cuts = vec![0usize];
    let mut pos = 0usize;
    let mut in_block = false;
    let mut in_drawer = false;

    for raw in text.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\r', '\n']);
        let trimmed = line.trim();
        let upper = trimmed.to_ascii_uppercase();

        if in_block {
            if upper.starts_with("#+END_") {
                in_block = false;
            }
            pos += raw.len();
            continue;
        }
        if in_drawer {
            if upper == ":END:" {
                in_drawer = false;
            }
            pos += raw.len();
            continue;
        }

        if upper.starts_with("#+BEGIN_") {
            if pos - cuts[cuts.len() - 1] >= piece && pos > 0 {
                cuts.push(pos);
            }
            in_block = true;
            pos += raw.len();
            continue;
        }
        if is_drawer_start(trimmed) {
            in_drawer = true;
            pos += raw.len();
            continue;
        }

        let is_top_boundary = parse_heading(line).is_some() || trimmed.is_empty();
        if is_top_boundary && pos > 0 && pos - cuts[cuts.len() - 1] >= piece {
            let cut_at = if trimmed.is_empty() { pos + raw.len() } else { pos };
            if cut_at < text.len() && cut_at > *cuts.last().unwrap() {
                cuts.push(cut_at);
            }
        }
        pos += raw.len();
    }

    if *cuts.last().unwrap() < text.len() {
        cuts.push(text.len());
    }
    cuts
}

pub fn to_node(src: &str, base: Option<&Path>) -> Node {
    let parsed = parse(src);
    let mut children = Vec::new();
    if let Some(title) = parsed.title {
        children.push(Node::el("h1", parse_inline_nodes(&title, base)));
    }
    for block in &parsed.blocks {
        children.push(block_to_node(block, base));
    }
    Node::Fragment(children)
}

pub fn to_rana(src: &str, base: Option<&Path>) -> OrgImport {
    let parsed = parse(src);
    let mut tags = parsed.filetags;
    for block in &parsed.blocks {
        if let Block::Heading { tags: htags, .. } = block {
            for t in htags {
                if !tags.contains(t) {
                    tags.push(t.clone());
                }
            }
        }
    }
    let mut parts = Vec::new();
    for block in &parsed.blocks {
        let s = block_to_rana(block, base);
        if !s.is_empty() {
            parts.push(s);
        }
    }
    OrgImport {
        title: parsed.title,
        tags,
        fields: parsed.properties,
        content: parts.join("\n\n"),
    }
}

struct ParsedOrg {
    title: Option<String>,
    filetags: Vec<String>,
    properties: Vec<(String, String)>,
    blocks: Vec<Block>,
}

fn is_drawer_start(trimmed: &str) -> bool {
    trimmed.starts_with(':')
        && trimmed.ends_with(':')
        && trimmed.len() > 2
        && !trimmed[1..trimmed.len() - 1].contains([':', ' ', '\t'])
        && !trimmed.eq_ignore_ascii_case(":END:")
}

fn parse_heading(line: &str) -> Option<(usize, String, Vec<String>)> {
    let stars = line.bytes().take_while(|&b| b == b'*').count();
    if stars == 0 || stars >= line.len() || line.as_bytes()[stars] != b' ' {
        return None;
    }
    let rest = line[stars + 1..].trim();
    let (text, tags) = split_heading_tags(rest);
    Some((stars.min(6), text.to_string(), tags))
}

fn split_heading_tags(s: &str) -> (&str, Vec<String>) {
    let trimmed = s.trim_end();
    if !trimmed.ends_with(':') {
        return (trimmed, Vec::new());
    }
    let Some(space_idx) = trimmed.rfind(|c: char| c.is_whitespace()) else {
        return (trimmed, Vec::new());
    };
    let candidate = &trimmed[space_idx + 1..];
    if candidate.starts_with(':') && candidate.len() >= 3 {
        let tags: Vec<String> = candidate
            .split(':')
            .filter(|t| !t.is_empty())
            .map(|t| t.to_string())
            .collect();
        if !tags.is_empty() && tags.iter().all(|t| t.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '@')) {
            return (trimmed[..space_idx].trim_end(), tags);
        }
    }
    (trimmed, Vec::new())
}

fn parse_colon_tags(s: &str) -> Vec<String> {
    s.split([':', ' ', '\t'])
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .collect()
}

fn parse_list_line(line: &str) -> Option<(bool, usize, Option<bool>, String)> {
    let indent = line.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
    let rest = &line[indent..];
    let (ordered, after_marker) = if let Some(r) = rest.strip_prefix("- ").or_else(|| rest.strip_prefix("+ ")) {
        (false, r)
    } else {
        let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 && rest.len() > digits + 1 {
            let sep = rest.as_bytes()[digits];
            let space = rest.as_bytes()[digits + 1];
            if (sep == b'.' || sep == b')') && space == b' ' {
                (true, &rest[digits + 2..])
            } else {
                return None;
            }
        } else {
            return None;
        }
    };
    let (checked, text) = if let Some(r) = after_marker.strip_prefix("[ ] ") {
        (Some(false), r)
    } else if let Some(r) = after_marker.strip_prefix("[X] ").or_else(|| after_marker.strip_prefix("[x] ")) {
        (Some(true), r)
    } else if let Some(r) = after_marker.strip_prefix("[-] ") {
        (Some(false), r)
    } else {
        (None, after_marker)
    };
    Some((ordered, indent, checked, text.to_string()))
}

fn is_hr(trimmed: &str) -> bool {
    trimmed.len() >= 5 && trimmed.bytes().all(|b| b == b'-')
}

fn is_table_sep(trimmed: &str) -> bool {
    trimmed.starts_with('|') && trimmed.contains("---") && trimmed.bytes().all(|b| matches!(b, b'|' | b'-' | b'+' | b' ' | b'\t'))
}

fn split_table_row(trimmed: &str) -> Vec<String> {
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    inner.split('|').map(|c| c.trim().to_string()).collect()
}

fn parse(src: &str) -> ParsedOrg {
    let lines: Vec<&str> = src.lines().collect();
    let mut i = 0usize;
    let mut title = None;
    let mut filetags = Vec::new();
    let mut properties = Vec::new();
    let mut blocks = Vec::new();

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Metadata / keywords / comments
        if let Some(rest) = trimmed.strip_prefix("#+") {
            let upper = rest.to_ascii_uppercase();
            if let Some(val) = rest.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("TITLE")).map(|(_, v)| v.trim()) {
                if !val.is_empty() && title.is_none() {
                    title = Some(val.to_string());
                }
                i += 1;
                continue;
            }
            if let Some(val) = rest.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("FILETAGS")).map(|(_, v)| v.trim()) {
                for t in parse_colon_tags(val) {
                    if !filetags.contains(&t) {
                        filetags.push(t);
                    }
                }
                i += 1;
                continue;
            }
            if upper.starts_with("BEGIN_SRC") {
                let lang = rest["BEGIN_SRC".len()..].split_whitespace().next().map(|s| s.to_string());
                i += 1;
                let mut body = Vec::new();
                while i < lines.len() && !lines[i].trim().to_ascii_uppercase().starts_with("#+END_SRC") {
                    body.push(lines[i]);
                    i += 1;
                }
                if i < lines.len() {
                    i += 1;
                }
                blocks.push(Block::Code { lang, body: body.join("\n") });
                continue;
            }
            if upper.starts_with("BEGIN_EXAMPLE") {
                i += 1;
                let mut body = Vec::new();
                while i < lines.len() && !lines[i].trim().to_ascii_uppercase().starts_with("#+END_EXAMPLE") {
                    body.push(lines[i]);
                    i += 1;
                }
                if i < lines.len() {
                    i += 1;
                }
                blocks.push(Block::Example(body.join("\n")));
                continue;
            }
            if upper.starts_with("BEGIN_QUOTE") {
                i += 1;
                let mut body = Vec::new();
                while i < lines.len() && !lines[i].trim().to_ascii_uppercase().starts_with("#+END_QUOTE") {
                    body.push(lines[i]);
                    i += 1;
                }
                if i < lines.len() {
                    i += 1;
                }
                let inner = parse(&body.join("\n"));
                blocks.push(Block::Quote(inner.blocks));
                continue;
            }
            // Other #+KEYWORD lines (AUTHOR, DATE, OPTIONS, etc.)
            i += 1;
            continue;
        }

        // Comment line `# ...`
        if trimmed == "#" || trimmed.starts_with("# ") {
            i += 1;
            continue;
        }

        // Drawers (:PROPERTIES:, :LOGBOOK:, etc.)
        if is_drawer_start(trimmed) {
            let is_props = trimmed.eq_ignore_ascii_case(":PROPERTIES:");
            i += 1;
            while i < lines.len() {
                let dl = lines[i].trim();
                if dl.eq_ignore_ascii_case(":END:") {
                    i += 1;
                    break;
                }
                if is_props {
                    if let Some(after_colon) = dl.strip_prefix(':') {
                        if let Some((k, v)) = after_colon.split_once(':') {
                            let key = k.trim();
                            let val = v.trim();
                            if !key.is_empty() && !val.is_empty() {
                                properties.push((key.to_string(), val.to_string()));
                            }
                        }
                    }
                }
                i += 1;
            }
            continue;
        }

        // Heading
        if let Some((level, text, tags)) = parse_heading(line) {
            blocks.push(Block::Heading { level, text, tags });
            i += 1;
            continue;
        }

        // Horizontal rule
        if is_hr(trimmed) {
            blocks.push(Block::Hr);
            i += 1;
            continue;
        }

        // Table
        if trimmed.starts_with('|') {
            let mut raw_rows = Vec::new();
            let mut sep_idx = None;
            while i < lines.len() {
                let t = lines[i].trim();
                if !t.starts_with('|') {
                    break;
                }
                if is_table_sep(t) {
                    if sep_idx.is_none() && !raw_rows.is_empty() {
                        sep_idx = Some(raw_rows.len());
                    }
                } else {
                    raw_rows.push(split_table_row(t));
                }
                i += 1;
            }
            if !raw_rows.is_empty() {
                let (head, rows) = if sep_idx == Some(1) {
                    let mut it = raw_rows.into_iter();
                    (it.next(), it.collect())
                } else {
                    (None, raw_rows)
                };
                blocks.push(Block::Table { head, rows });
            }
            continue;
        }

        // List
        if parse_list_line(line).is_some() {
            let mut items = Vec::new();
            while i < lines.len() {
                if let Some((ordered, indent, checked, text)) = parse_list_line(lines[i]) {
                    items.push(ListItem { ordered, depth: indent, checked, text });
                    i += 1;
                } else if lines[i].trim().is_empty() {
                    break;
                } else if lines[i].starts_with(' ') || lines[i].starts_with('\t') {
                    if let Some(last) = items.last_mut() {
                        last.text.push(' ');
                        last.text.push_str(lines[i].trim());
                    }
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
                || t.starts_with("#+")
                || t == "#"
                || t.starts_with("# ")
                || is_drawer_start(t)
                || parse_heading(l).is_some()
                || is_hr(t)
                || t.starts_with('|')
                || parse_list_line(l).is_some()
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

    ParsedOrg { title, filetags, properties, blocks }
}

fn block_to_node(block: &Block, base: Option<&Path>) -> Node {
    match block {
        Block::Heading { level, text, .. } => {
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
        Block::Example(body) => Node::el("pre", vec![Node::text(body)]),
        Block::Code { lang, body } => {
            let attrs = lang
                .as_ref()
                .map(|l| vec![("class", format!("language-{l}"))])
                .unwrap_or_default();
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
                    .map(|r| {
                        let cells = r.iter().map(|c| Node::el("td", parse_inline_nodes(c, base))).collect();
                        Node::el("tr", cells)
                    })
                    .collect();
                parts.push(Node::el("tbody", trs));
            }
            Node::el("table", parts)
        }
        Block::List(items) => build_list_node(items, base),
    }
}

fn build_list_node(items: &[ListItem], base: Option<&Path>) -> Node {
    // Normalize indent depths into levels 0..N
    let mut indents: Vec<usize> = items.iter().map(|it| it.depth).collect();
    indents.sort_unstable();
    indents.dedup();
    let level_of = |d: usize| indents.iter().position(|&x| x == d).unwrap_or(0);

    fn render_slice(items: &[ListItem], start: &mut usize, target_level: usize, level_of: &dyn Fn(usize) -> usize, base: Option<&Path>) -> Node {
        let ordered = items[*start].ordered;
        let tag = if ordered { "ol" } else { "ul" };
        let mut lis = Vec::new();
        while *start < items.len() {
            let lvl = level_of(items[*start].depth);
            if lvl < target_level || (lvl == target_level && items[*start].ordered != ordered) {
                break;
            }
            let item = &items[*start];
            *start += 1;
            let mut li_kids = Vec::new();
            if let Some(checked) = item.checked {
                let mut attrs = vec![("type", "checkbox".into()), ("disabled", String::new())];
                if checked {
                    attrs.push(("checked", String::new()));
                }
                li_kids.push(Node::el_attrs("input", attrs, Vec::new()));
                li_kids.push(Node::text(" "));
            }
            li_kids.extend(parse_inline_nodes(&item.text, base));
            while *start < items.len() && level_of(items[*start].depth) > target_level {
                let next_lvl = level_of(items[*start].depth);
                li_kids.push(render_slice(items, start, next_lvl, level_of, base));
            }
            lis.push(Node::el("li", li_kids));
        }
        Node::el(tag, lis)
    }

    let mut idx = 0;
    let mut out = Vec::new();
    while idx < items.len() {
        let lvl = level_of(items[idx].depth);
        out.push(render_slice(items, &mut idx, lvl, &level_of, base));
    }
    if out.len() == 1 {
        out.pop().unwrap()
    } else {
        Node::Fragment(out)
    }
}

fn is_image_dest(dest: &str) -> bool {
    let stripped = dest.strip_prefix("file:").unwrap_or(dest);
    let no_query = stripped.split(['?', '#']).next().unwrap_or(stripped);
    crate::media::mime_of(no_query).starts_with("image/")
}

fn org_link_to_node(dest: &str, desc: Option<&str>, base: Option<&Path>) -> Node {
    let clean = dest.strip_prefix("file:").unwrap_or(dest).trim();
    if is_image_dest(clean) {
        let alt = desc.unwrap_or("");
        if let Some(n) = image_node(clean, alt, base) {
            return n;
        }
    }
    if scheme_ok(clean, &["http://", "https://", "mailto:"]) {
        let label = desc.unwrap_or(clean);
        return Node::el_attrs("a", vec![("href", clean.to_string())], parse_inline_nodes(label, base));
    }
    Node::text(desc.unwrap_or(clean))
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
        // Org link: [[dest][desc]] or [[dest]]
        if s[i..].starts_with("[[") {
            if let Some(end_rel) = s[i + 2..].find("]]") {
                let inner = &s[i + 2..i + 2 + end_rel];
                if !inner.contains('\n') {
                    flush(text_start, i, &mut out);
                    if let Some((dest, desc)) = inner.split_once("][") {
                        out.push(org_link_to_node(dest, Some(desc), base));
                    } else {
                        out.push(org_link_to_node(inner, None, base));
                    }
                    i = i + 2 + end_rel + 2;
                    text_start = i;
                    continue;
                }
            }
        }

        // Emphasis markers: *bold*, /italic/, _underline_, +strike+, ~code~, =verbatim=
        let b = bytes[i];
        if matches!(b, b'*' | b'/' | b'_' | b'+' | b'~' | b'=') {
            if let Some((inner, end_idx)) = match_org_span(s, i, b) {
                flush(text_start, i, &mut out);
                let node = match b {
                    b'*' => Node::el("strong", parse_inline_nodes(inner, base)),
                    b'/' => Node::el("em", parse_inline_nodes(inner, base)),
                    b'_' => Node::el_attrs("span", vec![("style", "text-decoration: underline".into())], parse_inline_nodes(inner, base)),
                    b'+' => Node::el("del", parse_inline_nodes(inner, base)),
                    b'~' | b'=' => Node::el("code", vec![Node::text(inner)]),
                    _ => unreachable!(),
                };
                out.push(node);
                i = end_idx;
                text_start = i;
                continue;
            }
        }

        let ch_len = s[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }

    flush(text_start, bytes.len(), &mut out);
    out
}

fn match_org_span(s: &str, start: usize, marker: u8) -> Option<(&str, usize)> {
    let prev_ok = start == 0 || s[..start].chars().next_back().is_some_and(|c| c.is_whitespace() || matches!(c, '(' | '{' | '[' | '"' | '\''));
    if !prev_ok {
        return None;
    }
    let after = &s[start + 1..];
    let first_ch = after.chars().next()?;
    if first_ch.is_whitespace() || first_ch as u32 == marker as u32 {
        return None;
    }
    let bytes = s.as_bytes();
    let mut j = start + 1;
    while j < bytes.len() {
        if bytes[j] == marker {
            let prev_inner = s[..j].chars().next_back()?;
            let next_ok = j + 1 == bytes.len()
                || s[j + 1..].chars().next().is_some_and(|c| c.is_whitespace() || matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | '}' | ']' | '"' | '\''));
            if !prev_inner.is_whitespace() && next_ok && j > start + 1 {
                return Some((&s[start + 1..j], j + 1));
            }
        }
        let ch_len = s[j..].chars().next().map_or(1, char::len_utf8);
        j += ch_len;
    }
    None
}

fn block_to_rana(block: &Block, base: Option<&Path>) -> String {
    match block {
        Block::Heading { level, text, .. } => {
            format!("{} {}", "#".repeat((*level).clamp(1, 6)), inline_to_rana(text, base))
        }
        Block::Paragraph(text) => inline_to_rana(text, base),
        Block::Hr => "<hr/>".to_string(),
        Block::Example(body) => format!("<pre>\n{body}\n</pre>"),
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
            let mut indents: Vec<usize> = items.iter().map(|it| it.depth).collect();
            indents.sort_unstable();
            indents.dedup();
            let mut stack: Vec<char> = Vec::new();
            let mut out = Vec::new();
            for item in items {
                let lvl = indents.iter().position(|&x| x == item.depth).unwrap_or(0);
                let mark = if item.ordered { '+' } else { '*' };
                stack.truncate(lvl);
                while stack.len() <= lvl {
                    stack.push(mark);
                }
                stack[lvl] = mark;
                let prefix: String = stack.iter().collect();
                let task = match item.checked {
                    Some(true) => "[x] ",
                    Some(false) => "[ ] ",
                    None => "",
                };
                out.push(format!("{prefix} {task}{}", inline_to_rana(&item.text, base)));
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
        if s[i..].starts_with("[[") {
            if let Some(end_rel) = s[i + 2..].find("]]") {
                let inner = &s[i + 2..i + 2 + end_rel];
                if !inner.contains('\n') {
                    let (dest, desc) = inner.split_once("][").map(|(d, l)| (d, Some(l))).unwrap_or((inner, None));
                    let clean = dest.strip_prefix("file:").unwrap_or(dest).trim();
                    if is_image_dest(clean) {
                        if scheme_ok(clean, &["http://", "https://"]) {
                            out.push_str(&format!("<image src=\"{}\"/>", clean.replace('"', "&quot;")));
                        } else if let Some(full) = resolve_disk_image(clean, base) {
                            out.push_str(&format!("<image path=\"{}\"/>", full.replace('"', "&quot;")));
                        } else {
                            out.push_str(desc.unwrap_or(clean));
                        }
                    } else if scheme_ok(clean, &["http://", "https://", "mailto:"]) {
                        let target = clean.replace('"', "&quot;");
                        match desc {
                            Some(l) if !l.is_empty() => out.push_str(&format!("<link to=\"{target}\">{}</link>", inline_to_rana(l, base))),
                            _ => out.push_str(&format!("<link to=\"{target}\"/>")),
                        }
                    } else {
                        out.push_str(desc.unwrap_or(clean));
                    }
                    i = i + 2 + end_rel + 2;
                    continue;
                }
            }
        }

        let b = bytes[i];
        if matches!(b, b'*' | b'/' | b'_' | b'+' | b'~' | b'=') {
            if let Some((inner, end_idx)) = match_org_span(s, i, b) {
                match b {
                    b'*' => out.push_str(&format!("**{}**", inline_to_rana(inner, base))),
                    b'/' => out.push_str(&format!("_{}_", inline_to_rana(inner, base))),
                    b'_' => out.push_str(&format!("__{}__", inline_to_rana(inner, base))),
                    b'+' => out.push_str(&format!("~{}~", inline_to_rana(inner, base))),
                    b'~' | b'=' => out.push_str(&format!("`{inner}`")),
                    _ => unreachable!(),
                }
                i = end_idx;
                continue;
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
    fn renders_headings_formatting_lists_tables_and_blocks() {
        let org = "#+TITLE: My Org\n#+FILETAGS: :work:notes:\n:PROPERTIES:\n:ID: 123\n:CATEGORY: dev\n:END:\n\n* First :urgent:\nHello *bold* /italic/ _under_ +strike+ ~code~ =verb=.\n\n- [ ] todo\n- [X] done\n  1. nested\n\n| A | B |\n|---+---|\n| 1 | 2 |\n\n#+BEGIN_SRC rust\nfn main() {}\n#+END_SRC\n";
        let html = to_html(&to_node(org, None));
        assert!(html.contains("<h1>My Org</h1>"), "{html}");
        assert!(html.contains("<h1>First</h1>"), "{html}");
        assert!(html.contains("<strong>bold</strong>"), "{html}");
        assert!(html.contains("<em>italic</em>"), "{html}");
        assert!(html.contains("text-decoration: underline"), "{html}");
        assert!(html.contains("<del>strike</del>"), "{html}");
        assert!(html.contains("<code>code</code>"), "{html}");
        assert!(html.contains("<code>verb</code>"), "{html}");
        assert!(html.contains("<input type=\"checkbox\" disabled"), "{html}");
        assert!(html.contains("<thead><tr><th>A</th><th>B</th></tr></thead>"), "{html}");
        assert!(html.contains("<pre><code class=\"language-rust\">fn main() {}</code></pre>"), "{html}");
        assert!(!html.contains("PROPERTIES"), "{html}");

        let imp = to_rana(org, None);
        assert_eq!(imp.title.as_deref(), Some("My Org"));
        assert_eq!(imp.tags, vec!["work", "notes", "urgent"]);
        assert_eq!(imp.fields, vec![("ID".into(), "123".into()), ("CATEGORY".into(), "dev".into())]);
        assert!(imp.content.contains("# First"), "{}", imp.content);
        assert!(imp.content.contains("**bold** _italic_ __under__ ~strike~ `code` `verb`"), "{}", imp.content);
        assert!(imp.content.contains("* [ ] todo\n* [x] done\n*+ nested"), "{}", imp.content);
        assert!(imp.content.contains("<code lang=\"rust\">\nfn main() {}\n</code>"), "{}", imp.content);
    }

    #[test]
    fn plan_never_splits_inside_src_block_or_drawer() {
        let mut s = String::from(":PROPERTIES:\n:A: 1\n:B: 2\n:END:\n\n#+BEGIN_SRC txt\n");
        for _ in 0..50 {
            s.push_str("line of code\n");
        }
        s.push_str("#+END_SRC\n\n* Next\nHello\n");
        let cuts = plan(&s, 40);
        assert!(cuts.len() >= 2);
        for w in cuts.windows(2) {
            let chunk = &s[w[0]..w[1]];
            if chunk.contains("#+BEGIN_SRC") {
                assert!(chunk.contains("#+END_SRC"), "split inside src block: {chunk}");
            }
        }
    }
}

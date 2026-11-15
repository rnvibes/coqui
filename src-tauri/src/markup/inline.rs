//! Prose inside a paragraph, heading, cell, list item or tag body.

use super::tag::{is_inline, open_tag, reserved, tag_extent};
use super::views::build;
use super::{is_external, Ctx, LinkRef, ESC, MAX_DEPTH};
use crate::node::Node;

// ---------------------------------------------------------------------- inline

fn note_command(rest: &str, abs: usize, ctx: &mut Ctx) -> Option<(usize, Node)> {
    let after = rest.strip_prefix("\\note{")?;
    let mut depth = 1usize;
    let mut escaped = false;
    let mut close = None;
    for (idx, ch) in after.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\n' | '\r' => return None,
            '\\' => escaped = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let spec = &after[..close];
    let (title, field) = crate::llm::parse_note_command_spec(spec);
    if title.is_empty() {
        return None;
    }
    let prefix_len = "\\note{".len();
    if let Some(rel) = spec.find(title) {
        ctx.links.push(LinkRef {
            start: abs + prefix_len + rel,
            end: abs + prefix_len + rel + title.len(),
            target: title.to_string(),
        });
    }
    let node = match field {
        Some(f) => Node::el_attrs(
            "note-view",
            vec![("note", title.to_string()), ("field", f.to_string()), ("block", String::new())],
            vec![],
        ),
        None => Node::el_attrs("transclude", vec![("note", title.to_string())], vec![]),
    };
    Some((prefix_len + close + 1, node))
}

fn tool_command(rest: &str) -> Option<(usize, Node)> {
    let after = rest.strip_prefix("\\tool:")?;
    let brace = after.find('{')?;
    let name = after[..brace].trim();
    if name.is_empty() || name.contains(|c: char| c.is_whitespace() || c == '\n' || c == '\r') {
        return None;
    }
    let body = &after[brace + 1..];
    let mut depth = 1usize;
    let mut escaped = false;
    let mut close = None;
    for (idx, ch) in body.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\n' | '\r' => return None,
            '\\' => escaped = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let args_raw = &body[..close];
    let total_len = "\\tool:".len() + brace + 1 + close + 1;
    Some((
        total_len,
        Node::el_attrs(
            "note-tool",
            vec![("name", name.to_string()), ("args", args_raw.to_string())],
            vec![],
        ),
    ))
}

fn dollar_math(rest: &str) -> Option<(usize, &str, bool)> {
    if let Some(after) = rest.strip_prefix("$$") {
        let line_end = after.find('\n').unwrap_or(after.len());
        let close = after[..line_end].find("$$")?;
        let tex = after[..close].trim();
        if tex.is_empty() {
            return None;
        }
        return Some((2 + close + 2, tex, true));
    }
    let after = rest.strip_prefix('$')?;
    let first = after.chars().next()?;
    if first.is_whitespace() || first == '$' {
        return None;
    }
    let mut idx = 0usize;
    let bytes = after.as_bytes();
    while idx < bytes.len() {
        let b = bytes[idx];
        if b == b'\n' {
            return None;
        }
        if b == b'\\' && idx + 1 < bytes.len() {
            idx += 2;
            continue;
        }
        if b == b'$' {
            let inner = &after[..idx];
            if inner.is_empty() || inner.ends_with(char::is_whitespace) {
                return None;
            }
            if after[idx + 1..].chars().next().is_some_and(|c| c.is_ascii_digit()) {
                return None;
            }
            return Some((1 + idx + 1, inner, false));
        }
        idx += 1;
    }
    None
}

/// A `[[Title]]` or `[[Label|Title]]` at the start of `s`: byte ranges relative to `s`.
pub(super) struct WikiLink {
    /// The whole link, brackets included.
    pub len: usize,
    pub label: Option<(usize, usize)>,
    pub target: (usize, usize),
}

/// A link written with double brackets. It holds one line, no bracket of its own, and at most one
/// `|`, which a note title cannot contain: so what is before it is the label and the rest the title.
/// Anything else that starts with `[[` is only text.
pub(super) fn wiki_link(s: &str) -> Option<WikiLink> {
    let body = s.strip_prefix("[[")?;
    // look no further than the first thing a link cannot hold, so a run of `[[` costs one step each
    let close = body.find(['\n', '\r', '[', ']'])?;
    if !body[close..].starts_with("]]") {
        return None;
    }
    let body = &body[..close];
    let (label, target) = match body.find('|') {
        Some(bar) => (Some((2, 2 + bar)), (2 + bar + 1, 2 + close)),
        None => (None, (2, 2 + close)),
    };
    if s[target.0..target.1].contains('|') {
        return None;
    }
    let trimmed = s[target.0..target.1].trim();
    if trimmed.is_empty() {
        return None;
    }
    let start = target.0 + (s[target.0..target.1].len() - s[target.0..target.1].trim_start().len());
    Some(WikiLink { len: close + 4, label, target: (start, start + trimmed.len()) })
}

pub(super) enum Tok {
    Text(String),
    Delim { ch: char, len: usize, open: bool, close: bool, at: usize },
    Elem(Node),
}

pub(super) fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_alphanumeric() && !c.is_whitespace())
}

pub(super) fn wrap(ch: char, len: usize, kids: Vec<Node>) -> Node {
    match (ch, len) {
        ('*', _) => Node::el("strong", kids),
        ('_', 1) => Node::el("em", kids),
        ('_', _) => Node::el_attrs("span", vec![("style", "text-decoration: underline".into())], kids),
        _ => Node::el("del", kids),
    }
}

pub(super) fn merge_text(nodes: Vec<Node>) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    for n in nodes {
        match (out.last_mut(), n) {
            (Some(Node::Text(a)), Node::Text(b)) => a.push_str(&b),
            (_, n) => out.push(n),
        }
    }
    out.retain(|n| !matches!(n, Node::Text(t) if t.is_empty()));
    out
}

/// Prose in a paragraph, a heading, a cell or a tag body. `in_tag` is true for
/// a tag body, where a format left open is an error.
pub(super) fn inline(s: &str, base: usize, ctx: &mut Ctx, depth: usize, in_tag: bool) -> Vec<Node> {
    if depth > MAX_DEPTH {
        ctx.err(base, "tags are nested too deeply");
        return vec![Node::text(s)];
    }
    let mut toks: Vec<Tok> = Vec::new();
    let mut buf = String::new();
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next().unwrap();
        let flush = |buf: &mut String, toks: &mut Vec<Tok>| {
            if !buf.is_empty() {
                toks.push(Tok::Text(std::mem::take(buf)));
            }
        };
        match c {
            '\r' => i += 1,
            '\\' => {
                if let Some((len, node)) = note_command(rest, base + i, ctx) {
                    flush(&mut buf, &mut toks);
                    toks.push(Tok::Elem(node));
                    i += len;
                    continue;
                }
                if let Some((len, node)) = tool_command(rest) {
                    flush(&mut buf, &mut toks);
                    toks.push(Tok::Elem(node));
                    i += len;
                    continue;
                }
                match rest[1..].chars().next().filter(|n| ESC.contains(*n)) {
                    Some(n) => {
                        buf.push(n);
                        i += 1 + n.len_utf8();
                    }
                    None => {
                        buf.push('\\');
                        i += 1;
                    }
                }
            }
            '`' => match rest[1..].find('`') {
                Some(e) => {
                    flush(&mut buf, &mut toks);
                    toks.push(Tok::Elem(Node::el("code", vec![Node::text(&rest[1..1 + e])])));
                    i += e + 2;
                }
                None => {
                    buf.push('`');
                    i += 1;
                }
            },
            '$' => match dollar_math(rest) {
                Some((len, tex, block)) => {
                    flush(&mut buf, &mut toks);
                    toks.push(Tok::Elem(super::views::math_node(tex, block)));
                    i += len;
                }
                None => {
                    buf.push('$');
                    i += 1;
                }
            },
            '<' => match open_tag(rest) {
                Some(tag) if reserved(&tag) => {
                    ctx.err(base + i, format!("`<{}>` is a reserved word, not a tag name", tag.name));
                    buf.push('<');
                    i += 1;
                }
                Some(tag) => {
                    let block = tag.flag("block") || (super::views::def(&tag.name).is_some() && !is_inline(&tag));
                    let (bs, be, next) = tag_extent(s, i, &tag, ctx, base);
                    let node = build(&tag, base + i, &s[bs..be], base + bs, block, ctx, depth + 1);
                    flush(&mut buf, &mut toks);
                    toks.push(Tok::Elem(node));
                    i = next;
                }
                None if rest.starts_with("<-") => {
                    buf.push('←');
                    i += 2;
                }
                None => {
                    buf.push('<');
                    i += 1;
                }
            },
            '[' if rest.starts_with("[[") => match wiki_link(rest) {
                Some(w) => {
                    let target = rest[w.target.0..w.target.1].to_string();
                    ctx.links.push(LinkRef { start: base + i + w.target.0, end: base + i + w.target.1, target: target.clone() });
                    let mut label = match w.label {
                        Some((a, b)) => inline(&rest[a..b], base + i + a, ctx, depth + 1, true),
                        None => vec![],
                    };
                    if label.iter().all(|n| matches!(n, Node::Text(t) if t.trim().is_empty())) {
                        label = vec![Node::text(target.clone())];
                    }
                    let node = if is_external(&target) {
                        Node::el_attrs("a", vec![("href", target)], label)
                    } else {
                        Node::el_attrs("a", vec![("data-target", target)], label)
                    };
                    flush(&mut buf, &mut toks);
                    toks.push(Tok::Elem(node));
                    i += w.len;
                }
                None => {
                    buf.push('[');
                    i += 1;
                }
            },
            '&' => match super::entities::entity(rest) {
                Some((len, text)) => {
                    buf.push_str(&text);
                    i += len;
                }
                None => {
                    buf.push('&');
                    i += 1;
                }
            },
            '-' if rest.starts_with("--") => {
                buf.push('—');
                i += 2;
            }
            '-' if rest.starts_with("->") => {
                buf.push('→');
                i += 2;
            }
            '.' if rest.starts_with("...") => {
                buf.push('…');
                i += 3;
            }
            '*' | '_' | '~' => {
                let len = match c {
                    '_' if rest.starts_with("__") => 2,
                    '*' if rest.starts_with("**") => 2,
                    // one star is only ever a list marker, never a format
                    '*' => {
                        buf.push('*');
                        i += 1;
                        continue;
                    }
                    _ => 1,
                };
                let prev = s[..i].chars().next_back();
                let next = s[i + len..].chars().next();
                // the start of a format's body is a start: `**_x_**` is italic inside bold
                let after_opener = buf.is_empty() && matches!(toks.last(), Some(Tok::Delim { open: true, len: l, at, .. }) if at + l == i);
                let open = (prev.is_none_or(char::is_whitespace) || after_opener) && next.is_some_and(|n| !n.is_whitespace());
                let close = prev.is_some_and(|p| !p.is_whitespace()) && next.is_none_or(|n| n.is_whitespace() || is_punct(n));
                flush(&mut buf, &mut toks);
                toks.push(Tok::Delim { ch: c, len, open, close, at: i });
                i += len;
            }
            _ => {
                buf.push(c);
                i += c.len_utf8();
            }
        }
    }
    if !buf.is_empty() {
        toks.push(Tok::Text(buf));
    }

    // pair delimiters: a closer takes the nearest opener of its own kind
    #[derive(Clone, Copy, PartialEq)]
    enum Role {
        Lit,
        Open,
        Close,
    }
    let mut roles = vec![Role::Lit; toks.len()];
    let mut stack: Vec<usize> = Vec::new();
    for idx in 0..toks.len() {
        let Tok::Delim { ch, len, open, close, .. } = toks[idx] else { continue };
        let mut matched = false;
        if close {
            let found = stack.iter().rposition(|&j| {
                j + 1 != idx && matches!(toks[j], Tok::Delim { ch: c2, len: l2, .. } if c2 == ch && l2 == len)
            });
            if let Some(at) = found {
                roles[stack[at]] = Role::Open;
                roles[idx] = Role::Close;
                stack.truncate(at);
                matched = true;
            }
        }
        if !matched && open {
            stack.push(idx);
        }
    }
    for &j in &stack {
        if let Tok::Delim { ch, len, at, .. } = toks[j] {
            let crosses = in_tag || toks[j + 1..].iter().any(|t| matches!(t, Tok::Elem(_)));
            if crosses {
                let marker: String = std::iter::repeat_n(ch, len).collect();
                ctx.err(base + at, format!("`{marker}` is opened here but not closed in the same tag; formats cannot cross a tag boundary"));
            }
        }
    }

    let mut frames: Vec<(char, usize, Vec<Node>)> = vec![(' ', 0, Vec::new())];
    for (idx, tok) in toks.into_iter().enumerate() {
        match tok {
            Tok::Text(t) => frames.last_mut().unwrap().2.push(Node::Text(t)),
            Tok::Elem(n) => frames.last_mut().unwrap().2.push(n),
            Tok::Delim { ch, len, .. } => match roles[idx] {
                Role::Open => frames.push((ch, len, Vec::new())),
                Role::Close => {
                    let (c, l, kids) = frames.pop().unwrap();
                    frames.last_mut().unwrap().2.push(wrap(c, l, merge_text(kids)));
                }
                Role::Lit => {
                    let marker: String = std::iter::repeat_n(ch, len).collect();
                    frames.last_mut().unwrap().2.push(Node::Text(marker));
                }
            },
        }
    }
    merge_text(frames.swap_remove(0).2)
}

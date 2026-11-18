//! Blocks: headings, quotes, paragraphs, and where lists, tables and block tags start.

use super::inline::inline;
use super::list::{list, list_marker};
use super::table::{looks_like_table, table};
use super::tag::{inline_on_line, is_inline, open_tag, reserved, tag_extent};
use super::views::{build, def, math_node};
use super::{Ctx, MAX_DEPTH};
use crate::node::Node;

// ---------------------------------------------------------------------- blocks

pub(super) fn line_end(s: &str, pos: usize) -> usize {
    s[pos..].find('\n').map_or(s.len(), |p| pos + p)
}

pub(super) fn heading(t: &str) -> Option<(usize, usize)> {
    let n = t.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&n) && matches!(t.as_bytes().get(n), Some(b' ' | b'\t')) {
        Some((n, n + 1))
    } else {
        None
    }
}

pub(super) fn has_block_tag(t: &str, ctx: &Ctx) -> bool {
    t.starts_with('<')
        && open_tag(t).is_some_and(|tag| {
            !reserved(&tag)
                && !is_inline(&tag)
                && !(!tag.flag("block") && ctx.global_inline.is_some_and(|s| s.contains(&tag.name)))
                && (def(&tag.name).is_some() || tag.flag("block") || !inline_on_line(t, &tag))
        })
}

pub(super) fn starts_block(src: &str, pos: usize, line: &str, ctx: &Ctx) -> bool {
    let t = line.trim_start();
    heading(t).is_some()
        || t.starts_with('>')
        || t.starts_with("$$")
        || list_marker(t).is_some()
        || looks_like_table(src, pos)
        || has_block_tag(t, ctx)
}

fn dollar_block(src: &str, pos: usize, le: usize, t: &str) -> Option<(Node, usize)> {
    let after = t.strip_prefix("$$")?;
    let trimmed = after.trim();
    if let Some(inner) = trimmed.strip_suffix("$$") {
        let tex = inner.trim();
        if !tex.is_empty() {
            return Some((math_node(tex, true), le + 1));
        }
        return None;
    }
    let mut p = le + 1;
    let mut body = String::new();
    if !trimmed.is_empty() {
        body.push_str(trimmed);
        body.push('\n');
    }
    while p < src.len() {
        let e = line_end(src, p);
        let l = &src[p..e];
        if l.trim() == "$$" {
            let tex = body.trim();
            if !tex.is_empty() {
                return Some((math_node(tex, true), e + 1));
            }
            return None;
        }
        body.push_str(l);
        body.push('\n');
        p = e + 1;
    }
    None
}

pub(super) fn blocks(src: &str, base: usize, ctx: &mut Ctx, depth: usize) -> Vec<Node> {
    if depth > MAX_DEPTH {
        ctx.err(base, "tags are nested too deeply");
        return vec![Node::el("p", vec![Node::text(src)])];
    }
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < src.len() {
        let le = line_end(src, pos);
        let line = &src[pos..le];
        if line.trim().is_empty() {
            pos = le + 1;
            continue;
        }
        let ind = line.len() - line.trim_start().len();
        let t = &line[ind..];

        if let Some((level, skip)) = heading(t) {
            let content = &t[skip..];
            let lead = content.len() - content.trim_start().len();
            let kids = inline(content.trim(), base + pos + ind + skip + lead, ctx, depth, false);
            out.push(Node::el(&format!("h{level}"), kids));
            pos = le + 1;
            continue;
        }

        if t.starts_with('>') {
            // Blank out the markers instead of removing them, so offsets stay true.
            let mut inner = String::new();
            let mut p = pos;
            while p < src.len() {
                let e = line_end(src, p);
                let l = &src[p..e];
                let lt = l.trim_start();
                if !lt.starts_with('>') {
                    break;
                }
                let lead = l.len() - lt.len();
                let strip = 1 + usize::from(lt[1..].starts_with(' '));
                inner.push_str(&" ".repeat(lead + strip));
                inner.push_str(&l[lead + strip..]);
                inner.push('\n');
                p = e + 1;
            }
            out.push(Node::el("blockquote", blocks(&inner, base + pos, ctx, depth + 1)));
            pos = p;
            continue;
        }

        if list_marker(t).is_some() {
            let (nodes, next) = list(src, pos, base, ctx, depth);
            out.extend(nodes);
            pos = next;
            continue;
        }

        if looks_like_table(src, pos) {
            if let Some((node, next)) = table(src, pos, base, ctx, depth) {
                out.push(node);
                pos = next;
                continue;
            }
        }

        if t.starts_with("$$") {
            if let Some((node, next)) = dollar_block(src, pos, le, t) {
                out.push(node);
                pos = next;
                continue;
            }
        }

        if has_block_tag(t, ctx) {
            let at = pos + ind;
            let tag = open_tag(t).unwrap();
            let (bs, be, next) = tag_extent(src, at, &tag, ctx, base);
            let node = build(&tag, base + at, &src[bs..be], base + bs, true, ctx, depth + 1);
            out.extend(split_blocks(vec![node]));
            pos = next;
            continue;
        }

        // a paragraph runs until a blank line or the start of another block
        let mut p = le + 1;
        while p < src.len() {
            let e = line_end(src, p);
            let l = &src[p..e];
            if l.trim().is_empty() || starts_block(src, p, l, ctx) {
                break;
            }
            p = e + 1;
        }
        let text = &src[pos..p.min(src.len())];
        let lead = text.len() - text.trim_start().len();
        let nodes = inline(text.trim(), base + pos + lead, ctx, depth, false);
        out.extend(split_blocks(nodes));
        pos = p;
    }
    out
}

pub(super) fn is_block(n: &Node) -> bool {
    match n {
        Node::Text(_) => false,
        Node::Fragment(c) => c.iter().any(is_block),
        Node::Element { tag, children, .. } if tag == "note-splice" => children.iter().any(is_block),
        // a view told to be a block will become blocks once it is resolved
        // a script is a block unless it is written `inline`
        Node::Element { tag, .. } if tag == "note-interstitial-log" => true,
        Node::Element { tag, attrs, .. } if tag == "note-script" => !attrs.iter().any(|(k, v)| k == "inline" && v == "1"),
        Node::Element { tag, attrs, .. } if tag == "note-view" || tag == "note-custom" => attrs.iter().any(|(k, v)| k == "block" && v == "1"),
        Node::Element { tag, .. } => matches!(
            tag.as_str(),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "div" | "pre" | "table" | "blockquote" | "ul" | "ol"
                | "section" | "article" | "aside" | "header" | "footer" | "main" | "nav" | "figure" | "details" | "transclude" | "hr" | "li" | "summary" | "figcaption"
        ),
    }
}

/// Runs of inline nodes become paragraphs; block nodes stand alone, which
/// gives a block tag its paragraph break before and after.
pub(super) fn split_blocks(nodes: Vec<Node>) -> Vec<Node> {
    pub(super) fn flush(run: &mut Vec<Node>, out: &mut Vec<Node>) {
        let mut kids = std::mem::take(run);
        if let Some(Node::Text(t)) = kids.first_mut() {
            *t = t.trim_start().to_string();
        }
        if let Some(Node::Text(t)) = kids.last_mut() {
            *t = t.trim_end().to_string();
        }
        if kids.iter().all(|n| matches!(n, Node::Text(t) if t.is_empty())) {
            return;
        }
        out.push(Node::el("p", kids));
    }
    let mut out = Vec::new();
    let mut run = Vec::new();
    for n in nodes {
        if is_block(&n) {
            flush(&mut run, &mut out);
            match n {
                Node::Fragment(c) => out.extend(c),
                other => out.push(other),
            }
        } else {
            run.push(n);
        }
    }
    flush(&mut run, &mut out);
    out
}


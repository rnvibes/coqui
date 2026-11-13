//! Pipe tables.

use super::block::line_end;
use super::inline::inline;
use super::Ctx;
use crate::node::Node;

// ---------------------------------------------------------------------- tables

/// Byte ranges of the cells of a row, relative to the line. A pipe is a
/// separator unless escaped, inside a backtick span or inside a `[[link]]`.
pub(super) fn split_row(line: &str) -> Vec<(usize, usize)> {
    let mut s = line.len() - line.trim_start().len();
    let mut e = line.trim_end().len();
    if line[s..].starts_with('|') {
        s += 1;
    }
    if e > s && line[..e].ends_with('|') && !line[..e - 1].ends_with('\\') {
        e -= 1;
    }
    let s = s.min(e);
    let mut cells = Vec::new();
    let mut from = s;
    let mut i = s;
    while i < e {
        let c = line[i..].chars().next().unwrap();
        match c {
            '\\' => i += 1 + line[i + 1..e].chars().next().map_or(0, char::len_utf8),
            '`' => match line[i + 1..e].find('`') {
                Some(close) => i += close + 2,
                None => i += 1,
            },
            '[' => match super::inline::wiki_link(&line[i..e]) {
                Some(w) => i += w.len,
                None => i += 1,
            },
            '|' => {
                cells.push((from, i));
                from = i + 1;
                i += 1;
            }
            _ => i += c.len_utf8(),
        }
    }
    cells.push((from, e));
    cells
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Align {
    None,
    Left,
    Center,
    Right,
}

/// Whether the line has a pipe that separates cells.
fn has_bar(line: &str) -> bool {
    let mut i = 0;
    while i < line.len() {
        let c = line[i..].chars().next().unwrap();
        match c {
            '\\' => i += 1 + line[i + 1..].chars().next().map_or(0, char::len_utf8),
            '`' => match line[i + 1..].find('`') {
                Some(close) => i += close + 2,
                None => i += 1,
            },
            '[' => match super::inline::wiki_link(&line[i..]) {
                Some(w) => i += w.len,
                None => i += 1,
            },
            '|' => return true,
            _ => i += c.len_utf8(),
        }
    }
    false
}

pub(super) fn separator(line: &str) -> Option<Vec<Align>> {
    if !has_bar(line) {
        return None;
    }
    let mut out = Vec::new();
    for (a, b) in split_row(line) {
        let c = line[a..b].trim();
        let (l, r) = (c.starts_with(':'), c.ends_with(':') && c.len() > 1);
        let dashes = c.trim_start_matches(':').trim_end_matches(':');
        if dashes.is_empty() || !dashes.bytes().all(|b| b == b'-') {
            return None;
        }
        out.push(match (l, r) {
            (true, true) => Align::Center,
            (true, false) => Align::Left,
            (false, true) => Align::Right,
            _ => Align::None,
        });
    }
    Some(out)
}

pub(super) fn looks_like_table(src: &str, pos: usize) -> bool {
    let le = line_end(src, pos);
    let line = &src[pos..le];
    if line.trim_start().starts_with('|') {
        return true;
    }
    if !has_bar(line) || le + 1 >= src.len() {
        return false;
    }
    let next = &src[le + 1..line_end(src, le + 1)];
    separator(next).is_some()
}

pub(super) fn table(src: &str, pos: usize, base: usize, ctx: &mut Ctx, depth: usize) -> Option<(Node, usize)> {
    let mut lines: Vec<(usize, usize)> = Vec::new();
    let mut p = pos;
    while p < src.len() {
        let e = line_end(src, p);
        let l = &src[p..e];
        if l.trim().is_empty() || !has_bar(l) {
            break;
        }
        lines.push((p, e));
        p = e + 1;
    }
    if lines.is_empty() {
        return None;
    }
    let aligns = if lines.len() >= 2 { separator(&src[lines[1].0..lines[1].1]) } else { None };
    let header = aligns.is_some();
    let aligns = aligns.unwrap_or_default();

    let mut head = Vec::new();
    let mut body = Vec::new();
    let mut sheet = false;
    for (n, &(ls, le)) in lines.iter().enumerate() {
        if header && n == 1 {
            continue;
        }
        let line = &src[ls..le];
        let is_head = header && n == 0;
        let cells: Vec<Node> = split_row(line)
            .into_iter()
            .enumerate()
            .map(|(col, (a, b))| {
                let raw = &line[a..b];
                let lead = raw.len() - raw.trim_start().len();
                // a body cell that starts with `=` is a formula, worked out when the page is resolved
                let formula = !is_head && super::sheet::formula_of(raw).is_some();
                sheet |= formula;
                // `\=` at the start is an equals sign that is not a formula
                let (text, skip) = match raw.trim().strip_prefix("\\=") {
                    Some(_) => (&raw.trim()[1..], 1),
                    None => (raw.trim(), 0),
                };
                let kids = if formula { vec![Node::text(raw.trim())] } else { inline(text, base + ls + a + lead + skip, ctx, depth, false) };
                let style = match aligns.get(col) {
                    Some(Align::Left) => Some("text-align: left"),
                    Some(Align::Center) => Some("text-align: center"),
                    Some(Align::Right) => Some("text-align: right"),
                    _ => None,
                };
                let mut attrs = style.map(|s| vec![("style", s.to_string())]).unwrap_or_default();
                if formula {
                    attrs.push(("data-formula", raw.trim().to_string()));
                }
                Node::el_attrs(if is_head { "th" } else { "td" }, attrs, kids)
            })
            .collect();
        let row = Node::el("tr", cells);
        if is_head {
            head.push(row);
        } else {
            body.push(row);
        }
    }
    let mut parts = Vec::new();
    if !head.is_empty() {
        parts.push(Node::el("thead", head));
    }
    parts.push(Node::el("tbody", body));
    if depth == 0 {
        // only a table of the note's own text has its place in the source: one in a quote or list was cut out of it
        ctx.tables.push(base + pos..(base + p).min(ctx.full.len()));
    }
    let attrs = if sheet { vec![("data-sheet", "1".to_string())] } else { Vec::new() };
    Some((Node::el_attrs("table", attrs, parts), p))
}


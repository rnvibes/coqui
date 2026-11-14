//! Lists: chains of `*` and `+` marks, one per level.

use super::block::{line_end, starts_block};
use super::inline::inline;
use super::{Ctx, MAX_DEPTH};
use crate::node::Node;

// ----------------------------------------------------------------------- lists

/// A list line starts with a chain of `*` (bullet) and `+` (numbered), one
/// character per level of nesting, then a space: `+* a bullet in a numbered
/// item`. Returns the chain and the byte length of the chain and its space.
pub(super) fn list_marker(t: &str) -> Option<(Vec<char>, usize)> {
    let n = t.bytes().take_while(|&b| b == b'*' || b == b'+').count();
    match t.as_bytes().get(n) {
        Some(b' ' | b'\t') if n > 0 => Some((t[..n].chars().collect(), n + 1)),
        _ => None,
    }
}

pub(super) struct Item {
    chain: Vec<char>,
    depth: usize,
    task: Option<bool>,
    /// Where the task's `[` is in the source, when it is one.
    mark: usize,
    /// Byte range of the item's text in the source, from after the marker to the end of its last line.
    start: usize,
    end: usize,
    /// Where the item's line starts, for errors.
    at: usize,
}

pub(super) fn list(src: &str, pos: usize, base: usize, ctx: &mut Ctx, depth: usize) -> (Vec<Node>, usize) {
    let mut items: Vec<Item> = Vec::new();
    let mut p = pos;
    while p < src.len() {
        let e = line_end(src, p);
        let l = &src[p..e];
        if l.trim().is_empty() {
            break;
        }
        let ind = l.len() - l.trim_start().len();
        if let Some((chain, len)) = list_marker(&l[ind..]) {
            let mut start = p + ind + len;
            let rest = &src[start..e];
            let trimmed = rest.trim_start();
            let lead = rest.len() - trimmed.len();
            let mut task = None;
            let mark = start + lead;
            for (pat, done) in [("[ ]", false), ("[x]", true), ("[X]", true)] {
                if let Some(after) = trimmed.strip_prefix(pat) {
                    if after.is_empty() || after.starts_with([' ', '\t']) {
                        task = Some(done);
                        start += lead + pat.len();
                        break;
                    }
                }
            }
            items.push(Item { chain, depth: 0, task, mark, start, end: e, at: p + ind });
        } else if starts_block(src, p, l, ctx) {
            break;
        } else if let Some(last) = items.last_mut() {
            last.end = e;
        }
        p = e + 1;
    }

    // each item can go one level deeper than the one before it, at most
    let mut prev = 0;
    for it in &mut items {
        let n = it.chain.len();
        if n > prev + 1 {
            ctx.err(base + it.at, format!("this list item is {n} levels deep right after one {prev} deep; an item can go one level deeper at most"));
        }
        it.depth = n.min(prev + 1).min(MAX_DEPTH);
        prev = it.depth;
    }

    let mut nodes = Vec::new();
    let mut at = 0;
    while at < items.len() {
        nodes.push(build_list(&items, &mut at, 1, &mut Vec::new(), src, base, ctx, depth));
    }
    (nodes, p)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_list(items: &[Item], at: &mut usize, level: usize, path: &mut Vec<char>, src: &str, base: usize, ctx: &mut Ctx, depth: usize) -> Node {
    let ty = items[*at].chain[level - 1];
    let mut lis = Vec::new();
    while *at < items.len() && items[*at].depth == level && items[*at].chain[level - 1] == ty {
        let it = &items[*at];
        *at += 1;
        if it.chain[..level - 1] != path[..] {
            let (written, expected): (String, String) = (it.chain.iter().collect(), path.iter().collect());
            ctx.err(base + it.at, format!("`{written}` does not continue the item above it, which is `{expected}`"));
        }
        let raw = &src[it.start..it.end];
        let lead = raw.len() - raw.trim_start().len();
        let mut kids = Vec::new();
        if let Some(done) = it.task {
            // a box that can be ticked: where it is in the source says which `[ ]` to change
            let at = base + it.mark;
            ctx.tasks.push(super::TaskMark { at, done });
            let mut attrs = vec![("type", "checkbox".to_string()), ("data-task-at", at.to_string())];
            if done {
                attrs.push(("checked", String::new()));
            }
            let mut label_kids = vec![Node::el_attrs("input", attrs, vec![]), Node::text(" ")];
            label_kids.extend(inline(raw.trim(), base + it.start + lead, ctx, depth, false));
            kids.push(Node::el("label", label_kids));
        } else {
            kids.extend(inline(raw.trim(), base + it.start + lead, ctx, depth, false));
        }
        path.push(ty);
        while *at < items.len() && items[*at].depth > level {
            kids.push(build_list(items, at, level + 1, path, src, base, ctx, depth));
        }
        path.pop();
        let attrs = match it.task {
            Some(done) => vec![("data-task", if done { "done" } else { "open" }.to_string())],
            None => vec![],
        };
        lis.push(Node::el_attrs("li", attrs, kids));
    }
    if lis.is_empty() {
        *at += 1; // never stand still
    }
    Node::el(if ty == '+' { "ol" } else { "ul" }, lis)
}


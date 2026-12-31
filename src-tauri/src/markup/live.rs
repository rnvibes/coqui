//! What parts of a note's text show, for the editor's live mode (`ui/live.js`): an `@(...)`, a `{{...}}`, a table or a tag
//! where it stands. The whole note is drawn, so that a part has what the scripts before it defined, and what each part
//! became is taken out of the page. To be found there again, each is put in a tag of its own before the parse. Code, maths
//! and rules are the same wherever they stand, and are read by themselves.

use super::{block, mark_links, resolve, Vault};
use crate::node::{to_html, Node};
use crate::tree;
use rana::markup::{table::looks_like_table, tag, views};
use std::collections::HashSet;

/// The tag a part is put in. Not one a note would write; a note that does gets no more than the tag's body.
const PART: &str = "coqui-live-part";
/// The element it is while the page is resolved.
const HELD: &str = "note-live-part";

/// What a part shows.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LivePart {
    /// Blank for a part that shows nothing, such as a definition.
    pub html: String,
    /// Whether it is a block (a table, a list, the page of a note) and not something in a line of text.
    pub block: bool,
}

/// `at` counted in UTF-16 units, as the editor counts, for each offset in bytes; None for one that is not between characters.
fn byte_offsets(src: &str, wanted: &[usize]) -> Vec<Option<usize>> {
    let mut map = std::collections::HashMap::new();
    let mut units = 0;
    for (at, c) in src.char_indices() {
        map.insert(units, at);
        units += c.len_utf16();
    }
    map.insert(units, src.len());
    wanted.iter().map(|w| map.get(w).copied()).collect()
}

/// How a part is read.
#[derive(Clone, Copy, PartialEq)]
enum Reading {
    /// By itself: its body is verbatim, and nothing around it changes what it shows.
    Alone,
    /// In its place, in a line of text.
    Inline,
    /// In its place, as a block with lines of its own.
    Block,
}

/// How the part `src[a..b]` is read, or None when it is not one.
fn reading(src: &str, a: usize, b: usize, inline: &HashSet<String>) -> Option<Reading> {
    let text = &src[a..b];
    let start = src[..a].rfind('\n').map_or(0, |n| n + 1);
    let first = src[start..a].trim().is_empty();
    if text.starts_with("@(") || text.starts_with("{{") {
        return Some(Reading::Inline);
    }
    if text.starts_with('$') || text.trim_start().starts_with("```") || text.starts_with('&') || text == "---" {
        return Some(Reading::Alone);
    }
    if let Some(open) = tag::open_tag(text) {
        if tag::reserved(&open) {
            return None;
        }
        if tag::is_raw(&open.name) && open.name != "script" {
            return Some(Reading::Alone);
        }
        // as the parser says which tag at the start of a line is a block
        let flows = tag::is_inline(&open) || (!open.flag("block") && inline.contains(&open.name));
        let block = first && !flows && (views::def(&open.name).is_some() || open.flag("block") || !tag::inline_on_line(&src[a..], &open));
        return Some(if block { Reading::Block } else { Reading::Inline });
    }
    (first && looks_like_table(src, start)).then_some(Reading::Block)
}

/// `src` with each of `parts` (where it is, its number, and whether it is a block) in a tag that says which it is. One
/// inside the one before it is left as it is, and so is one whose text would hide the end of its tag.
fn mark(src: &str, parts: &[(usize, usize, usize, bool)]) -> String {
    let close = format!("</{PART}>");
    let mut out = String::with_capacity(src.len() + parts.len() * 64);
    let mut from = 0;
    for &(a, b, n, block) in parts {
        if a < from {
            continue;
        }
        let edge = if block { "\n" } else { "" };
        let body = format!("{edge}{}{edge}", &src[a..b]);
        if tag::find_close(&format!("{body}{close}"), 0, PART, false).map(|(at, _)| at) != Some(body.len()) {
            continue;
        }
        out.push_str(&src[from..a]);
        out.push_str(&format!("<{PART} n=\"{n}\" {}>{body}{close}", if block { "block" } else { "inline" }));
        from = b;
    }
    out.push_str(&src[from..]);
    out
}

/// Each marked part as an element the resolve pass walks into and leaves standing.
fn hold(node: &mut Node) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(children) => children.iter_mut().for_each(hold),
        Node::Rana(r) => tree::kids_mut(r).for_each(hold),
        Node::Element { tag, attrs, children } => {
            let is = |k: &str, v: &str| attrs.iter().any(|(name, value)| name == k && value == v);
            if tag == "note-custom" && is("tag", PART) {
                *tag = HELD.into();
                attrs.retain(|(k, _)| k == "x:n");
            }
            children.iter_mut().for_each(hold);
        }
    }
}

/// Take what each part became out of the page.
fn take(node: &mut Node, out: &mut [Option<Vec<Node>>]) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(children) => children.iter_mut().for_each(|c| take(c, out)),
        Node::Rana(r) => tree::kids_mut(r).for_each(|c| take(c, out)),
        Node::Element { tag, attrs, children } => {
            if tag != HELD {
                return children.iter_mut().for_each(|c| take(c, out));
            }
            let n = attrs.first().and_then(|(_, v)| v.parse::<usize>().ok());
            if let Some(slot) = n.and_then(|n| out.get_mut(n)) {
                *slot = Some(std::mem::take(children));
            }
        }
    }
}

/// The rules the note's scripts wrote (`def-css`), with the marker they reach the inside of, when it wrote any.
fn rules(page: &Node) -> Option<(Vec<(String, String)>, Node)> {
    match page {
        Node::Element { attrs, children, .. } if attrs.iter().any(|(k, _)| k == "data-css") => match children.first() {
            Some(rules @ Node::Element { tag, .. }) if tag == crate::node::RULES => Some((attrs.clone(), rules.clone())),
            _ => None,
        },
        _ => None,
    }
}

/// What is in a part read by itself. (What flows in a line comes as a paragraph of its own.)
fn alone(text: &str, inline: &HashSet<String>) -> Vec<Node> {
    match super::parse_full_with_inline(text, inline).tree {
        Node::Fragment(mut page) if page.len() == 1 => match page.remove(0) {
            Node::Element { tag, children, .. } if tag == "p" => children,
            node => vec![node],
        },
        page => vec![page],
    }
}

/// What each of `parts` of the note `src` shows, in their order; None for one the parser does not read there (it is in
/// code, say). `parts` are ranges as the editor counts, and may be inside one another. `scope` is the note, and `exists`
/// whether a title names one.
pub fn live_parts(src: &str, parts: &[(usize, usize)], vault: &dyn Vault, scope: Option<&str>, exists: &dyn Fn(&str) -> bool) -> Vec<Option<LivePart>> {
    let inline: HashSet<String> = vault.global_scripts().inline_tags.clone();
    let mut found = vec![None; parts.len()];
    // those that hold others, and those in them: a tag may read its body, so what is in it is marked in a page of its own
    let (mut outer, mut within) = (Vec::new(), Vec::new());
    let flat: Vec<usize> = parts.iter().flat_map(|&(a, b)| [a, b]).collect();
    let mut spans: Vec<(usize, usize, usize)> = byte_offsets(src, &flat)
        .chunks(2)
        .enumerate()
        .filter_map(|(n, ends)| Some((ends[0]?, ends[1]?, n)))
        .filter(|&(a, b, _)| a < b)
        .collect();
    spans.sort_unstable_by_key(|&(a, b, n)| (a, std::cmp::Reverse(b), n));
    let mut end = 0;
    for (a, b, n) in spans {
        match reading(src, a, b, &inline) {
            None => {}
            Some(Reading::Alone) => found[n] = Some(show(alone(&src[a..b], &inline), None)),
            Some(how) => {
                let part = (a, b, n, how == Reading::Block);
                if a < end {
                    within.push(part);
                } else {
                    end = b;
                    outer.push(part);
                }
            }
        }
    }
    for marked in [outer, within] {
        if marked.is_empty() {
            continue;
        }
        let mut page = super::parse_full_with_inline(&mark(src, &marked), &inline).tree;
        hold(&mut page);
        resolve(&mut page, vault, scope, &mut super::root_stack(scope));
        mark_links(&mut page, exists);
        let rules = rules(&page);
        let mut taken = vec![None; parts.len()];
        take(&mut page, &mut taken);
        for (n, shown) in taken.into_iter().enumerate() {
            if let Some(shown) = shown {
                found[n] = Some(show(shown, rules.as_ref()));
            }
        }
    }
    found
}

/// A part as the editor is given it, with the note's own style rules.
fn show(shown: Vec<Node>, rules: Option<&(Vec<(String, String)>, Node)>) -> LivePart {
    let shown = Node::Fragment(shown);
    let block = block::is_block(&shown);
    let bare = to_html(&shown);
    let html = match rules {
        Some((marker, rules)) if !bare.trim().is_empty() => {
            let tag = if block { "div" } else { "span" };
            to_html(&Node::Element { tag: tag.into(), attrs: marker.clone(), children: vec![rules.clone(), shown] })
        }
        _ => bare,
    };
    LivePart { html, block }
}

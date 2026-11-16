//! Unified intermediate document representation (`DocBlock` / `DocInline`) shared across
//! non-native document parsers (`.org`, `.tid`, `.html`, and future formats).
//!
//! Each format parser only needs to produce `Vec<DocBlock>`. This module provides the single
//! `to_node` (for the allowlisted viewer) and `to_rana` (for importing into `text/vnd.coqui`).

use std::path::Path;

use crate::markdown::{image_node, resolve_disk_image, scheme_ok};
use crate::node::Node;

#[derive(Debug, Clone)]
pub enum DocBlock {
    Heading { level: usize, inlines: Vec<DocInline> },
    Paragraph(Vec<DocInline>),
    List(Vec<DocListItem>),
    Quote(Vec<DocBlock>),
    Code { lang: Option<String>, body: String },
    Pre(String),
    Table { head: Option<Vec<Vec<DocInline>>>, rows: Vec<Vec<Vec<DocInline>>> },
    Hr,
}

#[derive(Debug, Clone)]
pub struct DocListItem {
    pub ordered: bool,
    pub depth: usize,
    pub checked: Option<bool>,
    pub value: Option<i64>,
    pub inlines: Vec<DocInline>,
}

#[derive(Debug, Clone)]
pub enum DocInline {
    Text(String),
    Bold(Vec<DocInline>),
    Italic(Vec<DocInline>),
    Underline(Vec<DocInline>),
    Strike(Vec<DocInline>),
    Sub(Vec<DocInline>),
    Sup(Vec<DocInline>),
    Code(String),
    Break,
    Link { dest: String, label: Option<Vec<DocInline>> },
    NoteLink { target: String, label: Option<Vec<DocInline>> },
    Image { src: String, alt: String },
    Math { tex: String, block: bool },
}

pub fn to_node(blocks: &[DocBlock], base: Option<&Path>) -> Node {
    Node::Fragment(blocks.iter().map(|b| block_to_node(b, base)).collect())
}

pub fn to_rana(blocks: &[DocBlock], base: Option<&Path>) -> String {
    blocks
        .iter()
        .map(|b| block_to_rana(b, base))
        .filter(|s| !s.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn block_to_node(block: &DocBlock, base: Option<&Path>) -> Node {
    match block {
        DocBlock::Heading { level, inlines } => {
            let tag = match level {
                1 => "h1",
                2 => "h2",
                3 => "h3",
                4 => "h4",
                5 => "h5",
                _ => "h6",
            };
            Node::el(tag, inlines_to_nodes(inlines, base))
        }
        DocBlock::Paragraph(inlines) => Node::el("p", inlines_to_nodes(inlines, base)),
        DocBlock::Hr => Node::el("hr", Vec::new()),
        DocBlock::Pre(body) => Node::el("pre", vec![Node::text(body)]),
        DocBlock::Code { lang, body } => {
            let attrs = lang
                .as_ref()
                .filter(|l| !l.is_empty())
                .map(|l| vec![("class", format!("language-{l}"))])
                .unwrap_or_default();
            Node::el("pre", vec![Node::el_attrs("code", attrs, vec![Node::text(body)])])
        }
        DocBlock::Quote(inner) => Node::el("blockquote", inner.iter().map(|b| block_to_node(b, base)).collect()),
        DocBlock::Table { head, rows } => {
            let mut parts = Vec::new();
            if let Some(h) = head {
                let cells = h.iter().map(|c| Node::el("th", inlines_to_nodes(c, base))).collect();
                parts.push(Node::el("thead", vec![Node::el("tr", cells)]));
            }
            if !rows.is_empty() {
                let trs = rows
                    .iter()
                    .map(|r| Node::el("tr", r.iter().map(|c| Node::el("td", inlines_to_nodes(c, base))).collect()))
                    .collect();
                parts.push(Node::el("tbody", trs));
            }
            Node::el("table", parts)
        }
        DocBlock::List(items) => build_list_node(items, base),
    }
}

fn build_list_node(items: &[DocListItem], base: Option<&Path>) -> Node {
    if items.is_empty() {
        return Node::Fragment(Vec::new());
    }
    let mut depths: Vec<usize> = items.iter().map(|it| it.depth).collect();
    depths.sort_unstable();
    depths.dedup();
    let level_of = |d: usize| depths.iter().position(|&x| x == d).unwrap_or(0);

    fn render_slice(
        items: &[DocListItem],
        start: &mut usize,
        target_level: usize,
        level_of: &dyn Fn(usize) -> usize,
        base: Option<&Path>,
    ) -> Node {
        let ordered = items[*start].ordered;
        let tag = if ordered { "ol" } else { "ul" };
        let start_attr = if ordered { items[*start].value.filter(|&v| v != 1) } else { None };
        let mut lis = Vec::new();
        while *start < items.len() {
            let lvl = level_of(items[*start].depth);
            if lvl < target_level || (lvl == target_level && items[*start].ordered != ordered) {
                break;
            }
            let item = &items[*start];
            let is_first = lis.is_empty();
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
            li_kids.extend(inlines_to_nodes(&item.inlines, base));
            while *start < items.len() && level_of(items[*start].depth) > target_level {
                let next_lvl = level_of(items[*start].depth);
                li_kids.push(render_slice(items, start, next_lvl, level_of, base));
            }
            if ordered && !is_first {
                if let Some(v) = item.value {
                    lis.push(Node::el_attrs("li", vec![("value", v.to_string())], li_kids));
                    continue;
                }
            }
            lis.push(Node::el("li", li_kids));
        }
        if let Some(v) = start_attr {
            Node::el_attrs(tag, vec![("start", v.to_string())], lis)
        } else {
            Node::el(tag, lis)
        }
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

fn inlines_to_nodes(inlines: &[DocInline], base: Option<&Path>) -> Vec<Node> {
    inlines.iter().map(|i| inline_to_node(i, base)).collect()
}

fn inline_to_node(inline: &DocInline, base: Option<&Path>) -> Node {
    match inline {
        DocInline::Text(t) => Node::text(t),
        DocInline::Bold(kids) => Node::el("strong", inlines_to_nodes(kids, base)),
        DocInline::Italic(kids) => Node::el("em", inlines_to_nodes(kids, base)),
        DocInline::Underline(kids) => {
            Node::el_attrs("span", vec![("style", "text-decoration: underline".into())], inlines_to_nodes(kids, base))
        }
        DocInline::Strike(kids) => Node::el("del", inlines_to_nodes(kids, base)),
        DocInline::Sub(kids) => Node::el("sub", inlines_to_nodes(kids, base)),
        DocInline::Sup(kids) => Node::el("sup", inlines_to_nodes(kids, base)),
        DocInline::Code(t) => Node::el("code", vec![Node::text(t)]),
        DocInline::Break => Node::el("br", Vec::new()),
        DocInline::Link { dest, label } => {
            let kids = match label {
                Some(l) if !l.is_empty() => inlines_to_nodes(l, base),
                _ => vec![Node::text(dest)],
            };
            if scheme_ok(dest, &["http://", "https://", "mailto:"]) {
                Node::el_attrs("a", vec![("href", dest.clone())], kids)
            } else {
                Node::Fragment(kids)
            }
        }
        DocInline::NoteLink { target, label } => match label {
            Some(l) if !l.is_empty() => Node::Fragment(inlines_to_nodes(l, base)),
            _ => Node::text(target),
        },
        DocInline::Image { src, alt } => image_node(src, alt, base).unwrap_or_else(|| {
            if alt.is_empty() {
                Node::text(src)
            } else {
                Node::text(alt)
            }
        }),
        DocInline::Math { tex, block } => Node::el_attrs(
            if *block { "div" } else { "span" },
            vec![("class", "math".to_string()), ("data-math", tex.clone())],
            vec![Node::text(tex)],
        ),
    }
}

fn block_to_rana(block: &DocBlock, base: Option<&Path>) -> String {
    match block {
        DocBlock::Heading { level, inlines } => {
            format!("{} {}", "#".repeat((*level).clamp(1, 6)), inlines_to_rana(inlines, base).trim())
        }
        DocBlock::Paragraph(inlines) => inlines_to_rana(inlines, base),
        DocBlock::Hr => "<hr/>".to_string(),
        DocBlock::Pre(body) => format!("<pre>\n{}\n</pre>", body.trim_matches('\n')),
        DocBlock::Code { lang, body } => match lang {
            Some(l) if !l.is_empty() => format!("<code lang=\"{l}\">\n{body}\n</code>"),
            _ => format!("<code>\n{}\n</code>", body.trim_matches('\n')),
        },
        DocBlock::Quote(inner) => {
            let joined = to_rana(inner, base);
            joined
                .lines()
                .map(|l| if l.trim().is_empty() { ">".to_string() } else { format!("> {l}") })
                .collect::<Vec<_>>()
                .join("\n")
        }
        DocBlock::Table { head, rows } => {
            let cols = head
                .as_ref()
                .map(|h| h.len())
                .or_else(|| rows.first().map(|r| r.len()))
                .unwrap_or(0);
            if cols == 0 {
                return String::new();
            }
            let mut out = Vec::new();
            if let Some(h) = head {
                let cells: Vec<String> = h.iter().map(|c| inlines_to_rana(c, base).replace('|', "\\|")).collect();
                out.push(format!("| {} |", cells.join(" | ")));
                out.push(format!("|{}|", vec![" --- "; cols].join("|")));
            }
            for r in rows {
                let cells: Vec<String> = r.iter().map(|c| inlines_to_rana(c, base).replace('|', "\\|")).collect();
                out.push(format!("| {} |", cells.join(" | ")));
            }
            out.join("\n")
        }
        DocBlock::List(items) => {
            let mut depths: Vec<usize> = items.iter().map(|it| it.depth).collect();
            depths.sort_unstable();
            depths.dedup();
            let mut stack: Vec<char> = Vec::new();
            let mut out = Vec::new();
            for item in items {
                let lvl = depths.iter().position(|&x| x == item.depth).unwrap_or(0);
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
                out.push(format!("{prefix} {task}{}", inlines_to_rana(&item.inlines, base)));
            }
            out.join("\n")
        }
    }
}

fn inlines_to_rana(inlines: &[DocInline], base: Option<&Path>) -> String {
    let mut out = String::new();
    for i in inlines {
        out.push_str(&inline_to_rana(i, base));
    }
    out
}

fn inline_to_rana(inline: &DocInline, base: Option<&Path>) -> String {
    match inline {
        DocInline::Text(t) => t.clone(),
        DocInline::Bold(kids) => format!("**{}**", inlines_to_rana(kids, base).trim()),
        DocInline::Italic(kids) => format!("_{}_", inlines_to_rana(kids, base).trim()),
        DocInline::Underline(kids) => format!("__{}__", inlines_to_rana(kids, base).trim()),
        DocInline::Strike(kids) => format!("~{}~", inlines_to_rana(kids, base).trim()),
        DocInline::Sub(kids) => format!("<sub>{}</sub>", inlines_to_rana(kids, base)),
        DocInline::Sup(kids) => format!("<sup>{}</sup>", inlines_to_rana(kids, base)),
        DocInline::Code(t) => format!("`{t}`"),
        DocInline::Break => "<br/>".to_string(),
        DocInline::Link { dest, label } => {
            if scheme_ok(dest, &["http://", "https://", "mailto:"]) {
                let target = dest.replace('"', "&quot;");
                match label {
                    Some(l) if !l.is_empty() => {
                        let txt = inlines_to_rana(l, base);
                        if txt.trim().is_empty() {
                            format!("<link to=\"{target}\"/>")
                        } else {
                            format!("<link to=\"{target}\">{txt}</link>")
                        }
                    }
                    _ => format!("<link to=\"{target}\"/>"),
                }
            } else {
                label.as_ref().map(|l| inlines_to_rana(l, base)).unwrap_or_else(|| dest.clone())
            }
        }
        DocInline::NoteLink { target, label } => match label {
            Some(l) if !l.is_empty() => {
                let txt = inlines_to_rana(l, base);
                if txt == *target {
                    format!("[[{target}]]")
                } else {
                    format!("[[{txt}|{target}]]")
                }
            }
            _ => format!("[[{target}]]"),
        },
        DocInline::Image { src, alt } => {
            if scheme_ok(src, &["http://", "https://"]) {
                format!("<image src=\"{}\"/>", src.replace('"', "&quot;"))
            } else if let Some(full) = resolve_disk_image(src, base) {
                format!("<image path=\"{}\"/>", full.replace('"', "&quot;"))
            } else if alt.is_empty() {
                src.clone()
            } else {
                alt.clone()
            }
        }
        DocInline::Math { tex, block } => {
            if *block {
                format!("\n\n<math block>\n{}\n</math>\n\n", tex.trim())
            } else {
                format!("<math>{}</math>", tex.trim())
            }
        }
    }
}

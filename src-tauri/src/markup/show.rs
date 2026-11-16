//! `<view note="X" field="f"/>`: a field or property of a note, shown read-only.
//! The note defaults to the one in scope and the field to its content. Text that
//! is markup (a field, or the content of a note) is read as markup and resolved
//! with that note as the scope, so inputs and inclusions in it belong to it.

use super::bind::canonical;
use super::block::is_block;
use super::format;
use super::inline::inline;
use super::passes::{resolve, Vault};
use super::{parse_full, Ctx};
use crate::content_type;
use crate::node::Node;
use jiff::Timestamp;

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// Markup that flows in a paragraph: no blocks, just the formats and inline tags.
pub(super) fn inline_fragment(src: &str) -> Vec<Node> {
    let mut ctx = Ctx { full: src, global_inline: None, errors: Vec::new(), links: Vec::new(), scripts: Vec::new(), tasks: Vec::new(), imports: Vec::new(), tables: Vec::new(), drafts: Vec::new() };
    let mut nodes = inline(src.trim(), src.len() - src.trim_start().len(), &mut ctx, 0, false);
    for e in &ctx.errors {
        let msg = format!("line {}: {}", e.line, e.msg);
        nodes.push(Node::el_attrs("span", vec![("class", "error".into())], vec![Node::text(msg)]));
    }
    nodes
}

fn problem(block: bool, msg: String) -> Node {
    let (tag, class) = (if block { "div" } else { "span" }, "error");
    Node::el_attrs(tag, vec![("class", class.into())], vec![Node::text(msg)])
}

pub(super) fn show(attrs: &[(String, String)], vault: &dyn Vault, scope: Option<&str>, stack: &mut Vec<String>) -> Node {
    let block = attr(attrs, "block") == Some("1");
    let id = match attr(attrs, "note") {
        Some(title) => match vault.load(title) {
            Some(loaded) => loaded.id,
            None => {
                let msg = format!("no note titled \"{title}\" yet");
                return Node::el_attrs(if block { "div" } else { "span" }, vec![("class", "missing".into()), ("style", "font-style: italic".into())], vec![Node::text(msg)]);
            }
        },
        None => match scope {
            Some(id) => id.to_string(),
            None => return Node::Fragment(vec![]),
        },
    };
    let Ok(prop) = canonical(attr(attrs, "field").unwrap_or("content")) else {
        return Node::Fragment(vec![]);
    };
    // what is being shown, so a note that shows itself, in any loop, stops
    let key = format!("view:{id}:{prop}");
    if stack.contains(&key) || stack.len() >= 8 {
        return problem(block, format!("showing {prop} loops or nests too deeply"));
    }
    let Some(text) = vault.value(&id, &prop).filter(|t| !t.is_empty()) else {
        return Node::Fragment(vec![]);
    };

    let digits = attr(attrs, "digits").and_then(|d| d.trim().parse::<usize>().ok());
    let category = format::category_of(&prop, &text);
    let default = format::default_for(category, &prop);
    let mut problem = None;
    let fmt = match attr(attrs, "format").map(str::trim) {
        None => default,
        Some(f) if format::allowed(category).contains(&f) => f,
        Some(f) => {
            problem = Some(format!(
                "`{f}` does not fit {}: this holds {}, so use {}",
                prop.strip_prefix("fields.").unwrap_or(&prop),
                category.named(),
                format::allowed(category).join(", ")
            ));
            default
        }
    };

    let mut tree = match fmt {
        "markup" => match (prop.as_str(), block) {
            ("content", true) => {
                let mut tree = content_type::tree_with_inline(
                    &text,
                    &vault.value(&id, "content_type").unwrap_or_default(),
                    &vault.global_scripts().inline_tags,
                );
                // its boxes are that note's: ticking one changes that note
                super::passes::own_tasks(&mut tree, &id);
                tree
            }
            ("content", false) => match vault.value(&id, "content_type").as_deref() {
                Some(t) if !content_type::is_markup(t) => Node::text(text),
                _ => Node::Fragment(inline_fragment(&text)),
            },
            (_, true) => {
                let mut tree = parse_full(&text).tree;
                super::passes::disable_tasks(&mut tree);
                tree
            }
            (_, false) => Node::Fragment(inline_fragment(&text)),
        },
        "code" => {
            let code = Node::el("code", vec![Node::text(text)]);
            if block {
                Node::el("pre", vec![code])
            } else {
                code
            }
        }
        // as typed: every space and line break kept
        "plain" if block => Node::el_attrs("div", vec![("style", "white-space: pre-wrap".into())], vec![Node::text(text)]),
        other => {
            let shown = format::text_of(other, &prop, &text, digits, Timestamp::now()).unwrap_or(text);
            Node::text(shown)
        }
    };
    if let Some(msg) = problem {
        let note = Node::el_attrs("span", vec![("class", "error".into())], vec![Node::text(msg)]);
        tree = Node::Fragment(vec![tree, note]);
    }
    if block && !is_block(&tree) {
        tree = Node::el("p", vec![tree]);
    }
    stack.push(key);
    resolve(&mut tree, vault, Some(&id), stack);
    stack.pop();
    tree
}

/// A field of a note as `<view field="...">` shows it by default, for a table cell. A
/// missing field gives nothing.
pub fn cell(vault: &dyn Vault, note_id: &str, key: &str) -> Node {
    let attrs = vec![("field".to_string(), key.to_string())];
    show(&attrs, vault, Some(note_id), &mut Vec::new())
}

/// A note's `content` as `<view note="..." block/>` shows it in place: its own scope,
/// its own scripts and tags, and its own task boxes stamped with `note_id`.
pub fn view_content_block(vault: &dyn Vault, note_id: &str, stack: &mut Vec<String>) -> Node {
    let attrs = vec![("field".to_string(), "content".to_string()), ("block".to_string(), "1".to_string())];
    show(&attrs, vault, Some(note_id), stack)
}

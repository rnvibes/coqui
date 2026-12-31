//! Coqui's side of the note markup. The language (text in, a node tree out, and what a link is) is the `rana` crate;
//! here are what Coqui decides about a parse (the address a file on disk is served from, the custom tags its
//! scripts made inline) and the passes that need the vault: resolving links and transclusions, running scripts,
//! bound inputs, sheets, citations, interstitial logs and views of notes.

use rana::markup::{block, format};
pub use rana::markup::{align_table, expand_path, image_path_at, is_external, tag_name_problem, LinkRef, Options, Parsed};

mod bind;
pub mod chart;
mod interstitial_log;
mod literal;
mod live;
pub mod note_index;
mod passes;
pub(crate) mod problem;
mod sheet;
mod show;
mod ui;
#[cfg(test)]
mod tests;

pub(crate) use literal::{build as literal, flows as literal_flows};
#[cfg(test)]
pub use interstitial_log::is_time_key;
pub(crate) use interstitial_log::accepts_input as interstitial_log_accepts_input;
pub(crate) use show::built_in;
pub use show::{cell, root_stack, view_content_block};
pub use live::{live_parts, LivePart};
pub use sheet::column_key;
pub(crate) use passes::script_sources;
pub(crate) use ui::build_from_scheme;
pub use passes::{mark_links, resolve, Edge, Loaded, NoVault, Vault};

use crate::node::Node;
use std::collections::HashSet;

/// How Coqui parses: a file on disk is served by the `media` scheme, and `inline` are the custom tags its scripts
/// defined as inline.
fn options(inline: Option<&HashSet<String>>) -> Options<'_> {
    Options { inline_tags: inline, file_url: crate::media::file_url }
}

// ---------------------------------------------------------------- entry points

pub fn parse_full_with_inline(src: &str, global_inline: &HashSet<String>) -> Parsed {
    rana::markup::parse_full_with(src, &options(Some(global_inline)))
}

pub fn parse_full(src: &str) -> Parsed {
    rana::markup::parse_full_with(src, &options(None))
}

/// Where the block still being written at the end of `src` begins (see `rana::markup::open_block_with`), counted as the
/// editor counts, in UTF-16 code units: the editor shows what is before it as a page and the rest as text.
pub fn open_block(src: &str, global_inline: &HashSet<String>) -> usize {
    let at = rana::markup::open_block_with(src, &options(Some(global_inline)));
    src[..at].encode_utf16().count()
}

/// The page, with any errors listed above it, knowing which global custom tags are inline.
pub fn parse_with_inline(src: &str, global_inline: &HashSet<String>) -> Node {
    rana::markup::parse_with(src, &options(Some(global_inline)))
}

/// The page, with any errors listed above it.
#[cfg(test)]
pub fn parse(src: &str) -> Node {
    rana::markup::parse_with(src, &options(None))
}

/// `node` as note text. An error says why the page cannot be written as a note.
pub fn print(node: &Node) -> Result<String, String> {
    rana::markup::print_with(node, &options(None))
}

/// Markup that flows in a paragraph: no blocks, just the formats and inline tags.
pub(crate) fn inline_fragment(src: &str) -> Vec<Node> {
    rana::markup::inline_fragment(src, &options(None))
}

/// The page of a template, which is read as the example it is and not as the note it makes: where it has `{name}` for the
/// app to fill in, that is an input, shown as a badge `input: {name}`. A mistake that is only that (a tag that wants a
/// day and was given `{date}`) is shown as the badge too, not as an error; its message is the badge's hover text. Which
/// names there are is worked out from the text each time the template is shown, and kept nowhere.
pub fn parse_template_with_inline(src: &str, global_inline: &HashSet<String>) -> Node {
    let p = parse_full_with_inline(src, global_inline);
    let names = crate::template::placeholders(src);
    if names.is_empty() {
        return parse_with_inline(src, global_inline);
    }
    let mut tree = p.tree;
    badge_inputs(&mut tree, &names);
    let mut out: Vec<Node> = p
        .errors
        .iter()
        .map(|e| match names.iter().find(|n| e.msg.contains(&format!("{{{n}}}"))) {
            Some(n) => Node::el_attrs(
                "div",
                vec![("class", "ui-template-input".into()), ("title", e.msg.clone())],
                vec![Node::text(format!("line {}: input: {{{n}}}", e.line))],
            ),
            None => Node::el_attrs("div", vec![("class", "error".into())], vec![Node::text(format!("line {}: {}", e.line, e.msg))]),
        })
        .collect();
    out.push(tree);
    Node::Fragment(out)
}

/// Replace each `{name}` of `names` in the text of `node` with a badge. Code is shown as written.
fn badge_inputs(node: &mut Node, names: &[String]) {
    match node {
        Node::Element { tag, children, .. } => {
            if tag != "code" && tag != "pre" {
                children.iter_mut().for_each(|c| badge_inputs(c, names));
            }
        }
        Node::Fragment(children) => children.iter_mut().for_each(|c| badge_inputs(c, names)),
        Node::Rana(r) => crate::tree::kids_mut(r).for_each(|c| badge_inputs(c, names)),
        Node::Text(s) => {
            if !names.iter().any(|n| s.contains(&format!("{{{n}}}"))) {
                return;
            }
            let mut parts: Vec<Node> = Vec::new();
            let mut rest = s.as_str();
            while let Some(open) = rest.find('{') {
                let after = &rest[open + 1..];
                let hit = after.find('}').filter(|&c| names.iter().any(|n| n == &after[..c]));
                match hit {
                    Some(close) => {
                        parts.push(Node::text(&rest[..open]));
                        parts.push(Node::el_attrs("span", vec![("class", "ui-template-input".into())], vec![Node::text(format!("input: {{{}}}", &after[..close]))]));
                        rest = &after[close + 1..];
                    }
                    None => {
                        parts.push(Node::text(&rest[..open + 1]));
                        rest = after;
                    }
                }
            }
            parts.push(Node::text(rest));
            *node = Node::Fragment(parts);
        }
    }
}

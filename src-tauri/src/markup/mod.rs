//! The note markup: text in, a node tree out. Also the one place that knows
//! what a link is, because links are tags and the parser finds them.
//!
//! Prose is small: `# headings`, `> quotes`, pipe tables, `**bold**`, `_italic_`,
//! `__underline__`, `~strike~`, `` `code` ``, `--` and `...`. Everything else is
//! a tag, `<name attr="x">body</name>`. A tag that has a built-in view (`link`,
//! `image`, `code`, `script`, `transclude`) renders as that view. Any other tag
//! is stripped and its body kept, so a missing view never breaks a note.
//!
//! Tags are lexical scopes: a format opened outside a tag cannot close inside
//! it. Mistakes are collected as errors with a line number and never stop the
//! parse; the page still renders, with the errors shown above it.
//!
//! Every offset is a byte offset into the one source string, so a link's
//! `to="..."` value can be rewritten in place when a note is renamed.

use crate::node::Node;

const MAX_DEPTH: usize = 40;
/// Characters a backslash makes literal.
const ESC: &str = "\\*_~`<>#|-.+[&";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diag {
    pub line: usize,
    pub msg: String,
}

/// A link or transclusion: the byte span of its `to`/`note` value, and the value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkRef {
    pub start: usize,
    pub end: usize,
    pub target: String,
}

pub struct Parsed {
    pub tree: Node,
    pub errors: Vec<Diag>,
    pub links: Vec<LinkRef>,
    /// Where the body of each `<script>` is in the source, as byte ranges.
    pub scripts: Vec<std::ops::Range<usize>>,
    /// Each task item's `[ ]` or `[x]`, where it is in the source.
    pub tasks: Vec<TaskMark>,
    /// The byte offset of each `<image path="...">` tag in the source: an image that is a file on disk, which can be brought into the vault.
    pub imports: Vec<usize>,
    /// The lines of each table written at the top of the note, as byte ranges: where its pipes can be lined up.
    pub tables: Vec<std::ops::Range<usize>>,
    /// Each `<script draft>`, where it is in the source.
    pub drafts: Vec<Draft>,
}

/// A script that makes text for the note: where its opening tag is, where the closing tag ends, and whether it has been
/// baked already (`disabled`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub open: std::ops::Range<usize>,
    pub end: usize,
    pub disabled: bool,
}

/// The `path` of the `<image>` tag at `at`, and where the attribute `path="..."` is in the source. None unless
/// the parser finds an image of a path there now, so a position that went stale is refused.
pub fn image_path_at(src: &str, at: usize) -> Option<ImagePath> {
    if !parse_full(src).imports.contains(&at) {
        return None;
    }
    let tag = tag::open_tag(&src[at..])?;
    let attr = tag.attrs.iter().find(|a| a.name == "path")?;
    Some(ImagePath { path: attr.value.clone()?.trim().to_string(), attr: at + attr.nstart..at + attr.end })
}

pub struct ImagePath {
    pub path: String,
    /// The attribute `path="..."`, quotes included.
    pub attr: std::ops::Range<usize>,
}

/// A task marker in the source: the byte offset of its `[`, and whether it is ticked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskMark {
    pub at: usize,
    pub done: bool,
}

/// Targets that point outside the vault are not note links.
pub fn is_external(target: &str) -> bool {
    // a scheme is the same whatever its case (`HTTPS://` is `https://`), as the opener reads it too
    let head = target.get(..8).unwrap_or(target).to_ascii_lowercase();
    head.starts_with("http://") || head.starts_with("https://") || head.starts_with("mailto:")
}

struct Ctx<'a> {
    full: &'a str,
    global_inline: Option<&'a std::collections::HashSet<String>>,
    errors: Vec<Diag>,
    links: Vec<LinkRef>,
    scripts: Vec<std::ops::Range<usize>>,
    tasks: Vec<TaskMark>,
    imports: Vec<usize>,
    tables: Vec<std::ops::Range<usize>>,
    drafts: Vec<Draft>,
}

impl Ctx<'_> {
    fn err(&mut self, at: usize, msg: impl Into<String>) {
        let at = at.min(self.full.len());
        let line = self.full.as_bytes()[..at].iter().filter(|&&b| b == b'\n').count() + 1;
        self.errors.push(Diag { line, msg: msg.into() });
    }
}


mod align;
mod bind;
mod block;
mod entities;
mod interstitial_log;
mod format;
mod inline;
mod list;
mod passes;
mod print;
mod sheet;
mod show;
mod table;
mod tag;
mod ui;
mod views;

use block::blocks;
#[cfg(test)]
mod tests;

pub use align::align_table;
pub use interstitial_log::is_time_key;
pub(crate) use interstitial_log::accepts_input as interstitial_log_accepts_input;
pub use print::print;
pub use show::{cell, view_content_block};
pub use sheet::column_key;
pub(crate) use views::expand_path;
pub use tag::tag_name_problem;
pub(crate) use passes::script_sources;
pub(crate) use ui::build_from_scheme;
pub use passes::{mark_links, resolve, Edge, Loaded, NoVault, Vault};

// ---------------------------------------------------------------- entry points

pub fn parse_full_with_inline(src: &str, global_inline: &std::collections::HashSet<String>) -> Parsed {
    let mut ctx = Ctx {
        full: src,
        global_inline: (!global_inline.is_empty()).then_some(global_inline),
        errors: Vec::new(),
        links: Vec::new(),
        scripts: Vec::new(),
        tasks: Vec::new(),
        imports: Vec::new(),
        tables: Vec::new(),
        drafts: Vec::new(),
    };
    let page = blocks(src, 0, &mut ctx, 0);
    ctx.links.sort_by_key(|l| l.start);
    ctx.links.dedup();
    Parsed { tree: Node::Fragment(page), errors: ctx.errors, links: ctx.links, scripts: ctx.scripts, tasks: ctx.tasks, imports: ctx.imports, tables: ctx.tables, drafts: ctx.drafts }
}

pub fn parse_full(src: &str) -> Parsed {
    let empty = std::collections::HashSet::new();
    parse_full_with_inline(src, &empty)
}

/// The page, with any errors listed above it, knowing which global custom tags are inline.
pub fn parse_with_inline(src: &str, global_inline: &std::collections::HashSet<String>) -> Node {
    let p = parse_full_with_inline(src, global_inline);
    if p.errors.is_empty() {
        return p.tree;
    }
    let mut out: Vec<Node> = p
        .errors
        .iter()
        .map(|e| Node::el_attrs("div", vec![("class", "error".into())], vec![Node::text(format!("line {}: {}", e.line, e.msg))]))
        .collect();
    out.push(p.tree);
    Node::Fragment(out)
}

/// The page of a template, which is read as the example it is and not as the note it makes: where it has `{name}` for the
/// app to fill in, that is an input, shown as a badge `input: {name}`. A mistake that is only that (a tag that wants a
/// day and was given `{date}`) is shown as the badge too, not as an error; its message is the badge's hover text. Which
/// names there are is worked out from the text each time the template is shown, and kept nowhere.
pub fn parse_template_with_inline(src: &str, global_inline: &std::collections::HashSet<String>) -> Node {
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

/// The page, with any errors listed above it.
pub fn parse(src: &str) -> Node {
    let empty = std::collections::HashSet::new();
    parse_with_inline(src, &empty)
}

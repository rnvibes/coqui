//! The HTML constructors scripts build pages with: one function per allowed tag,
//! `(ul (li "a") (li "b"))`, and `(link "label" :to "Title")`. Each builds a Rust
//! node on the spot and checks its tag and attributes then, so a mistake is an
//! error at that call. The node writer (`node.rs`) is still the only code that
//! writes HTML.
//!
//! Arguments: a keyword followed by its value is an attribute (`:class "x"`; `#t`
//! is a bare attribute, `#f` leaves it out); anything else is content. Content
//! may be strings, numbers, nodes, or lists of these, so `(ul (map ...))` works.
//! Content that is not a node is text, and text is always escaped.

use std::cell::Cell;

use steel::rerrs::{ErrorKind, SteelErr};
use steel::rvals::{FromSteelVal, Result as SteelResult};
use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use steel::SteelVal;
use steel_derive::Steel;

use crate::node::{attr_ok, url_ok, Node, VOID};

/// A node a script holds. Opaque to Scheme: it can be passed around and put in
/// another node, nothing more.
#[derive(Clone, Debug, Steel)]
pub struct NodeVal(pub Node);

/// Form controls are made by `<input>` and its bindings, not by scripts, and
/// `select` is for queries.
const NOT_BUILT: &[&str] = &["input", "select", "option", "textarea", "label", "audio", "video"];

/// The most nodes one script may make, so a loop cannot fill memory.
const MAX_NODES: usize = 50_000;

thread_local! {
    static MADE: Cell<usize> = const { Cell::new(0) };
}

/// Start counting afresh for the next script.
pub fn reset_count() {
    MADE.with(|m| m.set(0));
}

fn fail<T>(msg: impl Into<String>) -> SteelResult<T> {
    Err(SteelErr::new(ErrorKind::Generic, msg.into()))
}

fn count(n: usize) -> SteelResult<()> {
    let made = MADE.with(|m| {
        m.set(m.get() + n);
        m.get()
    });
    if made > MAX_NODES {
        return fail(format!("this script made more than {MAX_NODES} nodes"));
    }
    Ok(())
}

/// Content from one argument: text, a node, or a list of these.
fn content(v: &SteelVal, out: &mut Vec<Node>) -> SteelResult<()> {
    match v {
        SteelVal::StringV(s) => out.push(Node::text(s.to_string())),
        SteelVal::IntV(i) => out.push(Node::text(i.to_string())),
        SteelVal::NumV(n) => out.push(Node::text(n.to_string())),
        SteelVal::Void => {}
        SteelVal::ListV(items) => {
            for item in items.iter() {
                content(item, out)?;
            }
        }
        SteelVal::BoolV(_) => return fail("a true/false value is not content; use (if x node) with an else"),
        other => match NodeVal::from_steelval(other) {
            Ok(NodeVal(node)) => out.push(node),
            Err(_) => return fail(format!("{other} cannot be put on a page; use a string, a number or a node")),
        },
    }
    Ok(())
}

/// Split the arguments into attributes (keyword, value) and content.
fn parts(args: &[SteelVal]) -> SteelResult<(Vec<(String, String)>, Vec<Node>)> {
    let (mut attrs, mut kids) = (Vec::new(), Vec::new());
    let mut i = 0;
    while i < args.len() {
        if let SteelVal::SymbolV(k) = &args[i] {
            if let Some(name) = k.strip_prefix("#:") {
                let Some(value) = args.get(i + 1) else {
                    return fail(format!(":{name} needs a value"));
                };
                let text = match value {
                    SteelVal::StringV(s) => s.to_string(),
                    SteelVal::IntV(n) => n.to_string(),
                    SteelVal::NumV(n) => n.to_string(),
                    SteelVal::BoolV(true) => String::new(),
                    SteelVal::BoolV(false) => {
                        i += 2;
                        continue;
                    }
                    other => return fail(format!(":{name} must be a string, a number or true/false, not {other}")),
                };
                attrs.push((name.to_string(), text));
                i += 2;
                continue;
            }
        }
        content(&args[i], &mut kids)?;
        i += 1;
    }
    Ok((attrs, kids))
}

fn element(tag: &str, args: &[SteelVal]) -> SteelResult<NodeVal> {
    let (attrs, kids) = parts(args)?;
    for (name, value) in &attrs {
        if !attr_ok(name) {
            return fail(format!("<{tag}> has no attribute `{name}`"));
        }
        if matches!(name.as_str(), "href" | "src") && !url_ok(value) {
            return fail(format!("`{value}` is not a web, mail or relative address"));
        }
    }
    if VOID.contains(&tag) && !kids.is_empty() {
        return fail(format!("<{tag}> holds nothing, so it takes no content"));
    }
    count(1 + kids.len())?;
    Ok(NodeVal(Node::Element { tag: tag.to_string(), attrs, children: kids }))
}

/// `(link "label" :to "Title")`: a note link, or a web link for an address. The label defaults to the target.
fn link(args: &[SteelVal]) -> SteelResult<NodeVal> {
    let (attrs, mut kids) = parts(args)?;
    let mut to = None;
    for (name, value) in attrs {
        match name.as_str() {
            "to" => to = Some(value),
            other => return fail(format!("(link) has no attribute `{other}`; it takes :to")),
        }
    }
    let Some(to) = to.filter(|t| !t.trim().is_empty()) else {
        return fail("(link) needs :to naming a note or a web address");
    };
    if kids.is_empty() {
        kids.push(Node::text(to.clone()));
    }
    count(1 + kids.len())?;
    let attr = if crate::markup::is_external(&to) { "href" } else { "data-target" };
    Ok(NodeVal(Node::Element { tag: "a".into(), attrs: vec![(attr.to_string(), to)], children: kids }))
}

type Constructor = fn(&[SteelVal]) -> SteelResult<SteelVal>;

/// One native function per tag. Steel takes a plain function here, which cannot
/// capture its tag, so each is written out by the macro.
macro_rules! constructors {
    ($($tag:literal),* $(,)?) => {
        &[$((
            $tag,
            {
                fn build(args: &[SteelVal]) -> SteelResult<SteelVal> {
                    use steel::rvals::IntoSteelVal;
                    element($tag, args)?.into_steelval()
                }
                build as Constructor
            },
        )),*]
    };
}

/// Every tag in `node::TAGS` that scripts may build, as the function that builds it.
const CONSTRUCTORS: &[(&str, Constructor)] = constructors![
    "h1", "h2", "h3", "h4", "h5", "h6", "p", "div", "span", "section", "article", "aside", "header", "footer", "main", "ul", "ol", "li", "table", "thead", "tbody", "tr",
    "th", "td", "a", "img", "strong", "em", "code", "pre", "blockquote", "sub", "sup", "small", "mark", "del", "ins", "br", "hr",
    "details", "summary", "figure", "figcaption",
];

fn link_value(args: &[SteelVal]) -> SteelResult<SteelVal> {
    use steel::rvals::IntoSteelVal;
    link(args)?.into_steelval()
}

/// The function that builds the element `tag`, if scripts can build it.
pub fn constructor(tag: &str) -> Option<SteelVal> {
    CONSTRUCTORS.iter().find(|(t, _)| *t == tag).map(|(_, f)| SteelVal::FuncV(*f))
}

/// Register every constructor, once, in the template engine.
pub fn register(engine: &mut Engine) {
    for (tag, f) in CONSTRUCTORS {
        engine.register_value(tag, SteelVal::FuncV(*f));
    }
    engine.register_value("link", SteelVal::FuncV(link_value));
    engine.register_fn("node?", |v: SteelVal| NodeVal::from_steelval(&v).is_ok());
}

/// A script's value as a page, if it is a node or a list holding nodes. Text and
/// numbers among the nodes come along as text.
pub fn as_node(v: &SteelVal) -> Option<Node> {
    fn walk(v: &SteelVal, has_node: &mut bool) -> Option<Node> {
        match v {
            SteelVal::StringV(s) => Some(Node::text(s.to_string())),
            SteelVal::IntV(i) => Some(Node::text(i.to_string())),
            SteelVal::NumV(n) => Some(Node::text(n.to_string())),
            SteelVal::ListV(items) => items.iter().map(|i| walk(i, has_node)).collect::<Option<Vec<_>>>().map(Node::Fragment),
            other => NodeVal::from_steelval(other).ok().map(|n| {
                *has_node = true;
                n.0
            }),
        }
    }
    let mut has_node = false;
    let node = walk(v, &mut has_node)?;
    has_node.then_some(node)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::TAGS;

    #[test]
    fn every_allowed_tag_has_a_constructor_except_the_form_controls() {
        for tag in TAGS {
            let built = CONSTRUCTORS.iter().any(|(t, _)| t == tag);
            assert_eq!(built, !NOT_BUILT.contains(tag), "{tag}");
        }
        assert!(CONSTRUCTORS.iter().all(|(t, _)| TAGS.contains(t)));
    }
}

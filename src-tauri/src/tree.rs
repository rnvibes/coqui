//! Walking a page where Rana keeps a construct of its own (`Node::Rana`) instead of HTML elements.
//!
//! A pass over the page goes inside such a node as it goes inside an element: these give what it holds.
//! Writing a page as HTML lowers it (see `rana::node::lower`), so only a pass that looks for the elements
//! a construct is drawn as (a task's `<li>` and box) has to know it is there.

use crate::node::{Node, Rana};

/// What a Rana node holds, in page order: a task's text, then the blocks nested under it.
pub fn kids(rana: &Rana) -> impl Iterator<Item = &Node> {
    let Rana::Task { content, children, .. } = rana;
    content.iter().chain(children)
}

pub fn kids_mut(rana: &mut Rana) -> impl Iterator<Item = &mut Node> {
    let Rana::Task { content, children, .. } = rana;
    content.iter_mut().chain(children.iter_mut())
}

/// The runs of nodes a Rana node holds, for a pass that changes a run as a whole: a task's text, and the blocks under it.
pub fn runs_mut(rana: &mut Rana) -> [&mut Vec<Node>; 2] {
    let Rana::Task { content, children, .. } = rana;
    [content, children]
}

//! Passes over a parsed page: resolving what depends on the vault (inclusions and
//! bound inputs), then link marking.

use crate::node::{Node, Rana, TaskOwner};
use crate::tree;

/// Mark each note link as a link when its note exists, or as missing when not.
pub fn mark_links(node: &mut Node, exists: &dyn Fn(&str) -> bool) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(children) => children.iter_mut().for_each(|c| mark_links(c, exists)),
        Node::Element { tag, attrs, children } => {
            if tag == "a" {
                if let Some(target) = attrs.iter().find(|(k, _)| k == "data-target").map(|(_, v)| v.clone()) {
                    if exists(&target) {
                        attrs.push(("href".into(), "#".into()));
                    } else {
                        // italic, so a promised note reads differently from a real one
                        // even with no stylesheet; clicking it starts that note
                        attrs.push(("class".into(), "missing".into()));
                        attrs.push(("style".into(), "font-style: italic".into()));
                        attrs.push(("title".into(), format!("no note titled \"{target}\" yet")));
                    }
                }
            }
            children.iter_mut().for_each(|c| mark_links(c, exists));
        }
        Node::Rana(r) => tree::kids_mut(r).for_each(|c| mark_links(c, exists)),
    }
}

/// A note as the parts of a page need to see it.
pub struct Loaded {
    pub id: String,
    pub content: String,
    pub content_type: String,
}

/// What a page can ask of the vault while it is resolved.
pub trait Vault {
    /// The note with this exact title.
    fn load(&self, title: &str) -> Option<Loaded>;
    /// A property of a note as text: `title`, `content`, `created`, `modified`, `id`, or `fields.NAME`.
    fn value(&self, note_id: &str, prop: &str) -> Option<String>;
    /// A script has run: the note links its page holds, which are edges of the page.
    fn script_ran(&self, _links: &[String]) {}
    /// The page kept for an included note, built from exactly this text since nothing in the vault
    /// changed. What building it read is counted as read by the page being built.
    fn kept_page(&self, _key: &str, _content: &str) -> Option<Node> {
        None
    }
    /// Keep the page built for an included note, with what building it read.
    fn keep_page(&self, _key: &str, _content: &str, _page: &Node, _reads: crate::deps::Deps) {}
    /// Run `build`, and say what the vault was asked for meanwhile (which still counts for the whole page).
    fn reads_of(&self, build: &mut dyn FnMut()) -> crate::deps::Deps {
        build();
        crate::deps::Deps::default()
    }
    /// The notes a query finds, in order. A vault with no notes finds none.
    fn select(&self, _query: &crate::query::Query) -> Result<Vec<crate::script::NoteData>, String> {
        Ok(vec![])
    }
    /// Whether code running now may know this note exists. The app's own prompt and pages see every note; code run for a
    /// narrower audience (see `audience::Restricted`) sees only the notes whose `coqui:permissions` names that audience.
    /// Every way a script learns of a note (its title, its links, its tags, a query) goes through this.
    fn visible(&self, _note_id: &str) -> bool {
        true
    }
    /// Whether a tag may be named. A tag is the title of a note, so to a narrow audience a tag shows only when that note
    /// is one it may see: otherwise "this tag is left out" would tell it that a hidden note by that name exists.
    fn tag_visible(&self, _tag: &str) -> bool {
        true
    }
    /// The notes a note links to (`back` false) or is linked from (`back` true), as links, computed links and all. A link
    /// to a note that does not exist is the title as written, with no id.
    fn edges(&self, _note_id: &str, _back: bool) -> Vec<Edge> {
        vec![]
    }
    /// The whole note, for scripts. The default knows the properties but no fields.
    fn note_data(&self, note_id: &str) -> Option<crate::script::NoteData> {
        let get = |p: &str| self.value(note_id, p).unwrap_or_default();
        self.value(note_id, "id")?;
        Some(crate::script::NoteData {
            id: get("id"),
            title: get("title"),
            content: get("content"),
            content_type: get("content_type"),
            created: get("created"),
            modified: get("modified"),
            tags: vec![],
            fields: vec![],
        })
    }
    /// Cached global script declarations (`coqui:global-script-decl` = true) for this vault.
    fn global_scripts(&self) -> std::sync::Arc<crate::script::GlobalScripts> {
        std::sync::Arc::default()
    }
    /// Whether a locked note is an image in a keyring, shown in its place from the address that serves it only while the
    /// keyring is unlocked.
    fn sealed_image(&self, _note_id: &str) -> bool {
        false
    }
    /// True when the vault was opened in safe mode: scripts do not run.
    fn safe_mode(&self) -> bool {
        false
    }
    /// Import image bytes fetched from an external source (e.g. Chromium CDP) into the vault as a regular image note,
    /// returning the note's title (e.g. `some.jpeg`). Read-only vaults refuse with an error.
    fn import_image(
        &self,
        _title_hint: &str,
        _mime_hint: Option<&str>,
        _source_url: &str,
        _page_url: Option<&str>,
        _bytes: &[u8],
    ) -> Result<String, String> {
        Err("this vault cannot import images here".to_string())
    }
}

/// One end of a link, as a script is told of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    /// The note it is, if there is one.
    pub id: Option<String>,
    pub title: String,
}

/// No vault open: nothing to include, and every value is empty.
pub struct NoVault;

impl Vault for NoVault {
    fn load(&self, _: &str) -> Option<Loaded> {
        None
    }
    fn value(&self, _: &str, _: &str) -> Option<String> {
        None
    }
}

/// The notes a built page links to: its note links, as written.
fn note_links(node: &Node, out: &mut Vec<String>) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(children) => children.iter().for_each(|c| note_links(c, out)),
        Node::Element { tag, attrs, children } => {
            if tag == "a" {
                if let Some((_, target)) = attrs.iter().find(|(k, _)| k == "data-target") {
                    out.push(target.clone());
                }
            }
            children.iter().for_each(|c| note_links(c, out));
        }
        Node::Rana(r) => tree::kids(r).for_each(|c| note_links(c, out)),
    }
}

thread_local! {
    /// How many inclusions have been refused for looping or nesting too deeply.
    static LOOPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn loops_count() -> usize {
    LOOPS.with(|n| n.get())
}

pub(super) fn record_loop() {
    LOOPS.with(|n| n.set(n.get() + 1));
}

/// Resolve the parts of a page that depend on the vault, in one walk that
/// carries the scope. `scope` is the note being resolved, which is what `note`
/// means to the inputs and views in it. A `<view>` is replaced by the content
/// or field of the note it names, resolved with that note as the scope. A note
/// that includes itself, directly or through a chain, or a missing target, shows
/// a placeholder card in that place instead; `stack` holds the active view keys,
/// starting with the note itself (`root_stack`).
///
/// The scripts of one note share an engine, so a definition is there for the scripts after it. When the walk is done, the tags those scripts defined with
/// `def-xml` are expanded, wherever they are used in the note, and any other tag the
/// note uses is stripped and its body kept.
pub fn resolve(node: &mut Node, vault: &dyn Vault, scope: Option<&str>, stack: &mut Vec<String>) {
    let mut session = crate::script::Session::new(vault, scope);
    if !vault.safe_mode() {
        require_first(node, &mut session, &mut Vec::new());
    }
    walk(node, vault, scope, stack, &mut session);
    expand_custom(node, &mut session, vault, scope, stack, &mut Vec::new());
    split_paragraphs(node);
    super::note_index::splice(node);
    merge_lists(node);
    super::ui::populate_toc(node);
    stamp_tasks(node, scope);
    stamp_imports(node, scope);
    super::problem::flag(node);
    scope_styles(node, scope, &session);
}

/// A note that wrote style rules gets a marker around its page, and the rules inside it: the rules
/// reach only what is inside the marker, and not another note's marker nested in it.
fn scope_styles(node: &mut Node, scope: Option<&str>, session: &crate::script::Session) {
    if session.styles().is_empty() {
        return;
    }
    let id = crate::node::scope_id(scope.unwrap_or("page"));
    let mut attrs = vec![("@scope".to_string(), id.clone())];
    attrs.extend(session.styles().iter().cloned());
    let rules = Node::Element { tag: crate::node::RULES.into(), attrs, children: vec![] };
    let page = std::mem::replace(node, Node::Fragment(vec![]));
    *node = Node::el_attrs("div", vec![("data-css", id)], vec![rules, page]);
}

/// A paragraph that came to hold a block (a script's list, a tag that made a `div`) cannot stay one: HTML
/// closes a `<p>` at a block, whatever wraps it. It is split where the block is, as the parser
/// would have done if it had known what the script or the tag would make.
fn split_paragraphs(node: &mut Node) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(children) => children.iter_mut().for_each(split_paragraphs),
        Node::Element { tag, children, .. } => {
            children.iter_mut().for_each(split_paragraphs);
            if tag == "p" && children.iter().any(super::block::is_block) {
                let kids = std::mem::take(children);
                *node = Node::Fragment(super::block::split_blocks(kids));
            }
        }
        Node::Rana(r) => tree::kids_mut(r).for_each(split_paragraphs),
    }
}

/// The mark on a viewed note's `<article>`, and on the list items it gives to a list beside it.
pub(super) const VIEW_NOTE: &str = "data-view-note";

/// Merge adjacent lists of the same kind across resolved views and scripts,
/// when the spliced result consists solely of list elements (`ul`/`ol`/`li`) of that kind.
/// Unwraps all `note-splice` markers. A viewed note's `<article>` that holds one list, beside a
/// list of the same kind, gives that list its items, each marked with the note it came from;
/// any other article stays, without the mark.
fn merge_lists(node: &mut Node) {
    fn flatten(node: Node, out: &mut Vec<Node>) {
        match node {
            Node::Fragment(kids) => kids.into_iter().for_each(|k| flatten(k, out)),
            other => out.push(other),
        }
    }

    fn blank(node: &Node) -> bool {
        matches!(node, Node::Text(t) if t.trim().is_empty())
    }

    fn can_merge_attrs(prev_tag: &str, prev_attrs: &[(String, String)], cur_attrs: &[(String, String)]) -> bool {
        if prev_tag == "ol" && cur_attrs.iter().any(|(k, _)| k == "start") {
            return false;
        }
        prev_attrs == cur_attrs
    }

    fn is_pure_list(nodes: &[Node], list_tag: &str, list_attrs: &[(String, String)]) -> bool {
        !nodes.is_empty()
            && nodes.iter().all(|n| match n {
                Node::Element { tag, attrs, .. } if tag == list_tag => can_merge_attrs(list_tag, list_attrs, attrs),
                Node::Element { tag, .. } if tag == "li" => true,
                // a task is a list item
                Node::Rana(_) => true,
                _ => false,
            })
    }

    fn append_list_items(target: &mut Vec<Node>, nodes: Vec<Node>) {
        for n in nodes {
            match n {
                Node::Element { tag, children, .. } if tag == "ul" || tag == "ol" => target.extend(children),
                other => target.push(other),
            }
        }
    }

    fn merge_children(children: Vec<Node>) -> Vec<Node> {
        let mut flat_top = Vec::new();
        for c in children {
            match c {
                Node::Fragment(kids) => kids.into_iter().for_each(|k| flat_top.push(k)),
                other => flat_top.push(other),
            }
        }
        let mut out: Vec<Node> = Vec::new();
        let mut prev_from_splice = false;
        let mut rest = flat_top.into_iter().peekable();
        while let Some(child) = rest.next() {
            match child {
                Node::Element { tag, mut attrs, children: kids } if tag == "article" && attrs.iter().any(|(k, _)| k == VIEW_NOTE) => {
                    let note = attrs.iter().find(|(k, _)| k == VIEW_NOTE).map(|(_, v)| v.clone()).unwrap_or_default();
                    attrs.retain(|(k, _)| k != VIEW_NOTE);
                    let mut inside = Vec::new();
                    kids.iter().cloned().for_each(|k| flatten(k, &mut inside));
                    inside.retain(|n| !blank(n));
                    if let [Node::Element { tag: lt, attrs: la, children: items }] = inside.as_slice() {
                        if lt == "ul" || lt == "ol" {
                            let stamped = || -> Vec<Node> {
                                items
                                    .iter()
                                    .cloned()
                                    // a task is drawn as its item here, to carry the mark; its box already says whose it is
                                    .map(|n| match n {
                                        Node::Rana(_) => crate::node::lower(n, &crate::node::Lower::Interactive),
                                        other => other,
                                    })
                                    .map(|n| match n {
                                        Node::Element { tag, mut attrs, children } if tag == "li" => {
                                            attrs.push((VIEW_NOTE.to_string(), note.clone()));
                                            Node::Element { tag, attrs, children }
                                        }
                                        other => other,
                                    })
                                    .collect()
                            };
                            // into the list before it
                            if let Some(Node::Element { tag: pt, attrs: pa, children: pc }) = out.last_mut() {
                                if pt == lt && can_merge_attrs(pt, pa, la) {
                                    pc.extend(stamped());
                                    prev_from_splice = true;
                                    continue;
                                }
                            }
                            // or the list after it into this one
                            let next_fits = matches!(rest.peek(), Some(Node::Element { tag: nt, attrs: na, .. }) if nt == lt && can_merge_attrs(lt, la, na));
                            if next_fits {
                                out.push(Node::Element { tag: lt.clone(), attrs: la.clone(), children: stamped() });
                                prev_from_splice = true;
                                continue;
                            }
                        }
                    }
                    out.push(Node::Element { tag, attrs, children: kids });
                    prev_from_splice = false;
                }
                Node::Element { tag, children: splice_kids, .. } if tag == "note-splice" => {
                    let mut spliced = Vec::new();
                    for k in splice_kids {
                        flatten(k, &mut spliced);
                    }
                    // the spaces between blocks are nothing; between words they are spaces
                    if spliced.iter().any(super::block::is_block) {
                        spliced.retain(|n| !blank(n));
                    }
                    if let Some(Node::Element { tag: lt, attrs: la, children: lc }) = out.last_mut() {
                        if (lt == "ul" || lt == "ol") && is_pure_list(&spliced, lt, la) {
                            append_list_items(lc, spliced);
                            prev_from_splice = true;
                            continue;
                        }
                    }
                    let single_list = spliced.len() == 1
                        && matches!(&spliced[0], Node::Element { tag, .. } if tag == "ul" || tag == "ol");
                    out.extend(spliced);
                    prev_from_splice = single_list;
                }
                Node::Element { tag, attrs, children } if (tag == "ul" || tag == "ol") && prev_from_splice => {
                    if let Some(Node::Element { tag: lt, attrs: la, children: lc }) = out.last_mut() {
                        if lt == &tag && can_merge_attrs(lt, la, &attrs) {
                            lc.extend(children);
                            prev_from_splice = false;
                            continue;
                        }
                    }
                    out.push(Node::Element { tag, attrs, children });
                    prev_from_splice = false;
                }
                other => {
                    out.push(other);
                    prev_from_splice = false;
                }
            }
        }
        out
    }

    match node {
        Node::Text(_) => {}
        Node::Fragment(children) => {
            children.iter_mut().for_each(merge_lists);
            let taken = std::mem::take(children);
            *children = merge_children(taken);
        }
        Node::Element { children, .. } => {
            children.iter_mut().for_each(merge_lists);
            let taken = std::mem::take(children);
            *children = merge_children(taken);
        }
        Node::Rana(r) => {
            for run in tree::runs_mut(r) {
                run.iter_mut().for_each(merge_lists);
                let taken = std::mem::take(run);
                *run = merge_children(taken);
            }
        }
    }
}

/// The source of every script in the note's own text (an included note's scripts are its own).
pub(crate) fn script_sources(node: &Node, out: &mut Vec<String>) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(children) => children.iter().for_each(|c| script_sources(c, out)),
        Node::Element { tag, attrs, children } => {
            if tag == "note-script" {
                out.extend(attrs.iter().find(|(k, _)| k == "source").map(|(_, v)| v.clone()));
            }
            children.iter().for_each(|c| script_sources(c, out));
        }
        Node::Rana(r) => tree::kids(r).for_each(|c| script_sources(c, out)),
    }
}

/// The task boxes of this note's own text say which note they belong to, so a click knows
/// what to change. A box that already says (from an included note) is left alone; without a
/// note in scope there is nothing to change, and the box is disabled.
fn stamp_tasks(node: &mut Node, note: Option<&str>) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(children) => children.iter_mut().for_each(|c| stamp_tasks(c, note)),
        Node::Element { children, .. } => children.iter_mut().for_each(|c| stamp_tasks(c, note)),
        Node::Rana(r) => {
            let Rana::Task { at, owner, editable, .. } = &mut **r;
            if at.is_some() && *editable && owner.is_none() {
                match note {
                    Some(id) => *owner = Some(TaskOwner { note: id.to_string(), field: None }),
                    None => *editable = false,
                }
            }
            tree::kids_mut(r).for_each(|c| stamp_tasks(c, note));
        }
    }
}

/// The images of files on disk in this note's own text say which note they are written in, so a click on
/// the button to bring one into the vault knows what to change. An image that already says (from an included
/// note) is left alone; without a note in scope there is nothing to change, and it gets no button.
fn stamp_imports(node: &mut Node, note: Option<&str>) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(children) => children.iter_mut().for_each(|c| stamp_imports(c, note)),
        Node::Element { tag, attrs, children } => {
            if tag == "img" && attrs.iter().any(|(k, _)| k == "data-import-at") && !attrs.iter().any(|(k, _)| k == "data-import-note") {
                match note {
                    Some(id) => attrs.push(("data-import-note".into(), id.to_string())),
                    None => attrs.retain(|(k, _)| k != "data-import-at"),
                }
            }
            children.iter_mut().for_each(|c| stamp_imports(c, note));
        }
        Node::Rana(r) => tree::kids_mut(r).for_each(|c| stamp_imports(c, note)),
    }
}

/// Task boxes in text that is not a note's own content (a field, shown elsewhere) have no
/// place in a note's text to change: they are shown, and cannot be ticked.
pub(super) fn disable_tasks(node: &mut Node) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(children) => children.iter_mut().for_each(disable_tasks),
        Node::Rana(r) => {
            let Rana::Task { at, editable, .. } = &mut **r;
            if at.is_some() {
                *editable = false;
            }
            tree::kids_mut(r).for_each(disable_tasks);
        }
        Node::Element { tag, attrs, children } => {
            // an image in a field is not in a note's text either
            if tag == "img" {
                attrs.retain(|(k, _)| k != "data-import-at" && k != "data-import-note");
            }
            children.iter_mut().for_each(disable_tasks);
        }
    }
}

/// Stamp the tasks of a note's content shown elsewhere with the note they belong to.
pub(super) fn own_tasks(node: &mut Node, note: &str) {
    stamp_tasks(node, Some(note));
}

fn error_node(msg: String) -> Node {
    Node::el_attrs("span", vec![("class", "error".into())], vec![Node::text(msg)])
}

/// A tag a note defines leaves its name as a class on the element it makes, for `def-css` to select.
fn add_class(node: &mut Node, class: &str) {
    let Node::Element { attrs, .. } = node else { return };
    match attrs.iter_mut().find(|(k, _)| k == "class") {
        Some((_, v)) => *v = format!("{class} {v}"),
        None => attrs.push(("class".into(), class.into())),
    }
}

/// Expand the tags a note's scripts defined, innermost first, then built-in UI primitives, and strip the rest.
fn expand_custom(
    node: &mut Node,
    session: &mut crate::script::Session,
    vault: &dyn Vault,
    scope: Option<&str>,
    stack: &mut Vec<String>,
    within: &mut Vec<String>,
) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(children) => children
            .iter_mut()
            .for_each(|c| expand_custom(c, session, vault, scope, stack, within)),
        Node::Rana(r) => tree::kids_mut(r).for_each(|c| expand_custom(c, session, vault, scope, stack, within)),
        Node::Element { tag, attrs, children } => {
            children
                .iter_mut()
                .for_each(|c| expand_custom(c, session, vault, scope, stack, within));
            if tag != "note-custom" {
                return;
            }
            let name = attrs.iter().find(|(k, _)| k == "tag").map(|(_, v)| v.clone()).unwrap_or_default();
            let has_flag = |f: &str| attrs.iter().any(|(k, v)| k == f && v == "1");
            let was_block = has_flag("block");
            let explicit_inline = has_flag("inline");
            let force_block = has_flag("force-block");
            let mut body = std::mem::take(children);
            let unwrap_single_p = |body: &mut Vec<Node>| {
                if let [Node::Fragment(kids)] = body.as_mut_slice() {
                    if kids.len() == 1 {
                        if let Node::Element { tag: ptag, children: pkids, .. } = &mut kids[0] {
                            if ptag == "p" {
                                *kids = std::mem::take(pkids);
                            }
                        }
                    }
                }
            };
            *node = if within.contains(&name) {
                error_node(format!("<{name}> is in what it shows itself"))
            } else if name == "note-index" {
                match super::note_index::expand(attrs, vault) {
                    Ok(list) => list,
                    Err(why) => error_node(format!("<note-index>: {why}")),
                }
            } else if session.defines(&name) {
                let tag_inline = !force_block && (explicit_inline || session.is_inline(&name));
                if tag_inline && was_block {
                    // `block.rs` parsed the body as blocks; unwrap a single `<p>` so an inline tag stays inline
                    unwrap_single_p(&mut body);
                }
                let mut given: Vec<(String, String)> =
                    attrs.iter().filter_map(|(k, v)| k.strip_prefix("x:").map(|n| (n.to_string(), v.clone()))).collect();
                if session.is_template(&name) {
                    // an attribute written bare (`<aox place/>`) is given, as "", which a boolean parameter reads as true
                    given.extend(attrs.iter().filter_map(|(k, _)| k.strip_prefix("flag:").map(|n| (n.to_string(), String::new()))));
                }
                match session.expand(&name, given, body) {
                    Ok(crate::script::Shown::Page(mut page)) => {
                        // what the tag shows may hold views, scripts and tags of its own
                        let mut links = Vec::new();
                        note_links(&page, &mut links);
                        vault.script_ran(&links);
                        walk(&mut page, vault, scope, stack, session);
                        within.push(name.clone());
                        expand_custom(&mut page, session, vault, scope, stack, within);
                        within.pop();
                        add_class(&mut page, &name);
                        let loose = matches!(&page, Node::Fragment(_)) && !super::block::is_block(&page);
                        if was_block && (tag_inline || loose) && !super::block::is_block(&page) {
                            Node::el("p", vec![page])
                        } else {
                            page
                        }
                    }
                    Ok(crate::script::Shown::Text(t)) => {
                        let t = Node::text(t);
                        if was_block && tag_inline { Node::el("p", vec![t]) } else { t }
                    }
                    Err(why) => error_node(format!("<{name}>: {why}")),
                }
            } else {
                let ui_inline = !force_block && (explicit_inline || super::ui::is_inline_ui_tag(&name));
                if ui_inline && was_block {
                    unwrap_single_p(&mut body);
                }
                if let Some(ui_node) = super::ui::expand(&name, attrs, &mut body, explicit_inline, vault, scope) {
                    if was_block && ui_inline && !super::block::is_block(&ui_node) {
                        Node::el("p", vec![ui_node])
                    } else {
                        ui_node
                    }
                } else if !explicit_inline && !was_block && !body.iter().all(super::block::is_block) {
                    Node::el("p", body)
                } else {
                    Node::Fragment(body)
                }
            };
        }
    }
}

/// A field's text as plain text, for an attribute: read as markup, with the marks and tags gone and the spaces made single.
pub(super) fn plain(text: &str) -> String {
    fn words(node: &Node, out: &mut String) {
        match node {
            Node::Text(t) => out.push_str(t),
            Node::Fragment(children) => children.iter().for_each(|c| words(c, out)),
            Node::Element { children, .. } => {
                children.iter().for_each(|c| words(c, out));
                out.push(' ');
            }
            Node::Rana(r) => {
                tree::kids(r).for_each(|c| words(c, out));
                out.push(' ');
            }
        }
    }
    let mut out = String::new();
    words(&super::parse_full(text).tree, &mut out);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `<image note="Title">`, or `(audio "Title")`: the image or sound kept in the vault as a note, shown from there. A
/// title that names no note, or a note that is not media, is an error in its place.
fn note_image(tag: &str, attrs: &[(String, String)], vault: &dyn Vault) -> Node {
    let key = if tag == "img" { "data-note-image" } else { "data-note-audio" };
    let title = attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str()).unwrap_or_default();
    let problem = |class: &str, msg: String| Node::el_attrs("span", vec![("class", class.to_string())], vec![Node::text(msg)]);
    match vault.load(title) {
        None => problem("missing", format!("no image note titled \"{title}\" yet")),
        // an image in a keyring: its caption is locked with it, so it is named by its title
        Some(l) if tag == "img" && l.content_type == crate::content_type::ENCRYPTED && vault.sealed_image(&l.id) => {
            // `data-locked-note`: the page puts the box to unlock its keyring in its place while the keyring is locked
            let mut out: Vec<(String, String)> = vec![("src".into(), crate::media::sealed_url(&l.id)), ("data-note-id".into(), l.id.clone()), ("data-locked-note".into(), l.id.clone())];
            for (k, v) in attrs.iter().filter(|(k, _)| k != key) {
                out.push((k.clone(), if k == "alt" && v.is_empty() { title.to_string() } else { v.clone() }));
            }
            Node::Element { tag: tag.into(), attrs: out, children: vec![] }
        }
        Some(l) if !crate::content_type::is_media(&l.content_type) => {
            let what = if tag == "img" { "an image" } else { "a sound" };
            problem("error", format!("\"{title}\" is a note, not {what}"))
        }
        Some(l) => {
            // what the image note says of itself: its `caption` is the alt text, or its title when it has none (and
            // the tooltip when there is one); its `description` is the aria-label. An alt written on the tag itself is the more specific, and is kept.
            let field = |name: &str| vault.value(&l.id, &format!("fields.{name}")).map(|t| plain(&t)).filter(|t| !t.is_empty());
            let mut out: Vec<(String, String)> = vec![("src".into(), crate::media::note_url(&l.id)), ("data-note-id".into(), l.id.clone())];
            for (k, v) in attrs.iter().filter(|(k, _)| k != key) {
                if k == "alt" && v.is_empty() {
                    out.push((k.clone(), field("caption").unwrap_or_else(|| title.to_string())));
                } else {
                    out.push((k.clone(), v.clone()));
                }
            }
            if let Some(description) = field("description") {
                out.push(("aria-label".into(), description));
            }
            // the caption is also what a hover shows, unless the tag says its own title
            if let (Some(caption), false) = (field("caption"), out.iter().any(|(k, _)| k == "title")) {
                out.push(("title".into(), caption));
            }
            Node::Element { tag: tag.into(), attrs: out, children: vec![] }
        }
    }
}

/// What a draft script shows: the text it makes, as it would be written in the note, with what is needed to keep it
/// (`data-bake-at` and the note) when there is text and a note to put it in; or why it made none.
fn draft_box(result: Result<crate::script::Shown, String>, at: &str, scope: Option<&str>) -> Node {
    use crate::script::Shown;
    let text = match result {
        Ok(Shown::Text(t)) => Ok(t),
        Ok(Shown::Page(page)) => super::print(&page),
        Err(why) => Err(why),
    };
    let mut attrs = vec![("class", "draft".to_string()), ("data-draft-at", at.to_string())];
    let inside = match text {
        Ok(t) if t.trim().is_empty() => Node::el_attrs("p", vec![("class", "draft-empty".to_string())], vec![Node::text("This draft script made nothing.")]),
        Ok(t) => {
            if let Some(note) = scope {
                attrs.push(("data-bake-at", at.to_string()));
                attrs.push(("data-bake-note", note.to_string()));
            }
            Node::el_attrs("pre", vec![("class", "draft-text".to_string())], vec![Node::text(t.trim_end_matches('\n'))])
        }
        Err(why) => Node::el_attrs("div", vec![("class", "error".to_string())], vec![Node::text(why)]),
    };
    Node::el_attrs("div", attrs, vec![inside])
}

/// The title in `(require "Title")`, when that is all the script is. A title made by an expression is not one.
pub(crate) fn required_title(source: &str) -> Option<String> {
    let rest = source.trim().strip_prefix("(require")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim_start().strip_prefix('"')?;
    let mut title = String::new();
    let mut chars = rest.char_indices();
    loop {
        match chars.next()? {
            (_, '\\') => title.push(chars.next()?.1),
            (i, '"') => return (rest[i + 1..].trim() == ")").then_some(title),
            (_, c) => title.push(c),
        }
    }
}

/// Run the note's `@(require "Title")`s before anything else, wherever they stand, so what they give is there for the
/// whole note: a tag above the line that requires it, and a call before it. Each leaves nothing on the page, or why it
/// failed. Two libraries may not give one tag: the second says so. `given` is each tag, and the title that gave it.
fn require_first(node: &mut Node, session: &mut crate::script::Session, given: &mut Vec<(String, String)>) {
    let Node::Element { tag, attrs, children } = node else {
        if let Node::Fragment(children) = node {
            children.iter_mut().for_each(|c| require_first(c, session, given));
        }
        return;
    };
    if tag != "note-script" {
        children.iter_mut().for_each(|c| require_first(c, session, given));
        return;
    }
    if attrs.iter().any(|(k, _)| k == "disabled" || k == "draft") || attrs.iter().all(|(k, v)| !(k == "inline" && v == "1")) {
        // only `@(...)`: a `<script>` runs its requires in its own place, as it always has
        return;
    }
    let source = attrs.iter().find(|(k, _)| k == "source").map(|(_, v)| v.clone()).unwrap_or_default();
    let Some(title) = required_title(&source) else { return };
    let failed = match session.eval(&source) {
        Err(why) => Some(why),
        Ok(_) => session
            .last_defined()
            .iter()
            .find_map(|t| given.iter().find(|(g, from)| g == t && *from != title).map(|(_, from)| format!("<{t}> is given by both \"{from}\" and \"{title}\"")))
            .or_else(|| {
                given.extend(session.last_defined().iter().map(|t| (t.clone(), title.clone())));
                None
            }),
    };
    *node = match failed {
        None => Node::Fragment(vec![]),
        Some(why) => Node::el_attrs("span", vec![("class", "error".to_string())], vec![Node::text(why)]),
    };
}

fn walk(node: &mut Node, vault: &dyn Vault, scope: Option<&str>, stack: &mut Vec<String>, session: &mut crate::script::Session) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(children) => children.iter_mut().for_each(|c| walk(c, vault, scope, stack, session)),
        Node::Rana(r) => tree::kids_mut(r).for_each(|c| walk(c, vault, scope, stack, session)),
        Node::Element { tag, attrs, children } => {
            if tag == "note-view" {
                // the body is the fallback: markup of the note in scope, shown when the view cannot show its target
                let fallback = std::mem::take(children);
                *node = match super::show::show(attrs, vault, scope, stack) {
                    Some(shown) => shown,
                    None if attrs.iter().any(|(k, _)| k == "missing") && !super::show::names_nothing(attrs, vault) => Node::Fragment(vec![]),
                    None => {
                        let mut fallback = Node::Fragment(fallback);
                        walk(&mut fallback, vault, scope, stack, session);
                        fallback
                    }
                };
                return;
            }
            if tag == "note-markup" {
                // `(render "text")`: the text read as markup of the note in scope, and shown
                if stack.len() >= 8 {
                    *node = error_node("rendering nests too deeply".to_string());
                    return;
                }
                let source = attrs.iter().find(|(k, _)| k == "source").map(|(_, v)| v.as_str()).unwrap_or_default();
                let mut tree = crate::content_type::tree_with_inline(source, crate::content_type::NOTE, &vault.global_scripts().inline_tags);
                stack.push("render".to_string());
                walk(&mut tree, vault, scope, stack, session);
                stack.pop();
                *node = tree;
                return;
            }
            if (tag == "img" && attrs.iter().any(|(k, _)| k == "data-note-image"))
                || (tag == "audio" && attrs.iter().any(|(k, _)| k == "data-note-audio"))
            {
                *node = note_image(&tag.clone(), attrs, vault);
                return;
            }
            if tag == "note-script" {
                // a script that has been baked, or in safe mode, does not run
                if vault.safe_mode() || attrs.iter().any(|(k, _)| k == "disabled") {
                    *node = Node::Fragment(vec![]);
                    return;
                }
                // the source is never shown: only what the script gives, or why it failed
                let source = attrs.iter().find(|(k, _)| k == "source").map(|(_, v)| v.as_str()).unwrap_or_default();
                let result = session.eval(source);
                if attrs.iter().any(|(k, _)| k == "draft") {
                    let at = attrs.iter().find(|(k, _)| k == "data-draft-at").map(|(_, v)| v.clone()).unwrap_or_default();
                    vault.script_ran(&[]);
                    *node = draft_box(result, &at, scope);
                    return;
                }
                let mut links = Vec::new();
                if let Ok(crate::script::Shown::Page(page)) = &result {
                    note_links(page, &mut links);
                }
                vault.script_ran(&links);
                // what the result is wrapped in, if anything: a page stands as it is, and text or an error
                // gets the element for its layout, a block or a span
                let inline = attrs.iter().any(|(k, v)| k == "inline" && v == "1");
                let result_class = |class: &str| vec![("class", class.to_string())];
                *node = match result {
                    Ok(crate::script::Shown::Page(mut page)) => {
                        // what the script made may hold views and markup to render, which are shown here
                        walk(&mut page, vault, scope, stack, session);
                        Node::el("note-splice", vec![page])
                    }
                    Ok(crate::script::Shown::Text(value)) if value.is_empty() => Node::Fragment(vec![]),
                    Ok(crate::script::Shown::Text(value)) if inline => Node::el_attrs("span", result_class("result"), vec![Node::text(value)]),
                    Ok(crate::script::Shown::Text(value)) => Node::el_attrs("pre", result_class("result"), vec![Node::text(value)]),
                    Err(why) if inline => Node::el_attrs("span", result_class("error"), vec![Node::text(why)]),
                    Err(why) => Node::el_attrs("div", result_class("error"), vec![Node::text(why)]),
                };
                return;
            }
            if tag == "table" && attrs.iter().any(|(k, _)| k == "data-sheet") {
                super::sheet::evaluate(node, session);
                return;
            }
            if tag == "note-interstitial-log" {
                let options = super::interstitial_log::Options::from_attrs(attrs);
                *node = super::interstitial_log::build(vault, scope, stack, &options, &jiff::Zoned::now());
                return;
            }
            if tag == "note-calendar" {
                *node = crate::calendar::build_in_walk(vault, scope, stack);
                return;
            }
            if tag == "note-input" {
                *node = super::bind::control(attrs, scope, vault);
                return;
            }
            children.iter_mut().for_each(|c| walk(c, vault, scope, stack, session));
        }
    }
}

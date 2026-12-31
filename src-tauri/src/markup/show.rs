//! `<view note="X" field="f"/>`: a field or property of a note, shown read-only.
//! The note defaults to the one in scope and the field to its content. Text that
//! is markup (a field, or the content of a note) is read as markup and resolved
//! with that note as the scope, so inputs and inclusions in it belong to it.

use super::bind::canonical;
use super::block::is_block;
use super::format;
use super::passes::{resolve, Vault};
use super::{inline_fragment, parse_full};
use crate::content_type;
use crate::node::Node;
use jiff::Timestamp;

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

fn problem(block: bool, msg: String) -> Node {
    let (tag, class) = (if block { "div" } else { "span" }, "error");
    Node::el_attrs(tag, vec![("class", class.into())], vec![Node::text(msg)])
}

/// Initial inclusion stack for resolving a note's own page, so any `<view>`
/// that includes the note itself (directly or through a chain) is caught.
pub fn root_stack(note_id: Option<&str>) -> Vec<String> {
    note_id.map(|id| format!("view:{id}:content")).into_iter().collect()
}

/// A view of a note's content: its own page, set apart as a note of its own. It says which note it
/// is, so the list pass can merge a list-only article into the list beside it; that pass takes the
/// mark off the article itself.
fn article(note_id: &str, page: Node) -> Node {
    Node::el_attrs("article", vec![(super::passes::VIEW_NOTE, note_id.to_string())], vec![page])
}

/// What a view gives the note it shows, as `{{Note|name=value}}` writes it.
fn params(attrs: &[(String, String)]) -> crate::script::Params {
    attrs.iter().filter_map(|(k, v)| Some((k.strip_prefix(rana::markup::views::PARAM)?.to_string(), v.clone()))).collect()
}

/// Whether a `{{Note}}` names a note that is not there, so that its name shows.
pub(super) fn names_nothing(attrs: &[(String, String)], vault: &dyn Vault) -> bool {
    attr(attrs, "note").is_some_and(|n| vault.load(n).is_none())
}

/// What a `<view>` shows, or `None` when it cannot show it: the note or the field is
/// missing, or the view includes itself. The caller then shows the view's fallback.
/// A view of a note's content is an `<article>`; a field's value that is not blocks is a
/// `<data>` whose `value` is the value as stored.
pub(super) fn show(attrs: &[(String, String)], vault: &dyn Vault, scope: Option<&str>, stack: &mut Vec<String>) -> Option<Node> {
    let params = params(attrs);
    // a page is kept for what it was given
    let given = if params.is_empty() { String::new() } else { format!("{params:?}") };
    crate::script::with_params(params, || show_given(attrs, &given, vault, scope, stack))
}

/// What every note has besides its text and dates, as its value and as it is shown: its type (`text/vnd.coqui`, shown as
/// `Rana`) and its tags. `None` when `field` is neither; blank when the note has none.
pub(crate) fn built_in(field: &str, note_id: &str, vault: &dyn Vault) -> Option<(String, String)> {
    match field.trim() {
        "type" | "content-type" => {
            let mime = vault.value(note_id, "content_type").unwrap_or_default();
            let name = content_type::label(&mime).to_string();
            Some((mime, name))
        }
        "tags" => {
            let tags = vault.note_data(note_id).map(|n| n.tags).unwrap_or_default();
            let tags = tags.into_iter().filter(|t| vault.tag_visible(t)).collect::<Vec<_>>().join(", ");
            Some((tags.clone(), tags))
        }
        _ => None,
    }
}

fn show_given(attrs: &[(String, String)], given: &str, vault: &dyn Vault, scope: Option<&str>, stack: &mut Vec<String>) -> Option<Node> {
    let block = attr(attrs, "block") == Some("1");
    let (id, loaded_content) = match attr(attrs, "note") {
        Some(title) => {
            let loaded = vault.load(title)?;
            (loaded.id, Some((loaded.content, loaded.content_type)))
        }
        None => (scope?.to_string(), None),
    };
    let field = attr(attrs, "field").unwrap_or("content").trim();
    if let Some((value, shown)) = built_in(field, &id, vault) {
        if shown.is_empty() {
            return None;
        }
        let shown = Node::el_attrs("data", vec![("value", value)], vec![Node::text(shown)]);
        return Some(match attr(attrs, "format").map(str::trim).filter(|f| *f != "plain") {
            None => shown,
            Some(f) => Node::Fragment(vec![shown, problem(false, format!("`{f}` does not fit {field}: it is always shown plain"))]),
        });
    }
    let prop = canonical(field).ok()?;
    let (text, loaded_ct) = if prop == "content" {
        match loaded_content {
            Some((content, ct)) => (Some(content), Some(ct)),
            None => (vault.value(&id, "content"), None),
        }
    } else {
        (vault.value(&id, &prop), None)
    };
    if loaded_ct.as_deref() == Some(content_type::ENCRYPTED) {
        return Some(crate::locked::stand_in());
    }
    let text = text.filter(|t| !t.is_empty())?;

    let digits = attr(attrs, "digits").and_then(|d| d.trim().parse::<usize>().ok());
    let category = format::category_of(&prop, &text);
    let default = format::default_for(category, &prop);
    let mut problem_msg = None;
    let fmt = match attr(attrs, "format").map(str::trim) {
        None => default,
        Some(f) if format::allowed(category).contains(&f) => f,
        Some(f) => {
            problem_msg = Some(format!(
                "`{f}` does not fit {}: this holds {}, so use {}",
                prop.strip_prefix("fields.").unwrap_or(&prop),
                category.named(),
                format::allowed(category).join(", ")
            ));
            default
        }
    };

    // what is being shown, so a note that shows itself as markup, in any loop, stops
    let key = format!("view:{id}:{prop}");
    if fmt == "markup" {
        if stack.contains(&key) {
            // what is shown depends on where it was included from, so the page is not kept
            super::passes::record_loop();
            return None;
        }
        if stack.len() >= 8 {
            super::passes::record_loop();
            return Some(problem(block, format!("showing {prop} nests too deeply")));
        }
    }

    // Full-note content view in block mode: reuse the page cache
    if prop == "content" && block && fmt == "markup" && problem_msg.is_none() {
        let kept = format!("{id}{given}");
        if let Some(page) = vault.kept_page(&kept, &text) {
            return Some(article(&id, page));
        }
        let ct = loaded_ct.or_else(|| vault.value(&id, "content_type")).unwrap_or_default();
        let mut tree = content_type::tree_with_inline(
            &text,
            &ct,
            &vault.global_scripts().inline_tags,
        );
        stack.push(key);
        let loops_before = super::passes::loops_count();
        let reads = vault.reads_of(&mut || resolve(&mut tree, vault, Some(&id), stack));
        stack.pop();
        // a page with a loop/depth error in it depends on where it was included from: not kept
        if super::passes::loops_count() == loops_before {
            vault.keep_page(&kept, &text, &tree, reads);
        }
        return Some(article(&id, tree));
    }

    let raw = text.clone();
    let mut tree = match fmt {
        "markup" => match (prop.as_str(), block) {
            ("content", true) => {
                let ct = loaded_ct.or_else(|| vault.value(&id, "content_type")).unwrap_or_default();
                let mut tree = content_type::tree_with_inline(
                    &text,
                    &ct,
                    &vault.global_scripts().inline_tags,
                );
                // its boxes are that note's: ticking one changes that note
                super::passes::own_tasks(&mut tree, &id);
                tree
            }
            ("content", false) => {
                let ct = loaded_ct.or_else(|| vault.value(&id, "content_type"));
                match ct.as_deref() {
                    Some(t) if !content_type::is_markup(t) => Node::text(text),
                    _ => Node::Fragment(inline_fragment(&text)),
                }
            }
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
    stack.push(key);
    resolve(&mut tree, vault, Some(&id), stack);
    stack.pop();
    tree = if prop == "content" && block {
        article(&id, tree)
    } else if prop != "content" && !is_block(&tree) {
        Node::el_attrs("data", vec![("value", raw)], vec![tree])
    } else {
        tree
    };
    if let Some(msg) = problem_msg {
        let note = Node::el_attrs("span", vec![("class", "error".into())], vec![Node::text(msg)]);
        tree = Node::Fragment(vec![tree, note]);
    }
    Some(tree)
}

/// A field of a note as `<view field="...">` shows it by default, for a table cell. A
/// missing field gives nothing.
pub fn cell(vault: &dyn Vault, note_id: &str, key: &str) -> Node {
    let attrs = vec![("field".to_string(), key.to_string())];
    show(&attrs, vault, Some(note_id), &mut Vec::new()).unwrap_or(Node::Fragment(vec![]))
}

/// A note's `content` as `<view note="..."/>` shows it in place: its own scope,
/// its own scripts and tags, and its own task boxes stamped with `note_id`.
pub fn view_content_block(vault: &dyn Vault, note_id: &str, stack: &mut Vec<String>) -> Node {
    let attrs = vec![("field".to_string(), "content".to_string()), ("block".to_string(), "1".to_string())];
    match show(&attrs, vault, Some(note_id), stack) {
        Some(Node::Element { tag, children, .. }) if tag == "article" => Node::Fragment(children),
        Some(other) => other,
        None => Node::Fragment(vec![]),
    }
}

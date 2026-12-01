//! `<note-index .../>`: the notes a query finds, as a list of links, so a table of contents can fill a branch by
//! itself. What it finds is said by attributes, all of which must hold:
//!
//! - `tags="[[Safe Energy]] Microwaves"`: has every tag (with `any`, one of them). Tags are separated by spaces, and
//!   `[[...]]` holds one with spaces in it, as TiddlyWiki writes a list of titles.
//! - `untagged`: has no tags. `type="markdown"`: has this type, by the name the editor gives it (`image` is every image).
//! - `field="status" value="reading"`: a field holds this value.
//! - `prefix="@:/"`: the title starts with this. With `delimiter="/"` the titles are a tree: each part between
//!   delimiters is a branch, named by that part; `depth="1"` stops after that many branches, and a note whose title is
//!   a branch's own path is the link that branch is named by.
//! - `sort="title|created|modified"`, `desc`, `limit="50"`.
//!
//! It is drawn as nested `<ul>`s of `<a data-target>` links, as `[[Title]]` is, and runs as one query of the vault, so
//! a page that has one is drawn again when a note it could list changes. On a line of its own in a list, its items are
//! that list's items (see `splice`).

use super::passes::Vault;
use crate::node::Node;
use crate::query::{Cond, Operand, Query, Sort};

/// The attributes the tag knows.
const KNOWN: &[&str] = &["tags", "any", "untagged", "type", "field", "value", "prefix", "delimiter", "depth", "sort", "desc", "limit"];

/// The mark on the list the tag draws, for `splice`.
pub const CLASS: &str = "note-index";

/// The titles of a list written as TiddlyWiki writes one: separated by spaces, `[[...]]` around one with spaces.
pub fn title_list(text: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("[[") {
            let close = after.find("]]").ok_or_else(|| format!("\"[[{after}\" is not closed with ]]"))?;
            let title = after[..close].trim();
            if !title.is_empty() {
                out.push(title.to_string());
            }
            rest = after[close + 2..].trim_start();
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            out.push(rest[..end].to_string());
            rest = rest[end..].trim_start();
        }
    }
    Ok(out)
}

/// What the tag says, as a query and how to draw what it finds.
#[derive(Debug, PartialEq)]
pub struct Index {
    pub query: Query,
    pub prefix: Option<String>,
    pub delimiter: Option<String>,
    pub depth: Option<usize>,
}

/// Read the tag's attributes: `x:NAME` with a value, `flag:NAME` without one, as `note-custom` keeps them.
pub fn read(attrs: &[(String, String)]) -> Result<Index, String> {
    let get = |k: &str| attrs.iter().find(|(n, _)| n.strip_prefix("x:") == Some(k)).map(|(_, v)| v.as_str());
    let has = |k: &str| attrs.iter().any(|(n, _)| n.strip_prefix("flag:") == Some(k) || n.strip_prefix("x:") == Some(k));
    for (n, _) in attrs {
        let name = n.strip_prefix("x:").or_else(|| n.strip_prefix("flag:"));
        if let Some(name) = name.filter(|name| !KNOWN.contains(name)) {
            return Err(if name == "matches" {
                "`matches` is not there yet; `prefix` and `delimiter` find titles by their start".into()
            } else {
                format!("<note-index> has no `{name}`; it knows {}", KNOWN.join(", "))
            });
        }
    }
    let mut conds = Vec::new();
    if let Some(t) = get("tags") {
        let tags = title_list(t)?;
        if tags.is_empty() {
            return Err("`tags` names no tag".into());
        }
        let each: Vec<Cond> = tags.into_iter().map(Cond::Tag).collect();
        conds.push(if has("any") { Cond::Or(each) } else { Cond::And(each) });
    }
    if has("untagged") {
        conds.push(Cond::Untagged);
    }
    if let Some(t) = get("type") {
        conds.push(Cond::Type(crate::content_type::by_name(t)?));
    }
    match (get("field"), get("value")) {
        (Some(f), Some(v)) => conds.push(Cond::Field(f.trim().to_string(), Operand::Text(v.to_string()))),
        (Some(f), None) => conds.push(Cond::Has(f.trim().to_string())),
        (None, Some(_)) => return Err("`value` is the value of a `field`; name the field".into()),
        (None, None) => {}
    }
    let prefix = get("prefix").map(str::to_string).filter(|p| !p.is_empty());
    if let Some(p) = &prefix {
        conds.push(Cond::StartsWith(p.clone()));
    }
    if conds.is_empty() {
        return Err("<note-index> needs something to find by: tags, untagged, type, field or prefix".into());
    }
    let delimiter = get("delimiter").map(str::to_string).filter(|d| !d.is_empty());
    let depth = match get("depth") {
        None => None,
        Some(d) => Some(d.trim().parse::<usize>().ok().filter(|&n| n > 0).ok_or_else(|| format!("`depth` is a whole number from 1, not \"{d}\""))?),
    };
    if depth.is_some() && delimiter.is_none() {
        return Err("`depth` counts the branches a `delimiter` makes; give one".into());
    }
    let sort = match get("sort").map(|s| s.trim().to_ascii_lowercase()) {
        None => Some(Sort::Title),
        Some(s) if s == "title" => Some(Sort::Title),
        Some(s) if s == "created" => Some(Sort::Created),
        Some(s) if s == "modified" => Some(Sort::Modified),
        Some(s) => return Err(format!("`sort` is title, created or modified, not \"{s}\"")),
    };
    let limit = match get("limit") {
        None => crate::query::MAX_LIMIT,
        Some(l) => l.trim().parse::<usize>().ok().filter(|&n| n > 0).ok_or_else(|| format!("`limit` is a whole number from 1, not \"{l}\""))?,
    };
    Ok(Index { query: Query { from: None, conds, sort, desc: has("desc"), limit: Some(limit) }, prefix, delimiter, depth })
}

fn link(title: &str, label: &str) -> Node {
    Node::el_attrs("a", vec![("data-target", title.to_string())], vec![Node::text(label)])
}

/// A branch of the tree: its own note, if one has its path for a title, and what is under it, in the order found.
#[derive(Default)]
struct Branch {
    own: Option<String>,
    items: Vec<Item>,
}

enum Item {
    Note { title: String, label: String },
    Branch { name: String, branch: Branch },
}

impl Branch {
    fn add(&mut self, parts: &[&str], title: &str, depth_left: Option<usize>, delimiter: &str) {
        match parts {
            [] | [""] => self.own = Some(title.to_string()),
            [one] => self.items.push(Item::Note { title: title.to_string(), label: one.to_string() }),
            [first, rest @ ..] if depth_left != Some(0) => {
                let at = self.items.iter().position(|i| matches!(i, Item::Branch { name, .. } if name == first));
                let at = at.unwrap_or_else(|| {
                    self.items.push(Item::Branch { name: first.to_string(), branch: Branch::default() });
                    self.items.len() - 1
                });
                if let Item::Branch { branch, .. } = &mut self.items[at] {
                    branch.add(rest, title, depth_left.map(|d| d - 1), delimiter);
                }
            }
            _ => self.items.push(Item::Note { title: title.to_string(), label: parts.join(delimiter) }),
        }
    }

    fn draw(mut self) -> Vec<Node> {
        // a note named as a branch is (`Recipes` beside `Recipes/Soup`) is that branch's own note, not a leaf beside it
        let names: Vec<String> = self.items.iter().filter_map(|i| if let Item::Branch { name, .. } = i { Some(name.clone()) } else { None }).collect();
        for name in names {
            let leaf = self.items.iter().position(|i| matches!(i, Item::Note { label, .. } if *label == name));
            let has_own = self.items.iter().any(|i| matches!(i, Item::Branch { name: n, branch } if *n == name && branch.own.is_some()));
            if let (Some(at), false) = (leaf, has_own) {
                let Item::Note { title, .. } = self.items.remove(at) else { unreachable!() };
                if let Some(Item::Branch { branch, .. }) = self.items.iter_mut().find(|i| matches!(i, Item::Branch { name: n, .. } if *n == name)) {
                    branch.own = Some(title);
                }
            }
        }
        self.items
            .into_iter()
            .map(|item| match item {
                Item::Note { title, label } => Node::el("li", vec![link(&title, &label)]),
                Item::Branch { name, branch } => {
                    let head = match &branch.own {
                        Some(title) => link(title, &name),
                        None => Node::text(name),
                    };
                    Node::el_attrs("li", vec![("class", "note-index-branch".into())], vec![head, Node::el("ul", branch.draw())])
                }
            })
            .collect()
    }
}

/// The list the tag draws.
pub fn expand(attrs: &[(String, String)], vault: &dyn Vault) -> Result<Node, String> {
    let index = read(attrs)?;
    let found = vault.select(&index.query)?;
    let prefix = index.prefix.as_deref().unwrap_or("");
    // the query's `prefix` ignores case, as titles are found by people; the index keeps to the case written
    let titles = found.iter().map(|n| n.title.as_str()).filter(|t| t.starts_with(prefix) && !t.is_empty());
    let items = match &index.delimiter {
        None => titles.map(|t| Node::el("li", vec![link(t, t)])).collect(),
        Some(d) => {
            let mut root = Branch::default();
            for t in titles {
                let parts: Vec<&str> = t[prefix.len()..].split(d.as_str()).collect();
                root.add(&parts, t, index.depth, d);
            }
            // a note that is the index's own prefix heads nothing: it is listed with the rest
            let mut items = Vec::new();
            if let Some(own) = root.own.take() {
                items.push(Node::el("li", vec![link(&own, &own)]));
            }
            items.extend(root.draw());
            items
        }
    };
    Ok(Node::el_attrs("ul", vec![("class", CLASS.into())], items))
}

/// A list item that holds nothing but an index is that index's items, in the list it is in: `** <note-index .../>` adds
/// the notes found as siblings at that level, not as a branch with no name.
pub fn splice(node: &mut Node) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(kids) => kids.iter_mut().for_each(splice),
        Node::Rana(r) => crate::tree::kids_mut(r).for_each(splice),
        Node::Element { tag, children, .. } => {
            children.iter_mut().for_each(splice);
            if tag != "ul" && tag != "ol" {
                return;
            }
            let mut out = Vec::with_capacity(children.len());
            for child in std::mem::take(children) {
                match only_index(&child) {
                    Some(items) => out.extend(items),
                    None => out.push(child),
                }
            }
            *children = out;
        }
    }
}

/// The items of the index a list item holds and nothing else.
fn only_index(li: &Node) -> Option<Vec<Node>> {
    fn solid(nodes: &[Node]) -> Vec<&Node> {
        nodes
            .iter()
            .flat_map(|n| match n {
                Node::Fragment(k) => solid(k),
                Node::Text(t) if t.trim().is_empty() => vec![],
                other => vec![other],
            })
            .collect()
    }
    let Node::Element { tag, children, .. } = li else { return None };
    if tag != "li" {
        return None;
    }
    let mut inner = solid(children);
    // a paragraph around it, as a block tag on a line may have
    if let [Node::Element { tag, children, .. }] = inner.as_slice() {
        if tag == "p" {
            inner = solid(children);
        }
    }
    match inner.as_slice() {
        [Node::Element { tag, attrs, children }] if tag == "ul" && attrs.iter().any(|(k, v)| k == "class" && v == CLASS) => Some(children.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| if v.is_empty() { (format!("flag:{k}"), "1".to_string()) } else { (format!("x:{k}"), v.to_string()) })
            .collect()
    }

    #[test]
    fn a_list_of_titles_is_split_at_spaces_and_held_together_by_brackets() {
        assert_eq!(title_list("[[Safe Energy]] Microwaves [[Source]]  [[100 Million]]").unwrap(), ["Safe Energy", "Microwaves", "Source", "100 Million"]);
        assert!(title_list("[[Safe Energy").is_err());
        assert!(title_list("   ").unwrap().is_empty());
    }

    #[test]
    fn the_attributes_are_one_query_and_what_is_wrong_is_said() {
        let i = read(&x(&[("tags", "Saiyan Male"), ("any", ""), ("sort", "modified"), ("desc", "")])).unwrap();
        assert_eq!(i.query.conds, [Cond::Or(vec![Cond::Tag("Saiyan".into()), Cond::Tag("Male".into())])]);
        assert_eq!((i.query.sort, i.query.desc), (Some(Sort::Modified), true));
        assert!(read(&x(&[])).unwrap_err().contains("needs something"));
        assert!(read(&x(&[("tags", "a"), ("colour", "red")])).unwrap_err().contains("no `colour`"));
        assert!(read(&x(&[("prefix", "@:/"), ("depth", "2")])).unwrap_err().contains("delimiter"));
        assert!(read(&x(&[("field", "title"), ("matches", "^@:/")])).unwrap_err().contains("not there yet"));
    }

    fn put(conn: &rusqlite::Connection, id: &str, title: &str, tags: &[&str]) {
        crate::note::write_note(
            conn,
            &crate::note::NoteIn { id: id.into(), title: title.into(), content: String::new(), content_type: crate::content_type::NOTE.into(), tags: tags.iter().map(|t| t.to_string()).collect(), fields: vec![] },
        )
        .unwrap();
    }

    fn page(conn: &rusqlite::Connection, src: &str) -> String {
        crate::note::render_page(Some(conn), src, crate::content_type::NOTE, None)
    }

    #[test]
    fn a_toc_mixes_links_written_with_notes_found_and_a_branch_of_its_own_line_adds_siblings() {
        let conn = crate::db::open_scratch().unwrap();
        put(&conn, "s", "Soup", &["recipe"]);
        put(&conn, "p", "Pie", &["recipe"]);
        put(&conn, "f", "Favourites", &[]);
        put(&conn, "e", "Energy", &["Safe Energy", "Microwaves"]);
        let html = page(&conn, "* Recipes\n** [[Favourites]]\n** <note-index tags=\"recipe\"/>\n* Power <note-index tags=\"[[Safe Energy]] Microwaves\"/>\n");
        assert!(!html.contains("error"), "{html}");
        let fav = html.find(">Favourites<").unwrap();
        let pie = html.find(">Pie<").unwrap();
        let soup = html.find(">Soup<").unwrap();
        assert!(fav < pie && pie < soup, "written first, then found by title: {html}");
        // Pie and Soup are siblings of Favourites, not one level deeper
        let between = &html[fav..pie];
        assert!(!between.contains("<ul"), "{between}");
        assert!(html.contains(">Energy<"), "{html}");
    }

    #[test]
    fn a_prefix_and_a_delimiter_make_a_tree_and_a_branch_with_a_note_of_its_path_links_to_it() {
        let conn = crate::db::open_scratch().unwrap();
        for (id, t) in [("1", "Notes/ui/styles/day"), ("2", "Notes/ui/styles/night"), ("3", "Notes/ui"), ("4", "Notes/component/rail"), ("5", "other")] {
            put(&conn, id, t, &[]);
        }
        let html = page(&conn, "<note-index prefix=\"Notes/\" delimiter=\"/\"/>");
        assert!(!html.contains("error"), "{html}");
        assert!(!html.contains(">other<") && html.contains(">rail<") && html.contains(">day<") && html.contains(">night<"), "{html}");
        assert_eq!(html.matches(">ui<").count(), 1, "Notes/ui is the branch's own link, not a leaf beside it: {html}");
        assert!(html.contains(r#"<li class="note-index-branch"><a data-target="Notes/ui""#), "{html}");
        let one = page(&conn, "<note-index prefix=\"Notes/\" delimiter=\"/\" depth=\"1\"/>");
        assert!(one.contains(">styles/day<"), "{one}");
    }

    #[test]
    fn what_is_wrong_with_the_tag_is_said_where_it_is() {
        let conn = crate::db::open_scratch().unwrap();
        let html = page(&conn, "<note-index tags=\"[[open\"/>");
        assert!(html.contains("not closed"), "{html}");
    }
}

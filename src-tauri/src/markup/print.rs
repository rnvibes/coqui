//! Writing a node tree as note text: the other direction of the parser, for what a note can say (headings,
//! paragraphs, quotes, lists, pipe tables, `**bold**`, `_italic_`, `~strike~`, `__underline__`, `code`, links, `<hr />`).
//!
//! What the page showed is what the note says afterwards, so a tree is not trusted to have been written right: the
//! text is read back with the note's own parser and must give the same page. What the marks of a note cannot say, HTML's
//! formatting tags can (`<div class="x">hi</div>`, which the parser reads as the element `(div "hi" :class "x")` builds), so those
//! are written as tags. A tree that has no spelling even so (a line break in a cell, bold glued to the next letter) is refused
//! with what would differ, not written as something close to it.

use super::align::align_table;
use super::block::{is_block, split_blocks};
use super::parse_full;
use crate::node::{to_html, Node};

/// `node` as note text. An error says why the page cannot be written as a note.
pub fn print(node: &Node) -> Result<String, String> {
    let blocks = split_blocks(flatten(node));
    let text = blocks.iter().map(block).collect::<Result<Vec<_>, _>>()?.join("\n\n");
    same_page(&blocks, &text)?;
    Ok(text)
}

fn flatten(node: &Node) -> Vec<Node> {
    match node {
        Node::Fragment(children) => children.iter().flat_map(flatten).collect(),
        other => vec![other.clone()],
    }
}

fn nope(tag: &str) -> String {
    format!("`<{tag}>` cannot be written in a note")
}

// ---------------------------------------------------------------------------- blocks

fn block(node: &Node) -> Result<String, String> {
    let Node::Element { tag, attrs, children } = node else { return Err("text outside a paragraph cannot be written".into()) };
    match tag.as_str() {
        // with an attribute the marks of a note cannot say it: it is written as the tag
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" if attrs.is_empty() => {
            let level = usize::from(tag.as_bytes()[1] - b'0');
            let text = inline(children, false)?;
            single_line(&text, "a heading")?;
            Ok(format!("{} {text}", "#".repeat(level)))
        }
        "p" if attrs.is_empty() => {
            let text = inline(children, false)?;
            if text.contains("\n\n") {
                return Err("a blank line inside a paragraph cannot be written".into());
            }
            Ok(text.split('\n').map(line_start).collect::<Vec<_>>().join("\n"))
        }
        "blockquote" if attrs.is_empty() => {
            let inner = split_blocks(children.iter().flat_map(flatten).collect());
            let text = inner.iter().map(block).collect::<Result<Vec<_>, _>>()?.join("\n\n");
            Ok(text.split('\n').map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n"))
        }
        "ul" | "ol" if attrs.is_empty() => match list(node, "") {
            Ok(lines) => Ok(lines.join("\n")),
            Err(why) => tagged(node).map_err(|_| why),
        },
        "table" => table(node),
        "hr" if attrs.is_empty() => Ok("<hr />".into()),
        t if TAGGED.contains(&t) => tagged(node),
        other => Err(nope(other)),
    }
}

/// The elements that can be written as tags: HTML's formatting tags, which a note reads back as the element a script builds.
const TAGGED: &[&str] = &[
    "h1", "h2", "h3", "h4", "h5", "h6", "p", "span", "br", "pre", "hr", "div", "section", "article", "aside", "header", "footer", "main", "blockquote",
    "figure", "figcaption", "details", "summary", "ul", "ol", "li", "em", "strong", "small", "mark", "sub", "sup", "del", "ins",
];

/// The attributes of a tag as they are written: a flag bare, a value in the quotes it does not contain.
fn attrs_text(attrs: &[(String, String)]) -> Result<String, String> {
    let mut out = String::new();
    for (name, value) in attrs {
        let name_ok = name.starts_with(|c: char| c.is_ascii_alphabetic()) && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'));
        if !name_ok {
            return Err(format!("the attribute `{name}` cannot be written"));
        }
        if value.is_empty() {
            out.push_str(&format!(" {name}"));
        } else if !value.contains('"') {
            out.push_str(&format!(" {name}=\"{value}\""));
        } else if !value.contains('\'') {
            out.push_str(&format!(" {name}='{value}'"));
        } else {
            return Err(format!("the value of `{name}` has both kinds of quote, which cannot be written"));
        }
    }
    Ok(out)
}

/// A block written as the tag it is. Text elements hold prose; containers hold blocks (or prose, when that is all there is).
fn tagged(node: &Node) -> Result<String, String> {
    let Node::Element { tag, attrs, children } = node else { unreachable!("only an element is given") };
    let open = attrs_text(attrs)?;
    match tag.as_str() {
        "hr" | "br" => Ok(format!("<{tag}{open} />")),
        "pre" => {
            let text = match children.as_slice() {
                [] => String::new(),
                [Node::Text(t)] => t.clone(),
                _ => return Err("a `<pre>` holds only text".into()),
            };
            if text.to_ascii_lowercase().contains("</pre") {
                return Err("text with `</pre` cannot be written in a `<pre>`".into());
            }
            // one newline after the open tag and one before the close are dropped when it is read
            let lead = if text.starts_with('\n') { "\n" } else { "" };
            let trail = if text.ends_with('\n') { "\n" } else { "" };
            Ok(format!("<pre{open}>{lead}{text}{trail}</pre>"))
        }
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "span" | "summary" | "figcaption" | "em" | "strong" | "small" | "mark" | "sub" | "sup" | "del" | "ins" => {
            Ok(format!("<{tag}{open}>{}</{tag}>", inline(children, false)?))
        }
        _ => {
            let kids: Vec<Node> = children.iter().flat_map(flatten).collect();
            if kids.iter().all(|n| !is_block(n)) {
                return Ok(format!("<{tag}{open}>{}</{tag}>", inline(&kids, false)?));
            }
            let blocks = split_blocks(kids);
            let parts = blocks.iter().map(block).collect::<Result<Vec<_>, _>>()?;
            let body = parts.join(if matches!(tag.as_str(), "ul" | "ol") { "\n" } else { "\n\n" });
            Ok(format!("<{tag}{open}>\n{body}\n</{tag}>"))
        }
    }
}

fn single_line(text: &str, what: &str) -> Result<(), String> {
    if text.contains('\n') {
        return Err(format!("{what} cannot hold a line break"));
    }
    Ok(())
}

/// A line of a paragraph must not start as another block would: a heading, a quote, a list item.
fn line_start(line: &str) -> String {
    let t = line.trim_start();
    let lead = &line[..line.len() - t.len()];
    if t.starts_with(['#', '>', '+']) {
        format!("{lead}\\{t}")
    } else {
        line.to_string()
    }
}

/// The lines of a list: one for each item, its nested lists under it with the chain of marks of the levels above.
fn list(node: &Node, chain: &str) -> Result<Vec<String>, String> {
    let Node::Element { tag, children, .. } = node else { unreachable!("only a list is given") };
    let mark = format!("{chain}{}", if tag == "ol" { '+' } else { '*' });
    let mut lines = Vec::new();
    for item in children {
        let Node::Element { tag, attrs, children: kids } = item else { return Err("a list holds only items".into()) };
        if tag != "li" {
            return Err(nope(tag));
        }
        if attrs.iter().any(|(k, _)| k != "data-task" && k != "data-task-at") {
            return Err("a list item with an attribute cannot be written with the marks of a list".into());
        }
        let task = attrs.iter().find(|(k, _)| k == "data-task").map(|(_, v)| v.as_str());
        // a task item wraps its box (the input), a space, and its own inline text in <label>
        let mut rest: &[Node] = kids;
        if task.is_some() {
            if let Some((Node::Element { tag, children: label_kids, .. }, tail)) = rest.split_first() {
                if tag == "label" {
                    let mut inner: &[Node] = label_kids;
                    if let Some((Node::Element { tag, .. }, t)) = inner.split_first() {
                        if tag == "input" {
                            inner = t;
                        }
                    }
                    if let Some((Node::Text(t), t_tail)) = inner.split_first() {
                        if t == " " {
                            inner = t_tail;
                        }
                    }
                    let mut text = inline(inner, false)?;
                    single_line(&text, "a list item")?;
                    if text.starts_with(['[', '#', '>']) {
                        text.insert(0, '\\');
                    }
                    let box_ = match task {
                        Some("open") => "[ ] ",
                        Some("done") => "[x] ",
                        _ => return Err("a task item's attribute must be `open` or `done`".into()),
                    };
                    lines.push(format!("{mark} {box_}{text}"));
                    for sub in tail {
                        if matches!(sub, Node::Element { tag, .. } if tag == "ul" || tag == "ol") {
                            lines.extend(list(sub, &mark)?);
                        } else {
                            return Err("a task item holds only its label and nested lists".into());
                        }
                    }
                    continue;
                }
            }
            if let Some((Node::Element { tag, .. }, tail)) = rest.split_first() {
                if tag == "input" {
                    rest = tail;
                }
            }
            if let Some((Node::Text(t), tail)) = rest.split_first() {
                if t == " " {
                    rest = tail;
                }
            }
        }
        let split = rest.iter().position(|n| matches!(n, Node::Element { tag, .. } if tag == "ul" || tag == "ol")).unwrap_or(rest.len());
        let (own, nested) = rest.split_at(split);
        let mut text = inline(own, false)?;
        single_line(&text, "a list item")?;
        if text.starts_with(['[', '#', '>']) {
            text.insert(0, '\\');
        }
        let box_ = match task {
            Some("done") => "[x] ",
            Some(_) => "[ ] ",
            None => "",
        };
        lines.push(format!("{mark} {box_}{text}"));
        for n in nested {
            match n {
                Node::Element { tag, .. } if tag == "ul" || tag == "ol" => lines.extend(list(n, &mark)?),
                _ => return Err("text after a nested list in an item cannot be written".into()),
            }
        }
    }
    Ok(lines)
}

fn table(node: &Node) -> Result<String, String> {
    let Node::Element { children, .. } = node else { unreachable!("only a table is given") };
    // rows, and whether each is in a head
    let mut rows: Vec<(bool, &Vec<Node>)> = Vec::new();
    for part in children {
        match part {
            Node::Element { tag, children: cells, .. } if tag == "tr" => rows.push((false, cells)),
            Node::Element { tag, children: trs, .. } if matches!(tag.as_str(), "thead" | "tbody" | "tfoot") => {
                for tr in trs {
                    match tr {
                        Node::Element { tag: t, children: cells, .. } if t == "tr" => rows.push((tag == "thead", cells)),
                        _ => return Err("a table holds rows".into()),
                    }
                }
            }
            _ => return Err("a table holds rows".into()),
        }
    }
    if rows.is_empty() {
        return Err("an empty table cannot be written".into());
    }
    let all_th = |cells: &Vec<Node>| !cells.is_empty() && cells.iter().all(|c| matches!(c, Node::Element { tag, .. } if tag == "th"));
    let header = rows[0].0 || all_th(rows[0].1);
    if rows.iter().skip(1).any(|(head, _)| *head) {
        return Err("only the first row of a table can be its header".into());
    }
    let mut lines = Vec::new();
    for (n, (_, cells)) in rows.iter().enumerate() {
        let texts = cells.iter().map(cell).collect::<Result<Vec<_>, _>>()?;
        lines.push(format!("| {} |", texts.join(" | ")));
        if n == 0 && header {
            let marks: Vec<&str> = cells
                .iter()
                .map(|c| match c {
                    Node::Element { attrs, .. } => match attrs.iter().find(|(k, _)| k == "style").map(|(_, v)| v.as_str()) {
                        Some("text-align: left") => ":---",
                        Some("text-align: center") => ":---:",
                        Some("text-align: right") => "---:",
                        _ => "---",
                    },
                    _ => "---",
                })
                .collect();
            lines.push(format!("|{}|", marks.join("|")));
        }
    }
    Ok(align_table(&lines.join("\n")))
}

fn cell(node: &Node) -> Result<String, String> {
    let Node::Element { tag, children, .. } = node else { return Err("a row holds cells".into()) };
    if tag != "td" && tag != "th" {
        return Err(nope(tag));
    }
    let text = inline(children, true)?;
    // a cell that starts with `=` would be a formula: what was a text is kept one
    Ok(if text.starts_with('=') { format!("\\{text}") } else { text })
}

// ---------------------------------------------------------------------------- inline

/// Prose from nodes. `in_cell` is for a table cell, where a line break cannot be.
fn inline(nodes: &[Node], in_cell: bool) -> Result<String, String> {
    let mut out = String::new();
    for node in nodes {
        match node {
            Node::Text(t) => out.push_str(&escape(t, in_cell)?),
            Node::Fragment(children) => out.push_str(&inline(children, in_cell)?),
            Node::Element { tag, attrs, children } => {
                let body = || inline(children, in_cell);
                match tag.as_str() {
                    "strong" if attrs.is_empty() => out.push_str(&format!("**{}**", body()?)),
                    "em" if attrs.is_empty() => out.push_str(&format!("_{}_", body()?)),
                    "del" if attrs.is_empty() => out.push_str(&format!("~{}~", body()?)),
                    "span" if attrs.iter().any(|(k, v)| k == "style" && v == "text-decoration: underline") => out.push_str(&format!("__{}__", body()?)),
                    "code" => {
                        let [Node::Text(t)] = children.as_slice() else { return Err("code holds only text".into()) };
                        if t.contains(['`', '\n']) {
                            return Err("code with a backtick or a line break cannot be written".into());
                        }
                        out.push_str(&format!("`{t}`"));
                    }
                    "a" => {
                        let target = attrs.iter().find(|(k, _)| k == "data-target" || k == "href").map(|(_, v)| v.as_str()).unwrap_or_default();
                        let label = body()?;
                        let plain = label == escape(target, in_cell)?;
                        out.push_str(&if plain { format!("[[{target}]]") } else { format!("[[{label}|{target}]]") });
                    }
                    // the rest of HTML's formatting tags that flow in a sentence
                    "br" => out.push_str(&format!("<br{} />", attrs_text(attrs)?)),
                    "span" | "em" | "strong" | "small" | "mark" | "sub" | "sup" | "del" | "ins" => out.push_str(&format!("<{tag}{}>{}</{tag}>", attrs_text(attrs)?, body()?)),
                    other => return Err(nope(other)),
                }
            }
        }
    }
    Ok(out)
}

/// Text as it must be written to read back as itself: the characters that start something are escaped, and the ones that
/// only start something in some place (`|` in a cell, `#` at the start of a line) are handled where that place is.
fn escape(text: &str, in_cell: bool) -> Result<String, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let next = chars.get(i + 1).copied();
        match c {
            '\\' | '*' | '_' | '~' | '`' | '<' | '|' => {
                out.push('\\');
                out.push(c);
            }
            '[' if next == Some('[') => out.push_str("\\["),
            '&' if next.is_some_and(|n| n.is_alphanumeric() || n == '#') => out.push_str("\\&"),
            '-' if matches!(next, Some('-' | '>')) => out.push_str("\\-"),
            '.' if next == Some('.') && chars.get(i + 2) == Some(&'.') => out.push_str("\\."),
            '\n' if in_cell => return Err("a table cell cannot hold a line break".into()),
            '\r' => return Err("a carriage return cannot be written".into()),
            _ => out.push(c),
        }
    }
    Ok(out)
}

// ----------------------------------------------------------------------------- check

/// The page the text makes must be the page that was given, once both are in the form the parser makes.
fn same_page(blocks: &[Node], text: &str) -> Result<(), String> {
    let parsed = parse_full(text);
    if let Some(e) = parsed.errors.first() {
        return Err(format!("it would read back with an error: {}", e.msg));
    }
    let (want, got) = (html(&normal(blocks)), html(&normal(&flatten(&parsed.tree))));
    if want == got {
        return Ok(());
    }
    let at = want.chars().zip(got.chars()).take_while(|(a, b)| a == b).count();
    let show = |s: &str| s.chars().skip(at.saturating_sub(15)).take(70).collect::<String>();
    Err(format!("it would not read back as the same page: it has `{}` where the note would have `{}`", show(&want), show(&got)))
}

fn html(nodes: &[Node]) -> String {
    to_html(&Node::Fragment(nodes.to_vec()))
}

/// The tree as the parser makes it: no fragments, text in one piece, the edges of a block's text trimmed, a table
/// with its head and body, and no positions in the note.
fn normal(nodes: &[Node]) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    for node in nodes {
        match node {
            Node::Text(t) => match out.last_mut() {
                Some(Node::Text(prev)) => prev.push_str(t),
                _ => out.push(Node::Text(t.clone())),
            },
            Node::Fragment(children) => {
                for n in normal(children) {
                    match (out.last_mut(), n) {
                        (Some(Node::Text(prev)), Node::Text(t)) => prev.push_str(&t),
                        (_, n) => out.push(n),
                    }
                }
            }
            Node::Element { tag, attrs, children } => {
                let mut attrs = attrs.clone();
                attrs.retain(|(k, _)| k != "data-task-at");
                let kids = normal(children);
                out.push(match tag.as_str() {
                    "table" => table_form(attrs, kids),
                    "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "td" | "th" => Node::Element { tag: tag.clone(), attrs, children: trim(kids, true, true) },
                    "li" => {
                        let task = attrs.iter().any(|(k, _)| k == "data-task");
                        Node::Element { tag: tag.clone(), attrs, children: trim(kids, !task, true) }
                    }
                    _ => Node::Element { tag: tag.clone(), attrs, children: kids },
                });
            }
        }
    }
    out.retain(|n| !matches!(n, Node::Text(t) if t.is_empty()));
    out
}

fn trim(mut kids: Vec<Node>, start: bool, end: bool) -> Vec<Node> {
    if start {
        if let Some(Node::Text(t)) = kids.first_mut() {
            *t = t.trim_start().to_string();
        }
    }
    if end {
        if let Some(Node::Text(t)) = kids.last_mut() {
            *t = t.trim_end().to_string();
        }
    }
    kids.retain(|n| !matches!(n, Node::Text(t) if t.is_empty()));
    kids
}

/// A table is its rows: the head ones (in a `thead`, or the first when it is all `th`) and the others.
fn table_form(attrs: Vec<(String, String)>, parts: Vec<Node>) -> Node {
    let mut rows: Vec<(bool, Node)> = Vec::new();
    for part in parts {
        match part {
            Node::Element { tag, children, .. } if matches!(tag.as_str(), "thead" | "tbody" | "tfoot") => {
                rows.extend(children.into_iter().map(|r| (tag == "thead", r)));
            }
            other => rows.push((false, other)),
        }
    }
    let all_th = |row: &Node| matches!(row, Node::Element { children, .. } if !children.is_empty() && children.iter().all(|c| matches!(c, Node::Element { tag, .. } if tag == "th")));
    if rows.first().is_some_and(|(head, row)| !head && all_th(row)) {
        rows[0].0 = true;
    }
    let (head, body): (Vec<_>, Vec<_>) = rows.into_iter().partition(|(head, _)| *head);
    let mut kids = Vec::new();
    if !head.is_empty() {
        kids.push(Node::el("thead", head.into_iter().map(|(_, r)| as_head(r)).collect()));
    }
    kids.push(Node::el("tbody", body.into_iter().map(|(_, r)| r).collect()));
    Node::Element { tag: "table".into(), attrs, children: kids }
}

fn as_head(row: Node) -> Node {
    match row {
        Node::Element { tag, attrs, children } => Node::Element {
            tag,
            attrs,
            children: children
                .into_iter()
                .map(|c| match c {
                    Node::Element { attrs, children, .. } => Node::Element { tag: "th".into(), attrs, children },
                    other => other,
                })
                .collect(),
        },
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn td(text: &str) -> Node {
        Node::el("td", vec![Node::text(text)])
    }
    fn th(text: &str) -> Node {
        Node::el("th", vec![Node::text(text)])
    }
    fn tr(cells: Vec<Node>) -> Node {
        Node::el("tr", cells)
    }

    /// Written text must read back as the page it came from: for each note text here, the page it makes is printed and
    /// parsed again, and is the same page.
    fn round_trips(src: &str) -> String {
        let tree = parse_full(src).tree;
        let text = print(&tree).unwrap_or_else(|e| panic!("{src:?}: {e}"));
        assert_eq!(html(&normal(&flatten(&parse_full(&text).tree))), html(&normal(&flatten(&tree))), "{src:?} became {text:?}");
        text
    }

    #[test]
    fn what_the_parser_makes_is_written_so_that_it_reads_back_the_same() {
        for src in [
            "# One\n\n## Two with **bold** and _italic_\n\nA paragraph with `code`, ~strike~ and __under__.",
            "> a quote\n>\n> with two paragraphs\n\nafter",
            "* one\n* two\n** nested\n+ numbered\n++ nested numbered\n* [ ] a task\n* [x] done",
            "| Name | Power |\n|:--|--:|\n| Goku | 9001 |\n| Tien | 2,231 |",
            "| a | b |\n| c | d |",
            "a [[Title]] and [[a label|Other]] and [[https://example.org|web]]",
            "one\n\n<hr />\n\ntwo",
            "100% sure -- really... a_b * c < d & e",
        ] {
            round_trips(src);
        }
    }

    #[test]
    fn a_table_of_rows_is_written_with_its_pipes_lined_up() {
        let table = Node::el("table", vec![tr(vec![th("n"), th("n x 2")]), tr(vec![td("1"), td("2")]), tr(vec![td("10"), td("20")])]);
        assert_eq!(print(&table).unwrap(), "| n  | n x 2 |\n|----|-------|\n| 1  | 2     |\n| 10 | 20    |");
        // with a head and a body, and the cells' alignment
        let aligned = Node::el(
            "table",
            vec![
                Node::el("thead", vec![tr(vec![Node::el_attrs("th", vec![("style", "text-align: right".into())], vec![Node::text("n")])])]),
                Node::el("tbody", vec![tr(vec![Node::el_attrs("td", vec![("style", "text-align: right".into())], vec![Node::text("1")])])]),
            ],
        );
        assert_eq!(print(&aligned).unwrap(), "| n |\n|--:|\n| 1 |");
    }

    #[test]
    fn text_is_escaped_so_that_it_is_text() {
        let table = Node::el("table", vec![tr(vec![th("a|b"), th("=B2")]), tr(vec![td("=B2"), td("x -- y")])]);
        let out = print(&table).unwrap();
        assert!(out.contains("a\\|b") && out.contains("\\=B2") && out.contains("x \\-- y"), "{out}");
        assert_eq!(print(&Node::el("p", vec![Node::text("# not a heading")])).unwrap(), "\\# not a heading");
        assert_eq!(print(&Node::el("p", vec![Node::text("<b>&amp; *x* [[y]] ...")])).unwrap(), "\\<b>\\&amp; \\*x\\* \\[[y]] \\...");
    }

    #[test]
    fn a_page_that_has_no_spelling_in_a_note_is_refused() {
        let why = |n: Node| print(&n).unwrap_err();
        assert!(why(Node::el("img", vec![])).contains("`<img>` cannot be written"), "not a formatting tag: use image");
        assert!(why(Node::el_attrs("div", vec![("title", "it's \"both\"".into())], vec![Node::text("x")])).contains("both kinds of quote"));
        assert!(why(Node::el("pre", vec![Node::el("em", vec![Node::text("x")])])).contains("holds only text"));
        assert!(why(Node::el("pre", vec![Node::text("a </pre> b")])).contains("</pre"));
        assert!(why(Node::el("table", vec![tr(vec![td("a\nb")])])).contains("line break"));
        assert!(why(Node::el("p", vec![Node::text("one\n\ntwo")])).contains("blank line"));
        // bold glued to a letter reads back as stars, so it is refused rather than written wrong
        assert!(why(Node::el("p", vec![Node::el("strong", vec![Node::text("a")]), Node::text("b")])).contains("would not read back"));
        // a class the note cannot say
        assert!(why(Node::el("table", vec![Node::el_attrs("tr", vec![], vec![td("a")]), Node::el_attrs("tr", vec![("class", "x".into())], vec![td("b")])])).contains("would not read back"));
    }

    /// What the marks of a note cannot say is written as HTML's formatting tags, which read back as the same page.
    #[test]
    fn what_the_marks_cannot_say_is_written_as_a_tag() {
        let ok = |n: Node| print(&n).unwrap();
        let a = |tag: &str, attrs: Vec<(&str, &str)>, kids: Vec<Node>| Node::el_attrs(tag, attrs.into_iter().map(|(k, v)| (k, v.to_string())).collect(), kids);
        let t = Node::text;
        // an attribute turns a heading or a paragraph into its tag
        assert_eq!(ok(a("h1", vec![("class", "big")], vec![t("hi")])), "<h1 class=\"big\">hi</h1>");
        assert_eq!(ok(a("p", vec![("id", "x")], vec![t("hi")])), "<p id=\"x\">hi</p>");
        // containers: prose alone on a line, blocks between the tags
        assert_eq!(ok(a("div", vec![("class", "box")], vec![t("x")])), "<div class=\"box\">x</div>");
        assert_eq!(
            ok(a("section", vec![], vec![Node::el("h2", vec![t("t")]), Node::el("p", vec![t("b")])])),
            "<section>\n## t\n\nb\n</section>"
        );
        // a list the marks cannot say (an item with a class) is written as tags
        let list = Node::el("ul", vec![Node::el("li", vec![t("a")]), a("li", vec![("class", "x")], vec![t("b")])]);
        assert_eq!(ok(list), "<ul>\n<li>a</li>\n<li class=\"x\">b</li>\n</ul>");
        // inline tags flow in the sentence, and a bare flag stays bare
        assert_eq!(ok(Node::el("p", vec![t("a"), Node::el("br", vec![]), t("b")])), "a<br />b");
        assert_eq!(ok(Node::el("p", vec![t("x "), a("span", vec![("class", "k")], vec![t("y")])])), "x <span class=\"k\">y</span>");
        assert_eq!(ok(a("details", vec![("open", "")], vec![Node::el("summary", vec![t("s")]), Node::el("p", vec![t("b")])])), "<details open>\n<summary>s</summary>\n\nb\n</details>");
        // a value with a double quote is written in single quotes
        assert_eq!(ok(a("span", vec![("title", "say \"hi\"")], vec![t("x")])), "<span title='say \"hi\"'>x</span>");
        // <pre>: verbatim, with the newlines the reader drops put back
        assert_eq!(ok(Node::el("pre", vec![t("x  y <z>")])), "<pre>x  y <z></pre>");
        assert_eq!(ok(Node::el("pre", vec![t("\nline\n")])), "<pre>\n\nline\n\n</pre>");
        assert_eq!(ok(a("hr", vec![("class", "r")], vec![])), "<hr class=\"r\" />");
        // and all of them read back as the page they were
        for text in ["<h1 class=\"big\">hi</h1>", "<section>\n## t\n\nb\n</section>", "<ul>\n<li>a</li>\n<li class=\"x\">b</li>\n</ul>"] {
            assert_eq!(print(&parse_full(text).tree).unwrap(), text, "{text}");
        }
    }

    /// Text in a node is text wherever it is written: in a paragraph, in a tag, in an attribute's neighbour. It never starts
    /// something.
    #[test]
    fn text_in_a_node_never_becomes_a_tag_or_a_mark() {
        let nasty = "<script>(coqui:write \"x\")</script> [[Secret]] **b** # h - i `c` &amp; |";
        for node in [
            Node::el("p", vec![Node::text(nasty)]),
            Node::el_attrs("div", vec![("class".into(), "c".into())], vec![Node::text(nasty)]),
            Node::el_attrs("span", vec![("class".into(), "c".into())], vec![Node::text(nasty)]),
            Node::el_attrs("h2", vec![("class".into(), "c".into())], vec![Node::text(nasty)]),
        ] {
            let text = print(&node).unwrap();
            let parsed = parse_full(&text);
            let html = to_html(&parsed.tree);
            assert!(!html.contains("<script") && !html.contains("note-script"), "{html}");
            assert!(parsed.links.is_empty(), "a link in the text of a node: {text}");
        }
    }

    #[test]
    fn a_page_made_of_bare_text_and_fragments_is_paragraphs() {
        let page = Node::Fragment(vec![Node::text("one"), Node::Fragment(vec![Node::el("h2", vec![Node::text("two")])]), Node::text("three")]);
        assert_eq!(print(&page).unwrap(), "one\n\n## two\n\nthree");
        assert_eq!(print(&Node::Fragment(vec![])).unwrap(), "");
    }
}

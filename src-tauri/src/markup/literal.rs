//! `@{...}` in Scheme: markup with the values of expressions in it, as nodes. The text is read as markup first, with a
//! mark where each value goes, so what a value holds is never read as markup: it is put in as content. Where markup takes
//! text and not content (the value of a tag's attribute, the target of a `[[link]]` or a `{{transclusion}}`) the text of the
//! value is put in before the read, with what would end it there hidden until the read is done.

use crate::node::Node;

/// The mark of the value `i` is the character `MARK + i`. Private use characters, which no text has on purpose.
const MARK: u32 = 0x10_0000;
const MARKS: u32 = 0xF000;
/// A character of a value that would be read as markup is hidden as `HIDE` and its code.
const HIDE: u32 = 0x10_F100;

fn mark(i: usize) -> char {
    char::from_u32(MARK + i as u32).unwrap_or('\u{FFFD}')
}

fn marked(c: char) -> Option<usize> {
    let n = (c as u32).checked_sub(MARK)?;
    (n < MARKS).then_some(n as usize)
}

fn hidden(c: char) -> char {
    char::from_u32(HIDE + c as u32).filter(|_| c.is_ascii()).unwrap_or(c)
}

fn shown(c: char) -> char {
    (c as u32).checked_sub(HIDE).filter(|n| *n < 128).and_then(char::from_u32).unwrap_or(c)
}

fn ours(c: char) -> bool {
    (MARK..MARK + MARKS).contains(&(c as u32)) || (HIDE..HIDE + 128).contains(&(c as u32))
}

fn words(node: &Node, out: &mut String) {
    match node {
        Node::Text(t) => out.push_str(t),
        Node::Fragment(kids) | Node::Element { children: kids, .. } => kids.iter().for_each(|k| words(k, out)),
        Node::Rana(r) => crate::tree::kids(r).for_each(|k| words(k, out)),
    }
}

fn text_of(nodes: &[Node]) -> String {
    let mut out = String::new();
    nodes.iter().for_each(|n| words(n, &mut out));
    out
}

/// The text without the line of its opening and closing marks when nothing else is on it, and without the indent its
/// lines share. The first line, when it follows the mark, has none of its own.
fn dedent(text: &str) -> String {
    let mut lines: Vec<&str> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let mut first = 1;
    if lines.len() > 1 && lines[0].trim().is_empty() {
        lines.remove(0);
        first = 0;
    }
    if lines.len() > 1 && lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    let indent = |l: &str| l.len() - l.trim_start_matches([' ', '\t']).len();
    let shared = lines.iter().skip(first).filter(|l| !l.trim().is_empty()).map(|l| indent(l)).min().unwrap_or(0);
    let cut = |(i, l): (usize, &&str)| if i < first { l.trim_start().to_string() } else { l[shared.min(indent(l))..].to_string() };
    if lines.len() == 1 && first == 1 {
        return text.to_string();
    }
    lines.iter().enumerate().map(cut).collect::<Vec<_>>().join("\n")
}

/// Where the opening tag at the start of `s` ends, quotes in mind.
fn tag_len(s: &str) -> Option<usize> {
    let mut quote = None;
    let name = s[1..].strip_prefix('/').unwrap_or(&s[1..]);
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    for (i, c) in s.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '>' => return Some(i + 1),
            None => {}
        }
    }
    None
}

/// The text with each mark that stands where only text can go replaced by the text of its value.
fn put_text(src: &str, values: &[Vec<Node>]) -> String {
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        let rest = &src[i..];
        let closing = |close: &str| rest.find(close).filter(|&e| !rest[..e].contains('\n')).map(|e| e + close.len());
        let c = rest.chars().next().unwrap_or_default();
        match c {
            '\\' => {
                let len = 1 + rest[1..].chars().next().filter(|c| c.is_ascii()).map_or(0, char::len_utf8);
                out.push_str(&rest[..len]);
                i += len;
            }
            '@' if rest.starts_with("@(") => {
                let len = 1 + rana::markup::inline::sexpr_len(&rest[1..]).unwrap_or(0);
                out.push_str(&rest[..len]);
                i += len;
            }
            '<' if tag_len(rest).is_some() => {
                let len = tag_len(rest).unwrap_or(1);
                let mut quote = None;
                for c in rest[..len].chars() {
                    match marked(c).and_then(|n| values.get(n)) {
                        Some(v) => out.extend(text_of(v).chars().map(|c| if "\"'<>\n\r\\".contains(c) || (quote.is_none() && (c.is_whitespace() || "/=".contains(c))) { hidden(c) } else { c })),
                        None => {
                            match quote {
                                Some(q) if c == q => quote = None,
                                None if c == '"' || c == '\'' => quote = Some(c),
                                _ => {}
                            }
                            out.push(c);
                        }
                    }
                }
                i += len;
            }
            '[' | '{' if closing(if c == '[' { "]]" } else { "}}" }).is_some() && (rest.starts_with("[[") || rest.starts_with("{{")) => {
                let len = closing(if c == '[' { "]]" } else { "}}" }).unwrap_or(1);
                for h in rest[..len].chars() {
                    match marked(h).and_then(|n| values.get(n)) {
                        // a web address is known by its colon and slashes
                        Some(v) => out.extend(text_of(v).chars().map(|h| if (h.is_ascii_punctuation() && !(c == '[' && ":/.".contains(h))) || "\n\r".contains(h) { hidden(h) } else { h })),
                        None => out.push(h),
                    }
                }
                i += len;
            }
            _ => {
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
    out
}

/// Put the values where their marks are.
fn fill(node: &mut Node, values: &[Vec<Node>]) -> Result<(), String> {
    match node {
        Node::Text(t) => {
            if !t.contains(ours) {
                return Ok(());
            }
            let (mut out, mut text) = (Vec::new(), String::new());
            for c in t.chars() {
                match marked(c).and_then(|n| values.get(n)) {
                    Some(v) => {
                        if !text.is_empty() {
                            out.push(Node::Text(std::mem::take(&mut text)));
                        }
                        out.extend(v.iter().cloned());
                    }
                    None => text.push(shown(c)),
                }
            }
            if !text.is_empty() {
                out.push(Node::Text(text));
            }
            *node = Node::Fragment(out);
        }
        Node::Fragment(kids) => kids.iter_mut().try_for_each(|k| fill(k, values))?,
        Node::Rana(r) => crate::tree::kids_mut(r).try_for_each(|k| fill(k, values))?,
        Node::Element { tag, attrs, children } => {
            for (name, value) in attrs.iter_mut().filter(|(_, v)| v.contains(ours)) {
                let has_mark = value.chars().any(|c| marked(c).is_some_and(|n| n < values.len()));
                if has_mark && (tag == "note-script" || name == "data-formula") {
                    return Err("a ${...} cannot be in code that runs; put the code in the ${...}".into());
                }
                let mut out = String::new();
                for c in value.chars() {
                    match marked(c).and_then(|n| values.get(n)) {
                        Some(v) => out.push_str(&text_of(v)),
                        None => out.push(shown(c)),
                    }
                }
                *value = out;
            }
            let bare = tag == "p" && !children.is_empty();
            children.iter_mut().try_for_each(|k| fill(k, values))?;
            // a paragraph that was only values, and they show nothing
            if bare && children.iter().all(empty) {
                *node = Node::Fragment(vec![]);
            }
        }
    }
    Ok(())
}

fn empty(node: &Node) -> bool {
    match node {
        Node::Text(t) => t.trim().is_empty(),
        Node::Fragment(kids) => kids.iter().all(empty),
        Node::Element { .. } | Node::Rana(_) => false,
    }
}

/// A draft script is kept with a button that changes the text of its note, and this is not that text.
fn no_drafts(node: &mut Node) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(kids) => kids.iter_mut().for_each(no_drafts),
        Node::Element { attrs, children, .. } => {
            attrs.retain(|(k, _)| k != "draft" && k != "data-draft-at");
            children.iter_mut().for_each(no_drafts);
        }
        Node::Rana(r) => crate::tree::kids_mut(r).for_each(no_drafts),
    }
}

/// What is inside `node` when it is one thing: the text of a lone paragraph, which then flows where it is put.
fn unwrap(node: Node) -> Node {
    match node {
        Node::Fragment(mut kids) if kids.len() == 1 => match kids.remove(0) {
            Node::Element { tag, attrs, children } if tag == "p" && attrs.is_empty() => Node::Fragment(children),
            other => other,
        },
        other => other,
    }
}

/// The nodes of a template: `texts` with the `values` between them.
pub(crate) fn build(texts: &[&str], values: &[Vec<Node>]) -> Result<Node, String> {
    if values.len() >= MARKS as usize {
        return Err(format!("a template can hold {MARKS} values"));
    }
    if texts.iter().any(|t| t.contains(ours)) {
        return Err("a template cannot hold the characters U+100000 to U+10F17F".into());
    }
    let mut src = String::new();
    for (i, t) in texts.iter().enumerate() {
        src.push_str(t);
        if i < values.len() {
            src.push(mark(i));
        }
    }
    let src = put_text(&dedent(&src), values);
    let parsed = super::parse_full_with_inline(&src, &crate::script::global_inline());
    if let Some(e) = parsed.errors.first() {
        return Err(format!("line {} of the template: {}", e.line, e.msg.chars().filter(|c| !ours(*c)).collect::<String>()));
    }
    let mut tree = parsed.tree;
    fill(&mut tree, values)?;
    super::passes::disable_tasks(&mut tree);
    no_drafts(&mut tree);
    Ok(unwrap(tree))
}

/// Whether what a template shows flows in a sentence: one paragraph of text, with its values left out of account.
pub(crate) fn flows(texts: &[&str]) -> bool {
    let holes = vec![vec![Node::text("x")]; texts.len().saturating_sub(1)];
    match build(texts, &holes) {
        Ok(Node::Fragment(kids)) => !kids.iter().any(super::block::is_block),
        Ok(node) => !super::block::is_block(&node),
        Err(_) => false,
    }
}

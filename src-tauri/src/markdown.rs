//! Markdown, shown and nothing more. A note of type `text/markdown` is read by a
//! CommonMark parser (with tables, strikethrough and task lists) into the same
//! node tree as everything else, and so through the same allowlisted writer. It
//! takes part in nothing: no edges, no renames, no scripts, no inclusion.
//!
//! Raw HTML in it is shown as text. A link passes only as `http`, `https` or
//! `mailto`, and an image only as `http` or `https`; anything else leaves just its
//! text. A task box is drawn disabled: ticking it edits nothing.
//!
//! A Markdown *file* being viewed (see `mdview`) is read with a folder: an image whose address is a path is
//! looked for from there, and drawn as a placeholder when it is not found.

use std::collections::HashMap;
use std::path::Path;

use percent_encoding::percent_decode_str;
use pulldown_cmark::{Alignment, BrokenLink, CodeBlockKind, CowStr, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::node::Node;

enum Kind {
    El(&'static str, Vec<(String, String)>),
    Frag,
    Image(Option<Pic>),
    Table,
    TableHead,
}

struct Frame {
    kind: Kind,
    kids: Vec<Node>,
}

pub(crate) fn scheme_ok(url: &str, schemes: &[&str]) -> bool {
    let u = url.trim().to_ascii_lowercase();
    schemes.iter().any(|s| u.starts_with(s))
}

fn plain_text(nodes: &[Node], out: &mut String) {
    for n in nodes {
        match n {
            Node::Text(t) => out.push_str(t),
            Node::Fragment(c) => plain_text(c, out),
            Node::Element { children, .. } => plain_text(children, out),
        }
    }
}

/// What an image address came to.
enum Pic {
    Src(String),
    Missing(String),
}

/// A link label as the parser compares them: spaces collapsed, case folded.
pub fn label(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Whether `url` starts with a scheme (`data:`, `file:`). A single letter is a drive, not a scheme.
fn has_scheme(url: &str) -> bool {
    match url.find(':') {
        Some(i) => i > 1 && !url[..i].contains(['/', '\\', '.']) && url[..i].chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-'),
        None => false,
    }
}

/// An image address: a web one as it is; with a folder, a path to an image file (relative ones from the folder).
fn picture(url: &str, base: Option<&Path>) -> Option<Pic> {
    if scheme_ok(url, &["http://", "https://"]) {
        return Some(Pic::Src(url.to_string()));
    }
    let base = base?;
    let url = url.trim();
    if url.is_empty() || has_scheme(url) {
        return None;
    }
    let decoded = percent_decode_str(url).decode_utf8_lossy().to_string();
    let path = Path::new(&decoded);
    let full = if path.is_absolute() { path.to_path_buf() } else { base.join(path) };
    let full = full.to_string_lossy().to_string();
    if !crate::media::mime_of(&full).starts_with("image/") {
        return None;
    }
    Some(if Path::new(&full).is_file() { Pic::Src(crate::media::file_url(&full)) } else { Pic::Missing(url.to_string()) })
}

pub(crate) fn image_node(url: &str, alt: &str, base: Option<&Path>) -> Option<Node> {
    match picture(url, base)? {
        Pic::Missing(u) => Some(Node::el_attrs(
            "span",
            vec![("class", "image-missing".into()), ("title", u)],
            vec![Node::el_attrs("span", vec![("class", "image-missing-text".into())], vec![Node::text("image not found")])],
        )),
        Pic::Src(src) => Some(Node::el_attrs("img", vec![("src", src), ("alt", alt.to_string())], vec![])),
    }
}

pub(crate) fn resolve_disk_image(url: &str, base: Option<&Path>) -> Option<String> {
    let base = base?;
    let url = url.trim();
    if url.is_empty() || has_scheme(url) {
        return None;
    }
    let decoded = percent_encoding::percent_decode_str(url).decode_utf8_lossy().to_string();
    let path = Path::new(&decoded);
    let full = if path.is_absolute() { path.to_path_buf() } else { base.join(path) };
    let full_str = full.to_string_lossy().to_string();
    if !crate::media::mime_of(&full_str).starts_with("image/") {
        return None;
    }
    Some(full_str)
}

fn el(tag: &'static str) -> Kind {
    Kind::El(tag, Vec::new())
}

/// What a chunk of a longer file needs from the rest of it: the link definitions, by `label`.
pub type Defs = HashMap<String, (String, String)>;

pub fn to_node(src: &str) -> Node {
    to_node_with(src, None, None)
}

/// As `to_node`, for a file in the folder `base`, with the link definitions of the whole file when `src` is a part of it.
pub fn to_node_with(src: &str, base: Option<&Path>, defs: Option<&Defs>) -> Node {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut stack = vec![Frame { kind: Kind::Frag, kids: Vec::new() }];
    let mut aligns: Vec<Alignment> = Vec::new();
    let mut col = 0usize;
    let mut in_head = false;

    let broken = |link: BrokenLink| defs.and_then(|d| d.get(&label(&link.reference))).map(|(dest, title)| (CowStr::from(dest.clone()), CowStr::from(title.clone())));
    for event in Parser::new_with_broken_link_callback(src, options, Some(broken)) {
        match event {
            Event::Start(tag) => {
                let kind = match tag {
                    Tag::Paragraph => el("p"),
                    Tag::Heading { level, .. } => el(match level {
                        HeadingLevel::H1 => "h1",
                        HeadingLevel::H2 => "h2",
                        HeadingLevel::H3 => "h3",
                        HeadingLevel::H4 => "h4",
                        HeadingLevel::H5 => "h5",
                        HeadingLevel::H6 => "h6",
                    }),
                    Tag::BlockQuote(_) => el("blockquote"),
                    Tag::CodeBlock(kind) => {
                        let attrs = match kind {
                            CodeBlockKind::Fenced(lang) if !lang.trim().is_empty() => {
                                let name = lang.split_whitespace().next().unwrap_or("");
                                vec![("class".to_string(), format!("language-{name}"))]
                            }
                            _ => Vec::new(),
                        };
                        Kind::El("code", attrs)
                    }
                    Tag::HtmlBlock => el("pre"),
                    Tag::List(Some(1)) => el("ol"),
                    // a list that starts at another number says so
                    Tag::List(Some(n)) => Kind::El("ol", vec![("start".to_string(), n.to_string())]),
                    Tag::List(None) => el("ul"),
                    Tag::Item => el("li"),
                    Tag::Table(a) => {
                        aligns = a;
                        Kind::Table
                    }
                    Tag::TableHead => {
                        in_head = true;
                        col = 0;
                        Kind::TableHead
                    }
                    Tag::TableRow => {
                        col = 0;
                        el("tr")
                    }
                    Tag::TableCell => {
                        let style = match aligns.get(col) {
                            Some(Alignment::Left) => Some("text-align: left"),
                            Some(Alignment::Center) => Some("text-align: center"),
                            Some(Alignment::Right) => Some("text-align: right"),
                            _ => None,
                        };
                        col += 1;
                        Kind::El(if in_head { "th" } else { "td" }, style.map(|s| vec![("style".to_string(), s.to_string())]).unwrap_or_default())
                    }
                    Tag::Emphasis => el("em"),
                    Tag::Strong => el("strong"),
                    Tag::Strikethrough => el("del"),
                    Tag::Link { dest_url, title, .. } => {
                        if scheme_ok(&dest_url, &["http://", "https://", "mailto:"]) {
                            let mut attrs = vec![("href".to_string(), dest_url.to_string())];
                            if !title.is_empty() {
                                attrs.push(("title".to_string(), title.to_string()));
                            }
                            Kind::El("a", attrs)
                        } else {
                            Kind::Frag
                        }
                    }
                    Tag::Image { dest_url, .. } => Kind::Image(picture(&dest_url, base)),
                    _ => Kind::Frag,
                };
                stack.push(Frame { kind, kids: Vec::new() });
            }
            Event::End(end) => {
                let Frame { kind, kids } = stack.pop().expect("a start for every end");
                if matches!(end, TagEnd::TableHead) {
                    in_head = false;
                }
                let node = match kind {
                    Kind::El(tag, attrs) => {
                        let node = Node::Element { tag: tag.to_string(), attrs, children: kids };
                        // a fenced or indented block is `pre > code`
                        if tag == "code" && matches!(end, TagEnd::CodeBlock) {
                            Node::el("pre", vec![node])
                        } else {
                            node
                        }
                    }
                    Kind::Frag => Node::Fragment(kids),
                    Kind::Image(Some(Pic::Missing(url))) => Node::el_attrs("span", vec![("class", "image-missing".into()), ("title", url)], vec![Node::el_attrs("span", vec![("class", "image-missing-text".into())], vec![Node::text("image not found")])]),
                    Kind::Image(Some(Pic::Src(src))) => {
                        let mut alt = String::new();
                        plain_text(&kids, &mut alt);
                        Node::el_attrs("img", vec![("src", src), ("alt", alt)], vec![])
                    }
                    Kind::Image(None) => Node::Fragment(kids),
                    Kind::TableHead => Node::el("thead", vec![Node::el("tr", kids)]),
                    Kind::Table => {
                        let mut kids = kids.into_iter();
                        let mut parts = Vec::new();
                        if let Some(head) = kids.next() {
                            parts.push(head);
                        }
                        let rows: Vec<Node> = kids.collect();
                        if !rows.is_empty() {
                            parts.push(Node::el("tbody", rows));
                        }
                        Node::el("table", parts)
                    }
                };
                stack.last_mut().expect("the root stays").kids.push(node);
            }
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => stack.last_mut().expect("the root stays").kids.push(Node::text(t.to_string())),
            Event::Code(t) => stack.last_mut().expect("the root stays").kids.push(Node::el("code", vec![Node::text(t.to_string())])),
            Event::SoftBreak => stack.last_mut().expect("the root stays").kids.push(Node::text("\n")),
            Event::HardBreak => stack.last_mut().expect("the root stays").kids.push(Node::el("br", vec![])),
            Event::Rule => stack.last_mut().expect("the root stays").kids.push(Node::el("hr", vec![])),
            Event::TaskListMarker(done) => {
                let mut attrs = vec![("type", "checkbox".to_string()), ("disabled", String::new())];
                if done {
                    attrs.push(("checked", String::new()));
                }
                let kids = &mut stack.last_mut().expect("the root stays").kids;
                kids.push(Node::el_attrs("input", attrs, vec![]));
                kids.push(Node::text(" "));
            }
            _ => {}
        }
    }
    Node::Fragment(stack.pop().map(|f| f.kids).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::to_html;

    fn md(src: &str) -> String {
        to_html(&to_node(src))
    }

    #[test]
    fn commonmark_blocks_and_spans() {
        assert_eq!(md("# Title\n\nA **bold** and *italic* ~~gone~~ `code` word."), "<h1>Title</h1><p>A <strong>bold</strong> and <em>italic</em> <del>gone</del> <code>code</code> word.</p>");
        assert_eq!(md("> quoted\n\n---"), "<blockquote><p>quoted</p></blockquote><hr>");
        assert_eq!(md("- a\n- b\n  - c"), "<ul><li>a</li><li>b<ul><li>c</li></ul></li></ul>");
        assert_eq!(md("1. one\n2. two"), "<ol><li>one</li><li>two</li></ol>");
        assert_eq!(md("3. three\n4. four"), "<ol start=\"3\"><li>three</li><li>four</li></ol>");
        assert_eq!(md("0. zero\n1. one"), "<ol start=\"0\"><li>zero</li><li>one</li></ol>");
        assert_eq!(md("line one  \nline two"), "<p>line one<br>line two</p>");
        assert_eq!(md("###### six"), "<h6>six</h6>");
    }

    #[test]
    fn code_blocks_keep_their_text_and_their_language() {
        assert_eq!(md("```scheme\n(+ 1 2)\n```"), "<pre><code class=\"language-scheme\">(+ 1 2)\n</code></pre>");
        assert_eq!(md("    indented\n    code"), "<pre><code>indented\ncode</code></pre>");
        assert_eq!(md("```\n<b>*x*</b> & y\n```"), "<pre><code>&lt;b&gt;*x*&lt;/b&gt; &amp; y\n</code></pre>");
    }

    #[test]
    fn tables_have_a_head_a_body_and_alignment() {
        assert_eq!(
            md("| a | b |\n|:--|--:|\n| 1 | 2 |"),
            "<table><thead><tr><th style=\"text-align: left\">a</th><th style=\"text-align: right\">b</th></tr></thead>\
             <tbody><tr><td style=\"text-align: left\">1</td><td style=\"text-align: right\">2</td></tr></tbody></table>"
        );
        assert_eq!(md("| a |\n|---|"), "<table><thead><tr><th>a</th></tr></thead></table>");
    }

    #[test]
    fn task_boxes_are_drawn_and_cannot_be_ticked() {
        assert_eq!(
            md("- [ ] open\n- [x] done"),
            "<ul><li><input type=\"checkbox\" disabled=\"\"> open</li><li><input type=\"checkbox\" disabled=\"\" checked=\"\"> done</li></ul>"
        );
        assert!(!md("- [ ] open").contains("data-task"));
    }

    #[test]
    fn raw_html_is_text() {
        let h = md("<script>alert(1)</script>\n\nsome <b onclick=\"x()\">bold</b> <img src=x onerror=y>\n\n<div>\nblock\n</div>");
        assert!(!h.contains("<script") && !h.contains("<b ") && !h.contains("<img") && !h.contains("<div"), "{h}");
        assert!(h.contains("&lt;script&gt;alert(1)&lt;/script&gt;") && h.contains("&lt;b onclick="), "{h}");
    }

    #[test]
    fn only_web_and_mail_links_and_web_images_pass() {
        assert_eq!(md("[x](https://example.org \"t\")"), "<p><a href=\"https://example.org\" title=\"t\">x</a></p>");
        assert_eq!(md("[m](mailto:a@b.c) <https://auto.link>"), "<p><a href=\"mailto:a@b.c\">m</a> <a href=\"https://auto.link\">https://auto.link</a></p>");
        for bad in ["javascript:alert(1)", "JaVaScRiPt:alert(1)", "data:text/html,x", "other.md", "Some-Note", "/etc/passwd", "file:///x", "#frag"] {
            let h = md(&format!("[label]({bad})"));
            assert_eq!(h, "<p>label</p>", "{bad}: {h}");
        }
        // a destination with a space is not a link at all in CommonMark: it stays as typed
        assert_eq!(md("[label](Some Note)"), "<p>[label](Some Note)</p>");
        assert_eq!(md("![a pic](https://x.org/i.png)"), "<p><img src=\"https://x.org/i.png\" alt=\"a pic\"></p>");
        for bad in ["data:image/png;base64,AAAA", "pic.png", "javascript:x", "file:///x.png"] {
            assert_eq!(md(&format!("![alt text]({bad})")), "<p>alt text</p>", "{bad}");
        }
    }

    #[test]
    fn nothing_here_is_a_note_link_a_tag_or_a_script() {
        let h = md("[[Some Note]] <link to=\"Some Note\"/> <transclude note=\"x\"/> <script>(+ 1 2)</script> $x^2$");
        assert!(!h.contains("data-target") && !h.contains("<a "), "{h}");
        assert!(h.contains("[[Some Note]]") && h.contains("$x^2$"), "stays as typed: {h}");
    }

    #[test]
    fn nothing_but_text_and_no_panics_on_odd_input() {
        for src in ["", " ", "\n\n", "*", "**", "[", "](", "![", "|", "| a |", "```", "> ", "- ", "1.", "<", "&", "\u{0}", "# ", "~~", "`"] {
            let _ = md(src);
        }
        assert_eq!(md("a < b & c > d"), "<p>a &lt; b &amp; c &gt; d</p>");
    }
}

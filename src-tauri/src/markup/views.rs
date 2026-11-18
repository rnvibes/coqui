//! The built-in tags and what each renders as. A tag is one entry in
//! `REGISTRY`: how it lays out, how its body is read, and its view. A tag that
//! is not listed is stripped and its body kept, so a note never breaks because
//! a view is missing.

use super::bind::{canonical, excluded, TYPES};
use super::format::FORMATS;
use super::block::blocks;
use super::inline::inline;
use super::tag::{close_len, trim_newlines, OpenTag};
use super::{is_external, Ctx, LinkRef};
use crate::node::Node;

/// Everything a view is given about one tag in a note.
pub(super) struct View<'a, 'c> {
    pub tag: &'a OpenTag,
    /// Byte offset of the opening tag in the whole source.
    pub tag_abs: usize,
    pub body: &'a str,
    /// Byte offset of the body in the whole source.
    pub body_abs: usize,
    /// True for block layout, false when the tag flows in a paragraph.
    pub block: bool,
    pub ctx: &'a mut Ctx<'c>,
    pub depth: usize,
}

pub(super) type ViewFn = fn(View<'_, '_>) -> Node;

pub(super) struct TagDef {
    pub name: &'static str,
    /// Flows in the paragraph unless the note says otherwise.
    pub inline: bool,
    /// The body is read verbatim: no prose, no inner tags.
    pub raw: bool,
    /// No body: `<name .../>`.
    pub void: bool,
    pub view: ViewFn,
}

pub(super) static REGISTRY: &[TagDef] = &[
    TagDef { name: "link", inline: true, raw: false, void: false, view: link },
    TagDef { name: "image", inline: true, raw: false, void: true, view: image },
    TagDef { name: "audio", inline: true, raw: false, void: true, view: audio },
    TagDef { name: "video", inline: true, raw: false, void: true, view: video },
    TagDef { name: "code", inline: false, raw: true, void: false, view: code },
    TagDef { name: "script", inline: false, raw: true, void: false, view: script },
    TagDef { name: "interstitial-log", inline: false, raw: false, void: true, view: interstitial_log },
    TagDef { name: "math", inline: true, raw: true, void: false, view: math },
    TagDef { name: "transclude", inline: false, raw: false, void: true, view: transclude },
    TagDef { name: "input", inline: true, raw: false, void: true, view: input },
    TagDef { name: "view", inline: true, raw: false, void: true, view: view },
    TagDef { name: "hr", inline: false, raw: false, void: true, view: rule },
    // HTML's formatting tags: each reads as the element a script builds with `(tag ...)`, attributes and all
    TagDef { name: "h1", inline: false, raw: false, void: false, view: formatted },
    TagDef { name: "h2", inline: false, raw: false, void: false, view: formatted },
    TagDef { name: "h3", inline: false, raw: false, void: false, view: formatted },
    TagDef { name: "h4", inline: false, raw: false, void: false, view: formatted },
    TagDef { name: "h5", inline: false, raw: false, void: false, view: formatted },
    TagDef { name: "h6", inline: false, raw: false, void: false, view: formatted },
    TagDef { name: "p", inline: false, raw: false, void: false, view: formatted },
    TagDef { name: "summary", inline: false, raw: false, void: false, view: formatted },
    TagDef { name: "figcaption", inline: false, raw: false, void: false, view: formatted },
    TagDef { name: "span", inline: true, raw: false, void: false, view: formatted },
    TagDef { name: "div", inline: false, raw: false, void: false, view: container },
    TagDef { name: "section", inline: false, raw: false, void: false, view: container },
    TagDef { name: "article", inline: false, raw: false, void: false, view: container },
    TagDef { name: "aside", inline: false, raw: false, void: false, view: container },
    TagDef { name: "header", inline: false, raw: false, void: false, view: container },
    TagDef { name: "footer", inline: false, raw: false, void: false, view: container },
    TagDef { name: "main", inline: false, raw: false, void: false, view: container },
    TagDef { name: "blockquote", inline: false, raw: false, void: false, view: container },
    TagDef { name: "details", inline: false, raw: false, void: false, view: container },
    TagDef { name: "figure", inline: false, raw: false, void: false, view: container },
    TagDef { name: "ul", inline: false, raw: false, void: false, view: container },
    TagDef { name: "ol", inline: false, raw: false, void: false, view: container },
    TagDef { name: "li", inline: false, raw: false, void: false, view: container },
    TagDef { name: "pre", inline: false, raw: true, void: false, view: preformatted },
    TagDef { name: "br", inline: true, raw: false, void: true, view: line_break },
    TagDef { name: "em", inline: true, raw: false, void: false, view: formatted },
    TagDef { name: "strong", inline: true, raw: false, void: false, view: formatted },
    TagDef { name: "small", inline: true, raw: false, void: false, view: formatted },
    TagDef { name: "mark", inline: true, raw: false, void: false, view: formatted },
    TagDef { name: "sub", inline: true, raw: false, void: false, view: formatted },
    TagDef { name: "sup", inline: true, raw: false, void: false, view: formatted },
    TagDef { name: "del", inline: true, raw: false, void: false, view: formatted },
    TagDef { name: "ins", inline: true, raw: false, void: false, view: formatted },
];

pub(super) fn def(name: &str) -> Option<&'static TagDef> {
    REGISTRY.iter().find(|d| d.name == name)
}

/// The node for a tag. Registered tags render as their view. Any other tag is kept as a
/// `note-custom` node: the resolve pass expands it if a script of the note defines the tag
/// with `def-xml`, and otherwise strips it and keeps its body.
pub(super) fn build(tag: &OpenTag, tag_abs: usize, body: &str, body_abs: usize, block: bool, ctx: &mut Ctx, depth: usize) -> Node {
    let view = View { tag, tag_abs, body, body_abs, block, ctx, depth };
    match def(&tag.name) {
        Some(d) => {
            let node = (d.view)(view);
            // a tag that flows by default and was told to be a block stands in its own paragraph
            if block && d.inline && !super::block::is_block(&node) {
                return Node::el("p", vec![node]);
            }
            node
        }
        None => custom(view),
    }
}

/// Note a link target written in `attr`, returning it. None when missing or empty.
fn record(v: &mut View, attr: &str) -> Option<String> {
    let a = v.tag.attrs.iter().find(|a| a.name == attr)?;
    let value = a.value.as_deref()?.trim();
    if value.is_empty() {
        return None;
    }
    // the span is the target exactly, without the spaces around it, so a rename rewrites the target and keeps them
    let (mut start, mut end) = (v.tag_abs + a.vstart, v.tag_abs + a.vend);
    let raw = &v.ctx.full[start..end];
    start += raw.len() - raw.trim_start().len();
    end -= raw.len() - raw.trim_end().len();
    v.ctx.links.push(LinkRef { start, end, target: value.to_string() });
    Some(value.to_string())
}

fn needs(v: &mut View, what: &str) -> Node {
    let name = v.tag.name.clone();
    v.ctx.err(v.tag_abs, format!("<{name}> needs {what}"));
    Node::Fragment(vec![])
}

fn link(mut v: View) -> Node {
    let Some(to) = record(&mut v, "to") else {
        v.ctx.err(v.tag_abs, "<link> needs a to=\"...\" attribute naming a note or a web address");
        return Node::Fragment(inline(v.body, v.body_abs, v.ctx, v.depth, true));
    };
    let mut label = inline(v.body, v.body_abs, v.ctx, v.depth, true);
    if label.iter().all(|n| matches!(n, Node::Text(t) if t.trim().is_empty())) {
        label = vec![Node::text(to.clone())];
    }
    if is_external(&to) {
        Node::el_attrs("a", vec![("href", to)], label)
    } else {
        Node::el_attrs("a", vec![("data-target", to)], label)
    }
}

/// A file on disk named by `path`, as an absolute path: a leading `~/` is the home directory.
pub(crate) fn expand_path(path: &str) -> String {
    match (path.strip_prefix("~/"), std::env::var("HOME")) {
        (Some(rest), Ok(home)) => format!("{}/{rest}", home.trim_end_matches('/')),
        _ => path.to_string(),
    }
}

/// `<image>`, `<audio>` and `<video>`: the media is a file on disk (`path="..."`, which the page is served by
/// the `media` scheme), or, for an image, a web or relative `src`, or an image kept in the vault as a note
/// (`note="Title"`, which the resolve pass finds).
fn media(mut v: View, tag: &str, src_ok: bool) -> Node {
    let path = v.tag.get("path").map(str::trim).filter(|p| !p.is_empty()).map(expand_path);
    let src = v.tag.get("src").filter(|_| src_ok).map(str::to_string);
    let named = src_ok && v.tag.get("note").is_some_and(|n| !n.trim().is_empty());
    let mut attrs: Vec<(&str, String)> = Vec::new();
    if [path.is_some(), src.is_some(), named].iter().filter(|x| **x).count() > 1 {
        v.ctx.err(v.tag_abs, format!("<{tag}> takes one of a path, a src or a note"));
        return Node::Fragment(vec![]);
    }
    match (path, src) {
        (Some(path), None) => {
            if let Err(e) = std::fs::metadata(&path).and_then(|m| if m.is_file() { Ok(()) } else { Err(std::io::Error::other("not a file")) }) {
                v.ctx.err(v.tag_abs, format!("<{tag}> can't read {path}: {e}"));
                return Node::Fragment(vec![]);
            }
            attrs.push(("src", crate::media::file_url(&path)));
            if tag == "image" {
                // a file on disk can be brought into the vault: where this tag is, for the resolve pass to say whose it is
                v.ctx.imports.push(v.tag_abs);
                attrs.push(("data-import-at", v.tag_abs.to_string()));
            }
        }
        (None, Some(src)) => attrs.push(("src", src)),
        _ if named => {
            // the resolve pass finds the note and gives the image its address; the name is an edge, like a link's
            let title = record(&mut v, "note").unwrap_or_default();
            attrs.push(("data-note-image", title));
        }
        _ => {
            let what = if src_ok { "a path=\"...\", src=\"...\" or note=\"...\" attribute" } else { "a path=\"...\" attribute" };
            return needs(&mut v, what);
        }
    }
    if tag == "image" {
        attrs.push(("alt", v.tag.get("alt").unwrap_or("").to_string()));
    } else {
        attrs.push(("controls", String::new()));
    }
    for name in ["width", "height", "title"] {
        if let Some(value) = v.tag.get(name) {
            attrs.push((name, value.to_string()));
        }
    }
    if tag != "image" {
        for flag in ["loop", "muted"] {
            if v.tag.flag(flag) {
                attrs.push((flag, String::new()));
            }
        }
    }
    let element = if tag == "image" { "img" } else { tag };
    Node::el_attrs(element, attrs, vec![])
}

fn image(v: View) -> Node {
    media(v, "image", true)
}

fn audio(v: View) -> Node {
    media(v, "audio", false)
}

fn video(v: View) -> Node {
    media(v, "video", false)
}

/// `<hr/>`: a horizontal rule, between blocks.
fn rule(v: View) -> Node {
    Node::Element { tag: "hr".into(), attrs: plain_attrs(&v), children: vec![] }
}

/// The attributes written on a tag, as they are: the node writer keeps the ones an element may have, and `style` cleaned.
fn plain_attrs(v: &View) -> Vec<(String, String)> {
    v.tag.attrs.iter().filter(|a| !matches!(a.name.as_str(), "inline" | "block" | "whitespace")).map(|a| (a.name.clone(), a.value.clone().unwrap_or_default())).collect()
}

/// A tag whose body is blocks, like `div` and `ul`. Loose text at the start of the body is not wrapped in a paragraph, so that
/// `<div>hi</div>` is `(div "hi")` and `<li>x <ol>...</ol></li>` is `(li "x" (ol ...))`. A `<p>` the note wrote itself stays one.
fn container(v: View) -> Node {
    let (text, skipped) = trim_newlines(v.body);
    let mut kids = blocks(text, v.body_abs + skipped, v.ctx, v.depth);
    let wrote_p = text.trim_start().strip_prefix("<p").is_some_and(|rest| rest.starts_with(['>', ' ', '/', '\n', '\t']));
    if !wrote_p {
        if let Some(Node::Element { tag, attrs, children }) = kids.first_mut() {
            if tag == "p" && attrs.is_empty() {
                let lead = std::mem::take(children);
                kids.splice(0..1, lead);
            }
        }
    }
    Node::Element { tag: v.tag.name.clone(), attrs: plain_attrs(&v), children: kids }
}

/// `<pre>`: the body exactly as written, one newline after the open tag and one before the close dropped.
fn preformatted(v: View) -> Node {
    let (text, _) = trim_newlines(v.body);
    Node::Element { tag: "pre".into(), attrs: plain_attrs(&v), children: vec![Node::text(text)] }
}

fn line_break(v: View) -> Node {
    Node::Element { tag: "br".into(), attrs: plain_attrs(&v), children: vec![] }
}

fn transclude(mut v: View) -> Node {
    match record(&mut v, "note") {
        Some(note) => Node::Element { tag: "transclude".into(), attrs: vec![("note".into(), note)], children: vec![] },
        None => needs(&mut v, "a note=\"...\" attribute naming a note"),
    }
}

/// The verbatim body as a `<code>` element, with the attributes every raw tag shares.
fn verbatim(v: &View, class: Option<&str>) -> Node {
    let (text, _) = trim_newlines(v.body);
    let mut attrs = Vec::new();
    if let Some(c) = class {
        attrs.push(("class", c.to_string()));
    }
    if let Some(lang) = v.tag.get("lang").filter(|l| !l.is_empty()) {
        attrs.push(("class", format!("language-{lang}")));
    }
    if v.tag.flag("highlight") {
        attrs.push(("data-highlight", String::new()));
    }
    Node::el_attrs("code", attrs, vec![Node::text(text)])
}

fn code(v: View) -> Node {
    let node = verbatim(&v, None);
    if v.block {
        Node::el("pre", vec![node])
    } else {
        node
    }
}

pub(super) fn math_node(tex: &str, block: bool) -> Node {
    let attrs = vec![("class", "math".to_string()), ("data-math", tex.to_string())];
    Node::el_attrs(if block { "div" } else { "span" }, attrs, vec![Node::text(tex)])
}

/// TeX for KaTeX, which the page runs once it is drawn. The element holds the source
/// twice: as its text, which is what shows until KaTeX has run (or if it cannot), and as
/// `data-math`. Inline in the paragraph, or a display equation with the `block` flag.
fn math(mut v: View) -> Node {
    let (tex, _) = trim_newlines(v.body);
    if tex.trim().is_empty() {
        return needs(&mut v, "TeX between the tags, like <math>x^2</math>");
    }
    math_node(tex, v.block)
}

/// `<interstitial-log/>`: a place for the resolve pass to draw the note's log of the day, which needs the note. `sort` says
/// whether the entries run from the start of the day (`ascending`, the default) or from the end (`descending`): by time,
/// and by nothing else.
///
/// `date="YYYY-MM-DD"` is the day the log is for, `focus="false"` keeps the box from grabbing focus, and `disabled` takes
/// the box away (a bare `disabled` is `disabled="true"`): when there is a date and it is not today, or the note is more
/// than 24 hours old, the log is disabled by itself, unless `disabled="false"` says it is not.
fn interstitial_log(v: View) -> Node {
    let said = |value: Option<&str>| value.map_or("nothing".to_string(), |s| format!("\"{s}\""));
    let find = |name: &str| v.tag.attrs.iter().find(|a| a.name == name).map(|a| a.value.as_deref().map(str::trim));
    let descending = match find("sort") {
        None | Some(Some("ascending")) => false,
        Some(Some("descending")) => true,
        Some(other) => {
            v.ctx.err(v.tag_abs, format!("<interstitial-log> sort is \"ascending\" or \"descending\", not {}", said(other)));
            false
        }
    };
    let mut attrs = vec![("sort", if descending { "descending" } else { "ascending" }.to_string())];
    match find("date") {
        None => {}
        Some(Some(day)) if day.len() == 10 && day.parse::<jiff::civil::Date>().is_ok() => attrs.push(("date", day.to_string())),
        Some(other) => v.ctx.err(v.tag_abs, format!("<interstitial-log> date is a day written YYYY-MM-DD, not {}", said(other))),
    }
    match find("disabled") {
        None => {}
        Some(None | Some("" | "true")) => attrs.push(("disabled", "true".to_string())),
        Some(Some("false")) => attrs.push(("disabled", "false".to_string())),
        Some(other) => {
            v.ctx.err(v.tag_abs, format!("<interstitial-log> disabled is \"true\" or \"false\" (or written alone, for true), not {}", said(other)));
            attrs.push(("disabled", "true".to_string()));
        }
    }
    match find("focus") {
        None | Some(None | Some("" | "true")) => attrs.push(("focus", "true".to_string())),
        Some(Some("false")) => attrs.push(("focus", "false".to_string())),
        Some(other) => {
            v.ctx.err(v.tag_abs, format!("<interstitial-log> focus is \"true\" or \"false\" (or written alone, for true), not {}", said(other)));
            attrs.push(("focus", "true".to_string()));
        }
    }
    Node::el_attrs("note-interstitial-log", attrs, vec![])
}

/// The source, kept as a `note-script` node for the resolve pass to run. The
/// source itself is never shown. `<script draft>` makes text for the note, to be kept with a button, and
/// `disabled` (what a draft becomes once it has been) means it does not run.
fn script(v: View) -> Node {
    v.ctx.scripts.push(v.body_abs..v.body_abs + v.body.len());
    let (text, _) = trim_newlines(v.body);
    let mut attrs = vec![("source".to_string(), text.to_string())];
    if !v.block {
        // `<script inline>`: its result flows in the paragraph
        attrs.push(("inline".to_string(), "1".to_string()));
    }
    let disabled = v.tag.flag("disabled");
    if disabled {
        attrs.push(("disabled".to_string(), "1".to_string()));
    }
    if v.tag.flag("draft") {
        let body_end = v.body_abs + v.body.len();
        let end = body_end + close_len(&v.ctx.full[body_end..], "script").unwrap_or(0);
        v.ctx.drafts.push(super::Draft { open: v.tag_abs..v.tag_abs + v.tag.len, end, disabled });
        attrs.push(("draft".to_string(), "1".to_string()));
        attrs.push(("data-draft-at".to_string(), v.tag_abs.to_string()));
    }
    Node::Element { tag: "note-script".into(), attrs, children: vec![] }
}

/// A formatting element (`em`, `strong`, `small`, `mark`, `sub`, `sup`, `del`, `ins`): the element of its
/// own name around its body, read as inline text. No script runs for it. Its attributes go to the
/// element, where the node writer keeps the ones it allows (`class`, `style`, `title`, ...). `block`
/// gives it a paragraph of its own, and `whitespace` keeps the body's spaces and line breaks.
fn formatted(v: View) -> Node {
    let mut attrs: Vec<(String, String)> = Vec::new();
    for a in &v.tag.attrs {
        if !matches!(a.name.as_str(), "inline" | "block" | "whitespace") {
            attrs.push((a.name.clone(), a.value.clone().unwrap_or_default()));
        }
    }
    if v.tag.flag("whitespace") {
        // one `style` attribute: join with the one written on the tag, if any
        match attrs.iter_mut().find(|(k, _)| k == "style") {
            Some((_, style)) => *style = format!("{}; white-space: pre-wrap", style.trim_end().trim_end_matches(';')),
            None => attrs.push(("style".into(), "white-space: pre-wrap".into())),
        }
    }
    let kids = inline(v.body, v.body_abs, v.ctx, v.depth, true);
    Node::Element { tag: v.tag.name.clone(), attrs, children: kids }
}

/// A tag with no built-in view. Its body is read as `generic` reads it, and the tag
/// and its attributes are kept for the resolve pass.
fn custom(mut v: View) -> Node {
    if v.tag.name == "citation" {
        record(&mut v, "note");
    }
    let mut attrs = vec![("tag".to_string(), v.tag.name.clone())];
    if v.block {
        attrs.push(("block".to_string(), "1".to_string()));
    }
    if v.tag.flag("inline") {
        attrs.push(("inline".to_string(), "1".to_string()));
    }
    if v.tag.flag("block") {
        attrs.push(("force-block".to_string(), "1".to_string()));
    }
    for a in &v.tag.attrs {
        if let Some(value) = &a.value {
            attrs.push((format!("x:{}", a.name), value.clone()));
        } else if !matches!(a.name.as_str(), "inline" | "block" | "whitespace") {
            attrs.push((format!("flag:{}", a.name), "1".to_string()));
        }
    }
    Node::Element { tag: "note-custom".into(), attrs, children: vec![generic(v)] }
}

/// A tag with no view: its body, with the `whitespace` flag keeping every space.
fn generic(v: View) -> Node {
    if v.tag.flag("whitespace") {
        let kids = inline(v.body, v.body_abs, v.ctx, v.depth, true);
        let style = vec![("style", "white-space: pre-wrap".to_string())];
        return Node::el_attrs(if v.block { "div" } else { "span" }, style, kids);
    }
    if v.block {
        let (text, skipped) = trim_newlines(v.body);
        Node::Fragment(blocks(text, v.body_abs + skipped, v.ctx, v.depth))
    } else {
        Node::Fragment(inline(v.body, v.body_abs, v.ctx, v.depth, true))
    }
}

/// A control bound to a property or field of a note: the one in scope, or the
/// one `note="Title"` names. The checks that need only the tag are made here;
/// choosing the control needs the vault, so the tag is passed on as a
/// `note-input` node for the resolve pass.
fn input(mut v: View) -> Node {
    let bound = match v.tag.get("bind") {
        Some(b) => canonical(b),
        None => Err("bind names what to show: title, content, created, modified, id, or a field's name".into()),
    };
    if let Err(why) = bound {
        return needs(&mut v, &format!("a bind=\"...\" attribute: {why}"));
    }
    if v.tag.get("note").is_some() && record(&mut v, "note").is_none() {
        return needs(&mut v, "a note=\"...\" that names a note, or no note attribute for the current note");
    }
    let kind = v.tag.get("type");
    if let Some(t) = kind.filter(|t| !TYPES.contains(t)) {
        let msg = match excluded(t) {
            Some(why) => format!("<input> cannot be type `{t}`: {why}"),
            None => format!("<input> has no type `{t}`; use one of {}", TYPES.join(", ")),
        };
        v.ctx.err(v.tag_abs, msg);
    }
    let sliding = matches!(kind, Some("slider" | "range"));
    // numbers and sliders take numeric limits; dates and the rest take whatever the browser reads
    if sliding || kind == Some("number") {
        let number = |name: &str| v.tag.get(name).is_none_or(|x| x.trim().parse::<f64>().is_ok());
        if let Some(bad) = ["min", "max", "step"].into_iter().find(|n| !number(n)) {
            let msg = format!("<input> {bad} must be a number");
            v.ctx.err(v.tag_abs, msg);
        }
    }
    if sliding && (v.tag.get("min").is_none() || v.tag.get("max").is_none()) {
        v.ctx.err(v.tag_abs, "a slider needs min=\"...\" and max=\"...\"");
    }
    if matches!(kind, Some("dropdown" | "radio")) && v.tag.get("options").is_none_or(|o| o.split(',').all(|x| x.trim().is_empty())) {
        v.ctx.err(v.tag_abs, "a dropdown or radio group needs options=\"a, b, c\"");
    }
    let keep = ["bind", "note", "type", "min", "max", "step", "options", "rows", "placeholder", "pattern", "minlength", "maxlength", "required"];
    let attrs = v.tag.attrs.iter().filter(|a| keep.contains(&a.name.as_str())).map(|a| (a.name.clone(), a.value.clone().unwrap_or_default())).collect();
    Node::Element { tag: "note-input".into(), attrs, children: vec![] }
}

/// Show a field or property of a note, read-only. `note` names the note (default:
/// the current one) and `field` what to show (default: its content); at least
/// one must be given. The tag is passed on as a `note-view` node for the
/// resolve pass, with its layout, since only the vault knows the value.
fn view(mut v: View) -> Node {
    let (note, field) = (v.tag.get("note"), v.tag.get("field"));
    if note.is_none() && field.is_none() {
        return needs(&mut v, "a note=\"...\" (to show its content), a field=\"...\" (of the current note), or both");
    }
    if note.is_some() && record(&mut v, "note").is_none() {
        return needs(&mut v, "a note=\"...\" that names a note, or no note attribute for the current note");
    }
    if let Some(Err(why)) = field.map(canonical) {
        return needs(&mut v, &format!("a field=\"...\" that names a field or property: {why}"));
    }
    if let Some(f) = v.tag.get("format").map(str::trim).filter(|f| !FORMATS.contains(f)) {
        let msg = format!("<view> has no format `{f}`; use one of {}", FORMATS.join(", "));
        v.ctx.err(v.tag_abs, msg);
    }
    if v.tag.get("digits").is_some_and(|d| !d.trim().parse::<u8>().is_ok_and(|n| n <= 20)) {
        v.ctx.err(v.tag_abs, "<view> digits must be a whole number from 0 to 20");
    }
    let mut attrs: Vec<(String, String)> = ["note", "field", "format", "digits"]
        .into_iter()
        .filter_map(|k| Some((k.to_string(), v.tag.get(k)?.to_string())))
        .collect();
    attrs.push(("block".into(), if v.block { "1" } else { "" }.into()));
    Node::Element { tag: "note-view".into(), attrs, children: vec![] }
}

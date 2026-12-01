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

use crate::node::{attr_ok, src_ok, url_ok, Node, VOID};

/// A node a script holds. Opaque to Scheme: it can be passed around and put in
/// another node, nothing more.
#[derive(Clone, Debug, Steel)]
pub struct NodeVal(pub Node);

/// A note's content as text, with the title of the note it came from: what `(note-field n 'content)` gives, so that
/// `render` reads it as that note. An empty title is the note in scope.
#[derive(Clone, Debug, Steel)]
pub struct Markup {
    pub text: String,
    pub note: String,
}

/// Form controls are made by `<input>` and its bindings, not by scripts, and
/// `select` is for queries.
/// `data` is what a `<view>` of a field writes; it is not a script function, so `data` stays free as a name in scripts.
#[cfg(test)]
const NOT_BUILT: &[&str] = &["input", "select", "option", "textarea", "label", "audio", "video", "data"];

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
        other => match (NodeVal::from_steelval(other), Markup::from_steelval(other)) {
            (Ok(NodeVal(node)), _) => out.push(node),
            (_, Ok(m)) => out.push(Node::text(m.text)),
            _ => return fail(format!("{other} cannot be put on a page; use a string, a number or a node")),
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
    let (mut attrs, kids) = parts(args)?;
    let mut bind_prop: Option<String> = None;
    // `:note "Title"` on a bound control: the control is bound to that note's field, not to the note the script is in
    let mut bind_note: Option<String> = None;
    let is_form_control = matches!(tag, "input" | "select");
    let mut i = 0;
    while i < attrs.len() {
        let (name, value) = &attrs[i];
        if is_form_control && name == "bind" {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return fail(format!("<{tag}> :bind needs a field name"));
            }
            bind_prop = Some(trimmed.to_string());
            attrs.remove(i);
            continue;
        }
        if is_form_control && name == "note" {
            let title = value.trim();
            if title.is_empty() {
                return fail(format!("<{tag}> :note needs the title of a note"));
            }
            bind_note = Some(title.to_string());
            attrs.remove(i);
            continue;
        }
        if !attr_ok(name) {
            return fail(format!("<{tag}> has no attribute `{name}`"));
        }
        if name == "href" && !url_ok(value) {
            return fail(format!("`{value}` is not a web, mail or relative address"));
        }
        if name == "src" && !src_ok(value) {
            return fail(format!("({tag} :src \"{value}\") shows nothing from the web: import it into a note, and show it with (image \"Title\")"));
        }
        i += 1;
    }
    if bind_note.is_some() && bind_prop.is_none() {
        return fail(format!("<{tag}> :note names the note a :bind field belongs to, so it needs :bind too"));
    }
    if let Some(prop) = bind_prop {
        let note_id = match &bind_note {
            Some(title) => match crate::script::load_note_by_title(title).map(|n| n.id).filter(|id| !id.is_empty()) {
                Some(id) => id,
                None => return fail(format!("no note titled \"{title}\"")),
            },
            None => crate::script::current_note_id().unwrap_or_default(),
        };
        let data_bind = if matches!(prop.as_str(), "title" | "content") {
            prop
        } else {
            format!("fields.{prop}")
        };
        attrs.push(("data-bind".into(), data_bind));
        attrs.push(("data-note".into(), note_id));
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

/// `(image "Title")`, `(image :path "~/a.png")`, and `(audio ...)` the same way: an image or a sound kept in a note, or in
/// a file on disk. Nothing is fetched from the web: a picture from there is imported into a note first. `:alt`, `:width`,
/// `:height` and `:title` are kept; a sound also takes `:loop` and `:muted`.
fn media(tag: &str, args: &[SteelVal]) -> SteelResult<NodeVal> {
    let (attrs, kids) = parts(args)?;
    let mut title = match kids.as_slice() {
        [] => None,
        [Node::Text(t)] => Some(t.clone()),
        _ => return fail(format!("({tag}) takes one title, the note the {tag} is kept in")),
    };
    let mut path = None;
    let mut kept: Vec<(String, String)> = Vec::new();
    let (mut width, mut height) = (None, None);
    for (name, value) in attrs {
        match name.as_str() {
            "note" => title = Some(value),
            "path" => path = Some(value),
            "src" => return fail(format!("({tag}) shows nothing from the web: import it into a note, and give that note's title")),
            "alt" if tag == "image" => kept.push((name, value)),
            "loop" | "muted" if tag == "audio" => kept.push((name, value)),
            // its size, as CSS has it, as `<image width="50%">` takes it (see rana's size_style)
            "width" => width = Some(value),
            "height" => height = Some(value),
            "title" => kept.push((name, value)),
            other => return fail(format!("({tag}) has no attribute `{other}`")),
        }
    }
    let title = title.filter(|t| !t.trim().is_empty());
    let mut out: Vec<(String, String)> = match (title, path) {
        (Some(t), None) => vec![(format!("data-note-{tag}"), t)],
        (None, Some(p)) => {
            let p = crate::markup::expand_path(p.trim());
            if !std::path::Path::new(&p).is_absolute() {
                return fail(format!("({tag}) needs an absolute path (or one starting with ~/), not {p}"));
            }
            if !std::path::Path::new(&p).is_file() {
                return fail(format!("({tag}) can't read {p}: there is no such file"));
            }
            vec![("src".into(), crate::media::file_url(&p))]
        }
        (None, None) => return fail(format!("({tag}) needs a note's title or :path")),
        _ => return fail(format!("({tag}) takes a note's title or a :path, not both")),
    };
    if tag == "image" && !kept.iter().any(|(k, _)| k == "alt") {
        out.push(("alt".into(), String::new()));
    }
    if tag == "audio" {
        out.push(("controls".into(), String::new()));
    }
    out.extend(kept);
    match rana::node::size_style(width.as_deref(), height.as_deref()) {
        Ok(style) if style.is_empty() => {}
        Ok(style) => out.push(("style".into(), style)),
        Err(why) => return fail(format!("({tag}): {why}")),
    }
    count(1)?;
    let element = if tag == "image" { "img" } else { tag };
    Ok(NodeVal(Node::Element { tag: element.into(), attrs: out, children: vec![] }))
}

/// `(view :note "Vegeta" :field 'power-level fallback ...)`, as `<view note="Vegeta" field="power-level">fallback</view>`
/// writes it: the note is the one in scope when it is "" or "self", and the field is the content of another note when it
/// is "". The note in scope with no field shows only the fallback. It is shown when the page is resolved.
fn view(note: String, field: String, fallback: SteelVal) -> SteelResult<SteelVal> {
    use steel::rvals::IntoSteelVal;
    let mut kids = Vec::new();
    content(&fallback, &mut kids)?;
    let (note, field) = (note.trim(), field.trim());
    let is_self = note.is_empty() || note == "self";
    count(1)?;
    if is_self && field.is_empty() {
        return NodeVal(Node::Fragment(kids)).into_steelval();
    }
    let field = if field.is_empty() { "content" } else { field };
    let mut attrs = Vec::new();
    if !is_self {
        attrs.push(("note".to_string(), note.to_string()));
    }
    attrs.push(("field".to_string(), field.to_string()));
    attrs.push(("block".to_string(), if field == "content" { "1" } else { "" }.to_string()));
    NodeVal(Node::Element { tag: "note-view".into(), attrs, children: kids }).into_steelval()
}

/// `@{text ${expr}}`, as the dialect writes it: the texts and the values, taking turns. `#f` shows nothing.
fn markup_value(args: &[SteelVal]) -> SteelResult<SteelVal> {
    use steel::rvals::IntoSteelVal;
    let (mut texts, mut values): (Vec<&str>, Vec<Vec<Node>>) = (Vec::new(), Vec::new());
    for (i, arg) in args.iter().enumerate() {
        match arg {
            SteelVal::StringV(s) if i % 2 == 0 => texts.push(s.as_str()),
            SteelVal::BoolV(false) => values.push(vec![]),
            other => {
                let mut nodes = Vec::new();
                content(other, &mut nodes)?;
                values.push(nodes);
            }
        }
    }
    let node = match crate::markup::literal(&texts, &values) {
        Ok(node) => node,
        Err(why) => return fail(why),
    };
    count(size(&node))?;
    NodeVal(node).into_steelval()
}

fn size(node: &Node) -> usize {
    match node {
        Node::Text(_) => 1,
        Node::Fragment(kids) => kids.iter().map(size).sum(),
        Node::Element { children, .. } => 1 + children.iter().map(size).sum::<usize>(),
        Node::Rana(r) => 1 + crate::tree::kids(r).map(size).sum::<usize>(),
    }
}

/// `(render markup)`: markup made into page, with its scripts run and its views shown. Markup from `note-field` is read
/// as the note it came from, which is that note's `<view>`; text is read as the note in scope.
fn render(v: SteelVal) -> SteelResult<SteelVal> {
    use steel::rvals::IntoSteelVal;
    count(1)?;
    if let Ok(m) = Markup::from_steelval(&v) {
        return view(m.note, "content".into(), SteelVal::ListV(vec![].into()));
    }
    match v {
        SteelVal::StringV(s) => NodeVal(Node::el_attrs("note-markup", vec![("source", s.to_string())], vec![])).into_steelval(),
        SteelVal::BoolV(false) | SteelVal::Void => NodeVal(Node::Fragment(vec![])).into_steelval(),
        other => fail(format!("render: {other} is not markup; give it text, or what (note-field ...) gives")),
    }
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
    "h1", "h2", "h3", "h4", "h5", "h6", "p", "div", "span", "section", "article", "aside", "header", "footer", "main", "nav", "ul", "ol", "li", "dl", "dt", "dd", "table", "thead", "tbody", "tr",
    "th", "td", "a", "img", "strong", "em", "code", "pre", "blockquote", "sub", "sup", "small", "mark", "del", "ins", "kbd", "cite", "progress", "br", "hr",
    "details", "summary", "figure", "figcaption",
];

fn citation_fields_from_script(attrs: &[(String, String)]) -> Option<crate::citation::Citation> {
    let title = attrs.iter().find(|(k, _)| k == "note").map(|(_, v)| v.trim())?;
    if title.is_empty() {
        return None;
    }
    let note = crate::script::load_note_by_title(title)?;
    let text = |v: &crate::script::Val| match v {
        crate::script::Val::Text(s) => s.clone(),
        crate::script::Val::Number(n) => n.to_string(),
        crate::script::Val::Bool(b) => b.to_string(),
        crate::script::Val::Time { start, .. } => start.clone(),
    };
    let fields: Vec<(String, String)> = note.fields.iter().filter_map(|(k, vals)| vals.first().map(|v| (k.clone(), text(v)))).collect();
    Some(crate::citation::Citation::from_note_fields(&note.title, fields.iter().map(|(k, v)| (k.as_str(), v.as_str()))))
}

fn ui_element(name: &str, args: &[SteelVal]) -> SteelResult<NodeVal> {
    let (attrs, kids) = parts(args)?;
    count(1 + kids.len())?;
    let backlinks = if name == "backlinks" {
        crate::script::current_backlinks()
    } else {
        Vec::new()
    };
    let citation = if name == "citation" {
        citation_fields_from_script(&attrs)
    } else {
        None
    };
    let Some(node) = crate::markup::build_from_scheme(name, &attrs, kids, backlinks, citation) else {
        return fail(format!("unknown UI primitive `{name}`"));
    };
    Ok(NodeVal(node))
}

macro_rules! ui_constructors {
    ($($name:literal),* $(,)?) => {
        &[$((
            $name,
            {
                fn build(args: &[SteelVal]) -> SteelResult<SteelVal> {
                    use steel::rvals::IntoSteelVal;
                    ui_element($name, args)?.into_steelval()
                }
                build as Constructor
            },
        )),*]
    };
}

/// Built-in UI primitives available directly as Scheme constructors in `<script>`.
const UI_CONSTRUCTORS: &[(&str, Constructor)] = ui_constructors![
    "callout", "well", "card", "banner", "quote", "toggle", "columns", "col",
    "tabs", "tab", "spoiler", "badge", "pill", "kbd", "progress", "stat",
    "backlinks", "toc", "citation",
];

macro_rules! aliased_constructors {
    ($(($name:literal, $tag:literal)),* $(,)?) => {
        &[$((
            $name,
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

/// Namespaced HTML form constructors so `select` stays free for queries and `<input>` stays distinct.
const HTML_CONSTRUCTORS: &[(&str, Constructor)] = aliased_constructors![
    ("html:select", "select"),
    ("html:option", "option"),
    ("html:input", "input"),
    ("html:label", "label"),
];

fn link_value(args: &[SteelVal]) -> SteelResult<SteelVal> {
    use steel::rvals::IntoSteelVal;
    link(args)?.into_steelval()
}

fn image_value(args: &[SteelVal]) -> SteelResult<SteelVal> {
    use steel::rvals::IntoSteelVal;
    media("image", args)?.into_steelval()
}

fn audio_value(args: &[SteelVal]) -> SteelResult<SteelVal> {
    use steel::rvals::IntoSteelVal;
    media("audio", args)?.into_steelval()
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
    for (tag, f) in HTML_CONSTRUCTORS {
        engine.register_value(tag, SteelVal::FuncV(*f));
    }
    for (tag, f) in UI_CONSTRUCTORS {
        engine.register_value(tag, SteelVal::FuncV(*f));
    }
    engine.register_value("__rana", SteelVal::FuncV(markup_value));
    engine.register_value("link", SteelVal::FuncV(link_value));
    engine.register_value("image", SteelVal::FuncV(image_value));
    engine.register_value("audio", SteelVal::FuncV(audio_value));
    engine.register_fn("node?", |v: SteelVal| NodeVal::from_steelval(&v).is_ok());
    engine.register_fn("__view", view);
    engine.register_fn("render", render);
    engine.register_fn("__markup", |text: String, note: String| Markup { text, note });
    engine.register_fn("markup?", |v: SteelVal| Markup::from_steelval(&v).is_ok());
    engine.register_fn("markup-text", |m: Markup| m.text);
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

    #[test]
    fn an_image_is_never_loaded_from_the_web() {
        let img = |src: &str| element("img", &[SteelVal::SymbolV("#:src".into()), SteelVal::StringV(src.into())]);
        for web in ["https://example.com/a.png", "//example.com/a.png"] {
            let err = img(web).unwrap_err().to_string();
            assert!(err.contains("import it into a note"), "{web}: {err}");
        }
        assert!(img("media://localhost/note/x").is_ok());
        let image = |k: &str, v: &str| media("image", &[SteelVal::SymbolV(format!("#:{k}").into()), SteelVal::StringV(v.into())]);
        assert!(image("src", "https://example.com/a.png").unwrap_err().to_string().contains("import it into a note"));
    }

    #[test]
    fn an_images_size_is_css_as_the_tag_takes_it() {
        use crate::node::to_html;
        let s = |v: &str| SteelVal::StringV(v.into());
        let k = |v: &str| SteelVal::SymbolV(format!("#:{v}").into());
        let NodeVal(node) = media("image", &[k("note"), s("Pic"), k("width"), s("320"), k("height"), s("40vh")]).unwrap();
        assert_eq!(to_html(&node), r#"<img data-note-image="Pic" alt="" style="width: 320px; height: 40vh">"#);
        assert!(media("image", &[k("note"), s("Pic"), k("width"), s("url(x)")]).is_err());
    }

    #[test]
    fn namespaced_html_form_constructors_build_their_elements() {
        use crate::node::to_html;
        let mut engine = Engine::new_sandboxed();
        register(&mut engine);
        let vals = engine
            .run(r#"(html:label #:for "pick" "Pick " (html:select #:id "pick" (html:option #:value "a" #:selected #t "A")) (html:input #:type "number" #:name "sz" #:value "12"))"#)
            .unwrap();
        let node = as_node(vals.last().unwrap()).unwrap();
        assert_eq!(
            to_html(&node),
            r#"<label for="pick">Pick <select id="pick"><option value="a" selected="">A</option></select><input type="number" name="sz" value="12"></label>"#
        );
    }
}

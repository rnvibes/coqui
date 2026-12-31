//! What the model is given of a post: its calls run, its braces and views filled, its media found, from what it may see.

use super::*;

/// The most text one `@(...)` may put in what is sent to the model.
pub fn max_expansion_bytes(context_window: u32) -> usize {
    (context_window as usize).saturating_mul(2).clamp(4_096, 65_536)
}

/// Run each `@(...)` in text sent to the model where it stands, and put what it gives in its place, as text: a note it
/// shows is the note's text as written (`@(note "Vegeta")`), a field its value, a tool's answer the answer. It sees only
/// the notes the model may (see `LlmVault`), and `*self*` is the chat, `chat_id`. `\@(` stays `@(`, as text; an `@(` never closed is text.
/// `{{Note::field}}` is the text of the field, outside code and math.
pub fn expand_calls(conn: &Connection, chat_id: Option<&str>, input: &str, context_window: u32) -> String {
    let (text, media) = expand_calls_with_media(conn, chat_id, input, context_window);
    let mut media = media.into_iter();
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match (c, c == CALL_MEDIA) {
            (_, true) => out.push_str(&format!("[{}]", media.next().map(|m| m.label).unwrap_or_default())),
            (c, false) => out.push(c),
        }
    }
    out
}

/// Where a picture or a sound written in a post stands, in the text for the model: a tag `<image note="X"/>`.
pub(super) const TAG_MEDIA: char = '\u{1}';

/// Where a picture or a sound a call gives stands: `@(image "X")`.
pub(super) const CALL_MEDIA: char = '\u{2}';

/// A picture or a sound a call gives, for the model: kept in a note, or in a file.
pub(super) struct CallMedia {
    label: String,
    note: Option<String>,
    path: Option<String>,
}

/// `expand_calls`, with the pictures and sounds the calls give, each where it stands marked `CALL_MEDIA`.
pub(super) fn expand_calls_with_media(conn: &Connection, chat_id: Option<&str>, input: &str, context_window: u32) -> (String, Vec<CallMedia>) {
    let mut media = Vec::new();
    let inner = ConnVault::new(conn);
    let vault = LlmVault { inner: &inner };
    let out = expand(&vault, chat_id, input, max_expansion_bytes(context_window), true, 0, &mut media);
    (out, media)
}

/// `acts` is whether the calls may act: those a person wrote in a post may, and those of a note it transcludes only show.
pub(super) fn expand(vault: &LlmVault, scope: Option<&str>, input: &str, max_bytes: usize, acts: bool, depth: usize, media: &mut Vec<CallMedia>) -> String {
    let verbatim = if input.contains("{{") { verbatim_ranges(input) } else { Vec::new() };
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let rest = &input[i..];
        if rest.starts_with("\\@(") {
            out.push_str("@(");
            i += 3;
            continue;
        }
        let literal = || verbatim.iter().any(|r| r.contains(&i));
        if rest.starts_with("\\{{") && !literal() {
            out.push_str("{{");
            i += 3;
            continue;
        }
        if rest.starts_with("@(") {
            if let Some(len) = rana::markup::inline::sexpr_len(&rest[1..]) {
                let expr = &rest[1..1 + len];
                let given = if acts { crate::script::eval_acting(expr, vault, scope) } else { crate::script::eval(expr, vault, scope) };
                let text = match given {
                    Ok(crate::script::Shown::Text(t)) => t,
                    Ok(crate::script::Shown::Page(node)) => {
                        let mut t = String::new();
                        model_text(&node, vault, max_bytes, &mut t, media);
                        t
                    }
                    Err(err) => format!("({expr} failed: {err})"),
                };
                if text.len() > max_bytes {
                    out.push_str(&format!("({expr} gives more than the size limit)"));
                } else {
                    out.push_str(&text);
                }
                i += 1 + len;
                continue;
            }
        }
        if rest.starts_with("{{") && !literal() {
            match transclusion(rest) {
                Some(Ok(t)) => {
                    let written = &rest[..t.len];
                    match transcluded(vault, scope, written, &t, max_bytes, depth, media) {
                        Some(text) if text.len() > max_bytes => out.push_str(&format!("({written} gives more than the size limit)")),
                        Some(text) => out.push_str(&text),
                        // what names nothing the model may read is text: code of other languages is written so too
                        None => out.push_str(written),
                    }
                    i += t.len;
                    continue;
                }
                Some(Err(why)) => out.push_str(&format!("({why}) ")),
                None => {}
            }
            out.push_str("{{");
            i += 2;
            continue;
        }
        let c = rest.chars().next().unwrap_or_default();
        out.push(c);
        i += c.len_utf8().max(1);
    }
    out
}

/// What a `{{Note::field}}` of a post is to the model: the text of the note or the field, with its own calls run, for
/// which `*self*` is that note. None when there is no such thing.
pub(super) fn transcluded(vault: &LlmVault, scope: Option<&str>, written: &str, t: &Transclusion, max_bytes: usize, depth: usize, media: &mut Vec<CallMedia>) -> Option<String> {
    let id = match t.title(written) {
        Some(title) => vault.load(title)?.id,
        None => scope?.to_string(),
    };
    let note = vault.note_data(&id)?;
    if t.field.is_empty() && crate::content_type::is_media(&note.content_type) {
        return Some(format!("(note {} is media; name a field of it to read)", note.title));
    }
    if let Some((_, shown)) = crate::markup::built_in(&t.field, &id, vault) {
        return Some(shown);
    }
    let prop = rana::markup::bind::canonical(if t.field.is_empty() { "content" } else { &t.field }).ok()?;
    let text = vault.value(&id, &prop)?;
    // a note that is the chat itself, or that comes round to itself, is as it is written
    if depth >= 4 || (prop == "content" && scope == Some(id.as_str())) || !(prop != "content" || crate::content_type::is_markup(&note.content_type)) {
        return Some(text);
    }
    if text.len() > max_bytes {
        return Some(text);
    }
    Some(crate::script::with_params(t.params.clone(), || expand(vault, Some(&id), &text, max_bytes, false, depth + 1, media)))
}

/// Where a post is code or math, in which `{{` is text.
pub(super) fn verbatim_ranges(text: &str) -> Vec<std::ops::Range<usize>> {
    let (mut out, mut i) = (Vec::new(), 0);
    while let Some(at) = text[i..].find(['`', '$', '\\', '@']).map(|p| p + i) {
        let rest = &text[at..];
        i = match rest.as_bytes()[0] {
            b'`' => {
                let ticks = rest.bytes().take_while(|b| *b == b'`').count();
                match rest[ticks..].find(&rest[..ticks]) {
                    Some(close) => at + 2 * ticks + close,
                    // a fence that is not closed yet is code to the end
                    None if ticks >= 3 => text.len(),
                    None => {
                        i = at + ticks;
                        continue;
                    }
                }
            }
            b'$' => match rana::markup::inline::dollar_math_len(rest) {
                Some(len) => at + len,
                None => {
                    i = at + 1;
                    continue;
                }
            },
            b'@' => {
                i = at + 1 + rest[1..].starts_with('(').then(|| rana::markup::inline::sexpr_len(&rest[1..])).flatten().unwrap_or(0);
                continue;
            }
            // the escaped character, which may be one of these
            _ => {
                i = at + 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
                continue;
            }
        };
        out.push(at..i);
    }
    out
}

/// A page from `@(...)` as text for the model: a note shown is its text as written, a field its value. A picture or a
/// sound is put in `media`, and marked where it stands.
pub(super) fn model_text(node: &crate::node::Node, vault: &dyn Vault, max_bytes: usize, out: &mut String, media: &mut Vec<CallMedia>) {
    use crate::node::Node;
    match node {
        Node::Text(t) => out.push_str(t),
        Node::Fragment(kids) => kids.iter().for_each(|k| model_text(k, vault, max_bytes, out, media)),
        Node::Rana(r) => {
            let crate::node::Rana::Task { done, .. } = &**r;
            out.push_str(if *done { "[x] " } else { "[ ] " });
            crate::tree::kids(r).for_each(|k| model_text(k, vault, max_bytes, out, media));
        }
        Node::Element { tag, attrs, children } => {
            let attr = |name: &str| attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
            match tag.as_str() {
                "note-view" => {
                    let title = attr("note").unwrap_or("self");
                    let field = attr("field").filter(|f| !f.is_empty()).unwrap_or("content");
                    let Some(loaded) = vault.load(title) else {
                        out.push_str(&format!("(note {title}) does not exist."));
                        return;
                    };
                    if field == "content" && crate::content_type::is_media(&loaded.content_type) {
                        out.push_str(&format!("(note {title}) is media; name a field of it to read"));
                        return;
                    }
                    if let Some((_, shown)) = crate::markup::built_in(field, &loaded.id, vault) {
                        return out.push_str(&shown);
                    }
                    let prop = rana::markup::bind::canonical(field).unwrap_or_else(|_| format!("fields.{field}"));
                    match if prop == "content" { Some(loaded.content) } else { vault.value(&loaded.id, &prop) } {
                        Some(text) => out.push_str(&text),
                        None => out.push_str(&format!("(note {title}) does not have a field `:{field}` to read from")),
                    }
                }
                "note-markup" => out.push_str(attr("source").unwrap_or_default()),
                "img" | "audio" => {
                    let kind = if tag == "img" { "image" } else { "audio" };
                    if let Some(title) = attr(&format!("data-note-{kind}")) {
                        match vault.load(title) {
                            Some(l) if crate::content_type::is_media(&l.content_type) => {
                                media.push(CallMedia { label: format!("{kind}: {title}"), note: Some(title.to_string()), path: None });
                                out.push(CALL_MEDIA);
                            }
                            Some(_) => out.push_str(&format!("(note {title}) is not media.")),
                            None => out.push_str(&format!("(note {title}) does not exist.")),
                        }
                    } else if let Some(path) = attr("src").and_then(crate::media::path_of) {
                        media.push(CallMedia { label: format!("{kind}: {path}"), note: None, path: Some(path) });
                        out.push(CALL_MEDIA);
                    } else {
                        out.push_str(&format!("[{kind}: {}]", attr("src").unwrap_or_default()));
                    }
                }
                _ => children.iter().for_each(|k| model_text(k, vault, max_bytes, out, media)),
            }
        }
    }
}

/// Vault view for LLM tools: notes are readable freely unless `coqui:permissions` restricts them, or they came from the web
/// (`coqui:origin`, as a feed's items do): what a stranger wrote is read only if its permissions name the chat.
pub(super) struct LlmVault<'a> {
    pub(super) inner: &'a dyn Vault,
}

impl LlmVault<'_> {
    fn llm_permitted(&self, note_id: &str) -> bool {
        let Some(note) = self.inner.note_data(note_id) else {
            return false;
        };
        if note.content_type == crate::content_type::ENCRYPTED {
            return false;
        }
        let perms: Vec<&str> = note
            .fields
            .iter()
            .filter(|(k, _)| k == crate::writes::PERMISSIONS_FIELD)
            .flat_map(|(_, vals)| vals.iter())
            .filter_map(|v| match v {
                crate::script::Val::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .flat_map(|t| t.split(|c: char| c == ',' || c.is_whitespace()))
            .filter(|w| !w.is_empty())
            .collect();
        if perms.is_empty() {
            return !note.fields.iter().any(|(k, _)| k.trim().eq_ignore_ascii_case("coqui:origin"));
        }
        perms
            .iter()
            .any(|w| w.eq_ignore_ascii_case("llm") || w.eq_ignore_ascii_case("chat") || *w == "*")
            && !perms
                .iter()
                .any(|w| w.eq_ignore_ascii_case("none") || w.eq_ignore_ascii_case("private") || w.eq_ignore_ascii_case("no-llm"))
    }
}

impl Vault for LlmVault<'_> {
    fn visible(&self, id: &str) -> bool {
        self.inner.visible(id) && self.llm_permitted(id)
    }
    fn load(&self, title: &str) -> Option<crate::markup::Loaded> {
        self.inner.load(title).filter(|l| self.visible(&l.id))
    }
    fn value(&self, note_id: &str, prop: &str) -> Option<String> {
        self.visible(note_id).then(|| self.inner.value(note_id, prop)).flatten()
    }
    fn note_data(&self, note_id: &str) -> Option<crate::script::NoteData> {
        self.visible(note_id).then(|| self.inner.note_data(note_id)).flatten()
    }
    fn select(&self, query: &crate::query::Query) -> Result<Vec<crate::script::NoteData>, String> {
        Ok(self.inner.select(query)?.into_iter().filter(|n| self.llm_permitted(&n.id)).collect())
    }
    fn tag_visible(&self, tag: &str) -> bool {
        match self.inner.load(tag) {
            Some(n) => self.visible(&n.id),
            None => true,
        }
    }
    fn import_image(
        &self,
        title_hint: &str,
        mime_hint: Option<&str>,
        source_url: &str,
        page_url: Option<&str>,
        bytes: &[u8],
    ) -> Result<String, String> {
        self.inner.import_image(title_hint, mime_hint, source_url, page_url, bytes)
    }
    fn edges(&self, note_id: &str, back: bool) -> Vec<crate::markup::Edge> {
        if !self.visible(note_id) {
            return Vec::new();
        }
        self.inner
            .edges(note_id, back)
            .into_iter()
            .filter(|e| e.id.as_deref().is_none_or(|id| self.visible(id)))
            .collect()
    }
    fn global_scripts(&self) -> std::sync::Arc<crate::script::GlobalScripts> {
        self.inner.global_scripts()
    }
    fn safe_mode(&self) -> bool {
        self.inner.safe_mode()
    }
}

pub(super) fn ext_for_mime(mime: &str) -> &str {
    match mime.split(';').next().unwrap_or("").trim() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/ogg" => "ogg",
        "audio/flac" => "flac",
        _ => "bin",
    }
}

pub(super) fn materialize_media_note(conn: &Connection, title: &str) -> Result<String, String> {
    use rusqlite::OptionalExtension;
    let row: Option<(String, String, Option<Vec<u8>>)> = conn
        .query_row(
            "SELECT id, content_type, data FROM notes WHERE title = ?1",
            [title],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((id, ct, data)) = row else {
        return Err(format!("media note not found: {title}"));
    };
    let Some(bytes) = data.filter(|b| !b.is_empty() && ct != crate::content_type::ENCRYPTED) else {
        return Err(format!("note \"{title}\" has no media bytes"));
    };
    let dir = std::env::temp_dir().join("coqui-llm-media");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{id}.{}", ext_for_mime(&ct)));
    let needs_write = std::fs::metadata(&path).map(|m| m.len() != bytes.len() as u64).unwrap_or(true);
    if needs_write {
        std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    }
    Ok(path.to_string_lossy().into_owned())
}

pub(super) fn parse_tag_attr(attrs: &str, name: &str) -> Option<String> {
    let mut rest = attrs;
    while !rest.is_empty() {
        rest = rest.trim_start();
        let eq = rest.find('=')?;
        let key = rest[..eq].trim();
        let after_eq = rest[eq + 1..].trim_start();
        let quote = after_eq.chars().next().filter(|&c| c == '"' || c == '\'')?;
        let val_start = &after_eq[quote.len_utf8()..];
        let val_end = val_start.find(quote)?;
        let val = &val_start[..val_end];
        if key == name {
            return Some(
                val.replace("&quot;", "\"")
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&amp;", "&"),
            );
        }
        rest = &val_start[val_end + quote.len_utf8()..];
    }
    None
}

/// What the model is given for a post: its calls run and its `<image>` and `<audio>` tags read, with the pictures and
/// sounds they give, as files, in the order they are written. Where each stands is `<__media__>` when the model can take
/// them, else it is named, `[image: Vegeta]`.
pub fn turn_text(conn: &Connection, chat_id: Option<&str>, text: &str, has_mmproj: bool, context_window: u32) -> Result<(String, Vec<String>), String> {
    let text: String = text.chars().filter(|c| *c != TAG_MEDIA && *c != CALL_MEDIA).collect();
    let (tagged_text, tagged) = extract_turn_media(conn, &text)?;
    let (text, called) = expand_calls_with_media(conn, chat_id, &tagged_text, context_window);
    let (mut tagged, mut called) = (tagged.into_iter(), called.into_iter());
    let (mut out, mut paths) = (String::with_capacity(text.len()), Vec::new());
    for c in text.chars() {
        let found = match c {
            TAG_MEDIA => tagged.next(),
            CALL_MEDIA => match called.next() {
                Some(CallMedia { label, note: Some(title), .. }) => Some((materialize_media_note(conn, &title)?, label)),
                Some(CallMedia { label, path: Some(path), .. }) => Some((path, label)),
                _ => None,
            },
            c => {
                out.push(c);
                continue;
            }
        };
        if let Some((path, label)) = found {
            paths.push(path);
            out.push_str(&if has_mmproj { "<__media__>".to_string() } else { format!("[{label}]") });
        }
    }
    Ok((out, paths))
}

/// The `<image .../>` and `<audio .../>` tags of a post as files, each a note's bytes or a path, with its label; where each
/// stood is `TAG_MEDIA`. A tag in code, or in a call, is left as it is.
pub(super) fn extract_turn_media(conn: &Connection, rana_text: &str) -> Result<(String, Vec<(String, String)>), String> {
    let mut out = String::with_capacity(rana_text.len());
    let mut media = Vec::new();
    let mut rest = rana_text;
    while let Some(pos) = rest.find(['<', '`', '@']) {
        out.push_str(&rest[..pos]);
        if rest.as_bytes()[pos] == b'@' {
            let len = rest[pos + 1..].starts_with('(').then(|| rana::markup::inline::sexpr_len(&rest[pos + 1..])).flatten().unwrap_or(0);
            out.push_str(&rest[pos..pos + 1 + len]);
            rest = &rest[pos + 1 + len..];
            continue;
        }
        if rest.as_bytes()[pos] == b'`' {
            let tick_len = rest[pos..].bytes().take_while(|&b| b == b'`').count();
            let ticks = &rest[pos..pos + tick_len];
            let after_ticks = &rest[pos + tick_len..];
            if let Some(close_rel) = after_ticks.find(ticks) {
                let end = pos + tick_len + close_rel + tick_len;
                out.push_str(&rest[pos..end]);
                rest = &rest[end..];
            } else if tick_len >= 3 {
                out.push_str(&rest[pos..]);
                rest = "";
                break;
            } else {
                out.push_str(ticks);
                rest = after_ticks;
            }
            continue;
        }
        let after_lt = &rest[pos + 1..];
        let tag = ["image", "audio"].into_iter().find(|t| {
            after_lt.strip_prefix(t).is_some_and(|s| s.starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>'))
        });
        let Some(tag_name) = tag else {
            out.push('<');
            rest = after_lt;
            continue;
        };
        let Some(gt) = after_lt.find('>') else {
            out.push('<');
            rest = after_lt;
            continue;
        };
        let header = &after_lt[tag_name.len()..gt];
        let self_closing = header.trim_end().ends_with('/');
        let attrs = header.trim_end().strip_suffix('/').unwrap_or(header);
        let after_tag = if self_closing {
            &after_lt[gt + 1..]
        } else {
            let close = format!("</{tag_name}>");
            if let Some(end) = after_lt[gt + 1..].find(&close) {
                &after_lt[gt + 1 + end + close.len()..]
            } else {
                &after_lt[gt + 1..]
            }
        };

        let resolved = if let Some(note_title) = parse_tag_attr(attrs, "note") {
            Some((materialize_media_note(conn, &note_title)?, note_title))
        } else if let Some(src) = parse_tag_attr(attrs, "src") {
            let raw = src.strip_prefix("file://").unwrap_or(&src);
            let path = expand_tilde(raw);
            if !Path::new(&path).is_file() {
                return Err(format!("media file not found: {path}"));
            }
            Some((path, src))
        } else {
            None
        };

        if let Some((path, label)) = resolved {
            media.push((path, format!("{tag_name}: {label}")));
            out.push(TAG_MEDIA);
        } else {
            out.push_str(&rest[pos..pos + 1 + gt + 1]);
        }
        rest = after_tag;
    }
    out.push_str(rest);
    Ok((out, media))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn braces_in_a_post_are_the_text_of_a_note_or_a_field() {
        let conn = crate::db::open_scratch().unwrap();
        let put = |title: &str, content: &str, fields: &[(&str, &str)]| {
            let fields = fields.iter().map(|(n, t)| FieldIn { name: n.to_string(), text: t.to_string() }).collect();
            write_note(&conn, &NoteIn { id: title.into(), title: title.into(), content: content.into(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields }).unwrap();
        };
        put("Soup", "Serves @(or (param :servings) \"2\"). See {{Salt}}.", &[("time", "20"), ("cost", "@(* 2 3)")]);
        put("Salt", "a pinch @(param :servings)", &[]);
        put("Round", "r {{Round}}", &[]);
        put("Secret", "hidden", &[("coqui:permissions", "none"), ("x", "hidden")]);
        put("Gemma", "", &[("model-file", "g"), ("path", "/no/g.gguf"), ("capabilities", "chat")]);
        put("Acts", "@(model:unload! \"Gemma\")", &[]);
        put("Chat", "c", &[("mood", "calm")]);
        let says = |text: &str| expand_calls(&conn, Some("Chat"), text, 16_384);
        assert_eq!(says("It takes {{Soup::time}}, {{Soup::cost}}; {{::mood}} {{*self*::mood}}"), "It takes 20, 6; calm calm");
        // its parameters are its own, and not those of what it transcludes
        assert_eq!(says("{{Soup|servings=6}}"), "Serves 6. See a pinch #false.");
        assert!(says("{{Soup}}").starts_with("Serves 2."));
        assert!(says("{{Round}}").len() < 100);
        // what the model may not read, what is not there, and code and math are as written
        for text in ["{{Secret}}", "{{Secret::x}}", "{{Nobody}}", "{{Soup::nothing}}", "`{{Soup}}`", "```\n{{Soup}}\n```", "```\n{{Soup}}", "$x_{{Soup}}$", "{{ user.name }}", "{{{Soup}}}", "\\frac{{a}}{b}"] {
            assert_eq!(says(text), text);
        }
        assert_eq!(says("\\{{Soup}} `a` {{Soup::time}}"), "{{Soup}} `a` 20");
        assert!(says("{{Soup|a=1,a=2}}").contains("twice"));
        assert!(says("{{Acts}}").contains(crate::script::MAY_NOT_ACT), "a note that is transcluded does not act: {}", says("{{Acts}}"));
        assert!(!says("@(model:unload! \"Gemma\")").contains(crate::script::MAY_NOT_ACT), "a call of the post's own may");
    }

    #[test]
    fn self_in_a_chats_calls_is_the_chat() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        let chat = open_chat_in(&conn).unwrap();
        crate::note::bind_set(&conn, &chat.id, "fields.model", "Gemma").unwrap();
        assert_eq!(expand_calls(&conn, Some(&chat.id), "I am @(note:read :model)", 8192), "I am Gemma");
        let (text, _) = turn_text(&conn, Some(&chat.id), "@(note:read *self* :model)?", false, 8192).unwrap();
        assert_eq!(text, "Gemma?");
    }

    #[test]
    fn extracts_media_from_note_and_file_paths() {
        let conn = crate::db::open_scratch().unwrap();
        conn.execute(
            "INSERT INTO notes (id, title, content, content_type, data, created, modified, revision) VALUES (?1, ?2, '', 'image/png', ?3, '2026-01-01', '2026-01-01', 1)",
            rusqlite::params!["img-vegeta", "Vegeta", vec![0x89u8, b'P', b'N', b'G']],
        )
        .unwrap();

        let turn = |text: &str, mmproj: bool| turn_text(&conn, None, text, mmproj, DEFAULT_CONTEXT_WINDOW);
        let (text, paths) = turn("Look at <image note=\"Vegeta\" />!", true).unwrap();
        assert_eq!(text, "Look at <__media__>!");
        assert_eq!(paths.len(), 1);
        assert!(Path::new(&paths[0]).is_file());

        let (text_no_mmproj, _) = turn("Look at <image note=\"Vegeta\" />!", false).unwrap();
        assert_eq!(text_no_mmproj, "Look at [image: Vegeta]!");

        assert!(turn("<image note=\"Missing\"/>", true).is_err());

        // a call that gives a picture is one, where it is written, after a tag written before it
        let file = std::env::temp_dir().join("coqui-turn-text-test.png");
        std::fs::write(&file, b"png").unwrap();
        let path = file.to_string_lossy().to_string();
        let (text, paths) = turn(&format!("<image note=\"Vegeta\"/> then @(image :path \"{path}\") and @(image \"Vegeta\")"), true).unwrap();
        assert_eq!(text, "<__media__> then <__media__> and <__media__>");
        assert_eq!(paths.len(), 3);
        assert_eq!(paths[1], path);
        assert_eq!(paths[0], paths[2]);
        let (text, _) = turn("@(image \"Vegeta\")", false).unwrap();
        assert_eq!(text, "[image: Vegeta]");
        // a call naming no note says so, and gives nothing
        let (text, paths) = turn("@(image \"Nobody\")", true).unwrap();
        assert_eq!((text.as_str(), paths.len()), ("(note Nobody) does not exist.", 0));
        // a tag inside a call is the call's, not the post's
        let (_, paths) = turn("@(string-length \"<image note=\\\"Vegeta\\\"/>\")", true).unwrap();
        assert!(paths.is_empty());
    }

    #[test]
    fn calls_in_text_for_the_model_give_notes_fields_and_values_as_text() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(
            &conn,
            &NoteIn {
                id: "v1".into(),
                title: "vegeta".into(),
                content: "Prince of all Saiyans.".into(),
                content_type: "text/vnd.coqui".into(),
                tags: vec!["saiyan".into()],
                fields: vec![FieldIn { name: "powerLevel".into(), text: "9001".into() }],
            },
        )
        .unwrap();
        let big_body = "x".repeat(max_expansion_bytes(DEFAULT_CONTEXT_WINDOW) + 1);
        write_note(
            &conn,
            &NoteIn {
                id: "b1".into(),
                title: "huge".into(),
                content: big_body,
                content_type: "text/vnd.coqui".into(),
                tags: vec![],
                fields: vec![],
            },
        )
        .unwrap();

        let x = |text: &str| expand_calls(&conn, None, text, DEFAULT_CONTEXT_WINDOW);
        assert_eq!(
            x(r#"Look at @(note "vegeta" :field 'title) (@(note-field "vegeta" 'powerLevel)): @(note "vegeta")"#),
            "Look at vegeta (9001): Prince of all Saiyans."
        );
        assert_eq!(x(r#"@(note "vegeta" :field 'type)"#), "Rana");
        assert_eq!(x("{{vegeta::type}}"), "Rana");
        assert_eq!(x(r#"@(note "vegeta" :field 'non-existant-field)"#), "(note vegeta) does not have a field `:non-existant-field` to read from");
        assert_eq!(x(r#"@(note "nobody")"#), "(note nobody) does not exist.");
        assert_eq!(x(r#"@(note "huge")"#), r#"((note "huge") gives more than the size limit)"#);
        // any Scheme, worked out; escaped or never closed, text
        assert_eq!(x("2 + 3 = @(+ 2 3)"), "2 + 3 = 5");
        assert_eq!(x(r"\@(+ 2 3) and @(+ 2"), "@(+ 2 3) and @(+ 2");
        assert!(x("@(car '())").starts_with("((car '()) failed:"), "{}", x("@(car '())"));
    }

    #[test]
    fn a_note_from_the_web_is_read_by_a_chat_only_if_it_says_so() {
        let conn = crate::db::open_scratch().unwrap();
        let put = |title: &str, fields: &[(&str, &str)]| {
            let fields = fields.iter().map(|(n, t)| FieldIn { name: n.to_string(), text: t.to_string() }).collect();
            write_note(&conn, &NoteIn { id: title.into(), title: title.into(), content: "text".into(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields }).unwrap();
        };
        put("Item", &[("coqui:origin", "\\web:example.org")]);
        put("Let in", &[("coqui:origin", "\\web:example.org"), ("coqui:permissions", "chat")]);
        put("Mine", &[]);
        let vault = ConnVault::new(&conn);
        let seen = LlmVault { inner: &vault };
        assert_eq!(["Item", "Let in", "Mine"].map(|t| seen.load(t).is_some()), [false, true, true]);
    }

    #[test]
    fn extract_turn_media_skips_code_spans_and_expanded_note_examples() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(
            &conn,
            &NoteIn {
                id: "guide-1".into(),
                title: "How to write a note".into(),
                content: "Example inline: `<image note=\"diagram.png\"/>`\nExample raw: <image note=\"missing-diagram.png\"/>".into(),
                content_type: crate::content_type::NOTE.into(),
                tags: vec![],
                fields: vec![],
            },
        )
        .unwrap();

        let prompt = "Use `<image note=\"diagram.png\"/>` and ```\n<audio note=\"clip.wav\"/>\n``` with @(note \"How to write a note\")";
        let (expanded, media) = turn_text(&conn, None, prompt, true, DEFAULT_CONTEXT_WINDOW).unwrap();
        assert!(media.is_empty(), "code-span tags must not be materialized as media");
        assert!(expanded.contains("missing-diagram.png"), "{expanded}");
        assert!(expanded.contains("diagram.png"), "{expanded}");
    }
}

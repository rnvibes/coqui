//! Reading tags: the opening tag, its attributes, and where its body ends.

use super::views::def;
use super::Ctx;

// ------------------------------------------------------------------------ tags

pub(super) struct Attr {
    pub(super) name: String,
    pub(super) value: Option<String>,
    /// Byte span of the value, relative to the start of the tag.
    pub(super) vstart: usize,
    pub(super) vend: usize,
}

pub(super) struct OpenTag {
    pub(super) name: String,
    pub(super) attrs: Vec<Attr>,
    pub(super) self_close: bool,
    pub(super) len: usize,
}

impl OpenTag {
    pub(super) fn get(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.name == name).and_then(|a| a.value.as_deref())
    }
    pub(super) fn flag(&self, name: &str) -> bool {
        self.attrs.iter().any(|a| a.name == name)
    }
}

/// `s` starts at `<`. A tag opens only when `<` is followed by an ASCII letter,
/// so `x < y` and `<= 10` are text.
pub(super) fn open_tag(s: &str) -> Option<OpenTag> {
    let b = s.as_bytes();
    if b.len() < 2 || b[0] != b'<' || !b[1].is_ascii_alphabetic() {
        return None;
    }
    let mut i = 1;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'-') {
        i += 1;
    }
    let name = s[1..i].to_string();
    let mut attrs = Vec::new();
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            return None;
        }
        if b[i] == b'>' {
            return Some(OpenTag { name, attrs, self_close: false, len: i + 1 });
        }
        if b[i] == b'/' && b.get(i + 1) == Some(&b'>') {
            return Some(OpenTag { name, attrs, self_close: true, len: i + 2 });
        }
        if !b[i].is_ascii_alphabetic() {
            return None;
        }
        let ns = i;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b'_' | b':' | b'.')) {
            i += 1;
        }
        let aname = s[ns..i].to_string();
        if b.get(i) != Some(&b'=') {
            attrs.push(Attr { name: aname, value: None, vstart: i, vend: i });
            continue;
        }
        i += 1;
        match b.get(i) {
            Some(&q) if q == b'"' || q == b'\'' => {
                let vs = i + 1;
                let rel = s[vs..].find(q as char)?;
                attrs.push(Attr { name: aname, value: Some(s[vs..vs + rel].to_string()), vstart: vs, vend: vs + rel });
                i = vs + rel + 1;
            }
            _ => {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                if b.get(i) == Some(&b'>') && i > vs && b[i - 1] == b'/' {
                    attrs.push(Attr { name: aname, value: Some(s[vs..i - 1].to_string()), vstart: vs, vend: i - 1 });
                    return Some(OpenTag { name, attrs, self_close: true, len: i + 1 });
                }
                attrs.push(Attr { name: aname, value: Some(s[vs..i].to_string()), vstart: vs, vend: i });
            }
        }
    }
}

pub(super) fn reserved(t: &OpenTag) -> bool {
    matches!(t.name.as_str(), "inline" | "block" | "whitespace")
}




pub(super) fn is_inline(t: &OpenTag) -> bool {
    !t.flag("block") && (t.flag("inline") || def(&t.name).is_some_and(|d| d.inline))
}

pub(super) fn is_raw(name: &str) -> bool {
    def(name).is_some_and(|d| d.raw)
}

pub(super) fn is_void(name: &str) -> bool {
    def(name).is_some_and(|d| d.void)
}

/// Length of `</name>` at the start of `s`, when it is one.
pub(super) fn close_len(s: &str, name: &str) -> Option<usize> {
    let rest = s.strip_prefix("</")?.strip_prefix(name)?;
    let trimmed = rest.trim_start();
    trimmed.strip_prefix('>')?;
    Some(2 + name.len() + (rest.len() - trimmed.len()) + 1)
}

/// The end of the body and the end of the closing tag, for the tag whose body
/// starts at `from`. Same-name tags nest. A raw body ends at the first close.
pub(super) fn find_close(s: &str, from: usize, name: &str, raw: bool) -> Option<(usize, usize)> {
    let mut depth = 1;
    let mut i = from;
    while let Some(p) = s[i..].find('<') {
        let at = i + p;
        if !raw && at > 0 && s.as_bytes()[at - 1] == b'\\' {
            i = at + 1;
            continue;
        }
        let rest = &s[at..];
        if let Some(n) = close_len(rest, name) {
            depth -= 1;
            if depth == 0 {
                return Some((at, at + n));
            }
            i = at + n;
            continue;
        }
        if !raw {
            if let Some(t) = open_tag(rest) {
                if t.name == name && !t.self_close && !is_void(name) {
                    depth += 1;
                }
                i = at + t.len;
                continue;
            }
        }
        i = at + 1;
    }
    None
}

/// Body start, body end, and where the text resumes, for the tag at `at`.
pub(super) fn tag_extent(s: &str, at: usize, tag: &OpenTag, ctx: &mut Ctx, base: usize) -> (usize, usize, usize) {
    let from = at + tag.len;
    if tag.self_close || is_void(&tag.name) {
        let mut next = from;
        if !tag.self_close {
            if let Some(n) = close_len(&s[from..], &tag.name) {
                next = from + n;
            }
        }
        return (from, from, next);
    }
    match find_close(s, from, &tag.name, is_raw(&tag.name)) {
        Some((end, after)) => (from, end, after),
        None => {
            ctx.err(base + at, format!("<{}> is never closed", tag.name));
            (from, s.len(), s.len())
        }
    }
}

/// One newline right after the opening tag and one right before the closing tag go.
pub(super) fn trim_newlines(body: &str) -> (&str, usize) {
    let mut start = 0;
    if body.starts_with("\r\n") {
        start = 2;
    } else if body.starts_with('\n') {
        start = 1;
    }
    let mut rest = &body[start..];
    if let Some(r) = rest.strip_suffix("\r\n").or_else(|| rest.strip_suffix('\n')) {
        rest = r;
    }
    (rest, start)
}


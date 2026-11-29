//! Markup in Scheme, `@{...}`, made into Scheme that Steel reads, before `dialect::rewrite` sees it: a template is a call
//! of `__rana` with its texts and its expressions taking turns, and a `def` of a function with one in its body also
//! defines a tag. Lines never move.

use std::borrow::Cow;

use rana::markup::template::{plain_len, read, verbatim_len, Piece};

/// Where each template is in some Scheme. One inside another is not listed by itself: see `texts`.
fn find(src: &str, mut each: impl FnMut(usize, &rana::markup::template::Template)) {
    let mut i = 0;
    while i < src.len() {
        if let Some(t) = read(&src[i..]) {
            each(i, &t);
            i += t.len;
        } else {
            i += plain_len(&src[i..]).unwrap_or_else(|| next(src, i)).max(1);
        }
    }
}

fn next(src: &str, i: usize) -> usize {
    src[i..].chars().next().map_or(1, char::len_utf8)
}

fn quoted(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
}

/// Where the bracket at `i` is closed, just past it.
fn close(src: &str, i: usize) -> Option<usize> {
    let (mut depth, mut j) = (0usize, i);
    while j < src.len() {
        if let Some(len) = verbatim_len(&src[j..]) {
            j += len.max(1);
            continue;
        }
        match src.as_bytes()[j] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(j + 1);
                }
            }
            _ => {}
        }
        j += next(src, j);
    }
    None
}

/// The start of what is at or after `i`, past spaces and comments.
fn skip(src: &str, mut i: usize) -> usize {
    while i < src.len() {
        let rest = &src[i..];
        let c = rest.chars().next().unwrap_or_default();
        if c.is_whitespace() {
            i += c.len_utf8();
        } else if rest.starts_with(';') || rest.starts_with("#|") {
            i += plain_len(rest).unwrap_or(1);
        } else {
            break;
        }
    }
    i
}

/// The end of the datum at `i`: a list, a string, a template or a word.
fn datum(src: &str, i: usize) -> Option<usize> {
    let rest = &src[i..];
    match rest.chars().next()? {
        '(' | '[' => close(src, i),
        ')' | ']' => None,
        '\'' | '`' => datum(src, i + 1),
        '%' if rest.starts_with("%(") => close(src, i + 1),
        _ => Some(i + verbatim_len(rest).unwrap_or_else(|| rest.find(|c: char| c.is_whitespace() || "()[]\";'`,".contains(c)).unwrap_or(rest.len())).max(1)),
    }
}

struct Def<'a> {
    name: &'a str,
    /// Each parameter, and what it is when it is left out.
    params: Vec<(&'a str, Option<&'a str>)>,
    /// Where the body is, to the bracket that closes the definition.
    body: std::ops::Range<usize>,
    end: usize,
    /// Whether what it shows flows in a sentence.
    inline: bool,
}

/// The definition at `i`, when it is `(def (name param [param default] ...) body ...)` with a template in its body.
fn definition(src: &str, i: usize) -> Option<Def<'_>> {
    let after = src[i + 1..].strip_prefix("def").filter(|r| r.starts_with(char::is_whitespace))?;
    let head = skip(src, src.len() - after.len());
    if !src[head..].starts_with('(') {
        return None;
    }
    let (end, head_end) = (close(src, i)?, close(src, head)?);
    let mut words = Vec::new();
    let mut at = skip(src, head + 1);
    while at < head_end - 1 {
        let e = datum(src, at)?;
        words.push(&src[at..e]);
        at = skip(src, e);
    }
    let is_word = |w: &str| !w.starts_with(['(', '[', ':', '#', '"', '@', '%', '\'', '`', ',']) && w != ".";
    let (name, rest) = words.split_first()?;
    if !is_word(name) {
        return None;
    }
    let mut params = Vec::new();
    for w in rest {
        if let Some(inner) = w.strip_prefix(['[', '(']) {
            let inner = &inner[..inner.len() - 1];
            let start = skip(inner, 0);
            let e = datum(inner, start)?;
            let default = inner[e..].trim();
            if !is_word(&inner[start..e]) || default.is_empty() {
                return None;
            }
            params.push((&inner[start..e], Some(default)));
        } else if is_word(w) {
            params.push((*w, None));
        } else {
            return None;
        }
    }
    let body = head_end..end - 1;
    let (mut any, mut inline) = (false, true);
    find(&src[body.clone()], |at, t| {
        any = true;
        let texts: Vec<&str> = t.pieces.iter().filter_map(|p| match p { Piece::Text(r) => Some(&src[body.start + at + r.start..body.start + at + r.end]), Piece::Hole(_) => None }).collect();
        inline &= crate::markup::literal_flows(&texts);
    });
    any.then_some(Def { name, params, body, end, inline })
}

fn newlines(src: &str) -> String {
    "\n".repeat(src.matches('\n').count())
}

/// The templates of some Scheme as calls, and the definitions at its top that hold one as definitions of a tag too.
/// In a library (`require`) it is the function alone; `library` makes a tag of what the library `provide`s.
pub fn expand(src: &str, library: bool) -> Cow<'_, str> {
    if !src.contains("@{") {
        return Cow::Borrowed(src);
    }
    Cow::Owned(expand_at(src, Some(library), &[], &mut Vec::new()))
}

/// A note that others `require`, made ready for Steel. What a library gives is what it `provide`s, tags and styles too:
///
/// - a `def` with a template whose name it provides is a tag wherever the library is required, as it would be in the
///   note's own script; one it does not provide is a function of the library alone;
/// - `def-xml` and `def-css`, which a library cannot use as the forms they are elsewhere, are written as the calls they
///   stand for. One whose name the library provides defines its tag or its style rule in the note that requires it; one it
///   does not provide is checked, and defines nothing outside.
///
/// Lines never move: what is added goes on a line of its own after the last.
pub fn library(src: &str) -> String {
    let provided = provided(src);
    let src = library_forms(src, &provided);
    let mut tags = Vec::new();
    let mut out = if src.contains("@{") { expand_at(&src, Some(true), &provided, &mut tags) } else { src };
    if !tags.is_empty() {
        // the function a tag calls, which a note can only reach if the library gives it
        let names: Vec<String> = tags.iter().map(|t| format!("__tag:{t}")).collect();
        out.push_str(&format!("\n(provide {})", names.join(" ")));
    }
    out
}

/// The lists at the top of some Scheme: where each starts, and just past where it ends.
fn top_forms(src: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = skip(src, 0);
    while i < src.len() {
        let list = src[i..].starts_with('(');
        let Some(end) = (if list { close(src, i) } else { datum(src, i) }) else { break };
        if list {
            out.push((i, end));
        }
        i = skip(src, end.max(i + 1));
    }
    out
}

/// The data inside the list from `start` to `end`.
fn words(src: &str, start: usize, end: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut at = skip(src, start + 1);
    while at < end - 1 {
        let Some(e) = datum(src, at) else { break };
        out.push(&src[at..e]);
        at = skip(src, e);
    }
    out
}

fn is_name(w: &str) -> bool {
    !w.is_empty() && !w.starts_with(['(', '[', ':', '#', '"', '@', '%', '\'', '`', ',', ')', ']', ';']) && w != "."
}

/// The names a library gives, from the `(provide ...)` forms at its top.
pub fn provided(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (start, end) in top_forms(src) {
        let w = words(src, start, end);
        if w.first() == Some(&"provide") {
            out.extend(w[1..].iter().filter(|n| is_name(n)).map(|n| n.to_string()));
        }
    }
    out
}

/// `(def-xml name ...)` and `(def-css name ...)` at the top of a library, as the calls they stand for.
fn library_forms(src: &str, provided: &[String]) -> String {
    if !src.contains("(def-xml") && !src.contains("(def-css") {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len() + 64);
    let mut last = 0;
    for (start, end) in top_forms(src) {
        let w = words(src, start, end);
        let (Some(&head), Some(&name)) = (w.first(), w.get(1)) else { continue };
        if !matches!(head, "def-xml" | "def-css") || !is_name(name) {
            continue;
        }
        let name_end = name.as_ptr() as usize - src.as_ptr() as usize + name.len();
        let private = if provided.iter().any(|p| p == name) { "" } else { "-private" };
        out.push_str(&src[last..start]);
        out.push_str(&format!("(define {name} (__{head}{private} '{name} (list"));
        out.push_str(&src[name_end..end]);
        out.push_str("))");
        last = end;
    }
    out.push_str(&src[last..]);
    out
}

/// `library` is none inside an expression, which is at the top of nothing. In a library, a definition whose name is in
/// `provided` is a tag, and its name is added to `tags`.
fn expand_at(src: &str, library: Option<bool>, provided: &[String], tags: &mut Vec<String>) -> String {
    let mut out = String::with_capacity(src.len() + 64);
    let (mut i, mut depth) = (0usize, 0usize);
    while i < src.len() {
        let rest = &src[i..];
        if rest.starts_with("@{") {
            let Some(t) = read(rest) else {
                let line = src[..i].matches('\n').count() + 1;
                return format!("{}(error! \"the @{{ on line {line} of the script is never closed\")", newlines(&src[..i]));
            };
            out.push_str("(__rana");
            for p in &t.pieces {
                out.push(' ');
                match p {
                    Piece::Text(r) => quoted(&rest[r.clone()], &mut out),
                    Piece::Hole(r) if skip(&rest[r.clone()], 0) == r.len() => {
                        out.push_str("(error! \"a ${} in a template is empty\")");
                        out.push_str(&newlines(&rest[r.clone()]));
                    }
                    Piece::Hole(r) => {
                        out.push_str("(begin ");
                        out.push_str(&expand_at(&rest[r.clone()], None, &[], &mut Vec::new()));
                        out.push(')');
                    }
                }
            }
            out.push(')');
            i += t.len;
            continue;
        }
        if let Some(len) = plain_len(rest) {
            out.push_str(&rest[..len]);
            i += len;
            continue;
        }
        let c = rest.chars().next().unwrap_or_default();
        if c == '(' && depth == 0 && library.is_some() {
            if let Some(d) = definition(src, i) {
                let names: Vec<&str> = d.params.iter().map(|p| p.0).collect();
                // a comment in it would hide the bracket
                let thunk = |v: &str| format!("(lambda () {}{})", expand_at(v, None, &[], &mut Vec::new()), if v.contains(';') { "\n" } else { "" });
                let defaults: Vec<String> = d.params.iter().map(|p| p.1.map_or("#f".into(), thunk)).collect();
                let lines = newlines(&src[i..d.body.start]);
                let defaults = defaults.join(" ");
                let lines = "\n".repeat(lines.len().saturating_sub(defaults.matches('\n').count()));
                let (name, names) = (d.name, names.join(" "));
                let given = library == Some(true) && provided.iter().any(|p| p == name);
                if given {
                    tags.push(name.to_string());
                }
                out.push_str(&format!(
                    "(define __tag:{name} (__markup-fn '{name} '({names}) {} (list {defaults}) (lambda (_ {names}){lines}{}))) (define {name} (__markup-call __tag:{name}))",
                    if library == Some(true) && !given { "'library" } else if d.inline { "#t" } else { "#f" },
                    expand_at(&src[d.body.clone()], None, &[], &mut Vec::new()),
                ));
                i = d.end;
                continue;
            }
        }
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// The texts of the templates of some Scheme, at any depth, each with its expressions made blank: where it starts, and
/// its text, as long as it is in the source.
pub fn texts(src: &str) -> Vec<(usize, String)> {
    fn walk(src: &str, base: usize, out: &mut Vec<(usize, String)>) {
        find(src, |at, t| {
            let mut text = src[at + 2..at + t.len - 1].as_bytes().to_vec();
            for p in &t.pieces {
                if let Piece::Hole(r) = p {
                    // `${`, the expression and `}`
                    text[r.start - 4..r.end - 1].fill(0);
                    walk(&src[at + r.start..at + r.end], base + at + r.start, out);
                }
            }
            out.push((base + at + 2, String::from_utf8(text).unwrap_or_default()));
        });
    }
    let mut out = Vec::new();
    if src.contains("@{") {
        walk(src, 0, &mut out);
    }
    out
}

/// The Scheme with the text of its templates blank, byte for byte: only code is left, and a template is a list.
pub fn code_only(src: &str) -> Cow<'_, str> {
    if !src.contains("@{") {
        return Cow::Borrowed(src);
    }
    let mut out = src.as_bytes().to_vec();
    fn blank(src: &str, base: usize, out: &mut [u8]) {
        find(src, |at, t| {
            let (from, to) = (base + at, base + at + t.len);
            let keep_lines = |out: &mut [u8]| out.iter_mut().filter(|b| **b != b'\n').for_each(|b| *b = b' ');
            for p in &t.pieces {
                match p {
                    Piece::Text(r) => keep_lines(&mut out[base + at + r.start..base + at + r.end]),
                    Piece::Hole(r) => {
                        out[base + at + r.start - 2..base + at + r.start].fill(b' ');
                        out[base + at + r.end] = b' ';
                        blank(&src[at + r.start..at + r.end], base + at + r.start, out);
                    }
                }
            }
            out[from] = b'(';
            out[from + 1] = b'@';
            out[to - 1] = b')';
        });
    }
    blank(src, 0, &mut out);
    Cow::Owned(String::from_utf8(out).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expand(src: &str) -> String {
        super::expand(src, false).into_owned()
    }

    #[test]
    fn a_template_is_a_call_and_lines_do_not_move() {
        assert_eq!(expand("(f @{a ${b}})"), "(f (__rana \"a \" (begin b) \"\"))");
        assert_eq!(expand(r#"@{"\} ${(g @{x})}}"#), r#"(__rana "\"\\} " (begin (g (__rana "x"))) "")"#);
        assert_eq!(expand("\"@{\" ; @{\n#\\@"), "\"@{\" ; @{\n#\\@");
        assert!(expand("(a\n@{b").contains("line 2"));
        for src in ["(def (f a\n  [b\n 2]\n  c)\n\n @{x\n${a}\n})\n(g)", "@{\n${\n}\n}\nx", "(def (f [a 1 ; one\n]) @{${a}})\nx"] {
            let out = expand(src);
            assert_eq!(out.matches('\n').count(), src.matches('\n').count(), "{out}");
            assert_eq!(out.lines().last(), src.lines().last());
        }
    }

    #[test]
    fn only_a_def_of_a_function_with_a_template_is_a_tag() {
        assert!(expand("(def (f a [b \"x\"]) @{${a}})").contains("__markup-fn 'f '(a b) #t (list #f (lambda () \"x\"))"));
        assert!(expand("(def (f a) @{: ${a}\n:: b})").contains("'(a) #f"));
        for plain in ["(def (f a) (p a)) @{x}", "(def f @{x})", "(define (f) @{x})", "(def (f . a) @{x})", "(def (f #:a a) @{x})", "(let () (def (f) @{x}))", "(def (f) \"@{x}\")"] {
            assert!(!expand(plain).contains("__markup-fn"), "{plain}");
        }
    }

    #[test]
    fn the_text_and_the_code_are_told_apart_in_place() {
        let src = "(f @{[[A]] \"é ${(g \"A\" @{[[B]]})} )} \"x\")";
        for (at, text) in texts(src) {
            assert_eq!(src[at..at + 5], text[..5]);
        }
        assert_eq!(texts(src).len(), 2);
        let code = code_only(src);
        assert_eq!(code.len(), src.len());
        assert!(code.contains("(g \"A\" (@") && code.ends_with("\"x\")") && !code.contains("[["), "{code}");
    }
}

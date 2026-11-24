//! The titles of notes written in Scheme, so that renaming a note renames it there. A title is one where a call takes a note:
//! `(note:read "Vegeta" :power)`, `(field :power "Vegeta")`, `(view :note "Vegeta")`. A string anywhere else is only text, even
//! if it is the same, and so is a title a script puts together.

use std::ops::Range;

/// Calls whose first argument is a note.
const FIRST: &[&str] = &[
    "note-get", "note-id", "note-title", "note-content", "note-content-type", "note-created", "note-modified", "note-tags", "note-fields", "note-field", "note",
    "note:read", "note:field-exists?", "note:links", "note:backlinks", "note:age", "note:exists?", "note:tag-exists?",
    "coqui:note-exists?", "coqui:note-tags", "coqui:note-links", "coqui:note-backlinks", "coqui:note-age", "coqui:tag-exists?",
    "model:status", "model:loaded?", "model:load!", "model:unload!", "image", "audio", "require",
];
/// Calls whose second argument is a note, or a tag, which is the title of one.
const SECOND: &[&str] = &["field", "note:tag-exists?"];
/// Calls that take any number of notes.
const EVERY: &[&str] = &["coqui:concatenate-notes"];
/// Calls whose first argument may be a list of notes.
const LISTS: &[&str] = &["note-query", "notes->table"];
/// Keywords whose value is a note, whatever the call.
const KEYWORDS: &[&str] = &["note", "to", "tag", "linked-to", "linked-from", "model"];

struct Open {
    head: String,
    /// How many of its arguments are behind.
    args: usize,
    keyword: Option<String>,
    /// Whether the strings in it are notes: it is the list a call takes.
    list: bool,
}

/// How many bytes a string at the start of `s` takes, quotes included, when it ends.
fn string_len(s: &str) -> Option<usize> {
    let mut chars = s.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '"' => return Some(i + 1),
            _ => {}
        }
    }
    None
}

/// Where `title` is written as a note in `src`, quotes aside.
pub fn titles(src: &str, title: &str) -> Vec<Range<usize>> {
    let src = &*crate::dialect_template::code_only(src);
    let written = written(title);
    let mut out = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut i = 0;
    // a word or a string is behind: the head of its list, a keyword, or one more argument
    fn pass(open: &mut [Open], word: &str, keyword: bool) {
        let Some(o) = open.last_mut() else { return };
        if o.head.is_empty() && !keyword {
            o.head = word.to_string();
        } else if keyword {
            // a condition of a query, `'(:tag "x")`, has a keyword for its head
            if o.head.is_empty() {
                o.head = ":".to_string();
            }
            o.keyword = Some(word.to_string());
        } else if o.keyword.take().is_none() {
            o.args += 1;
        }
    }
    while i < src.len() {
        let rest = &src[i..];
        let c = rest.chars().next().unwrap_or_default();
        match c {
            '"' => {
                let Some(len) = string_len(rest) else { break };
                let inside = i + 1..i + len - 1;
                if src[inside.clone()] == written && open.last().is_some_and(is_note) {
                    out.push(inside);
                }
                pass(&mut open, "\"", false);
                i += len;
            }
            ';' => i += rest.find('\n').unwrap_or(rest.len()),
            '#' if rest.starts_with("#|") => i += crate::dialect::comment_len(rest),
            '#' if rest.starts_with("#\\") => {
                i += 2 + rest[2..].chars().next().map_or(0, char::len_utf8);
                i += src[i..].find(is_end).unwrap_or(src.len() - i);
                pass(&mut open, "#\\", false);
            }
            '(' | '[' => {
                let list = open.last().is_some_and(|o| o.keyword.is_none() && o.args == 0 && LISTS.contains(&o.head.as_str()));
                open.push(Open { head: String::new(), args: 0, keyword: None, list });
                i += 1;
            }
            ')' | ']' => {
                open.pop();
                pass(&mut open, "(", false);
                i += 1;
            }
            // a quote, or the `%` of a function, belongs to what follows it
            '\'' | '`' | ',' => i += 1,
            '%' if rest.starts_with("%(") => i += 1,
            c if c.is_whitespace() => i += c.len_utf8(),
            _ => {
                let len = rest.find(is_end).unwrap_or(rest.len()).max(c.len_utf8());
                let word = &rest[..len];
                let name = word.strip_prefix("#:").or_else(|| word.strip_prefix(':').filter(|n| !n.is_empty()));
                // the field of a call is written as a keyword too, and is its argument
                let names_note = name.is_some_and(|n| KEYWORDS.contains(&n) || open.last().is_some_and(|o| !takes_field(o)));
                pass(&mut open, name.unwrap_or(word), names_note);
                i += len;
            }
        }
    }
    out
}

/// Whether the next argument of the call is the name of a field, which is written `:name`.
fn takes_field(o: &Open) -> bool {
    match o.head.as_str() {
        "field" | "coqui:read-field" | "coqui:field-exists?" => o.args == 0,
        head if head.starts_with("note:") || head == "note-field" => o.args <= 1,
        _ => false,
    }
}

fn is_end(c: char) -> bool {
    c.is_whitespace() || "()[]\";'`,".contains(c)
}

/// Whether a string here is a note.
fn is_note(o: &Open) -> bool {
    if let Some(k) = &o.keyword {
        return KEYWORDS.contains(&k.as_str());
    }
    let head = o.head.as_str();
    if o.list {
        // `(list "A" "B")`, or a quoted one, whose first is where a head would be
        return head.is_empty() || head == "list" || head == "\"";
    }
    EVERY.contains(&head) || (o.args == 0 && FIRST.contains(&head)) || (o.args == 1 && SECOND.contains(&head))
}

/// The links written in the markup of some Scheme's templates.
pub fn links(src: &str) -> Vec<rana::markup::LinkRef> {
    let mut out = Vec::new();
    for (at, text) in crate::dialect_template::texts(src) {
        // a target with an expression in it is not known until it runs
        out.extend(crate::links::scan_links(&text).into_iter().filter(|l| !l.target.contains('\0')).map(|l| rana::markup::LinkRef { start: at + l.start, end: at + l.end, target: l.target }));
    }
    out
}

/// Where the markup of some Scheme's templates names the note `old`, and what to write there when it is `new`: a link to it,
/// or a call in an `@(...)` of the text.
pub fn renames_in_markup(src: &str, old: &str, new: &str) -> Vec<(Range<usize>, String)> {
    let mut out: Vec<(Range<usize>, String)> = links(src).into_iter().filter(|l| l.target == old).map(|l| (l.start..l.end, new.to_string())).collect();
    for (at, text) in crate::dialect_template::texts(src) {
        for script in crate::markup::parse_full(&text).scripts {
            let from = at + script.start;
            out.extend(titles(&text[script], old).into_iter().map(|r| (from + r.start..from + r.end, written(new))));
        }
    }
    out
}

/// A title as a string of Scheme holds it.
pub fn written(title: &str) -> String {
    title.replace('\\', "\\\\")
}

/// `src` with `old` made `new` wherever it is written as a note.
pub fn rename(src: &str, old: &str, new: &str) -> String {
    let mut out = src.to_string();
    let mut changes: Vec<(Range<usize>, String)> = titles(src, old).into_iter().map(|r| (r, written(new))).collect();
    changes.extend(renames_in_markup(src, old, new));
    changes.sort_by_key(|(r, _)| r.start);
    for (r, with) in changes.into_iter().rev() {
        out.replace_range(r, &with);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_renamed_where_a_call_takes_a_note() {
        for src in [
            r#"(field :foo "N")"#, r#"(field 'foo "N")"#, r#"(field :foo :note "N")"#, r#"(field #:foo #:note "N")"#, r#"(note:read "N" :foo)"#, r#"(note:read "N" 'foo)"#,
            r#"(string-append "x" (note-title "N"))"#, r#"(view :field 'foo :note "N" "gone")"#, r#"(note-field "N" 'foo)"#, r#"(link :to "N" "here")"#, r#"(image "N" :alt "x")"#,
            r#"(note-query :tag "N" :sort :title)"#, r#"(note-query :tag "a" :linked-to "N")"#, r#"(note-query (q:not '(:tag "N")))"#, r#"(note-query (list "A" "N") :limit 2)"#, r#"(notes->table '("N" "B"))"#,
            r#"(coqui:concatenate-notes "A" "N")"#, r#"(coqui:read-field :foo #:note "N")"#, r#"(chat "hi" :model "N")"#, r#"(note:tag-exists? "A" "N")"#, r#"(map %(note:read "N" _) xs)"#,
            "(list ; \"N\" here\n (note:age \"N\"))", r##"(f #| "N" ( |# (note:links "N"))"##, r#"(list #\( #\" (note:age "N"))"#, r#"[note:age "N"]"#, r#"(require "N")"#, r#"(or (note:read "N" :foo) "é" (note:read "Other" :foo))"#,
        ] {
            let want = match src.rfind("\"N\"") {
                Some(at) => format!("{}\"New\"{}", &src[..at], &src[at + 3..]),
                None => panic!("{src}"),
            };
            assert_eq!(rename(src, "N", "New"), want, "{src}");
        }
        assert_eq!(rename(r#"(list (note-id "N") (note-id "N"))"#, "N", "M"), r#"(list (note-id "M") (note-id "M"))"#);
        assert_eq!(rename(r#"(note-id "a\\b")"#, r"a\b", r"c\d"), r#"(note-id "c\\d")"#);
    }

    #[test]
    fn a_string_that_is_not_a_note_is_left() {
        for src in [
            r#"(string-append "N" "x")"#, r#"(display "N")"#, r#"(note:read "n" :foo)"#, r#"(note:read "NN" :foo)"#, r#"(equal? (note:read "A" :foo) "N")"#, r#"(note "A" "N")"#, r#"(list "N")"#,
            r#"; (note-id "N")"#, r#"(string-append "(note-id \"N\")")"#, r#"(note-query :title "N")"#, r#"(chat "N" :new-note "N")"#, r#"(image :path "N")"#, r#"(note-id "N"#, r#"(note-id N)"#, r#""N""#, r#"(view :field "N")"#, ")) \"N\" (",
        ] {
            assert_eq!(rename(src, "N", "New"), src, "{src}");
        }
    }
}

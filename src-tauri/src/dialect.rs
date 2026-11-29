//! Coqui's Scheme dialect: rewrites of the script source made before Steel reads it.
//!
//! - `:name` is Steel's `#:name`
//! - `%(body)` is `(lambda (_) (body))`, with `_` the argument
//! - `@{text ${expr}}` is markup (see `dialect_template`)
//!
//! A rewrite only touches code. Strings, comments (`;`, `#| |#`) and character
//! literals (`#\:`) are copied as they are, and line breaks are never added or
//! removed, so an error's line number still points at the script the author wrote.

/// If a string, a comment or a character literal starts at `i`, the index just past it.
fn verbatim_end(chars: &[char], i: usize) -> Option<usize> {
    let mut j = i;
    match chars.get(i)? {
        '"' => {
            j += 1;
            while j < chars.len() {
                match chars[j] {
                    '\\' => j += 2,
                    '"' => return Some(j + 1),
                    _ => j += 1,
                }
            }
            Some(chars.len())
        }
        ';' => {
            while j < chars.len() && chars[j] != '\n' {
                j += 1;
            }
            Some(j)
        }
        '#' if chars.get(i + 1) == Some(&'|') => {
            // a block comment, which may nest
            let mut depth = 0;
            while j < chars.len() {
                if chars[j] == '#' && chars.get(j + 1) == Some(&'|') {
                    depth += 1;
                    j += 2;
                } else if chars[j] == '|' && chars.get(j + 1) == Some(&'#') {
                    depth -= 1;
                    j += 2;
                    if depth == 0 {
                        return Some(j);
                    }
                } else {
                    j += 1;
                }
            }
            Some(chars.len())
        }
        '#' if chars.get(i + 1) == Some(&'\\') => {
            // a character such as #\: or #\space
            j += 3;
            while j < chars.len() && !is_delimiter(chars[j]) {
                j += 1;
            }
            Some(j.min(chars.len()))
        }
        _ => None,
    }
}

/// How many bytes the block comment (or string, or other text kept as it is) at the start of `s` takes.
pub fn comment_len(s: &str) -> usize {
    let chars: Vec<char> = s.chars().collect();
    let end = verbatim_end(&chars, 0).unwrap_or(1);
    chars[..end.min(chars.len())].iter().map(|c| c.len_utf8()).sum()
}

/// Steel reads a keyword as `#:name`; Coqui scripts write `:name`. `%(...)` is a
/// one-argument function whose argument is `_`: `(map %(+ _ 1) xs)`. The symbols
/// of the table below are read as the words they stand for.
pub fn rewrite(src: &str) -> String {
    rewrite_as(src, false)
}

/// `rewrite`, for a note that others `require`.
pub fn rewrite_library(src: &str) -> String {
    rewrite_as(src, true)
}

fn rewrite_as(src: &str, library: bool) -> String {
    let src = unprettify(src);
    let src = if library { std::borrow::Cow::Owned(crate::dialect_template::library(&src)) } else { crate::dialect_template::expand(&src, false) };
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len() + 8);
    let mut i = 0;
    // whether the previous character ends a token, so a `:` here starts a new one
    let mut boundary = true;
    // one entry per open bracket: whether a `%(` opened it, so a `)` is owed when it closes
    let mut open: Vec<bool> = Vec::new();
    while i < chars.len() {
        if let Some(end) = verbatim_end(&chars, i) {
            out.extend(&chars[i..end]);
            boundary = !(chars[i] == '#' && chars.get(i + 1) == Some(&'\\'));
            i = end;
            continue;
        }
        let c = chars[i];
        match c {
            '%' if boundary && chars.get(i + 1) == Some(&'(') => {
                out.push_str("(lambda (_) (");
                open.push(true);
                i += 2;
                boundary = true;
            }
            '(' | '[' => {
                out.push(c);
                open.push(false);
                i += 1;
                boundary = true;
            }
            ')' | ']' => {
                out.push(c);
                if open.pop() == Some(true) {
                    out.push(')');
                }
                i += 1;
                boundary = true;
            }
            ':' if boundary && chars.get(i + 1).is_some_and(|n| !is_delimiter(*n) && *n != ':') => {
                out.push_str("#:");
                i += 1;
                boundary = false;
            }
            _ => {
                out.push(c);
                i += 1;
                boundary = is_delimiter(c);
            }
        }
    }
    out
}

/// Words and the symbols that can stand for them, for `prettify`. Each is a whole
/// word: `string->symbol` is not touched by `->`.
pub const SYMBOLS: &[(&str, &str)] =
    &[("lambda", "λ"), ("->", "→"), ("<=", "≤"), (">=", "≥"), ("!=", "≠"), ("sqrt", "√")];

/// How many characters the template at `i` takes, if one is there.
fn template_chars(chars: &[char], i: usize) -> Option<usize> {
    if chars[i] != '@' || chars.get(i + 1) != Some(&'{') {
        return None;
    }
    let rest: String = chars[i..].iter().collect();
    rana::markup::template::read(&rest).map(|t| rest[..t.len].chars().count())
}

fn map_template(src: &str, f: &dyn Fn(&str) -> Option<&'static str>, out: &mut String) {
    use rana::markup::template::{read, Piece};
    let mut from = 0;
    for p in read(src).map(|t| t.pieces).unwrap_or_default() {
        if let Piece::Hole(r) = p {
            out.push_str(&src[from..r.start]);
            out.push_str(&map_words(&src[r.clone()], f));
            from = r.end;
        }
    }
    out.push_str(&src[from..]);
}

/// Replace each whole word of the code that `f` maps; strings, comments and
/// characters are copied as they are.
fn map_words(src: &str, f: &dyn Fn(&str) -> Option<&'static str>) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < chars.len() {
        if let Some(end) = verbatim_end(&chars, i) {
            out.extend(&chars[i..end]);
            i = end;
        } else if let Some(len) = template_chars(&chars, i) {
            // the text of a template is kept, and the code in it is code
            let template: String = chars[i..i + len].iter().collect();
            map_template(&template, &f, &mut out);
            i += len;
        } else if is_delimiter(chars[i]) {
            out.push(chars[i]);
            i += 1;
        } else {
            let start = i;
            while i < chars.len() && !is_delimiter(chars[i]) {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            match f(&word) {
                Some(replacement) => out.push_str(replacement),
                None => out.push_str(&word),
            }
        }
    }
    out
}

/// `lambda` as `λ`, and the rest of the table.
pub fn prettify(src: &str) -> String {
    map_words(src, &|w| SYMBOLS.iter().find(|(plain, _)| *plain == w).map(|(_, sym)| *sym))
}

/// The symbols of the table back as words.
pub fn unprettify(src: &str) -> String {
    map_words(src, &|w| SYMBOLS.iter().find(|(_, sym)| *sym == w).map(|(plain, _)| *plain))
}

/// Whether any code in `src` is still a word the table has a symbol for.
pub fn has_plain(src: &str) -> bool {
    prettify(src) != src
}

fn is_delimiter(c: char) -> bool {
    c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '\'' | '`' | ',' | '"' | ';')
}

#[cfg(test)]
mod tests {
    use super::{has_plain, prettify, rewrite, unprettify};

    #[test]
    fn a_colon_that_starts_a_word_becomes_a_keyword() {
        assert_eq!(rewrite("(field :title)"), "(field #:title)");
        assert_eq!(rewrite("(f :a 1 :b 2)"), "(f #:a 1 #:b 2)");
        assert_eq!(rewrite("'(a :b) `(,x :c)"), "'(a #:b) `(,x #:c)");
        assert_eq!(rewrite("[:a]"), "[#:a]");
    }

    #[test]
    fn steels_own_spelling_and_colons_inside_words_are_left_alone() {
        assert_eq!(rewrite("(field #:title)"), "(field #:title)");
        assert_eq!(rewrite("(a:b c::d)"), "(a:b c::d)");
        assert_eq!(rewrite("(list : x)"), "(list : x)");
    }

    #[test]
    fn strings_comments_and_characters_are_not_code() {
        assert_eq!(rewrite("\"a :b\" :c"), "\"a :b\" #:c");
        assert_eq!(rewrite("\"say \\\" :x\" :y"), "\"say \\\" :x\" #:y");
        assert_eq!(rewrite("; :a\n:b"), "; :a\n#:b");
        assert_eq!(rewrite("#| :a #| :b |# :c |# :d"), "#| :a #| :b |# :c |# #:d");
        assert_eq!(rewrite("(list #\\: :a)"), "(list #\\: #:a)");
    }

    #[test]
    fn percent_paren_is_a_function_of_underscore() {
        assert_eq!(rewrite("(map %(+ _ 1) xs)"), "(map (lambda (_) (+ _ 1)) xs)");
        assert_eq!(rewrite("%(f)"), "(lambda (_) (f))");
        assert_eq!(rewrite("(a %(b (c _)) d)"), "(a (lambda (_) (b (c _))) d)");
        // they nest: each `_` belongs to the nearest
        assert_eq!(rewrite("%(map %(* _ 2) _)"), "(lambda (_) (map (lambda (_) (* _ 2)) _))");
        assert_eq!(rewrite("(f %[g _])"), "(f %[g _])", "only a round bracket opens one");
    }

    #[test]
    fn percent_is_left_alone_unless_it_starts_a_word_and_a_parenthesis_follows() {
        assert_eq!(rewrite("(list % 1 50%(x) a%b)"), "(list % 1 50%(x) a%b)");
        assert_eq!(rewrite("\"%(x)\" ; %(y)\n#| %(z) |# #\\%"), "\"%(x)\" ; %(y)\n#| %(z) |# #\\%");
        assert_eq!(rewrite("(f \")\" %(g \")\"))"), "(f \")\" (lambda (_) (g \")\")))");
    }

    #[test]
    fn a_short_function_and_a_keyword_work_together() {
        assert_eq!(rewrite("(map %(field :title :note _) ns)"), "(map (lambda (_) (field #:title #:note _)) ns)");
    }

    #[test]
    fn symbols_stand_for_words_and_the_reader_takes_either() {
        assert_eq!(prettify("(lambda (x) (sqrt x))"), "(λ (x) (√ x))");
        assert_eq!(prettify("(if (<= a b) (f a) (g a))"), "(if (≤ a b) (f a) (g a))");
        assert_eq!(prettify("(if (>= a 1) (!= a b) (-> x))"), "(if (≥ a 1) (≠ a b) (→ x))");
        assert_eq!(unprettify("(λ (x) (√ x))"), "(lambda (x) (sqrt x))");
        assert_eq!(rewrite("(map (λ (x) (√ x)) xs)"), "(map (lambda (x) (sqrt x)) xs)");
        assert_eq!(rewrite("(λ (x) (≤ x 1))"), "(lambda (x) (<= x 1))");
        assert_eq!(rewrite("(map %(√ _) xs)"), "(map (lambda (_) (sqrt _)) xs)");
    }

    #[test]
    fn only_whole_words_of_code_change() {
        assert_eq!(prettify("(string->symbol x) lambda-list sqrtx a<=b"), "(string->symbol x) lambda-list sqrtx a<=b");
        assert_eq!(prettify("\"lambda\" ; lambda\n#| lambda |# #\\lambda lambda"), "\"lambda\" ; lambda\n#| lambda |# #\\lambda λ");
        assert_eq!(unprettify("\"λ\" ; λ\nλ"), "\"λ\" ; λ\nlambda");
        assert_eq!(prettify(":lambda #:lambda"), ":lambda #:lambda");
    }

    #[test]
    fn prettify_and_back_is_the_same_text() {
        let src = "(define (f xs)\n  (map (lambda (x) (if (<= x 1) 1 (sqrt x))) xs)) ; lambda \"->\"";
        assert_eq!(unprettify(&prettify(src)), src);
        assert!(has_plain(src) && !has_plain(&prettify(src)));
    }

    #[test]
    fn lines_do_not_move() {
        let src = "(a\n :b\n \"x\ny\" :c)";
        assert_eq!(rewrite(src).lines().count(), src.lines().count());
    }
}

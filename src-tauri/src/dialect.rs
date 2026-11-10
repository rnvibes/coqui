//! Coqui's Scheme dialect: rewrites of the script source made before Steel reads it.
//!
//! A rewrite only touches code. Strings, comments (`;`, `#| |#`) and character
//! literals (`#\:`) are copied as they are, and line breaks are never added or
//! removed, so an error's line number still points at the script the author wrote.

/// Steel reads a keyword as `#:name`; Coqui scripts write `:name`.
pub fn rewrite(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len() + 8);
    let mut i = 0;
    // whether the previous character ends a token, so a `:` here starts a new one
    let mut boundary = true;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '"' => {
                out.push(c);
                i += 1;
                while i < chars.len() {
                    out.push(chars[i]);
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        i += 1;
                        out.push(chars[i]);
                    } else if chars[i] == '"' {
                        break;
                    }
                    i += 1;
                }
                i += 1;
                boundary = true;
            }
            ';' => {
                while i < chars.len() && chars[i] != '\n' {
                    out.push(chars[i]);
                    i += 1;
                }
                boundary = true;
            }
            '#' if chars.get(i + 1) == Some(&'|') => {
                // a block comment, which may nest
                let mut depth = 0;
                while i < chars.len() {
                    if chars[i] == '#' && chars.get(i + 1) == Some(&'|') {
                        depth += 1;
                        out.push_str("#|");
                        i += 2;
                    } else if chars[i] == '|' && chars.get(i + 1) == Some(&'#') {
                        depth -= 1;
                        out.push_str("|#");
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        out.push(chars[i]);
                        i += 1;
                    }
                }
                boundary = true;
            }
            '#' if chars.get(i + 1) == Some(&'\\') => {
                // a character literal such as #\: or #\space
                out.push_str("#\\");
                i += 2;
                if let Some(&ch) = chars.get(i) {
                    out.push(ch);
                    i += 1;
                }
                while i < chars.len() && !is_delimiter(chars[i]) {
                    out.push(chars[i]);
                    i += 1;
                }
                boundary = false;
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

fn is_delimiter(c: char) -> bool {
    c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | '\'' | '`' | ',' | '"' | ';')
}

#[cfg(test)]
mod tests {
    use super::rewrite;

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
    fn lines_do_not_move() {
        let src = "(a\n :b\n \"x\ny\" :c)";
        assert_eq!(rewrite(src).lines().count(), src.lines().count());
    }
}

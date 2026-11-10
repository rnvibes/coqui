//! Links in note text: finding them, and renaming a target.
//!
//! A link is a tag, `<link to="Title">label</link>`, and a transclusion is
//! `<transclude note="Title"/>`. The parser is the only reader of the markup,
//! so what it renders as a link and what is found here cannot disagree: this
//! module asks the parser, which records the span of each target value.

pub use crate::markup::{is_external, LinkRef};
use crate::markup::parse_full;

/// Why `title` cannot be a note title, or None. These characters would make
/// the title impossible to write in a `to="..."` value.
pub fn title_problem(title: &str) -> Option<String> {
    if title.contains(['|', '[', ']', '"', '\n', '\r']) {
        return Some("a title can't contain | [ ] \" or a line break, because a link could not be written to it".into());
    }
    None
}

/// Every note-or-URL link and transclusion in `src`, in order.
pub fn scan_links(src: &str) -> Vec<LinkRef> {
    parse_full(src).links
}

/// `src` with `old` replaced by `new` as the target of every link that names
/// it exactly (case-sensitive). Everything else in the text is kept.
pub fn rename_target(src: &str, old: &str, new: &str) -> String {
    let mut out = src.to_string();
    for l in scan_links(src).iter().rev().filter(|l| l.target == old) {
        out.replace_range(l.start..l.end, new);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets(src: &str) -> Vec<String> {
        scan_links(src).into_iter().map(|l| l.target).collect()
    }

    #[test]
    fn finds_links_and_transclusions_in_order() {
        assert_eq!(
            targets("a <link to=\"Berserk\">b</link> c <link to=\" Dune \"/> d <transclude note=\"Other\"/>"),
            ["Berserk", "Dune", "Other"]
        );
    }

    #[test]
    fn code_scripts_backticks_and_escapes_hold_no_links() {
        let src = "`<link to=\"a\"/>`\n<code>\n<link to=\"b\"/>\n</code>\n<script>\n<link to=\"d\"/>\n</script>\n\\<link to=\"e\"/>\n<link to=\"ok\"/>";
        assert_eq!(targets(src), ["ok"]);
    }

    #[test]
    fn broken_tags_are_not_links() {
        assert!(targets("<link>x</link> <link to=\"\"/> <link to=\"a\" <link to=\"unterminated").is_empty());
        assert!(targets("[[Old style]] [x](url)").is_empty());
    }

    #[test]
    fn external_targets_are_recognised() {
        assert!(is_external("https://example.com"));
        assert!(is_external("mailto:a@b.c"));
        assert!(!is_external("Berserk"));
    }

    #[test]
    fn renaming_a_target_keeps_labels_and_leaves_lookalikes() {
        let src = "<link to=\"Old\">x</link> <link to='Old'/> <link to=\"old\"/> <link to=\"Older\"/> `<link to=\"Old\"/>` <transclude note=\"Old\"/>";
        assert_eq!(
            rename_target(src, "Old", "New"),
            "<link to=\"New\">x</link> <link to='New'/> <link to=\"old\"/> <link to=\"Older\"/> `<link to=\"Old\"/>` <transclude note=\"New\"/>"
        );
    }

    #[test]
    fn titles_that_cannot_be_linked_are_refused() {
        assert!(title_problem("a|b").is_some());
        assert!(title_problem("a [b]").is_some());
        assert!(title_problem("say \"hi\"").is_some());
        assert!(title_problem("two\nlines").is_some());
        assert!(title_problem("C# and Na/K pump, 100% (done) <x> *y*").is_none());
    }
}

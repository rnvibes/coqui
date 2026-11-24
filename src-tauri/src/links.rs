//! Links in note text: finding them, and renaming a target.
//!
//! A link is a tag, `<link to="Title">label</link>`, and a transclusion is
//! `{{Title}}` or `<view note="Title"/>`. The parser is the only reader of the markup,
//! so what it renders as a link and what is found here cannot disagree: this
//! module asks the parser, which records the span of each target value.

pub use crate::markup::{is_external, LinkRef};
use crate::markup::parse_full;

/// The address to open for a link's `href`: web and mail addresses only, as written but for the
/// spaces around it. Anything else (a note, a relative path, `javascript:`, `file:`) is not opened.
pub fn external_url(href: &str) -> Option<&str> {
    let h = href.trim();
    let lower = h.to_ascii_lowercase();
    ["http://", "https://", "mailto:"].iter().any(|p| lower.starts_with(p)).then_some(h)
}

/// Open an external link: `http://` and `https://` URLs open in the Chromium browser instance
/// (launching one if none exists), `mailto:` opens in the system mail program, and anything else
/// does nothing. Left alone, the Tauri webview would navigate the whole window away from the app.
#[tauri::command]
pub async fn open_external<R: tauri::Runtime>(app: tauri::AppHandle<R>, url: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let Some(u) = external_url(&url).map(str::to_string) else {
        return Ok(());
    };
    let lower = u.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        tauri::async_runtime::spawn_blocking(move || crate::chromium::manager().open_url(&u).map(|_| ()))
            .await
            .map_err(|e| format!("Failed to open URL in Chromium: {e}"))?
    } else {
        app.opener().open_url(&u, None::<&str>).map_err(|e| format!("Could not open {u}: {e}"))
    }
}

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
    let parsed = parse_full(src);
    let mut links = parsed.links;
    for script in parsed.scripts {
        // the markup a script holds in `@{...}`
        links.extend(crate::scheme_refs::links(&src[script.clone()]).into_iter().map(|l| LinkRef { start: script.start + l.start, end: script.start + l.end, target: l.target }));
    }
    links.sort_by_key(|l| l.start);
    links
}

/// `src` with `old` replaced by `new` as the target of every link that names
/// it exactly (case-sensitive), and wherever its scripts, and its `@(...)`, name it
/// as a note (see `scheme_refs`). Everything else in the text is kept.
pub fn rename_target(src: &str, old: &str, new: &str) -> String {
    let parsed = parse_full(src);
    let mut changes: Vec<(std::ops::Range<usize>, String)> =
        parsed.links.iter().filter(|l| l.target == old).map(|l| (l.start..l.end, new.to_string())).collect();
    for script in parsed.scripts {
        let in_markup = crate::scheme_refs::renames_in_markup(&src[script.clone()], old, new).into_iter();
        changes.extend(in_markup.map(|(r, with)| (script.start + r.start..script.start + r.end, with)));
        let found = crate::scheme_refs::titles(&src[script.clone()], old).into_iter();
        changes.extend(found.map(|r| (script.start + r.start..script.start + r.end, crate::scheme_refs::written(new))));
    }
    changes.sort_by_key(|(r, _)| r.start);
    changes.dedup_by_key(|(r, _)| r.start);
    let mut out = src.to_string();
    for (r, with) in changes.into_iter().rev() {
        out.replace_range(r, &with);
    }
    out
}

/// A note's text after a rename of another: markup, or Scheme. Text of any other kind is left as it is.
pub fn rename_in_content(text: &str, content_type: &str, old: &str, new: &str) -> String {
    if crate::content_type::is_markup(content_type) {
        rename_target(text, old, new)
    } else if [crate::content_type::SCHEME, crate::content_type::SYSTEM].contains(&content_type) {
        crate::scheme_refs::rename(text, old, new)
    } else {
        text.to_string()
    }
}

/// A field's text after a rename: markup, or Scheme when it begins with a parenthesis, as `coqui:title` may.
pub fn rename_in_field(text: &str, old: &str, new: &str) -> String {
    let text = rename_target(text, old, new);
    if text.trim_start().starts_with('(') { crate::scheme_refs::rename(&text, old, new) } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets(src: &str) -> Vec<String> {
        scan_links(src).into_iter().map(|l| l.target).collect()
    }

    #[test]
    fn only_web_and_mail_addresses_are_opened() {
        for ok in ["https://example.org/a?b=c", "http://x.org", "HTTPS://X.ORG", "mailto:a@b.c", "  https://x.org  "] {
            assert_eq!(external_url(ok), Some(ok.trim()), "{ok}");
        }
        for bad in ["javascript:alert(1)", "data:text/html,x", "file:///etc/passwd", "tel:123", "other.md", "#frag", "/path", "", "ftp://x", "https"] {
            assert_eq!(external_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn finds_links_and_transclusions_in_order() {
        assert_eq!(
            targets("a <link to=\"Berserk\">b</link> c <link to=\" Dune \"/> d <view note=\"Other\"/>"),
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
        assert!(targets("[x](url) [[]] [[|]] [[a|]] [[a [b]]] [[a\nb]] [[a|b|c]] \\[[d]] [[unclosed").is_empty());
    }

    #[test]
    fn double_bracket_links_are_links() {
        assert_eq!(targets("see [[Berserk]], [[the manga|Berserk]] and [[ Dune ]] <link to=\"Other\"/>"), ["Berserk", "Berserk", "Dune", "Other"]);
        assert!(targets("`[[a]]` <code>[[b]]</code> <script>[[c]]</script> <math>[[d]]</math>").is_empty());
    }

    #[test]
    fn renaming_rewrites_double_bracket_links_and_keeps_their_labels() {
        let src = "[[Old]] [[a label|Old]] [[ Old ]] [[Older]] [[old]] `[[Old]]` <link to=\"Old\"/>";
        assert_eq!(rename_target(src, "Old", "New"), "[[New]] [[a label|New]] [[ New ]] [[Older]] [[old]] `[[Old]]` <link to=\"New\"/>");
    }

    #[test]
    fn external_targets_are_recognised() {
        assert!(is_external("https://example.com"));
        assert!(is_external("mailto:a@b.c"));
        assert!(!is_external("Berserk"));
    }

    #[test]
    fn renaming_a_target_keeps_labels_and_leaves_lookalikes() {
        let src = "<link to=\"Old\">x</link> <link to='Old'/> <link to=\"old\"/> <link to=\"Older\"/> `<link to=\"Old\"/>` <view note=\"Old\"/>";
        assert_eq!(
            rename_target(src, "Old", "New"),
            "<link to=\"New\">x</link> <link to='New'/> <link to=\"old\"/> <link to=\"Older\"/> `<link to=\"Old\"/>` <view note=\"New\"/>"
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

//! The auditor: model output on its way into a note.
//!
//! What a model writes is not always the markdown the rest of Coqui expects: lists whose items are parted by blank
//! lines, and so on. The auditor takes the reply as it stands in memory, whether it is half given or whole, puts it
//! right, and says what it changed. The note only ever receives what the auditor returned, so a partial write and the
//! final one agree.
//!
//! Rules reshape; they never remove what the model said. Giving the same text back through the auditor changes nothing.

/// A reply after the auditor, and what it did to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Audited {
    pub text: String,
    /// The rules that changed something, each named once, in the order they ran.
    pub findings: Vec<&'static str>,
}

/// Put a model's markdown reply right.
pub fn audit(markdown: &str) -> Audited {
    let mut text = markdown.to_string();
    let mut findings = Vec::new();
    for (name, rule) in RULES {
        let next = rule(&text);
        if next != text {
            findings.push(*name);
            text = next;
        }
    }
    Audited { text, findings }
}

type Rule = fn(&str) -> String;

/// In the order they run.
const RULES: &[(&str, Rule)] = &[("loose-list", tighten_lists)];

/// A line that opens a list item: a bullet or a number, then a space.
fn is_item(line: &str) -> bool {
    let t = line.trim_start();
    if let Some(rest) = t.strip_prefix(['-', '*', '+']) {
        return rest.starts_with(' ');
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    let after = &t[digits..];
    (1..=9).contains(&digits) && (after.starts_with(". ") || after.starts_with(") "))
}

fn is_fence(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("```") || t.starts_with("~~~")
}

/// Blank lines between one list item and the next are dropped, so the list reads as one list however far into the reply
/// it is. A blank line after an item's own paragraph or code, before the next item, stays, and code fences are left
/// alone.
fn tighten_lists(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<&str> = Vec::with_capacity(lines.len());
    let mut fenced = false;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if is_fence(line) {
            fenced = !fenced;
        }
        out.push(line);
        i += 1;
        if fenced || !is_item(line) {
            continue;
        }
        // an item line followed by blanks, then another item line: the blanks go
        let mut j = i;
        while j < lines.len() && lines[j].trim().is_empty() {
            j += 1;
        }
        if j > i && j < lines.len() && is_item(lines[j]) {
            i = j;
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loose_list_is_tightened() {
        let a = audit("1. one\n\n2. two\n\n3. three\n");
        assert_eq!(a.text, "1. one\n2. two\n3. three\n");
        assert_eq!(a.findings, vec!["loose-list"]);
        assert_eq!(audit("- a\n\n- b").text, "- a\n- b");
    }

    #[test]
    fn nested_items_are_tightened_too() {
        assert_eq!(audit("- a\n\n  - b\n\n  - c\n").text, "- a\n  - b\n  - c\n");
    }

    #[test]
    fn text_between_items_and_blank_lines_after_a_paragraph_stay() {
        let md = "Intro:\n\n- a\n\n  more about a\n\n- b\n";
        assert_eq!(audit(md).text, md);
        assert!(audit(md).findings.is_empty());
    }

    #[test]
    fn code_fences_are_not_touched() {
        let md = "```\n- a\n\n- b\n```\n";
        assert_eq!(audit(md).text, md);
    }

    #[test]
    fn auditing_twice_changes_nothing() {
        let once = audit("1. a\n\n2. b\n\ntext\n\n- c\n\n- d").text;
        let twice = audit(&once);
        assert_eq!(twice.text, once);
        assert!(twice.findings.is_empty());
    }

    #[test]
    fn a_half_given_reply_is_audited_as_it_stands() {
        assert_eq!(audit("1. one\n\n2. tw").text, "1. one\n2. tw");
        assert_eq!(audit("1. one\n\n").text, "1. one\n\n");
    }

    #[test]
    fn bold_and_rules_are_not_items() {
        let md = "**a**\n\n**b**\n\n---\n\n- x\n";
        assert_eq!(audit(md).text, md);
    }
}

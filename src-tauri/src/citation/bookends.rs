#![allow(dead_code)]
//! A document's bibliographic identity from its two ends, model-free.
//!
//! Ported in spirit from suri's `store/bookends.{h,cc}`: front and back matter are the two
//! regions of a document that are positionally predictable and format-rigid, so identifiers,
//! the copyright year, the imprint and the edition are a positional read, not a semantic one.
//! Extended for papers, which have no copyright page: a DOI or an arXiv stamp is their identity.
//!
//! Layering matches [`merge_citation`]: what the file declares wins over what a page was
//! parsed into, and a back-matter guess never overwrites a front-matter find.

use super::identity::{merge_citation, Citation};

/// What a document says about itself before anyone reads it (a PDF's info dictionary, say).
#[derive(Debug, Clone, Default)]
pub struct Identity {
    pub title: String,
    pub author: String,
    pub subject: String,
    pub keywords: String,
    pub path: String,
}

/// How far into each end the scan reads.
#[derive(Debug, Clone, Copy)]
pub struct Window {
    /// Title page, copyright page, and a little slack.
    pub front_pages: usize,
    /// How far past `front_pages` the window may reach to find a copyright page.
    pub front_scan_cap: usize,
    /// A colophon, a printing line and a back-cover ISBN.
    pub back_pages: usize,
}

impl Default for Window {
    fn default() -> Self {
        Self { front_pages: 3, front_scan_cap: 12, back_pages: 2 }
    }
}

/// The front pages: `front_pages`, extended (up to the cap) through the first copyright marker.
pub fn front_pages(pages: &[String], window: Window) -> &[String] {
    let base = window.front_pages.min(pages.len());
    let cap = window.front_scan_cap.min(pages.len());
    for (i, page) in pages.iter().enumerate().take(cap) {
        if page.lines().any(|l| !copyright_line(l).is_empty()) {
            return &pages[..(i + 1).max(base)];
        }
    }
    &pages[..base]
}

/// The back pages, never overlapping the front ones.
pub fn back_pages(pages: &[String], window: Window) -> &[String] {
    let front = front_pages(pages, window).len();
    let start = pages.len().saturating_sub(window.back_pages).max(front);
    &pages[start..]
}

/// What the rules can say about a document, from `identity` and its `pages` (page text, in
/// order). The result is always usable as a base: fields found are tagged `bookends`.
pub fn scan(identity: &Identity, pages: &[String], window: Window) -> Citation {
    let front = front_pages(pages, window);
    let back = back_pages(pages, window);
    // Front wins: a field the opening pages stated is never replaced by a back-matter guess.
    let from_front = scan_text(front.iter().flat_map(|p| p.lines()));
    let from_back = scan_text(back.iter().flat_map(|p| p.lines()));
    let mut scanned = merge_citation(&from_front, &from_back);

    // The file's own claims outrank anything parsed from a page.
    let mut declared = Citation::default();
    put(&mut declared, "title", &clean_declared(&identity.title));
    let authors: Vec<&str> = identity.author.split(';').map(str::trim).filter(|a| !a.is_empty()).collect();
    put(&mut declared, "author", &authors.join(" and "));
    put(&mut declared, "keywords", identity.keywords.trim());
    declared.source = "metadata".into();
    scanned = merge_citation(&declared, &scanned);

    if scanned.entry_type.is_empty() {
        scanned.entry_type = guess_entry_type(&scanned, front).into();
    }
    scanned.source = "bookends".into();
    scanned
}

fn put(cite: &mut Citation, name: &str, value: &str) {
    if !value.is_empty() {
        cite.fields.insert(name.to_string(), value.to_string());
    }
}

/// An info-dictionary title is often a filename or a producer's default.
fn clean_declared(title: &str) -> String {
    let t = title.trim();
    let lower = t.to_lowercase();
    let junk = lower.is_empty()
        || lower.ends_with(".pdf")
        || lower.ends_with(".doc")
        || lower.ends_with(".docx")
        || lower.starts_with("microsoft word")
        || lower.starts_with("untitled")
        || lower == "title";
    if junk { String::new() } else { t.to_string() }
}

fn scan_text<'a>(lines: impl Iterator<Item = &'a str>) -> Citation {
    let mut cite = Citation { source: "bookends".into(), ..Citation::default() };
    for line in lines {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        for (name, found) in [
            ("doi", doi_from(line)),
            ("eprint", arxiv_from(line)),
            ("isbn", isbn_from(line)),
            ("issn", issn_from(line)),
            ("edition", edition_from(line)),
            ("year", copyright_year(line)),
        ] {
            if !cite.has(name) && !found.is_empty() {
                cite.fields.insert(name.to_string(), found);
            }
        }
        if !cite.has("publisher") {
            if let Some((place, publisher)) = imprint_from(line) {
                put(&mut cite, "publisher", &publisher);
                if !place.is_empty() {
                    put(&mut cite, "address", &place);
                }
            }
        }
    }
    if cite.has("eprint") {
        cite.fields.insert("archiveprefix".into(), "arXiv".into());
    }
    cite
}

/// `book` with an ISBN, `misc` with only an arXiv stamp (a preprint), `article` with a DOI.
fn guess_entry_type(cite: &Citation, front: &[String]) -> &'static str {
    if cite.has("isbn") {
        "book"
    } else if cite.has("eprint") {
        "misc"
    } else if cite.has("doi") || cite.has("issn") {
        "article"
    } else if front.iter().flat_map(|p| p.lines()).any(|l| {
        let l = l.to_lowercase();
        l.contains("proceedings of") || l.contains("conference on")
    }) {
        "inproceedings"
    } else if front.iter().flat_map(|p| p.lines()).any(|l| {
        let l = l.to_lowercase();
        l.contains("dissertation") || l.contains("thesis")
    }) {
        "phdthesis"
    } else {
        "misc"
    }
}

fn is_doi_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "-._;()/:<>".contains(c)
}

/// A DOI (`10.1000/xyz`) on the line, without trailing punctuation.
pub fn doi_from(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find("10.") {
        let start = from + at;
        from = start + 3;
        let rest = &line[start + 3..];
        let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
        if !(4..=9).contains(&digits) || !rest[digits..].starts_with('/') {
            continue;
        }
        let tail: String = rest[digits + 1..].chars().take_while(|c| is_doi_char(*c)).collect();
        let tail = tail.trim_end_matches(|c: char| ".,;:)>".contains(c));
        if tail.is_empty() {
            continue;
        }
        return format!("10.{}/{}", &rest[..digits], tail);
    }
    String::new()
}

/// An arXiv identifier: `arXiv:1706.03762v7`, `arXiv:hep-th/9901001`. Whitespace after the colon
/// and the rotated margin stamp's habit of spacing out characters are tolerated; the category
/// bracket and date that follow it are not part of the id.
pub fn arxiv_from(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let Some(at) = lower.find("arxiv") else { return String::new() };
    let rest = line[at + 5..].trim_start_matches(|c: char| c == ':' || c.is_whitespace());
    let compact: String = rest.chars().take(40).filter(|c| !c.is_whitespace()).collect();
    // New style: YYMM.NNNN or YYMM.NNNNN with an optional version.
    let digits = compact.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 4 && compact[4..].starts_with('.') {
        let n = compact[5..].chars().take_while(|c| c.is_ascii_digit()).count();
        if n == 4 || n == 5 {
            let mut id = compact[..5 + n].to_string();
            let tail = &compact[5 + n..];
            if let Some(v) = tail.strip_prefix('v') {
                let vn: String = v.chars().take_while(|c| c.is_ascii_digit()).collect();
                if !vn.is_empty() {
                    id.push('v');
                    id.push_str(&vn);
                }
            }
            return id;
        }
    }
    // Old style: category/YYMMNNN.
    if let Some(slash) = compact.find('/') {
        let (cat, num) = (&compact[..slash], &compact[slash + 1..]);
        let n: String = num.chars().take_while(|c| c.is_ascii_digit()).collect();
        if n.len() == 7 && !cat.is_empty() && cat.chars().all(|c| c.is_ascii_lowercase() || c == '-' || c == '.') {
            return format!("{cat}/{n}");
        }
    }
    String::new()
}

/// An ISBN-10 or -13 stated after the word `isbn`, as digits (and a trailing `X` check).
pub fn isbn_from(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let Some(at) = lower.find("isbn") else { return String::new() };
    let mut rest = line[at + 4..].trim_start();
    // "ISBN-13:" and "ISBN-10" name the form, they are not digits of the number.
    for qualifier in ["-13", "-10"] {
        if let Some(r) = rest.strip_prefix(qualifier) {
            rest = r;
            break;
        }
    }
    let mut digits = String::new();
    for c in rest.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else if (c == 'X' || c == 'x') && digits.len() == 9 {
            digits.push('X');
        } else if digits.is_empty() || c == '-' || c == ' ' {
            // Skip text such as "(pbk.)" before the number, and separators within it.
            continue;
        } else {
            break;
        }
        if digits.len() == 13 {
            break;
        }
    }
    if digits.len() == 13 || digits.len() == 10 { digits } else { String::new() }
}

/// An ISSN `1234-5678`, after the word `issn`.
pub fn issn_from(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let Some(at) = lower.find("issn") else { return String::new() };
    let rest: Vec<char> = line[at + 4..].chars().skip_while(|c| !c.is_ascii_digit()).take(9).collect();
    let text: String = rest.iter().collect();
    let ok = text.len() == 9
        && text.as_bytes()[4] == b'-'
        && text.chars().enumerate().all(|(i, c)| i == 4 || c.is_ascii_digit() || (i == 8 && (c == 'X' || c == 'x')));
    if ok { text } else { String::new() }
}

fn plausible_year(s: &str) -> bool {
    s.len() == 4 && s.parse::<u32>().is_ok_and(|y| (1400..=2100).contains(&y))
}

/// The first year a copyright line states (`© 2003 ...`, `Copyright 2017 ...`).
pub fn copyright_year(line: &str) -> String {
    // ASCII lowercasing keeps byte offsets, so `at` indexes `line` directly.
    let lower = line.to_ascii_lowercase();
    let at = lower
        .find("copyright")
        .map(|i| i + "copyright".len())
        .or_else(|| line.find('©').map(|i| i + '©'.len_utf8()));
    let Some(at) = at else { return String::new() };
    let mut digits = String::new();
    for c in line[at..].chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            if plausible_year(&digits) {
                return digits;
            }
            digits.clear();
        }
    }
    String::new()
}

/// A non-empty result when the line carries a copyright marker.
pub fn copyright_line(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    if lower.contains("copyright") || line.contains('©') { line.trim().to_string() } else { String::new() }
}

/// The edition statement, normalized to `<word> edition` (`Second Edition`, `2nd ed.`).
pub fn edition_from(line: &str) -> String {
    let words: Vec<String> = line
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .map(|w| w.trim_matches(|c: char| c == '.' || c == '(' || c == ')').to_lowercase())
        .filter(|w| !w.is_empty())
        .collect();
    for (i, w) in words.iter().enumerate() {
        if (w == "edition" || w == "ed") && i > 0 {
            let prev = &words[i - 1];
            let ordinal = prev.ends_with("st") || prev.ends_with("nd") || prev.ends_with("rd") || prev.ends_with("th");
            const NAMES: [&str; 12] = [
                "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth",
                "revised", "expanded",
            ];
            if (ordinal && prev.chars().next().is_some_and(|c| c.is_ascii_digit())) || NAMES.contains(&prev.as_str()) {
                return format!("{prev} edition");
            }
        }
    }
    String::new()
}

/// A `<Place>: <Publisher>[, year]` imprint, or a `Publisher: X` line. Returns (place, publisher).
pub fn imprint_from(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    let lower = line.to_lowercase();
    if let Some(rest) = lower.strip_prefix("publisher:") {
        let value = strip_tail(line[line.len() - rest.len()..].trim());
        return (!value.is_empty()).then(|| (String::new(), value));
    }
    let colon = line.find(':')?;
    let (place, publisher) = (line[..colon].trim(), line[colon + 1..].trim());
    let publisher = strip_tail(publisher);
    let starts_alpha = |s: &str| s.chars().next().is_some_and(|c| c.is_alphabetic());
    if place.is_empty() || place.split_whitespace().count() > 3 || !starts_alpha(place) || !starts_alpha(&publisher) {
        return None;
    }
    if publisher.len() < 2 || publisher.contains(':') || place.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    const NOT_PUBLISHERS: [&str; 10] =
        ["printed", "published", "copyright", "all rights", "no part", "doi", "isbn", "arxiv", "email", "http"];
    let pl = publisher.to_lowercase();
    let ll = place.to_lowercase();
    if NOT_PUBLISHERS.iter().any(|v| pl.starts_with(v) || ll.starts_with(v)) {
        return None;
    }
    // Looks like a place to a human only when capitalized.
    if !place.chars().next().is_some_and(char::is_uppercase) {
        return None;
    }
    Some((place.to_string(), publisher))
}

/// Drop a trailing imprint year and punctuation: `Pearson, 2003.` → `Pearson`.
fn strip_tail(value: &str) -> String {
    let mut v = value.trim().trim_end_matches(|c: char| ".,;".contains(c)).to_string();
    if let Some(comma) = v.rfind(',') {
        if plausible_year(v[comma + 1..].trim()) {
            v.truncate(comma);
        }
    }
    v.trim().trim_end_matches(|c: char| ".,;".contains(c)).to_string()
}

/// `"Ashish Vaswani"` → `"Vaswani, Ashish"`; a name already in `Last, First` form is kept.
pub fn bibtex_name(name: &str) -> String {
    let name = name.trim().trim_matches(|c: char| "*†‡§".contains(c)).trim();
    if name.contains(',') {
        return name.to_string();
    }
    const SUFFIXES: [&str; 5] = ["jr", "jr.", "sr", "sr.", "iii"];
    const PARTICLES: [&str; 8] = ["van", "von", "de", "der", "den", "da", "di", "la"];
    let mut words: Vec<&str> = name.split_whitespace().collect();
    if words.len() < 2 {
        return name.to_string();
    }
    let suffix = words.last().filter(|w| SUFFIXES.contains(&w.to_lowercase().as_str())).copied();
    if suffix.is_some() {
        words.pop();
    }
    let mut start = words.len() - 1;
    while start > 1 && PARTICLES.contains(&words[start - 1].to_lowercase().as_str()) {
        start -= 1;
    }
    let family = words[start..].join(" ");
    let given = words[..start].join(" ");
    match suffix {
        Some(s) => format!("{family}, {s}, {given}"),
        None => format!("{family}, {given}"),
    }
}

/// Fold text for comparing what a model returned with what a page said: lowercase, ligatures
/// expanded, soft hyphens and line-break hyphenation removed, everything but letters and digits
/// dropped.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{FB00}' => out.push_str("ff"),
            '\u{FB01}' => out.push_str("fi"),
            '\u{FB02}' => out.push_str("fl"),
            '\u{FB03}' => out.push_str("ffi"),
            '\u{FB04}' => out.push_str("ffl"),
            '\u{AD}' => {}
            c if c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ => {}
        }
    }
    out
}

/// Whether `value` (a title, an author list, a venue) really appears in `text`. Authors are
/// checked name by name on the family name, since a page prints `Ashish Vaswani*` and BibTeX
/// says `Vaswani, Ashish`. A model that recalled a title from training rather than reading it
/// fails here.
pub fn grounded(field: &str, value: &str, text: &str) -> bool {
    let haystack = fold(text);
    let value = value.trim();
    if value.is_empty() {
        return false;
    }
    if field == "author" || field == "editor" {
        let names = super::identity::split_authors(value);
        return !names.is_empty()
            && names.iter().all(|n| {
                let family = fold(&super::identity::family_name(n));
                !family.is_empty() && haystack.contains(&family)
            });
    }
    haystack.contains(&fold(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(text: &[&str]) -> Vec<String> {
        text.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn doi_isbn_arxiv_and_issn_are_read_from_a_line() {
        assert_eq!(doi_from("https://doi.org/10.1145/3290605.3300233."), "10.1145/3290605.3300233");
        assert_eq!(doi_from("DOI: 10.1016/j.cell.2020.01.001, vol 5"), "10.1016/j.cell.2020.01.001");
        assert_eq!(doi_from("version 10.5 of the 2020 spec"), "");
        assert_eq!(isbn_from("ISBN-13: 978-0-521-59271-0 (hardback)"), "9780521592710");
        assert_eq!(isbn_from("ISBN 0-521-59271-2"), "0521592712");
        assert_eq!(issn_from("ISSN 0028-0836"), "0028-0836");
        assert_eq!(arxiv_from("arXiv:1706.03762v7 [cs.CL] 2 Aug 2023"), "1706.03762v7");
        assert_eq!(arxiv_from("arXiv : 1706 . 03762 v7"), "1706.03762v7");
        assert_eq!(arxiv_from("arXiv:hep-th/9901001v2"), "hep-th/9901001");
        assert_eq!(arxiv_from("see the arXiv for details"), "");
    }

    #[test]
    fn a_copyright_line_gives_its_first_year_and_publisher_imprint() {
        assert_eq!(copyright_year("© Cambridge University Press 2003"), "2003");
        assert_eq!(copyright_year("Copyright 2017 by The Authors. All rights reserved."), "2017");
        assert_eq!(copyright_year("In 1999 we saw 2003 things"), "");
        assert_eq!(
            imprint_from("New York: Springer, 2003."),
            Some(("New York".to_string(), "Springer".to_string()))
        );
        assert_eq!(imprint_from("Publisher: MIT Press"), Some((String::new(), "MIT Press".to_string())));
        assert_eq!(imprint_from("Printed in: the United States"), None);
        assert_eq!(edition_from("Second Edition"), "second edition");
        assert_eq!(edition_from("3rd ed."), "3rd edition");
        assert_eq!(edition_from("The editor said so"), "");
    }

    #[test]
    fn names_flip_to_bibtex_form() {
        assert_eq!(bibtex_name("Ashish Vaswani*"), "Vaswani, Ashish");
        assert_eq!(bibtex_name("Aidan N. Gomez†"), "Gomez, Aidan N.");
        assert_eq!(bibtex_name("Ludwig van Beethoven"), "van Beethoven, Ludwig");
        assert_eq!(bibtex_name("Jaynes, E. T."), "Jaynes, E. T.");
        assert_eq!(bibtex_name("Martin Luther King Jr."), "King, Jr., Martin Luther");
    }

    #[test]
    fn a_papers_first_page_gives_its_arxiv_identity() {
        let page = "Provided proper attribution is provided, Google hereby grants permission\n\
            Attention Is All You Need\n\
            Ashish Vaswani* Noam Shazeer*\n\
            arXiv:1706.03762v7 [cs.CL] 2 Aug 2023";
        let cite = scan(&Identity::default(), &pages(&[page, "body", "refs"]), Window::default());
        assert_eq!(cite.field("eprint"), "1706.03762v7");
        assert_eq!(cite.field("archiveprefix"), "arXiv");
        assert_eq!(cite.entry_type, "misc");
        assert_eq!(cite.source, "bookends");
    }

    #[test]
    fn a_books_copyright_page_gives_publisher_year_edition_and_isbn() {
        let book = pages(&[
            "Probability Theory",
            "Second Edition\nCambridge: Cambridge University Press, 2003\n© 2003 E. T. Jaynes\nISBN 978-0-521-59271-0",
            "Contents",
        ]);
        let cite = scan(&Identity::default(), &book, Window::default());
        assert_eq!(cite.entry_type, "book");
        assert_eq!(cite.field("isbn"), "9780521592710");
        assert_eq!(cite.field("year"), "2003");
        assert_eq!(cite.field("publisher"), "Cambridge University Press");
        assert_eq!(cite.field("edition"), "second edition");
    }

    #[test]
    fn the_files_own_claims_outrank_the_page_and_junk_titles_are_ignored() {
        let id = Identity { title: "Real Title".into(), author: "A. One; B. Two".into(), ..Identity::default() };
        let cite = scan(&id, &pages(&["x"]), Window::default());
        assert_eq!(cite.field("title"), "Real Title");
        assert_eq!(cite.field("author"), "A. One and B. Two");
        let junk = Identity { title: "paper_final.pdf".into(), ..Identity::default() };
        assert!(!scan(&junk, &pages(&["x"]), Window::default()).has("title"));
    }

    #[test]
    fn a_back_matter_guess_never_overwrites_a_front_find() {
        let doc = pages(&["© 2003 First Press", "mid", "mid", "mid", "mid", "© 1999 Reprints Ltd"]);
        let cite = scan(&Identity::default(), &doc, Window::default());
        assert_eq!(cite.field("year"), "2003");
    }

    #[test]
    fn grounding_rejects_what_the_page_never_said() {
        let page = "Attention Is All You Need\nAshish Vaswani* Noam Shazeer*\nGoogle Brain";
        assert!(grounded("title", "Attention is all you need", page));
        assert!(grounded("author", "Vaswani, Ashish and Shazeer, Noam", page));
        assert!(!grounded("author", "Vaswani, Ashish and Hinton, Geoffrey", page));
        assert!(!grounded("title", "Attention Mechanisms Revisited", page));
        assert!(grounded("title", "e\u{FB03}cient training", "Efficient training"));
        assert!(!grounded("title", "", page));
    }
}

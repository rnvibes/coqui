//! Identifiers and dates found in text: a DOI, an arXiv id, an ISBN, an ISSN and a publication year. One finder each,
//! used by the page scan, the model's reply and the file's own metadata alike.

pub(crate) fn is_doi_char(c: char) -> bool {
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

pub(crate) fn plausible_year(s: &str) -> bool {
    s.len() == 4 && s.parse::<u32>().is_ok_and(|y| (1400..=2100).contains(&y))
}

/// The first plausible publication year (1400 to 2099) standing alone in `raw`.
pub(crate) fn find_year(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    for i in 0..bytes.len().saturating_sub(3) {
        let slice = &bytes[i..i + 4];
        if slice.iter().all(|b| b.is_ascii_digit()) {
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_digit();
            let next_ok = i + 4 == bytes.len() || !bytes[i + 4].is_ascii_digit();
            if prev_ok && next_ok {
                if let Ok(y) = std::str::from_utf8(slice).unwrap_or("").parse::<u32>() {
                    if (1400..=2099).contains(&y) {
                        return Some(y.to_string());
                    }
                }
            }
        }
    }
    None
}

/// A DOI as BibTeX keeps it, bare (`10.1000/xyz`), from a bare DOI, `doi:10.1000/xyz` or a `doi.org` link; `None` when
/// there is no DOI in it.
pub fn bare_doi(raw: &str) -> Option<String> {
    Some(doi_from(raw)).filter(|d| !d.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_doi_is_kept_bare_whichever_way_it_was_written() {
        assert_eq!(bare_doi("10.1000/xyz123").as_deref(), Some("10.1000/xyz123"));
        assert_eq!(bare_doi("doi:10.1000/xyz123.").as_deref(), Some("10.1000/xyz123"));
        assert_eq!(bare_doi("https://doi.org/10.1000/xyz123").as_deref(), Some("10.1000/xyz123"));
        assert_eq!(bare_doi("no doi here"), None);
    }

    #[test]
    fn a_year_stands_alone_and_is_plausible() {
        assert_eq!(find_year("Published 2003 by").as_deref(), Some("2003"));
        assert_eq!(find_year("ISBN 9780521592710"), None);
        assert_eq!(find_year("in 1066"), None);
    }
}

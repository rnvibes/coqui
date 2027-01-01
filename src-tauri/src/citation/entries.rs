//! Entries written by other programs, read into references: BibTeX (a `.bib` file, or what a "Cite" button copies) and
//! PubMed's `.nbib` (the MEDLINE layout). Which one a text is, is told from the text, so a paste and a file read alike.
//!
//! BibTeX is read entry by entry: one that is broken is reported and the next is still read. LaTeX's accents and escapes
//! become the characters they stand for, and the braces that only protect capitals go; a name in braces
//! (`{World Health Organization}`) keeps them, since there they say that it is one name.

use std::collections::HashMap;
use std::path::Path;

use serde::Serialize;

use super::ids::{bare_doi, find_year};
use super::names::split_authors;
use super::reference::ENTRY_TYPES;
use super::store::{create_reference, find_same_entry};
use super::Citation;
use crate::import::MAX_TEXT_BYTES;

/// Whether `path` names a file of entries, by its extension.
pub fn is_entry_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["bib", "nbib"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// What a text of entries gave: the references made, those the Library had already, and what could not be read. The
/// first two are titles.
#[derive(Debug, Default, Serialize)]
pub struct Imported {
    pub made: Vec<String>,
    pub kept: Vec<String>,
    pub errors: Vec<String>,
}

/// The entries in `text`, each read or the reason it was not.
fn read_entries(text: &str) -> Result<Vec<Result<Citation, String>>, String> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let found = if is_nbib(&text) { nbib(&text) } else { bibtex(&text) };
    if found.is_empty() {
        return Err("no BibTeX or .nbib entry was found in it".into());
    }
    Ok(found)
}

/// Make a reference of each entry in `text` that the Library does not have.
pub fn import_entries(conn: &rusqlite::Connection, text: &str) -> Result<Imported, String> {
    let mut out = Imported::default();
    for entry in read_entries(text)? {
        let done = entry.and_then(|cite| match find_same_entry(conn, &cite)? {
            Some(title) => Ok((title, false)),
            None => create_reference(conn, "", &cite).map(|title| (title, true)),
        });
        match done {
            Ok((title, true)) => out.made.push(title),
            Ok((title, false)) if out.made.contains(&title) || out.kept.contains(&title) => {}
            Ok((title, false)) => out.kept.push(title),
            Err(e) => out.errors.push(e),
        }
    }
    Ok(out)
}

/// Make references of the entries in `text`, which was pasted.
#[tauri::command(async)]
pub fn import_references(text: String, state: crate::session::VaultState) -> Result<Imported, String> {
    super::with_conn(&state, |conn| import_entries(conn, &text))
}

/// Make references of the entries in the `.bib` or `.nbib` file at `path`.
#[tauri::command(async)]
pub fn import_reference_file(path: String, state: crate::session::VaultState) -> Result<Imported, String> {
    let size = std::fs::metadata(&path).map_err(|e| format!("can't read {path}: {e}"))?.len();
    if size > MAX_TEXT_BYTES {
        return Err(format!("{path} is over {} MB", MAX_TEXT_BYTES / (1024 * 1024)));
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("can't read {path}: {e}"))?;
    // an old .bib file that is not UTF-8 is nearly always Latin-1
    let text = String::from_utf8(bytes).unwrap_or_else(|e| e.into_bytes().iter().map(|b| *b as char).collect());
    super::with_conn(&state, |conn| import_entries(conn, &text))
}

/// The text on the clipboard, for the Library's Paste button: the page's own way to read it asks again each time. On the
/// main thread, as AppKit's pasteboards are.
#[tauri::command]
pub fn clipboard_text() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
        // SAFETY: the name is a constant AppKit sets before the app runs
        NSPasteboard::generalPasteboard().stringForType(unsafe { NSPasteboardTypeString }).map(|s| s.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    None
}

// ---- BibTeX

/// A place in BibTeX text.
struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += c.len_utf8();
        Some(c)
    }

    fn take(&mut self, c: char) -> bool {
        let here = self.peek() == Some(c);
        if here {
            self.at += c.len_utf8();
        }
        here
    }

    fn while_(&mut self, keep: impl Fn(char) -> bool) -> &'a str {
        let from = self.at;
        while self.peek().is_some_and(&keep) {
            self.next();
        }
        &self.text[from..self.at]
    }

    fn space(&mut self) {
        self.while_(char::is_whitespace);
    }

    /// The text up to `end` outside of any braces, past which it goes on; `None` when it never comes.
    fn until(&mut self, end: char) -> Option<&'a str> {
        let from = self.at;
        let mut depth = 0usize;
        while let Some(c) = self.next() {
            match c {
                _ if c == end && depth == 0 => return Some(&self.text[from..self.at - c.len_utf8()]),
                '\\' => {
                    self.next();
                }
                '{' => depth += 1,
                '}' => depth = depth.checked_sub(1)?,
                _ => {}
            }
        }
        None
    }

    /// A field's value: pieces joined by `#`, each braced, quoted, a number or an abbreviation.
    fn value(&mut self, strings: &HashMap<String, String>) -> Option<String> {
        let mut out = String::new();
        loop {
            self.space();
            if self.take('{') {
                out.push_str(self.until('}')?);
            } else if self.take('"') {
                out.push_str(self.until('"')?);
            } else {
                let word = self.while_(|c| !c.is_whitespace() && !"#,{}()\"=".contains(c));
                if word.is_empty() {
                    return None;
                }
                out.push_str(strings.get(&word.to_lowercase()).map_or(word, String::as_str));
            }
            self.space();
            if !self.take('#') {
                return Some(out);
            }
        }
    }
}

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

fn bibtex(text: &str) -> Vec<Result<Citation, String>> {
    let mut strings: HashMap<String, String> = MONTHS.iter().map(|m| (m[..3].to_lowercase(), m.to_string())).collect();
    let mut out = Vec::new();
    let mut r = Reader { text, at: 0 };
    while let Some(found) = r.text[r.at..].find('@') {
        r.at += found + 1;
        let kind = r.while_(|c| c.is_ascii_alphabetic()).to_lowercase();
        r.space();
        let close = match r.peek() {
            Some('{') => '}',
            Some('(') => ')',
            _ => continue, // an address, or an `@` in what is written between entries
        };
        if kind.is_empty() {
            continue;
        }
        r.next();
        let body = r.at;
        match kind.as_str() {
            "comment" | "preamble" => {
                if r.until(close).is_none() {
                    r.at = body;
                }
            }
            "string" => {
                r.space();
                let name = r.while_(|c| !c.is_whitespace() && c != '=').to_lowercase();
                r.space();
                if r.take('=') {
                    if let Some(value) = r.value(&strings) {
                        strings.insert(name, value);
                    }
                }
            }
            _ => {
                let entry = bibtex_entry(&mut r, &kind, close, &strings);
                if entry.is_err() {
                    // what is after the broken part may still be entries: go on from the next line that starts one
                    r.at = r.text[body..].find("\n@").map_or(r.text.len(), |n| body + n + 1);
                }
                out.push(entry);
            }
        }
    }
    out
}

/// One entry, from after its opening brace.
fn bibtex_entry(r: &mut Reader, kind: &str, close: char, strings: &HashMap<String, String>) -> Result<Citation, String> {
    let key = r.while_(|c| c != ',' && c != close && c != '=' && c != '\n').trim().to_string();
    let named = if key.is_empty() { format!("an @{kind}") } else { format!("`{key}`") };
    let mut raw: Vec<(String, String)> = Vec::new();
    loop {
        r.while_(|c| c.is_whitespace() || c == ',');
        if r.take(close) {
            break;
        }
        let name = r.while_(|c| !c.is_whitespace() && !"=,{}()\"#".contains(c)).to_lowercase();
        r.space();
        if name.is_empty() || !r.take('=') {
            return Err(format!("{named} is not whole BibTeX: a field or its closing brace is missing"));
        }
        let value = r.value(strings).ok_or_else(|| format!("{named} is not whole BibTeX: its {name} does not end"))?;
        raw.push((name, value));
    }
    let mut cite = Citation { key: plain_key(&key), entry_type: entry_type(kind, &raw).into(), ..Citation::default() };
    for (name, value) in &raw {
        set_bibtex(&mut cite, name, value);
    }
    if !cite.has("title") && !cite.has("author") && !cite.has("editor") {
        return Err(format!("{named} has no title and no author"));
    }
    Ok(cite)
}

/// The key an entry came with, when it will do as a note's title; else none, and one is made.
fn plain_key(key: &str) -> String {
    let plain = key.chars().any(char::is_alphabetic) && key.chars().all(|c| c.is_alphanumeric() || "-_.+:".contains(c));
    // `DBLP:conf/nips/...`, `doi:10.1000/x` name a record, not a citation
    if plain { key.to_string() } else { String::new() }
}

/// The entry type Coqui has for `kind`: BibTeX's own, or the nearest to one of BibLaTeX's.
fn entry_type(kind: &str, raw: &[(String, String)]) -> &'static str {
    if let Some(known) = ENTRY_TYPES.iter().find(|t| **t == kind) {
        return known;
    }
    match kind {
        "conference" => "inproceedings",
        "report" => "techreport",
        "thesis" if raw.iter().any(|(n, v)| n == "type" && v.to_lowercase().contains("master")) => "mastersthesis",
        "thesis" => "phdthesis",
        "mvbook" | "collection" | "mvcollection" | "reference" | "mvreference" => "book",
        "mvproceedings" => "proceedings",
        "inreference" => "incollection",
        "bookinbook" | "suppbook" => "inbook",
        "suppperiodical" | "periodical" => "article",
        _ => "misc",
    }
}

/// Set a field as it was written in the file, under BibTeX's name for it and with LaTeX's spelling undone. BibLaTeX's
/// names never replace BibTeX's own when an entry has both.
fn set_bibtex(cite: &mut Citation, name: &str, value: &str) {
    let (name, other) = match name {
        "journaltitle" => ("journal", true),
        "location" => ("address", true),
        "authors" => ("author", true),
        "venue" => ("howpublished", true),
        "annotation" => ("annote", true),
        "date" => {
            let (year, month) = date_parts(value);
            for (field, value) in [("year", year), ("month", month)] {
                if !cite.has(field) {
                    cite.set(field, &value);
                }
            }
            return;
        }
        name => (name, false),
    };
    if other && cite.has(name) {
        return;
    }
    let text = match name {
        "author" | "editor" => people(value),
        "doi" => bare_doi(&literal(value)).unwrap_or_else(|| literal(value)),
        "url" | "eprint" | "file" => literal(value),
        _ => plain_text(value),
    };
    cite.set(name, &text);
}

/// The year and the month of `2017-06-12`, `2017-06` or `2017`.
fn date_parts(date: &str) -> (String, String) {
    let first = date.split('/').next().unwrap_or("");
    let month = first.split('-').nth(1).and_then(|m| m.trim().parse::<usize>().ok()).and_then(|m| MONTHS.get(m.wrapping_sub(1)));
    (find_year(first).unwrap_or_default(), month.map(|m| m.to_string()).unwrap_or_default())
}

/// The list of names, each with its LaTeX undone; `others` (BibTeX's "et al.") stays as written.
fn people(value: &str) -> String {
    let mut names = Vec::new();
    let mut depth = 0;
    let mut name: Vec<&str> = Vec::new();
    for word in value.split_whitespace().chain(["and"]) {
        if word.eq_ignore_ascii_case("and") && depth == 0 {
            names.push(std::mem::take(&mut name).join(" "));
            continue;
        }
        depth += word.matches('{').count() as i32 - word.matches('}').count() as i32;
        name.push(word);
    }
    let one = |raw: &String| {
        let whole = raw.strip_prefix('{').and_then(|r| r.strip_suffix('}')).filter(|r| !r.contains(['{', '}', '\\']) || balanced(r));
        match whole {
            Some(inside) if inside.contains(' ') => format!("{{{}}}", plain_text(inside)),
            _ => plain_text(raw),
        }
    };
    names.iter().filter(|n| !n.is_empty()).map(one).collect::<Vec<_>>().join(" and ")
}

/// Whether no brace in `text` closes one opened before it.
fn balanced(text: &str) -> bool {
    let mut depth = 0;
    for c in text.chars() {
        depth += (c == '{') as i32 - (c == '}') as i32;
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

/// An address or an identifier: only the escapes and braces go.
fn literal(value: &str) -> String {
    let value = value.trim();
    let value = value.strip_prefix("\\url").unwrap_or(value);
    value.replace("{\\_}", "_").replace("\\", "").replace(['{', '}'], "").trim().to_string()
}

/// `text` with LaTeX's spelling undone: accents and special letters as characters, escapes, protecting braces and the
/// commands that only set type gone. Mathematics, and a command not known here, are left as written.
fn plain_text(text: &str) -> String {
    let mut out = String::new();
    let mut r = Reader { text, at: 0 };
    while let Some(c) = r.next() {
        match c {
            '{' | '}' => {}
            '~' => out.push(' '),
            '$' => {
                let from = r.at - 1;
                match r.text[r.at..].find('$') {
                    Some(n) => {
                        r.at += n + 1;
                        out.push_str(&r.text[from..r.at]);
                    }
                    None => out.push('$'),
                }
            }
            '\\' => command(&mut r, &mut out),
            c => out.push(c),
        }
    }
    let composed = icu_normalizer::ComposingNormalizerBorrowed::new_nfc().normalize(&out);
    composed.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The combining mark an accent command puts on the letter after it.
fn accent(name: &str) -> Option<char> {
    Some(match name {
        "`" => '\u{300}',
        "'" => '\u{301}',
        "^" => '\u{302}',
        "~" => '\u{303}',
        "=" => '\u{304}',
        "u" => '\u{306}',
        "." => '\u{307}',
        "\"" => '\u{308}',
        "r" => '\u{30a}',
        "H" => '\u{30b}',
        "v" => '\u{30c}',
        "d" => '\u{323}',
        "c" => '\u{327}',
        "k" => '\u{328}',
        "b" => '\u{331}',
        _ => return None,
    })
}

/// What a command stands for, from after its backslash.
fn command(r: &mut Reader, out: &mut String) {
    let from = r.at;
    if r.while_(|c| c.is_ascii_alphabetic()).is_empty() {
        r.next();
    }
    let name = &r.text[from..r.at];
    if let Some(mark) = accent(name) {
        r.space();
        while r.take('{') {}
        // `\'{\i}`: the dotless letter is only there to take the accent
        let letter = if r.take('\\') {
            let word = r.while_(|c| c.is_ascii_alphabetic());
            match word {
                "i" | "j" => word.chars().next(),
                _ => {
                    out.push_str(letter(word).unwrap_or(word));
                    None
                }
            }
        } else if r.peek() == Some('}') {
            None
        } else {
            r.next()
        };
        if let Some(letter) = letter {
            out.push(letter);
            out.push(mark);
        }
        return;
    }
    if let Some(letter) = letter(name) {
        out.push_str(letter);
        r.while_(|c| c == ' ');
        return;
    }
    match name {
        "&" | "%" | "$" | "#" | "_" | "{" | "}" => out.push_str(name),
        "-" | "/" => {}
        " " | "," | ";" | ":" | "!" | "\\" | "\n" => out.push(' '),
        "emph" | "textit" | "textbf" | "textsc" | "textrm" | "textsf" | "texttt" | "textnormal" | "textup" | "mbox" | "url" | "em" | "it" | "bf"
        | "sc" | "rm" | "tt" | "sf" | "protect" | "relax" | "noopsort" => {
            r.while_(|c| c == ' ');
        }
        _ => {
            out.push('\\');
            out.push_str(name);
        }
    }
}

fn letter(name: &str) -> Option<&'static str> {
    Some(match name {
        "ss" => "ß",
        "ae" => "æ",
        "AE" => "Æ",
        "oe" => "œ",
        "OE" => "Œ",
        "aa" => "å",
        "AA" => "Å",
        "o" => "ø",
        "O" => "Ø",
        "l" => "ł",
        "L" => "Ł",
        "i" => "ı",
        "j" => "ȷ",
        "dh" => "ð",
        "th" => "þ",
        "textendash" => "–",
        "textemdash" => "—",
        "textquoteright" => "’",
        "textquoteleft" => "‘",
        "textquotedblleft" => "“",
        "textquotedblright" => "”",
        "textregistered" => "®",
        "texttrademark" => "™",
        "textasciitilde" => "~",
        "textbackslash" => "\\",
        "ldots" | "dots" | "textellipsis" => "…",
        _ => return None,
    })
}

// ---- nbib

/// A MEDLINE line's tag and value: the tag padded to four characters, then `- `.
fn nbib_line(line: &str) -> Option<(&str, &str)> {
    let (tag, value) = (line.get(..4)?, line.get(4..)?);
    let value = value.strip_prefix('-')?;
    let tag = tag.trim_end();
    let named = (2..=4).contains(&tag.len()) && tag.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    named.then(|| (tag, value.trim()))
}

/// Whether the text starts as a MEDLINE record does. RIS has the same look, but starts with `TY`.
fn is_nbib(text: &str) -> bool {
    text.lines().find(|l| !l.trim().is_empty()).and_then(nbib_line).is_some_and(|(tag, _)| tag != "TY")
}

fn nbib(text: &str) -> Vec<Result<Citation, String>> {
    let mut records: Vec<Vec<(String, String)>> = Vec::new();
    let mut apart = true;
    for line in text.lines() {
        if line.trim().is_empty() {
            apart = true;
        } else if let Some((tag, value)) = nbib_line(line) {
            if records.is_empty() || (apart && tag == "PMID") || (tag == "PMID" && records.last().is_some_and(|r| r.iter().any(|(t, _)| t == "PMID"))) {
                records.push(Vec::new());
            }
            records.last_mut().unwrap().push((tag.to_string(), value.to_string()));
            apart = false;
        } else if let Some((_, value)) = records.last_mut().and_then(|r| r.last_mut()) {
            // a long value goes on in the next line, indented
            value.push(' ');
            value.push_str(line.trim());
        }
    }
    records.iter().map(|r| nbib_entry(r)).collect()
}

fn nbib_entry(record: &[(String, String)]) -> Result<Citation, String> {
    let all = |tag: &str| record.iter().filter(|(t, _)| t == tag).map(|(_, v)| v.as_str()).filter(|v| !v.is_empty()).collect::<Vec<_>>();
    let first = |tag: &str| all(tag).first().copied().unwrap_or("");
    let sentence = |text: &str| text.strip_suffix('.').unwrap_or(text).to_string();

    let (title, book) = (first("TI"), first("BTI"));
    let entry_type = match (title.is_empty(), book.is_empty()) {
        (false, false) => "incollection",
        (true, false) => "book",
        _ if all("PT").iter().any(|t| t.eq_ignore_ascii_case("book")) => "book",
        _ => "article",
    };
    let mut cite = Citation { entry_type: entry_type.into(), ..Citation::default() };
    cite.set("title", &sentence(if title.is_empty() { book } else { title }));
    if entry_type == "incollection" {
        cite.set("booktitle", &sentence(book));
    }
    cite.set("author", &nbib_people(record, "FAU", "AU", Some("CN")));
    cite.set("editor", &nbib_people(record, "FED", "ED", None));
    if entry_type == "article" {
        cite.set("journal", if first("JT").is_empty() { first("TA") } else { first("JT") });
    }
    let date = first("DP");
    cite.set("year", &find_year(date).unwrap_or_default());
    let month = date.split_whitespace().nth(1).and_then(|m| MONTHS.iter().find(|full| m.get(..3) == Some(&full[..3])));
    cite.set("month", month.copied().unwrap_or(""));
    for (field, tag) in [("volume", "VI"), ("number", "IP"), ("publisher", "PB"), ("address", "PL"), ("series", "CTI"), ("edition", "EN"), ("abstract", "AB"), ("pmid", "PMID"), ("pmcid", "PMC")] {
        cite.set(field, first(tag));
    }
    cite.set("pages", &page_range(first("PG")));
    let digits = |v: &str| v.split_whitespace().next().unwrap_or("").to_string();
    cite.set("issn", &digits(first("IS")));
    cite.set("isbn", &digits(first("ISBN")));
    cite.set("keywords", &all("OT").iter().map(|k| k.trim_start_matches('*')).collect::<Vec<_>>().join(", "));
    let doi = all("LID").into_iter().chain(all("AID")).find_map(|v| v.strip_suffix("[doi]")).and_then(bare_doi);
    cite.set("doi", &doi.unwrap_or_default());
    if !cite.has("title") && !cite.has("author") {
        let which = if first("PMID").is_empty() { "a record".to_string() } else { format!("PMID {}", first("PMID")) };
        return Err(format!("{which} has no title and no author"));
    }
    Ok(cite)
}

/// The people of a record, in its order: full names, else the short ones (`Smith JA`), and groups, each one name.
fn nbib_people(record: &[(String, String)], full: &str, short: &str, group: Option<&str>) -> String {
    let tag = if record.iter().any(|(t, _)| t == full) { full } else { short };
    let name = |(t, v): &(String, String)| {
        if v.is_empty() {
            None
        } else if Some(t.as_str()) == group {
            Some(format!("{{{v}}}"))
        } else if t != tag {
            None
        } else if tag == short {
            match v.rsplit_once(' ') {
                Some((family, given)) if given.chars().all(|c| c.is_uppercase()) => {
                    Some(format!("{family}, {}", given.chars().map(|c| format!("{c}.")).collect::<Vec<_>>().join(" ")))
                }
                _ => Some(v.clone()),
            }
        } else {
            Some(v.clone())
        }
    };
    record.iter().filter_map(name).collect::<Vec<_>>().join(" and ")
}

/// MEDLINE's `1234-41` in full, as BibTeX writes it: `1234--1241`.
fn page_range(pages: &str) -> String {
    let Some((from, to)) = pages.split_once('-') else { return pages.to_string() };
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    if digits(from) && digits(to) && to.len() < from.len() {
        return format!("{from}--{}{to}", &from[..from.len() - to.len()]);
    }
    format!("{from}--{to}")
}

/// The first author (or editor) of an entry, as the family name alone: what two writings of one work agree on.
pub(super) fn first_family(cite: &Citation) -> String {
    let people = if cite.has("author") { cite.field("author") } else { cite.field("editor") };
    split_authors(people).first().map(|n| super::names::family_name(n).to_lowercase()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> Citation {
        let mut all = read_entries(text).unwrap();
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0).unwrap()
    }

    fn holds(cite: &Citation, want: &[(&str, &str)]) {
        for (field, value) in want {
            assert_eq!(cite.field(field), *value, "{field}");
        }
    }

    const SOUP: &str = r#"@article{bhagat2003soup,
  title={On {SOUP} \& Stock: 50\% of $x^2$},
  author = "Bhagat, Ren{\'e} and M{\"u}ller, J. and {The Soup and Stock Society} and \v{C}ech, \O{}ystein",
  journal = jfood # " Letters",
  volume=7, number = {2},
  pages={98--104},
  month = jun,
  year=2003,
  DOI = {https://doi.org/10.1000/soup\_1},
  url = {https://example.org/~soup\_1}
}"#;

    #[test]
    fn a_bibtex_entry_is_read_with_its_latex_undone() {
        let cite = one(&format!("Cite this: me@example.org\n@string{{jfood = {{Journal of Food}}}}\n@comment{{x, {{y}}}}\n{SOUP}"));
        assert_eq!((cite.key.as_str(), cite.kind()), ("bhagat2003soup", "article"));
        holds(&cite, &[
            ("title", "On SOUP & Stock: 50% of $x^2$"),
            ("author", "Bhagat, René and Müller, J. and {The Soup and Stock Society} and Čech, Øystein"),
            ("journal", "Journal of Food Letters"),
            ("volume", "7"),
            ("pages", "98--104"),
            ("month", "June"),
            ("year", "2003"),
            ("doi", "10.1000/soup_1"),
            ("url", "https://example.org/~soup_1"),
        ]);
    }

    #[test]
    fn biblatex_names_and_types_become_bibtexs() {
        let cite = one("@online{DBLP:conf/x/Y17, title={{A Page}}, author={Jane Doe}, journaltitle={J}, date={2017-06-12}, location={Paris},}");
        assert_eq!((cite.key.as_str(), cite.kind()), ("", "misc"), "a record's name is no cite key");
        holds(&cite, &[("title", "A Page"), ("journal", "J"), ("year", "2017"), ("month", "June"), ("address", "Paris")]);
        assert_eq!(one("@thesis(t1, type = {Master's thesis}, title = {T})").kind(), "mastersthesis");
    }

    #[test]
    fn a_broken_entry_is_said_and_the_next_is_read() {
        let all = read_entries("@book{bad, title = {Never ends\n@book{good, title = {Fine}}\n@misc{empty, year = 2001}").unwrap();
        assert_eq!(all.len(), 3, "{all:?}");
        assert!(all[0].as_ref().unwrap_err().contains("`bad`"));
        assert_eq!(all[1].as_ref().unwrap().field("title"), "Fine");
        assert!(all[2].as_ref().unwrap_err().contains("no title"));
        for text in ["", "just words, me@example.org", "TY  - JOUR\nTI  - A\nER  - ", "@", "@book", "@book{", "@book{é", "@book{a, title = \\"] {
            assert!(read_entries(text).map_or(true, |all| all.iter().all(Result::is_err)), "{text}");
        }
    }

    const PUBMED: &str = "PMID- 12345678\nOWN - NLM\nIS  - 1234-5678 (Print)\nIS  - 8765-4321 (Electronic)\nVI  - 12\nIP  - 3\nDP  - 2017 Jun 12\nTI  - A long title that goes on\n      in the next line.\nPG  - 1234-41\nLID - 10.1000/med.1 [doi]\nAB  - What was found - and how.\nFAU - Smith, John A\nAU  - Smith JA\nFAU - Doe, Jane\nAU  - Doe J\nCN  - The Trial Group\nPT  - Journal Article\nTA  - J Med\nJT  - Journal of medicine\nOT  - *soup\nOT  - stock\n";

    #[test]
    fn a_pubmed_record_is_read() {
        let cite = one(PUBMED);
        assert_eq!((cite.key.as_str(), cite.kind()), ("", "article"));
        holds(&cite, &[
            ("title", "A long title that goes on in the next line"),
            ("author", "Smith, John A and Doe, Jane and {The Trial Group}"),
            ("journal", "Journal of medicine"),
            ("year", "2017"),
            ("month", "June"),
            ("volume", "12"),
            ("number", "3"),
            ("pages", "1234--1241"),
            ("doi", "10.1000/med.1"),
            ("issn", "1234-5678"),
            ("pmid", "12345678"),
            ("abstract", "What was found - and how."),
            ("keywords", "soup, stock"),
        ]);
        let two = read_entries(&format!("\r\n{}\r\n\r\nPMID- 2\r\nTI  - Two.\r\nAU  - van Dam JB\r\n", PUBMED.replace('\n', "\r\n"))).unwrap();
        assert_eq!(two.len(), 2);
        assert_eq!(two[1].as_ref().unwrap().field("author"), "van Dam, J. B.");
    }

    #[test]
    fn entries_become_references_once() {
        let conn = crate::db::open_scratch().unwrap();
        let done = import_entries(&conn, SOUP).unwrap();
        assert_eq!((done.made.as_slice(), done.kept.len(), done.errors.len()), (&["bhagat2003soup".to_string()][..], 0, 0), "{done:?}");
        let kept = crate::citation::load_reference(&conn, "bhagat2003soup").unwrap();
        holds(&kept, &[("title", "On SOUP & Stock: 50% of $x^2$"), ("doi", "10.1000/soup_1")]);
        let again = import_entries(&conn, SOUP).unwrap();
        assert_eq!((again.made.len(), again.kept.as_slice()), (0, &["bhagat2003soup".to_string()][..]));

        assert_eq!(import_entries(&conn, PUBMED).unwrap().made, ["smith2017"], "a record with no key is given one");
        // no DOI: the same title, first author and year is the same work, and another year is not
        let book = |key: &str, author: &str, year: &str| format!("@book{{{key}, title={{Soup}}, author={{{author}}}, year={year}}}");
        let text = [book("a1", "Doe, Jane", "2001"), book("a2", "Jane Doe", "2001"), book("a3", "Doe, Jane", "2002"), book("a1", "Roe, R.", "2001")].join("\n");
        let done = import_entries(&conn, &text).unwrap();
        assert_eq!((done.made, done.kept.len()), (vec!["a1".to_string(), "a3".into(), "a1a".into()], 0));
        let done = import_entries(&conn, &text).unwrap();
        assert_eq!((done.made.len(), done.kept.len()), (0, 3));
    }
}

//! A DOI link dropped on the window becomes a Library reference. The window takes every drop for itself and says only
//! which files were in it, so a dragged link is read from the drag's pasteboard (macOS). What the DOI names is asked of
//! doi.org, as CSL JSON (the same entry it would give as BibTeX, without a BibTeX file to parse), and the reference is
//! made with BibTeX's names, as every other is.

use serde::Serialize;
use serde_json::Value;

use super::ids::bare_doi;
use super::{create_reference, find_citation_by_doi, load_reference, Citation, CitationResult};

const CSL: &str = "application/vnd.citationstyles.csl+json";
const MOST_BYTES: u64 = 1024 * 1024;

/// The DOI a dropped string is: one word (a DOI, `doi:...`, or a link with one in it). Prose that mentions a DOI is not.
fn dropped_doi(text: &str) -> Option<String> {
    let word = text.trim();
    if word.is_empty() || word.contains(char::is_whitespace) {
        return None;
    }
    bare_doi(word.split(['?', '#']).next()?)
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Dragged {
    pub doi: Option<String>,
    /// Whether what was dragged is a web link, so that one with no DOI can be said to have none.
    pub link: bool,
}

fn read_as_dragged(text: &str) -> Dragged {
    let text = text.trim();
    let link = !text.contains(char::is_whitespace) && (text.starts_with("https://") || text.starts_with("http://"));
    Dragged { doi: dropped_doi(text), link }
}

#[cfg(target_os = "macos")]
fn drag_text() -> Option<String> {
    use objc2_app_kit::{NSPasteboard, NSPasteboardNameDrag, NSPasteboardTypeString};
    // SAFETY: both names are constants AppKit sets before the app runs
    let board = NSPasteboard::pasteboardWithName(unsafe { NSPasteboardNameDrag });
    board.stringForType(unsafe { NSPasteboardTypeString }).map(|s| s.to_string())
}

#[cfg(not(target_os = "macos"))]
fn drag_text() -> Option<String> {
    None
}

/// What was in the last drag that carried no file. On the main thread, as AppKit's pasteboards are.
#[tauri::command]
pub fn dragged_doi() -> Dragged {
    drag_text().map(|t| read_as_dragged(&t)).unwrap_or_default()
}

/// A value that CSL gives as a string or as a list of them, without the HTML a title may carry.
fn text_of(csl: &Value, name: &str) -> String {
    let value = &csl[name];
    let raw = value.as_str().or_else(|| value[0].as_str()).unwrap_or("");
    let mut out = String::new();
    let mut tag = false;
    for c in raw.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn people(csl: &Value, role: &str) -> String {
    let name = |p: &Value| match (p["family"].as_str(), p["given"].as_str()) {
        (Some(family), Some(given)) => Some(format!("{family}, {given}")),
        (Some(family), None) => Some(family.to_string()),
        // an organization is one name, whatever words are in it
        _ => p["literal"].as_str().or_else(|| p["name"].as_str()).map(|n| format!("{{{n}}}")),
    };
    csl[role].as_array().map(|all| all.iter().filter_map(name).collect::<Vec<_>>().join(" and ")).unwrap_or_default()
}

fn from_csl(doi: &str, json: &str) -> Result<Citation, String> {
    let csl: Value = serde_json::from_str(json).map_err(|_| "the answer for that DOI is not a citation".to_string())?;
    let entry_type = match csl["type"].as_str().unwrap_or("") {
        "journal-article" | "article-journal" => "article",
        "book" | "monograph" | "edited-book" | "reference-book" => "book",
        "book-chapter" | "chapter" => "incollection",
        "proceedings-article" | "paper-conference" => "inproceedings",
        "report" => "techreport",
        _ => "misc",
    };
    let mut cite = Citation { entry_type: entry_type.to_string(), ..Citation::default() };
    cite.set("title", &text_of(&csl, "title"));
    cite.set("author", &people(&csl, "author"));
    cite.set("editor", &people(&csl, "editor"));
    let container = if entry_type == "article" { "journal" } else { "booktitle" };
    cite.set(container, &text_of(&csl, "container-title"));
    if let Some(year) = csl["issued"]["date-parts"][0][0].as_i64() {
        cite.set("year", &year.to_string());
    }
    for (field, name) in [("publisher", "publisher"), ("volume", "volume"), ("number", "issue"), ("isbn", "ISBN"), ("issn", "ISSN"), ("url", "URL")] {
        cite.set(field, &text_of(&csl, name));
    }
    cite.set("pages", &text_of(&csl, "page").replace('-', "--").replace("----", "--"));
    cite.set("doi", doi);
    if !cite.has("title") {
        return Err(format!("{doi} came back with no title"));
    }
    Ok(cite)
}

fn find_by_doi(conn: &rusqlite::Connection, doi: &str) -> Result<Option<Citation>, String> {
    Ok(find_citation_by_doi(conn, doi)?.and_then(|title| load_reference(conn, &title)))
}

/// The reference for `doi`: the one the vault has, or one made from what doi.org says of it.
#[tauri::command]
pub async fn reference_from_doi(doi: String, state: crate::session::VaultState) -> Result<CitationResult, String> {
    let doi = dropped_doi(&doi).ok_or_else(|| "that is not a DOI".to_string())?;
    let kept = super::with_conn(&state, |conn| find_by_doi(conn, &doi))?;
    if let Some(cite) = kept {
        return Ok(CitationResult::of(cite, false));
    }
    let asked = doi.clone();
    let json = tauri::async_runtime::spawn_blocking(move || crate::net::doi_record(&asked, CSL, MOST_BYTES))
        .await
        .map_err(|e| format!("the lookup failed: {e}"))??;
    let found = from_csl(&doi, &json)?;
    super::with_conn(&state, |conn| {
        if let Some(cite) = find_by_doi(conn, &doi)? {
            return Ok(CitationResult::of(cite, false));
        }
        let title = create_reference(conn, "", &found)?;
        let cite = load_reference(conn, &title).ok_or_else(|| format!("reference `{title}` was not saved"))?;
        Ok(CitationResult::of(cite, true))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dropped_doi_or_link_is_read_and_prose_is_not() {
        let want = Some("10.1145/3290605.3300233".to_string());
        for text in ["10.1145/3290605.3300233", "doi:10.1145/3290605.3300233", "https://doi.org/10.1145/3290605.3300233\n", "https://dl.acm.org/doi/10.1145/3290605.3300233?download=true"] {
            assert_eq!(dropped_doi(text), want, "{text}");
        }
        assert_eq!(dropped_doi("see https://doi.org/10.1145/3290605.3300233 for more"), None);
        assert_eq!(read_as_dragged("https://example.org/page"), Dragged { doi: None, link: true });
        assert_eq!(read_as_dragged("some words"), Dragged::default());
    }

    #[test]
    fn a_csl_record_becomes_a_reference_in_bibtex_names() {
        let json = r#"{"type":"journal-article","title":"On <i>Soup</i> &amp; Stock","container-title":["Food"],
            "author":[{"family":"Bhagat","given":"E."},{"name":"The Soup Society"}],"issued":{"date-parts":[[2003,5]]},
            "volume":"7","issue":"2","page":"98-104"}"#;
        let cite = from_csl("10.1000/x1", json).unwrap();
        assert_eq!(cite.kind(), "article");
        for (field, value) in [("title", "On Soup & Stock"), ("journal", "Food"), ("author", "Bhagat, E. and {The Soup Society}"), ("year", "2003"), ("number", "2"), ("pages", "98--104"), ("doi", "10.1000/x1")] {
            assert_eq!(cite.field(field), value, "{field}");
        }
        assert!(from_csl("10.1000/x1", "<html>").is_err());
    }

    /// Asks doi.org: `cargo test doi_org -- --ignored`.
    #[test]
    #[ignore]
    fn doi_org_answers_with_a_record_that_reads() {
        let json = crate::net::doi_record("10.1145/3290605.3300233", CSL, MOST_BYTES).unwrap();
        let cite = from_csl("10.1145/3290605.3300233", &json).unwrap();
        println!("{cite:?}");
        assert!(cite.has("title") && cite.has("author") && cite.has("year"));
    }
}

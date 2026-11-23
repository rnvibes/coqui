//! Drafting a citation from a PDF with rules only: the PDF's own info dictionary plus the bookends
//! scan of its first and last pages (see [`super::bookends`]). No model, instant, and every field
//! says where it came from so a review panel can show what was read and what was declared.
//!
//! Ported from wikitek's `pdf_scan.rs`; the page reader is coqui's pdfium one, not Poppler.

use serde::Serialize;

use super::bookends::{self, Identity, Window};
use super::identity::{citation_field_order, derive_cite_key, Citation};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct DraftField {
    pub name: String,
    pub value: String,
    /// `metadata` (the file says so) or `bookends` (read from a page by rule).
    pub source: String,
}

#[derive(Serialize, Debug)]
pub struct CitationDraft {
    pub entry_type: String,
    pub key: String,
    pub fields: Vec<DraftField>,
    pub pages: usize,
    /// No text layer: nothing was scanned, the form is for typing.
    pub needs_ocr: bool,
    /// The scan itself, for callers that want the fields rather than the review list.
    #[serde(skip)]
    pub citation: Citation,
}

fn field_list(cite: &Citation, source_for: impl Fn(&str, &str) -> &'static str) -> Vec<DraftField> {
    let mut seen = Vec::<String>::new();
    for name in citation_field_order(&cite.entry_type).into_iter().chain(cite.fields.keys().cloned()) {
        if !seen.contains(&name) {
            seen.push(name);
        }
    }
    seen.into_iter()
        .filter(|name| cite.has(name))
        .map(|name| {
            let value = cite.field(&name).to_string();
            let source = source_for(&name, &value).to_string();
            DraftField { name, value, source }
        })
        .collect()
}

/// The rules-only draft for already-read text. `pages` is the front pages then the back pages.
pub fn draft_from_text(identity: &Identity, pages: &[String], total_pages: usize) -> CitationDraft {
    let needs_ocr = pages.iter().all(|p| p.trim().is_empty());
    let with_file = bookends::scan(identity, pages, Window::default());
    let rules_only = bookends::scan(&Identity::default(), pages, Window::default());
    let fields = field_list(&with_file, |name, value| {
        if rules_only.field(name) == value { "bookends" } else { "metadata" }
    });
    let key = derive_cite_key(&with_file.fields, &identity.path);
    CitationDraft {
        entry_type: if with_file.entry_type.is_empty() { "misc".into() } else { with_file.entry_type.clone() },
        key,
        fields,
        pages: total_pages,
        needs_ocr,
        citation: with_file,
    }
}

/// Rules-only draft for the PDF at `path`.
pub fn scan_pdf(path: &str) -> Result<CitationDraft, String> {
    let window = Window::default();
    let (info, pages, total) =
        crate::pdf::read_identity_pages(path, window.front_scan_cap, window.back_pages)?;
    let identity = Identity {
        title: info.title,
        author: info.author,
        subject: info.subject,
        keywords: info.keywords,
        path: path.to_string(),
    };
    Ok(draft_from_text(&identity, &pages, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_with_no_text_needs_ocr_and_a_declared_title_is_metadata() {
        let id = Identity { title: "A Real Title".into(), path: "/x/y.pdf".into(), ..Identity::default() };
        let draft = draft_from_text(&id, &["".to_string(), "".to_string()], 2);
        assert!(draft.needs_ocr);
        let title = draft.fields.iter().find(|f| f.name == "title").unwrap();
        assert_eq!(title.source, "metadata");
    }

    #[test]
    fn a_doi_on_a_page_is_read_by_rule() {
        let pages = vec!["Some Paper\nJ. Smith\nhttps://doi.org/10.1000/xyz123\n".to_string()];
        let draft = draft_from_text(&Identity::default(), &pages, 1);
        let doi = draft.fields.iter().find(|f| f.name == "doi").unwrap();
        assert_eq!(doi.source, "bookends");
        assert!(doi.value.contains("10.1000/xyz123"));
    }
}

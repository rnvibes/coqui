//! Where a reference's details come from. The file is read once, then each source only fills what is still empty:
//!
//! 1. what the file says of itself (a PDF's info dictionary, an EPUB's package), unless it is a placeholder such as
//!    "Microsoft Word - draft3.docx" or a login name;
//! 2. the rules scan of its first and last pages (see [`super::bookends`]): DOI, arXiv id, ISBN, ISSN, edition,
//!    imprint, copyright year, and from these the entry type;
//! 3. the local model, only for what is still missing, and only where the pages bear it out: a title or an author the
//!    model gives that the pages never print is dropped (see [`bookends::grounded`]);
//! 4. the file's name, for a title, and any year the pages print.
//!
//! It runs off the main thread: when a file is opened, before anyone quotes it (see `prepare_citation`).

use std::path::Path;

use super::bookends::{self, Identity, Window};
use super::ids::{bare_doi, find_year};
use super::names::{bibtex_name, is_junk_author, split_authors};
use super::reference::Citation;

/// What the model is asked.
pub(crate) const SYSTEM_PROMPT: &str = "You extract bibliographic citation metadata from the opening and closing pages of a document. Ignore software-generated filenames or PDF creator metadata if the document text shows a real title, author, publication year, publisher, journal, or DOI. Reply with ONLY one JSON object with keys: type (book, article, inproceedings, incollection, phdthesis, techreport, or misc), title (string or null), authors (array of author name strings formatted as \"Family, Given\", e.g. [\"Bhagat, E.\", \"Floury, J.\"]), year (4-digit publication year string or null), publisher (string or null), journal (the journal's name for an article, or null), booktitle (the proceedings or edited book a chapter or paper appears in, or null), doi (DOI string such as \"10.1000/xyz\" or null). Do not wrap in markdown or add commentary.";

/// How much of the pages the model is shown: the start and the end, up to this many characters each.
const MODEL_HEAD_CHARS: usize = 4000;
const MODEL_TAIL_CHARS: usize = 2000;

/// A title that is the software's, not the work's: `Untitled`, `Microsoft Word - ...`, a file name.
pub(crate) fn is_junk_title(s: &str) -> bool {
    let lower = s.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower == "untitled"
        || lower.starts_with("microsoft word")
        || lower.starts_with("powerpoint")
        || lower.starts_with("document") && lower["document".len()..].chars().all(|c| c.is_ascii_digit() || c.is_whitespace())
        || lower.starts_with("slide ")
        || lower.starts_with("printmgr")
        || [".pdf", ".epub", ".docx", ".doc", ".tex"].iter().any(|ext| lower.ends_with(ext))
}

/// The file, read once: what it says of itself, the text of the pages the scan reads, and what else its package gives.
struct Read {
    identity: Identity,
    pages: Vec<String>,
    /// What an EPUB's package states beyond title and author.
    declared: Citation,
    /// A book unless the pages say otherwise (an EPUB is one).
    book: bool,
}

fn read(path: &str) -> Read {
    let window = Window::default();
    let mut out = Read { identity: Identity::default(), pages: Vec::new(), declared: Citation::default(), book: false };
    if crate::pdf::is_pdf(path) {
        if let Ok((info, pages, _total)) = crate::pdf::read_identity_pages(path, window.front_scan_cap, window.back_pages) {
            out.identity.title = info.title;
            out.identity.author = info.author;
            out.identity.subject = info.subject;
            out.identity.keywords = info.keywords;
            out.pages = pages;
        }
    } else if crate::epub::is_epub(path) {
        out.book = true;
        if let Ok(b) = crate::epub::extract_bookends(path, 3, 2) {
            out.identity.title = b.title.unwrap_or_default();
            out.identity.author = b.author.unwrap_or_default();
            out.declared.set("publisher", b.publisher.as_deref().unwrap_or(""));
            out.declared.set("year", &b.date.as_deref().and_then(find_year).unwrap_or_default());
            out.pages = vec![b.text];
        }
    } else if let Ok(raw) = std::fs::read_to_string(path) {
        out.pages = vec![raw];
    }
    // a file's own claims that are the software's are no claims
    if is_junk_title(&out.identity.title) {
        out.identity.title.clear();
    }
    out.identity.author = split_authors(&out.identity.author).into_iter().filter(|a| !is_junk_author(a)).collect::<Vec<_>>().join("; ");
    out
}

/// The start and the end of the pages, for the model to read.
fn model_text(pages: &[String]) -> String {
    let all = pages.join("\n\n");
    let total = all.chars().count();
    if total <= MODEL_HEAD_CHARS + MODEL_TAIL_CHARS {
        return all;
    }
    let head: String = all.chars().take(MODEL_HEAD_CHARS).collect();
    let tail: String = all.chars().skip(total - MODEL_TAIL_CHARS).collect();
    format!("{head}\n\n...\n\n{tail}")
}

/// Whether the model is worth asking: a title, an author, a year or where it was published is still missing.
fn wants_model(cite: &Citation) -> bool {
    !cite.has("title") || !cite.has("author") || !cite.has("year") || !["publisher", "journal", "booktitle"].iter().any(|f| cite.has(f))
}

/// Read the model's reply (tolerating prose or a code fence around the JSON) as an entry.
pub fn parse_model_reply(reply: &str) -> Option<Citation> {
    let start = reply.find('{')?;
    let end = reply.rfind('}')?;
    let val: serde_json::Value = serde_json::from_str(reply.get(start..=end)?).ok()?;
    let text_of = |key: &str| -> String {
        let s = match val.get(key) {
            Some(serde_json::Value::String(s)) => s.trim().to_string(),
            Some(serde_json::Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        if s.eq_ignore_ascii_case("null") { String::new() } else { s }
    };
    let authors: Vec<String> = match val.get("authors") {
        Some(serde_json::Value::Array(arr)) => arr.iter().filter_map(|v| v.as_str()).map(str::to_string).collect(),
        Some(serde_json::Value::String(s)) => split_authors(s),
        _ => Vec::new(),
    };
    let authors: Vec<String> = authors.iter().map(|a| a.trim()).filter(|a| !a.is_empty() && !a.eq_ignore_ascii_case("null") && !is_junk_author(a)).map(bibtex_name).collect();
    let mut cite = Citation::default();
    let kind = text_of("type").to_ascii_lowercase();
    if super::reference::ENTRY_TYPES.contains(&kind.as_str()) {
        cite.entry_type = kind;
    }
    let title = text_of("title");
    if !is_junk_title(&title) {
        cite.set("title", &title);
    }
    cite.set("author", &authors.join(" and "));
    cite.set("year", &find_year(&text_of("year")).unwrap_or_default());
    cite.set("publisher", &text_of("publisher"));
    cite.set("journal", &text_of("journal"));
    cite.set("booktitle", &text_of("booktitle"));
    // an older reply's one `venue`: a journal for an article, the proceedings for a paper
    let venue = text_of("venue");
    match cite.kind() {
        "article" => cite.set("journal", &if cite.has("journal") { cite.field("journal").to_string() } else { venue }),
        "inproceedings" | "incollection" => cite.set("booktitle", &if cite.has("booktitle") { cite.field("booktitle").to_string() } else { venue }),
        _ => {}
    }
    cite.set("doi", &bare_doi(&text_of("doi")).unwrap_or_default());
    Some(cite)
}

/// The model's entry, less a title or authors the pages never print.
fn grounded_in(mut cite: Citation, text: &str) -> Citation {
    for field in ["title", "author"] {
        if cite.has(field) && !bookends::grounded(field, cite.field(field), text) {
            cite.fields.remove(field);
        }
    }
    cite
}

/// Everything the sources, and the model if there is one, can say about the file at `path` (its key is left for the store to give).
pub fn scan_file(path: &str, model: Option<&crate::model_note::Choice>) -> Citation {
    scan_with(path, |text, known| {
        let filename = Path::new(path).file_name().and_then(|s| s.to_str()).unwrap_or(path);
        let prompt = format!(
            "Filename: {filename}\nKnown metadata: title={:?}, author={:?}, year={:?}, doi={:?}\n\nDocument opening and closing pages:\n{text}",
            known.field("title"),
            known.field("author"),
            known.field("year"),
            known.field("doi"),
        );
        crate::llm::complete_once(model?, SYSTEM_PROMPT, &prompt, 512, None).ok()
    })
}

/// The pipeline, with the model as `ask` (the pages' text and what is known so far, to its reply), so a test can stand
/// in for it.
pub(crate) fn scan_with(path: &str, ask: impl FnOnce(&str, &Citation) -> Option<String>) -> Citation {
    let read = read(path);
    let mut cite = bookends::scan(&read.identity, &read.pages, Window::default());
    cite.fill_from(&read.declared);
    if read.book && cite.kind() == "misc" {
        cite.entry_type = "book".into();
    }
    let text = model_text(&read.pages);
    if wants_model(&cite) && !text.trim().is_empty() {
        if let Some(found) = ask(&text, &cite).as_deref().and_then(parse_model_reply) {
            cite.fill_from(&grounded_in(found, &text));
        }
    }
    if !cite.has("title") {
        let stem = Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("").trim().to_string();
        if !is_junk_title(&stem) {
            cite.set("title", &stem);
        }
    }
    if !cite.has("year") {
        cite.set("year", &find_year(&text).unwrap_or_default());
    }
    if cite.has("doi") {
        let doi = bare_doi(cite.field("doi")).unwrap_or_default();
        cite.set("doi", &doi);
    }
    cite
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory of its own for one test's files.
    fn scratch_dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("coqui-cite-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_models_reply_is_read_in_bibtex_terms() {
        let raw = "```json\n{\"type\":\"book\",\"title\":\"The Mountain Is You\",\"authors\":[\"Brianna Wiest\"],\"year\":2020,\"publisher\":\"Thought Catalog\",\"journal\":null,\"doi\":\"https://doi.org/10.1234/mountain.2020\"}\n```";
        let cite = parse_model_reply(raw).unwrap();
        assert_eq!(cite.kind(), "book");
        assert_eq!(cite.field("title"), "The Mountain Is You");
        assert_eq!(cite.field("author"), "Wiest, Brianna");
        assert_eq!(cite.field("year"), "2020");
        assert_eq!(cite.field("publisher"), "Thought Catalog");
        assert!(!cite.fields.contains_key("journal"));
        assert_eq!(cite.field("doi"), "10.1234/mountain.2020");
        // an older reply's `venue` lands where its type keeps it
        let paper = parse_model_reply(r#"{"type":"inproceedings","venue":"NeurIPS","authors":"A. One; admin"}"#).unwrap();
        assert_eq!(paper.field("booktitle"), "NeurIPS");
        assert_eq!(paper.field("author"), "One, A.", "a login name is not an author");
    }

    #[test]
    fn a_plain_file_is_scanned_the_model_fills_gaps_and_only_what_the_pages_bear_out_is_kept() {
        let dir = scratch_dir();
        let path = dir.join("deep-retrieval.txt");
        std::fs::write(&path, "Deep Retrieval Systems\nAlice Smith\nJournal of AI Research\nhttps://doi.org/10.1000/jair.2021.42.\nPublished 2021.\n").unwrap();
        let path = path.to_str().unwrap();
        let cite = scan_with(path, |text, known| {
            assert!(text.contains("Deep Retrieval Systems"));
            assert_eq!(known.field("doi"), "10.1000/jair.2021.42", "the scan ran first");
            Some(r#"{"type":"article","title":"Deep Retrieval Systems","authors":["Smith, Alice","Hallucinated, Bob"],"journal":"Journal of AI Research","year":"2021"}"#.into())
        });
        assert_eq!(cite.kind(), "article");
        assert_eq!(cite.field("title"), "Deep Retrieval Systems");
        assert!(!cite.has("author"), "one author the page never names sinks the list: {cite:?}");
        assert_eq!(cite.field("journal"), "Journal of AI Research");
        assert_eq!(cite.field("doi"), "10.1000/jair.2021.42");
        assert_eq!(cite.field("year"), "2021");
    }

    #[test]
    fn without_the_model_the_file_name_and_a_printed_year_stand_in() {
        let dir = scratch_dir();
        let path = dir.join("Field Notes.txt");
        std::fs::write(&path, "some notes, written in 1998\n").unwrap();
        let cite = scan_with(path.to_str().unwrap(), |_, _| None);
        assert_eq!(cite.field("title"), "Field Notes");
        assert_eq!(cite.field("year"), "1998");
        assert!(!cite.has("author"), "nothing stands in for a missing author");
    }

    #[test]
    fn producer_placeholders_are_not_titles() {
        for junk in ["printmgr file", "Microsoft Word - draft.docx", "Document1", "Untitled", "scan.pdf"] {
            assert!(is_junk_title(junk), "{junk}");
        }
        assert!(!is_junk_title("The Mountain Is You"));
    }

    /// Real files, by hand: `CITE_FILES="a.pdf:b.epub" cargo test real_files -- --ignored --nocapture` (add
    /// `CITE_MODEL=1` to ask the local model too).
    #[test]
    #[ignore]
    fn real_files() {
        for path in std::env::var("CITE_FILES").unwrap_or_default().split(':').filter(|p| !p.is_empty()) {
            let cite = if std::env::var("CITE_MODEL").is_ok() { scan_file(path, None) } else { scan_with(path, |_, _| None) };
            println!("{path}\n  {} {:?}\n  key: {}", cite.kind(), cite.fields, super::super::key::cite_key(&cite, path));
        }
    }
}

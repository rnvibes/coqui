//! Citation styles and in-text / bibliography formatting.
//!
//! Ported from suri's `src/suri/rag/citation_renderer.{h,cc}`. The C++ API
//! exposed a `CitationRenderer` strategy with `create(style)`; the Rust port
//! keeps the same shape. Styles are data, renderers are stateless.

use super::names::{family_name, initials, split_authors};
use super::reference::Citation;

/// The cited year, or `n.d.` when it has none.
pub(crate) fn year_or_undated(cite: &Citation) -> &str {
    if cite.has("year") { cite.field("year") } else { "n.d." }
}

/// Who an in-text citation names: family names joined by `join` up to `pair_limit` authors (only the first two are
/// named), then `et al.`; the title, then the cite key, when there is no author.
pub(crate) fn short_authors(cite: &Citation, join: &str, pair_limit: usize) -> String {
    let authors = split_authors(cite.field("author"));
    match authors.len() {
        0 if cite.has("title") => cite.field("title").to_string(),
        0 => cite.key.clone(),
        1 => family_name(&authors[0]),
        n if n <= pair_limit => format!("{} {join} {}", family_name(&authors[0]), family_name(&authors[1])),
        _ => format!("{} et al.", family_name(&authors[0])),
    }
}

/// The short label a list of references shows: `Fu (2008)`, `Bhagat & Floury (2003)`; empty when there is no author.
pub fn short_label(cite: &Citation) -> String {
    if !cite.has("author") {
        return String::new();
    }
    format!("{} ({})", short_authors(cite, "&", 2), year_or_undated(cite))
}

/// Supported citation styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CitationStyle {
    /// APA 7th Edition (default): `(Jaynes, 2003, p. 98)`.
    Apa7,
    /// MLA 9th Edition: `(Jaynes 98)`.
    Mla9,
    /// Chicago 17th Author-Date: `(Jaynes 2003, 98)`.
    ChicagoAuthorDate,
    /// Chicago 17th Notes & Bibliography.
    ChicagoNotes,
    /// Raw BibTeX: `\cite{jaynes2003probability}`.
    BibTeX,
}

impl CitationStyle {
    /// Parse a style name, falling back when the name is unknown.
    pub fn from_name(name: &str, fallback: Self) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "apa" | "apa7" | "apa_7" | "apa-7" => Self::Apa7,
            "mla" | "mla9" | "mla_9" | "mla-9" => Self::Mla9,
            "chicago" | "chicago_author_date" | "chicago-author-date" => Self::ChicagoAuthorDate,
            "chicago_notes" | "chicago-notes" => Self::ChicagoNotes,
            "bibtex" | "bib" => Self::BibTeX,
            _ => fallback,
        }
    }

    /// The canonical lowercase identifier.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Apa7 => "apa7",
            Self::Mla9 => "mla9",
            Self::ChicagoAuthorDate => "chicago",
            Self::ChicagoNotes => "chicago_notes",
            Self::BibTeX => "bibtex",
        }
    }
}

/// Location within a cited work (page, page range, section, figure).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Locator {
    pub page_start: i32,
    pub page_end: i32,
    pub section: String,
    pub custom: String,
}

impl Locator {
    /// A locator as written in a page's markup: `98`, `98-99` (or with an en dash), or anything else said as it is
    /// (`chap. 3`, `fig. 2`).
    pub fn parse(raw: &str) -> Self {
        let raw = raw.trim();
        let num = |s: &str| s.trim().parse::<i32>().ok().filter(|n| *n > 0);
        if let Some(n) = num(raw) {
            return Self { page_start: n, ..Self::default() };
        }
        if let Some((a, b)) = raw.split_once(['-', '–']) {
            if let (Some(a), Some(b)) = (num(a), num(b)) {
                return Self { page_start: a, page_end: b, ..Self::default() };
            }
        }
        Self { custom: raw.to_string(), ..Self::default() }
    }

    /// Render the locator for `style`.
    ///
    /// APA: `p. 98`, `pp. 98–99`; MLA / Chicago: `98`, `98–99`.
    pub fn format(&self, style: CitationStyle) -> String {
        if !self.custom.is_empty() {
            return self.custom.clone();
        }
        if !self.section.is_empty() && self.page_start <= 0 {
            return self.section.clone();
        }
        if self.page_start <= 0 {
            return String::new();
        }

        let range = self.page_end > self.page_start;
        let number = if range {
            format!("{}–{}", self.page_start, self.page_end)
        } else {
            self.page_start.to_string()
        };
        match style {
            CitationStyle::Apa7 => {
                if range {
                    format!("pp. {number}")
                } else {
                    format!("p. {number}")
                }
            }
            CitationStyle::Mla9
            | CitationStyle::ChicagoAuthorDate
            | CitationStyle::ChicagoNotes => number,
            CitationStyle::BibTeX => format!("p. {number}"),
        }
    }
}

/// A citation formatter. Implementations are stateless.
pub trait CitationRenderer {
    fn style(&self) -> CitationStyle;

    /// Parenthetical in-text citation, e.g. `(Jaynes, 2003, p. 98)`.
    fn cite_inline(&self, cite: &Citation, loc: &Locator) -> String;

    /// Narrative in-text citation, e.g. `Jaynes (2003, p. 98)`.
    fn cite_narrative(&self, cite: &Citation, loc: &Locator) -> String;

    /// Full bibliographic reference entry.
    fn cite(&self, cite: &Citation) -> String;

    /// Footnote citation for notes-based styles; defaults to the inline form.
    fn cite_footnote(&self, cite: &Citation, loc: &Locator) -> String {
        self.cite_inline(cite, loc)
    }
}

/// Construct the renderer for `style`.
pub fn create_renderer(style: CitationStyle) -> Box<dyn CitationRenderer> {
    match style {
        CitationStyle::Apa7 => Box::new(Apa7Renderer),
        CitationStyle::Mla9 => Box::new(Mla9Renderer),
        CitationStyle::ChicagoAuthorDate => Box::new(ChicagoStyleRenderer::new(false)),
        CitationStyle::ChicagoNotes => Box::new(ChicagoStyleRenderer::new(true)),
        CitationStyle::BibTeX => Box::new(BibTeXRenderer),
    }
}

/// APA 7th Edition renderer.
#[derive(Debug, Clone, Copy, Default)]
pub struct Apa7Renderer;

impl CitationRenderer for Apa7Renderer {
    fn style(&self) -> CitationStyle {
        CitationStyle::Apa7
    }

    fn cite_inline(&self, cite: &Citation, loc: &Locator) -> String {
        let year = year_or_undated(cite);
        let who = short_authors(cite, "&", 2);
        if who.is_empty() {
            return String::new();
        }

        let locator = loc.format(CitationStyle::Apa7);
        if locator.is_empty() {
            format!("({who}, {year})")
        } else {
            format!("({who}, {year}, {locator})")
        }
    }

    fn cite_narrative(&self, cite: &Citation, loc: &Locator) -> String {
        let year = year_or_undated(cite);
        let who = short_authors(cite, "and", 2);

        let locator = loc.format(CitationStyle::Apa7);
        if locator.is_empty() {
            format!("{who} ({year})")
        } else {
            format!("{who} ({year}, {locator})")
        }
    }

    fn cite(&self, cite: &Citation) -> String {
        let mut out = String::new();
        let authors = split_authors(cite.field("author"));
        if !authors.is_empty() {
            for (index, author) in authors.iter().enumerate() {
                let parsed = parse_name(author);
                if index > 0 {
                    if index == authors.len() - 1 {
                        out.push_str(", & ");
                    } else {
                        out.push_str(", ");
                    }
                }
                out.push_str(&parsed.family);
                if !parsed.given.is_empty() {
                    out.push_str(", ");
                    out.push_str(&initials(&parsed.given));
                }
            }
            // the date follows the last initials' own period: `Floury, J. (2003).`
            out.push(' ');
        }

        let year = year_or_undated(cite);
        out.push_str(&format!("({year}). "));

        let title = cite.field("title");
        if !title.is_empty() {
            let standalone = matches!(
                cite.kind(),
                "book" | "booklet" | "manual" | "techreport" | "phdthesis" | "mastersthesis" | "misc"
            );
            if standalone {
                out.push('*');
                out.push_str(&ensure_period(title));
                out.push_str("* ");
            } else {
                out.push_str(&ensure_period(title));
                out.push(' ');
            }
        }

        if cite.has("journal") {
            out.push('*');
            out.push_str(cite.field("journal"));
            out.push('*');
            if cite.has("volume") {
                out.push_str(", *");
                out.push_str(cite.field("volume"));
                out.push('*');
                if cite.has("number") {
                    out.push('(');
                    out.push_str(cite.field("number"));
                    out.push(')');
                }
            }
            if cite.has("pages") {
                out.push_str(", ");
                out.push_str(cite.field("pages"));
            }
            out.push_str(". ");
        } else if cite.has("booktitle") {
            out.push_str("In *");
            out.push_str(cite.field("booktitle"));
            out.push('*');
            if cite.has("pages") {
                out.push_str(" (pp. ");
                out.push_str(cite.field("pages"));
                out.push(')');
            }
            out.push_str(". ");
            if cite.has("publisher") {
                out.push_str(&ensure_period(cite.field("publisher")));
                out.push(' ');
            }
        } else if cite.has("publisher") {
            out.push_str(&ensure_period(cite.field("publisher")));
            out.push(' ');
        }

        if cite.has("doi") {
            out.push_str("https://doi.org/");
            out.push_str(cite.field("doi"));
        } else if cite.has("url") {
            out.push_str(cite.field("url"));
        }

        out.trim().to_string()
    }
}

/// MLA 9th Edition renderer.
#[derive(Debug, Clone, Copy, Default)]
pub struct Mla9Renderer;

impl CitationRenderer for Mla9Renderer {
    fn style(&self) -> CitationStyle {
        CitationStyle::Mla9
    }

    fn cite_inline(&self, cite: &Citation, loc: &Locator) -> String {
        let who = short_authors(cite, "and", 2);
        if who.is_empty() {
            return String::new();
        }

        let locator = loc.format(CitationStyle::Mla9);
        if locator.is_empty() {
            format!("({who})")
        } else {
            format!("({who} {locator})")
        }
    }

    fn cite_narrative(&self, cite: &Citation, loc: &Locator) -> String {
        let who = short_authors(cite, "and", 2);

        let locator = loc.format(CitationStyle::Mla9);
        if locator.is_empty() {
            who
        } else {
            format!("{who} ({locator})")
        }
    }

    fn cite(&self, cite: &Citation) -> String {
        let mut out = String::new();
        push_authors(&mut out, cite);

        push_title(&mut out, cite);

        if cite.has("journal") || cite.has("booktitle") {
            out.push('*');
            out.push_str(if cite.has("journal") { cite.field("journal") } else { cite.field("booktitle") });
            out.push('*');
            if cite.has("volume") {
                out.push_str(", vol. ");
                out.push_str(cite.field("volume"));
            }
            if cite.has("number") {
                out.push_str(", no. ");
                out.push_str(cite.field("number"));
            }
            if cite.has("year") {
                out.push_str(", ");
                out.push_str(cite.field("year"));
            }
            if cite.has("pages") {
                out.push_str(", pp. ");
                out.push_str(cite.field("pages"));
            }
            out.push_str(". ");
        } else {
            if cite.has("publisher") {
                out.push_str(cite.field("publisher"));
                out.push_str(", ");
            }
            if cite.has("year") {
                out.push_str(cite.field("year"));
                out.push_str(". ");
            }
        }

        if cite.has("doi") {
            out.push_str("https://doi.org/");
            out.push_str(cite.field("doi"));
        } else if cite.has("url") {
            out.push_str(cite.field("url"));
        }

        out.trim().to_string()
    }
}

/// Chicago 17th Edition renderer, Author-Date or Notes.
#[derive(Debug, Clone, Copy)]
pub struct ChicagoStyleRenderer {
    notes_mode: bool,
}

impl ChicagoStyleRenderer {
    pub fn new(notes_mode: bool) -> Self {
        Self { notes_mode }
    }

}

impl CitationRenderer for ChicagoStyleRenderer {
    fn style(&self) -> CitationStyle {
        if self.notes_mode {
            CitationStyle::ChicagoNotes
        } else {
            CitationStyle::ChicagoAuthorDate
        }
    }

    fn cite_inline(&self, cite: &Citation, loc: &Locator) -> String {
        let year = year_or_undated(cite);
        let who = short_authors(cite, "and", 3);
        if who.is_empty() {
            return String::new();
        }

        let locator = loc.format(CitationStyle::ChicagoAuthorDate);
        if locator.is_empty() {
            format!("({who} {year})")
        } else {
            format!("({who} {year}, {locator})")
        }
    }

    fn cite_narrative(&self, cite: &Citation, loc: &Locator) -> String {
        let year = year_or_undated(cite);
        let who = short_authors(cite, "and", 2);

        let locator = loc.format(CitationStyle::ChicagoAuthorDate);
        if locator.is_empty() {
            format!("{who} ({year})")
        } else {
            format!("{who} ({year}, {locator})")
        }
    }

    fn cite(&self, cite: &Citation) -> String {
        let mut out = String::new();
        push_authors(&mut out, cite);

        if !self.notes_mode {
            let year = year_or_undated(cite);
            out.push_str(year);
            out.push_str(". ");
        }

        push_title(&mut out, cite);

        if cite.has("journal") || cite.has("booktitle") {
            out.push('*');
            out.push_str(if cite.has("journal") { cite.field("journal") } else { cite.field("booktitle") });
            out.push_str("* ");
            if cite.has("volume") {
                out.push_str(cite.field("volume"));
            }
            if cite.has("number") {
                out.push_str(", no. ");
                out.push_str(cite.field("number"));
            }
            if self.notes_mode && cite.has("year") {
                out.push_str(" (");
                out.push_str(cite.field("year"));
                out.push(')');
            }
            if cite.has("pages") {
                out.push_str(": ");
                out.push_str(cite.field("pages"));
            }
            out.push_str(". ");
        } else {
            if cite.has("address") {
                out.push_str(cite.field("address"));
                out.push_str(": ");
            }
            if cite.has("publisher") {
                out.push_str(cite.field("publisher"));
            }
            if self.notes_mode && cite.has("year") {
                out.push_str(", ");
                out.push_str(cite.field("year"));
            }
            out.push_str(". ");
        }

        if cite.has("doi") {
            out.push_str("https://doi.org/");
            out.push_str(cite.field("doi"));
        } else if cite.has("url") {
            out.push_str(cite.field("url"));
        }

        out.trim().to_string()
    }

    fn cite_footnote(&self, cite: &Citation, loc: &Locator) -> String {
        let mut out = String::new();
        let authors = split_authors(cite.field("author"));
        if !authors.is_empty() {
            for (index, author) in authors.iter().enumerate() {
                let parsed = parse_name(author);
                if index > 0 {
                    if index == authors.len() - 1 {
                        out.push_str(" and ");
                    } else {
                        out.push_str(", ");
                    }
                }
                if !parsed.given.is_empty() {
                    out.push_str(&parsed.given);
                    out.push(' ');
                }
                out.push_str(&parsed.family);
            }
            out.push_str(", ");
        }

        let title = cite.field("title");
        if !title.is_empty() {
            let is_container = matches!(cite.kind(), "book" | "misc");
            if is_container {
                out.push('*');
                out.push_str(title);
                out.push_str("* ");
            } else {
                out.push('"');
                out.push_str(title);
                out.push_str(",\" ");
            }
        }

        out.push('(');
        if cite.has("publisher") {
            out.push_str(cite.field("publisher"));
            out.push_str(", ");
        }
        if cite.has("year") {
            out.push_str(cite.field("year"));
        }
        out.push(')');

        let locator = loc.format(CitationStyle::ChicagoNotes);
        if !locator.is_empty() {
            out.push_str(", ");
            out.push_str(&locator);
        }
        out.push('.');

        out.trim().to_string()
    }
}

/// BibTeX renderer.
#[derive(Debug, Clone, Copy, Default)]
pub struct BibTeXRenderer;

impl CitationRenderer for BibTeXRenderer {
    fn style(&self) -> CitationStyle {
        CitationStyle::BibTeX
    }

    fn cite_inline(&self, cite: &Citation, loc: &Locator) -> String {
        let locator = loc.format(CitationStyle::BibTeX);
        if locator.is_empty() {
            format!("\\cite{{{}}}", cite.key)
        } else {
            format!("\\cite[{}]{{{}}}", locator, cite.key)
        }
    }

    fn cite_narrative(&self, cite: &Citation, loc: &Locator) -> String {
        self.cite_inline(cite, loc)
    }

    fn cite(&self, cite: &Citation) -> String {
        cite.to_bibtex()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AuthorName {
    family: String,
    given: String,
}

/// The MLA and Chicago author list: the first inverted, a second in natural
/// order, `et al` beyond two.
fn push_authors(out: &mut String, cite: &Citation) {
    let authors = split_authors(cite.field("author"));
    if authors.is_empty() {
        return;
    }
    let first = parse_name(&authors[0]);
    out.push_str(&first.family);
    if !first.given.is_empty() {
        out.push_str(", ");
        out.push_str(&first.given);
    }
    if authors.len() == 2 {
        let second = parse_name(&authors[1]);
        out.push_str(", and ");
        if !second.given.is_empty() {
            out.push_str(&second.given);
            out.push(' ');
        }
        out.push_str(&second.family);
    } else if authors.len() > 2 {
        out.push_str(", et al");
    }
    out.push_str(". ");
}

/// The MLA and Chicago title: italic for a book or misc entry, else quoted.
fn push_title(out: &mut String, cite: &Citation) {
    let title = cite.field("title");
    if title.is_empty() {
        return;
    }
    if matches!(cite.kind(), "book" | "misc") {
        out.push('*');
        out.push_str(&ensure_period(title));
        out.push_str("* ");
    } else {
        out.push('"');
        out.push_str(&ensure_period(title));
        out.push_str("\" ");
    }
}

fn parse_name(raw: &str) -> AuthorName {
    let (family, given) = super::names::parse_name(raw);
    AuthorName { family, given }
}

fn ensure_period(value: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        return String::new();
    }
    if value.ends_with(['.', '!', '?']) {
        value.to_string()
    } else {
        format!("{value}.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Citation {
        let mut cite = Citation {
            key: "jaynes2003probability".to_string(),
            entry_type: "book".to_string(),
            ..Citation::default()
        };
        cite.fields
            .insert("author".to_string(), "Jaynes, Edwin T.".to_string());
        cite.fields.insert(
            "title".to_string(),
            "Probability Theory: The Logic of Science".to_string(),
        );
        cite.fields.insert("year".to_string(), "2003".to_string());
        cite.fields.insert(
            "publisher".to_string(),
            "Cambridge University Press".to_string(),
        );
        cite
    }

    fn two_authors() -> Citation {
        let mut cite = Citation {
            key: "jaynes_bretthorst".to_string(),
            entry_type: "book".to_string(),
            ..Citation::default()
        };
        cite.fields.insert(
            "author".to_string(),
            "Jaynes, E. T. and Bretthorst, G. L.".to_string(),
        );
        cite.fields
            .insert("title".to_string(), "Probability Theory".to_string());
        cite.fields.insert("year".to_string(), "2003".to_string());
        cite
    }

    fn three_authors() -> Citation {
        let mut cite = Citation {
            key: "smith2021deep".to_string(),
            entry_type: "article".to_string(),
            ..Citation::default()
        };
        cite.fields.insert(
            "author".to_string(),
            "Smith, Alice and Doe, John and Brown, Charlie".to_string(),
        );
        cite.fields
            .insert("title".to_string(), "Deep Retrieval Systems".to_string());
        cite.fields
            .insert("journal".to_string(), "Journal of AI Research".to_string());
        cite.fields.insert("year".to_string(), "2021".to_string());
        cite.fields.insert("volume".to_string(), "42".to_string());
        cite.fields.insert("number".to_string(), "3".to_string());
        cite.fields
            .insert("pages".to_string(), "100-120".to_string());
        cite.fields
            .insert("doi".to_string(), "10.1000/jair.2021.42".to_string());
        cite
    }

    #[test]
    fn apa7_inline_and_narrative() {
        let renderer = Apa7Renderer;
        let loc = Locator {
            page_start: 98,
            ..Locator::default()
        };
        assert_eq!(renderer.cite_inline(&book(), &loc), "(Jaynes, 2003, p. 98)");
        assert_eq!(
            renderer.cite_narrative(&book(), &loc),
            "Jaynes (2003, p. 98)"
        );
        let range = Locator {
            page_start: 98,
            page_end: 99,
            ..Locator::default()
        };
        assert_eq!(
            renderer.cite_inline(&book(), &range),
            "(Jaynes, 2003, pp. 98–99)"
        );
        assert_eq!(
            renderer.cite_inline(&two_authors(), &loc),
            "(Jaynes & Bretthorst, 2003, p. 98)"
        );
        assert_eq!(
            renderer.cite_narrative(&two_authors(), &loc),
            "Jaynes and Bretthorst (2003, p. 98)"
        );
        assert_eq!(
            renderer.cite_inline(&three_authors(), &loc),
            "(Smith et al., 2021, p. 98)"
        );
    }

    #[test]
    fn apa7_full_bibliography() {
        let renderer = Apa7Renderer;
        let cite = renderer.cite(&book());
        assert!(cite.contains("Jaynes, E. T."), "{cite}");
        assert!(cite.contains("(2003)."), "{cite}");
        assert!(
            cite.contains("*Probability Theory: The Logic of Science.*"),
            "{cite}"
        );
        assert!(cite.contains("Cambridge University Press."), "{cite}");

        let cite = renderer.cite(&three_authors());
        assert!(cite.contains("Smith, A., Doe, J., & Brown, C."), "{cite}");
        assert!(cite.contains("(2021)."), "{cite}");
        assert!(cite.contains("Deep Retrieval Systems."), "{cite}");
        assert!(cite.contains("*Journal of AI Research*"), "{cite}");
        assert!(
            cite.contains("https://doi.org/10.1000/jair.2021.42"),
            "{cite}"
        );
    }

    #[test]
    fn mla9_inline_and_full() {
        let renderer = Mla9Renderer;
        let loc = Locator {
            page_start: 98,
            ..Locator::default()
        };
        assert_eq!(renderer.cite_inline(&book(), &loc), "(Jaynes 98)");
        assert_eq!(renderer.cite_narrative(&book(), &loc), "Jaynes (98)");
        assert_eq!(
            renderer.cite_inline(&two_authors(), &loc),
            "(Jaynes and Bretthorst 98)"
        );
        assert_eq!(
            renderer.cite_inline(&three_authors(), &loc),
            "(Smith et al. 98)"
        );

        let cite = renderer.cite(&book());
        assert!(cite.contains("Jaynes, Edwin T."), "{cite}");
        assert!(
            cite.contains("*Probability Theory: The Logic of Science.*"),
            "{cite}"
        );
        assert!(cite.contains("Cambridge University Press, 2003."), "{cite}");
    }

    #[test]
    fn chicago_author_date_inline_and_full() {
        let renderer = ChicagoStyleRenderer::new(false);
        let loc = Locator {
            page_start: 98,
            ..Locator::default()
        };
        assert_eq!(renderer.cite_inline(&book(), &loc), "(Jaynes 2003, 98)");
        assert_eq!(renderer.cite_narrative(&book(), &loc), "Jaynes (2003, 98)");

        let cite = renderer.cite(&book());
        assert!(cite.contains("Jaynes, Edwin T."), "{cite}");
        assert!(cite.contains("2003."), "{cite}");
        assert!(
            cite.contains("*Probability Theory: The Logic of Science.*"),
            "{cite}"
        );
        assert!(cite.contains("Cambridge University Press."), "{cite}");
    }

    #[test]
    fn style_names_round_trip() {
        assert_eq!(
            CitationStyle::from_name("apa7", CitationStyle::BibTeX),
            CitationStyle::Apa7
        );
        assert_eq!(
            CitationStyle::from_name("mla", CitationStyle::BibTeX),
            CitationStyle::Mla9
        );
        assert_eq!(
            CitationStyle::from_name("chicago", CitationStyle::BibTeX),
            CitationStyle::ChicagoAuthorDate
        );
        assert_eq!("bibtex", CitationStyle::BibTeX.as_str());
        assert_eq!("apa7", CitationStyle::Apa7.as_str());
        assert_eq!("mla9", CitationStyle::Mla9.as_str());
        assert_eq!("chicago", CitationStyle::ChicagoAuthorDate.as_str());
    }

    #[test]
    fn locators_render_per_style() {
        let loc = Locator {
            page_start: 98,
            page_end: 99,
            ..Locator::default()
        };
        assert_eq!(loc.format(CitationStyle::Apa7), "pp. 98–99");
        assert_eq!(loc.format(CitationStyle::Mla9), "98–99");
        assert_eq!(loc.format(CitationStyle::BibTeX), "p. 98–99");

        let section = Locator {
            section: "Methods".to_string(),
            ..Locator::default()
        };
        assert_eq!(section.format(CitationStyle::Apa7), "Methods");
    }

    #[test]
    fn bibtex_renders_an_entry_and_an_inline_cite() {
        let renderer = BibTeXRenderer;
        let entry = renderer.cite(&book());
        assert!(
            entry.starts_with("@book{jaynes2003probability,\n"),
            "{entry}"
        );
        assert!(
            entry.contains("  author = {Jaynes, Edwin T.},\n"),
            "{entry}"
        );
        assert!(entry.ends_with("}\n"), "{entry}");
        let loc = Locator {
            page_start: 98,
            ..Locator::default()
        };
        assert_eq!(
            renderer.cite_inline(&book(), &loc),
            "\\cite[p. 98]{jaynes2003probability}"
        );
    }
}

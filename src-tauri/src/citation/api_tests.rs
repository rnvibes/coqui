// Public-API tests for the ported citation machinery.
//!
// These mirror suri's `src/tests/unit/test_citation_renderer.cpp` and the
// citation-meta cases from `test_bookends.cpp`, exercised through the crate's public API.

use super::reference::Citation;
use super::style::{
    create_renderer, Apa7Renderer, BibTeXRenderer, ChicagoStyleRenderer, CitationRenderer, CitationStyle, Locator,
    Mla9Renderer,
};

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
fn apa7_inline_narrative_and_full() {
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

    let bibliography = renderer.cite(&book());
    assert!(bibliography.contains("Jaynes, E. T."), "{bibliography}");
    assert!(bibliography.contains("(2003)."), "{bibliography}");
    assert!(
        bibliography.contains("*Probability Theory: The Logic of Science.*"),
        "{bibliography}"
    );
    assert!(
        bibliography.contains("Cambridge University Press."),
        "{bibliography}"
    );
}

#[test]
fn mla9_and_chicago_render() {
    let loc = Locator {
        page_start: 98,
        ..Locator::default()
    };
    let mla = Mla9Renderer;
    assert_eq!(mla.cite_inline(&book(), &loc), "(Jaynes 98)");
    assert_eq!(mla.cite_narrative(&book(), &loc), "Jaynes (98)");
    assert_eq!(
        mla.cite_inline(&two_authors(), &loc),
        "(Jaynes and Bretthorst 98)"
    );
    assert_eq!(mla.cite_inline(&three_authors(), &loc), "(Smith et al. 98)");
    let bibliography = mla.cite(&book());
    assert!(bibliography.contains("Jaynes, Edwin T."), "{bibliography}");
    assert!(
        bibliography.contains("Cambridge University Press, 2003."),
        "{bibliography}"
    );

    let chicago = ChicagoStyleRenderer::new(false);
    assert_eq!(chicago.cite_inline(&book(), &loc), "(Jaynes 2003, 98)");
    assert_eq!(chicago.cite_narrative(&book(), &loc), "Jaynes (2003, 98)");
    let bibliography = chicago.cite(&book());
    assert!(bibliography.contains("Jaynes, Edwin T."), "{bibliography}");
    assert!(bibliography.contains("2003."), "{bibliography}");
    assert!(
        bibliography.contains("Cambridge University Press."),
        "{bibliography}"
    );
}

#[test]
fn style_factory_and_names_round_trip() {
    for (name, style) in [
        ("apa7", CitationStyle::Apa7),
        ("mla9", CitationStyle::Mla9),
        ("chicago", CitationStyle::ChicagoAuthorDate),
        ("chicago_notes", CitationStyle::ChicagoNotes),
        ("bibtex", CitationStyle::BibTeX),
    ] {
        assert_eq!(CitationStyle::from_name(name, CitationStyle::Apa7), style);
        assert_eq!(style.as_str(), name);
        assert_eq!(create_renderer(style).style(), style);
    }

    for (alias, style) in [
        ("apa", CitationStyle::Apa7),
        ("apa-7", CitationStyle::Apa7),
        ("mla", CitationStyle::Mla9),
        ("mla-9", CitationStyle::Mla9),
        ("chicago-author-date", CitationStyle::ChicagoAuthorDate),
        ("chicago-notes", CitationStyle::ChicagoNotes),
        ("bib", CitationStyle::BibTeX),
    ] {
        assert_eq!(CitationStyle::from_name(alias, CitationStyle::Apa7), style);
    }
}

#[test]
fn bibtex_entry_and_inline_cite() {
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
    assert!(entry.contains("  title = {Probability Theory: The Logic of Science},\n"));
    assert!(entry.ends_with("}\n"), "{entry}");
    assert_eq!(entry, book().to_bibtex());

    let loc = Locator {
        page_start: 98,
        ..Locator::default()
    };
    assert_eq!(
        renderer.cite_inline(&book(), &loc),
        "\\cite[p. 98]{jaynes2003probability}"
    );
}

#[test]
fn inline_apa_handles_unicode_names_and_particles() {
    let mut cite = Citation::default();
    cite.fields.insert(
        "author".to_string(),
        "Tomaž BrataniË and Oskar Hane".to_string(),
    );
    cite.fields.insert("year".to_string(), "2025".to_string());
    assert_eq!(Apa7Renderer.cite_inline(&cite, &Locator::default()), "(BrataniË & Hane, 2025)");

    let mut particle = Citation::default();
    particle
        .fields
        .insert("author".to_string(), "Johannes van der Waals".to_string());
    particle
        .fields
        .insert("year".to_string(), "2003".to_string());
    assert_eq!(Apa7Renderer.cite_inline(&particle, &Locator::default()), "(van der Waals, 2003)");
}

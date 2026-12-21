//! Reference notes in a vault: made once per file, saved back as edited, and brought up from the old field names.

use std::collections::BTreeMap;

use super::*;
use crate::import::CAPTURED_PATH;
use crate::note::{find_note_id, load_note, write_note, FieldIn, NoteIn};

fn found(pairs: &[(&str, &str)], entry_type: &str) -> Citation {
    let mut cite = Citation { entry_type: entry_type.into(), ..Citation::default() };
    for (k, v) in pairs {
        cite.set(k, v);
    }
    cite
}

fn fields_of(conn: &rusqlite::Connection, title: &str) -> Vec<(String, String)> {
    let note = load_note(conn, &find_note_id(conn, title).unwrap()).unwrap().unwrap();
    note.fields.into_iter().map(|f| (f.name, f.text)).collect()
}

#[test]
fn a_file_gets_one_reference_and_an_annotation_is_not_one() {
    let conn = crate::db::open_scratch().unwrap();
    let path = "/books/mountain.epub";
    // an annotation names the file too, but is no reference
    write_note(
        &conn,
        &NoteIn {
            id: "ann-1".into(),
            title: "My Quote".into(),
            content: "> quote".into(),
            content_type: crate::content_type::NOTE.into(),
            tags: vec!["mountain.epub".into()],
            fields: vec![FieldIn { name: CAPTURED_PATH.into(), text: path.into() }],
        },
    )
    .unwrap();
    assert_eq!(find_citation_for_path(&conn, path).unwrap(), None);

    let title = create_reference(&conn, path, &found(&[("title", "The Mountain Is You"), ("author", "Wiest, Brianna"), ("year", "2020"), ("isbn", "9781949759228")], "book")).unwrap();
    assert_eq!(title, "wiest2020");
    assert_eq!(find_citation_for_path(&conn, path).unwrap().as_deref(), Some("wiest2020"));
    let cite = load_reference(&conn, "wiest2020").unwrap();
    assert_eq!((cite.kind(), cite.field("title"), cite.field("isbn")), ("book", "The Mountain Is You", "9781949759228"));
    let fields = fields_of(&conn, "wiest2020");
    assert!(fields.contains(&("isbn".into(), "9781949759228".into())), "what the scan finds is kept: {fields:?}");
    assert!(fields.contains(&("bibtex-title".into(), "The Mountain Is You".into())));
}

#[test]
fn nothing_stands_in_for_what_is_missing() {
    let conn = crate::db::open_scratch().unwrap();
    let title = create_reference(&conn, "/tmp/empty.pdf", &Citation::default()).unwrap();
    assert_eq!(title, "empty");
    let names: Vec<String> = fields_of(&conn, &title).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, [CAPTURED_PATH, "entrytype"], "no Anonymous, n.d. or Untitled is stored");
}

#[test]
fn edited_fields_replace_the_entry_and_keep_the_rest_of_the_note() {
    let conn = crate::db::open_scratch().unwrap();
    let title = create_reference(&conn, "/p.pdf", &found(&[("title", "Deep Retrieval"), ("author", "Smith, Alice"), ("year", "2021")], "misc")).unwrap();
    let edited: BTreeMap<String, String> = [("title", "Deep Retrieval Systems"), ("author", "Smith, Alice"), ("journal", "JAIR"), ("year", "")]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let saved = save_reference(&conn, &title, "article", &edited).unwrap();
    assert_eq!((saved.kind(), saved.field("journal")), ("article", "JAIR"));
    let fields = fields_of(&conn, &title);
    assert!(fields.contains(&(CAPTURED_PATH.into(), "/p.pdf".into())), "the file it is of stays");
    assert!(fields.contains(&("journal".into(), "JAIR".into())));
    assert!(!fields.iter().any(|(n, _)| n == "year"), "a field emptied is taken away: {fields:?}");
    let note = load_note(&conn, &find_note_id(&conn, &title).unwrap()).unwrap().unwrap();
    assert!(note.content.contains("<view field=\"journal\"/>"), "the app's table is made again: {}", note.content);
}

#[test]
fn old_references_are_brought_up_to_bibtex_names_once() {
    let conn = crate::db::open_scratch().unwrap();
    crate::builtin::seed(&conn).unwrap();
    let old = |id: &str, title: &str, fields: &[(&str, &str)], content: &str| {
        write_note(
            &conn,
            &NoteIn {
                id: id.into(),
                title: title.into(),
                content: content.into(),
                content_type: crate::content_type::NOTE.into(),
                tags: vec!["bibtex".into()],
                fields: fields.iter().map(|(n, t)| FieldIn { name: (*n).into(), text: (*t).into() }).collect(),
            },
        )
        .unwrap();
    };
    old(
        "r1",
        "bhagat2003",
        &[("coqui:captured-path", "/a.pdf"), ("bibtex-type", "article"), ("bibtex-title", "On Occupy"), ("bibtex-authors", "Bhagat, E.; Floury, J."), ("bibtex-year", "2003"), ("bibtex-venue", "Social Text"), ("bibtex-doi", "https://doi.org/10.1000/x1")],
        "| Field | Value |\n|---|---|\n| title | <view field=\"bibtex-title\"/> |",
    );
    old("r2", "untitled", &[("bibtex-type", "misc"), ("bibtex-title", "Untitled"), ("bibtex-authors", "Anonymous"), ("bibtex-year", "n.d.")], "My own words about it.");
    assert_eq!(migrate(&conn).unwrap(), 2);
    let r1 = fields_of(&conn, "bhagat2003");
    for want in [("entrytype", "article"), ("author", "Bhagat, E. and Floury, J."), ("year", "2003"), ("journal", "Social Text"), ("doi", "10.1000/x1"), ("bibtex-title", "On Occupy"), ("coqui:captured-path", "/a.pdf")] {
        assert!(r1.contains(&(want.0.into(), want.1.into())), "{want:?} in {r1:?}");
    }
    assert!(!r1.iter().any(|(n, _)| n == "bibtex-authors" || n == "bibtex-venue"), "{r1:?}");
    let body = load_note(&conn, "r1").unwrap().unwrap().content;
    assert!(body.contains("<view field=\"journal\"/>"), "the app's table is made again: {body}");
    let r2 = fields_of(&conn, "untitled");
    assert_eq!(r2, [("entrytype".to_string(), "misc".to_string())], "the placeholders were never data");
    assert_eq!(load_note(&conn, "r2").unwrap().unwrap().content, "My own words about it.", "a body you wrote is kept");
    // and once is enough
    assert_eq!(migrate(&conn).unwrap(), 0);
}

#[test]
fn a_reference_typed_in_the_library_form_is_a_note_of_no_file() {
    let conn = crate::db::open_scratch().unwrap();
    crate::builtin::seed(&conn).unwrap();
    let typed = |entry_type: &str, pairs: &[(&str, &str)]| typed_entry(entry_type, &pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect());
    assert!(typed("novel", &[("title", "X")]).unwrap_err().contains("not a BibTeX entry type"));
    assert!(typed("book", &[("year", "2003"), ("title", "  ")]).unwrap_err().contains("title or an author"), "it must say what it is");
    let cite = typed("book", &[("author", "Jaynes, E. T."), ("title", "Probability Theory"), ("year", "2003"), ("isbn", "")]).unwrap();
    let title = create_reference(&conn, "", &cite).unwrap();
    assert_eq!(title, "jaynes2003");
    let note = load_note(&conn, &find_note_id(&conn, &title).unwrap()).unwrap().unwrap();
    assert!(note.tags.iter().any(|t| t == "bibtex"), "{:?}", note.tags);
    let fields = fields_of(&conn, &title);
    assert!(!fields.iter().any(|(n, _)| n == CAPTURED_PATH || n == "isbn"), "it names no file, and a blank field is none: {fields:?}");
    for want in [("entrytype", "book"), ("author", "Jaynes, E. T."), ("year", "2003"), ("bibtex-title", "Probability Theory")] {
        assert!(fields.contains(&(want.0.into(), want.1.into())), "{want:?} in {fields:?}");
    }
    // the same entry again is another note
    assert_eq!(create_reference(&conn, "", &cite).unwrap(), "jaynes2003a");
    // and the types the form offers each say their fields
    let types = entry_types();
    assert!(types.types.iter().any(|t| t == "article") && types.orders["article"].contains(&"journal".to_string()));
}

#[test]
fn a_moved_file_finds_its_reference_and_a_file_joins_the_one_its_doi_made() {
    let conn = crate::db::open_scratch().unwrap();
    let dir = std::env::temp_dir().join(format!("coqui-cite-dupes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (first, moved) = (dir.join("a.pdf"), dir.join("b.pdf"));
    std::fs::write(&first, "%PDF the same bytes").unwrap();
    std::fs::write(&moved, "%PDF the same bytes").unwrap();
    let (first, moved) = (first.to_string_lossy().to_string(), moved.to_string_lossy().to_string());

    let mut work = Citation { entry_type: "article".into(), ..Citation::default() };
    work.set("title", "Guidelines for Human-AI Interaction");
    work.set("doi", "10.1145/ABC");
    let title = create_reference(&conn, "", &work).unwrap();

    let mut scanned = work.clone();
    scanned.set("doi", "10.1145/abc");
    assert_eq!(super::same_work(&conn, &scanned).unwrap().map(|c| c.key), Some(title.clone()));
    scanned.set("title", "A paper that only cites it");
    assert_eq!(super::same_work(&conn, &scanned).unwrap(), None);

    assert_eq!(super::find_citation_for_file(&conn, &first).unwrap(), None);
    super::attach_file(&conn, &title, &first).unwrap();
    assert_eq!(super::find_citation_for_file(&conn, &moved).unwrap(), Some(title));
}

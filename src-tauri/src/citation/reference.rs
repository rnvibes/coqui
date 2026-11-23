//! A reference: one source's bibliographic entry, in BibTeX's own vocabulary, and how it sits on a note.
//!
//! On a note every BibTeX field is a field of the same name: `author`, `year`, `journal`, `isbn`. A field the entry does
//! not have is simply not there. Two kinds of name take a `bibtex-` prefix instead: one coqui already gives a meaning
//! of its own on every note (`title` is the note's title, so the work's title is `bibtex-title`), and one that is not a
//! field BibTeX knows (so a field of your own, `bibtex-pubstate`, is still read as part of the entry). The entry type
//! (`@book`, `@article`) is not a BibTeX field at all; it is `entrytype`. The cite key is the note's title.
//!
//! Nothing stands in for what is missing: "Anonymous", "n.d." and "Untitled" are what a style prints, never what is
//! stored.

use std::collections::BTreeMap;

/// One source's bibliographic entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Citation {
    /// The cite key, e.g. `jaynes2003`: the reference note's title.
    pub key: String,
    /// The entry type without the `@`: `book`, `article`, ... Empty is `misc`.
    pub entry_type: String,
    /// The BibTeX fields, by their BibTeX names.
    pub fields: BTreeMap<String, String>,
}

impl Citation {
    /// A field's value, or `""` when it has none.
    pub fn field(&self, name: &str) -> &str {
        self.fields.get(name).map(String::as_str).unwrap_or("")
    }

    /// Whether `name` is there and not blank.
    pub fn has(&self, name: &str) -> bool {
        self.fields.get(name).is_some_and(|value| !value.trim().is_empty())
    }

    /// Set `name` to `value`; a blank value takes the field away.
    pub fn set(&mut self, name: &str, value: &str) {
        let value = value.trim();
        if value.is_empty() {
            self.fields.remove(name);
        } else {
            self.fields.insert(name.to_string(), value.to_string());
        }
    }

    /// The entry type, `misc` when none is set.
    pub fn kind(&self) -> &str {
        if self.entry_type.trim().is_empty() { "misc" } else { self.entry_type.trim() }
    }

    /// Fill what this entry lacks from `other`: a field it has is kept, whoever wrote it, and `misc` never outranks a
    /// real entry type. The one merge there is: a scan, the model and the file name each only add.
    pub fn fill_from(&mut self, other: &Citation) {
        for (name, value) in &other.fields {
            if !self.has(name) && !value.trim().is_empty() {
                self.fields.insert(name.clone(), value.trim().to_string());
            }
        }
        if matches!(self.kind(), "misc") && !matches!(other.kind(), "misc") {
            self.entry_type = other.kind().to_string();
        }
    }

    /// Read the entry a note holds from its fields, `(name, text)`: the BibTeX ones by the naming rule above, the rest
    /// (`coqui:captured-path`, `label`, ...) left out. `key` is the note's title.
    pub fn from_note_fields<'a>(key: &str, fields: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut cite = Citation { key: key.to_string(), ..Citation::default() };
        for (name, value) in fields {
            if name == ENTRY_TYPE_FIELD {
                cite.entry_type = value.trim().to_string();
            } else if let Some(field) = bibtex_name_of(name) {
                cite.set(&field, value);
            }
        }
        cite
    }

    /// The note fields that hold this entry, `entrytype` first, then the fields in the order its type asks for them,
    /// then any others by name.
    pub fn to_note_fields(&self) -> Vec<(String, String)> {
        let mut out = vec![(ENTRY_TYPE_FIELD.to_string(), self.kind().to_string())];
        for name in self.ordered_names() {
            out.push((note_field_name(&name), self.field(&name).to_string()));
        }
        out
    }

    /// The names of the fields this entry has, in the order its type lists them, then the rest by name.
    pub fn ordered_names(&self) -> Vec<String> {
        let order = field_order(self.kind());
        let mut names: Vec<String> = order.iter().filter(|n| self.has(n)).map(|n| n.to_string()).collect();
        names.extend(self.fields.keys().filter(|n| self.has(n) && !order.contains(&n.as_str())).cloned());
        names
    }

    /// The entry as BibTeX, for a `.bib` file.
    pub fn to_bibtex(&self) -> String {
        let mut out = format!("@{}{{{},\n", self.kind(), self.key);
        for name in self.ordered_names() {
            out.push_str(&format!("  {name} = {{{}}},\n", self.field(&name)));
        }
        out.push_str("}\n");
        out
    }
}

/// The note field that holds the entry type.
pub const ENTRY_TYPE_FIELD: &str = "entrytype";

/// The prefix a BibTeX field takes on a note when its own name will not do (see the module's notes).
pub const PREFIX: &str = "bibtex-";

/// The names coqui gives a meaning of its own on every note (see `script.rs`, `query.rs`): a BibTeX field so named is
/// stored with the prefix.
pub const RESERVED: &[&str] = &["id", "title", "content", "content-type", "created", "modified", "tags"];

/// The entry types the editor offers.
pub const ENTRY_TYPES: &[&str] = &[
    "article", "book", "booklet", "inbook", "incollection", "inproceedings", "manual", "mastersthesis", "misc",
    "phdthesis", "proceedings", "techreport", "unpublished",
];

/// The BibTeX (and common BibLaTeX) fields that sit on a note under their own names.
pub const KNOWN_FIELDS: &[&str] = &[
    "abstract", "address", "annote", "archiveprefix", "author", "booktitle", "chapter", "crossref", "doi", "edition",
    "editor", "eprint", "howpublished", "institution", "isbn", "issn", "journal", "keywords", "language", "month",
    "note", "number", "organization", "pages", "primaryclass", "publisher", "school", "series", "title", "type", "url",
    "urldate", "volume", "year",
];

/// The note field that holds BibTeX's `field`: its own name, or `bibtex-<field>` for a reserved or unknown one.
pub fn note_field_name(field: &str) -> String {
    if RESERVED.contains(&field) || !KNOWN_FIELDS.contains(&field) {
        format!("{PREFIX}{field}")
    } else {
        field.to_string()
    }
}

/// The BibTeX field a note field holds, or `None` when it holds none.
pub fn bibtex_name_of(note_field: &str) -> Option<String> {
    if let Some(field) = note_field.strip_prefix(PREFIX) {
        return (!field.is_empty() && field != "type").then(|| field.to_string());
    }
    KNOWN_FIELDS.contains(&note_field).then(|| note_field.to_string())
}

/// Every note field name the known BibTeX fields are stored under, for a reader that must ask by name.
pub fn known_note_field_names() -> Vec<String> {
    let mut names: Vec<String> = KNOWN_FIELDS.iter().map(|f| note_field_name(f)).collect();
    names.push(ENTRY_TYPE_FIELD.to_string());
    names
}

/// The fields worth asking for, by entry type: a book is asked for a publisher and an ISBN, an article for a journal.
pub fn field_order(entry_type: &str) -> Vec<&'static str> {
    let mut out = vec!["author", "title"];
    match entry_type {
        "article" => out.extend(["journal", "year", "volume", "number", "pages", "doi"]),
        "book" | "booklet" | "manual" => out.extend(["edition", "publisher", "address", "year", "isbn", "doi"]),
        "inbook" | "incollection" => out.extend(["booktitle", "editor", "publisher", "address", "year", "pages", "isbn", "doi"]),
        "inproceedings" | "proceedings" => out.extend(["booktitle", "editor", "publisher", "year", "pages", "doi"]),
        "phdthesis" | "mastersthesis" => out.extend(["school", "type", "year", "url", "doi"]),
        "techreport" => out.extend(["institution", "number", "year", "url", "doi"]),
        _ => out.extend(["howpublished", "publisher", "year", "url", "doi"]),
    }
    out.push("note");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_holds_bibtex_by_its_own_names_and_prefixes_only_what_it_must() {
        assert_eq!(note_field_name("author"), "author");
        assert_eq!(note_field_name("journal"), "journal");
        assert_eq!(note_field_name("title"), "bibtex-title", "a note's title is its own");
        assert_eq!(note_field_name("pubstate"), "bibtex-pubstate", "a field BibTeX does not know keeps the prefix");
        assert_eq!(bibtex_name_of("bibtex-title").as_deref(), Some("title"));
        assert_eq!(bibtex_name_of("bibtex-pubstate").as_deref(), Some("pubstate"));
        assert_eq!(bibtex_name_of("coqui:captured-path"), None);
        assert_eq!(bibtex_name_of("label"), None);
    }

    #[test]
    fn the_entry_round_trips_through_a_notes_fields() {
        let fields = [
            ("entrytype", "book"),
            ("author", "Jaynes, E. T."),
            ("bibtex-title", "Probability Theory"),
            ("year", "2003"),
            ("isbn", "9780521592710"),
            ("coqui:captured-path", "/a/b.pdf"),
            ("publisher", "  "),
        ];
        let cite = Citation::from_note_fields("jaynes2003", fields);
        assert_eq!(cite.kind(), "book");
        assert_eq!(cite.field("title"), "Probability Theory");
        assert!(!cite.fields.contains_key("publisher"), "a blank field is no field");
        assert!(!cite.fields.contains_key("coqui:captured-path"));
        let back = cite.to_note_fields();
        assert_eq!(back[0], ("entrytype".into(), "book".into()));
        let names: Vec<&str> = back.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["entrytype", "author", "bibtex-title", "year", "isbn"]);
    }

    #[test]
    fn filling_only_adds_and_misc_never_outranks_a_type() {
        let mut stored = Citation { entry_type: "book".into(), ..Citation::default() };
        stored.set("title", "Mine");
        let mut found = Citation { entry_type: "misc".into(), ..Citation::default() };
        found.set("title", "Theirs");
        found.set("isbn", "123");
        stored.fill_from(&found);
        assert_eq!((stored.field("title"), stored.field("isbn"), stored.kind()), ("Mine", "123", "book"));
        let mut empty = Citation::default();
        empty.fill_from(&Citation { entry_type: "article".into(), ..Citation::default() });
        assert_eq!(empty.kind(), "article");
    }
}

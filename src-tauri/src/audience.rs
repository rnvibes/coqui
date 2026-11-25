//! Who is asking. The app's own prompt and pages are the user, and see every note. Code that runs for a narrower audience
//! (a chat, an MCP client) is given a vault wrapped in `Restricted`: only the notes whose `coqui:permissions` names that
//! audience exist to it. A note it may not see is not found, not listed, not counted, not named by a link or a tag: to it
//! the note does not exist, so no answer can say that it does.

// Nothing that runs scripts for a narrower audience exists yet (MCP serves notes, it does not run them), so only the tests
// use this. It is here so that every script function is written against `Vault::visible` from the start.
#![allow(dead_code)]

use crate::markup::{Edge, Loaded, Vault};
use crate::query::Query;
use crate::script::{NoteData, Val};

/// Whether a note's permissions field names `word` (a list of words, split on commas and spaces).
pub fn permits(note: &NoteData, word: &str) -> bool {
    // a locked note is for no one else, whatever its permissions were
    note.content_type != crate::content_type::ENCRYPTED && note.fields
        .iter()
        .filter(|(name, _)| name == crate::writes::PERMISSIONS_FIELD)
        .flat_map(|(_, values)| values)
        .any(|v| matches!(v, Val::Text(t) if t.split(|c: char| c == ',' || c.is_whitespace()).any(|w| w.eq_ignore_ascii_case(word))))
}

/// A vault as an audience with one permission word sees it.
pub struct Restricted<'a> {
    inner: &'a dyn Vault,
    word: &'static str,
}

impl<'a> Restricted<'a> {
    pub fn new(inner: &'a dyn Vault, word: &'static str) -> Self {
        Restricted { inner, word }
    }
}

impl Vault for Restricted<'_> {
    fn visible(&self, id: &str) -> bool {
        self.inner.visible(id) && self.inner.note_data(id).is_some_and(|n| permits(&n, self.word))
    }
    fn load(&self, title: &str) -> Option<Loaded> {
        self.inner.load(title).filter(|l| self.visible(&l.id))
    }
    fn value(&self, note_id: &str, prop: &str) -> Option<String> {
        self.visible(note_id).then(|| self.inner.value(note_id, prop)).flatten()
    }
    fn note_data(&self, note_id: &str) -> Option<NoteData> {
        self.inner.note_data(note_id).filter(|n| permits(n, self.word))
    }
    fn select(&self, query: &Query) -> Result<Vec<NoteData>, String> {
        Ok(self.inner.select(query)?.into_iter().filter(|n| permits(n, self.word)).collect())
    }
    fn tag_visible(&self, tag: &str) -> bool {
        self.load(tag).is_some()
    }
    /// Only links to and from notes it may see. A link to a title with no note is left out too: if it were shown, one
    /// to a hidden note being left out would tell it that note exists.
    fn edges(&self, note_id: &str, back: bool) -> Vec<Edge> {
        if !self.visible(note_id) {
            return vec![];
        }
        self.inner.edges(note_id, back).into_iter().filter(|e| e.id.as_deref().is_some_and(|id| self.visible(id))).collect()
    }
    fn script_ran(&self, links: &[String]) {
        self.inner.script_ran(links)
    }
    fn global_scripts(&self) -> std::sync::Arc<crate::script::GlobalScripts> {
        self.inner.global_scripts()
    }
    fn safe_mode(&self) -> bool {
        self.inner.safe_mode()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::{write_note, ConnVault, FieldIn, NoteIn};

    fn put(conn: &rusqlite::Connection, id: &str, title: &str, content: &str, tags: &[&str], fields: &[(&str, &str)]) {
        write_note(
            conn,
            &NoteIn {
                id: id.into(),
                title: title.into(),
                content: content.into(),
                content_type: crate::content_type::NOTE.into(),
                tags: tags.iter().map(|t| t.to_string()).collect(),
                fields: fields.iter().map(|(n, t)| FieldIn { name: n.to_string(), text: t.to_string() }).collect(),
            },
        )
        .unwrap();
    }

    /// A vault: Gohan (links to Goku and to Secret, tagged Saiyan and Hidden, shared), Goku (shared), Secret (not shared,
    /// links to Gohan), and a note that links to Gohan and is not shared.
    fn world() -> rusqlite::Connection {
        let conn = crate::db::open_scratch().unwrap();
        put(&conn, "goku", "Goku", "", &[], &[("coqui:permissions", "mcp")]);
        put(&conn, "secret", "Secret", "<link to=\"Gohan\"/>", &[], &[]);
        put(&conn, "hidden", "Hidden", "", &[], &[]);
        put(&conn, "saiyan", "Saiyan", "", &[], &[("coqui:permissions", "mcp")]);
        put(&conn, "gohan", "Gohan", "<link to=\"Goku\"/> <link to=\"Secret\"/> <link to=\"Nobody\"/>", &["Saiyan", "Hidden", "loose"], &[("coqui:permissions", "mcp, chat"), ("book.dose", "5")]);
        put(&conn, "fan", "Fan", "<link to=\"Gohan\"/>", &[], &[("coqui:permissions", "mcp")]);
        conn
    }

    fn user(conn: &rusqlite::Connection, src: &str) -> String {
        crate::script::inspect("", src, &ConnVault::new(conn), Some("gohan")).map(|i| i.value).unwrap_or_else(|e| format!("ERR {e}"))
    }

    fn mcp(conn: &rusqlite::Connection, src: &str) -> String {
        let cv = ConnVault::new(conn);
        let vault = Restricted::new(&cv, "mcp");
        crate::script::inspect("", src, &vault, Some("gohan")).map(|i| i.value).unwrap_or_else(|e| format!("ERR {e}"))
    }

    #[test]
    fn existence_of_notes_fields_and_tags() {
        let c = world();
        assert_eq!(user(&c, "(coqui:note-exists? \"Goku\")"), "#true");
        assert_eq!(user(&c, "(coqui:note-exists? \"Nobody\")"), "#false");
        assert_eq!(user(&c, "(coqui:note-exists? \"Goku\")"), "#true");
        assert_eq!(user(&c, "(coqui:field-exists? :book.dose)"), "#true");
        assert_eq!(user(&c, "(coqui:field-exists? \"book.dose\" :note \"Gohan\")"), "#true");
        assert_eq!(user(&c, "(coqui:field-exists? 'book.nope)"), "#false");
        assert_eq!(user(&c, "(coqui:field-exists? :title)"), "#true", "a built-in property is always there");
        assert_eq!(user(&c, "(coqui:field-exists? :book.dose :note \"Nobody\")"), "#false");
        assert_eq!(user(&c, "(coqui:tag-exists? \"Saiyan\")"), "#true");
        assert_eq!(user(&c, "(coqui:tag-exists? :Saiyan :note \"Gohan\")"), "#true");
        assert_eq!(user(&c, "(coqui:tag-exists? \"Namekian\")"), "#false");
    }

    #[test]
    fn links_backlinks_and_tags_are_titles() {
        let c = world();
        assert_eq!(user(&c, "(coqui:note-links)"), "(\"Goku\" \"Secret\" \"Nobody\")", "a link to no note is its title as written");
        assert_eq!(user(&c, "(coqui:note-links \"Fan\")"), "(\"Gohan\")");
        assert_eq!(user(&c, "(coqui:note-backlinks)"), "(\"Fan\" \"Secret\")");
        assert_eq!(user(&c, "(coqui:note-backlinks \"Goku\")"), "(\"Gohan\")");
        assert_eq!(user(&c, "(coqui:note-tags)"), "(\"Hidden\" \"Saiyan\" \"loose\")");
        assert_eq!(user(&c, "(coqui:note-links \"Nobody\")"), "()");
    }

    #[test]
    fn note_read_gives_the_value_or_false() {
        let c = world();
        // the note in scope when it is left out, a title, or a note
        assert_eq!(user(&c, "(note:read :book.dose)"), "5", "a field holding a number is a number");
        assert_eq!(user(&c, "(note:read \"Gohan\" :book.dose)"), "5");
        assert_eq!(user(&c, "(note:read \"Gohan\" :title)"), "Gohan");
        assert_eq!(user(&c, "(note:read :content)"), "<link to=\"Goku\"/> <link to=\"Secret\"/> <link to=\"Nobody\"/>");
        assert_eq!(user(&c, "(note:read :tags)"), "(\"Hidden\" \"Saiyan\" \"loose\")");
        assert_eq!(user(&c, "(note:read :links)"), "(\"Goku\" \"Secret\" \"Nobody\")");
        assert_eq!(user(&c, "(note:read \"Goku\" :backlinks)"), "(\"Gohan\")");
        // nothing there is #f, whether the field or the note is missing
        assert_eq!(user(&c, "(note:read :book.nope)"), "#false");
        assert_eq!(user(&c, "(note:read \"Nobody\" :title)"), "#false");
        assert!(user(&c, "(note:read)").contains("which field?"));
    }

    #[test]
    fn note_field_exists_gives_the_value_so_it_is_both_a_test_and_a_read() {
        let c = world();
        put(&c, "vegeta", "Vegeta", "", &[], &[("power-level", "9001"), ("pride", "")]);
        assert_eq!(user(&c, "(note:field-exists? \"Vegeta\" :power-level)"), "9001");
        assert_eq!(user(&c, "(if (note:field-exists? \"Vegeta\" :pride) 'there 'missing)"), "there", "an empty field is there");
        assert_eq!(user(&c, "(note:field-exists? \"Vegeta\" :humility)"), "#false");
        assert_eq!(user(&c, "(equal? (note:field-exists? \"Vegeta\" :power-level) 9001)"), "#true");
        assert_eq!(user(&c, "(note:field-exists? \"Nobody\" :power-level)"), "#false");
    }

    #[test]
    fn note_links_tags_existence_and_age() {
        let c = world();
        assert_eq!(user(&c, "(note:links)"), "(\"Goku\" \"Secret\" \"Nobody\")");
        assert_eq!(user(&c, "(note:backlinks)"), "(\"Fan\" \"Secret\")");
        assert_eq!(user(&c, "(note:links \"Nobody\")"), "()");
        assert_eq!(user(&c, "(note:exists? \"Goku\")"), "#true");
        assert_eq!(user(&c, "(note:exists? \"Nobody\")"), "#false");
        assert_eq!(user(&c, "(note:tag-exists? :Saiyan)"), "#true");
        assert_eq!(user(&c, "(note:tag-exists? \"Gohan\" \"Saiyan\")"), "#true");
        assert_eq!(user(&c, "(note:tag-exists? \"Namekian\")"), "#false");
        let age: f64 = user(&c, "(note:age)").parse().unwrap();
        assert!((0.0..60.0).contains(&age), "{age}");
        assert_eq!(user(&c, "(note:age \"Nobody\")"), "#false");
    }

    #[test]
    fn the_note_functions_hide_what_a_narrow_audience_may_not_see() {
        let c = world();
        assert_eq!(mcp(&c, "(note:exists? \"Secret\")"), "#false");
        assert_eq!(mcp(&c, "(note:read \"Secret\" :title)"), "#false", "the same answer as for a note that is not there");
        assert_eq!(mcp(&c, "(note:field-exists? \"Secret\" :title)"), "#false");
        assert_eq!(mcp(&c, "(note:links)"), "(\"Goku\")");
        assert_eq!(mcp(&c, "(note:backlinks)"), "(\"Fan\")");
        assert_eq!(mcp(&c, "(note:read :tags)"), "(\"Saiyan\")");
        assert_eq!(mcp(&c, "(note:tag-exists? \"Hidden\")"), "#false");
        assert_eq!(mcp(&c, "(note:age \"Secret\")"), "#false");
    }

    #[test]
    fn a_note_has_an_age_in_seconds() {
        let c = world();
        let age: f64 = user(&c, "(coqui:note-age)").parse().unwrap();
        assert!((0.0..60.0).contains(&age), "{age}");
        assert_eq!(user(&c, "(coqui:note-age \"Nobody\")"), "#false");
    }

    #[test]
    fn a_narrow_audience_cannot_tell_a_note_it_may_not_see_exists() {
        let c = world();
        // the user sees every note; an mcp-only audience sees only those that name mcp
        assert_eq!(user(&c, "(coqui:note-exists? \"Secret\")"), "#true");
        assert_eq!(mcp(&c, "(coqui:note-exists? \"Secret\")"), "#false", "it exists, and the answer is no");
        assert_eq!(mcp(&c, "(coqui:note-exists? \"Goku\")"), "#true");
        assert_eq!(mcp(&c, "(coqui:note-exists? \"Nobody\")"), "#false", "the same answer as for a note that is hidden");
        assert_eq!(mcp(&c, "(coqui:field-exists? :book.dose :note \"Secret\")"), "#false");
        // links, backlinks and tags name only notes it may see. A link to no note is left out as well: shown, it would
        // tell it that the hidden Secret, left out, is a note
        assert_eq!(mcp(&c, "(coqui:note-links)"), "(\"Goku\")");
        assert_eq!(mcp(&c, "(coqui:note-backlinks)"), "(\"Fan\")", "Secret links here and is not shown");
        assert_eq!(mcp(&c, "(coqui:note-tags)"), "(\"Saiyan\")", "Hidden is a note it may not see, and loose is a title with no note: neither is named");
        assert_eq!(mcp(&c, "(coqui:tag-exists? \"Hidden\")"), "#false");
        assert_eq!(mcp(&c, "(coqui:note-links \"Secret\")"), "()");
        assert_eq!(mcp(&c, "(coqui:note-age \"Secret\")"), "#false");
        // asking for the title of a note it may not see fails exactly as it does for a note that is not there
        assert_eq!(mcp(&c, "(note-title \"Secret\")"), mcp(&c, "(note-title (note-field \"Nobody\" :title))"));
        assert!(mcp(&c, "(note-title \"Secret\")").starts_with("ERR"));
    }

    #[test]
    fn a_chat_only_audience_sees_only_what_names_chat() {
        let c = world();
        let cv = ConnVault::new(&c);
        let vault = Restricted::new(&cv, "chat");
        let out = |src: &str| crate::script::inspect("", src, &vault, Some("gohan")).map(|i| i.value).unwrap_or_else(|e| format!("ERR {e}"));
        assert_eq!(out("(coqui:note-exists? \"Gohan\")"), "#true");
        assert_eq!(out("(coqui:note-exists? \"Goku\")"), "#false");
        assert_eq!(out("(coqui:note-links)"), "()");
        assert_eq!(out("(coqui:note-backlinks)"), "()");
    }

    #[test]
    fn queries_a_narrow_audience_runs_find_only_what_it_may_see() {
        let c = world();
        assert_eq!(user(&c, "(length (note-query))"), "6");
        assert_eq!(mcp(&c, "(length (note-query))"), "4");
    }

    /// The recipes in the "How to write scheme" note run on a real vault, and give what the note says they give.
    #[test]
    fn the_recipes_in_the_scheme_guide_run() {
        let c = crate::db::open_scratch().unwrap();
        put(&c, "asp", "Aspirin", "", &["drug"], &[("dose", "75")]);
        put(&c, "ibu", "Ibuprofen", "", &["drug", "pain"], &[("dose", "20")]);
        put(&c, "heart", "Heart failure", "", &["Cardiology"], &[]);
        let ok = |src: &str| {
            let out = user(&c, src);
            assert!(!out.starts_with("ERR"), "{src}: {out}");
            out
        };
        assert!(ok("(ul (map %(li (note-title _)) (note-query :tag \"Cardiology\")))").contains("Heart failure"));
        assert!(ok("(ul (map %(li (link (note-title _) :to (note-title _))) (note-query :tag \"drug\" :sort :title)))").contains("Aspirin"));
        assert_eq!(ok("(length (note-query :tag \"drug\" :tag \"pain\"))"), "1");
        assert_eq!(ok("(length (note-query (note-query :tag \"drug\") :above :dose 50))"), "1");
        assert_eq!(ok("(length (note-query :has :dose :limit 1))"), "1");
        assert_eq!(ok("(length (note-query :search \"heart failure\"))"), "1");
        assert!(ok("(def found (note-query :tag \"none\")) (if (= (length found) 0) (p \"Nothing yet.\") (ul (map %(li (note-title _)) found)))").contains("Nothing yet."));
        put(&c, "feed:1", "A post", "text", &["feed-item"], &[("feed", "F"), ("published", "2026-03-16 14:30:00 UTC")]);
        assert_eq!(ok("(length (note-query :tag \"feed-item\" :sort :created :desc #t :limit 20))"), "1");
        let feeds = ok("(notes->table (note-query :tag \"feed-item\" :sort :created :desc #t :limit 20) :fields '(:title \"Title\" :feed \"Feed\" :published \"When\"))");
        assert!(feeds.starts_with("#<node"), "{feeds}");
        assert_eq!(ok("(+ (note-field \"Aspirin\" :dose) 1)"), "76");
        assert_eq!(ok("(sort (map %(note-field _ :dose) (note-query :has :dose)) <)"), "(20 75)");
        assert_eq!(ok("(foldl + 0 (map %(note-field _ :dose) (note-query :has :dose)))"), "95");
        assert_eq!(ok("(length (filter %(> (note-field _ :dose) 50) (note-query :has :dose)))"), "1");
        assert_eq!(ok("(def (dose-of n) (note-field n :dose)) (def (big? n) (> (dose-of n) 50)) (map note-title (filter big? (note-query :has :dose)))"), "(\"Aspirin\")");
        let table = ok("(notes->table (note-query :tag \"drug\") :fields '(:title \"Drug\" :dose :modified \"Changed\") :sort '(:dose :desc) :empty-message \"No drugs yet.\")");
        // `inspect` shows a page as a placeholder; what matters is that the call built one
        assert!(table.starts_with("#<node"), "{table}");
        assert!(ok("(string-join (map note-title (note-query :tag \"drug\" :sort :title)) \", \")").contains("Aspirin, Ibuprofen"));
        assert_eq!(ok("(note-tags (note-get \"Ibuprofen\"))"), "(\"drug\" \"pain\")");
    }
}

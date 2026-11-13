//! The RANA prompt's context: the note in focus is `*self*`, and with none in focus `*self*` is `@:/tmp/repl`,
//! a note that is never in the vault. It is held in memory and laid over the vault for one input, so it is
//! not in the sidebar, in a query, in a search, in MCP or in a link's targets, and nothing of it is left to
//! clean up. Titles under `@:/tmp/` are reserved so that no real note can be made there.

use crate::markup::{Loaded, Vault};
use crate::script::NoteData;

/// The scratch note's title, and the prefix no real note may use.
pub const TITLE: &str = "@:/tmp/repl";
pub const RESERVED_PREFIX: &str = "@:/tmp/";
/// Its id; not a UUID, so it can never be the id of a note in a vault.
pub const ID: &str = "tmp-repl";

/// Whether a title is one the app keeps for itself.
pub fn is_reserved(title: &str) -> bool {
    title.starts_with(RESERVED_PREFIX)
}

/// The scratch note: empty, and as old as now.
pub fn scratch() -> NoteData {
    let now = jiff::Timestamp::now().to_string();
    NoteData {
        id: ID.into(),
        title: TITLE.into(),
        content: String::new(),
        content_type: crate::content_type::NOTE.into(),
        created: now.clone(),
        modified: now,
        tags: vec![],
        fields: vec![],
    }
}

/// A vault with the note on screen laid over it: `*self*` is that note as it is shown (unsaved text and all), or
/// the empty scratch note when nothing is on screen.
pub struct ReplVault<'a> {
    inner: &'a dyn Vault,
    me: NoteData,
    /// What the prompt has written and not applied: a note it wrote to reads as the draft has it.
    drafts: Option<&'a crate::events::Queue>,
}

impl<'a> ReplVault<'a> {
    pub fn new(inner: &'a dyn Vault, on_screen: Option<NoteData>, drafts: Option<&'a crate::events::Queue>) -> Self {
        ReplVault { inner, me: on_screen.unwrap_or_else(scratch), drafts }
    }

    /// A drafted note as scripts read it: the draft's text and fields, with the times the saved note has.
    fn drafted(&self, id: &str) -> Option<NoteData> {
        let mut d = on_screen(self.drafts?.view(id)?);
        if let Some(saved) = self.inner.note_data(id) {
            d.created = saved.created;
            d.modified = saved.modified;
        }
        Some(d)
    }

    /// The id `*self*` has for this input.
    pub fn scope(&self) -> String {
        self.me.id.clone()
    }
}

/// A note as the page shows it, for `*self*`: its fields read as the vault would read them, one value to a field.
pub fn on_screen(note: &crate::note::NoteIn) -> NoteData {
    use crate::note::{infer, FieldValue};
    use crate::script::Val;
    let now = jiff::Timestamp::now().to_string();
    let mut fields: Vec<(String, Vec<Val>)> = Vec::new();
    for f in note.fields.iter().filter(|f| !f.name.trim().is_empty()) {
        let val = match infer(&f.text) {
            FieldValue::Text(t) => Val::Text(t),
            FieldValue::Number(n) => Val::Number(n),
            FieldValue::Boolean(b) => Val::Bool(b),
            FieldValue::Time { start, end, .. } => Val::Time { start, end },
        };
        let name = f.name.trim().to_string();
        match fields.iter_mut().find(|(n, _)| *n == name) {
            Some((_, vals)) => vals.push(val),
            None => fields.push((name, vec![val])),
        }
    }
    NoteData {
        id: note.id.clone(),
        title: note.title.trim().to_string(),
        content: note.content.clone(),
        content_type: note.content_type.clone(),
        created: now.clone(),
        modified: now,
        tags: note.tags.clone(),
        fields,
    }
}

impl Vault for ReplVault<'_> {
    fn load(&self, title: &str) -> Option<Loaded> {
        if let Some(d) = self.drafts.and_then(|q| q.view_titled(title)) {
            return Some(Loaded { id: d.id.clone(), content: d.content.clone(), content_type: d.content_type.clone() });
        }
        if !self.me.title.is_empty() && title == self.me.title {
            return Some(Loaded { id: self.me.id.clone(), content: self.me.content.clone(), content_type: self.me.content_type.clone() });
        }
        self.inner.load(title)
    }
    fn value(&self, note_id: &str, prop: &str) -> Option<String> {
        if let Some(d) = self.drafted(note_id) {
            return match prop {
                "id" => Some(d.id),
                "title" => Some(d.title),
                "content" => Some(d.content),
                "content_type" => Some(d.content_type),
                "created" => Some(d.created),
                "modified" => Some(d.modified),
                _ => self.inner.value(note_id, prop),
            };
        }
        if note_id != self.me.id {
            return self.inner.value(note_id, prop);
        }
        match prop {
            "id" => Some(self.me.id.clone()),
            "title" => Some(self.me.title.clone()),
            "content" => Some(self.me.content.clone()),
            "content_type" => Some(self.me.content_type.clone()),
            "created" => Some(self.me.created.clone()),
            "modified" => Some(self.me.modified.clone()),
            _ => None,
        }
    }
    fn visible(&self, id: &str) -> bool {
        id == self.me.id || self.drafts.is_some_and(|q| q.view(id).is_some()) || self.inner.visible(id)
    }
    /// Links are as saved: the vault has none for a note it does not hold, and a draft's new text has none yet.
    fn edges(&self, note_id: &str, back: bool) -> Vec<crate::markup::Edge> {
        self.inner.edges(note_id, back)
    }
    fn script_ran(&self, links: &[String]) {
        self.inner.script_ran(links)
    }
    fn kept_page(&self, note_id: &str, content: &str) -> Option<crate::node::Node> {
        self.inner.kept_page(note_id, content)
    }
    fn keep_page(&self, note_id: &str, content: &str, page: &crate::node::Node, reads: crate::deps::Deps) {
        self.inner.keep_page(note_id, content, page, reads)
    }
    fn reads_of(&self, build: &mut dyn FnMut()) -> crate::deps::Deps {
        self.inner.reads_of(build)
    }
    fn select(&self, query: &crate::query::Query) -> Result<Vec<NoteData>, String> {
        self.inner.select(query)
    }
    fn note_data(&self, note_id: &str) -> Option<NoteData> {
        if let Some(d) = self.drafted(note_id) {
            return Some(d);
        }
        if note_id == self.me.id {
            return Some(self.me.clone());
        }
        self.inner.note_data(note_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::NoVault;

    fn seen(on_screen: Option<NoteData>, src: &str) -> Result<String, String> {
        let vault = ReplVault::new(&NoVault, on_screen, None);
        let scope = vault.scope();
        crate::script::inspect(src, &vault, Some(&scope)).map(|i| i.value)
    }

    fn typed(title: &str, content: &str, fields: &[(&str, &str)]) -> NoteData {
        on_screen(&crate::note::NoteIn {
            id: "unsaved-1".into(),
            title: title.into(),
            content: content.into(),
            content_type: crate::content_type::NOTE.into(),
            tags: vec!["Drug".into()],
            fields: fields.iter().map(|(n, t)| crate::note::FieldIn { name: n.to_string(), text: t.to_string() }).collect(),
        })
    }

    #[test]
    fn with_no_note_on_screen_self_is_the_empty_scratch_note() {
        assert_eq!(seen(None, "(field :title)"), Ok("\"@:/tmp/repl\"".to_string()));
        assert_eq!(seen(None, "(note-title (note \"@:/tmp/repl\"))"), Ok("\"@:/tmp/repl\"".to_string()));
        assert_eq!(seen(None, "(note-content)"), Ok("\"\"".to_string()));
        assert_eq!(seen(None, "(length (select-notes))"), Ok("0".to_string()));
    }

    #[test]
    fn self_is_the_note_as_typed_even_when_it_is_not_saved() {
        let n = typed("Aspirin", "body", &[("book.dose", "5"), ("book.tag", "a"), ("book.tag", "b")]);
        assert_eq!(seen(Some(n.clone()), "(field :title)"), Ok("\"Aspirin\"".to_string()));
        assert_eq!(seen(Some(n.clone()), "(note-content)"), Ok("\"body\"".to_string()));
        assert_eq!(seen(Some(n.clone()), "(field :book.dose)"), Ok("5".to_string()));
        assert_eq!(seen(Some(n), "(note-tags)"), Ok("(\"Drug\")".to_string()));
    }

    #[test]
    fn the_scratch_note_as_typed_in_the_editor_is_self() {
        let n = typed(TITLE, "draft", &[]);
        assert_eq!(seen(Some(n), "(note-content)"), Ok("\"draft\"".to_string()));
    }

    use crate::events::{Edit, Queue, Request, Target};
    use crate::note::{load_note, write_note, ConnVault, FieldIn, NoteIn};

    fn vault_with_a() -> rusqlite::Connection {
        let conn = crate::db::open_scratch().unwrap();
        let n = NoteIn {
            id: "a".into(),
            title: "A".into(),
            content: "old".into(),
            content_type: crate::content_type::NOTE.into(),
            tags: vec![],
            fields: vec![FieldIn { name: "book.dose".into(), text: "3".into() }],
        };
        write_note(&conn, &n).unwrap();
        conn
    }

    /// One input as the app runs it: evaluate against the vault and the drafts, then queue what it asked for.
    fn input(conn: &rusqlite::Connection, q: &mut Queue, src: &str) -> Result<String, String> {
        input_on(conn, q, None, src)
    }

    /// The same, with a note on screen (as the page sends it).
    fn input_on(conn: &rusqlite::Connection, q: &mut Queue, screen: Option<&NoteIn>, src: &str) -> Result<String, String> {
        let out = {
            let cv = ConnVault::new(conn);
            let vault = ReplVault::new(&cv, screen.map(on_screen), Some(q));
            let scope = vault.scope();
            crate::script::inspect(src, &vault, Some(&scope))?
        };
        q.enqueue(conn, out.edits, screen)?;
        Ok(out.value)
    }

    fn on_screen_note(id: &str, title: &str, content: &str) -> NoteIn {
        NoteIn { id: id.into(), title: title.into(), content: content.into(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields: vec![] }
    }

    #[test]
    fn the_prompts_writes_become_requests_and_keep_their_types() {
        let asked = |src: &str| crate::script::inspect(src, &NoVault, None).map(|i| i.edits);
        let r = |edit: Edit| Request { target: Target::Title("A".into()), edit };
        assert_eq!(asked("(coqui:write \"text\" :note \"A\")"), Ok(vec![r(Edit::Write("text".into()))]));
        assert_eq!(asked("(coqui:append (+ 1 2) :note \"A\")"), Ok(vec![r(Edit::Append("3".into()))]));
        let wf = |v: &str| r(Edit::WriteField { field: "book.dose".into(), value: v.into() });
        assert_eq!(asked("(coqui:write-field 5 :book.dose :note \"A\")"), Ok(vec![wf("5")]));
        assert_eq!(asked("(coqui:write-field #t :book.dose :note \"A\")"), Ok(vec![wf("true")]));
        assert_eq!(asked("(coqui:write-field \"5\" :book.dose :note \"A\")"), Ok(vec![wf("\"5\"")]), "a string stays text");
        assert_eq!(asked("(coqui:write-field \"mg\" :book.dose :note \"A\")"), Ok(vec![wf("mg")]));
        // a note works as a target too, as does *self*
        let vault = ReplVault::new(&NoVault, None, None);
        let by_id = crate::script::inspect("(coqui:write \"x\" :note *self*)", &vault, Some(&vault.scope())).unwrap().edits;
        assert_eq!(by_id[0].target, Target::Id(ID.into()));
        assert!(asked("(coqui:write \"x\" :note 5)").is_err());
        // a field is a keyword, a string or a quoted symbol: all the same field
        for spelling in [":book.dose", "\"book.dose\"", "'book.dose"] {
            assert_eq!(asked(&format!("(coqui:write-field 5 {spelling} :note \"A\")")), Ok(vec![wf("5")]), "{spelling}");
        }
        // `write` is `write-field` of the content
        assert_eq!(asked("(coqui:write-field \"text\" :content :note \"A\")"), Ok(vec![r(Edit::Write("text".into()))]));
        // a partial application names the data last or the note last, as you like
        assert_eq!(asked("(def write-to-a %(coqui:write _ :note \"A\")) (write-to-a \"text\")"), Ok(vec![r(Edit::Write("text".into()))]));
        assert_eq!(asked("(def write-blah %(coqui:write \"blah\" :note _)) (write-blah \"A\")"), Ok(vec![r(Edit::Write("blah".into()))]));
        assert!(asked("(coqui:write-field 5 :note \"A\")").is_err(), "which field?");
        assert!(asked("(coqui:write-field \"x\" :title :note \"A\")").unwrap_err().contains("renaming"));
    }

    #[test]
    fn a_notes_own_script_cannot_write() {
        for src in ["(coqui:write \"x\" :note \"A\")", "(coqui:append \"x\" :note \"A\")", "(coqui:write-field 1 :x :note \"A\")", "(coqui:command \"lock\")"] {
            let out = crate::script::eval(src, &NoVault, None);
            assert!(out.is_err(), "{src}");
        }
    }

    #[test]
    fn the_prompt_reads_its_own_drafts_and_a_page_does_not() {
        let conn = vault_with_a();
        let mut q = Queue::default();
        input(&conn, &mut q, "(coqui:write \"new\" :note \"A\") (coqui:write-field 5 :book.dose :note \"A\")").unwrap();
        assert_eq!(input(&conn, &mut q, "(coqui:read :note \"A\")"), Ok("\"new\"".to_string()));
        assert_eq!(input(&conn, &mut q, "(coqui:read-field :book.dose :note \"A\")"), Ok("5".to_string()));
        assert_eq!(input(&conn, &mut q, "(field :book.dose #:note (note \"A\"))"), Ok("5".to_string()));
        assert_eq!(input(&conn, &mut q, "(note-content (note \"A\"))"), Ok("\"new\"".to_string()));
        // an input builds on the one before
        input(&conn, &mut q, "(coqui:append (string-append (coqui:read :note \"A\") \"!\") :note \"A\")").unwrap();
        assert_eq!(q.view("a").unwrap().content, "newnew!");
        // the vault, and so any page, still has the saved note
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().content, "old");
        let page = crate::script::eval("(coqui:read :note \"A\")", &ConnVault::new(&conn), None);
        assert!(page.is_err() || matches!(&page, Ok(crate::script::Shown::Text(t)) if t == "old"), "{page:?}");
    }

    #[test]
    fn an_input_that_fails_queues_none_of_its_writes() {
        let conn = vault_with_a();
        let mut q = Queue::default();
        assert!(input(&conn, &mut q, "(coqui:write \"x\" :note \"A\") (coqui:write \"y\" :note \"Nope\")").is_err());
        assert!(q.is_empty());
        assert!(input(&conn, &mut q, "(coqui:write \"x\" :note \"A\") (error! \"boom\")").is_err());
        assert!(q.is_empty(), "an input that failed in Steel queued nothing either");
        input(&conn, &mut q, "(coqui:write \"x\" :note \"A\")").unwrap();
        q.commit(&conn).unwrap();
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().content, "x");
    }

    #[test]
    fn the_note_is_optional_and_this_note_when_left_out() {
        let asked = |src: &str| crate::script::inspect(src, &ReplVault::new(&NoVault, None, None), Some(ID)).map(|i| i.edits);
        let me = |edit: Edit| Request { target: Target::Id(ID.into()), edit };
        assert_eq!(asked("(coqui:write \"x\")"), Ok(vec![me(Edit::Write("x".into()))]));
        assert_eq!(asked("(coqui:append \"x\")"), Ok(vec![me(Edit::Append("x".into()))]));
        assert_eq!(asked("(coqui:write-field 5 :book.dose)"), Ok(vec![me(Edit::WriteField { field: "book.dose".into(), value: "5".into() })]));
        let other = asked("(coqui:write \"x\" :note \"A\")").unwrap();
        assert_eq!(other[0].target, Target::Title("A".into()));
        assert!(asked("(coqui:write)").is_err());
        assert!(asked("(coqui:write 1 2 3)").is_err(), "the note is a keyword, not a position");
    }

    #[test]
    fn writes_with_no_note_named_go_to_the_note_on_screen_saved_or_not() {
        let conn = vault_with_a();
        // a note in the vault, on screen
        let mut q = Queue::default();
        let saved = on_screen_note("a", "A", "old");
        input_on(&conn, &mut q, Some(&saved), "(coqui:write \"new\")").unwrap();
        assert_eq!(input_on(&conn, &mut q, Some(&saved), "(coqui:read)"), Ok("\"new\"".to_string()));
        assert_eq!(input_on(&conn, &mut q, Some(&saved), "(field :content)"), Ok("\"new\"".to_string()));
        let report = q.commit(&conn).unwrap();
        assert_eq!((report.notes.len(), report.screen.len()), (1, 0));
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().content, "new");

        // the scratch note, which is not in the vault: nothing is saved; the page is told what it became
        let mut q = Queue::default();
        let scratch_on_screen = on_screen_note("unsaved-1", TITLE, "typed");
        input_on(&conn, &mut q, Some(&scratch_on_screen), "(coqui:append \"!\") (coqui:write-field 2 :book.n)").unwrap();
        assert_eq!(input_on(&conn, &mut q, Some(&scratch_on_screen), "(coqui:read)"), Ok("\"typed!\"".to_string()), "it reads its own draft");
        // by its title too
        input_on(&conn, &mut q, Some(&scratch_on_screen), "(coqui:append \"?\" :note \"@:/tmp/repl\")").unwrap();
        let s = q.summary();
        assert_eq!((s.count, s.notes.len(), s.screen.len()), (3, 1, 1));
        assert_eq!(s.screen[0].base.content, "typed");
        let report = q.commit(&conn).unwrap();
        assert_eq!((report.batch, report.notes.len(), report.screen.len()), (0, 0, 1));
        assert_eq!(report.screen[0].work.content, "typed!?");
        assert_eq!(report.screen[0].work.fields[0].text, "2");
        let rows: i64 = conn.query_row("SELECT COUNT(*) FROM notes WHERE id = 'unsaved-1'", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 0, "the scratch note is never put in the vault");
        let batches: i64 = conn.query_row("SELECT COUNT(*) FROM event_batch", [], |r| r.get(0)).unwrap();
        assert_eq!(batches, 1, "and it is not in the audit trail: only the first commit is");
    }

    #[test]
    fn a_mixed_commit_applies_the_stored_note_and_hands_back_the_one_on_screen() {
        let conn = vault_with_a();
        let mut q = Queue::default();
        let screen = on_screen_note("unsaved-1", TITLE, "s");
        input_on(&conn, &mut q, Some(&screen), "(coqui:write \"stored\" :note \"A\") (coqui:write \"screen\")").unwrap();
        let report = q.commit(&conn).unwrap();
        assert_eq!((report.events, report.notes.len(), report.screen.len()), (2, 1, 1));
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().content, "stored");
        assert_eq!(report.screen[0].work.content, "screen");
        let logged: i64 = conn.query_row("SELECT COUNT(*) FROM event_log", [], |r| r.get(0)).unwrap();
        assert_eq!(logged, 1, "only what was applied to the vault is logged");
        // with nothing on screen there is nothing to write to by default
        let mut q = Queue::default();
        assert!(input(&conn, &mut q, "(coqui:write \"x\")").unwrap_err().contains("not on screen"));
    }

    #[test]
    fn a_field_of_your_own_can_be_renamed_and_nothing_the_app_relies_on() {
        let conn = vault_with_a();
        let mut q = Queue::default();
        input(&conn, &mut q, "(coqui:rename-field :book.dose :book.mg :note \"A\")").unwrap();
        assert_eq!(input(&conn, &mut q, "(coqui:field-exists? :book.dose :note \"A\")"), Ok("#false".to_string()), "the prompt reads the draft");
        assert_eq!(input(&conn, &mut q, "(coqui:read-field :book.mg :note \"A\")"), Ok("3".to_string()), "the value comes with it");
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().fields[0].name, "book.dose", "the note is untouched until :w");
        q.commit(&conn).unwrap();
        let fields = load_note(&conn, "a").unwrap().unwrap().fields;
        assert_eq!((fields.len(), fields[0].name.as_str(), fields[0].text.as_str()), (1, "book.mg", "3"));
        crate::events::undo(&conn).unwrap();
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().fields[0].name, "book.dose");

        let refused = |q: &mut Queue, src: &str| input(&conn, q, src).unwrap_err();
        let mut q = Queue::default();
        assert!(refused(&mut q, "(coqui:rename-field :title :book.t :note \"A\")").contains("built-in"));
        assert!(refused(&mut q, "(coqui:rename-field :book.dose :title :note \"A\")").contains("your own"));
        assert!(refused(&mut q, "(coqui:rename-field :coqui:permissions :book.p :note \"A\")").contains("your own"));
        assert!(refused(&mut q, "(coqui:rename-field :book.dose :coqui:x :note \"A\")").contains("your own"));
        assert!(refused(&mut q, "(coqui:rename-field :book.nope :book.x :note \"A\")").contains("no field"));
        input(&conn, &mut q, "(coqui:write-field 1 :book.other :note \"A\")").unwrap();
        assert!(refused(&mut q, "(coqui:rename-field :book.dose :book.other :note \"A\")").contains("already has"));
        assert_eq!(q.len(), 1, "a refused rename queues nothing");
    }

    #[test]
    fn titles_under_tmp_are_reserved() {
        assert!(is_reserved("@:/tmp/anything"));
        assert!(is_reserved(TITLE));
        assert!(!is_reserved("@:/journal/2026/11/13"));
        assert!(!is_reserved("tmp"));
    }
}

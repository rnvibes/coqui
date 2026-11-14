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

/// The scratch note as a session starts with it: no text, no fields.
pub fn fresh_tmp() -> crate::note::NoteIn {
    crate::note::NoteIn { id: ID.into(), title: TITLE.into(), content: String::new(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields: vec![] }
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
    /// The scratch note as the session holds it, when it is not the note on screen.
    tmp: Option<NoteData>,
}

impl<'a> ReplVault<'a> {
    pub fn new(inner: &'a dyn Vault, on_screen: Option<NoteData>, drafts: Option<&'a crate::events::Queue>) -> Self {
        ReplVault { inner, me: on_screen.unwrap_or_else(scratch), drafts, tmp: None }
    }

    /// The scratch note as the session holds it: with no note on screen it is `*self*`, and otherwise `(note "@:/tmp/repl")`.
    pub fn with_tmp(mut self, tmp: &crate::note::NoteIn, on_screen_is_tmp: bool) -> Self {
        let held = on_screen(tmp);
        if on_screen_is_tmp {
            self.me = held.clone();
        }
        self.tmp = Some(held);
        self
    }

    /// The note on screen, or the scratch note, by id.
    fn held(&self, id: &str) -> Option<&NoteData> {
        if id == self.me.id {
            Some(&self.me)
        } else {
            self.tmp.as_ref().filter(|t| t.id == id)
        }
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
        if let Some(t) = self.tmp.as_ref().filter(|t| t.title == title) {
            return Some(Loaded { id: t.id.clone(), content: t.content.clone(), content_type: t.content_type.clone() });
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
        let Some(note) = self.held(note_id) else { return self.inner.value(note_id, prop) };
        match prop {
            "id" => Some(note.id.clone()),
            "title" => Some(note.title.clone()),
            "content" => Some(note.content.clone()),
            "content_type" => Some(note.content_type.clone()),
            "created" => Some(note.created.clone()),
            "modified" => Some(note.modified.clone()),
            _ => None,
        }
    }
    fn visible(&self, id: &str) -> bool {
        self.held(id).is_some() || self.drafts.is_some_and(|q| q.view(id).is_some()) || self.inner.visible(id)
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
        if let Some(note) = self.held(note_id) {
            return Some(note.clone());
        }
        self.inner.note_data(note_id)
    }
}

/// Put an input's value at the end of the scratch note: each value its own paragraph. Refused (false) when the note would
/// hold more than the cap, so a runaway loop cannot fill memory; the prompt's log still shows the value.
pub fn append_output(tmp: &mut crate::note::NoteIn, value: &str) -> bool {
    let kept = tmp.content.trim_end();
    let extra = if kept.is_empty() { value.len() } else { kept.len() + 2 + value.len() };
    if extra > crate::events::MAX_BYTES {
        return false;
    }
    tmp.content = if kept.is_empty() { value.to_string() } else { format!("{kept}\n\n{value}") };
    true
}

/// The scratch note as the session holds it, for the page to show when no note is open.
#[tauri::command]
pub fn tmp_get(state: tauri::State<crate::vault::AppState>) -> Result<crate::note::NoteIn, String> {
    let guard = state.session.lock().unwrap();
    Ok(guard.as_ref().ok_or_else(crate::note::no_vault)?.tmp.clone())
}

/// Keep what is typed in the scratch note (its text and fields; its id and title are not changed).
#[tauri::command]
pub fn tmp_set(state: tauri::State<crate::vault::AppState>, note: crate::note::NoteIn) -> Result<(), String> {
    if note.content.len() > crate::events::MAX_BYTES {
        return Err(format!("the scratch note holds at most {} MB", crate::events::MAX_BYTES / (1024 * 1024)));
    }
    let mut guard = state.session.lock().unwrap();
    let s = guard.as_mut().ok_or_else(crate::note::no_vault)?;
    s.tmp.content = note.content;
    s.tmp.fields = note.fields;
    Ok(())
}

/// Empty the scratch note.
#[tauri::command]
pub fn tmp_clear(state: tauri::State<crate::vault::AppState>) -> Result<(), String> {
    let mut guard = state.session.lock().unwrap();
    guard.as_mut().ok_or_else(crate::note::no_vault)?.tmp = fresh_tmp();
    Ok(())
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
        assert_eq!(seen(None, "(field :title)"), Ok("@:/tmp/repl".to_string()));
        assert_eq!(seen(None, "(note-title (note \"@:/tmp/repl\"))"), Ok("@:/tmp/repl".to_string()));
        assert_eq!(seen(None, "(note-content)"), Ok("".to_string()));
        assert_eq!(seen(None, "(length (select-notes))"), Ok("0".to_string()));
    }

    #[test]
    fn self_is_the_note_as_typed_even_when_it_is_not_saved() {
        let n = typed("Aspirin", "body", &[("book.dose", "5"), ("book.tag", "a"), ("book.tag", "b")]);
        assert_eq!(seen(Some(n.clone()), "(field :title)"), Ok("Aspirin".to_string()));
        assert_eq!(seen(Some(n.clone()), "(note-content)"), Ok("body".to_string()));
        assert_eq!(seen(Some(n.clone()), "(field :book.dose)"), Ok("5".to_string()));
        assert_eq!(seen(Some(n), "(note-tags)"), Ok("(\"Drug\")".to_string()));
    }

    #[test]
    fn the_scratch_note_as_typed_in_the_editor_is_self() {
        let n = typed(TITLE, "draft", &[]);
        assert_eq!(seen(Some(n), "(note-content)"), Ok("draft".to_string()));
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
        assert_eq!(input(&conn, &mut q, "(coqui:read :note \"A\")"), Ok("new".to_string()));
        assert_eq!(input(&conn, &mut q, "(coqui:read-field :book.dose :note \"A\")"), Ok("5".to_string()));
        assert_eq!(input(&conn, &mut q, "(field :book.dose #:note (note \"A\"))"), Ok("5".to_string()));
        assert_eq!(input(&conn, &mut q, "(note-content (note \"A\"))"), Ok("new".to_string()));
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
        q.commit(&conn, &fresh_tmp()).unwrap();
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
        assert_eq!(input_on(&conn, &mut q, Some(&saved), "(coqui:read)"), Ok("new".to_string()));
        assert_eq!(input_on(&conn, &mut q, Some(&saved), "(field :content)"), Ok("new".to_string()));
        let report = q.commit(&conn, &fresh_tmp()).unwrap();
        assert_eq!((report.notes.len(), report.screen.len()), (1, 0));
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().content, "new");

        // a note not saved yet, which is not in the vault: nothing is saved; the page is told what it became
        let mut q = Queue::default();
        let scratch_on_screen = on_screen_note("unsaved-1", "Unsaved", "typed");
        input_on(&conn, &mut q, Some(&scratch_on_screen), "(coqui:append \"!\") (coqui:write-field 2 :book.n)").unwrap();
        assert_eq!(input_on(&conn, &mut q, Some(&scratch_on_screen), "(coqui:read)"), Ok("typed!".to_string()), "it reads its own draft");
        // by its title too
        input_on(&conn, &mut q, Some(&scratch_on_screen), "(coqui:append \"?\" :note \"Unsaved\")").unwrap();
        let s = q.summary();
        assert_eq!((s.count, s.notes.len(), s.screen.len()), (3, 1, 1));
        assert_eq!(s.screen[0].base.content, "typed");
        let report = q.commit(&conn, &fresh_tmp()).unwrap();
        assert_eq!((report.batch, report.notes.len(), report.screen.len()), (0, 0, 1));
        assert_eq!(report.screen[0].work.content, "typed!?");
        assert_eq!(report.screen[0].work.fields[0].text, "2");
        let rows: i64 = conn.query_row("SELECT COUNT(*) FROM notes WHERE id = 'unsaved-1'", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 0, "a note that is not saved is not put in the vault by a commit");
        let batches: i64 = conn.query_row("SELECT COUNT(*) FROM event_batch", [], |r| r.get(0)).unwrap();
        assert_eq!(batches, 1, "and it is not in the audit trail: only the first commit is");
    }

    #[test]
    fn a_mixed_commit_applies_the_stored_note_and_hands_back_the_one_on_screen() {
        let conn = vault_with_a();
        let mut q = Queue::default();
        let screen = on_screen_note("unsaved-1", TITLE, "s");
        input_on(&conn, &mut q, Some(&screen), "(coqui:write \"stored\" :note \"A\") (coqui:write \"screen\")").unwrap();
        let report = q.commit(&conn, &fresh_tmp()).unwrap();
        assert_eq!((report.events, report.notes.len(), report.screen.len()), (2, 1, 1));
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().content, "stored");
        assert_eq!(report.screen[0].work.content, "screen");
        let logged: i64 = conn.query_row("SELECT COUNT(*) FROM event_log", [], |r| r.get(0)).unwrap();
        assert_eq!(logged, 1, "only what was applied to the vault is logged");
        // with nothing on screen the default note is the scratch note, which the session holds
        let mut q = Queue::default();
        input(&conn, &mut q, "(coqui:write \"x\")").unwrap();
        assert_eq!(q.view(ID).unwrap().content, "x");
    }

    #[test]
    fn a_field_of_your_own_can_be_renamed_and_nothing_the_app_relies_on() {
        let conn = vault_with_a();
        let mut q = Queue::default();
        input(&conn, &mut q, "(coqui:rename-field :book.dose :book.mg :note \"A\")").unwrap();
        assert_eq!(input(&conn, &mut q, "(coqui:field-exists? :book.dose :note \"A\")"), Ok("#false".to_string()), "the prompt reads the draft");
        assert_eq!(input(&conn, &mut q, "(coqui:read-field :book.mg :note \"A\")"), Ok("3".to_string()), "the value comes with it");
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().fields[0].name, "book.dose", "the note is untouched until :w");
        q.commit(&conn, &fresh_tmp()).unwrap();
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

    /// One input with the scratch note as the session holds it, and the note on screen if there is one.
    fn input_tmp(conn: &rusqlite::Connection, q: &mut Queue, tmp: &NoteIn, screen: Option<&NoteIn>, src: &str) -> Result<String, String> {
        let out = {
            let cv = ConnVault::new(conn);
            let vault = ReplVault::new(&cv, screen.map(on_screen), Some(q)).with_tmp(tmp, screen.is_none());
            let scope = vault.scope();
            crate::script::inspect(src, &vault, Some(&scope))?
        };
        q.enqueue_in(conn, out.edits, screen, tmp)?;
        Ok(out.value)
    }

    fn tmp_with(content: &str) -> NoteIn {
        NoteIn { content: content.into(), ..fresh_tmp() }
    }

    #[test]
    fn the_scratch_note_is_held_and_read_from_any_note() {
        let conn = vault_with_a();
        let tmp = tmp_with("scratch text");
        let a = on_screen_note("a", "A", "old");
        let mut q = Queue::default();
        // with a note on screen, the scratch note is still there by its title
        assert_eq!(input_tmp(&conn, &mut q, &tmp, Some(&a), "(coqui:read :note \"@:/tmp/repl\")"), Ok("scratch text".to_string()));
        assert_eq!(input_tmp(&conn, &mut q, &tmp, Some(&a), "(note-content (note \"@:/tmp/repl\"))"), Ok("scratch text".to_string()));
        // and with none on screen it is *self*
        assert_eq!(input_tmp(&conn, &mut q, &tmp, None, "(coqui:read)"), Ok("scratch text".to_string()));
        assert_eq!(input_tmp(&conn, &mut q, &tmp, None, "(field :title)"), Ok("@:/tmp/repl".to_string()));
    }

    #[test]
    fn concatenating_notes_gives_one_text_and_writes_nothing() {
        let conn = vault_with_a();
        let tmp = tmp_with("scratch text");
        let a = on_screen_note("a", "A", "old");
        let mut q = Queue::default();
        let cat = |q: &mut Queue, src: &str| input_tmp(&conn, q, &tmp, Some(&a), src);
        assert_eq!(cat(&mut q, "(coqui:concatenate-notes \"A\" \"@:/tmp/repl\")"), Ok("old\nscratch text".to_string()), "a newline between");
        assert_eq!(cat(&mut q, "(coqui:concatenate-notes *self* \"@:/tmp/repl\")"), Ok("old\nscratch text".to_string()));
        assert_eq!(cat(&mut q, "(coqui:concatenate-notes)"), Ok("".to_string()));
        assert_eq!(cat(&mut q, "(coqui:concatenate-notes \"A\")"), Ok("old".to_string()));
        assert!(cat(&mut q, "(coqui:concatenate-notes \"A\" \"Nobody\")").unwrap_err().contains("no such note"));
        assert!(q.is_empty());
        // a text that already ends a line gets no second newline
        q.enqueue_in(&conn, vec![Request { target: Target::Title("A".into()), edit: Edit::Write("old\n".into()) }], Some(&a), &tmp).unwrap();
        assert_eq!(cat(&mut q, "(coqui:concatenate-notes \"A\" \"@:/tmp/repl\")"), Ok("old\nscratch text".to_string()), "it reads the draft of A");
    }

    #[test]
    fn merging_the_scratch_note_into_a_note_is_a_write_and_a_clear_in_one_commit() {
        let conn = vault_with_a();
        let mut tmp = tmp_with("scratch text");
        tmp.fields.push(FieldIn { name: "book.x".into(), text: "1".into() });
        let a = on_screen_note("a", "A", "old");
        let mut q = Queue::default();
        input_tmp(&conn, &mut q, &tmp, Some(&a), "(coqui:write (coqui:concatenate-notes *self* \"@:/tmp/repl\")) (coqui:clear-note \"@:/tmp/repl\")").unwrap();
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().content, "old", "nothing is applied yet");
        let report = q.commit(&conn, &tmp).unwrap();
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().content, "old\nscratch text");
        let cleared = report.tmp.unwrap();
        assert_eq!((cleared.content.as_str(), cleared.fields.len()), ("", 0), "the scratch note is emptied, fields too");
        assert_eq!(report.tmp_before.unwrap().content, "scratch text", "and what it was is handed back for undo");
        // the size of the change is in the report
        assert_eq!((report.notes[0].before, report.notes[0].after), (3, 16));
        assert!(report.batch > 0 && report.notes.iter().all(|n| n.id != ID), "the scratch note is not in the vault's log");
        let logged: i64 = conn.query_row("SELECT COUNT(*) FROM event_log", [], |r| r.get(0)).unwrap();
        assert_eq!(logged, 1);
    }

    #[test]
    fn only_the_scratch_note_can_be_cleared() {
        let conn = vault_with_a();
        let tmp = tmp_with("x");
        let a = on_screen_note("a", "A", "old");
        let mut q = Queue::default();
        let e = input_tmp(&conn, &mut q, &tmp, Some(&a), "(coqui:clear-note \"A\")").unwrap_err();
        assert!(e.contains("can be cleared"), "{e}");
        assert!(input_tmp(&conn, &mut q, &tmp, Some(&a), "(coqui:clear-note *self*)").is_err());
        assert!(q.is_empty());
    }

    #[test]
    fn a_scratch_note_typed_in_since_it_was_written_to_is_not_overwritten() {
        let conn = vault_with_a();
        let tmp = tmp_with("first");
        let mut q = Queue::default();
        input_tmp(&conn, &mut q, &tmp, None, "(coqui:append \"!\")").unwrap();
        assert_eq!(q.view(ID).unwrap().content, "first!");
        let typed_since = tmp_with("first, and more typed after");
        let e = q.commit(&conn, &typed_since).unwrap_err();
        assert!(e.contains("not as it was") && e.contains("nothing was applied"), "{e}");
        assert_eq!(q.len(), 1, "still pending");
        let report = q.commit(&conn, &tmp).unwrap();
        assert_eq!((report.batch, report.tmp.unwrap().content.as_str()), (0, "first!"), "no vault batch: the scratch note is not in the vault");
    }

    #[test]
    fn a_value_goes_to_the_end_of_the_scratch_note_as_its_own_paragraph() {
        let mut tmp = fresh_tmp();
        assert!(append_output(&mut tmp, "6"));
        assert!(append_output(&mut tmp, "\"hi\""));
        assert_eq!(tmp.content, "6\n\n\"hi\"");
        tmp.content = "typed by hand\n\n\n".into();
        append_output(&mut tmp, "7");
        assert_eq!(tmp.content, "typed by hand\n\n7");
                let mut full = NoteIn { content: "x".repeat(crate::events::MAX_BYTES), ..fresh_tmp() };
        assert!(!append_output(&mut full, "6"), "a full scratch note takes no more");
        assert_eq!(full.content.len(), crate::events::MAX_BYTES);
    }

    #[test]
    fn a_value_put_in_the_scratch_note_while_a_write_to_it_is_pending_does_not_make_the_commit_stale() {
        let conn = vault_with_a();
        let mut tmp = tmp_with("first");
        let mut q = Queue::default();
        input_tmp(&conn, &mut q, &tmp, None, "(coqui:append \"!\")").unwrap();
        // the next input's value lands in the scratch note
        append_output(&mut tmp, "6");
        q.tmp_gained(&tmp, "6");
        assert_eq!(q.view(ID).unwrap().content, "first!\n\n6", "the draft has it too");
        let report = q.commit(&conn, &tmp).unwrap();
        assert_eq!(report.tmp.unwrap().content, "first!\n\n6");
    }

    #[test]
    fn the_merge_puts_the_output_after_the_note_as_paragraphs_and_empties_the_scratch_note() {
        // the expression the page runs for Merge and for :w with the output showing
        let merge = "(coqui:write (string-append (coqui:read) (if (equal? (coqui:read) \"\") \"\" \"\\n\\n\") (coqui:read :note \"@:/tmp/repl\"))) (coqui:clear-note \"@:/tmp/repl\")";
        let conn = vault_with_a();
        let mut tmp = tmp_with("6");
        append_output(&mut tmp, "\"hi\"");
        let a = on_screen_note("a", "A", "old");
        let mut q = Queue::default();
        input_tmp(&conn, &mut q, &tmp, Some(&a), merge).unwrap();
        let report = q.commit(&conn, &tmp).unwrap();
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().content, "old\n\n6\n\n\"hi\"", "no divider, and the output stays");
        assert_eq!(report.tmp.unwrap().content, "");
        // into a note with no text, there is no blank first
        put_empty(&conn);
        let empty = on_screen_note("e", "E", "");
        let mut q = Queue::default();
        input_tmp(&conn, &mut q, &tmp_with("6"), Some(&empty), merge).unwrap();
        q.commit(&conn, &tmp_with("6")).unwrap();
        assert_eq!(load_note(&conn, "e").unwrap().unwrap().content, "6");
    }

    fn put_empty(conn: &rusqlite::Connection) {
        write_note(conn, &NoteIn { id: "e".into(), title: "E".into(), content: String::new(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields: vec![] }).unwrap();
    }

    /// What an input shows in the log, and what goes in the scratch note.
    #[test]
    fn a_page_shows_as_note_text_and_a_string_as_its_text() {
        let both = |src: &str| {
            let out = crate::script::inspect(src, &NoVault, None).unwrap();
            (out.value, out.note)
        };
        let same = |text: &str| (text.to_string(), text.to_string());
        // the marks of a note where it has them
        assert_eq!(both("(h1 \"hi\")"), same("# hi"));
        assert_eq!(both("(ul (li \"a\") (li \"b\"))"), same("* a\n* b"));
        assert_eq!(both("(list (h2 \"t\") (p \"body\"))"), same("## t\n\nbody"));
        assert_eq!(both("(blockquote (p \"q\"))"), same("> q"));
        // HTML's tags where it has not
        assert_eq!(both("(div \"hi\" :class \"x\")"), same("<div class=\"x\">hi</div>"));
        assert_eq!(both("(h1 \"hi\" :class \"x\")"), same("<h1 class=\"x\">hi</h1>"));
        assert_eq!(both("(section (h2 \"t\") (p \"b\"))"), same("<section>\n## t\n\nb\n</section>"));
        assert_eq!(both("(pre \"a  b\")"), same("<pre>a  b</pre>"));
        // nothing to write: what is wrong is shown, and nothing goes in the note
        let (log, note) = both("(img :src \"x.png\")");
        assert!(log.starts_with("#<node: ") && log.contains("`<img>` cannot be written") && note.is_empty(), "{log}");
        // a string is its text, and what goes in the note is written so that it stays text
        assert_eq!(both("\"hello\""), same("hello"));
        assert_eq!(both("\"*not bold* <script>x</script> [[Secret]]\""), ("*not bold* <script>x</script> [[Secret]]".to_string(), "\\*not bold\\* \\<script>x\\</script> \\[[Secret]]".to_string()));
        assert_eq!(both("\"one\\n\\ntwo\""), ("one\n\ntwo".to_string(), "one\n\ntwo".to_string()));
        // anything else as Steel writes it, and a list of nodes inside a list of plain things is not a page
        assert_eq!(both("(+ 1 2 3)"), same("6"));
        assert_eq!(both("'(1 2)"), same("(1 2)"));
        assert_eq!(both("(list \"<b>\")"), ("(\"<b>\")".to_string(), "(\"\\<b>\")".to_string()), "a list's text is escaped in the note too");
        assert_eq!(both("(coqui:write \"x\")"), ("#<void>".to_string(), String::new()));
        // text in a node never becomes a tag in the note
        let (_, note) = both("(h1 \"<script>(coqui:write 1)</script>\")");
        let html = crate::node::to_html(&crate::markup::parse_full(&note).tree);
        assert!(!html.contains("note-script") && !html.contains("<script"), "{note} -> {html}");
    }

    #[test]
    fn titles_under_tmp_are_reserved() {
        assert!(is_reserved("@:/tmp/anything"));
        assert!(is_reserved(TITLE));
        assert!(!is_reserved("@:/journal/2026/11/13"));
        assert!(!is_reserved("tmp"));
    }
}

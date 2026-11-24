//! Components: the pieces of the interface. Each is made of four parts (see docs/UI.design.md):
//! - Rust, a `CQComponent`: what it takes, what it gives, how it is drawn. It knows nothing of where it appears.
//! - A note, its parameters: `coqui:kind` = `component`, `component` naming the `CQComponent`, and its own fields.
//! - Scheme in that note, for what is interactive or reads other notes.
//! - `locations`, last: the places it appears, each an address such as `sidebar.notes.pinned`. Each place is an
//!   instance of its own; what the note says is shared by all of them.

use rusqlite::{params, Connection};

use crate::node::Node;

pub const KIND_FIELD: &str = "coqui:kind";
/// The places a note appears, as addresses. A thumbnail says where it previews (`chat editor`) the same way.
pub const LOCATIONS_FIELD: &str = "locations";

/// The text values of a note's field, in order.
pub fn field_texts(conn: &Connection, id: &str, field: &str) -> Vec<String> {
    let Ok(mut stmt) = conn.prepare("SELECT value_text FROM note_field WHERE note_id = ?1 AND name = ?2 AND value_type = 'text' ORDER BY ord")
    else {
        return Vec::new();
    };
    stmt.query_map(params![id, field], |r| r.get::<_, String>(0)).map(|rows| rows.flatten().collect()).unwrap_or_default()
}

/// Whether `s` is an address: names of lowercase letters, digits and `-`, joined by `.`. So each is a Scheme symbol too.
pub fn address_ok(s: &str) -> bool {
    !s.is_empty() && s.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
}

/// The addresses a `locations` field lists: words separated by spaces, or the same written as Scheme, `'(chat editor)`.
pub fn parse_locations(text: &str) -> Result<Vec<String>, String> {
    let t = text.trim();
    let t = t.strip_prefix('\'').unwrap_or(t).trim();
    let t = t.strip_prefix('(').and_then(|t| t.strip_suffix(')')).unwrap_or(t);
    let words: Vec<String> = t.split_whitespace().map(str::to_string).collect();
    match words.iter().find(|w| !address_ok(w)) {
        Some(bad) => Err(format!("`{bad}` is not a location: one is lowercase letters, digits and `-`, joined by `.`, like sidebar.notes.pinned")),
        None => Ok(words),
    }
}

/// The places a note appears, from all its `locations` values.
pub fn locations_of(conn: &Connection, id: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for text in field_texts(conn, id, LOCATIONS_FIELD) {
        out.extend(parse_locations(&text)?);
    }
    Ok(out)
}

pub const KIND: &str = "component";
/// Which `CQComponent` a note is the parameters of.
pub const COMPONENT_FIELD: &str = "component";
/// Fields every component note may have, whatever its component takes.
const ALWAYS: &[&str] = &[KIND_FIELD, COMPONENT_FIELD, LOCATIONS_FIELD, "label"];
/// How deep components may hold one another, so a note that holds itself stops.
const MOST_DEPTH: usize = 12;

mod calendar;
mod chromium;
mod panels;
mod repl;
mod sidebar;

/// A piece of the interface, in Rust: what it reads, and how it is drawn. It knows nothing of where it appears: it is
/// given its note and the place it is drawn in, and what it draws says what the user can do with `data-*` attributes.
pub trait CQComponent: Sync {
    /// What a note calls it, in its `component` field.
    fn name(&self) -> &'static str;
    /// The fields of its note it reads: its parameters. Any other is a mistake, shown in its place.
    fn params(&self) -> &'static [&'static str];
    fn draw(&self, cx: &Cx) -> Result<Node, String>;
}

/// Every component there is. Adding one is a line here.
static COMPONENTS: &[&dyn CQComponent] = &[&sidebar::Rail, &sidebar::NoteSections, &sidebar::NoteList, &sidebar::Files, &calendar::CalendarTabs, &calendar::CalendarList, &calendar::CalendarView, &chromium::ChromiumPanel, &repl::ReplPanel, &panels::ChatsPanel, &panels::ChatSettings, &panels::LibraryPanel];

/// A component note as the app reads it.
pub struct ComponentNote {
    pub id: String,
    pub title: String,
    pub content: String,
    /// Its text fields, in order.
    pub fields: Vec<(String, String)>,
    pub locations: Result<Vec<String>, String>,
}

impl ComponentNote {
    fn param(&self, name: &str) -> Option<&str> {
        self.fields.iter().find(|(k, _)| k == name).map(|(_, v)| v.trim()).filter(|v| !v.is_empty())
    }
    fn is_at(&self, location: &str) -> bool {
        self.locations.as_ref().is_ok_and(|l| l.iter().any(|x| x == location))
    }
}

/// Every component note in the vault.
fn component_notes(conn: &Connection) -> Result<Vec<ComponentNote>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT n.id, n.title, n.content FROM notes n
             JOIN note_field k ON k.note_id = n.id AND k.name = ?1 AND k.value_type = 'text' AND trim(k.value_text) = ?2
             ORDER BY n.title, n.id",
        )
        .map_err(|e| e.to_string())?;
    let rows: Vec<(String, String, String)> =
        stmt.query_map(params![KIND_FIELD, KIND], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(|e| e.to_string())?.flatten().collect();
    let mut fields = conn
        .prepare("SELECT name, COALESCE(value_text, CASE WHEN value_bool = 1 THEN 'true' ELSE 'false' END) FROM note_field WHERE note_id = ?1 AND value_type IN ('text', 'boolean') ORDER BY ord")
        .map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(rows.len());
    for (id, title, content) in rows {
        let f: Vec<(String, String)> = fields.query_map([&id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?.flatten().collect();
        let locations = locations_of(conn, &id);
        out.push(ComponentNote { id, title, content, fields: f, locations });
    }
    Ok(out)
}

/// What one drawing of the interface reads: the vault, the component notes, and every note's name and icon.
pub struct Scene<'a> {
    pub conn: &'a Connection,
    pub safe_mode: bool,
    pub notes: Vec<ComponentNote>,
    pub refs: Vec<crate::note::NoteRef>,
    /// The notes a list has shown so far, for a place that lists the rest.
    pub placed: std::cell::RefCell<std::collections::HashSet<String>>,
    /// Today, and the date the calendar is looking at (today until the page says otherwise).
    pub today: jiff::civil::Date,
    pub focus: jiff::civil::Date,
    /// The note on the page, for a component that is about it.
    pub about: Option<String>,
    /// The place being drawn, and what the scripts of the notes at and under it gave, by note id. They are run
    /// together, on one engine, the first time one is asked for.
    root: std::cell::RefCell<String>,
    given: std::cell::RefCell<Option<std::collections::HashMap<String, Result<crate::script::Given, String>>>>,
}

impl<'a> Scene<'a> {
    pub fn new(conn: &'a Connection, safe_mode: bool) -> Result<Self, String> {
        let today = jiff::Zoned::now().date();
        Ok(Scene {
            today,
            focus: today,
            about: None,
            conn,
            safe_mode,
            notes: component_notes(conn)?,
            refs: crate::note::list_notes_in(conn)?,
            placed: Default::default(),
            root: Default::default(),
            given: Default::default(),
        })
    }

    /// The calendar looks at `focus`, a date such as `2026-03-15`; one that is not a date leaves it on today.
    pub fn about(mut self, note: Option<String>) -> Self {
        self.about = note;
        self
    }

    pub fn focused(mut self, focus: Option<&str>) -> Self {
        if let Some(d) = focus.and_then(|f| f.trim().parse::<jiff::civil::Date>().ok()) {
            self.focus = d;
        }
        self
    }

    /// What the script of `note` gives. The first time, the scripts of every note drawn at or under the place being
    /// drawn are run together.
    fn given(&self, note: &ComponentNote) -> Result<crate::script::Given, String> {
        let vault = crate::note::ConnVault::new(self.conn);
        let mut given = self.given.borrow_mut();
        let all = given.get_or_insert_with(|| {
            let root = self.root.borrow();
            let below = format!("{root}.");
            let drawn = |n: &ComponentNote| {
                n.locations.iter().flatten().any(|l| (*l == *root || l.starts_with(&below)) && self.note_at(l).ok().flatten().is_some_and(|at| at.id == n.id))
            };
            let scripts: Vec<(String, String)> =
                self.notes.iter().filter(|n| !n.content.trim().is_empty() && drawn(n)).map(|n| (n.id.clone(), n.content.clone())).collect();
            let results = crate::script::eval_components(&scripts, &vault);
            scripts.into_iter().map(|(id, _)| id).zip(results).collect()
        });
        // a note drawn at two places has run once; the second place runs it again
        all.remove(&note.id).unwrap_or_else(|| crate::script::eval_component(&note.content, &vault, Some(&note.id)))
    }

    /// The note at `location`: the user's own, else the app's. Two of the user's is a mistake that says so.
    fn note_at(&self, location: &str) -> Result<Option<&ComponentNote>, String> {
        let (own, app): (Vec<&ComponentNote>, Vec<&ComponentNote>) =
            self.notes.iter().filter(|n| n.is_at(location)).partition(|n| !crate::note::is_builtin_id(&n.id));
        if own.len() > 1 {
            let titles: Vec<String> = own.iter().map(|n| format!("\"{}\"", n.title)).collect();
            return Err(format!("{} are all at {location}: keep one", titles.join(" and ")));
        }
        Ok(own.into_iter().next().or_else(|| app.into_iter().next()))
    }

    /// The places one level under `location` that a note fills, ordered as `order` names them, then by name.
    fn under(&self, location: &str, order: Option<&str>) -> Vec<String> {
        let prefix = format!("{location}.");
        let mut found: Vec<String> = self
            .notes
            .iter()
            .flat_map(|n| n.locations.iter().flatten())
            .filter_map(|l| l.strip_prefix(&prefix).filter(|rest| !rest.contains('.')).map(|_| l.clone()))
            .collect();
        found.sort();
        found.dedup();
        let named: Vec<&str> = order.map(|o| o.split_whitespace().collect()).unwrap_or_default();
        let rank = |l: &String| {
            let last = &l[prefix.len()..];
            named.iter().position(|n| *n == last).unwrap_or(named.len())
        };
        found.sort_by(|a, b| rank(a).cmp(&rank(b)).then(a.cmp(b)));
        found
    }

    /// The component at `location`, drawn; what went wrong is drawn in its place.
    pub fn draw(&self, location: &str) -> Node {
        *self.root.borrow_mut() = location.to_string();
        *self.given.borrow_mut() = None;
        self.draw_at(location, 0).unwrap_or_else(|e| mistake(&e))
    }

    fn draw_at(&self, location: &str, depth: usize) -> Result<Node, String> {
        if depth > MOST_DEPTH {
            return Err(format!("{location} is drawn inside itself"));
        }
        if !address_ok(location) {
            return Err(format!("`{location}` is not a location"));
        }
        let note = self.note_at(location)?.ok_or_else(|| format!("no component is at {location}"))?;
        let name = note.param(COMPONENT_FIELD).ok_or_else(|| format!("\"{}\" names no component in its `{COMPONENT_FIELD}` field", note.title))?;
        let component = COMPONENTS.iter().find(|c| c.name() == name).ok_or_else(|| format!("\"{}\": there is no component called `{name}`", note.title))?;
        let cx = Cx { scene: self, location, note, depth };
        let mut node = component.draw(&cx)?;
        if let Some((field, _)) = note.fields.iter().find(|(k, _)| !ALWAYS.contains(&k.as_str()) && !k.starts_with("coqui:") && !component.params().contains(&k.as_str())) {
            let takes = component.params().join(", ");
            node = Node::Fragment(vec![mistake(&format!("\"{}\": {name} does not take `{field}`; it takes {takes}", note.title)), node]);
        }
        Ok(node)
    }
}

/// What a component is given when it is drawn.
pub struct Cx<'a> {
    pub scene: &'a Scene<'a>,
    /// Where it is drawn: its instance. What the user changes there is kept by this.
    pub location: &'a str,
    pub note: &'a ComponentNote,
    depth: usize,
}

impl Cx<'_> {
    /// The date the calendar is looking at.
    pub fn focus(&self) -> jiff::civil::Date {
        self.scene.focus
    }
    /// Today.
    pub fn today(&self) -> jiff::civil::Date {
        self.scene.today
    }
    /// The time zone days are cut in.
    pub fn tz(&self) -> jiff::tz::TimeZone {
        jiff::tz::TimeZone::system()
    }
    /// A parameter, from its note.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.note.param(name)
    }
    /// The places one level under this one, in this note's `order`.
    pub fn parts(&self) -> Vec<String> {
        self.scene.under(self.location, self.param("order"))
    }
    /// The places beside this one, under the same place, in this note's `order`.
    pub fn siblings(&self) -> Vec<String> {
        let parent = self.location.rsplit_once('.').map_or("", |(p, _)| p);
        self.scene.under(parent, self.param("order")).into_iter().filter(|l| l != self.location).collect()
    }
    /// The note at another place, if there is one.
    pub fn note_at(&self, location: &str) -> Option<&ComponentNote> {
        self.scene.note_at(location).ok().flatten()
    }
    /// Another place, drawn here; what went wrong there is drawn in its place.
    pub fn draw(&self, location: &str) -> Node {
        self.scene.draw_at(location, self.depth + 1).unwrap_or_else(|e| mistake(&e))
    }
    /// The note's text run as Scheme: the notes it finds, or what it shows. Nothing runs in safe mode.
    pub fn eval(&self) -> Result<crate::script::Given, String> {
        if self.scene.safe_mode {
            return Err("scripts are off in safe mode".into());
        }
        self.scene.given(self.note).map_err(|e| {
            let e = e.trim().strip_prefix("Error:").map(str::trim).unwrap_or(e.trim()).to_string();
            e.strip_prefix("Generic:").map(str::trim).unwrap_or(&e).to_string()
        })
    }
}

/// What went wrong, where the component would be.
pub fn mistake(msg: &str) -> Node {
    Node::el_attrs("p", vec![("class", "component-error".to_string())], vec![Node::text(msg)])
}

/// The component at a place, as a page. Drawn off the main thread: its scripts may take a while, and the window must
/// not wait on them.
#[tauri::command]
pub async fn draw_component(state: tauri::State<'_, crate::vault::AppState>, location: String, focus: Option<String>, note: Option<String>) -> Result<String, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = session.lock().unwrap();
        let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
        let scene = Scene::new(&session.conn, session.safe_mode)?.focused(focus.as_deref()).about(note);
        Ok(crate::node::to_html(&scene.draw(&location)))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::{write_note, FieldIn, NoteIn};

    fn put(conn: &Connection, id: &str, content: &str, fields: &[(&str, &str)], tags: &[&str]) {
        let note = NoteIn {
            id: id.into(),
            title: id.into(),
            content: content.into(),
            content_type: crate::content_type::SCHEME.into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            fields: fields.iter().map(|(n, t)| FieldIn { name: (*n).into(), text: (*t).into() }).collect(),
        };
        write_note(conn, &note).unwrap();
    }

    fn drawn(conn: &Connection, safe_mode: bool, location: &str) -> String {
        crate::node::to_html(&Scene::new(conn, safe_mode).unwrap().draw(location))
    }

    fn list(locations: &str) -> Vec<(&'static str, String)> {
        vec![(KIND_FIELD, KIND.into()), (COMPONENT_FIELD, "note-list".into()), (LOCATIONS_FIELD, locations.into())]
    }

    fn at(html: &str, needle: &str) -> usize {
        html.find(needle).unwrap_or_else(|| panic!("{needle} is not in {html}"))
    }

    #[test]
    fn the_shipped_sidebar_is_drawn_from_its_notes() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        put(&conn, "Vegeta", "", &[], &["pinned"]);
        put(&conn, "Loose", "", &[], &[]);

        // the rail: an icon for each panel beside it, in its order, and the fold
        let rail = drawn(&conn, false, "sidebar.collapsed");
        assert!(at(&rail, r#"data-panel="sidebar.notes""#) < at(&rail, r#"data-panel="sidebar.files""#), "{rail}");
        assert!(rail.contains(r#"data-panel="sidebar.repl""#) && rail.contains("ph-terminal"), "{rail}");
        assert!(at(&rail, r#"data-panel="sidebar.notes""#) < at(&rail, r#"data-panel="sidebar.chats""#) && at(&rail, r#"data-panel="sidebar.chats""#) < at(&rail, r#"data-panel="sidebar.library""#) && at(&rail, r#"data-panel="sidebar.library""#) < at(&rail, r#"data-panel="sidebar.files""#), "{rail}");
        assert!(rail.contains("ph-notebook") && rail.contains("ph-folder") && rail.contains("data-fold"), "{rail}");

        // the Notes panel: what no list shows first, then the lists in its order, a list inside a list
        let notes = drawn(&conn, false, "sidebar.notes");
        assert!(at(&notes, ">Loose</a>") < at(&notes, r#"data-location="sidebar.notes.pinned""#), "{notes}");
        // No system notes (thumbnails, templates, themes, components) leak into loose notes
        let order = ["pinned", "journal", "calendars", "media", "system"];
        let places: Vec<usize> = order.iter().map(|o| at(&notes, &format!(r#"data-location="sidebar.notes.{o}""#))).collect();
        assert!(places.windows(2).all(|w| w[0] < w[1]), "{notes}");
        let loose = &notes[..places[0]];
        assert!(!loose.contains("Thumbnail</a>"), "thumbnails must not leak into loose notes: {loose}");
        assert!(!loose.contains("Template</a>"), "templates must not leak into loose notes: {loose}");
        // Templates must not pollute the content groups
        assert!(!notes[places[0]..places[3]].contains("Template</a>"), "templates must not appear in content groups: {notes}");
        // System starts collapsed by default and holds its subgroups
        assert!(notes.contains(r#"data-location="sidebar.notes.system" data-default-open="false"><summary>"#), "System must start collapsed: {notes}");
        for sub in ["templates", "themes", "fonts", "components", "thumbnails"] {
            assert!(at(&notes, &format!(r#"data-location="sidebar.notes.system.{sub}""#)) > places[4], "{notes}");
        }
        let pinned = &notes[places[0]..places[1]];
        assert!(pinned.contains(">Vegeta</a>") && !notes[..places[0]].contains(">Vegeta</a>"), "a listed note is not among the rest: {notes}");
        assert!(notes[places[4]..].contains(">Settings</a>"), "{notes}");
        assert!(!notes.contains("sidebar.notes.chats") && !notes.contains("sidebar.notes.references"), "chats and references have panels of their own: {notes}");

        // the Files panel is where the file browser goes
        assert!(drawn(&conn, false, "sidebar.files").contains(r#"data-mount="files""#));
        // a place nothing fills says so
        assert!(drawn(&conn, false, "sidebar.nowhere").contains("no component is at sidebar.nowhere"));
    }

    #[test]
    fn notes_place_lists_and_a_list_can_be_anywhere_and_more_than_once() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        put(&conn, "Book", "", &[], &["reading"]);

        // a new list appears without any list naming it, after the named ones
        let mut f = list("sidebar.notes.reading");
        f.push(("label", "Reading".into()));
        put(&conn, "reading-list", r#"(note-query :tag "reading")"#, &f.iter().map(|(a, b)| (*a, b.as_str())).collect::<Vec<_>>(), &[]);
        let notes = drawn(&conn, false, "sidebar.notes");
        let reading = at(&notes, r#"data-location="sidebar.notes.reading""#);
        assert!(reading > at(&notes, r#"data-location="sidebar.notes.system""#), "{notes}");
        assert!(notes[reading..].contains("Reading</summary>") && notes[reading..].contains(">Book</a>"), "{notes}");

        // the user's own note comes before the app's at a place; two of theirs is a mistake that says so
        let f = list("sidebar.notes.pinned");
        put(&conn, "my-pinned", r#"(note-query :tag "reading")"#, &f.iter().map(|(a, b)| (*a, b.as_str())).collect::<Vec<_>>(), &[]);
        let pinned = drawn(&conn, false, "sidebar.notes.pinned");
        assert!(pinned.contains(">Book</a>") && pinned.contains("my-pinned</summary>"), "{pinned}");
        put(&conn, "other-pinned", "", &f.iter().map(|(a, b)| (*a, b.as_str())).collect::<Vec<_>>(), &[]);
        assert!(drawn(&conn, false, "sidebar.notes.pinned").contains("keep one"));

        // one note at two places is two instances, each drawn where it is
        let f = list("sidebar.notes.footer sidebar.files.footer");
        put(&conn, "footer", r#"(p "made with coqui")"#, &f.iter().map(|(a, b)| (*a, b.as_str())).collect::<Vec<_>>(), &[]);
        for place in ["sidebar.notes.footer", "sidebar.files.footer"] {
            let html = drawn(&conn, false, place);
            assert!(html.contains(&format!(r#"data-location="{place}""#)) && html.contains("<p>made with coqui</p>"), "{html}");
        }

        // a field the component does not take is said, beside what it draws
        let mut f = list("sidebar.notes.odd");
        f.push(("colour", "red".into()));
        put(&conn, "odd", "", &f.iter().map(|(a, b)| (*a, b.as_str())).collect::<Vec<_>>(), &[]);
        let odd = drawn(&conn, false, "sidebar.notes.odd");
        assert!(odd.contains("note-list does not take `colour`") && odd.contains("sidebar-group"), "{odd}");

        // a component that is not one, and safe mode, say so
        put(&conn, "nothing", "", &[(KIND_FIELD, KIND), (COMPONENT_FIELD, "carousel"), (LOCATIONS_FIELD, "sidebar.notes.carousel")], &[]);
        assert!(drawn(&conn, false, "sidebar.notes.carousel").contains("no component called `carousel`"));
        assert!(drawn(&conn, true, "sidebar.notes.reading").contains("scripts are off in safe mode"));
    }

    #[test]
    fn a_location_is_an_address_and_a_list_of_them_is_words_or_scheme() {
        for ok in ["chat", "sidebar.notes", "sidebar.notes.new-york", "a1.b-2"] {
            assert!(address_ok(ok), "{ok}");
        }
        for bad in ["", "New York", "sidebar..notes", ".x", "x.", "Sidebar", "a_b", "a/b"] {
            assert!(!address_ok(bad), "{bad}");
        }
        assert_eq!(parse_locations("chat editor").unwrap(), ["chat", "editor"]);
        assert_eq!(parse_locations("'(sidebar.notes.footer sidebar.files.footer)").unwrap(), ["sidebar.notes.footer", "sidebar.files.footer"]);
        assert_eq!(parse_locations("  ").unwrap(), Vec::<String>::new());
        assert!(parse_locations("sidebar.notes.New York").unwrap_err().contains("`sidebar.notes.New`"));
    }
}

//! Components: the pieces of the interface the app draws as pages, each a `CQComponent` in Rust. `PLACES` says which is
//! at each place, such as `sidebar.files`, and what it is given there. The rail, the Notes panel and Settings are the page's
//! own (ui/sidebar.js); what is here is everything else the sidebar shows, and the calendar's main page.

use rusqlite::Connection;

use crate::node::Node;

/// Whether `s` is an address: names of lowercase letters, digits and `-`, joined by `.`.
pub fn address_ok(s: &str) -> bool {
    !s.is_empty() && s.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
}

/// How deep components may hold one another.
const MOST_DEPTH: usize = 12;

mod calendar;
mod chromium;
mod panels;
mod repl;
mod sidebar;

/// A piece of the interface, in Rust: what it reads, and how it is drawn. It is given the place it is drawn in and what
/// `PLACES` says for it there, and what it draws says what the user can do with `data-*` attributes.
pub trait CQComponent: Sync {
    /// What `PLACES` calls it.
    fn name(&self) -> &'static str;
    fn draw(&self, cx: &Cx) -> Result<Node, String>;
}

/// Every component there is.
static COMPONENTS: &[&dyn CQComponent] = &[&sidebar::Files, &calendar::CalendarTabs, &calendar::CalendarList, &calendar::CalendarView, &chromium::ChromiumPanel, &repl::ReplPanel, &panels::ChatsPanel, &panels::ChatSettings, &panels::LibraryPanel];

/// What is at a place: the component, what it is called, and what it is given.
pub struct Place {
    pub location: &'static str,
    pub component: &'static str,
    pub label: &'static str,
    pub params: &'static [(&'static str, &'static str)],
}

impl Place {
    pub fn param(&self, name: &str) -> Option<&'static str> {
        self.params.iter().find(|(k, _)| *k == name).map(|(_, v)| *v)
    }
}

/// Every place the app draws, and what is there. A place under another (`sidebar.calendar.month`) is drawn inside it.
pub static PLACES: &[Place] = &[
    Place { location: "sidebar.files", component: "files", label: "Files", params: &[] },
    Place { location: "sidebar.chats", component: "chats-panel", label: "Chats", params: &[] },
    Place { location: "sidebar.chats.settings", component: "chat-settings", label: "Chat Settings", params: &[] },
    Place { location: "sidebar.library", component: "library-panel", label: "Library", params: &[] },
    Place { location: "sidebar.repl", component: "repl-panel", label: "REPL", params: &[] },
    Place { location: "sidebar.chromium", component: "chromium-panel", label: "Browser", params: &[] },
    Place { location: "sidebar.calendar", component: "calendar-tabs", label: "Calendar", params: &[("order", "month week day")] },
    Place { location: "sidebar.calendar.month", component: "calendar-list", label: "Month", params: &[("unit", "month")] },
    Place { location: "sidebar.calendar.week", component: "calendar-list", label: "Week", params: &[("unit", "week")] },
    Place { location: "sidebar.calendar.day", component: "calendar-list", label: "Day", params: &[("unit", "day")] },
    Place { location: "main.calendar.month", component: "calendar-view", label: "Month View", params: &[("unit", "month")] },
    Place { location: "main.calendar.week", component: "calendar-view", label: "Week View", params: &[("unit", "week")] },
    Place { location: "main.calendar.day", component: "calendar-view", label: "Day View", params: &[("unit", "day")] },
];

/// What one drawing of the interface reads: the vault, and every note's name and icon.
pub struct Scene<'a> {
    pub conn: &'a Connection,
    pub safe_mode: bool,
    pub refs: Vec<crate::note::NoteRef>,
    /// Today, and the date the calendar is looking at (today until the page says otherwise).
    pub today: jiff::civil::Date,
    pub focus: jiff::civil::Date,
    /// The note on the page, for a component that is about it.
    pub about: Option<String>,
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
            refs: crate::note::list_notes_in(conn)?,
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

    /// What is at `location`.
    fn note_at(&self, location: &str) -> Option<&'static Place> {
        PLACES.iter().find(|p| p.location == location)
    }

    /// The places one level under `location`, ordered as `order` names them, then by name.
    fn under(&self, location: &str, order: Option<&str>) -> Vec<String> {
        let prefix = format!("{location}.");
        let mut found: Vec<String> =
            PLACES.iter().filter_map(|p| p.location.strip_prefix(&prefix).filter(|rest| !rest.contains('.')).map(|_| p.location.to_string())).collect();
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
        self.draw_at(location, 0).unwrap_or_else(|e| mistake(&e))
    }

    fn draw_at(&self, location: &str, depth: usize) -> Result<Node, String> {
        if depth > MOST_DEPTH {
            return Err(format!("{location} is drawn inside itself"));
        }
        if !address_ok(location) {
            return Err(format!("`{location}` is not a location"));
        }
        let note = self.note_at(location).ok_or_else(|| format!("nothing is at {location}"))?;
        let component = COMPONENTS.iter().find(|c| c.name() == note.component).ok_or_else(|| format!("there is no component called `{}`", note.component))?;
        let cx = Cx { scene: self, location, note, depth };
        let node = component.draw(&cx)?;
        Ok(node)
    }
}

/// What a component is given when it is drawn.
pub struct Cx<'a> {
    pub scene: &'a Scene<'a>,
    /// Where it is drawn: its instance. What the user changes there is kept by this.
    pub location: &'a str,
    pub note: &'static Place,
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
    /// What it is given here (see `PLACES`).
    pub fn param(&self, name: &str) -> Option<&str> {
        self.note.param(name)
    }
    /// The places one level under this one, in its `order`.
    pub fn parts(&self) -> Vec<String> {
        self.scene.under(self.location, self.param("order"))
    }
    /// What is at another place, if anything.
    pub fn note_at(&self, location: &str) -> Option<&'static Place> {
        self.scene.note_at(location)
    }
    /// Another place, drawn here; what went wrong there is drawn in its place.
    pub fn draw(&self, location: &str) -> Node {
        self.scene.draw_at(location, self.depth + 1).unwrap_or_else(|e| mistake(&e))
    }
}

/// What went wrong, where the component would be.
pub fn mistake(msg: &str) -> Node {
    Node::el_attrs("p", vec![("class", "component-error".to_string())], vec![Node::text(msg)])
}

/// The component at a place, as a page. Drawn off the main thread, so the window never waits on the vault.
#[tauri::command]
pub async fn draw_component(state: tauri::State<'_, crate::vault::AppState>, location: String, focus: Option<String>, note: Option<String>) -> Result<String, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = crate::vault::hold(&session);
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

    fn drawn(conn: &Connection, location: &str) -> String {
        crate::node::to_html(&Scene::new(conn, false).unwrap().draw(location))
    }

    #[test]
    fn every_place_is_an_address_with_a_component_and_draws_with_no_notes() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        for p in PLACES {
            assert!(address_ok(p.location), "{}", p.location);
            assert!(COMPONENTS.iter().any(|c| c.name() == p.component), "{}", p.component);
            let html = drawn(&conn, p.location);
            assert!(!html.contains("component-error"), "{}: {html}", p.location);
        }
        assert!(drawn(&conn, "sidebar.files").contains(r#"data-mount="files""#));
        for place in ["sidebar.notes", "sidebar.settings", "sidebar.nowhere"] {
            assert!(drawn(&conn, place).contains(&format!("nothing is at {place}")), "{place}");
        }
    }

    #[test]
    fn a_location_is_an_address() {
        for ok in ["chat", "sidebar.notes", "sidebar.notes.new-york", "a1.b-2"] {
            assert!(address_ok(ok), "{ok}");
        }
        for bad in ["", "New York", "sidebar..notes", ".x", "x.", "Sidebar", "a_b", "a/b"] {
            assert!(!address_ok(bad), "{bad}");
        }
    }
}

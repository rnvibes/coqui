//! The journal: a note for each day, `YYYY/MM/DD`, tagged `Journal`, with an `<interstitial-log/>` in it. What
//! happened at a time of the day is a field of the note named for the time (`09:31`), and its text is markup, so a
//! checklist in it keeps its state in the text. Logging an entry adds to the field of the current minute (the clock is
//! read here, never by the page), and ticking a box in an entry changes that field's text.
//!
//! A day's note is made when it is first opened with `:journal`, but it is only the prefab until something is written in
//! it: the window does not save an untouched one, so looking at a day leaves no note behind.

use jiff::civil::{Date, Time};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

use crate::note::{load_note, write_note_refreshing, FieldIn, NoteIn, NoteOut};

/// The tag every journal note has.
pub const TAG: &str = "Journal";

/// The title of the note for a day.
pub fn title_of(date: Date) -> String {
    format!("{:04}/{:02}/{:02}", date.year(), date.month(), date.day())
}

/// What a new day's note holds: its date, and the log.
pub fn prefab_content(date: Date) -> String {
    format!("# {}\n\n<interstitial-log date=\"{date}\"/>\n", date.strftime("%B %-d %Y"))
}

/// The template a day's note is made from. If it is gone or damaged the built-in prefab is used.
pub const TEMPLATE: &str = "@:/template/journal";

/// The note a day starts as: the journal template, filled, or the built-in prefab. The title is `:journal`'s, never the
/// template's, since the day's note is found by it.
fn prefab(conn: &Connection, date: Date, title: String) -> NoteOut {
    let vars: crate::template::Vars = [
        ("date", date.to_string()),
        ("yyyy", format!("{:04}", date.year())),
        ("mm", format!("{:02}", date.month())),
        ("dd", format!("{:02}", date.day())),
        ("heading", date.strftime("%B %-d %Y").to_string()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    if let Some(n) = crate::template::prefab_in(conn, TEMPLATE, &title, &vars).filter(|n| n.content.contains("<interstitial-log")) {
        return NoteOut {
            id: n.id,
            title,
            content: n.content,
            content_type: n.content_type,
            media: false,
            tags: n.tags,
            fields: n.fields.into_iter().map(|f| crate::note::FieldOut::new(f.name, f.text)).collect(),
            revision: 0,
            lock: None,
            keyring: None,
        };
    }
    NoteOut {
        id: uuid::Uuid::new_v4().to_string(),
        title,
        content: prefab_content(date),
        content_type: crate::content_type::NOTE.to_string(),
        media: false,
        tags: vec![TAG.to_string()],
        fields: vec![crate::note::FieldOut::new("icon".to_string(), "icon:notebook".to_string())],
        revision: 0,
            lock: None,
            keyring: None,
    }
}

/// A day's note, and whether it is in the vault yet.
#[derive(Debug, Serialize)]
pub struct Opened {
    pub note: NoteOut,
    /// False for the prefab of a day that has no note: the window keeps it unsaved until something is written.
    pub saved: bool,
}

/// The note for `date` (written `YYYY-MM-DD`; today when none is given): the one in the vault, or the prefab.
pub fn open_in(conn: &Connection, date: Option<&str>, today: Date) -> Result<Opened, String> {
    let date = match date.map(str::trim).filter(|d| !d.is_empty()) {
        Some(text) => {
            let parsed = if text.len() == 10 { text.parse::<Date>().ok() } else { None };
            parsed.ok_or_else(|| format!("`{text}` is not a date: write it as YYYY-MM-DD"))?
        }
        None => today,
    };
    let title = title_of(date);
    let id: Option<String> = conn.query_row("SELECT id FROM notes WHERE title = ?1", [&title], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
    match id {
        Some(id) => Ok(Opened { note: load_note(conn, &id)?.ok_or_else(|| "that note is gone".to_string())?, saved: true }),
        None => Ok(Opened { note: prefab(conn, date, title), saved: false }),
    }
}

/// Whether a line of text starts a list item (`*` and `+` marks, then a space).
fn is_item(line: &str) -> bool {
    let t = line.trim_start();
    let marks = t.chars().take_while(|c| matches!(c, '*' | '+')).count();
    marks > 0 && t[marks..].starts_with([' ', '\t'])
}

/// Log `text` at `time`: it goes into the field named for the minute, after what is there (a blank line between, so it is
/// a paragraph of its own, but a list item after a list item goes on the same list).
pub fn log_in(conn: &Connection, note_id: &str, text: &str, time: Time) -> Result<NoteOut, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("write something to log".into());
    }
    let note = load_note(conn, note_id)?.ok_or_else(|| "that note is gone".to_string())?;
    let key = format!("{:02}:{:02}", time.hour(), time.minute());
    let mut fields: Vec<FieldIn> = note.fields.iter().map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect();
    match fields.iter_mut().find(|f| f.name == key) {
        Some(field) if !field.text.trim().is_empty() => {
            let joined = if is_item(field.text.trim_end().rsplit('\n').next().unwrap_or("")) && is_item(text) { "\n" } else { "\n\n" };
            field.text = format!("{}{joined}{text}", field.text.trim_end());
        }
        Some(field) => field.text = text.to_string(),
        None => fields.push(FieldIn { name: key, text: text.to_string() }),
    }
    save(conn, &note, fields)
}

/// Tick or untick the box at `at` in the text of the field `field`.
pub fn tick_in(conn: &Connection, note_id: &str, field: &str, at: usize, done: bool) -> Result<NoteOut, String> {
    let note = load_note(conn, note_id)?.ok_or_else(|| "that note is gone".to_string())?;
    let Some(entry) = note.fields.iter().find(|f| f.name == field) else {
        return Err("that field is gone".into());
    };
    let marks = crate::markup::parse_full(&entry.text).tasks;
    let Some(mark) = marks.iter().find(|m| m.at == at) else {
        return Err("that box is no longer there: the entry has changed since it was shown".into());
    };
    if mark.done == done {
        return Ok(note);
    }
    let mut text = entry.text.clone();
    text.replace_range(at..at + 3, if done { "[x]" } else { "[ ]" });
    let fields = note.fields.iter().map(|f| FieldIn { name: f.name.clone(), text: if f.name == field { text.clone() } else { f.text.clone() } }).collect();
    save(conn, &note, fields)
}

/// Write `text` as the entry `field` of a log, in place of `was`, the text the edit began with: an entry changed meanwhile is
/// left alone. An entry left empty is taken out of the log.
pub fn rewrite_in(conn: &Connection, note_id: &str, field: &str, was: &str, text: &str) -> Result<NoteOut, String> {
    if !crate::markup::is_time_key(field) {
        return Err(format!("`{field}` is not an entry of a log"));
    }
    let note = load_note(conn, note_id)?.ok_or_else(|| "that note is gone".to_string())?;
    let Some(entry) = note.fields.iter().find(|f| f.name == field) else {
        return Err("that entry is gone".into());
    };
    if entry.text != was {
        return Err("the entry has changed since you began to edit it: press Escape, and edit it again".into());
    }
    let text = text.trim();
    let fields = note
        .fields
        .iter()
        .filter(|f| f.name != field || !text.is_empty())
        .map(|f| FieldIn { name: f.name.clone(), text: if f.name == field { text.to_string() } else { f.text.clone() } })
        .collect();
    save(conn, &note, fields)
}

fn save(conn: &Connection, note: &NoteOut, fields: Vec<FieldIn>) -> Result<NoteOut, String> {
    write_note_refreshing(
        conn,
        &NoteIn { id: note.id.clone(), title: note.title.clone(), content: note.content.clone(), content_type: note.content_type.clone(), tags: note.tags.clone(), fields },
    )?;
    load_note(conn, &note.id)?.ok_or_else(|| "that note is gone".to_string())
}

/// `:journal` and `:journal 2026-11-13`.
#[tauri::command(async)]
pub fn journal(state: crate::session::VaultState, date: Option<String>) -> Result<Opened, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    open_in(&session.conn, date.as_deref(), jiff::Zoned::now().date())
}

/// Log `text` at `now`, refusing if the note's `<interstitial-log/>` is disabled (explicitly, by date, or > 24h after creation).
pub fn log_in_at(conn: &Connection, note_id: &str, text: &str, now: jiff::Zoned) -> Result<NoteOut, String> {
    let note = load_note(conn, note_id)?.ok_or_else(|| "that note is gone".to_string())?;
    let created: Option<jiff::Timestamp> = conn
        .query_row("SELECT created FROM notes WHERE id = ?1", [note_id], |r| r.get::<_, String>(0))
        .ok()
        .and_then(|s| s.parse().ok());
    let tree = crate::markup::parse_full(&note.content).tree;
    if !crate::markup::interstitial_log_accepts_input(&tree, &now, created) {
        return Err("this interstitial log is disabled".into());
    }
    log_in(conn, note_id, text, now.time())
}

/// The box of an `<interstitial-log/>`: the clock is read here, so the entry has the time it was made.
#[tauri::command(async)]
pub fn log_entry(state: crate::session::VaultState, note_id: String, text: String) -> Result<NoteOut, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    log_in_at(&session.conn, &note_id, &text, jiff::Zoned::now())
}

/// An entry of an `<interstitial-log/>` edited in its place.
#[tauri::command(async)]
pub fn set_log_entry(state: crate::session::VaultState, note_id: String, field: String, was: String, text: String) -> Result<NoteOut, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    rewrite_in(&session.conn, &note_id, &field, &was, &text)
}

/// A box ticked in an entry of an `<interstitial-log/>`.
#[tauri::command(async)]
pub fn set_field_task(state: crate::session::VaultState, note_id: String, field: String, at: usize, done: bool) -> Result<NoteOut, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    tick_in(&session.conn, &note_id, &field, at, done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{date, time};

    fn render(conn: &Connection, id: &str) -> String {
        let note = load_note(conn, id).unwrap().unwrap();
        crate::note::render_page(Some(conn), &note.content, &note.content_type, Some(id))
    }

    #[test]
    fn a_day_with_no_note_is_the_prefab_with_its_title_and_tag_and_is_not_saved() {
        let conn = crate::db::open_scratch().unwrap();
        let opened = open_in(&conn, None, date(2026, 11, 18)).unwrap();
        assert!(!opened.saved);
        assert_eq!(opened.note.title, "2026/11/18");
        assert_eq!(opened.note.tags, ["Journal"]);
        assert_eq!(opened.note.content, "# November 18 2026\n\n<interstitial-log date=\"2026-11-18\"/>\n");
        let count: i64 = conn.query_row("SELECT count(*) FROM notes", [], |r| r.get(0)).unwrap();
        assert_eq!(count, 0, "looking at a day makes nothing");
        // a day given by date
        assert_eq!(open_in(&conn, Some("2026-01-05"), date(2026, 11, 18)).unwrap().note.title, "2026/01/05");
        for bad in ["2026-13-01", "2026-1-5", "yesterday", "2026/11/18", "20261118"] {
            assert!(open_in(&conn, Some(bad), date(2026, 11, 18)).unwrap_err().contains("YYYY-MM-DD"), "{bad}");
        }
    }

    #[test]
    fn entries_go_into_the_field_of_the_minute_and_the_log_shows_them_in_order() {
        let conn = crate::db::open_scratch().unwrap();
        let mut note = open_in(&conn, None, date(2026, 11, 18)).unwrap().note;
        // the window saves the prefab when the first entry is made
        crate::note::write_note(&conn, &NoteIn { id: note.id.clone(), title: note.title.clone(), content: note.content.clone(), content_type: note.content_type.clone(), tags: note.tags.clone(), fields: vec![] }).unwrap();
        note = log_in(&conn, &note.id, "  stand-up  ", time(13, 46, 0, 0)).unwrap();
        note = log_in(&conn, &note.id, "slept in", time(9, 5, 30, 0)).unwrap();
        assert_eq!(note.fields.iter().map(|f| (f.name.as_str(), f.text.as_str())).collect::<Vec<_>>(), [("09:05", "slept in"), ("13:46", "stand-up")]);
        // the same minute: after what is there, as a paragraph of its own
        note = log_in(&conn, &note.id, "second thing", time(13, 46, 59, 0)).unwrap();
        assert_eq!(note.fields[1].text, "stand-up\n\nsecond thing");
        // list items go on the same list
        note = log_in(&conn, &note.id, "* [ ] one", time(19, 51, 0, 0)).unwrap();
        note = log_in(&conn, &note.id, "* [ ] two", time(19, 51, 1, 0)).unwrap();
        assert_eq!(note.fields[2].text, "* [ ] one\n* [ ] two");
        assert!(log_in(&conn, &note.id, "   ", time(1, 0, 0, 0)).unwrap_err().contains("something"));
        assert!(log_in(&conn, "gone", "x", time(1, 0, 0, 0)).unwrap_err().contains("gone"));

        // what the log looks like: times without a leading zero, in order, the entry as markup, the box under it
        let html = render(&conn, &note.id);
        let at = |s: &str| html.find(s).unwrap_or_else(|| panic!("{s} in {html}"));
        assert!(at(">9:05<") < at(">13:46<") && at(">13:46<") < at(">19:51<"), "{html}");
        assert!(html.contains("<table class=\"interstitial-log\">") && html.contains("<p>slept in</p>") && html.contains("<p>second thing</p>"), "{html}");
        // the day is a past one, so its prefab has no box (its entries are shown)
        assert!(!html.contains("data-log-note") && !html.contains("interstitial-now"), "{html}");
        // a checklist keeps its boxes, which belong to the field
        assert!(html.contains("data-task-field=\"19:51\"") && html.contains(&format!("data-task-note=\"{}\"", note.id)), "{html}");
        // the heading is ordinary text
        assert!(html.contains("<h1>November 18 2026</h1>"), "{html}");
    }

    #[test]
    fn the_box_is_shown_unless_the_log_is_disabled_or_is_for_another_day_and_disabled_false_overrides_the_day() {
        let conn = crate::db::open_scratch().unwrap();
        let today = jiff::Zoned::now().date().to_string();
        let shown = |content: &str| {
            crate::note::write_note(
                &conn,
                &NoteIn { id: "n".into(), title: "n".into(), content: content.into(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields: vec![FieldIn { name: "09:05".into(), text: "an entry".into() }] },
            )
            .unwrap();
            let html = render(&conn, "n");
            assert!(html.contains("an entry"), "the log is always shown: {content}: {html}");
            html.contains("data-log-note") && html.contains("interstitial-now")
        };
        for (content, box_shown) in [
            ("<interstitial-log/>".to_string(), true),
            ("<interstitial-log disabled/>".to_string(), false),
            ("<interstitial-log disabled=\"true\"/>".to_string(), false),
            ("<interstitial-log disabled=\"false\"/>".to_string(), true),
            (format!("<interstitial-log date=\"{today}\"/>"), true),
            ("<interstitial-log date=\"2000-01-01\"/>".to_string(), false),
            ("<interstitial-log date=\"2000-01-01\" disabled=\"false\"/>".to_string(), true),
            (format!("<interstitial-log date=\"{today}\" disabled/>"), false),
        ] {
            assert_eq!(shown(&content), box_shown, "{content}");
        }
        // a disabled log with nothing in it is nothing
        crate::note::write_note(&conn, &NoteIn { id: "e".into(), title: "e".into(), content: "<interstitial-log disabled/>".into(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields: vec![] }).unwrap();
        assert!(!render(&conn, "e").contains("interstitial-log"), "{}", render(&conn, "e"));
        // what is not a day, or not true or false, is an error that says so
        for (src, says) in [("<interstitial-log date=\"yesterday\"/>", "YYYY-MM-DD"), ("<interstitial-log date=\"2026-13-01\"/>", "YYYY-MM-DD"), ("<interstitial-log date/>", "not nothing"), ("<interstitial-log disabled=\"no\"/>", "\"true\" or \"false\"")] {
            let errors = crate::markup::parse_full(src).errors;
            assert!(errors.first().is_some_and(|e| e.msg.contains(says)), "{src}: {errors:?}");
        }
    }

    #[test]
    fn the_log_runs_from_the_start_of_the_day_or_from_the_end_by_sort_and_by_time_alone() {
        let conn = crate::db::open_scratch().unwrap();
        let fields = |names: &[&str]| names.iter().map(|n| FieldIn { name: n.to_string(), text: format!("at {n}") }).collect::<Vec<_>>();
        let make = |id: &str, content: &str| {
            crate::note::write_note(
                &conn,
                &NoteIn { id: id.into(), title: id.into(), content: content.into(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields: fields(&["13:46", "09:05", "19:51", "book.mood"]) },
            )
            .unwrap();
            let html = render(&conn, id);
            // the times in the page, in the order they are shown (the entry row has no time of its own)
            let marker = "class=\"interstitial-time\">";
            html.match_indices(marker).map(|(i, _)| html[i + marker.len()..].split('<').next().unwrap().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(make("a", "<interstitial-log/>"), ["9:05", "13:46", "19:51"], "ascending by default");
        assert_eq!(make("b", "<interstitial-log sort=\"ascending\"/>"), ["9:05", "13:46", "19:51"]);
        assert_eq!(make("c", "<interstitial-log sort=\"descending\"/>"), ["19:51", "13:46", "9:05"]);
        // the box stays at the top either way, and what is not a time is not in the log
        let html = render(&conn, "c");
        assert!(html.find("data-log-note").unwrap() < html.find(">19:51<").unwrap() && !html.contains("at book.mood"), "{html}");
        // another word is an error that says what is allowed, and the log is as it is by default
        let bad = crate::markup::parse_full("<interstitial-log sort=\"newest\"/>");
        assert!(bad.errors[0].msg.contains("\"ascending\" or \"descending\", not \"newest\""), "{:?}", bad.errors);
        assert!(crate::markup::parse_full("<interstitial-log sort/>").errors[0].msg.contains("not nothing"));
    }

    #[test]
    fn a_box_ticked_in_an_entry_changes_that_fields_text() {
        let conn = crate::db::open_scratch().unwrap();
        let note = open_in(&conn, None, date(2026, 11, 18)).unwrap().note;
        crate::note::write_note(&conn, &NoteIn { id: note.id.clone(), title: note.title.clone(), content: note.content.clone(), content_type: note.content_type.clone(), tags: note.tags.clone(), fields: vec![] }).unwrap();
        log_in(&conn, &note.id, "* [ ] a\n* [ ] b", time(8, 0, 0, 0)).unwrap();
        let text = load_note(&conn, &note.id).unwrap().unwrap().fields[0].text.clone();
        let second = text.find("[ ] b").unwrap();
        let ticked = tick_in(&conn, &note.id, "08:00", second, true).unwrap();
        assert_eq!(ticked.fields[0].text, "* [ ] a\n* [x] b");
        assert!(render(&conn, &note.id).contains("checked"), "the page shows it");
        assert_eq!(tick_in(&conn, &note.id, "08:00", second, false).unwrap().fields[0].text, "* [ ] a\n* [ ] b");
        assert!(tick_in(&conn, &note.id, "08:00", 1, true).unwrap_err().contains("no longer there"));
        assert!(tick_in(&conn, &note.id, "09:00", 0, true).unwrap_err().contains("gone"));
    }

    #[test]
    fn an_entry_is_edited_in_place_unless_it_changed_meanwhile_and_an_empty_one_is_taken_out() {
        let conn = crate::db::open_scratch().unwrap();
        let fields = vec![FieldIn { name: "08:00".into(), text: "one".into() }, FieldIn { name: "09:00".into(), text: "two".into() }, FieldIn { name: "mood".into(), text: "fine".into() }];
        crate::note::write_note(&conn, &NoteIn { id: "n".into(), title: "n".into(), content: "<interstitial-log/>".into(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields }).unwrap();
        assert!(render(&conn, "n").contains("data-log-entry=\"08:00\" data-log-entry-note=\"n\""), "{}", render(&conn, "n"));
        let texts = |n: &NoteOut| n.fields.iter().map(|f| format!("{}={}", f.name, f.text)).collect::<Vec<_>>();
        assert_eq!(texts(&rewrite_in(&conn, "n", "08:00", "one", " **uno** ").unwrap()), ["08:00=**uno**", "09:00=two", "mood=fine"]);
        assert!(rewrite_in(&conn, "n", "08:00", "one", "late").unwrap_err().contains("changed"));
        assert!(rewrite_in(&conn, "n", "10:00", "", "x").unwrap_err().contains("gone"));
        assert!(rewrite_in(&conn, "n", "mood", "fine", "x").unwrap_err().contains("not an entry"));
        assert_eq!(texts(&rewrite_in(&conn, "n", "09:00", "two", "  ").unwrap()), ["08:00=**uno**", "mood=fine"]);
    }

    #[test]
    fn a_day_in_the_vault_is_opened_as_it_is() {
        let conn = crate::db::open_scratch().unwrap();
        let note = open_in(&conn, Some("2026-11-18"), date(2026, 1, 1)).unwrap().note;
        crate::note::write_note(&conn, &NoteIn { id: note.id.clone(), title: note.title.clone(), content: "my own words".into(), content_type: note.content_type.clone(), tags: note.tags.clone(), fields: vec![] }).unwrap();
        let again = open_in(&conn, Some("2026-11-18"), date(2026, 1, 1)).unwrap();
        assert!(again.saved);
        assert_eq!((again.note.id, again.note.content), (note.id, "my own words".to_string()));
    }

    #[test]
    fn only_fields_named_like_a_time_are_in_the_log() {
        assert!(crate::markup::is_time_key("00:00") && crate::markup::is_time_key("23:59") && crate::markup::is_time_key("09:31"));
        for no in ["24:00", "12:60", "9:31", "12:3", "ab:cd", "1230", "12:30:00", ""] {
            assert!(!crate::markup::is_time_key(no), "{no}");
        }
    }

    #[test]
    fn interstitial_log_focus_and_24h_disable() {
        let conn = crate::db::open_scratch().unwrap();
        let make = |id: &str, content: &str| {
            crate::note::write_note(
                &conn,
                &NoteIn {
                    id: id.into(),
                    title: id.into(),
                    content: content.into(),
                    content_type: crate::content_type::NOTE.into(),
                    tags: vec![],
                    fields: vec![FieldIn { name: "09:05".into(), text: "an entry".into() }],
                },
            )
            .unwrap();
        };

        // focus="true" by default, focus="false" omits data-log-focus
        make("f_default", "<interstitial-log/>");
        assert!(render(&conn, "f_default").contains("data-log-focus=\"true\""));
        make("f_true", "<interstitial-log focus=\"true\"/>");
        assert!(render(&conn, "f_true").contains("data-log-focus=\"true\""));
        make("f_false", "<interstitial-log focus=\"false\"/>");
        let f_false = render(&conn, "f_false");
        assert!(f_false.contains("data-log-note") && !f_false.contains("data-log-focus"), "{f_false}");
        assert!(crate::markup::parse_full("<interstitial-log focus=\"no\"/>").errors[0].msg.contains("\"true\" or \"false\""));

        // > 24 hours since created disables the interstitial-log (presents only, refuses new fields), unless disabled="false"
        let old_ts = (jiff::Timestamp::now() - jiff::SignedDuration::from_hours(25)).to_string();
        make("old", "<interstitial-log/>");
        conn.execute("UPDATE notes SET created = ?1 WHERE id = 'old'", [&old_ts]).unwrap();
        let old_html = render(&conn, "old");
        assert!(old_html.contains("an entry") && !old_html.contains("data-log-note"), "{old_html}");
        assert!(log_in_at(&conn, "old", "late entry", jiff::Zoned::now()).unwrap_err().contains("disabled"));

        make("old_forced", "<interstitial-log disabled=\"false\"/>");
        conn.execute("UPDATE notes SET created = ?1 WHERE id = 'old_forced'", [&old_ts]).unwrap();
        assert!(render(&conn, "old_forced").contains("data-log-note"));
        assert!(log_in_at(&conn, "old_forced", "allowed entry", jiff::Zoned::now()).is_ok());

        // explicit disabled also refuses new fields
        make("explicit_disabled", "<interstitial-log disabled/>");
        assert!(log_in_at(&conn, "explicit_disabled", "nope", jiff::Zoned::now()).unwrap_err().contains("disabled"));
    }
}

//! The headlines: the latest of the feeds the user has put in News, listed under a note that has the field
//! `coqui:headlines` (`:news` makes one). A headline is not a note. The last set of each feed is kept in `app_data`,
//! written over by the next, and one the user keeps becomes a note of theirs.
//!
//! Showing News fetches, so what may be fetched is the user's to say, and only on the page: a feed is in News when it was
//! put there (`set_feed`), at the address it had then. The address is kept in `app_data`, which no script, chat or MCP
//! client can write, so a feed note one of them made or changed is not fetched until the user puts it in News again. The
//! fetching is `net`'s and the reading `feed::parse`'s, with all they refuse. A failure is kept here, not written on the
//! feed's note, so being offline changes no note.

use std::collections::HashSet;

use jiff::Timestamp;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::feed::{field_time, item_id, parse, text_of, text_value, title_of, title_taken};
use crate::net::Answer;
use crate::note::{load_note, no_vault, write_note_refreshing, FieldIn, NoteIn, NoteOut};

const NAMESPACE: &str = "news";
/// The field of a note the headlines are listed under.
pub const FIELD: &str = "coqui:headlines";
const TITLE: &str = "News";
const MOST: usize = 20;
/// A feed is asked again after this long, and one that failed after the shorter time.
const EVERY: i64 = 3600;
const AFTER_FAILURE: i64 = 60;
const AT_ONCE: usize = 8;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Line {
    title: String,
    link: Option<String>,
    published: Option<String>,
    guid: String,
}

/// A feed in News: the address the user agreed to, and what it last said.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Feed {
    url: String,
    title: String,
    /// When it was last asked, in seconds; 0 for never.
    asked: i64,
    etag: Option<String>,
    modified: Option<String>,
    error: Option<String>,
    lines: Vec<Line>,
}

/// One line of the list. `id` is that of the note it is, or would be, kept as.
#[derive(Debug, Serialize, PartialEq)]
pub struct Headline {
    pub id: String,
    pub title: String,
    pub link: Option<String>,
    pub published: Option<String>,
    pub source: String,
    pub kept: bool,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct FeedState {
    pub on: bool,
    pub error: Option<String>,
}

fn read(conn: &Connection, id: &str) -> Result<Option<Feed>, String> {
    Ok(crate::app_data::get(conn, NAMESPACE, id)?.and_then(|t| serde_json::from_str(&t).ok()))
}

fn write(conn: &Connection, id: &str, feed: &Feed) -> Result<(), String> {
    crate::app_data::set(conn, NAMESPACE, id, &serde_json::to_string(feed).map_err(|e| e.to_string())?)
}

/// The address a feed note has now; None when there is no such note, it is locked, or it is no longer a feed.
fn address(conn: &Connection, id: &str) -> Result<Option<String>, String> {
    Ok(load_note(conn, id)?.filter(|n| n.tags.iter().any(|t| t == "feed")).and_then(|n| text_of(&n, "url")))
}

/// The feeds in News, each still at the address the user agreed to.
fn feeds(conn: &Connection) -> Result<Vec<(String, Feed)>, String> {
    let mut out = Vec::new();
    for (id, text) in crate::app_data::list(conn, NAMESPACE)? {
        let Ok(feed) = serde_json::from_str::<Feed>(&text) else { continue };
        if address(conn, &id)?.as_deref() == Some(feed.url.as_str()) {
            out.push((id, feed));
        }
    }
    Ok(out)
}

fn is_note(conn: &Connection, id: &str) -> Result<bool, String> {
    conn.query_row("SELECT count(*) FROM notes WHERE id = ?1", [id], |r| r.get::<_, i64>(0)).map(|n| n > 0).map_err(|e| e.to_string())
}

/// The newest of every feed in News, a story that two of them have only once.
fn list(conn: &Connection, now: Timestamp) -> Result<Vec<Headline>, String> {
    let now = field_time(now);
    let mut all = Vec::new();
    for (id, feed) in feeds(conn)? {
        for l in feed.lines {
            // a date still to come would hold its line at the top: it is taken for no date
            let published = l.published.filter(|p| *p <= now);
            all.push(Headline { id: item_id(&id, &l.guid), title: l.title, link: l.link, published, source: feed.title.clone(), kept: false });
        }
    }
    all.sort_by(|a, b| b.published.cmp(&a.published)); // stable, and one with no date is last
    let mut seen = HashSet::new();
    all.retain(|h| {
        let title = seen.insert(format!("t:{}", h.title.to_lowercase()));
        let link = h.link.as_ref().is_none_or(|l| seen.insert(format!("l:{}", l.split('#').next().unwrap_or(l))));
        title && link
    });
    all.truncate(MOST);
    for h in &mut all {
        h.kept = is_note(conn, &h.id)?;
    }
    Ok(all)
}

/// The feeds whose time has come, marked as asked, so a second call meanwhile asks none of them again.
fn due(conn: &Connection, now: i64) -> Result<Vec<(String, Feed)>, String> {
    // a feed whose note was deleted leaves nothing here
    for (id, _) in crate::app_data::list(conn, NAMESPACE)? {
        if !is_note(conn, &id)? {
            crate::app_data::delete(conn, NAMESPACE, &id)?;
        }
    }
    let mut out = Vec::new();
    for (id, mut feed) in feeds(conn)? {
        let wait = if feed.error.is_some() { AFTER_FAILURE } else { EVERY };
        // a clock set back does not hold a feed until it catches up
        if (0..wait).contains(&(now - feed.asked)) {
            continue;
        }
        feed.asked = now;
        write(conn, &id, &feed)?;
        out.push((id, feed));
    }
    Ok(out)
}

/// What a feed answered, kept in place of what it said before. A failure keeps the lines there were. Whether they changed.
fn take(conn: &Connection, id: &str, asked: &Feed, answer: Result<Answer, String>) -> Result<bool, String> {
    // taken out of News, or put in at another address, while it was being asked
    let Some(mut feed) = read(conn, id)?.filter(|f| f.url == asked.url) else { return Ok(false) };
    let before = feed.lines.clone();
    match answer {
        Err(e) => feed.error = Some(e),
        Ok(Answer::NotModified) => feed.error = None,
        Ok(Answer::Page { body, etag, last_modified, .. }) => match parse(&body) {
            Err(e) => feed.error = Some(e),
            Ok(p) => {
                if !p.title.is_empty() {
                    feed.title = p.title;
                }
                feed.lines = p.items.into_iter().map(|i| Line { title: i.title, link: i.link, published: i.published, guid: i.guid }).filter(|l| !l.title.is_empty()).collect();
                (feed.etag, feed.modified, feed.error) = (etag, last_modified, None);
            }
        },
    }
    write(conn, id, &feed)?;
    Ok(feed.lines != before)
}

fn state_of(conn: &Connection, id: &str) -> Result<FeedState, String> {
    let feed = read(conn, id)?;
    let here = address(conn, id)?;
    Ok(match feed.filter(|f| here.as_deref() == Some(f.url.as_str())) {
        Some(f) => FeedState { on: true, error: f.error },
        None => FeedState { on: false, error: None },
    })
}

fn set_feed(conn: &Connection, id: &str, on: bool) -> Result<FeedState, String> {
    if on {
        let note = load_note(conn, id)?.ok_or("there is no such note")?;
        let url = address(conn, id)?.ok_or_else(|| format!("\"{}\" is not a feed with a url", note.title))?;
        write(conn, id, &Feed { url, title: note.title, ..Feed::default() })?;
    } else {
        crate::app_data::delete(conn, NAMESPACE, id)?;
    }
    state_of(conn, id)
}

/// A web address as it can stand in a link of a note: every character that could be a mark there is written `%XX`.
fn in_markup(link: &str) -> String {
    link.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b':' | b'/' | b'?' | b'#' | b'&' | b'=' | b'%' | b'+' | b',' | b';' | b'!' => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// Keep a headline: a note of the user's, with where it is from and nothing the page of the feed said but its title.
fn keep(conn: &Connection, id: &str) -> Result<(), String> {
    if is_note(conn, id)? {
        return Ok(());
    }
    for (feed_id, feed) in feeds(conn)? {
        let Some(l) = feed.lines.iter().find(|l| item_id(&feed_id, &l.guid) == id) else { continue };
        let mut title = title_of(&l.title);
        for tail in [feed.title.as_str(), &id[5..11]] {
            if title_taken(conn, &title, id) {
                title = title_of(&format!("{} ({tail})", l.title));
            }
        }
        let host = |u: &str| url::Url::parse(u).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
        let mut fields = vec![
            FieldIn { name: "feed".into(), text: text_value(&feed.title) },
            // the title is a stranger's text: no model is given it unless the user says so (see feed.rs)
            FieldIn { name: "coqui:origin".into(), text: text_value(&format!("web:{}", host(&feed.url))) },
        ];
        if let Some(p) = &l.published {
            fields.push(FieldIn { name: "published".into(), text: p.clone() });
        }
        let mut content = String::new();
        if let Some(link) = &l.link {
            fields.push(FieldIn { name: "link".into(), text: text_value(link) });
            content = format!("<link to=\"{}\">{}</link>\n\n", in_markup(link), host(&in_markup(link)));
        }
        let note = NoteIn { id: id.into(), title, content, content_type: crate::content_type::NOTE.into(), tags: vec![], fields };
        return write_note_refreshing(conn, &note).map(|_| ());
    }
    Err("that headline is no longer listed".into())
}

/// The note the headlines are under: the first there is, or a new one.
fn open_in(conn: &Connection) -> Result<NoteOut, String> {
    let had: Vec<String> = {
        let mut stmt = conn.prepare("SELECT DISTINCT n.id FROM notes n JOIN note_field f ON f.note_id = n.id WHERE f.name = ?1 ORDER BY n.created, n.id").map_err(|e| e.to_string())?;
        let rows = stmt.query_map([FIELD], |r| r.get(0)).map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?
    };
    let id = match had.into_iter().next() {
        Some(id) => id,
        None => {
            let id = uuid::Uuid::new_v4().to_string();
            // a note of the user's called News is theirs, and is left alone
            let title = std::iter::once(TITLE.to_string()).chain((1..).map(|i| format!("{TITLE}/{i}"))).find(|t| !title_taken(conn, t, &id)).unwrap_or_default();
            let fields = vec![FieldIn { name: "icon".into(), text: "icon:newspaper".into() }, FieldIn { name: FIELD.into(), text: "true".into() }];
            write_note_refreshing(conn, &NoteIn { id: id.clone(), title, content: String::new(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields })?;
            id
        }
    };
    load_note(conn, &id)?.ok_or_else(|| "the News note is gone".into())
}

#[tauri::command(async)]
pub fn open_news(state: crate::session::VaultState) -> Result<NoteOut, String> {
    let guard = crate::vault::hold(&state.session);
    open_in(&guard.as_ref().ok_or_else(no_vault)?.conn)
}

#[tauri::command(async)]
pub fn headlines(state: crate::session::VaultState) -> Result<Vec<Headline>, String> {
    let guard = crate::vault::hold(&state.session);
    list(&guard.as_ref().ok_or_else(no_vault)?.conn, Timestamp::now())
}

#[tauri::command(async)]
pub fn keep_headline(state: crate::session::VaultState, id: String) -> Result<(), String> {
    let guard = crate::vault::hold(&state.session);
    keep(&guard.as_ref().ok_or_else(no_vault)?.conn, &id)
}

#[tauri::command(async)]
pub fn news_feed(state: crate::session::VaultState, note: String) -> Result<FeedState, String> {
    let guard = crate::vault::hold(&state.session);
    state_of(&guard.as_ref().ok_or_else(no_vault)?.conn, &note)
}

#[tauri::command(async)]
pub fn set_news_feed(state: crate::session::VaultState, note: String, on: bool) -> Result<FeedState, String> {
    let guard = crate::vault::hold(&state.session);
    set_feed(&guard.as_ref().ok_or_else(no_vault)?.conn, &note, on)
}

/// Ask the feeds whose time has come. Whether any has other headlines than it had.
#[tauri::command]
pub async fn fetch_headlines(state: crate::session::VaultState) -> Result<bool, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let jobs = {
            let guard = crate::vault::hold(&session);
            due(&guard.as_ref().ok_or_else(no_vault)?.conn, Timestamp::now().as_second())?
        };
        let mut changed = false;
        for some in jobs.chunks(AT_ONCE) {
            // the network is waited on with nothing locked: the vault is not held up by a slow server
            let answers: Vec<_> = std::thread::scope(|s| {
                let asked: Vec<_> = some.iter().map(|(_, f)| s.spawn(|| crate::net::get(&f.url, f.etag.as_deref(), f.modified.as_deref()))).collect();
                asked.into_iter().map(|t| t.join().unwrap_or_else(|_| Err("the fetch failed".into()))).collect()
            });
            let guard = crate::vault::hold(&session);
            let conn = &guard.as_ref().ok_or_else(no_vault)?.conn;
            for ((id, feed), answer) in some.iter().zip(answers) {
                changed |= take(conn, id, feed, answer)?;
            }
        }
        Ok(changed)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed_note(conn: &Connection, id: &str, url: &str) {
        let fields = vec![FieldIn { name: "url".into(), text: url.into() }];
        write_note_refreshing(conn, &NoteIn { id: id.into(), title: format!("Feed {id}"), content: String::new(), content_type: crate::content_type::NOTE.into(), tags: vec!["feed".into()], fields }).unwrap();
    }

    fn answer(items: &[(&str, &str, &str)]) -> Result<Answer, String> {
        let items: String = items.iter().map(|(t, l, d)| format!("<item><title>{t}</title><link>{l}</link><guid>{l}</guid><pubDate>{d}</pubDate></item>")).collect();
        Ok(Answer::Page { body: format!("<rss><channel><title>Paper</title>{items}</channel></rss>").into_bytes(), etag: Some("e".into()), last_modified: None, final_url: String::new() })
    }

    fn now() -> Timestamp {
        "2026-12-29T12:00:00Z".parse().unwrap()
    }

    fn notes(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM notes", [], |r| r.get(0)).unwrap()
    }

    fn ask(conn: &Connection, at: i64, a: impl Fn(&str) -> Result<Answer, String>) -> bool {
        due(conn, at).unwrap().iter().fold(false, |c, (id, f)| take(conn, id, f, a(id)).unwrap() | c)
    }

    #[test]
    fn headlines_are_the_newest_of_the_feeds_once_each_and_no_notes() {
        let conn = crate::db::open_scratch().unwrap();
        feed_note(&conn, "a", "https://a.org/f");
        feed_note(&conn, "b", "https://b.org/f");
        set_feed(&conn, "a", true).unwrap();
        set_feed(&conn, "b", true).unwrap();
        let before = notes(&conn);
        assert!(ask(&conn, 10_000, |id| match id {
            "a" => answer(&[("Old", "https://a.org/1", "Mon, 28 Dec 2026 08:00:00 GMT"), ("Someday", "https://a.org/9", "Mon, 28 Dec 2099 08:00:00 GMT")]),
            _ => answer(&[("New", "https://b.org/1", "Tue, 29 Dec 2026 08:00:00 GMT"), ("OLD", "https://b.org/2", "Mon, 28 Dec 2026 07:00:00 GMT")]),
        }));
        let titles: Vec<String> = list(&conn, now()).unwrap().into_iter().map(|h| h.title).collect();
        assert_eq!(titles, ["New", "Old", "Someday"], "a date to come does not hold the top");
        assert_eq!(notes(&conn), before, "a headline is not a note");
        assert!(due(&conn, 10_000 + EVERY - 1).unwrap().is_empty());
        assert_eq!(due(&conn, 10_000 + EVERY).unwrap().len(), 2);
    }

    #[test]
    fn only_an_address_the_user_put_in_news_is_asked() {
        let conn = crate::db::open_scratch().unwrap();
        feed_note(&conn, "a", "https://a.org/f");
        assert!(due(&conn, 10_000).unwrap().is_empty(), "a feed note alone is not in News");
        assert!(set_feed(&conn, "a", true).unwrap().on);
        feed_note(&conn, "a", "https://elsewhere.org/?secret");
        assert!(due(&conn, 10_000).unwrap().is_empty(), "its address was changed since");
        assert!(!state_of(&conn, "a").unwrap().on);
        assert!(set_feed(&conn, "a", true).unwrap().on);
        assert_eq!(due(&conn, 10_000).unwrap()[0].1.url, "https://elsewhere.org/?secret");
        assert!(!set_feed(&conn, "a", false).unwrap().on);
        assert!(due(&conn, 99_000).unwrap().is_empty());
    }

    #[test]
    fn a_failure_keeps_the_headlines_and_touches_no_note() {
        let conn = crate::db::open_scratch().unwrap();
        feed_note(&conn, "a", "https://a.org/f");
        set_feed(&conn, "a", true).unwrap();
        ask(&conn, 10_000, |_| answer(&[("One", "https://a.org/1", "Mon, 28 Dec 2026 08:00:00 GMT")]));
        let revision = load_note(&conn, "a").unwrap().unwrap().revision;
        assert!(!ask(&conn, 20_000, |_| Err("no such host".into())));
        assert_eq!(list(&conn, now()).unwrap().len(), 1);
        assert_eq!(state_of(&conn, "a").unwrap().error.as_deref(), Some("no such host"));
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().revision, revision);
        assert_eq!(due(&conn, 20_000 + AFTER_FAILURE).unwrap().len(), 1, "it is tried again soon");
        assert!(!ask(&conn, 30_000, |_| Ok(Answer::NotModified)));
        assert_eq!(state_of(&conn, "a").unwrap().error, None);
    }

    #[test]
    fn a_kept_headline_is_a_note_whose_link_is_only_a_link() {
        let conn = crate::db::open_scratch().unwrap();
        feed_note(&conn, "a", "https://a.org/f");
        set_feed(&conn, "a", true).unwrap();
        ask(&conn, 10_000, |_| answer(&[("One @(x)", "https://a.org/1?q=@(note)${y}{{Z}}'", "Mon, 28 Dec 2026 08:00:00 GMT")]));
        let h = list(&conn, now()).unwrap().remove(0);
        assert!(!h.kept);
        keep(&conn, &h.id).unwrap();
        keep(&conn, &h.id).unwrap();
        assert!(list(&conn, now()).unwrap()[0].kept);
        let n = load_note(&conn, &h.id).unwrap().unwrap();
        assert!(!n.content.contains("@(") && !n.content.contains("${") && !n.content.contains("{{"), "{}", n.content);
        let parsed = crate::markup::parse_full(&n.content);
        assert!(parsed.errors.is_empty(), "{}", n.content);
        assert!(n.content.contains(">a.org</link>"), "{}", n.content);
        assert!(n.fields.iter().any(|f| f.name == "coqui:origin") && !n.fields.iter().any(|f| f.name == "coqui:permissions"));
        assert!(!n.tags.contains(&crate::feed::ITEM_TAG.to_string()));
        assert!(keep(&conn, "feed:0000000000").is_err());
    }

    #[test]
    fn news_is_one_note_and_leaves_one_of_that_name_alone() {
        let conn = crate::db::open_scratch().unwrap();
        write_note_refreshing(&conn, &NoteIn { id: "mine".into(), title: "News".into(), content: "mine".into(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields: vec![] }).unwrap();
        let first = open_in(&conn).unwrap();
        assert_eq!(first.title, "News/1");
        assert_eq!(open_in(&conn).unwrap().id, first.id);
        assert_eq!(load_note(&conn, "mine").unwrap().unwrap().content, "mine");
    }
}

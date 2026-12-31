//! Reading an RSS or Atom feed into notes.
//!
//! A feed is a note of the user's with a `url` field. Pressing refresh on it asks `net` for the address (the only place that
//! reaches the internet), reads what comes back, and makes a note for each item the vault does not have yet:
//!
//! - its type is *plain text*, so nothing in it is a mark, a tag, a link or a script, whatever the feed sent. A feed's HTML
//!   is reduced to its text;
//! - it is tagged `feed-item`, and has the fields `feed` (the feed's title), `link`, `published` and `guid`, and `coqui:origin`,
//!   which says it came from the web;
//! - it has no `coqui:permissions`, so (with `coqui:origin`) no chat and no MCP client sees it unless the user says so: what a stranger wrote is
//!   not given to a model on the user's behalf.
//!
//! The feed's own XML is read as hostile: a DOCTYPE or an entity of its own is an error, the nesting is limited, and so is
//! what is kept of each item. A feed that is not well formed imports nothing.

use jiff::Timestamp;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use rusqlite::Connection;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::net::Answer;
use crate::note::{find_note_id, load_note, no_vault, write_note_refreshing, FieldIn, NoteIn};

/// The tag every imported item has.
pub const ITEM_TAG: &str = "feed-item";
const MAX_ITEMS: usize = 100;
const MAX_DEPTH: usize = 24;
const MAX_TEXT: usize = 20_000;
const MAX_TITLE: usize = 150;
/// A feed is not fetched again within this many seconds, however often it is asked.
const MIN_SECONDS: i64 = 60;

#[derive(Debug, Default, PartialEq)]
pub struct Item {
    pub title: String,
    pub link: Option<String>,
    pub guid: String,
    /// When it was published, as a time field reads it: `2026-03-16 14:30:00 UTC`.
    pub published: Option<String>,
    pub text: String,
}

#[derive(Debug, Default, PartialEq)]
pub struct Parsed {
    pub title: String,
    pub items: Vec<Item>,
}

// ------------------------------------------------------------------ text

/// Text that is safe to keep and show as it is: no control characters and none of the characters that reorder the text
/// around them (which could make a link look like another), the blanks collapsed.
fn clean(s: &str) -> String {
    s.chars().filter(|&c| c == '\n' || c == '\t' || !(c.is_control() || ('\u{202a}'..='\u{202e}').contains(&c) || ('\u{2066}'..='\u{2069}').contains(&c) || c == '\u{200e}' || c == '\u{200f}')).collect()
}

fn one_line(s: &str, max: usize) -> String {
    clean(s).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

/// A title the vault accepts: no `|`, brackets or quote (a link could not be written to it), on one line, and not too long.
pub(crate) fn title_of(s: &str) -> String {
    let t: String = one_line(s, MAX_TITLE).chars().map(|c| match c {
        '|' => '/',
        '[' => '(',
        ']' => ')',
        '"' => '\'',
        c => c,
    }).collect();
    let t = t.trim().to_string();
    if t.is_empty() {
        "Untitled".to_string()
    } else {
        t
    }
}

fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        n => {
            let digits = n.strip_prefix('#')?;
            let code = match digits.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => digits.parse().ok()?,
            };
            char::from_u32(code).filter(|c| !c.is_control() || *c == '\n')?
        }
    })
}

/// The text of some HTML, as a person reads it: tags dropped, `script` and `style` and what is inside them dropped, a
/// paragraph, a line break or a list item a line of its own, and the character references read. Nothing in it is HTML.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    let mut skip: Option<String> = None;
    while let Some(c) = rest.chars().next() {
        if c == '<' {
            // a comment ends at its own close
            if let Some(after) = rest.strip_prefix("<!--") {
                rest = after.find("-->").map_or("", |e| &after[e + 3..]);
                continue;
            }
            let Some(end) = rest.find('>') else {
                // a `<` that never closes is text
                out.push('<');
                rest = &rest[1..];
                continue;
            };
            let tag = &rest[1..end];
            let closing = tag.starts_with('/');
            let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
            rest = &rest[end + 1..];
            match &skip {
                Some(inside) => {
                    if closing && name == *inside {
                        skip = None;
                    }
                }
                None if !closing && (name == "script" || name == "style") => skip = Some(name),
                None => match name.as_str() {
                    "br" | "p" | "div" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "pre" | "ul" | "ol" | "table" | "hr" => out.push('\n'),
                    "li" if !closing => out.push_str("\n- "),
                    _ => {}
                },
            }
            continue;
        }
        if skip.is_some() {
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if c == '&' {
            let mut cut = rest.len().min(12);
            while !rest.is_char_boundary(cut) {
                cut -= 1;
            }
            if let Some(semi) = rest[..cut].find(';') {
                if let Some(ch) = entity(&rest[1..semi]) {
                    out.push(ch);
                    rest = &rest[semi + 1..];
                    continue;
                }
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    // blanks collapsed: each line trimmed, and no more than one empty line in a row
    let mut lines: Vec<String> = Vec::new();
    for line in clean(&out).lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() && lines.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        lines.push(line);
    }
    let text = lines.join("\n");
    text.trim().chars().take(MAX_TEXT).collect()
}

// ------------------------------------------------------------------ dates and links

/// A moment as a time field reads it: `2026-03-16 14:30:00 UTC`.
pub(crate) fn field_time(ts: Timestamp) -> String {
    ts.strftime("%Y-%m-%d %H:%M:%S UTC").to_string()
}

/// The moment a time field of ours says, or None.
fn moment_of(text: &str) -> Option<Timestamp> {
    let wall = jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M:%S", text.trim().strip_suffix(" UTC")?).ok()?;
    wall.to_zoned(jiff::tz::TimeZone::UTC).ok().map(|z| z.timestamp())
}

/// A feed's date as a time field: RFC 2822 (RSS) or RFC 3339 (Atom, and Dublin Core's `dc:date`).
fn date_of(s: &str) -> Option<String> {
    let s = s.trim();
    let ts = s.parse::<Timestamp>().ok().or_else(|| jiff::fmt::rfc2822::parse(s).ok().map(|z| z.timestamp()))?;
    // a date that is not a plausible one is not a date
    let year = ts.to_zoned(jiff::tz::TimeZone::UTC).year();
    (1970..=2100).contains(&year).then(|| field_time(ts))
}

/// A web address a link may be: `http` or `https`, and no longer than a page address needs to be.
fn link_of(s: &str) -> Option<String> {
    let s = s.trim();
    if s.len() > 2000 {
        return None;
    }
    let u = url::Url::parse(s).ok()?;
    (matches!(u.scheme(), "http" | "https") && u.host_str().is_some() && u.username().is_empty() && u.password().is_none()).then(|| u.to_string())
}

// ------------------------------------------------------------------ the XML

fn local(name: &str) -> String {
    name.rsplit_once(':').map_or(name, |(_, l)| l).to_ascii_lowercase()
}

fn attr(e: &BytesStart<'_>, key: &str) -> Option<String> {
    for a in e.attributes().flatten() {
        if local(a.key.as_ref()) == key {
            return quick_xml::escape::unescape(a.value.as_ref()).ok().map(|v| v.into_owned());
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq)]
enum Slot {
    FeedTitle,
    Title,
    Link,
    Guid,
    Date,
    Summary,
    Content,
}

fn slot_of(name: &str) -> Option<Slot> {
    Some(match name {
        "title" => Slot::Title,
        "link" => Slot::Link,
        "guid" | "id" => Slot::Guid,
        "pubdate" | "published" | "updated" | "date" => Slot::Date,
        "description" | "summary" => Slot::Summary,
        "encoded" | "content" => Slot::Content,
        _ => return None,
    })
}

/// Read a feed. Anything that is not a well-formed RSS or Atom document with no DTD is an error.
pub fn parse(xml: &[u8]) -> Result<Parsed, String> {
    let text = String::from_utf8_lossy(xml);
    let text = text.trim_start_matches('\u{feff}');
    let mut reader = Reader::from_str(text);
    reader.config_mut().check_end_names = true;
    let mut stack: Vec<String> = Vec::new();
    let mut out = Parsed::default();
    // the item being read, and the element of it whose text is being kept
    let mut item: Option<(usize, Item, [String; 7])> = None;
    let mut capture: Option<(usize, Slot, String)> = None;
    let mut root_seen = false;
    let mut events = 0usize;

    loop {
        events += 1;
        if events > 400_000 {
            return Err("the feed is too big to read".into());
        }
        let event = reader.read_event().map_err(|e| format!("the feed is not well formed: {e}"))?;
        let opening = match &event {
            Event::Start(e) => Some((e.clone().into_owned(), false)),
            Event::Empty(e) => Some((e.clone().into_owned(), true)),
            _ => None,
        };
        if let Some((e, empty)) = opening {
            {
                let name = local(e.name().as_ref());
                if stack.is_empty() {
                    if !matches!(name.as_str(), "rss" | "feed" | "rdf") {
                        return Err(format!("that is not a feed: it begins with <{name}>"));
                    }
                    root_seen = true;
                }
                if stack.len() >= MAX_DEPTH {
                    return Err("the feed is nested too deeply".into());
                }
                if item.is_none() && (name == "item" || name == "entry") {
                    if !empty {
                        item = Some((stack.len(), Item::default(), Default::default()));
                    }
                } else if let Some((depth, it, _)) = item.as_mut() {
                    // a direct child of the item
                    if stack.len() == *depth + 1 && capture.is_none() {
                        if let Some(slot) = slot_of(&name) {
                            let href = (slot == Slot::Link).then(|| attr(&e, "href")).flatten();
                            match href {
                                // Atom: the address is an attribute. Only the alternate link is the item's page
                                Some(h) => {
                                    let rel = attr(&e, "rel").unwrap_or_else(|| "alternate".into());
                                    if rel == "alternate" && it.link.is_none() {
                                        it.link = link_of(&h);
                                    }
                                }
                                None if !empty => capture = Some((stack.len(), slot, String::new())),
                                None => {}
                            }
                        }
                    }
                } else if item.is_none() && stack.len() >= 1 && name == "title" && matches!(stack.last().map(String::as_str), Some("channel" | "feed")) && out.title.is_empty() && !empty {
                    capture = Some((stack.len(), Slot::FeedTitle, String::new()));
                }
                if !empty {
                    stack.push(name);
                }
            }
            continue;
        }
        match event {
            Event::DocType(_) => return Err("a feed with a DTD is refused: it may define entities of its own".into()),
            Event::Eof => break,
            Event::End(_) => {
                let closed = stack.pop();
                if let Some((_, slot, buf)) = capture.take_if(|(d, _, _)| *d == stack.len()) {
                    match (slot, item.as_mut()) {
                        (Slot::FeedTitle, _) => out.title = one_line(&buf, MAX_TITLE),
                        (_, Some((_, it, slots))) => match slot {
                            Slot::Title => it.title = title_of(&buf),
                            Slot::Link => it.link = it.link.take().or_else(|| link_of(&buf)),
                            Slot::Guid => it.guid = one_line(&buf, 500),
                            Slot::Date => it.published = it.published.take().or_else(|| date_of(&buf)),
                            Slot::Summary => slots[5] = buf,
                            Slot::Content => slots[6] = buf,
                            Slot::FeedTitle => {}
                        },
                        _ => {}
                    }
                }
                if let Some((depth, ..)) = &item {
                    if stack.len() == *depth && matches!(closed.as_deref(), Some("item" | "entry")) {
                        let (_, mut it, slots) = item.take().expect("an item is open");
                        // the full content if there is some, else the summary
                        let body = if slots[6].trim().is_empty() { &slots[5] } else { &slots[6] };
                        it.text = html_to_text(body);
                        if it.guid.is_empty() {
                            it.guid = it.link.clone().unwrap_or_else(|| format!("{}|{}", it.title, it.published.clone().unwrap_or_default()));
                        }
                        if out.items.len() < MAX_ITEMS {
                            out.items.push(it);
                        }
                    }
                }
            }
            Event::Text(t) => {
                if let Some((_, _, buf)) = capture.as_mut() {
                    if buf.len() < 4 * MAX_TEXT {
                        buf.push_str(&t.xml10_content());
                    }
                }
            }
            Event::CData(t) => {
                if let Some((_, _, buf)) = capture.as_mut() {
                    if buf.len() < 4 * MAX_TEXT {
                        buf.push_str(&t.xml10_content());
                    }
                }
            }
            Event::GeneralRef(r) => {
                // only the five the language has and numbered characters: an entity of the feed's own is refused
                let name = r.xml10_content();
                let known = matches!(name.as_ref(), "amp" | "lt" | "gt" | "quot" | "apos") || name.starts_with('#');
                match known.then(|| entity(&name)).flatten() {
                    Some(c) => {
                        if let Some((_, _, buf)) = capture.as_mut() {
                            buf.push(c);
                        }
                    }
                    None => return Err(format!("the feed uses an entity of its own, &{name};, which is refused")),
                }
            }
            _ => {}
        }
    }
    if !root_seen {
        return Err("that is not a feed: it is empty".into());
    }
    if !stack.is_empty() {
        return Err("the feed is not well formed: it ends in the middle".into());
    }
    Ok(out)
}

// ------------------------------------------------------------------ into the vault

/// What a refresh did.
#[derive(Debug, Serialize, PartialEq)]
pub struct Report {
    pub added: usize,
    pub seen: usize,
    pub message: String,
}

/// A feed note, as far as a refresh needs it.
#[derive(Debug, Clone)]
pub struct Job {
    pub id: String,
    pub title: String,
    pub url: String,
    pub etag: Option<String>,
    pub modified: Option<String>,
}

const OURS: [&str; 4] = ["feed.fetched", "feed.etag", "feed.modified", "feed.error"];

/// The text of a field as the user wrote it into the value, and the value it means: `"abc"` is `abc`.
fn value_text(raw: &str) -> String {
    match rana::fields::infer(raw) {
        rana::fields::FieldValue::Text(t) => t,
        _ => raw.to_string(),
    }
}

/// Text to store as a text field: as it is, unless it would be read as a number, a date or true/false, or as quoted text,
/// and then in quotes, which make it text.
pub(crate) fn text_value(s: &str) -> String {
    let one_line = one_line(s, 2000);
    match rana::fields::infer(&one_line) {
        rana::fields::FieldValue::Text(t) if t == one_line && !one_line.starts_with('"') => one_line,
        _ => format!("\"{}\"", one_line),
    }
}

fn field_of<'a>(note: &'a crate::note::NoteOut, name: &str) -> Option<&'a str> {
    note.fields.iter().find(|f| f.name == name).map(|f| f.text.trim()).filter(|t| !t.is_empty())
}

pub(crate) fn text_of(note: &crate::note::NoteOut, name: &str) -> Option<String> {
    field_of(note, name).map(value_text).filter(|t| !t.is_empty())
}

/// The note to refresh, by id or title: it needs a `url`, and it is not fetched again too soon.
pub fn prepare(conn: &Connection, which: &str) -> Result<Job, String> {
    let id = match load_note(conn, which)? {
        Some(n) => n.id,
        None => find_note_id(conn, which)?,
    };
    let note = load_note(conn, &id)?.ok_or("there is no such note")?;
    let url = text_of(&note, "url").ok_or_else(|| format!("\"{}\" has no url field: give the feed's address as `url`", note.title))?;
    if let Some(at) = field_of(&note, "feed.fetched").and_then(moment_of) {
        if Timestamp::now().as_second() - at.as_second() < MIN_SECONDS {
            return Err("it was fetched a moment ago".into());
        }
    }
    Ok(Job {
        id,
        title: note.title.clone(),
        url,
        etag: text_of(&note, "feed.etag"),
        modified: text_of(&note, "feed.modified"),
    })
}

pub(crate) fn item_id(feed_id: &str, guid: &str) -> String {
    let mut h = Sha256::new();
    h.update(feed_id.as_bytes());
    h.update([0]);
    h.update(guid.as_bytes());
    format!("feed:{}", h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect::<String>())
}

pub(crate) fn title_taken(conn: &Connection, title: &str, id: &str) -> bool {
    conn.query_row("SELECT count(*) FROM notes WHERE title = ?1 AND id <> ?2", rusqlite::params![title, id], |r| r.get::<_, i64>(0)).map(|n| n > 0).unwrap_or(true)
}

/// Write the items the vault has not got. An item that is there already is left as it is, so what the user did to it stays.
fn import(conn: &Connection, job: &Job, feed_title: &str, items: &[Item]) -> Result<(usize, usize), String> {
    let origin = url::Url::parse(&job.url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
    let (mut added, mut seen) = (0, 0);
    for it in items {
        let id = item_id(&job.id, &it.guid);
        let exists: bool = conn.query_row("SELECT count(*) FROM notes WHERE id = ?1", [&id], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())? > 0;
        if exists {
            seen += 1;
            continue;
        }
        // two items may share a title, and a note of the user's may have it: it is told apart by its feed, then by a mark
        let mut title = it.title.clone();
        if title_taken(conn, &title, &id) {
            title = title_of(&format!("{} ({})", it.title, feed_title));
        }
        if title_taken(conn, &title, &id) {
            title = title_of(&format!("{} ({})", it.title, &id[5..11]));
        }
        let mut fields = vec![
            FieldIn { name: "feed".into(), text: text_value(feed_title) },
            FieldIn { name: "guid".into(), text: text_value(&it.guid) },
            FieldIn { name: "coqui:origin".into(), text: text_value(&format!("web:{origin}")) },
        ];
        if let Some(l) = &it.link {
            fields.push(FieldIn { name: "link".into(), text: text_value(l) });
        }
        if let Some(p) = &it.published {
            fields.push(FieldIn { name: "published".into(), text: p.clone() });
        }
        let note = NoteIn { id, title, content: it.text.clone(), content_type: crate::content_type::PLAIN.into(), tags: vec![ITEM_TAG.into()], fields };
        write_note_refreshing(conn, &note)?;
        added += 1;
    }
    Ok((added, seen))
}

/// Record on the feed note when it was fetched and what the server said, and how it went. The note is otherwise as it was.
fn record(conn: &Connection, job: &Job, etag: Option<String>, modified: Option<String>, error: Option<&str>) -> Result<(), String> {
    let note = load_note(conn, &job.id)?.ok_or("the feed note is gone")?;
    let mut fields: Vec<FieldIn> = note.fields.iter().filter(|f| !OURS.contains(&f.name.as_str())).map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect();
    fields.push(FieldIn { name: "feed.fetched".into(), text: field_time(Timestamp::now()) });
    // the validators of the last answer stay until the server gives new ones
    if let Some(e) = etag.or_else(|| job.etag.clone()) {
        fields.push(FieldIn { name: "feed.etag".into(), text: text_value(&e) });
    }
    if let Some(m) = modified.or_else(|| job.modified.clone()) {
        fields.push(FieldIn { name: "feed.modified".into(), text: text_value(&m) });
    }
    if let Some(e) = error {
        fields.push(FieldIn { name: "feed.error".into(), text: text_value(e) });
    }
    let write = NoteIn { id: note.id, title: note.title, content: note.content, content_type: note.content_type, tags: note.tags, fields };
    write_note_refreshing(conn, &write).map(|_| ())
}

/// What came back, into the vault. A failure is recorded on the feed note and handed back as the error.
pub fn finish(conn: &Connection, job: &Job, answer: Result<Answer, String>) -> Result<Report, String> {
    match answer {
        Err(e) => {
            record(conn, job, None, None, Some(&e))?;
            Err(e)
        }
        Ok(Answer::NotModified) => {
            record(conn, job, None, None, None)?;
            Ok(Report { added: 0, seen: 0, message: "nothing new: the feed has not changed".into() })
        }
        Ok(Answer::Page { body, etag, last_modified, .. }) => match parse(&body) {
            Err(e) => {
                record(conn, job, None, None, Some(&e))?;
                Err(e)
            }
            Ok(parsed) => {
                let feed_title = if parsed.title.is_empty() { job.title.clone() } else { parsed.title.clone() };
                let (added, seen) = import(conn, job, &feed_title, &parsed.items)?;
                record(conn, job, etag, last_modified, None)?;
                let message = match added {
                    0 => "nothing new".to_string(),
                    1 => "1 new item".to_string(),
                    n => format!("{n} new items"),
                };
                Ok(Report { added, seen, message })
            }
        },
    }
}

#[tauri::command]
pub async fn refresh_feed(state: crate::session::VaultState, note: String) -> Result<Report, String> {
    let session = state.session.clone();
    let reading = session.clone();
    let job = tauri::async_runtime::spawn_blocking(move || {
        let guard = reading.lock().unwrap();
        let s = guard.as_ref().ok_or_else(no_vault)?;
        prepare(&s.conn, &note)
    })
    .await
    .map_err(|e| e.to_string())??;
    // the network is waited on with nothing locked: the vault is not held up by a slow server
    let asked = job.clone();
    let answer = tauri::async_runtime::spawn_blocking(move || crate::net::get(&asked.url, asked.etag.as_deref(), asked.modified.as_deref()))
        .await
        .map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let guard = crate::vault::hold(&session);
        let s = guard.as_ref().ok_or_else(no_vault)?;
        finish(&s.conn, &job, answer)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::write_note;

    /// Fetches a real feed through the hardened client. Run by hand:
    /// `COQUI_LIVE_FEED=https://… cargo test live_feed -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_feed() {
        let url = std::env::var("COQUI_LIVE_FEED").expect("set COQUI_LIVE_FEED");
        match crate::net::get(&url, None, None).expect("fetch") {
            crate::net::Answer::Page { body, final_url, .. } => {
                println!("fetched {} bytes from {final_url}", body.len());
                let parsed = parse(&body).expect("parse");
                println!("feed: {} ({} items)", parsed.title, parsed.items.len());
                for i in parsed.items.iter().take(5) {
                    println!("- {} | {:?} | {:?} | {} chars", i.title, i.published, i.link, i.text.len());
                }
                assert!(!parsed.items.is_empty());
            }
            crate::net::Answer::NotModified => panic!("unexpected 304"),
        }
    }

    const RSS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:dc="http://purl.org/dc/elements/1.1/">
 <channel>
  <title>Daring &amp; Bold</title>
  <link>https://example.org/</link>
  <item>
   <title>First [post] | "quoted"</title>
   <link>https://example.org/1</link>
   <guid isPermaLink="false">id-1</guid>
   <pubDate>Mon, 16 Mar 2026 14:30:00 +0000</pubDate>
   <description><![CDATA[<p>Hello <b>world</b> &amp; friends</p><script>alert(1)</script><ul><li>one</li><li>two</li></ul>]]></description>
  </item>
  <item>
   <title>Second</title>
   <link>javascript:alert(1)</link>
   <description>Plain &lt;i&gt;text&lt;/i&gt; and &#8217;</description>
   <content:encoded><![CDATA[<p>The <em>full</em> text</p>]]></content:encoded>
   <dc:date>2026-03-17T08:00:00Z</dc:date>
  </item>
 </channel>
</rss>"#;

    const ATOM: &str = r#"<?xml version="1.0"?>
<feed xmlns="http://www.w3.org/2005/Atom">
 <title>An Atom Feed</title>
 <entry>
  <title>Entry one</title>
  <link rel="self" href="https://example.org/self"/>
  <link rel="alternate" href="https://example.org/e1"/>
  <id>urn:uuid:1</id>
  <updated>2026-03-16T14:30:00+02:00</updated>
  <summary>Short</summary>
  <content type="html">&lt;p&gt;Long &lt;b&gt;form&lt;/b&gt;&lt;/p&gt;</content>
 </entry>
</feed>"#;

    #[test]
    fn rss_is_read_to_plain_text_with_its_dates_and_links() {
        let f = parse(RSS.as_bytes()).unwrap();
        assert_eq!(f.title, "Daring & Bold");
        assert_eq!(f.items.len(), 2);
        let one = &f.items[0];
        // a title a link could not be written to is made one that can
        assert_eq!(one.title, "First (post) / 'quoted'");
        assert_eq!(one.link.as_deref(), Some("https://example.org/1"));
        assert_eq!(one.guid, "id-1");
        assert_eq!(one.published.as_deref(), Some("2026-03-16 14:30:00 UTC"));
        assert_eq!(one.text, "Hello world & friends\n\n- one\n- two".replace("\n\n- one", "\n\n- one"), "{:?}", one.text);
        let two = &f.items[1];
        // a link that is not a web address is dropped; the full content wins over the summary; Dublin Core's date is read
        assert_eq!(two.link, None);
        assert_eq!(two.text, "The full text");
        assert_eq!(two.published.as_deref(), Some("2026-03-17 08:00:00 UTC"));
        // with no guid, the item is told apart by what it has
        assert!(!two.guid.is_empty());
    }

    #[test]
    fn atom_is_read_with_its_alternate_link_and_content() {
        let f = parse(ATOM.as_bytes()).unwrap();
        assert_eq!(f.title, "An Atom Feed");
        let e = &f.items[0];
        assert_eq!(e.link.as_deref(), Some("https://example.org/e1"));
        assert_eq!(e.guid, "urn:uuid:1");
        assert_eq!(e.published.as_deref(), Some("2026-03-16 12:30:00 UTC"));
        assert_eq!(e.text, "Long form");
    }

    #[test]
    fn a_hostile_feed_is_refused() {
        let dtd = r#"<?xml version="1.0"?><!DOCTYPE rss [<!ENTITY x "boom">]><rss><channel><title>&x;</title></channel></rss>"#;
        assert!(parse(dtd.as_bytes()).unwrap_err().contains("DTD"));
        let own = r#"<rss><channel><item><title>&nope;</title></item></channel></rss>"#;
        assert!(parse(own.as_bytes()).unwrap_err().contains("entity"));
        // an entity bomb is a DTD
        let bomb = r#"<!DOCTYPE lolz [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;&a;&a;">]><rss><channel><item><title>&b;</title></item></channel></rss>"#;
        assert!(parse(bomb.as_bytes()).is_err());
        assert!(parse(b"<html><body>not a feed</body></html>").unwrap_err().contains("not a feed"));
        assert!(parse(b"").is_err());
        assert!(parse(b"<rss><channel><item><title>x</item></channel></rss>").is_err(), "mismatched tags");
        assert!(parse(b"<rss><channel><item><title>x</title>").unwrap_err().contains("middle") || parse(b"<rss><channel>").is_err());
        let deep = format!("<rss>{}{}</rss>", "<a>".repeat(100), "</a>".repeat(100));
        assert!(parse(deep.as_bytes()).unwrap_err().contains("deeply"));
    }

    #[test]
    fn a_feed_keeps_a_hundred_items_and_each_is_cut_to_size() {
        let mut xml = String::from("<rss><channel><title>T</title>");
        for i in 0..150 {
            xml.push_str(&format!("<item><title>Item {i}</title><guid>g{i}</guid><description>{}</description></item>", "x".repeat(50_000)));
        }
        xml.push_str("</channel></rss>");
        let f = parse(xml.as_bytes()).unwrap();
        assert_eq!(f.items.len(), 100);
        assert!(f.items.iter().all(|i| i.text.chars().count() <= 20_000));
    }

    #[test]
    fn html_becomes_text_and_nothing_in_it_runs() {
        assert_eq!(html_to_text("<p>a</p><p>b</p>"), "a\n\nb");
        assert_eq!(html_to_text("x<script>evil()</script>y<style>p{}</style>z"), "xyz");
        assert_eq!(html_to_text("<!-- hidden --><b>shown</b>"), "shown");
        assert_eq!(html_to_text("a &amp; b &lt;c&gt; &#65;&#x42; &bogus; &"), "a & b <c> AB &bogus; &");
        assert_eq!(html_to_text("<a href=\"javascript:x\">link</a> <img src=x onerror=y>"), "link");
        // a `<` that never closes is text, and multi-byte text next to `&` does not trip the reader
        assert_eq!(html_to_text("1 < 2"), "1 < 2");
        assert_eq!(html_to_text("é&ééééééééé; ü"), "é&ééééééééé; ü");
        // controls and text-reordering characters are dropped
        assert_eq!(html_to_text("a\u{0}b\u{202e}c\u{7}d"), "abcd");
        // what looks like markup after the reading is still only text
        assert_eq!(html_to_text("&lt;script&gt;x&lt;/script&gt;"), "<script>x</script>");
    }

    fn vault() -> Connection {
        crate::db::open_scratch().unwrap()
    }

    fn feed_note(conn: &Connection) -> String {
        write_note(
            conn,
            &NoteIn {
                id: "feed1".into(),
                title: "My Feed".into(),
                content: "notes about it".into(),
                content_type: crate::content_type::NOTE.into(),
                tags: vec!["feed".into()],
                fields: vec![FieldIn { name: "url".into(), text: "https://example.org/feed.xml".into() }, FieldIn { name: "mine".into(), text: "kept".into() }],
            },
        )
        .unwrap();
        "feed1".into()
    }

    fn page(xml: &str) -> Result<Answer, String> {
        Ok(Answer::Page { body: xml.as_bytes().to_vec(), etag: Some("\"abc\"".into()), last_modified: Some("Mon, 16 Mar 2026 14:30:00 GMT".into()), final_url: "https://example.org/feed.xml".into() })
    }

    fn field(conn: &Connection, id: &str, name: &str) -> Option<String> {
        load_note(conn, id).unwrap().unwrap().fields.into_iter().find(|f| f.name == name).map(|f| value_text(&f.text))
    }

    #[test]
    fn a_refresh_makes_plain_text_notes_the_model_cannot_see() {
        let conn = vault();
        let id = feed_note(&conn);
        let job = prepare(&conn, "My Feed").unwrap();
        assert_eq!(job.url, "https://example.org/feed.xml");
        let report = finish(&conn, &job, page(RSS)).unwrap();
        assert_eq!(report, Report { added: 2, seen: 0, message: "2 new items".into() });

        let items: Vec<String> = conn.prepare("SELECT n.id FROM notes n JOIN note_tag t ON t.note_id = n.id WHERE t.tag = 'feed-item' ORDER BY n.title").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(items.len(), 2);
        let n = load_note(&conn, &item_id(&id, "id-1")).unwrap().unwrap();
        assert_eq!(n.title, "First (post) / 'quoted'");
        assert_eq!(n.content_type, crate::content_type::PLAIN, "nothing in it is read as markup");
        assert!(n.content.starts_with("Hello world & friends"));
        assert!(n.tags.contains(&ITEM_TAG.to_string()));
        let f = |name: &str| n.fields.iter().find(|f| f.name == name).map(|f| value_text(&f.text));
        assert_eq!(f("feed").as_deref(), Some("Daring & Bold"));
        assert_eq!(f("link").as_deref(), Some("https://example.org/1"));
        assert_eq!(f("coqui:origin").as_deref(), Some("web:example.org"));
        assert_eq!(f("published").as_deref(), Some("2026-03-16 14:30:00 UTC"));
        assert!(matches!(rana::fields::infer(&n.fields.iter().find(|f| f.name == "published").unwrap().text), rana::fields::FieldValue::Time { .. }), "it is a time field, not text");
        // no model or MCP client is given it unless the user says so
        assert!(f("coqui:permissions").is_none());
        // the date is a date: a time field, not text
        assert!(matches!(rana::fields::infer("2026-03-16 14:30:00 UTC"), rana::fields::FieldValue::Time { .. }));

        // the feed note keeps what was in it, and says when and what the server said
        let feed = load_note(&conn, &id).unwrap().unwrap();
        assert_eq!(feed.content, "notes about it");
        assert_eq!(field(&conn, &id, "mine").as_deref(), Some("kept"));
        assert!(moment_of(&field(&conn, &id, "feed.fetched").unwrap()).is_some());
        assert_eq!(field(&conn, &id, "feed.etag").as_deref(), Some("\"abc\""), "the server's own quotes come back as they were sent");
        assert!(field(&conn, &id, "feed.error").is_none());
    }

    #[test]
    fn a_second_refresh_adds_only_what_is_new_and_leaves_what_the_user_did() {
        let conn = vault();
        let id = feed_note(&conn);
        let job = prepare(&conn, &id).unwrap();
        finish(&conn, &job, page(RSS)).unwrap();
        // the user tags one of them
        let item = item_id(&id, "id-1");
        let mut n = load_note(&conn, &item).unwrap().unwrap();
        n.tags.push("read".into());
        crate::note::write_note(&conn, &NoteIn { id: n.id.clone(), title: n.title.clone(), content: n.content.clone(), content_type: n.content_type.clone(), tags: n.tags.clone(), fields: n.fields.iter().map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect() }).unwrap();
        let more = RSS.replace("</channel>", "<item><title>Third</title><guid>id-3</guid></item></channel>");
        let again = Job { etag: None, modified: None, ..job.clone() };
        let report = finish(&conn, &again, page(&more)).unwrap();
        assert_eq!((report.added, report.seen), (1, 2), "{report:?}");
        assert!(load_note(&conn, &item).unwrap().unwrap().tags.contains(&"read".to_string()), "what the user did is kept");
    }

    #[test]
    fn it_is_not_fetched_again_at_once_and_a_failure_is_written_on_the_feed() {
        let conn = vault();
        let id = feed_note(&conn);
        let job = prepare(&conn, &id).unwrap();
        let err = finish(&conn, &job, Err("the server answered 500".into())).unwrap_err();
        assert_eq!(err, "the server answered 500");
        assert_eq!(field(&conn, &id, "feed.error").as_deref(), Some("the server answered 500"));
        assert!(prepare(&conn, &id).unwrap_err().contains("a moment ago"));
        // a feed that is not one is a failure too, and imports nothing
        let conn2 = vault();
        let id2 = feed_note(&conn2);
        let job2 = prepare(&conn2, &id2).unwrap();
        assert!(finish(&conn2, &job2, page("<html></html>")).is_err());
        assert!(field(&conn2, &id2, "feed.error").unwrap().contains("not a feed"));
        // not modified is not an error
        let conn3 = vault();
        let id3 = feed_note(&conn3);
        let job3 = prepare(&conn3, &id3).unwrap();
        assert_eq!(finish(&conn3, &job3, Ok(Answer::NotModified)).unwrap().added, 0);
    }

    #[test]
    fn a_note_with_no_url_is_not_a_feed_and_titles_that_clash_are_told_apart() {
        let conn = vault();
        write_note(&conn, &NoteIn { id: "plain".into(), title: "Plain".into(), content: "".into(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields: vec![] }).unwrap();
        assert!(prepare(&conn, "Plain").unwrap_err().contains("no url"));
        assert!(prepare(&conn, "Nothing").is_err());
        // a note of the user's already has the title an item has, and two items share one
        let id = feed_note(&conn);
        write_note(&conn, &NoteIn { id: "mine".into(), title: "Same".into(), content: "mine".into(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields: vec![] }).unwrap();
        let xml = "<rss><channel><title>F</title><item><title>Same</title><guid>a</guid></item><item><title>Same</title><guid>b</guid></item></channel></rss>";
        let report = finish(&conn, &prepare(&conn, &id).unwrap(), page(xml)).unwrap();
        assert_eq!(report.added, 2);
        assert_eq!(load_note(&conn, "mine").unwrap().unwrap().content, "mine", "the user's own note is not touched");
        let titles: Vec<String> = conn.prepare("SELECT title FROM notes WHERE id LIKE 'feed:%' ORDER BY title").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(titles.len(), 2);
        assert_ne!(titles[0], titles[1]);
    }
}

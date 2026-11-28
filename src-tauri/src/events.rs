//! Coqui's events: what the backend says has happened or should be shown, in one shape, on one channel.
//!
//! An event is a topic and a payload of plain data. The page listens on a single channel (`CHANNEL`) and hands each event to
//! whoever asked for its topic (see `ui/events.js`), so a new kind of event is a topic and a payload, not another listener.
//!
//! The first topic is `display`: a script asks for something to be shown, and the page shows it.

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Runtime};

/// The one channel the page listens on for events.
pub const CHANNEL: &str = "coqui:event";

/// The topic of a request to show something (`(display :toast "...")`).
pub const DISPLAY: &str = "display";

/// The topic for Chromium CDP connection/tab status updates.
pub const CHROMIUM: &str = "chromium";

/// The topic for out-of-band vault note mutations (e.g. MCP writes).
pub const VAULT: &str = "vault";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Event {
    pub topic: String,
    pub payload: Value,
}

impl Event {
    /// A toast: text shown briefly near a point. With no `x` and `y` the page puts it at the pointer; `x` and `y` are in pixels
    /// from the top left of the window.
    pub fn toast(text: &str, at: Option<(f64, f64)>) -> Event {
        let payload = match at {
            Some((x, y)) => json!({ "kind": "toast", "text": text, "x": x, "y": y }),
            None => json!({ "kind": "toast", "text": text }),
        };
        Event { topic: DISPLAY.into(), payload }
    }

    /// A message for the modeline's toast: `text` as written, `html` that text read as inline markup (bold, italic and the rest,
    /// through the same allowlisted writer as a page), and how many seconds it stays (`None` is the page's usual; `Some(0.0)` is until
    /// the next one).
    pub fn modeline_toast(text: &str, html: &str, seconds: Option<f64>) -> Event {
        let mut payload = json!({ "kind": "modeline-toast", "text": text, "html": html });
        if let Some(seconds) = seconds {
            payload["seconds"] = json!(seconds);
        }
        Event { topic: DISPLAY.into(), payload }
    }

    /// Notify the UI that the Chromium CDP connection or tab list changed.
    pub fn chromium(payload: Value) -> Event {
        Event { topic: CHROMIUM.into(), payload }
    }

    /// An MCP client wrote a note: which, its title, and what it did (`created`, `appended`, `edited`, `deleted`). The page
    /// refreshes what shows it, and says so in the modeline.
    pub fn written_by_client(note_id: &str, title: &str, action: &str) -> Event {
        Event { topic: VAULT.into(), payload: json!({ "noteId": note_id, "title": title, "action": action, "by": "mcp" }) }
    }
}

/// Tell the page. An event nobody is listening for is simply not seen.
pub fn emit<R: Runtime>(app: &AppHandle<R>, event: &Event) {
    let _ = app.emit(CHANNEL, event);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_modeline_toast_carries_its_text_and_html_and_a_duration_only_if_given() {
        let e = Event::modeline_toast("a **b**", "a <strong>b</strong>", None);
        assert_eq!(e.payload, json!({ "kind": "modeline-toast", "text": "a **b**", "html": "a <strong>b</strong>" }));
        let e = Event::modeline_toast("hi", "hi", Some(2.5));
        assert_eq!(e.payload["seconds"], json!(2.5));
    }

    #[test]
    fn a_toast_is_a_display_event_with_its_text_and_a_place_only_if_it_was_given_one() {
        let e = Event::toast("Hello, world!", None);
        assert_eq!(e.topic, "display");
        assert_eq!(e.payload, json!({ "kind": "toast", "text": "Hello, world!" }));
        let e = Event::toast("Hello, world!", Some((100.0, 300.0)));
        assert_eq!(e.payload, json!({ "kind": "toast", "text": "Hello, world!", "x": 100.0, "y": 300.0 }));
    }

    #[test]
    fn a_note_a_client_wrote_says_which_its_title_and_what_was_done() {
        let e = Event::written_by_client("n1", "Groceries", "created");
        assert_eq!(e.topic, "vault");
        assert_eq!(e.payload, json!({ "noteId": "n1", "title": "Groceries", "action": "created", "by": "mcp" }));
    }

    #[test]
    fn the_page_gets_the_topic_and_the_payload_as_they_are() {
        let sent = serde_json::to_value(Event::toast("hi", None)).unwrap();
        assert_eq!(sent, json!({ "topic": "display", "payload": { "kind": "toast", "text": "hi" } }));
    }
}

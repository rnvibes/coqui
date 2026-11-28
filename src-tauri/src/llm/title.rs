//! A chat titled by its model, from what was said.

use super::*;

pub(super) const TITLE_PROMPT: &str = "You give a conversation its title. Answer with the title alone: two to seven words, in the language of the conversation, with no quotation marks and no full stop at the end.";

/// How much of each turn, and of the conversation, the model is given to title it by.
pub(super) const TITLE_TURN: usize = 1_200;

pub(super) const TITLE_TALK: usize = 8_000;

pub(super) const TITLE_LENGTH: usize = 80;

/// What was said in a chat, for its title: nothing if nothing was.
pub(super) fn talk_of(content: &str) -> String {
    let mut out = String::new();
    for m in parse_conversation(content) {
        let (who, text) = match &m {
            Message::User { text, .. } => ("User", text),
            Message::Model { text, .. } => ("Model", text),
            _ => continue,
        };
        if text.trim().is_empty() {
            continue;
        }
        out.push_str(&format!("{who}: {}\n\n", text.trim().chars().take(TITLE_TURN).collect::<String>()));
    }
    out.chars().take(TITLE_TALK).collect::<String>().trim().to_string()
}

/// The title in a model's answer: its first line, without what models put around one, and what a title cannot hold.
pub(super) fn title_in(answer: &str) -> Option<String> {
    let line = answer.lines().map(str::trim).find(|l| !l.is_empty())?;
    let around = |c: char| c.is_whitespace() || "#*_`\"'\u{201c}\u{201d}\u{2018}\u{2019}".contains(c);
    let line = line.trim_matches(around);
    let line = match line.get(..6) {
        Some(p) if p.eq_ignore_ascii_case("title:") => &line[6..],
        _ => line,
    };
    let line: String = line.chars().map(|c| if c.is_control() || "|[]{}<>\"@".contains(c) { ' ' } else { c }).collect();
    let line = line.replace("::", ":");
    let words: Vec<&str> = line.split_whitespace().collect();
    let mut title = String::new();
    for w in words {
        if !title.is_empty() && title.chars().count() + 1 + w.chars().count() > TITLE_LENGTH {
            break;
        }
        if !title.is_empty() {
            title.push(' ');
        }
        title.push_str(w);
    }
    let title: String = title.chars().take(TITLE_LENGTH).collect();
    let title = title.trim_matches(around).trim_end_matches('.').trim().to_string();
    (!title.is_empty()).then_some(title)
}

/// Have the model of a chat title it. `ask` is not called for a chat with nothing in it, which keeps its title, as one that
/// was renamed while the model was asked does.
pub(super) fn title_chat(session: &Mutex<Option<crate::vault::Session>>, note_id: &str, ask: impl FnOnce(&crate::model_note::Choice, &str) -> Result<String, String>) -> Result<NoteOut, String> {
    let chat = |conn: &rusqlite::Connection| {
        let note = load_note(conn, note_id)?.ok_or("chat note not found")?;
        (note.content_type == crate::content_type::LLM).then_some(note).ok_or_else(|| "that note is not a chat".to_string())
    };
    let (before, choice, talk) = {
        let guard = crate::vault::hold(&session);
        let conn = &guard.as_ref().ok_or_else(crate::note::no_vault)?.conn;
        let note = chat(conn)?;
        let talk = talk_of(&note.content);
        if talk.is_empty() {
            return Ok(note);
        }
        let choice = crate::model_note::choose(conn, &crate::model_note::with_settings(conn, &note)?)?;
        (note.title, choice, talk)
    };
    // no lock is held while the model works
    let title = title_in(&ask(&choice, &talk)?).ok_or("the model gave no title")?;
    let guard = crate::vault::hold(&session);
    let conn = &guard.as_ref().ok_or_else(crate::note::no_vault)?.conn;
    let note = chat(conn)?;
    if note.title != before || title == before {
        return Ok(note);
    }
    crate::note::bind_set(conn, note_id, "title", &crate::import::free_title(conn, &title)?)
}

#[tauri::command]
pub async fn chat_title(state: crate::session::VaultState, note_id: String) -> Result<NoteOut, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        title_chat(&session, &note_id, |choice, talk| complete_once(choice, TITLE_PROMPT, &format!("Title this conversation:\n\n{talk}"), 64, Some(false)))
    })
    .await
    .map_err(|e| format!("llm task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_is_what_the_model_said_without_its_trimmings() {
        for (answer, want) in [
            ("The Benefits of Tea", Some("The Benefits of Tea")),
            ("\n\n**Title: \"Tea & Health.\"**\nmore", Some("Tea & Health")),
            ("# \u{201c}T\u{e9}\u{201d}", Some("T\u{e9}")),
            ("a::b [c] {{d}} @x", Some("a:b c d x")),
            ("   \n\"\"", None),
            ("", None),
        ] {
            assert_eq!(title_in(answer).as_deref(), want, "{answer:?}");
        }
        let long = title_in(&"word ".repeat(60)).unwrap();
        assert!(long.chars().count() <= TITLE_LENGTH && long.ends_with("word"), "{long}");
        assert_eq!(title_in(&"\u{e9}".repeat(200)).unwrap().chars().count(), TITLE_LENGTH);
    }

    #[test]
    fn a_chat_is_titled_by_its_model_only_if_something_was_said() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        let id = open_chat_in(&conn).unwrap().id;
        let session = Mutex::new(Some(crate::vault::Session { conn, path: None, pages: Default::default(), last_viewed_file: None, safe_mode: false, open: Default::default() }));
        let title = || load_note(&crate::vault::hold(&session).as_ref().unwrap().conn, &id).unwrap().unwrap().title;
        let bind = |prop: &str, text: &str| {
            let guard = crate::vault::hold(&session);
            crate::note::bind_set(&guard.as_ref().unwrap().conn, &id, prop, text).unwrap();
        };
        let was = title();
        // nothing was said: the model is not asked, and need not be there
        for content in ["", "  \n", ">\n> \n"] {
            bind("content", content);
            assert_eq!(title_chat(&session, &id, |_, _| panic!("asked")).unwrap().title, was, "{content:?}");
        }
        bind("content", &append_assistant_post(&append_user_post("", "why tea?"), "It is good."));
        assert!(title_chat(&session, &id, |_, _| panic!("asked")).unwrap_err().contains("no model set"));
        let file = std::env::temp_dir().join(format!("coqui-title-{}.gguf", uuid::Uuid::new_v4()));
        std::fs::write(&file, "x").unwrap();
        bind("fields.model", &file.to_string_lossy());
        let asked = title_chat(&session, &id, |_, talk| {
            assert!(talk.contains("User: why tea?") && talk.contains("Model: It is good."), "{talk}");
            assert!(session.try_lock().is_ok(), "no lock is held while the model works");
            Ok("Why Tea".into())
        });
        assert_eq!((asked.unwrap().title.as_str(), title().as_str()), ("Why Tea", "Why Tea"));
        // the same again, one that is taken, an answer with none, and a chat renamed meanwhile
        assert_eq!(title_chat(&session, &id, |_, _| Ok("Why Tea".into())).unwrap().title, "Why Tea");
        assert_eq!(title_chat(&session, &id, |_, _| Ok(crate::llm::CHAT_TEMPLATE.into())).unwrap().title, ":/template/chat");
        assert!(title_chat(&session, &id, |_, _| Ok("\n".into())).unwrap_err().contains("no title"));
        let kept = title_chat(&session, &id, |_, _| {
            bind("title", "Mine");
            Ok("Theirs".into())
        });
        assert_eq!(kept.unwrap().title, "Mine");
        let other = open_chat_in(&crate::vault::hold(&session).as_ref().unwrap().conn).unwrap();
        assert_eq!(title_chat(&session, &id, |_, _| Ok(other.title.clone())).unwrap().title, format!("{} (2)", other.title));
        assert!(title_chat(&session, "builtin:template-chat", |_, _| panic!("asked")).is_err());
        let _ = std::fs::remove_file(&file);
    }
}

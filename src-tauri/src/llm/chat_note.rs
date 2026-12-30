//! The chat note: made from the template, and its text, with the questions, the answers and what the model did between.

use super::*;

/// What a new chat note is set to, instead of what the chat template says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChatOverrides {
    pub max_tokens: Option<u32>,
    pub context_window: Option<u32>,
    pub system_prompt: Option<String>,
    pub model: Option<String>,
}

impl ChatOverrides {
    pub fn is_empty(&self) -> bool {
        *self == ChatOverrides::default()
    }
}

/// The note a new chat is cloned from.
pub const CHAT_TEMPLATE: &str = "@:/template/chat";

pub fn chat_title_now() -> String {
    let now = jiff::Zoned::now();
    format!("Chat {}", now.strftime("%Y-%m-%d-%H:%M"))
}

/// What a chat a REPL owns is called: `Chat-REPL-YYYY-MM-DD-HH:MM`, made unique by the caller.
pub fn repl_chat_title_now() -> String {
    format!("Chat-REPL-{}", jiff::Zoned::now().strftime("%Y-%m-%d-%H:%M"))
}

/// The tag every chat a REPL owns has, beside `llm`: what kind of chat it is. Which REPL owns it is `repl.owner`.
pub const REPL_TAG: &str = "repl";

/// Open (or create) the `Chat YYYY-MM-DD-HH:MM` note with `vnd.coqui-llm` and default chat fields.
pub fn open_chat_in(conn: &Connection) -> Result<NoteOut, String> {
    // the chat template's `coqui:title` says how a new chat is titled; without one (or if it fails) it is `Chat <time>`
    let title = crate::template::title_for(conn, CHAT_TEMPLATE).ok().flatten().unwrap_or_else(chat_title_now);
    if let Ok(id) = find_note_id(conn, &title) {
        return load_note(conn, &id)?.ok_or_else(|| "chat note is gone".to_string());
    }
    // a chat starts as a clone of the chat template, so what it is set to there is what every new chat begins with;
    // a vault where the template was deleted falls back to the shipped values
    if find_note_id(conn, CHAT_TEMPLATE).is_ok() {
        return crate::template::new_from_template_in(conn, CHAT_TEMPLATE, &title);
    }
    default_chat_in(conn, &title)
}

/// A chat made from the shipped values, for a vault where the chat template was deleted.
pub(super) fn default_chat_in(conn: &Connection, title: &str) -> Result<NoteOut, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let fields = std::iter::once(("icon", "icon:chat-dots"))
        .chain(CHAT_FIELDS.iter().copied())
        .map(|(name, text)| FieldIn { name: name.to_string(), text: text.to_string() })
        .collect();
    write_note(
        conn,
        &NoteIn {
            id: id.clone(),
            title: title.to_string(),
            content: String::new(),
            content_type: crate::content_type::LLM.to_string(),
            tags: vec!["llm".to_string()],
            fields,
        },
    )?;
    load_note(conn, &id)?.ok_or_else(|| "chat note is gone".to_string())
}

/// The newest chat a REPL made (the one with its id in `repl.owner`), if it is still there.
pub fn owned_chat(conn: &Connection, owner: &str) -> Result<Option<NoteOut>, String> {
    use rusqlite::OptionalExtension;
    let id: Option<String> = conn
        .query_row(
            "SELECT n.id FROM notes n JOIN note_field f ON f.note_id = n.id
             WHERE n.content_type = ?1 AND f.name = ?2 AND f.value_text = ?3 ORDER BY n.modified DESC, n.created DESC LIMIT 1",
            rusqlite::params![crate::content_type::LLM, FIELD_OWNER, owner],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    match id {
        Some(id) => load_note(conn, &id),
        None => Ok(None),
    }
}

/// Whether a chat's conversation fills most of its context window, so that asking in it again would soon not fit: about
/// three characters of the note for a token, against 70% of `context-window`. The note holds the thinking and tool calls as
/// well as the conversation, so this errs on the side of an earlier new chat.
pub fn is_nearly_full(conn: &Connection, chat: &NoteOut) -> bool {
    let text = crate::model_note::setting(conn, chat, FIELD_CONTEXT_WINDOW).unwrap_or_default();
    let window = whole(&text, DEFAULT_CONTEXT_WINDOW, 512) as usize;
    chat.content.chars().count() / 3 > window * 7 / 10
}

/// A new chat note, always a fresh one: a clone of the chat template (or the shipped values, if it is gone), titled `title`
/// or as the template's `coqui:title` says (made unique), and set to what `overrides` give. One a REPL owns (`owner`) is
/// `Chat-REPL-...` (made unique), tagged `repl`, and has the REPL's id in `repl.owner`.
pub fn new_chat_in(conn: &Connection, title: Option<&str>, overrides: &ChatOverrides, owner: Option<&str>) -> Result<NoteOut, String> {
    let title = match title.map(str::trim).filter(|t| !t.is_empty()) {
        Some(given) => {
            if find_note_id(conn, given).is_ok() {
                return Err(format!("there is already a note titled \"{given}\""));
            }
            given.to_string()
        }
        None if owner.is_some() => crate::template::unique_title(conn, &repl_chat_title_now())?,
        None => {
            let base = crate::template::title_for(conn, CHAT_TEMPLATE).ok().flatten().unwrap_or_else(chat_title_now);
            crate::template::unique_title(conn, &base)?
        }
    };
    let made = if find_note_id(conn, CHAT_TEMPLATE).is_ok() { crate::template::new_from_template_in(conn, CHAT_TEMPLATE, &title)? } else { default_chat_in(conn, &title)? };
    if overrides.is_empty() && owner.is_none() {
        return Ok(made);
    }
    let mut fields: Vec<FieldIn> = made.fields.iter().map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect();
    let mut set = |name: &str, text: String| match fields.iter_mut().find(|f| f.name == name) {
        Some(f) => f.text = text,
        None => fields.push(FieldIn { name: name.to_string(), text }),
    };
    if let Some(n) = overrides.max_tokens {
        set(FIELD_MAX_TOKENS, n.to_string());
    }
    if let Some(n) = overrides.context_window {
        set(FIELD_CONTEXT_WINDOW, n.to_string());
    }
    if let Some(t) = &overrides.system_prompt {
        set(FIELD_SYSTEM_PROMPT, t.clone());
    }
    if let Some(m) = &overrides.model {
        set(FIELD_MODEL, m.clone());
    }
    if let Some(o) = owner {
        set(FIELD_OWNER, o.to_string());
    }
    let mut tags = made.tags.clone();
    if owner.is_some() && !tags.iter().any(|t| t == REPL_TAG) {
        tags.push(REPL_TAG.to_string());
    }
    write_note(conn, &NoteIn { id: made.id.clone(), title: made.title.clone(), content: made.content.clone(), content_type: made.content_type.clone(), tags, fields })?;
    load_note(conn, &made.id)?.ok_or_else(|| "chat note is gone".to_string())
}

#[tauri::command]
pub fn render_chat_markdown(content: String) -> String {
    crate::node::to_html(&crate::markdown::to_node_chat(&content))
}

#[tauri::command(async)]
pub fn open_chat(state: crate::session::VaultState) -> Result<NoteOut, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    open_chat_in(&session.conn)
}

/// What the model has given so far, as the chat note holds an answer: its thinking in a `<thought>` block, then the reply.
pub(super) fn partial_post(thought: &str, reply: &str) -> String {
    let reply = crate::audit::audit(reply).text;
    let reply = reply.as_str();
    match (thought.trim().is_empty(), reply.trim().is_empty()) {
        (true, _) => reply.trim().to_string(),
        (false, true) => format!("<thought>\n{}\n</thought>", thought.trim()),
        (false, false) => format!("<thought>\n{}\n</thought>\n\n{}", thought.trim(), reply.trim()),
    }
}

/// An answer being written into a chat note as it comes: the note's text as it was last written, and where the answer is in
/// it. Each write puts the answer in the place of the last one and leaves the rest of the note as it is by then, so what
/// something else (an MCP client, a script, the page) wrote in the note meanwhile stays.
pub(super) struct Streamed {
    text: String,
    answer: std::ops::Range<usize>,
}

impl Streamed {
    /// Nothing is answered yet: `text` is the note with the user's post added.
    pub(super) fn after(text: String) -> Streamed {
        let end = text.len();
        Streamed { text, answer: end..end }
    }

    /// Where the answer last written is in the note's text as it is `now`. None if the answer itself was changed.
    fn find(&self, now: &str) -> Option<std::ops::Range<usize>> {
        let (start, end) = (self.answer.start, self.answer.end);
        // as it was up to the end of the answer: whatever changed is after it
        if now.starts_with(&self.text[..end]) {
            return Some(start..end);
        }
        // as it was from the start of the answer: whatever changed is before it
        if now.ends_with(&self.text[start..]) {
            let start = now.len() - (self.text.len() - start);
            return Some(start..start + self.answer.len());
        }
        // changed on both sides: the answer is where its text stands alone, if that is one place
        let answer = &self.text[start..end];
        if answer.is_empty() {
            return None;
        }
        let alone = |at: usize| {
            let (before, after) = (&now[..at], &now[at + answer.len()..]);
            (before.is_empty() || before.ends_with("\n\n")) && (after.is_empty() || after.starts_with('\n'))
        };
        let mut places = now.match_indices(answer).map(|(at, _)| at).filter(|at| alone(*at));
        let at = places.next()?;
        places.next().is_none().then(|| at..at + answer.len())
    }

    /// The note's text as it is `now`, with `body` for the answer. An answer someone changed is theirs, and is left: the new
    /// one goes at the end.
    fn put(&self, now: &str, body: &str) -> Streamed {
        let at = self.find(now).unwrap_or(now.len()..now.len());
        let mut text = append_assistant_post(&now[..at.start], body);
        let end = text.len();
        let after = now[at.end..].trim_start_matches(['\r', '\n']);
        if !after.trim().is_empty() {
            text.push_str("\n\n");
            text.push_str(after);
        }
        Streamed { answer: end - body.trim().len()..end, text }
    }

    /// Write `body` into the note as the answer so far, or the whole of it.
    pub(super) fn write(&mut self, conn: &Connection, note_id: &str, body: &str) -> Result<(), String> {
        let note = load_note(conn, note_id)?.ok_or_else(|| "chat note not found".to_string())?;
        let next = self.put(&note.content, body);
        write_note(conn, &note_to_in(&note, next.text.clone()))?;
        *self = next;
        Ok(())
    }
}

pub(super) fn append_user_post(existing: &str, body: &str) -> String {
    let mut out = existing.trim_end().to_string();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    let quoted = body
        .trim()
        .lines()
        .map(|l| if l.trim().is_empty() { ">".to_string() } else { format!("> {l}") })
        .collect::<Vec<_>>()
        .join("\n");
    out.push_str(&quoted);
    out
}

pub(super) fn append_assistant_post(existing: &str, body: &str) -> String {
    let mut out = existing.trim_end().to_string();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(body.trim());
    out
}

/// An answer that was all thought and tool calls, as the model is given it, so that questions and answers still alternate.
pub(super) const NO_REPLY: &str = "(no reply)";

/// Parse `> ...` user blockquote turns and assistant Rana replies from a `vnd.note-chat` note. What the model thought and
/// the tool calls it made (`<thought>` and `<tool>` blocks, each beginning a line) are kept in the note but left out here:
/// this is what the model is given back of the conversation, and they would fill its context with what it did not say.
pub fn parse_conversation(content: &str) -> Vec<Message> {
    let mut messages = Vec::new();
    let mut current_role: Option<&str> = None;
    let mut buf: Vec<String> = Vec::new();
    // the end of the block being left out, and whether one was left out of this answer
    let mut skipping: Option<&str> = None;
    let mut after_old_tool = false;
    let mut cut = false;

    let flush = |role: Option<&str>, lines: &mut Vec<String>, cut: &mut bool, out: &mut Vec<Message>| {
        let was_cut = std::mem::take(cut);
        let Some(r) = role else {
            lines.clear();
            return;
        };
        let text = lines.join("\n").trim().to_string();
        lines.clear();
        match r {
            "user" if !text.is_empty() => out.push(Message::user(text)),
            "assistant" if !text.is_empty() => out.push(Message::model(text)),
            "assistant" if was_cut => out.push(Message::model(NO_REPLY.to_string())),
            _ => {}
        }
    };

    for line in content.lines() {
        if let Some(end) = skipping {
            if line.contains(end) {
                skipping = None;
                after_old_tool = end == "**tool call end**";
            }
            continue;
        }
        // the form before `<tool>` closed each call with a rule
        if std::mem::take(&mut after_old_tool) && line.trim() == "<hr />" {
            continue;
        }
        if let Some(end) = record_end(line) {
            if current_role != Some("assistant") {
                flush(current_role, &mut buf, &mut cut, &mut messages);
                current_role = Some("assistant");
            }
            cut = true;
            let opened = line.trim_start();
            let rest = opened.find('>').map_or("", |at| &opened[at + 1..]);
            if !rest.contains(end) {
                skipping = Some(end);
            } else {
                after_old_tool = end == "**tool call end**";
            }
            continue;
        }
        let trimmed = line.trim_start();
        if let Some(after) = trimmed.strip_prefix('>') {
            let unquoted = after.strip_prefix(' ').unwrap_or(after);
            if current_role != Some("user") {
                flush(current_role, &mut buf, &mut cut, &mut messages);
                current_role = Some("user");
            }
            buf.push(unquoted.to_string());
        } else if trimmed.is_empty() && current_role == Some("user") {
            flush(current_role, &mut buf, &mut cut, &mut messages);
            current_role = Some("assistant");
        } else {
            if current_role.is_none() && trimmed.is_empty() {
                continue;
            }
            if current_role != Some("assistant") {
                flush(current_role, &mut buf, &mut cut, &mut messages);
                current_role = Some("assistant");
            }
            buf.push(line.to_string());
        }
    }
    flush(current_role, &mut buf, &mut cut, &mut messages);
    messages
}

pub(super) fn html_escape_code(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The tool calls of an answer, as the chat note keeps them: each a `<tool>` block of its own, so that it is kept and shown
/// but not given back to the model as what it said (`parse_conversation` leaves it out).
pub(super) fn format_tool_calls_markdown(records: &[ToolCallRecord]) -> String {
    let mut out = String::new();
    for rec in records {
        let payload = if rec.args.is_empty() {
            format!("{}() -> {}", rec.name, rec.output)
        } else {
            format!("{}({}) -> {}", rec.name, rec.args, rec.output)
        };
        out.push_str(&format!("<tool name=\"{}\">\n<code>", html_escape_code(&rec.name).replace('"', "&quot;")));
        out.push_str(&html_escape_code(&payload));
        out.push_str("</code>\n</tool>\n\n");
    }
    out
}

/// The end of the block a chat note's line begins, outside a question: the model's thought, a tool call, or a tool call
/// in the form kept before `<tool>`.
pub(super) fn record_end(line: &str) -> Option<&'static str> {
    let line = line.trim_start();
    if line.starts_with("<thought>") {
        Some("</thought>")
    } else if line.starts_with("<tool>") || line.starts_with("<tool ") {
        Some("</tool>")
    } else if line.starts_with("**tool call begin**") {
        Some("**tool call end**")
    } else {
        None
    }
}

pub(super) fn note_to_in(note: &NoteOut, content: String) -> NoteIn {
    NoteIn {
        id: note.id.clone(),
        title: note.title.clone(),
        content,
        content_type: note.content_type.clone(),
        tags: note.tags.clone(),
        fields: note
            .fields
            .iter()
            .map(|f| FieldIn {
                name: f.name.clone(),
                text: f.text.clone(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_model_has_given_so_far_is_written_after_the_users_post_and_replaced_by_the_answer() {
        let conn = crate::db::open_scratch().unwrap();
        let chat = open_chat_in(&conn).unwrap();
        let base = append_user_post("", "Why is the sky blue?");
        write_note(&conn, &note_to_in(&chat, base.clone())).unwrap();
        assert_eq!(partial_post("", ""), "");
        assert_eq!(partial_post("hm", ""), "<thought>\nhm\n</thought>");
        assert_eq!(partial_post("hm", "Because"), "<thought>\nhm\n</thought>\n\nBecause");
        assert_eq!(partial_post("", "Because"), "Because");
        let mut streamed = Streamed::after(base.clone());
        streamed.write(&conn, &chat.id, &partial_post("Let me think about", "")).unwrap();
        let mid = load_note(&conn, &chat.id).unwrap().unwrap().content;
        assert_eq!(mid, "> Why is the sky blue?\n\n<thought>\nLet me think about\n</thought>");
        streamed.write(&conn, &chat.id, &partial_post("Let me think about scattering.", "Because of Rayleigh")).unwrap();
        assert!(load_note(&conn, &chat.id).unwrap().unwrap().content.ends_with("</thought>\n\nBecause of Rayleigh"));
        // each write is in the place of the last, so the note holds one answer, and the whole of it is written the same way
        streamed.write(&conn, &chat.id, "<thought>\ndone\n</thought>\n\nBecause of Rayleigh scattering.").unwrap();
        let fin = load_note(&conn, &chat.id).unwrap().unwrap().content;
        assert_eq!(fin, "> Why is the sky blue?\n\n<thought>\ndone\n</thought>\n\nBecause of Rayleigh scattering.");
    }

    /// A chat with the post `> Q`, answered `One` so far, then changed by `edit`, then answered `One two` and `One two three.`
    fn edited_while_answered(edit: impl Fn(&str) -> String) -> String {
        let conn = crate::db::open_scratch().unwrap();
        let chat = open_chat_in(&conn).unwrap();
        let content = || load_note(&conn, &chat.id).unwrap().unwrap().content;
        write_note(&conn, &note_to_in(&chat, "> Q".into())).unwrap();
        let mut streamed = Streamed::after("> Q".into());
        streamed.write(&conn, &chat.id, "One").unwrap();
        write_note(&conn, &note_to_in(&chat, edit(&content()))).unwrap();
        streamed.write(&conn, &chat.id, "One two").unwrap();
        streamed.write(&conn, &chat.id, "One two three.").unwrap();
        content()
    }

    #[test]
    fn what_is_written_in_a_chat_while_it_is_answered_stays() {
        assert_eq!(edited_while_answered(|t| t.to_string()), "> Q\n\nOne two three.");
        // after the answer, even text that begins as the answer does
        assert_eq!(edited_while_answered(|t| format!("{t}\n\nOne more note")), "> Q\n\nOne two three.\n\nOne more note");
        // before it
        assert_eq!(edited_while_answered(|t| format!("Intro é\n\n{t}")), "Intro é\n\n> Q\n\nOne two three.");
        // on both sides
        assert_eq!(edited_while_answered(|t| format!("Intro\n\n{t}\n\nAfter")), "Intro\n\n> Q\n\nOne two three.\n\nAfter");
        // an answer that was itself changed is kept as it was changed, and the model's goes after it, once
        assert_eq!(edited_while_answered(|t| t.replace("One", "Mine")), "> Q\n\nMine\n\nOne two three.");
    }

    #[test]
    fn what_is_written_in_a_chat_before_the_first_of_its_answer_stays() {
        let first = |now: &str| Streamed::after("> Q".into()).put(now, "A").text;
        assert_eq!(first("> Q\n\nadded"), "> Q\n\nA\n\nadded");
        assert_eq!(first("Intro\n\n> Q"), "Intro\n\n> Q\n\nA");
    }

    #[test]
    fn opens_chat_note_with_expected_defaults() {
        let conn = crate::db::open_scratch().unwrap();
        let note = open_chat_in(&conn).unwrap();
        assert!(note.title.starts_with("Chat "), "unexpected title: {}", note.title);
        assert_eq!(note.content_type, crate::content_type::LLM);
        assert_eq!(note.tags, vec!["llm"]);
        let set = crate::model_note::with_settings(&conn, &note).unwrap();
        assert_eq!(field_str(&set, FIELD_CONTEXT_WINDOW), "32768");
        assert_eq!(field_str(&set, FIELD_MAX_TOKENS), "8192");
        assert_eq!(field_str(&note, FIELD_SYSTEM_PROMPT), DEFAULT_SYSTEM_PROMPT);
        assert_eq!((field_str(&set, FIELD_MODEL), field_str(&set, FIELD_MMPROJ), field_str(&set, "top-p")), ("", "", ""));
    }

    #[test]
    fn the_chat_template_and_a_new_chat_show_every_field_a_chat_reads() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        let template = load_note(&conn, "builtin:template-chat").unwrap().unwrap();
        let meta = ["coqui:system", "coqui:system-icon", "label", "coqui:creates", "coqui:title", "icon"];
        let mut listed: Vec<(&str, &str)> = template.fields.iter().filter(|f| !meta.contains(&f.name.as_str())).map(|f| (f.name.as_str(), f.text.as_str())).collect();
        let mut want = CHAT_FIELDS.to_vec();
        listed.sort();
        want.sort();
        assert_eq!(listed, want, "the template ships CHAT_FIELDS");
        assert_eq!(field_str(&template, FIELD_TOOL_ROUNDS), DEFAULT_TOOL_ROUNDS.to_string());
        let chat = open_chat_in(&conn).unwrap();
        assert_eq!((shell_of(&chat), tool_rounds_of(&chat), effort_of(&chat)), (Shell::Off, Some(DEFAULT_TOOL_ROUNDS), Effort::Template));
        assert_eq!(parse_u32_field(&chat, FIELD_THINKING_BUDGET, DEFAULT_THINKING_BUDGET, 0), DEFAULT_THINKING_BUDGET);
        // a blank one is the model's own, and then the default
        let set = crate::model_note::with_settings(&conn, &chat).unwrap();
        assert_eq!((field_str(&set, FIELD_CONTEXT_WINDOW), field_str(&set, FIELD_MAX_TOKENS)), ("32768", "8192"));
        // with the template gone, a chat starts the same
        let fallback = default_chat_in(&conn, "Fallback").unwrap();
        let names = |n: &NoteOut| { let mut v: Vec<(String, String)> = n.fields.iter().filter(|f| !meta.contains(&f.name.as_str())).map(|f| (f.name.clone(), f.text.clone())).collect(); v.sort(); v };
        assert_eq!(names(&fallback), names(&chat));
    }

    #[test]
    fn a_new_chat_is_a_clone_of_the_chat_template() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        let t = find_note_id(&conn, CHAT_TEMPLATE).unwrap();
        crate::note::bind_set(&conn, &t, "fields.model", "My Favorite").unwrap();
        let note = open_chat_in(&conn).unwrap();
        assert_eq!((note.content_type.as_str(), note.tags.clone()), (crate::content_type::LLM, vec!["llm".to_string()]));
        assert_eq!(field_str(&note, FIELD_MODEL), "My Favorite");
        let set = crate::model_note::with_settings(&conn, &note).unwrap();
        assert_eq!((field_str(&set, FIELD_CONTEXT_WINDOW), field_str(&set, FIELD_MAX_TOKENS), field_str(&set, FIELD_MMPROJ)), ("32768", "8192", ""));
        assert_eq!(field_str(&note, "coqui:creates"), "", "the template's own field is not on the chat");
    }

    #[test]
    fn parses_conversation_posts() {
        let content = "> what is hypotension?\n\nHypotension is low blood pressure.";
        let msgs = parse_conversation(content);
        assert_eq!(msgs.len(), 2);
        assert!(format!("{:?}", msgs[0]).contains("what is hypotension?"));
        assert!(format!("{:?}", msgs[1]).contains("Hypotension is low blood pressure."));
    }

    fn said(msgs: &[Message]) -> Vec<(&'static str, String)> {
        msgs.iter()
            .filter_map(|m| match m {
                Message::User { text, .. } => Some(("user", text.clone())),
                Message::Model { text, .. } => Some(("model", text.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn what_the_model_thought_and_its_tool_calls_are_kept_in_the_note_but_not_given_back_to_it() {
        let tools = format_tool_calls_markdown(&[ToolCallRecord {
            name: "shell".into(),
            args: "command=\"brew outdated\"".into(),
            output: "git 2.47 < 2.48\n> not a question\n</tool> is escaped".into(),
        }]);
        let answer = format!("<thought>\nI should look first.\n\nThen upgrade.\n</thought>\n\n{tools}Two formulae are outdated.");
        let content = append_assistant_post(&append_user_post("", "update my software using brew"), &answer);
        let content = append_assistant_post(&append_user_post(&content, "and now?"), "<thought>one line</thought>\n\nDone.");
        assert!(content.contains("<tool name=\"shell\">") && content.contains("I should look first."), "the note keeps them: {content}");
        assert_eq!(
            said(&parse_conversation(&content)),
            [
                ("user", "update my software using brew".to_string()),
                ("model", "Two formulae are outdated.".to_string()),
                ("user", "and now?".to_string()),
                ("model", "Done.".to_string()),
            ]
        );
    }

    #[test]
    fn tool_calls_kept_before_the_tool_block_are_left_out_too() {
        let old = "> is brew installed?\n\n**tool call begin**\n<hr />\n<code>shell(command=\"which brew\") -&gt; /opt/homebrew/bin/brew</code>\n**tool call end**\n<hr />\n\nYes, at /opt/homebrew/bin/brew.";
        assert_eq!(said(&parse_conversation(old)), [("user", "is brew installed?".to_string()), ("model", "Yes, at /opt/homebrew/bin/brew.".to_string())]);
    }

    #[test]
    fn an_answer_that_was_all_tool_calls_is_still_an_answer_and_a_question_may_quote_a_thought() {
        let content = "> run it\n\n<tool name=\"shell\">\n<code>shell() -&gt; ok</code>\n</tool>\n\n> say <thought> in a question\n\nIt is kept.";
        assert_eq!(
            said(&parse_conversation(content)),
            [
                ("user", "run it".to_string()),
                ("model", NO_REPLY.to_string()),
                ("user", "say <thought> in a question".to_string()),
                ("model", "It is kept.".to_string()),
            ]
        );
    }
}

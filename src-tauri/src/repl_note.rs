//! A REPL note (type `vnd.note-repl`): its text is the log of what was typed, as a terminal shows it, and its fields are
//! the environment. `prompt` is what is printed before an input (text, or Scheme when it starts with `(`), `prelude` is
//! Scheme run before every input, and every other field of your own is a variable of that name. Each input runs on an
//! engine of its own, so the only state kept between inputs is the prelude: a `define` that works is added to it.
//! Writes the input asks for are applied at once, in one transaction. The entry is then added to the note.

use crate::note::{self, FieldIn, FieldValue, NoteIn, NoteOut};
use rusqlite::Connection;

pub const PROMPT: &str = "prompt";
pub const PRELUDE: &str = "prelude";
const DEFAULT_PROMPT: &str = "rana> ";
/// The log never grows past this: the oldest entries are dropped.
pub const LOG_CAP: usize = 10 * 1024 * 1024;
/// System note where REPL render/markup errors are logged so the REPL note itself stays clean.
pub const ERROR_LOG_TITLE: &str = "@:/tmp/log/repl";
const ERROR_LOG_CAP: usize = 256 * 1024;

/// Append REPL markup diagnostics to `@:/tmp/log/repl` (creating it as a `text/plain` system note if needed),
/// skipping duplicate consecutive entries for the same note + error text.
pub fn log_repl_errors(conn: &Connection, note_id: Option<&str>, errors: &[rana::markup::Diag]) {
    if errors.is_empty() {
        return;
    }
    let body = errors
        .iter()
        .map(|e| format!("line {}: {}", e.line, e.msg))
        .collect::<Vec<_>>()
        .join("\n");
    let source = note_id
        .and_then(|id| {
            conn.query_row("SELECT title FROM notes WHERE id = ?1", [id], |r| r.get::<_, String>(0)).ok()
        })
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| "REPL".to_string());
    let entry = format!("[{source}]\n{body}");

    let existing = note::find_note_id(conn, ERROR_LOG_TITLE)
        .ok()
        .and_then(|id| note::load_note(conn, &id).ok().flatten());
    if let Some(ref cur) = existing {
        if cur.content.trim_end().ends_with(&entry) {
            return;
        }
    }

    let (id, prev, fields, tags) = match existing {
        Some(n) => (
            n.id,
            n.content,
            n.fields.into_iter().map(|f| FieldIn { name: f.name, text: f.text }).collect(),
            n.tags,
        ),
        None => (
            uuid::Uuid::new_v4().to_string(),
            String::new(),
            vec![FieldIn { name: "label".into(), text: "REPL Log".into() }],
            vec!["log".into()],
        ),
    };

    let mut content = if prev.trim().is_empty() {
        entry
    } else {
        format!("{}\n\n{entry}", prev.trim_end())
    };
    if content.len() > ERROR_LOG_CAP {
        let mut start = content.len() - ERROR_LOG_CAP;
        while start < content.len() && !content.is_char_boundary(start) {
            start += 1;
        }
        content = content[start..].to_string();
    }
    let _ = note::write_note(
        conn,
        &NoteIn {
            id,
            title: ERROR_LOG_TITLE.into(),
            content,
            content_type: crate::content_type::PLAIN.into(),
            tags,
            fields,
        },
    );
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', ""))
}

fn is_name(n: &str) -> bool {
    let mut cs = n.chars();
    cs.next().is_some_and(|c| c.is_ascii_alphabetic())
        && cs.all(|c| c.is_ascii_alphanumeric() || "-_?!*<>=/+".contains(c))
        && !matches!(n, "now")
}

fn number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 { format!("{}", n as i64) } else { format!("{n}") }
}

/// What every input starts with: `now` (UTC text, as in a template's title), `*last-note*` (the note that was open before,
/// or `#f`), `*last-chat*` (the chat this REPL started last, or `#f`), and one `(define name value)` for each field of the note that can be a name. A number or a boolean keeps its
/// type; anything else is text. Fields the app relies on (`coqui:`) are not bound.
fn header(note: &NoteOut, now: jiff::Timestamp, last_note: Option<&str>) -> Result<String, String> {
    let now = jiff::Timestamp::from_second(now.as_second()).map_err(|e| e.to_string())?;
    let mut out = format!("(define now {})\n", quote(&now.to_string()));
    match last_note {
        Some(t) if !t.trim().is_empty() => out.push_str(&format!("(define *last-note* (__note-of {}))\n", quote(t))),
        _ => out.push_str("(define *last-note* #f)\n"),
    }
    // the newest chat this REPL started, as `(chat ...)` gave it
    match crate::chat_jobs::last_of(&note.id) {
        Some(h) => out.push_str(&format!("(define *last-chat* (list 'chat-handle {}))\n", quote(&h))),
        None => out.push_str("(define *last-chat* #f)\n"),
    }
    for f in &note.fields {
        if !is_name(&f.name) {
            continue;
        }
        let value = match note::infer(&f.text) {
            FieldValue::Number(n) => number(n),
            FieldValue::Boolean(b) => (if b { "#t" } else { "#f" }).to_string(),
            FieldValue::Text(t) => quote(&t),
            FieldValue::Time { .. } => quote(f.text.trim()),
        };
        out.push_str(&format!("(define {} {value})\n", f.name));
    }
    Ok(out)
}

/// The source a REPL note is drawn from: its log, after its session's environment (docs/How to use the REPL.rana). The header and the
/// prelude go first as a script that shows nothing, so what the session defined is there when the log is drawn: a tag made
/// with `def-xml` is expanded in what was logged, and a `def-css` rule styles it. A prelude that could close the script
/// early is left out, and the log is drawn as it is.
pub fn page_source(conn: &Connection, id: &str, content: &str) -> String {
    let Ok(note) = load_repl(conn, id) else { return content.to_string() };
    let prelude = field(&note, PRELUDE);
    if prelude.trim().is_empty() || prelude.to_ascii_lowercase().contains("</script") {
        return content.to_string();
    }
    let Ok(header) = header(&note, jiff::Timestamp::now(), None) else { return content.to_string() };
    // the last form is a definition, so the script's value is nothing and it shows nothing
    format!("<script>\n{header}{prelude}\n(define __repl-page #t)\n</script>\n\n{content}")
}

fn field<'a>(note: &'a NoteOut, name: &str) -> &'a str {
    note.fields.iter().find(|f| f.name == name).map(|f| f.text.as_str()).unwrap_or("")
}

fn load_repl(conn: &Connection, id: &str) -> Result<NoteOut, String> {
    let n = note::load_note(conn, id)?.ok_or("no such note")?;
    if !crate::content_type::is_repl(&n.content_type) {
        return Err(format!("\"{}\" is not a REPL note", n.title));
    }
    Ok(n)
}

/// What the prompt says now: the `prompt` field as text, or run as Scheme when it starts with `(`; `rana> ` with none.
pub fn prompt_of(conn: &Connection, note: &NoteOut, last_note: Option<&str>, now: jiff::Timestamp) -> Result<String, String> {
    let text = field(note, PROMPT);
    if text.trim().is_empty() {
        return Ok(DEFAULT_PROMPT.into());
    }
    if !text.trim_start().starts_with('(') {
        return Ok(text.to_string());
    }
    let source = format!("{}{}", header(note, now, last_note)?, text);
    match crate::script::eval(&source, &note::ConnVault::new(conn), Some(&note.id)).map_err(|e| format!("the prompt: {e}"))? {
        crate::script::Shown::Text(t) => Ok(t),
        crate::script::Shown::Page(_) => Err("the prompt: gave a page, not text".into()),
    }
}

/// The top-level forms of some Scheme, as written. Strings, comments and `#\(` are skipped over.
fn top_forms(src: &str) -> Vec<String> {
    // the text of a template is not code; the form is cut from the source as written
    let code = crate::dialect_template::code_only(src);
    let chars: Vec<(usize, char)> = code.char_indices().collect();
    let (mut forms, mut depth, mut start) = (Vec::new(), 0usize, 0usize);
    let (mut in_str, mut esc, mut in_comment) = (false, false, false);
    let mut i = 0;
    while i < chars.len() {
        let (pos, c) = chars[i];
        if in_comment {
            in_comment = c != '\n';
        } else if in_str {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
        } else {
            match c {
                ';' => in_comment = true,
                '"' => in_str = true,
                '#' if chars.get(i + 1).is_some_and(|(_, n)| *n == '\\') => i += 2,
                '(' | '[' => {
                    if depth == 0 {
                        start = pos;
                    }
                    depth += 1;
                }
                ')' | ']' if depth > 0 => {
                    depth -= 1;
                    if depth == 0 {
                        forms.push(src[start..pos + c.len_utf8()].to_string());
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    forms
}

/// Whether a form defines something the prelude should keep: a `define`, a `def`, a `struct`, a `require`.
fn is_definition(form: &str) -> bool {
    let head: String = form.trim_start_matches(['(', '[']).chars().take_while(|c| !c.is_whitespace() && *c != '(' && *c != ')').collect();
    matches!(head.as_str(), "define" | "def" | "struct" | "require") || head.starts_with("define-") || head.starts_with("def-")
}

/// Whether an input opens like Scheme: a list, a vector, a quote or a quasiquote. Such an input that fails is an error in
/// code, and is not read again as Rana.
fn looks_like_code(input: &str) -> bool {
    input.trim_start().starts_with(['(', '[', '\'', '`'])
}

/// The name a definition gives: `y` in `(define y 5)`, `f` in `(define (f x) ...)`. `None` for a form that gives none
/// (`require`).
fn defined_name(form: &str) -> Option<String> {
    let mut words = form.trim_start_matches(['(', '[']).split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']')).filter(|w| !w.is_empty());
    let head = words.next()?;
    if head == "require" {
        return None;
    }
    words.next().map(str::to_string)
}

/// `prelude` with `form` added at the end: a definition of the same name that was there is taken out (so that the prelude
/// is a program that defines each name once, and the newest definition is the one that holds), and so is a copy of a
/// form that gives no name.
fn with_definition(prelude: &str, form: &str) -> String {
    let name = defined_name(form);
    let mut out = prelude.to_string();
    let mut removed = false;
    for old in top_forms(prelude) {
        let same = is_definition(&old) && if name.is_some() { defined_name(&old) == name } else { old == form };
        if same {
            // take its line with it
            let (with_line, with_prior_line) = (format!("{old}\n"), format!("\n{old}"));
            out = if out.contains(&with_line) { out.replacen(&with_line, "", 1) } else if out.contains(&with_prior_line) { out.replacen(&with_prior_line, "", 1) } else { out.replacen(&old, "", 1) };
            removed = true;
        }
    }
    if removed {
        while out.contains("\n\n\n") {
            out = out.replace("\n\n\n", "\n\n");
        }
    }
    let out = out.trim().to_string();
    if out.is_empty() { form.to_string() } else { format!("{out}\n{form}") }
}

/// An input that starts with a backslash and an opening bracket or quote is prose that would otherwise be read as code:
/// the text without that backslash, and without the backslash of any `\(` or `\)` in it.
fn escaped_prose(input: &str) -> Option<String> {
    let t = input.trim_start();
    let rest = t.strip_prefix('\\')?;
    if !rest.starts_with(['(', '[', '\'', '`']) {
        return None;
    }
    Some(rest.replace("\\(", "(").replace("\\)", ")"))
}

/// The log with one more entry at its end (entries are a blank line apart), and the oldest dropped past the cap.
fn add_entry(log: &str, entry: &str) -> String {
    let joined = if log.trim().is_empty() { entry.to_string() } else { format!("{}\n\n{entry}", log.trim_end()) };
    trim_log(&joined, LOG_CAP)
}

/// A chat started from this REPL has answered: its answer is added to the log, as Rana (it is Rana already: what the chat
/// note holds), as if the input that asked for it had returned it.
pub fn append_result(conn: &Connection, id: &str, answer: &str) -> Result<(), String> {
    let current = load_repl(conn, id)?;
    if answer.trim().is_empty() {
        return Ok(());
    }
    let mut out = as_in(&current);
    out.content = add_entry(&out.content, answer.trim_end());
    note::write_note_refreshing(conn, &out)?;
    Ok(())
}

/// Text as a Rana quote: each line after `> `, as a chat note holds what you asked it.
fn quoted(text: &str) -> String {
    text.trim().lines().map(|l| if l.trim().is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n")
}

/// A block that shows `body` as typed: Rana's `<code>` block, whose body is verbatim (marks, links and tags in it mean
/// nothing). Its body ends at the first closing `</code>`, so one in the value is split across two blocks, between the `<`
/// and the rest: the text shows as it is and nothing after it is read as Rana.
fn code_block(body: &str) -> String {
    let lower = body.to_ascii_lowercase();
    let mut pieces: Vec<&str> = Vec::new();
    let mut start = 0;
    while let Some(i) = lower[start..].find("</code") {
        let at = start + i;
        pieces.push(&body[start..=at]);
        start = at + 1;
    }
    pieces.push(&body[start..]);
    pieces.iter().map(|p| format!("<code>\n{p}\n</code>")).collect::<Vec<_>>().join("\n\n")
}

/// What an input is called in the log's fences: ```` ```rana-in ````, drawn as `<code class="language-rana-in">`.
pub const INPUT_LANG: &str = "rana-in";

/// The input as the log keeps it, as a terminal shows the command above what it gave: a fence of its own kind, longer than
/// any run of backticks in it, so it holds the input as typed.
fn input_block(input: &str) -> String {
    let longest = input.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}{INPUT_LANG}\n{input}\n{fence}")
}

/// The inputs a log holds, oldest first: what was run, as it was typed.
pub fn inputs_of(log: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut lines = log.split('\n').peekable();
    while let Some(line) = lines.next() {
        let ticks = line.bytes().take_while(|&b| b == b'`').count();
        if ticks < 3 || &line[ticks..] != INPUT_LANG {
            continue;
        }
        let mut body: Vec<&str> = Vec::new();
        for l in lines.by_ref() {
            if l.len() >= ticks && l.bytes().all(|b| b == b'`') {
                break;
            }
            body.push(l);
        }
        out.push(body.join("\n"));
    }
    out
}

/// The log with its oldest entries dropped until it is no more than `cap` bytes: it is cut where an input or a value's
/// block starts.
pub fn trim_log(log: &str, cap: usize) -> String {
    let mut at = 0;
    while log.len() - at > cap {
        let next = [log[at + 1..].find("\n\n<code>"), log[at + 1..].find(&format!("\n\n```"))].into_iter().flatten().min();
        match next {
            Some(i) => at += 1 + i + 2,
            None => return String::new(),
        }
    }
    log[at..].to_string()
}

fn as_in(n: &NoteOut) -> NoteIn {
    NoteIn {
        id: n.id.clone(),
        title: n.title.clone(),
        content: n.content.clone(),
        content_type: n.content_type.clone(),
        tags: n.tags.clone(),
        fields: n.fields.iter().map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect(),
    }
}

/// Run one input in a REPL note and add its entry to the log. `last_note` is the title of the note that was open before
/// (`*last-note*`). The input is run as Scheme: a value is logged as a block that shows it as it is (nothing else of the
/// input is), a page is written as Rana, writes are applied at once, and a definition that works is kept in `prelude`. If it is not Scheme and does not
/// open like code, it is Rana, and is logged as written for the page to draw. An input that fails is an `Err` with the
/// reason, and nothing is logged, written or kept: the page shows the reason and leaves the input to be edited.
/// Gives the note as it is now.
/// What an input came to: the note as it is, a short message for the page to show above the prompt without logging it (a
/// chat started, or the state of one), and the chats to start now that the vault is no longer held.
#[derive(Debug)]
pub struct Outcome {
    pub note: NoteOut,
    pub notice: Option<String>,
    pub chats: Vec<crate::chat_jobs::ChatRequest>,
    /// What the input asked the page to show (`(display :toast ...)`), to send now that the vault is no longer held.
    pub events: Vec<crate::events::Event>,
}

/// `run_input_full`, for the note alone (what the tests ask for).
#[cfg(test)]
pub fn run_input(conn: &Connection, id: &str, input: &str, last_note: Option<&str>, now: jiff::Timestamp) -> Result<NoteOut, String> {
    run_input_full(conn, id, input, last_note, now).map(|o| o.note)
}

/// The chat a `(chat ...)` call is for: one this REPL owns (docs/How to use the REPL.rana). With `:new-note #t`, a new one; else the chat it
/// last made (`repl.owner`), and a new one if there is none or it is nearly full. The REPL is read-only, so it asks in no chat
/// of yours (`:note`), and names none (`:new-note "Title"`): a chat it makes is `Chat-REPL-...`, tagged `repl`.
fn chat_for(conn: &Connection, repl_id: &str, call: crate::script::ChatCall) -> Result<crate::chat_jobs::ChatRequest, String> {
    if call.note.is_some() {
        return Err("chat: :note asks in a chat this REPL does not own, and the REPL is read-only; (chat \"...\") asks in its own".into());
    }
    if call.title.is_some() {
        return Err("chat: a chat this REPL makes is named for it (Chat-REPL-...); give :new-note #t for another".into());
    }
    let (chat, reused, rolled_over) = if call.new_chat {
        (crate::llm::new_chat_in(conn, None, &call.overrides, Some(repl_id))?, false, false)
    } else {
        match crate::llm::owned_chat(conn, repl_id)? {
            Some(owned) if crate::llm::is_nearly_full(conn, &owned) => (crate::llm::new_chat_in(conn, None, &call.overrides, Some(repl_id))?, false, true),
            Some(owned) if !call.overrides.is_empty() => {
                return Err(format!("this REPL already has the chat \"{}\": give :new-note #t to start another with these settings", owned.title));
            }
            Some(owned) => (owned, true, false),
            None => (crate::llm::new_chat_in(conn, None, &call.overrides, Some(repl_id))?, false, false),
        }
    };
    Ok(crate::chat_jobs::ChatRequest { handle: call.handle, chat_note_id: chat.id, chat_note_title: chat.title, prompt: call.prompt, repl_note_id: repl_id.to_string(), reused, rolled_over, thinking: call.thinking })
}

/// Whether a definition starts work (a write, a chat, an act on the browser) when it runs, which it would again before every input if it were
/// kept in the prelude. A definition that cannot be tried on its own (it uses what an earlier one defined) is taken as not.
fn starts_work(conn: &Connection, id: &str, setup: &str, form: &str) -> bool {
    match crate::script::inspect(setup, form, &note::ConnVault::new(conn), Some(id)) {
        Ok(d) => !d.chats.is_empty(),
        // trying it must not act again, so one that acts is one that is refused
        Err(e) => e.contains(crate::script::MAY_NOT_ACT),
    }
}

/// Expand `@(...)` inline calls in Rana input submitted to a REPL so the resulting Rana literal
/// (not the `@(...)` call itself) is appended to the REPL note's `content`.
fn expand_rana_calls(conn: &Connection, id: &str, setup: &str, input: &str) -> Result<String, String> {
    if !input.contains("@(") {
        return Ok(input.to_string());
    }
    let vault = note::ConnVault::new(conn);
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let rest = &input[i..];
        if rest.starts_with("\\@(") {
            out.push_str("@(");
            i += 3;
            continue;
        }
        if rest.starts_with("@(") {
            if let Some(len) = rana::markup::inline::sexpr_len(&rest[1..]) {
                let expr = &rest[1..1 + len];
                match crate::script::eval_acting_with_setup(setup, expr, &vault, Some(id))? {
                    crate::script::Shown::Text(t) => out.push_str(&t),
                    crate::script::Shown::Page(node) => out.push_str(&node_to_rana_literal(&node)),
                }
                i += 1 + len;
                continue;
            }
        }
        let c = rest.chars().next().unwrap_or_default();
        out.push(c);
        i += c.len_utf8().max(1);
    }
    Ok(out)
}

fn node_to_rana_literal(node: &crate::node::Node) -> String {
    use crate::node::Node;
    match node {
        Node::Text(t) => t.clone(),
        Node::Fragment(kids) => kids.iter().map(node_to_rana_literal).collect(),
        Node::Rana(_) => crate::node::to_html(node),
        Node::Element { tag, attrs, .. } => {
            let attr = |name: &str| attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
            match tag.as_str() {
                "img" => {
                    if let Some(title) = attr("data-note-image") {
                        return format!("<image note=\"{}\"/>", title.replace('"', "&quot;"));
                    }
                    crate::node::to_html(node)
                }
                "audio" => {
                    if let Some(title) = attr("data-note-audio") {
                        return format!("<audio note=\"{}\"/>", title.replace('"', "&quot;"));
                    }
                    crate::node::to_html(node)
                }
                "note-markup" => attr("source").unwrap_or_default().to_string(),
                _ => crate::node::to_html(node),
            }
        }
    }
}

pub fn run_input_full(conn: &Connection, id: &str, input: &str, last_note: Option<&str>, now: jiff::Timestamp) -> Result<Outcome, String> {
    let input = input.trim_end();
    if input.trim().is_empty() {
        return Err("nothing to run".into());
    }
    let note = load_repl(conn, id)?;
    // `(reset)`: the session starts again, with nothing it defined (docs/How to use the REPL.rana). The log stays: it is a record
    if input.trim() == "(reset)" {
        let mut out = as_in(&note);
        let had = top_forms(field(&note, PRELUDE)).iter().filter(|f| is_definition(f)).count();
        out.fields.retain(|f| f.name != PRELUDE);
        let said = format!("the session starts again: {had} definition{} gone", if had == 1 { " is" } else { "s are" });
        out.content = add_entry(&out.content, &format!("{}\n\n{}", input_block(input), code_block(&said)));
        note::write_note_refreshing(conn, &out)?;
        return Ok(Outcome { note: load_repl(conn, id)?, notice: None, chats: Vec::new(), events: Vec::new() });
    }
    let setup = format!("{}{}\n", header(&note, now, last_note)?, field(&note, PRELUDE));

    let mut after = String::new();
    let mut notice: Option<String> = None;
    let mut unkept: Option<String> = None;
    let mut chats: Vec<crate::chat_jobs::ChatRequest> = Vec::new();
    let mut events: Vec<crate::events::Event> = Vec::new();
    let mut keep: Vec<String> = Vec::new();
    let mut body = String::new();
    let mut printed = String::new();
    // a backslash before an opening bracket says it is prose: `\(lenght x\)` is the text `(lenght x)`, not code
    let escaped = escaped_prose(input);
    let scheme = escaped.is_none().then(|| crate::script::inspect_acting(&setup, input, &note::ConnVault::new(conn), Some(id)));
    match scheme {
        None => {
            let text = escaped.unwrap_or_default();
            if let Some(d) = crate::markup::parse_full(&text).errors.first() {
                return Err(format!("not Rana (line {}: {})", d.line, d.msg));
            }
            after = text;
        }
        Some(Ok(done)) => {
            let worked = !done.chats.is_empty() || done.acted;
            events = done.events;
            for call in done.chats {
                chats.push(chat_for(conn, id, call)?);
            }
            keep = top_forms(input).into_iter().filter(|f| is_definition(f)).collect();
            if worked {
                // a definition that starts work would start it again before every input: it is used now, and not kept
                // each is tried after the ones kept before it, which it may use
                let mut tried = setup.clone();
                let (mut stay, mut drop): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
                for f in keep {
                    if starts_work(conn, id, &tried, &f) {
                        drop.push(f);
                    } else {
                        tried.push_str(&format!("{f}\n"));
                        stay.push(f);
                    }
                }
                keep = stay;
                if !drop.is_empty() {
                    unkept = Some(format!("not kept for the next input, since it starts work each time it runs: {}", drop.join(" ")));
                }
            }
            // what the input printed (`display` and its kin) is logged as it was written, before what it gave
            printed = done.output.trim_end_matches('\n').to_string();
            if done.output_cut {
                printed.push_str(&format!("\n… (more than {} KB printed; the rest is dropped)", crate::script::MAX_OUTPUT / 1000));
            }
            let value = done.value.trim_end();
            if done.page {
                after = done.note;
            } else if done.symbol && value.starts_with("model-") {
                notice = Some(value.to_string());
            } else if value.starts_with("(chat-handle ") && !chats.is_empty() {
                // the handle is for `get`, not for the log
            } else if !value.is_empty() && value != "#<void>" {
                body = value.to_string();
            }
        }
        // what opens like code is code, so its failure is the answer; anything else may be Rana, which is kept as written
        // (and drawn by the page) unless Rana finds it malformed too
        Some(Err(e)) if looks_like_code(input) => return Err(e),
        Some(Err(e)) => {
            // a prelude that does not run would make every input look like Rana: say so instead
            if let Err(pe) = crate::script::inspect(&setup, "#t", &note::ConnVault::new(conn), Some(id)) {
                return Err(format!("the prelude does not run: {pe}"));
            }
            let parsed = crate::markup::parse_full(input);
            if let Some(d) = parsed.errors.first() {
                return Err(format!("not Scheme ({e}), and not Rana (line {}: {})", d.line, d.msg));
            }
            after = expand_rana_calls(conn, id, &setup, input)?;
        }
    }
    // the input may have written to this very note: add to it as it is now
    let current = load_repl(conn, id)?;
    let mut out = as_in(&current);
    // the log reads as a terminal does: the input as typed, in a fence of its own (its inputs are the history, see
    // docs/How to use the REPL.rana), then what it gave. A value is a block that shows it as it is; a page, or Rana, is written as it is for
    // the page to draw. An input that gave nothing has its input alone.
    let mut entry = input_block(input);
    if !printed.trim().is_empty() {
        entry.push_str("\n\n");
        entry.push_str(&code_block(&printed));
    }
    if !body.is_empty() {
        if !entry.is_empty() {
            entry.push_str("\n\n");
        }
        entry.push_str(&code_block(&body));
    }
    if !after.trim().is_empty() {
        if !entry.is_empty() {
            entry.push_str("\n\n");
        }
        entry.push_str(after.trim_end());
    }
    // a question put to a chat stays in the log as the chat note holds it, a quote, so the answer that comes later has
    // something above it
    for chat in &chats {
        if !entry.is_empty() {
            entry.push_str("\n\n");
        }
        entry.push_str(&quoted(&chat.prompt));
    }
    out.content = add_entry(&out.content, &entry);
    if !keep.is_empty() {
        let mut prelude = field(&current, PRELUDE).to_string();
        for form in keep {
            prelude = with_definition(&prelude, &form);
        }
        match out.fields.iter_mut().find(|f| f.name == PRELUDE) {
            Some(f) => f.text = prelude,
            None => out.fields.push(FieldIn { name: PRELUDE.into(), text: prelude }),
        }
    }
    note::write_note_refreshing(conn, &out)?;
    if let Some(last) = chats.last() {
        let started = if last.rolled_over {
            format!("\"{}\" is a new chat, since the last one was nearly full: ask (get *last-chat*) in the next input", last.chat_note_title)
        } else if last.reused {
            format!("asking again in \"{}\": ask (get *last-chat*) in the next input", last.chat_note_title)
        } else {
            format!("chat started in \"{}\": ask (get *last-chat*) in the next input", last.chat_note_title)
        };
        notice = Some(match notice {
            Some(n) => format!("{n}; {started}"),
            None => started,
        });
    }
    if let Some(u) = unkept {
        notice = Some(match notice {
            Some(n) => format!("{n}; {u}"),
            None => u,
        });
    }
    Ok(Outcome { note: load_repl(conn, id)?, notice, chats, events })
}

/// What the box of a REPL needs: the inputs of every REPL session, oldest first (the last `HISTORY_CAP`), for Up, Down and
/// Ctrl-R, and the names this session defined, for Tab.
#[derive(serde::Serialize)]
pub struct Session {
    pub history: Vec<String>,
    pub names: Vec<String>,
}

/// How many inputs the history keeps.
pub const HISTORY_CAP: usize = 1000;

pub fn session_of(conn: &Connection, id: &str) -> Result<Session, String> {
    let note = load_repl(conn, id)?;
    let mut stmt = conn
        .prepare("SELECT id, content FROM notes WHERE content_type = ?1 ORDER BY modified ASC")
        .map_err(|e| e.to_string())?;
    let logs: Vec<(String, String)> = stmt
        .query_map([crate::content_type::REPL], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| e.to_string())?
        .flatten()
        .collect();
    let mut history: Vec<String> = Vec::new();
    // this session's own inputs last, so Up finds them first
    for (_, log) in logs.iter().filter(|(n, _)| n != id).chain(logs.iter().filter(|(n, _)| n == id)) {
        for input in inputs_of(log) {
            if history.last() != Some(&input) {
                history.push(input);
            }
        }
    }
    let skip = history.len().saturating_sub(HISTORY_CAP);
    history.drain(..skip);
    let mut names: Vec<String> = top_forms(field(&note, PRELUDE)).iter().filter(|f| is_definition(f)).filter_map(|f| defined_name(f)).collect();
    names.sort();
    names.dedup();
    Ok(Session { history, names })
}

#[tauri::command(async)]
pub fn repl_session(state: crate::session::VaultState, id: String) -> Result<Session, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    session_of(&session.conn, &id)
}

/// The chats REPL `id` owns (`repl.owner`), oldest first: id and title.
pub fn owned_chats(conn: &Connection, id: &str) -> Result<Vec<(String, String)>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT n.id, n.title FROM notes n JOIN note_field f ON f.note_id = n.id
             WHERE n.content_type = ?1 AND f.name = ?2 AND f.value_text = ?3 ORDER BY n.created ASC, n.title ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![crate::content_type::LLM, crate::llm::FIELD_OWNER, id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| e.to_string())?;
    Ok(rows.flatten().collect())
}

/// The titles of the chats REPL `id` owns, for the page to name when it asks before deleting the session.
#[tauri::command(async)]
pub fn repl_owned_chats(state: crate::session::VaultState, id: String) -> Result<Vec<String>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    Ok(owned_chats(&session.conn, &id)?.into_iter().map(|(_, t)| t).collect())
}

/// The prompt of a REPL note, for the page to show before the box.
#[tauri::command(async)]
pub fn repl_prompt(state: crate::session::VaultState, id: String, last_note: Option<String>) -> Result<String, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    let note = load_repl(&session.conn, &id)?;
    prompt_of(&session.conn, &note, last_note.as_deref(), jiff::Timestamp::now())
}

/// What `repl_run` gives the page: the note as it is, and a short message to show above the prompt, if there is one.
#[derive(serde::Serialize)]
pub struct RunOut {
    pub note: NoteOut,
    pub notice: Option<String>,
    /// The chat the input started last, if it started one: the page keeps its notice up until the chat is done.
    pub chat: Option<RunChat>,
}

#[derive(serde::Serialize)]
pub struct RunChat {
    pub handle: String,
    pub title: String,
    /// The chat goes on in one that existed (`:note`, or this REPL's own), and a new one: the last was nearly full.
    pub reused: bool,
    pub rolled_over: bool,
}

/// Run an input in a REPL note. Chats the input asked for are started once the vault is free.
#[tauri::command(async)]
pub fn repl_run<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: crate::session::VaultState,
    id: String,
    input: String,
    last_note: Option<String>,
) -> Result<RunOut, String> {
    let out = {
        let guard = crate::vault::hold(&state.session);
        let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
        run_input_full(&session.conn, &id, &input, last_note.as_deref(), jiff::Timestamp::now())?
    };
    let chat = out.chats.last().map(|r| RunChat { handle: r.handle.clone(), title: r.chat_note_title.clone(), reused: r.reused, rolled_over: r.rolled_over });
    for req in out.chats {
        crate::chat_jobs::start(app.clone(), state.session.clone(), req);
    }
    for event in &out.events {
        crate::events::emit(&app, event);
    }
    Ok(RunOut { note: out.note, notice: out.notice, chat })
}

#[cfg(test)]
/// The log as the tests read it: what the inputs gave, without the inputs (`inputs_of` is tested on its own).
pub(crate) fn given(log: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut rest = log;
    while !rest.is_empty() {
        let (entry, after) = rest.split_once("\n\n").unwrap_or((rest, ""));
        rest = after;
        if entry.starts_with("```") && entry.lines().next().is_some_and(|l| l.ends_with(INPUT_LANG)) {
            // an input block runs to its closing fence, which may be past a blank line in the input
            let fence: String = entry.chars().take_while(|&c| c == '`').collect();
            let mut block = entry.to_string();
            while !block.lines().skip(1).any(|l| l == fence) && !rest.is_empty() {
                let (more, after) = rest.split_once("\n\n").unwrap_or((rest, ""));
                block = format!("{block}\n\n{more}");
                rest = after;
            }
            continue;
        }
        out.push(entry);
    }
    out.join("\n\n")
}


#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> jiff::Timestamp {
        "2026-11-17T09:14:00Z".parse().unwrap()
    }

    fn repl(conn: &Connection, fields: &[(&str, &str)]) -> String {
        let n = NoteIn {
            id: "r".into(),
            title: "REPL".into(),
            content: String::new(),
            content_type: crate::content_type::REPL.into(),
            tags: vec![],
            fields: fields.iter().map(|(n, t)| FieldIn { name: n.to_string(), text: t.to_string() }).collect(),
        };
        note::write_note(conn, &n).unwrap();
        n.id
    }

    fn plain(conn: &Connection, id: &str, title: &str, content: &str, content_type: &str) {
        let n = NoteIn { id: id.into(), title: title.into(), content: content.into(), content_type: content_type.into(), tags: vec![], fields: vec![] };
        note::write_note(conn, &n).unwrap();
    }

    fn without_inputs(mut n: NoteOut) -> NoteOut {
        n.content = given(&n.content);
        n
    }

    fn run(conn: &Connection, input: &str) -> NoteOut {
        without_inputs(run_input(conn, "r", input, None, now()).unwrap())
    }

    fn events_of(conn: &Connection, input: &str) -> Result<(Vec<crate::events::Event>, String), String> {
        run_input_full(conn, "r", input, None, now()).map(|o| (o.events, given(&o.note.content)))
    }

    /// The log keeps each input above what it gave, in a fence of its own, and gives them back as typed: the history.
    #[test]
    fn inputs_are_logged_as_typed_and_read_back() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        for input in ["(+ 1 2)", "(define x 5)", "(string-append \"a ``` b\"\n  \"c\")", "**bold**"] {
            run_input(&conn, "r", input, None, now()).unwrap();
        }
        assert!(run_input(&conn, "r", "(car '())", None, now()).is_err());
        let log = load_repl(&conn, "r").unwrap().content;
        assert!(log.starts_with("```rana-in\n(+ 1 2)\n```\n\n<code>\n3\n</code>"), "{log}");
        assert!(log.contains("````rana-in\n(string-append"), "a longer fence holds backticks: {log}");
        assert_eq!(inputs_of(&log), vec!["(+ 1 2)", "(define x 5)", "(string-append \"a ``` b\"\n  \"c\")", "**bold**"], "a failed input is not one");
        assert_eq!(given(&log), "<code>\n3\n</code>\n\n<code>\na ``` bc\n</code>\n\n**bold**");
    }

    /// `(reset)` takes away what the session defined and says how much; the log stays.
    #[test]
    fn reset_starts_the_session_again() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        run(&conn, "(define x 5)");
        run(&conn, "(define (twice n) (* 2 n))");
        assert!(run(&conn, "(twice x)").content.ends_with("<code>\n10\n</code>"));
        let n = run(&conn, "(reset)");
        assert!(n.content.ends_with("<code>\nthe session starts again: 2 definitions are gone\n</code>"), "{}", n.content);
        assert!(n.content.contains("<code>\n10\n</code>"), "the log stays");
        assert_eq!(field(&load_repl(&conn, "r").unwrap(), PRELUDE), "");
        assert!(run_input(&conn, "r", "(twice x)", None, now()).is_err(), "twice is gone");
    }

    /// Deleting a session deletes the chats it owns, and nothing else.
    #[test]
    fn deleting_a_session_takes_its_chats_with_it() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        repl_as(&conn, "gone");
        repl_as(&conn, "kept");
        let a = full(&conn, "gone", "(chat \"one\")").unwrap().chats.remove(0);
        let b = full(&conn, "gone", "(chat \"two\" :new-note #t)").unwrap().chats.remove(0);
        let other = full(&conn, "kept", "(chat \"three\")").unwrap().chats.remove(0);
        let mine = crate::llm::new_chat_in(&conn, Some("Mine"), &Default::default(), None).unwrap();
        assert_eq!(owned_chats(&conn, "gone").unwrap().into_iter().map(|(_, t)| t).collect::<Vec<_>>(), vec![a.chat_note_title.clone(), b.chat_note_title.clone()]);
        note::delete_with_owned(&conn, "gone").unwrap();
        for gone in ["gone", &a.chat_note_id, &b.chat_note_id] {
            assert!(note::load_note(&conn, gone).unwrap().is_none(), "{gone}");
        }
        for kept in ["kept", &other.chat_note_id, &mine.id] {
            assert!(note::load_note(&conn, kept).unwrap().is_some(), "{kept}");
        }
    }

    /// The history is every session's inputs, this one's last, and the names are what this session defined.
    #[test]
    fn a_session_gives_the_history_of_every_repl_and_its_own_names() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        let other = NoteIn { id: "r2".into(), title: "REPL 2".into(), content: String::new(), content_type: crate::content_type::REPL.into(), tags: vec![], fields: vec![] };
        note::write_note(&conn, &other).unwrap();
        run_input(&conn, "r2", "(+ 40 2)", None, now()).unwrap();
        run_input(&conn, "r2", "(define elsewhere 1)", None, now()).unwrap();
        for input in ["(define (twice x) (* 2 x))", "(twice 4)", "(twice 4)", "(def-xml red-text :tag \"red\" :renders %(span _))"] {
            run_input(&conn, "r", input, None, now()).unwrap();
        }
        let s = session_of(&conn, "r").unwrap();
        assert_eq!(s.history, vec!["(+ 40 2)", "(define elsewhere 1)", "(define (twice x) (* 2 x))", "(twice 4)", "(def-xml red-text :tag \"red\" :renders %(span _))"], "the same input twice in a row is one");
        assert_eq!(s.names, vec!["red-text", "twice"], "only this session's");
    }

    /// A tag the session defined is there when its log is drawn: try it out in the REPL, and only there.
    #[test]
    fn the_log_is_drawn_with_what_the_session_defined() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        repl(&conn, &[]);
        run(&conn, "(def-xml red-text :tag \"red\" :inline #t :renders %(span :style \"color: red\" _))");
        let log = run(&conn, "Some <red>hot</red> words").content;
        let html = crate::note::render_page(Some(&conn), &log, crate::content_type::REPL, Some("r"));
        assert!(html.contains("color: red") && html.contains("hot"), "{html}");
        assert!(!html.contains("__repl-page") && !html.contains("define"), "the environment shows nothing: {html}");
        // and nowhere else: a note with the same text has no such tag
        let elsewhere = crate::note::render_page(Some(&conn), "Some <red>hot</red> words", crate::content_type::NOTE, None);
        assert!(!elsewhere.contains("color: red"), "{elsewhere}");
    }

    /// The REPL reads the vault and changes nothing in it: every write says so, and the input fails as a whole.
    #[test]
    fn the_repl_is_read_only() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        plain(&conn, "o", "Other", "as it was", crate::content_type::NOTE);
        for (input, name) in [
            ("(coqui:write \"changed\" :note \"Other\")", "coqui:write"),
            ("(coqui:append \"!\" :note \"Other\")", "coqui:append"),
            ("(coqui:write-field 7 :n :note \"Other\")", "coqui:write-field"),
            ("(coqui:rename-field :a :b :note \"Other\")", "coqui:rename-field"),
            ("(coqui:make-note \"x\" :title \"New\")", "coqui:make-note"),
        ] {
            let e = run_input(&conn, "r", input, None, now()).unwrap_err();
            assert!(e.contains(name) && e.contains("read-only"), "{input}: {e}");
        }
        let other = note::load_note(&conn, "o").unwrap().unwrap();
        assert_eq!(other.content, "as it was");
        assert!(other.fields.is_empty());
        assert!(note::find_note_id(&conn, "New").is_err(), "no note is made");
        assert_eq!(load_repl(&conn, "r").unwrap().content, "", "and nothing is logged");
    }

    #[test]
    fn display_toast_asks_the_page_to_show_the_text_and_logs_nothing() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        let (events, log) = events_of(&conn, "(display :toast \"Hello, world!\")").unwrap();
        assert_eq!(events, vec![crate::events::Event::toast("Hello, world!", None)]);
        assert_eq!(log, "", "a toast is shown, not printed");
    }

    #[test]
    fn modeline_toast_sends_its_text_read_as_inline_markup_and_how_long() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        let (events, log) = events_of(&conn, "(modeline-toast \"a **b** _c_\" :duration 1.5)").unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].payload["kind"], "modeline-toast");
        assert_eq!(events[0].payload["seconds"], 1.5);
        let html = events[0].payload["html"].as_str().unwrap();
        assert!(html.contains("<strong>b</strong>") && html.contains("<em>c</em>"), "{html}");
        assert_eq!(log, "");
        let (events, _) = events_of(&conn, &format!("(modeline-toast \"{}\")", "x".repeat(150))).unwrap();
        assert_eq!(events[0].payload["text"].as_str().unwrap().len(), 100, "cut to 100");
        assert!(events[0].payload.get("seconds").is_none());
        for bad in ["(modeline-toast)", "(modeline-toast 5)", "(modeline-toast \"x\" :duration -1)", "(modeline-toast \"x\" :for 1)"] {
            assert!(events_of(&conn, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn display_toast_with_x_and_y_names_the_place() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        let (events, _) = events_of(&conn, "(display :toast \"Hello, world!\" :x 100 :y 300)").unwrap();
        assert_eq!(events, vec![crate::events::Event::toast("Hello, world!", Some((100.0, 300.0)))]);
        let (events, _) = events_of(&conn, "(display :toast \"hi\" :y 2.5 :x 7)").unwrap();
        assert_eq!(events, vec![crate::events::Event::toast("hi", Some((7.0, 2.5)))], "in either order, and a fraction is fine");
    }

    #[test]
    fn display_toast_that_is_asked_wrongly_says_how_and_sends_nothing() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        for (input, says) in [
            ("(display :toast)", "needs its text"),
            ("(display :toast 5)", "needs its text"),
            ("(display :flash \"x\")", "there is no :flash"),
            ("(display :toast \"x\" :x 1)", "together"),
            ("(display :toast \"x\" :x \"a\" :y 2)", "number of pixels"),
            ("(display :toast \"x\" :z 1)", "not :z"),
            ("(display :toast \"x\" :x)", "needs a value"),
        ] {
            let err = events_of(&conn, input).expect_err(input);
            assert!(err.contains("display:") && err.contains(says), "{input}: {err}");
        }
        assert_eq!(load_repl(&conn, "r").unwrap().content, "", "a failed input logs nothing");
    }

    #[test]
    fn display_of_anything_else_still_prints_and_sends_no_event() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        let (events, log) = events_of(&conn, "(display \"plain\")").unwrap();
        assert!(events.is_empty());
        assert_eq!(log, "<code>\nplain\n</code>");
    }

    #[test]
    fn a_toast_in_the_prelude_is_not_the_inputs() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[("prelude", "(display :toast \"every time\")")]);
        let (events, _) = events_of(&conn, "(+ 1 2)").unwrap();
        assert!(events.is_empty(), "{events:?}");
    }

    #[test]
    fn a_value_is_logged_as_a_terminal_shows_it() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        let n = run(&conn, "(+ 1 2 3)");
        assert_eq!(n.content, "<code>\n6\n</code>");
        let n = run(&conn, "\"hello *world* [[x]]\"");
        assert!(n.content.ends_with("<code>\nhello *world* [[x]]\n</code>"), "{}", n.content);
        assert_eq!(n.content, "<code>\n6\n</code>\n\n<code>\nhello *world* [[x]]\n</code>", "entries are blocks of their own");
    }

    #[test]
    fn an_input_that_gives_nothing_shows_only_its_prompt_line() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        assert_eq!(run(&conn, "(define (twice x) (* 2 x))").content, "", "nothing was given, so nothing is added");
    }

    #[test]
    fn a_failing_input_is_an_error_and_changes_nothing() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        plain(&conn, "o", "Other", "x", crate::content_type::NOTE);
        run(&conn, "(+ 1 2)");
        let before = note::load_note(&conn, "r").unwrap().unwrap();
        for bad in ["(begin (coqui:write \"changed\" :note \"Other\") (car '()))", "(define (f) 1) (car '())", "(lenght '(1 2))", "(+ 1"] {
            let e = run_input(&conn, "r", bad, None, now()).unwrap_err();
            assert!(!e.is_empty(), "{bad}");
        }
        let after = note::load_note(&conn, "r").unwrap().unwrap();
        assert_eq!(after.content, before.content, "nothing is logged");
        assert!(after.fields.iter().all(|f| f.name != PRELUDE), "nothing is kept");
        assert_eq!(note::load_note(&conn, "o").unwrap().unwrap().content, "x", "nothing is written");
    }

    #[test]
    fn a_broken_prelude_is_named_and_does_not_turn_inputs_into_prose() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[("prelude", "(car '())")]);
        let e = run_input(&conn, "r", "hello", None, now()).unwrap_err();
        assert!(e.contains("the prelude does not run"), "{e}");
        assert!(run_input(&conn, "r", "(+ 1 2)", None, now()).is_err());
    }

    #[test]
    fn the_prelude_defines_each_name_once_and_keeps_its_other_text() {
        let p = "; mine\n(define a 1)\n(define (f x) x)";
        assert_eq!(with_definition(p, "(define a 2)"), "; mine\n(define (f x) x)\n(define a 2)");
        assert_eq!(with_definition(p, "(define (f y) y)"), "; mine\n(define a 1)\n(define (f y) y)");
        assert_eq!(with_definition("", "(define a 2)"), "(define a 2)");
        assert_eq!(with_definition("(require \"x\")", "(require \"x\")"), "(require \"x\")");
        assert_eq!(with_definition("(require \"x\")", "(require \"y\")"), "(require \"x\")\n(require \"y\")");
        assert_eq!(defined_name("(define (f x) x)").as_deref(), Some("f"));
        assert_eq!(defined_name("(def-xml foo 1)").as_deref(), Some("foo"));
        assert_eq!(defined_name("(require \"x\")"), None);
    }

    #[test]
    fn what_is_not_scheme_is_rana_and_is_logged_as_written() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        let n = run(&conn, "**bold** and [[a link]]");
        assert_eq!(n.content, "**bold** and [[a link]]");
        let n = run(&conn, "hello world");
        assert_eq!(n.content, "**bold** and [[a link]]\n\nhello world");
        // Scheme comes first: a name that is defined is its value, not prose
        let n = run(&conn, "(define dose 5)");
        assert_eq!(n.content, "**bold** and [[a link]]\n\nhello world", "a definition adds nothing");
        assert!(run(&conn, "dose").content.ends_with("\n\n<code>\n5\n</code>"));
    }

    #[test]
    fn prose_that_opens_like_code_is_escaped_with_a_backslash() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        // unescaped it is code, and its failure is the error
        assert!(run_input(&conn, "r", "(lenght x)", None, now()).is_err());
        let n = run(&conn, "\\(lenght x\\) is a typo");
        assert_eq!(n.content, "(lenght x) is a typo");
        let n = run(&conn, "\\'quoted' words");
        assert!(n.content.ends_with("\n\n'quoted' words"), "{}", n.content);
        assert_eq!(escaped_prose("(a)"), None);
        assert_eq!(escaped_prose("\\x"), None, "a backslash before anything else is not this");
    }

    #[test]
    fn rana_that_is_malformed_too_is_an_error() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        let before = note::load_note(&conn, "r").unwrap().unwrap().content;
        let e = run_input(&conn, "r", "<b>unclosed", None, now()).unwrap_err();
        assert!(e.contains("not Scheme") && e.contains("not Rana"), "{e}");
        assert_eq!(note::load_note(&conn, "r").unwrap().unwrap().content, before);
    }

    #[test]
    fn a_definition_that_works_is_kept_in_the_prelude() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        let n = run(&conn, "(define (twice x) (* 2 x))");
        assert_eq!(field(&n, PRELUDE), "(define (twice x) (* 2 x))");
        assert!(run(&conn, "(twice 21)").content.ends_with("<code>\n42\n</code>"));
        let n = run(&conn, "(define y 5) (+ y 1)");
        assert_eq!(field(&n, PRELUDE), "(define (twice x) (* 2 x))\n(define y 5)");
        assert!(n.content.ends_with("<code>\n6\n</code>"));
        run(&conn, "(define y 5)");
        assert_eq!(field(&note::load_note(&conn, "r").unwrap().unwrap(), PRELUDE).matches("(define y 5)").count(), 1, "kept once");
        // a name the prelude already defines can be defined again at the prompt, and the later one wins
        let n = run(&conn, "(define y 7) y");
        assert!(n.content.ends_with("<code>\n7\n</code>"), "{}", n.content);
        assert!(run(&conn, "y").content.ends_with("<code>\n7\n</code>"), "the newer definition is the one kept last");
        // a form with `define` only inside a string or a comment is not a definition
        let n = run(&conn, "\"(define z 1)\" ; (define w 2)");
        assert!(!field(&n, PRELUDE).contains("define z") && !field(&n, PRELUDE).contains("define w"));
    }

    #[test]
    fn the_fields_of_the_note_are_variables() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[("dose", "5"), ("brand", "Bayer"), ("on", "true"), ("coqui:secret", "x"), ("has space", "y")]);
        assert!(run(&conn, "(* dose 2)").content.ends_with("<code>\n10\n</code>"));
        assert!(run(&conn, "brand").content.ends_with("<code>\nBayer\n</code>"));
        assert!(run(&conn, "(if on 1 2)").content.ends_with("<code>\n1\n</code>"));
        assert!(run_input(&conn, "r", "(list coqui:secret)", None, now()).is_err(), "an app field is not bound");
    }

    #[test]
    fn the_prelude_runs_before_every_input_and_can_require_a_library() {
        let conn = crate::db::open_scratch().unwrap();
        plain(&conn, "l", "@:/lib/units", "(provide mg->g)\n(define (mg->g x) (/ x 1000))", crate::content_type::SCHEME);
        repl(&conn, &[("prelude", "(require \"@:/lib/units\")")]);
        assert!(run(&conn, "(mg->g 2000)").content.ends_with("<code>\n2\n</code>"));
    }

    #[test]
    fn the_shipped_template_makes_a_working_repl_note() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        let made = crate::template::new_from_template_in(&conn, "@:/template/repl", "").unwrap();
        assert_eq!(made.content_type, crate::content_type::REPL);
        assert!(made.title.starts_with("REPL 20"), "{}", made.title);
        assert_eq!(field(&made, PROMPT), "rana> ");
        assert!(field(&made, PRELUDE).starts_with("; Scheme that runs"));
        for meta in ["coqui:creates", "coqui:title", "label"] {
            assert!(made.fields.iter().all(|f| f.name != meta), "{meta} stays on the template");
        }
        assert_eq!(field(&made, "icon"), "icon:terminal", "the icon is the note's own");
        let n = run_input(&conn, &made.id, "(define (inc x) (+ x 1)) (inc 1)", None, now()).unwrap();
        assert!(n.content.ends_with("<code>\n2\n</code>"), "{}", n.content);
        assert!(field(&n, PRELUDE).starts_with("; Scheme that runs") && field(&n, PRELUDE).ends_with("(define (inc x) (+ x 1))"));
        assert!(run_input(&conn, &made.id, "(inc 41)", None, now()).unwrap().content.ends_with("<code>\n42\n</code>"));
        // a second one is told apart by title
        let again = crate::template::new_from_template_in(&conn, "@:/template/repl", "").unwrap();
        assert_ne!(again.title, "");
    }

    #[test]
    fn the_prompt_is_text_or_scheme_and_is_not_in_the_log() {
        let prompt = |fields: &[(&str, &str)]| {
            let conn = crate::db::open_scratch().unwrap();
            repl(&conn, fields);
            let n = note::load_note(&conn, "r").unwrap().unwrap();
            let shown = prompt_of(&conn, &n, None, now());
            (shown, run(&conn, "1").content)
        };
        assert_eq!(prompt(&[]), (Ok("rana> ".to_string()), "<code>\n1\n</code>".to_string()));
        assert_eq!(prompt(&[("prompt", "> ")]).0, Ok("> ".to_string()));
        assert_eq!(prompt(&[("prompt", "(string-append \"[\" (format :time \"%Y\" now) \"] > \")")]).0, Ok("[2026] > ".to_string()));
        let (shown, log) = prompt(&[("prompt", "(car '())")]);
        assert!(shown.unwrap_err().starts_with("the prompt:"));
        assert_eq!(log, "<code>\n1\n</code>", "a prompt that does not run does not stop an input");
    }

    #[test]
    fn a_page_is_written_as_rana_after_its_block() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        assert_eq!(run(&conn, "(h1 \"Report\")").content, "# Report");
    }

    #[test]
    fn a_value_that_holds_the_end_of_a_code_block_cannot_end_it() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        // backticks mean nothing in the block
        assert_eq!(run(&conn, "\"a ``` b\"").content, "<code>\na ``` b\n</code>");
        // a closing tag in the value is split across two blocks, so the text is shown and nothing after it is read as Rana
        assert_eq!(code_block("a </code> b <script>x</script>"), "<code>\na <\n</code>\n\n<code>\n/code> b <script>x</script>\n</code>");
        assert_eq!(code_block("x </CODE >y"), "<code>\nx <\n</code>\n\n<code>\n/CODE >y\n</code>");
        assert_eq!(code_block("plain"), "<code>\nplain\n</code>");
    }

    #[test]
    fn last_note_is_the_note_that_was_open_before() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        plain(&conn, "o", "Other", "body", crate::content_type::NOTE);
        let n = run_input(&conn, "r", "(note-title *last-note*)", Some("Other"), now()).unwrap();
        assert!(n.content.ends_with("<code>\nOther\n</code>"), "{}", n.content);
        let n = run_input(&conn, "r", "*last-note*", None, now()).unwrap();
        assert!(n.content.ends_with("<code>\n#false\n</code>"), "{}", n.content);
    }

    #[test]
    fn only_a_repl_note_runs_inputs_and_an_empty_input_is_refused() {
        let conn = crate::db::open_scratch().unwrap();
        plain(&conn, "p", "Prose", "", crate::content_type::NOTE);
        assert!(run_input(&conn, "p", "1", None, now()).unwrap_err().contains("not a REPL note"));
        repl(&conn, &[]);
        assert!(run_input(&conn, "r", "  \n", None, now()).is_err());
    }

    fn repl_as(conn: &Connection, id: &str) {
        let n = NoteIn { id: id.into(), title: format!("REPL {id}"), content: String::new(), content_type: crate::content_type::REPL.into(), tags: vec![], fields: vec![] };
        note::write_note(conn, &n).unwrap();
    }

    fn full(conn: &Connection, id: &str, input: &str) -> Result<Outcome, String> {
        run_input_full(conn, id, input, None, now()).map(|mut o| {
            o.note = without_inputs(o.note);
            o
        })
    }

    #[test]
    fn a_chat_makes_a_chat_note_and_asks_for_it_to_be_started_without_logging_the_handle() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        repl_as(&conn, "rc1");
        let out = full(&conn, "rc1", "(chat \"How do I create a note?\" :max-tokens 64)").unwrap();
        assert_eq!(out.note.content, "> How do I create a note?", "the handle is not logged, the question is");
        assert_eq!(out.chats.len(), 1);
        let req = &out.chats[0];
        assert_eq!((req.prompt.as_str(), req.repl_note_id.as_str()), ("How do I create a note?", "rc1"));
        // a chat the REPL makes is its own: named for it, tagged repl, and saying whose it is
        assert!(req.chat_note_title.starts_with("Chat-REPL-20"), "{}", req.chat_note_title);
        let chat = note::load_note(&conn, &req.chat_note_id).unwrap().unwrap();
        assert!(chat.tags.iter().any(|t| t == "repl") && chat.tags.iter().any(|t| t == "llm"), "{:?}", chat.tags);
        assert_eq!(field(&chat, "repl.owner"), "rc1");
        assert_eq!(chat.content_type, crate::content_type::LLM);
        assert_eq!(field(&chat, "max-tokens"), "64", "what the call gave is what the chat is set to");
        assert_eq!(crate::model_note::setting(&conn, &chat, "context-window").unwrap(), "32768", "and the rest is the template's");
        assert!(out.notice.as_deref().unwrap().contains(&format!("chat started in \"{}\"", req.chat_note_title)), "{:?}", out.notice);
        // :new-note starts another, named the same way and kept apart, in the same minute too
        let a = full(&conn, "rc1", "(chat \"one\" :new-note #t)").unwrap().chats.remove(0);
        let b = full(&conn, "rc1", "(chat \"two\" :new-note #t)").unwrap().chats.remove(0);
        assert!(a.chat_note_title.starts_with("Chat-REPL-") && a.chat_note_id != b.chat_note_id && a.chat_note_title != b.chat_note_title);
    }

    #[test]
    fn a_chat_asks_only_in_a_chat_the_repl_owns_and_says_what_it_cannot_do() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        repl_as(&conn, "rc2");
        // a chat of yours is not asked in, and a chat the REPL makes is not named by you: the REPL is read-only
        crate::llm::new_chat_in(&conn, Some("Talk"), &Default::default(), None).unwrap();
        let e = |src: &str| full(&conn, "rc2", src).unwrap_err();
        assert!(e("(chat \"two\" :note \"Talk\")").contains("does not own"));
        assert!(e("(chat \"x\" :new-note \"Mine\")").contains("named for it"));
        assert!(note::find_note_id(&conn, "Mine").is_err(), "nothing is made");
        assert!(e("(chat \"  \")").contains("prompt is empty"));
        assert!(e("(chat \"x\" :max-tokens 0)").contains("whole number"));
    }

    #[test]
    fn a_repl_asks_its_next_question_in_the_chat_it_made() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        repl_as(&conn, "own1");
        repl_as(&conn, "own2");
        let first = full(&conn, "own1", "(chat \"one\")").unwrap().chats.remove(0);
        assert!(!first.reused);
        let chat = note::load_note(&conn, &first.chat_note_id).unwrap().unwrap();
        assert_eq!(field(&chat, "repl.owner"), "own1", "the chat says whose it is");
        // the next question goes to the same chat, and the notice says so
        let second = full(&conn, "own1", "(chat \"two\")").unwrap();
        assert_eq!(second.chats[0].chat_note_id, first.chat_note_id);
        assert!(second.chats[0].reused && second.notice.as_deref().unwrap().contains("asking again in"), "{:?}", second.notice);
        // another REPL has a chat of its own
        let other = full(&conn, "own2", "(chat \"hi\")").unwrap().chats.remove(0);
        assert_ne!(other.chat_note_id, first.chat_note_id);
        // :new-note starts another, which is then the one asked in
        let fresh = full(&conn, "own1", "(chat \"new\" :new-note #t)").unwrap().chats.remove(0);
        assert_ne!(fresh.chat_note_id, first.chat_note_id);
        assert_eq!(full(&conn, "own1", "(chat \"again\")").unwrap().chats[0].chat_note_id, fresh.chat_note_id);
        // settings are for a new chat: on one that exists they are an error that says what to do
        let e = full(&conn, "own1", "(chat \"x\" :max-tokens 5)").unwrap_err();
        assert!(e.contains(&format!("already has the chat \"{}\"", fresh.chat_note_title)) && e.contains(":new-note #t"), "{e}");
        assert_eq!(full(&conn, "own1", "(chat \"x\" :new-note #t :max-tokens 5)").unwrap().chats.len(), 1);
        // a chat that was deleted is made again
        let gone = full(&conn, "own2", "(chat \"hi\")").unwrap().chats.remove(0);
        crate::note::remove_note(&conn, &gone.chat_note_id).unwrap();
        let again = full(&conn, "own2", "(chat \"hi\")").unwrap().chats.remove(0);
        assert_ne!(again.chat_note_id, gone.chat_note_id);
        assert!(!again.reused);
    }

    #[test]
    fn thinking_can_be_said_for_one_turn_and_never_changes_the_chat_note() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        repl_as(&conn, "th1");
        let first = full(&conn, "th1", "(chat \"one\")").unwrap().chats.remove(0);
        assert_eq!(first.thinking, None, "not said: the note decides");
        // the same chat, asked again with thinking off, and then on
        let off = full(&conn, "th1", "(chat \"two\" :thinking #f)").unwrap().chats.remove(0);
        assert_eq!((off.chat_note_id.as_str(), off.thinking, off.reused), (first.chat_note_id.as_str(), Some(false), true));
        let on = full(&conn, "th1", "(chat \"three\" :thinking #t)").unwrap().chats.remove(0);
        assert_eq!(on.thinking, Some(true));
        // it is not a setting of the note: the note still says what the template said
        let chat = note::load_note(&conn, &first.chat_note_id).unwrap().unwrap();
        assert_eq!(field(&chat, "thinking"), "on");
        // a new chat takes the template's default for the note, and the turn says its own
        let fresh = full(&conn, "th1", "(chat \"new\" :new-note #t :thinking #f)").unwrap().chats.remove(0);
        assert_eq!(fresh.thinking, Some(false));
        assert_eq!(field(&note::load_note(&conn, &fresh.chat_note_id).unwrap().unwrap(), "thinking"), "on");
    }

    #[test]
    fn a_chat_that_is_nearly_full_is_left_for_a_new_one() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        repl_as(&conn, "full1");
        let first = full(&conn, "full1", "(chat \"one\" :context-window 512)").unwrap().chats.remove(0);
        // 512 tokens is about 1500 characters of conversation, and 70% of it is the line
        let mut chat = note::load_note(&conn, &first.chat_note_id).unwrap().unwrap();
        assert!(!crate::llm::is_nearly_full(&conn, &chat));
        chat.content = "x".repeat(1100);
        note::write_note(&conn, &as_in(&chat)).unwrap();
        let next = full(&conn, "full1", "(chat \"two\")").unwrap();
        assert!(next.chats[0].rolled_over && !next.chats[0].reused && next.chats[0].chat_note_id != first.chat_note_id);
        assert!(next.notice.as_deref().unwrap().contains("nearly full"), "{:?}", next.notice);
    }

    #[test]
    fn get_says_what_the_model_is_doing_and_then_the_answer() {
        use crate::chat_jobs::{register, set, Status};
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        repl_as(&conn, "rc3");
        let req = full(&conn, "rc3", "(chat \"hi\")").unwrap().chats.remove(0);
        // asking in the same input is too early: the chat starts when the input is over
        assert!(full(&conn, "rc3", "(get (chat \"x\"))").unwrap_err().contains("no such chat"));
        register(&req);
        let status = |src: &str| {
            let o = full(&conn, "rc3", src).unwrap();
            (o.notice, o.note.content)
        };
        assert_eq!(status("(get *last-chat*)"), (Some("model-queued".into()), "> hi".to_string()), "a status is shown, not logged (the log has only the question)");
        set(&req.handle, Status::Thinking);
        assert_eq!(status("(get *last-chat*)").0.as_deref(), Some("model-thinking"));
        assert!(status("(thinking? *last-chat*)").1.ends_with("\n\n<code>\n#true\n</code>"));
        set(&req.handle, Status::Responding);
        assert_eq!(status("(get *last-chat*)").0.as_deref(), Some("model-responding"));
        set(&req.handle, Status::Done("# Hello\n\nUse `:new`.".into()));
        let before = status("(why? *last-chat*)").1;
        assert!(before.contains("it has not failed: it is done"), "{before}");
        let answered = full(&conn, "rc3", "(get *last-chat*)").unwrap();
        assert_eq!(answered.notice, None);
        assert!(answered.note.content.ends_with("<code>\n# Hello\n\nUse `:new`.\n</code>"), "an answer is a value: fenced, as it is\n{}", answered.note.content);
        // as Rana, if you say so
        let rana = full(&conn, "rc3", "(rana (get *last-chat*))").unwrap();
        assert!(rana.note.content.ends_with("\n\n# Hello\n\nUse `:new`."), "{}", rana.note.content);
    }

    #[test]
    fn why_and_cancel_work_on_a_handle() {
        use crate::chat_jobs::{register, set, Status};
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        repl_as(&conn, "rc4");
        let req = full(&conn, "rc4", "(chat \"hi\")").unwrap().chats.remove(0);
        register(&req);
        set(&req.handle, Status::NotFound("model file not found: x.gguf".into()));
        assert_eq!(full(&conn, "rc4", "(get *last-chat*)").unwrap().notice.as_deref(), Some("model-not-found"));
        assert!(full(&conn, "rc4", "(why *last-chat*)").unwrap().note.content.contains("model file not found: x.gguf"));
        let req2 = full(&conn, "rc4", "(chat \"again\")").unwrap().chats.remove(0);
        register(&req2);
        assert!(full(&conn, "rc4", "(cancel *last-chat*)").unwrap().note.content.ends_with("#true\n</code>"));
        assert_eq!(full(&conn, "rc4", "(get *last-chat*)").unwrap().notice.as_deref(), Some("model-cancelled"));
        assert!(full(&conn, "rc4", "(cancel 5)").unwrap_err().contains("not a chat"));
    }

    #[test]
    fn a_definition_that_starts_a_chat_is_used_once_and_not_kept() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        repl_as(&conn, "rc5");
        let out = full(&conn, "rc5", "(define y 5) (define h (chat \"hi\")) y").unwrap();
        assert_eq!(out.chats.len(), 1, "it ran once, for this input");
        let prelude = field(&out.note, PRELUDE);
        assert!(prelude.contains("(define y 5)") && !prelude.contains("chat"), "{prelude}");
        assert!(out.notice.as_deref().unwrap().contains("not kept for the next input"), "{:?}", out.notice);
        assert!(full(&conn, "rc5", "y").unwrap().chats.is_empty(), "the next input starts nothing");
    }

    #[test]
    fn a_chat_answer_is_added_to_the_log_as_rana() {
        let conn = crate::db::open_scratch().unwrap();
        repl_as(&conn, "rc6");
        append_result(&conn, "rc6", "# Hello\n\nUse `:new`.\n").unwrap();
        append_result(&conn, "rc6", "   ").unwrap();
        run_input_full(&conn, "rc6", "(+ 1 2)", None, now()).unwrap();
        append_result(&conn, "rc6", "Second **answer**").unwrap();
        assert_eq!(note::load_note(&conn, "rc6").unwrap().unwrap().content, "# Hello\n\nUse `:new`.\n\n```rana-in\n(+ 1 2)\n```\n\n<code>\n3\n</code>\n\nSecond **answer**");
        assert!(append_result(&conn, "nope", "x").is_err());
    }

    #[test]
    fn what_an_input_prints_is_logged_as_a_block_before_what_it_gives() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        assert_eq!(run(&conn, "(display \"hello *there* [[x]]\")").content, "<code>\nhello *there* [[x]]\n</code>");
        let n = run(&conn, "(begin (display \"a\") (newline) (display \"b\") 42)");
        assert!(n.content.ends_with("\n\n<code>\na\nb\n</code>\n\n<code>\n42\n</code>"), "{}", n.content);
        // a trailing newline is not a blank line in the log; numbers and lists print as they read
        let n = run(&conn, "(begin (displayln \"x\") (display 5) (display \" \") (display '(1 \"two\")))");
        // (a list prints as Steel prints it: the strings inside it keep their quotes)
        assert!(n.content.ends_with("<code>\nx\n5 (1 \"two\")\n</code>"), "{}", n.content);
        // write and print keep the quotes of a string
        let n = run(&conn, "(begin (write \"w\") (print \"p\") (println 1))");
        assert!(n.content.ends_with("<code>\n\"w\"\"p\"1\n</code>"), "{}", n.content);
        // a port argument is not printed
        let n = run(&conn, "(display \"to a port\" (current-output-port))");
        assert!(n.content.ends_with("<code>\nto a port\n</code>"), "{}", n.content);
    }

    #[test]
    fn printing_that_fails_part_way_logs_nothing_and_the_prelude_printing_is_not_the_inputs() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[("prelude", "(display \"from the prelude\")")]);
        let before = note::load_note(&conn, "r").unwrap().unwrap().content;
        assert!(run_input(&conn, "r", "(begin (display \"half\") (car '()))", None, now()).is_err());
        assert_eq!(note::load_note(&conn, "r").unwrap().unwrap().content, before);
        let n = run(&conn, "(+ 1 2)");
        assert_eq!(n.content, "<code>\n3\n</code>", "what the prelude printed is not in the log");
        let n = run(&conn, "(display \"mine\")");
        assert!(n.content.ends_with("<code>\nmine\n</code>") && !n.content.contains("prelude"), "{}", n.content);
    }

    #[test]
    fn a_loop_that_prints_too_much_is_cut() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        let n = run(&conn, "(let loop ([i 0]) (if (< i 150000) (begin (display \"0123456789\") (loop (+ i 1))) 0))");
        assert!(n.content.contains("more than 1000 KB printed"), "{}", &n.content[n.content.len().saturating_sub(200)..]);
        assert!(n.content.len() < 1_100_000, "{}", n.content.len());
    }

    #[test]
    fn the_log_drops_its_oldest_entries_past_the_cap() {
        let log = "<code>\na\n</code>\n\n<code>\nb\n</code>\n\n<code>\nc\n</code>";
        assert_eq!(trim_log(log, 1000), log);
        assert_eq!(trim_log(log, 34), "<code>\nb\n</code>\n\n<code>\nc\n</code>");
        assert_eq!(trim_log(log, 33), "<code>\nc\n</code>");
        assert_eq!(trim_log(log, 16), "<code>\nc\n</code>");
        assert_eq!(trim_log(log, 15), "");
    }

    #[test]
    fn top_forms_are_found_through_strings_comments_and_chars() {
        assert_eq!(top_forms("(a (b)) x \"(c)\" ; (d)\n[e f] #\\( (g)"), vec!["(a (b))", "[e f]", "(g)"]);
    }

    #[test]
    fn repl_render_errors_log_to_tmp_log_repl_and_keep_the_repl_note_clean() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        let bad = "Hello\n\n<image src=\"https://example.com/a.png\"/>";
        let html = crate::note::render_page(Some(&conn), bad, crate::content_type::REPL, Some("r"));
        assert!(!html.contains("class=\"error\""), "REPL page should stay clean: {html}");
        assert!(!html.contains("shows nothing from the web"), "REPL page should stay clean: {html}");
        assert!(html.contains("Hello"), "{html}");

        let log_id = note::find_note_id(&conn, ERROR_LOG_TITLE).expect("@:/tmp/log/repl should be created");
        let log = note::load_note(&conn, &log_id).unwrap().unwrap();
        assert_eq!(log.content_type, crate::content_type::PLAIN);
        assert!(log.content.contains("line 3: <image> shows nothing from the web"), "{}", log.content);

        // Rendering the same REPL again does not duplicate the consecutive log entry.
        let _ = crate::note::render_page(Some(&conn), bad, crate::content_type::REPL, Some("r"));
        let log2 = note::load_note(&conn, &log_id).unwrap().unwrap();
        assert_eq!(log2.content, log.content);
    }
}

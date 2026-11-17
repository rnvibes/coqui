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
/// or `#f`), and one `(define name value)` for each field of the note that can be a name. A number or a boolean keeps its
/// type; anything else is text. Fields the app relies on (`coqui:`) are not bound.
fn header(note: &NoteOut, now: jiff::Timestamp, last_note: Option<&str>) -> Result<String, String> {
    let now = jiff::Timestamp::from_second(now.as_second()).map_err(|e| e.to_string())?;
    let mut out = format!("(define now {})\n", quote(&now.to_string()));
    match last_note {
        Some(t) if !t.trim().is_empty() => out.push_str(&format!("(define *last-note* (note {}))\n", quote(t))),
        _ => out.push_str("(define *last-note* #f)\n"),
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
    let chars: Vec<(usize, char)> = src.char_indices().collect();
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

/// A block that shows `body` as typed: a fence longer than any run of backticks inside it.
fn fenced(body: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in body.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat((longest + 1).max(3));
    format!("{fence}\n{body}\n{fence}")
}

/// The log with its oldest entries dropped until it is no more than `cap` bytes: it is cut where a fenced block starts.
pub fn trim_log(log: &str, cap: usize) -> String {
    let mut at = 0;
    while log.len() - at > cap {
        match log[at + 1..].find("\n\n```") {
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
pub fn run_input(conn: &Connection, id: &str, input: &str, last_note: Option<&str>, now: jiff::Timestamp) -> Result<NoteOut, String> {
    let input = input.trim_end();
    if input.trim().is_empty() {
        return Err("nothing to run".into());
    }
    let note = load_repl(conn, id)?;
    let setup = format!("{}{}\n", header(&note, now, last_note)?, field(&note, PRELUDE));

    let mut after = String::new();
    let mut keep: Vec<String> = Vec::new();
    let mut body = String::new();
    // a backslash before an opening bracket says it is prose: `\(lenght x\)` is the text `(lenght x)`, not code
    let escaped = escaped_prose(input);
    let scheme = escaped.is_none().then(|| crate::script::inspect(&setup, input, &note::ConnVault::new(conn), Some(id)));
    match scheme {
        None => {
            let text = escaped.unwrap_or_default();
            if let Some(d) = crate::markup::parse_full(&text).errors.first() {
                return Err(format!("not Rana (line {}: {})", d.line, d.msg));
            }
            after = text;
        }
        Some(Ok(done)) => {
            crate::writes::apply(conn, done.edits)?;
            keep = top_forms(input).into_iter().filter(|f| is_definition(f)).collect();
            let value = done.value.trim_end();
            if done.page {
                after = done.note;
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
            after = input.to_string();
        }
    }
    // the input may have written to this very note: add to it as it is now
    let current = load_repl(conn, id)?;
    let mut out = as_in(&current);
    // the log holds what an input gave and nothing else: no echo of the input, no prompt. A value is a block that shows it
    // as it is; a page, or Rana, is written as it is for the page to draw. An input that gave nothing adds nothing.
    let mut entry = String::new();
    if !body.is_empty() {
        entry = fenced(&body);
    }
    if !after.trim().is_empty() {
        if !entry.is_empty() {
            entry.push_str("\n\n");
        }
        entry.push_str(after.trim_end());
    }
    if !entry.is_empty() {
        out.content = if out.content.trim().is_empty() { entry } else { format!("{}\n\n{entry}", out.content.trim_end()) };
        out.content = trim_log(&out.content, LOG_CAP);
    }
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
    load_repl(conn, id)
}

/// The prompt of a REPL note, for the page to show before the box.
#[tauri::command]
pub fn repl_prompt(state: tauri::State<crate::vault::AppState>, id: String, last_note: Option<String>) -> Result<String, String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    let note = load_repl(&session.conn, &id)?;
    prompt_of(&session.conn, &note, last_note.as_deref(), jiff::Timestamp::now())
}

/// Run an input in a REPL note; gives the note as it is after.
#[tauri::command]
pub fn repl_run(state: tauri::State<crate::vault::AppState>, id: String, input: String, last_note: Option<String>) -> Result<NoteOut, String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    run_input(&session.conn, &id, &input, last_note.as_deref(), jiff::Timestamp::now())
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

    fn run(conn: &Connection, input: &str) -> NoteOut {
        run_input(conn, "r", input, None, now()).unwrap()
    }

    #[test]
    fn a_value_is_logged_as_a_terminal_shows_it() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        let n = run(&conn, "(+ 1 2 3)");
        assert_eq!(n.content, "```\n6\n```");
        let n = run(&conn, "\"hello *world* [[x]]\"");
        assert!(n.content.ends_with("```\nhello *world* [[x]]\n```"), "{}", n.content);
        assert_eq!(n.content, "```\n6\n```\n\n```\nhello *world* [[x]]\n```", "entries are blocks of their own");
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
        assert!(run(&conn, "dose").content.ends_with("\n\n```\n5\n```"));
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
        assert!(run(&conn, "(twice 21)").content.ends_with("```\n42\n```"));
        let n = run(&conn, "(define y 5) (+ y 1)");
        assert_eq!(field(&n, PRELUDE), "(define (twice x) (* 2 x))\n(define y 5)");
        assert!(n.content.ends_with("```\n6\n```"));
        run(&conn, "(define y 5)");
        assert_eq!(field(&note::load_note(&conn, "r").unwrap().unwrap(), PRELUDE).matches("(define y 5)").count(), 1, "kept once");
        // a name the prelude already defines can be defined again at the prompt, and the later one wins
        let n = run(&conn, "(define y 7) y");
        assert!(n.content.ends_with("```\n7\n```"), "{}", n.content);
        assert!(run(&conn, "y").content.ends_with("```\n7\n```"), "the newer definition is the one kept last");
        // a form with `define` only inside a string or a comment is not a definition
        let n = run(&conn, "\"(define z 1)\" ; (define w 2)");
        assert!(!field(&n, PRELUDE).contains("define z") && !field(&n, PRELUDE).contains("define w"));
    }

    #[test]
    fn the_fields_of_the_note_are_variables() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[("dose", "5"), ("brand", "Bayer"), ("on", "true"), ("coqui:secret", "x"), ("has space", "y")]);
        assert!(run(&conn, "(* dose 2)").content.ends_with("```\n10\n```"));
        assert!(run(&conn, "brand").content.ends_with("```\nBayer\n```"));
        assert!(run(&conn, "(if on 1 2)").content.ends_with("```\n1\n```"));
        assert!(run_input(&conn, "r", "(list coqui:secret)", None, now()).is_err(), "an app field is not bound");
    }

    #[test]
    fn the_prelude_runs_before_every_input_and_can_require_a_library() {
        let conn = crate::db::open_scratch().unwrap();
        plain(&conn, "l", "@:/lib/units", "(provide mg->g)\n(define (mg->g x) (/ x 1000))", crate::content_type::SCHEME);
        repl(&conn, &[("prelude", "(require \"@:/lib/units\")")]);
        assert!(run(&conn, "(mg->g 2000)").content.ends_with("```\n2\n```"));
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
        assert!(n.content.ends_with("```\n2\n```"), "{}", n.content);
        assert!(field(&n, PRELUDE).starts_with("; Scheme that runs") && field(&n, PRELUDE).ends_with("(define (inc x) (+ x 1))"));
        assert!(run_input(&conn, &made.id, "(inc 41)", None, now()).unwrap().content.ends_with("```\n42\n```"));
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
        assert_eq!(prompt(&[]), (Ok("rana> ".to_string()), "```\n1\n```".to_string()));
        assert_eq!(prompt(&[("prompt", "> ")]).0, Ok("> ".to_string()));
        assert_eq!(prompt(&[("prompt", "(string-append \"[\" (format :time \"%Y\" now) \"] > \")")]).0, Ok("[2026] > ".to_string()));
        let (shown, log) = prompt(&[("prompt", "(car '())")]);
        assert!(shown.unwrap_err().starts_with("the prompt:"));
        assert_eq!(log, "```\n1\n```", "a prompt that does not run does not stop an input");
    }

    #[test]
    fn a_page_is_written_as_rana_after_its_block() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        assert_eq!(run(&conn, "(h1 \"Report\")").content, "# Report");
    }

    #[test]
    fn a_fence_is_longer_than_any_run_of_backticks_inside_it() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        let n = run(&conn, "\"a ``` b\"");
        assert_eq!(n.content, "````\na ``` b\n````");
    }

    #[test]
    fn writes_are_applied_at_once_to_this_note_and_others() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        plain(&conn, "o", "Other", "x", crate::content_type::NOTE);
        run(&conn, "(coqui:append \"!\" :note \"Other\")");
        run(&conn, "(coqui:write-field 7 :n :note \"Other\")");
        let o = note::load_note(&conn, "o").unwrap().unwrap();
        assert_eq!(o.content, "x!");
        assert_eq!(field(&o, "n"), "7");
        // a write to the REPL note itself changes its fields, and the entry is still added
        let n = run(&conn, "(coqui:write-field 3 :dose)");
        assert_eq!(field(&n, "dose"), "3");
        assert_eq!(n.content, "", "a write gives nothing, so the log has nothing");
        assert!(run(&conn, "(* dose 2)").content.ends_with("```\n6\n```"), "and the next input sees it");
    }

    #[test]
    fn last_note_is_the_note_that_was_open_before() {
        let conn = crate::db::open_scratch().unwrap();
        repl(&conn, &[]);
        plain(&conn, "o", "Other", "body", crate::content_type::NOTE);
        let n = run_input(&conn, "r", "(note-title *last-note*)", Some("Other"), now()).unwrap();
        assert!(n.content.ends_with("```\nOther\n```"), "{}", n.content);
        let n = run_input(&conn, "r", "*last-note*", None, now()).unwrap();
        assert!(n.content.ends_with("```\n#false\n```"), "{}", n.content);
    }

    #[test]
    fn only_a_repl_note_runs_inputs_and_an_empty_input_is_refused() {
        let conn = crate::db::open_scratch().unwrap();
        plain(&conn, "p", "Prose", "", crate::content_type::NOTE);
        assert!(run_input(&conn, "p", "1", None, now()).unwrap_err().contains("not a REPL note"));
        repl(&conn, &[]);
        assert!(run_input(&conn, "r", "  \n", None, now()).is_err());
    }

    #[test]
    fn the_log_drops_its_oldest_entries_past_the_cap() {
        let log = "```\na\n```\n\n```\nb\n```\n\n```\nc\n```";
        assert_eq!(trim_log(log, 1000), log);
        assert_eq!(trim_log(log, 20), "```\nb\n```\n\n```\nc\n```");
        assert_eq!(trim_log(log, 19), "```\nc\n```");
        assert_eq!(trim_log(log, 9), "```\nc\n```");
        assert_eq!(trim_log(log, 8), "");
    }

    #[test]
    fn top_forms_are_found_through_strings_comments_and_chars() {
        assert_eq!(top_forms("(a (b)) x \"(c)\" ; (d)\n[e f] #\\( (g)"), vec!["(a (b))", "[e f]", "(g)"]);
    }
}

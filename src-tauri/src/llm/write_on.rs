//! Writing on in a note, a sentence at a time: the model is given the note up to the cursor, says one sentence (or one
//! list item, table or block of code), and is held there. Asked again with that sentence in its place, it goes on from
//! where it was; asked with any other text before the cursor, it starts afresh. What is after the cursor is never given.
//!
//! One reply is held at a time. It holds the model, so it is let go when another model is wanted, when the vault is closed
//! or a note is locked (it has the note's text), and after `HELD_FOR`.

use super::*;

const PROMPT: &str = "You are writing inside the user's note, at their cursor. The user's message is the note up to the cursor. \
Go on from exactly where it ends. If it ends with a question, answer it. Write only the new text, in the language and manner of the note: \
no greeting, no preamble, no remark about the note, and nothing that is already in it.";
const SUMMARY_PROMPT: &str = "Summarize the start of the user's note for someone who will go on writing it. Keep names, numbers, decisions, \
open questions and the manner of writing. If the text begins with a summary of what came before, make one summary of it all. Write only the summary.";
const SUMMARY_TOKENS: u32 = 512;
/// How long a reply waits for the next press.
const HELD_FOR: Duration = Duration::from_secs(120);
/// How many tokens before the cursor are given as they are written when the rest is summarized.
const TAIL: std::ops::RangeInclusive<usize> = 100..=200;

/// What to put at the cursor, and whether the model has nothing more to say.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Written {
    pub text: String,
    pub done: bool,
}

/// A reply between two sentences. (The turn goes before its chat, and both before the model.)
struct Held {
    turn: teke_chat::ChatTurn,
    _chat: Chat,
    _model: crate::model_pool::Lease<teke::Model>,
    path: String,
    /// The text before the cursor if nothing but what was given has been written there.
    before: String,
    /// What the model has said past the sentence it was held at.
    ahead: String,
}

/// The start of a note that was too long for the model, and its summary.
struct Summary {
    of: String,
    text: String,
}

#[derive(Default)]
struct Slot {
    held: Option<Held>,
    summary: Option<Summary>,
    /// What stops the sentence being written now.
    writing: Option<Arc<Switch>>,
    /// The models being waited for.
    wanted: Vec<String>,
    /// Counts what is put in the slot or thrown out of it, so that what was begun before either is not kept.
    age: u64,
}

fn slot() -> std::sync::MutexGuard<'static, Slot> {
    static SLOT: OnceLock<Mutex<Slot>> = OnceLock::new();
    SLOT.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner())
}

/// Forget the reply that is held, stop the one being written, and drop what is kept of the note.
pub fn forget_writing() {
    let mut s = slot();
    s.age += 1;
    s.summary = None;
    let (held, writing) = (s.held.take(), s.writing.clone());
    drop(s);
    if let Some(w) = writing {
        w.stop();
    }
    drop(held); // waits for the model to stop, so not with the slot locked
}

/// The model at a path is wanted, for as long as this lives.
pub(crate) struct Wanted(String);

/// Let go of a held reply of any other model, which would keep the one at `path` from being loaded.
pub(crate) fn make_way(path: &str) -> Wanted {
    let mut s = slot();
    s.wanted.push(path.to_string());
    let held = s.held.take_if(|h| h.path != path);
    drop(s);
    drop(held);
    Wanted(path.to_string())
}

impl Drop for Wanted {
    fn drop(&mut self) {
        let mut s = slot();
        if let Some(at) = s.wanted.iter().position(|p| *p == self.0) {
            s.wanted.swap_remove(at);
        }
    }
}

/// Let go of a held reply of the model at `path`, which is to be unloaded.
pub(crate) fn let_go(path: &str) {
    let held = slot().held.take_if(|h| h.path == path);
    drop(held);
}

// ---- where a sentence ends --------------------------------------------------------------------------------------------

/// Words with a full stop that ends no sentence.
const SHORT: &[&str] = &["mr", "mrs", "ms", "dr", "prof", "st", "vs", "e.g", "i.e", "cf", "fig", "no", "approx", "jr", "sr", "al"];

/// How much of `text` is one step: a sentence with what closes it, a line, or a whole block of code, math or table. None
/// when more is needed to tell, which is never so once the model is `done`. A step takes the space before it along.
fn step_end(text: &str, done: bool) -> Option<usize> {
    let start = text.len() - text.trim_start().len();
    let body = &text[start..];
    if body.is_empty() {
        return None;
    }
    let all = done.then_some(text.len());
    // a mark of two or three characters that has only begun
    if !done && ["```", "$$"].iter().any(|m| m.starts_with(body)) {
        return None;
    }
    for fence in ["```", "$$"] {
        if let Some(inside) = body.strip_prefix(fence) {
            let Some(close) = inside.find(&format!("\n{fence}")).or_else(|| (fence == "$$").then(|| inside.find(fence)).flatten()) else { return all };
            let past = start + fence.len() + close;
            return match text[past + 1..].find('\n') {
                Some(eol) => Some(past + 1 + eol),
                None => all,
            };
        }
    }
    if body.starts_with('|') {
        let mut at = start;
        for line in body.split_inclusive('\n') {
            if !line.trim_start().starts_with('|') && !(line.trim().is_empty() && !line.ends_with('\n')) {
                return Some(at - 1);
            }
            at += line.len();
        }
        return all;
    }

    let mut code = false;
    let mut chars = body.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '\n' => return Some(start + i),
            '`' => code = !code,
            '.' | '!' | '?' | '…' | '。' | '！' | '？' if !code => {
                let mut end = i + c.len_utf8();
                while let Some(&(j, n)) = chars.peek() {
                    if !".!?…。！？\"'”’»)]*_~".contains(n) {
                        break;
                    }
                    end = j + n.len_utf8();
                    chars.next();
                }
                let said = &body[..end];
                // bold that is still open goes on into the next sentence
                if said.matches("**").count() % 2 == 1 {
                    continue;
                }
                if "。！？".contains(c) {
                    return Some(start + end);
                }
                let rest = &body[end..];
                let Some(next) = rest.trim_start_matches([' ', '\t']).chars().next() else {
                    if done {
                        return all;
                    }
                    return None;
                };
                let apart = rest.starts_with(char::is_whitespace);
                if apart && (next == '\n' || c != '.' || (!next.is_lowercase() && !abbreviated(&body[..i]))) {
                    return Some(start + end);
                }
            }
            _ => {}
        }
    }
    all
}

/// Whether the full stop after `said` is an abbreviation's, an initial's, or that of a number in a list.
fn abbreviated(said: &str) -> bool {
    let word = said.rsplit(|c: char| c.is_whitespace() || "([\"'“‘*_".contains(c)).next().unwrap_or("");
    let first = said.trim_start_matches(['*', '_', ' ']).len() == word.len();
    let initial = word.chars().count() == 1 && word != "I" && word.chars().all(char::is_uppercase);
    initial || SHORT.contains(&word.to_lowercase().as_str()) || (first && !word.is_empty() && word.chars().all(|c| c.is_ascii_digit()))
}

/// The last sentence of `text`, or the start of one that is not finished.
fn last_sentence(text: &str) -> &str {
    let mut at = 0;
    while let Some(n) = step_end(&text[at..], true) {
        if at + n >= text.len() {
            break;
        }
        at += n;
    }
    text[at..].trim()
}

// ---- fitting it in ----------------------------------------------------------------------------------------------------

/// Rana whose `@(...)` and `{{...}}` are text: what a model writes is not run, and shows no other note. Code and math are
/// text as they are.
fn inert(rana: &str) -> String {
    let mut out = String::with_capacity(rana.len());
    let mut at = 0;
    while at < rana.len() {
        let rest = &rana[at..];
        let verbatim = [("<code", "</code>"), ("<math", "</math>"), ("```", "```"), ("`", "`"), ("\\", "")]
            .iter()
            .find(|(open, _)| rest.starts_with(open))
            .map(|(open, close)| match rest[open.len()..].find(close) {
                Some(_) if close.is_empty() => open.len() + rest[open.len()..].chars().next().map_or(0, char::len_utf8),
                Some(n) => open.len() + n + close.len(),
                None => open.len(),
            });
        let n = verbatim.unwrap_or_else(|| rest.chars().next().map_or(1, char::len_utf8));
        if rest.starts_with("@(") || rest.starts_with("{{") {
            out.push('\\');
        }
        out.push_str(&rest[..n]);
        at += n;
    }
    out
}

/// `said` as it goes into a note of this type. The space around it is as the model gave it.
fn as_note(said: &str, content_type: &str) -> String {
    if content_type != crate::content_type::NOTE {
        return said.to_string();
    }
    let core = said.trim();
    let space = &said[..said.len() - said.trim_start().len()];
    let mut rana = inert(crate::markdown::to_rana(core).trim());
    // an item set in under another, whose place in the list was in the space before it
    let indent = space.rsplit('\n').next().map_or(0, str::len);
    let space = match rana.chars().next() {
        Some(mark @ ('*' | '+')) if indent > 0 && space.contains('\n') && rana[1..].starts_with(' ') => {
            rana.insert_str(0, &mark.to_string().repeat(if indent <= 4 { 1 } else { 2 }));
            &space[..space.len() - indent]
        }
        _ => space,
    };
    format!("{space}{rana}")
}

/// `text`, which goes on after `before`: an item follows the one above it with no blank line, which would end the list.
fn followed(before: &str, text: String, content_type: &str) -> String {
    let item = |line: &str| line.starts_with(['*', '+']) && line.trim_start_matches(['*', '+']).starts_with(' ');
    let new = text.trim_start_matches('\n');
    if content_type == crate::content_type::NOTE && text.starts_with("\n\n") && item(new) && item(before.lines().next_back().unwrap_or("")) {
        return format!("\n{new}");
    }
    text
}

/// The first thing said, joined to the text it goes after: without what it says over again, and apart from it as it must be.
fn joined(before: &str, said: &str, content_type: &str) -> String {
    let mut said = said.trim_start();
    let last = last_sentence(before);
    if last.chars().count() >= 8 {
        said = said.strip_prefix(last).unwrap_or(said).trim_start();
    }
    let said = as_note(said, content_type);
    let at_start = before.is_empty() || before.ends_with('\n');
    let block = ["# ", "## ", "### ", "* ", "- ", "+ ", "1. ", "```", "$$", "|", "> "].iter().any(|m| said.starts_with(m));
    let space = if at_start {
        ""
    } else if block {
        "\n\n"
    } else if before.ends_with(char::is_whitespace) || said.starts_with([',', '.', ';', ':', '!', '?', ')']) {
        ""
    } else {
        " "
    };
    format!("{space}{said}")
}

/// Where the end of `text` begins that is given as it is written: `TAIL` tokens of it, from the start of a sentence if one
/// starts there, or else of a word.
fn tail_start(text: &str, tokens: &dyn Fn(&str) -> usize) -> usize {
    let boundary = |mut at: usize| {
        while !text.is_char_boundary(at) {
            at += 1;
        }
        at
    };
    // (a token is seldom more than a word, so the search need not begin with the whole note)
    let mut low = boundary(text.len().saturating_sub(TAIL.end() * 16));
    let mut high = text.len();
    if tokens(&text[low..]) > *TAIL.end() {
        while high - low > 4 {
            let mid = boundary(low + (high - low) / 2);
            if mid >= high {
                break;
            }
            if tokens(&text[mid..]) > *TAIL.end() {
                low = mid;
            } else {
                high = mid;
            }
        }
        low = high;
    }
    let mut at = low;
    while let Some(n) = step_end(&text[at..], true).filter(|n| at + n < text.len()) {
        at += n;
        if tokens(&text[at..]) < *TAIL.start() {
            break;
        }
        return at;
    }
    low + text[low..].find(char::is_whitespace).unwrap_or(0)
}

/// `text` in pieces of about `size` tokens or less, cut between words.
fn pieces<'a>(text: &'a str, size: usize, tokens: &dyn Fn(&str) -> usize) -> Vec<&'a str> {
    if tokens(text) <= size || text.len() < 64 {
        return vec![text];
    }
    let mut mid = text.len() / 2;
    while !text.is_char_boundary(mid) {
        mid += 1;
    }
    let mid = text[..mid].rfind(char::is_whitespace).filter(|at| *at > 0).unwrap_or(mid);
    let (a, b) = text.split_at(mid);
    [pieces(a, size, tokens), pieces(b, size, tokens)].concat()
}

/// What the model is given for `before`: the text itself, or when it is more than `room` tokens, a summary of all but its end.
fn given(choice: &crate::model_note::Choice, model: &teke::Model, before: &str, room: usize, switch: &Switch, age: u64) -> Result<String, String> {
    let tokens = |t: &str| model.token_decoder().tokenize(t, false, false).len();
    if tokens(before) <= room {
        return Ok(before.to_string());
    }
    let with = |summary: &str, rest: &str| format!("Summary of the note so far:\n{summary}\n\nThe note goes on:\n{}", rest.trim_start());
    let kept = slot().summary.take();
    let kept = kept.filter(|s| before.starts_with(&s.of));
    // what was summarized for the sentence before this one still will do
    if let Some(s) = &kept {
        let text = with(&s.text, &before[s.of.len()..]);
        if before.len() > s.of.len() && tokens(&text) <= room {
            keep_summary(kept, age);
            return Ok(text);
        }
    }
    let at = tail_start(before, &tokens);
    let (mut summary, from) = kept.filter(|s| s.of.len() <= at).map_or((String::new(), 0), |s| (s.text, s.of.len()));
    for piece in pieces(&before[from..at], room - SUMMARY_TOKENS as usize, &tokens) {
        if switch.stopped() {
            return Err(CANCELLED.to_string());
        }
        summary = complete_once(choice, SUMMARY_PROMPT, &format!("{summary}\n\n{piece}"), SUMMARY_TOKENS, Some(false))?.trim().to_string();
    }
    let text = with(&summary, &before[at..]);
    keep_summary(Some(Summary { of: before[..at].to_string(), text: summary }), age);
    Ok(text)
}

fn keep_summary(summary: Option<Summary>, age: u64) {
    let mut s = slot();
    if s.age == age {
        s.summary = summary;
    }
}

// ---- writing ----------------------------------------------------------------------------------------------------------

impl Held {
    fn begin(choice: &crate::model_note::Choice, before: &str, window: u32, switch: &Switch, age: u64) -> Result<Held, String> {
        let model = crate::model_note::take(choice)?;
        if switch.stopped() {
            return Err(CANCELLED.to_string());
        }
        let most = model.context_length();
        let window = if most > 0 { window.min(most) } else { window };
        let prompt = given(choice, &model, before, window as usize * 3 / 4, switch, age)?;

        let prompts = Arc::new(PromptCatalog::builtin().map_err(|e| e.to_string())?);
        let mut params = SessionParams::from_config(&Config::default(), prompts, most);
        params.context.n_ctx = window;
        params.max_tokens = DEFAULT_MAX_TOKENS.min(window / 8);
        params.thinking = false;
        params.system_prompt = PROMPT.to_string();
        let chat = Chat::create(Arc::clone(&model), params).map_err(|e| e.to_string())?;
        let turn = chat.send(TurnRequest::new(prompt)).map_err(|e| e.to_string())?;
        Ok(Held { turn, _chat: chat, _model: model, path: choice.path.clone(), before: before.to_string(), ahead: String::new() })
    }

    /// The next step the model says, and whether it is the last. `so_far` is given what there is of it as it comes.
    fn next(&mut self, switch: &Switch, so_far: &dyn Fn(&str)) -> Result<(String, bool), String> {
        switch.attach(self.turn.control());
        let mut done = false;
        loop {
            if let Some(end) = step_end(&self.ahead, done) {
                if !done {
                    switch.pause(true);
                }
                let step = self.ahead.drain(..end).collect();
                return Ok((step, done && self.ahead.trim().is_empty()));
            }
            if done {
                return Ok((String::new(), true));
            }
            if !self.ahead.trim().is_empty() {
                so_far(&self.ahead);
            }
            match self.turn.next() {
                Some(ChatEvent::Delta(text)) => self.ahead.push_str(&text),
                Some(ChatEvent::Done { reason, .. }) => match reason {
                    FinishReason::Error(e) => return Err(e.to_string()),
                    FinishReason::Cancelled => return Err(CANCELLED.to_string()),
                    FinishReason::Stop | FinishReason::Limit => done = true,
                },
                Some(_) => {}
                None => done = true,
            }
        }
    }
}

/// Says that nothing is being written, however the writing ends.
struct Writing(Arc<Switch>, u64);

impl Writing {
    fn begin() -> Result<Writing, String> {
        let mut s = slot();
        while let Some(other) = &s.writing {
            if !other.stopped() {
                return Err("a sentence is being written already".to_string());
            }
            // one that was given up is still on its way out
            drop(s);
            std::thread::sleep(Duration::from_millis(20));
            s = slot();
        }
        let switch = Arc::new(Switch::default());
        s.writing = Some(Arc::clone(&switch));
        Ok(Writing(switch, s.age))
    }

    /// Keep the reply for the next press, unless it is to be let go already.
    fn hold(&self, held: Held) {
        let mut s = slot();
        if s.age != self.1 || self.0.stopped() || s.wanted.iter().any(|p| *p != held.path) {
            drop(s);
            return drop(held);
        }
        s.age += 1;
        let age = s.age;
        s.held = Some(held);
        drop(s);
        std::thread::spawn(move || {
            std::thread::sleep(HELD_FOR);
            let mut s = slot();
            let old = if s.age == age { s.held.take() } else { None };
            drop(s);
            drop(old);
        });
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        slot().writing = None;
    }
}

/// The next sentence after `before`, by the model `choice` gives, which is asked for only when a reply is to begin. `show` is
/// given what there is of the sentence each time there is more of it, as it would go into the note.
fn write_on(
    before: &str,
    content_type: &str,
    window: u32,
    show: &dyn Fn(String),
    choice: impl FnOnce() -> Result<crate::model_note::Choice, String>,
) -> Result<Written, String> {
    if before.trim().is_empty() {
        return Err("there is nothing before the cursor to go on from".to_string());
    }
    let writing = Writing::begin()?;
    let held = slot().held.take();
    if let Some(mut held) = held.filter(|h| h.before == before) {
        let shaped = |step: &str| followed(before, as_note(step, content_type), content_type);
        let (step, last) = held.next(&writing.0, &|step| show(shaped(step)))?;
        if !step.trim().is_empty() {
            let text = shaped(&step);
            if !last {
                held.before.push_str(&text);
                writing.hold(held);
            }
            return Ok(Written { text, done: last });
        }
        // it had nothing more to say: what is there now is a text to go on from like any other
    }
    let mut held = Held::begin(&choice()?, before, window, &writing.0, writing.1)?;
    let repeated = last_sentence(before);
    loop {
        // what may turn out to be the last sentence over again is not shown
        let (step, last) = held.next(&writing.0, &|step| {
            if !repeated.starts_with(step.trim()) {
                show(joined(before, step, content_type));
            }
        })?;
        let text = joined(before, &step, content_type);
        if text.trim().is_empty() {
            if last {
                return Err("the model had nothing to add".to_string());
            }
            continue; // it only said the last sentence over again
        }
        if !last {
            held.before.push_str(&text);
            writing.hold(held);
        }
        return Ok(Written { text, done: last });
    }
}

/// One more sentence at the cursor of a note: `before` is the note's text up to it. `so_far` is sent the sentence as it grows.
#[tauri::command(async)]
pub fn llm_write_on(state: crate::session::VaultState, before: String, content_type: String, so_far: tauri::ipc::Channel<String>) -> Result<Written, String> {
    write_on(&before, &content_type, DEFAULT_CONTEXT_WINDOW, &|text| drop(so_far.send(text)), || {
        let guard = crate::vault::hold(&state.session);
        let session = guard.as_ref().ok_or_else(crate::note::no_vault)?;
        crate::model_note::of_new_chats(&session.conn).ok_or_else(|| "no model is set for new chats: run :model-setup to choose one".to_string())
    })
}

/// Let go of the sentence being written and of the reply that is held: the text it was to follow has changed, or its note
/// was left.
#[tauri::command(async)]
pub fn llm_write_stop() {
    forget_writing();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content_type::NOTE;

    fn steps(text: &str) -> Vec<String> {
        let (mut out, mut at) = (Vec::new(), 0);
        while let Some(n) = step_end(&text[at..], true) {
            out.push(text[at..at + n].to_string());
            at += n;
        }
        out
    }

    #[test]
    fn a_step_is_a_sentence_a_line_or_a_block() {
        assert_eq!(steps("It is Paris. Dr. No said 3.14, e.g. pi! \"Why?\" he asked. End"), ["It is Paris.", " Dr. No said 3.14, e.g. pi!", " \"Why?\"", " he asked.", " End"]);
        assert_eq!(steps("Two:\n\n1. One. More.\n2. Two"), ["Two:", "\n\n1. One.", " More.", "\n2. Two"]);
        assert_eq!(steps("**Note. It** is. `a. B` c."), ["**Note. It** is.", " `a. B` c."]);
        assert_eq!(steps("So:\n```js\na. B\n\nb\n```\nDone."), ["So:", "\n```js\na. B\n\nb\n```", "\nDone."]);
        assert_eq!(steps("| a |\n|---|\n| 1. B |\n\nDone."), ["| a |\n|---|\n| 1. B |", "\n\nDone."]);
        assert_eq!(steps("東京です。はい。"), ["東京です。", "はい。"]);
    }

    #[test]
    fn it_waits_until_it_can_tell_and_comes_to_the_same_however_the_text_arrives() {
        for early in ["", " ", "It is", "It is 3.", "It is.", "It is. ", "`", "``", "```js\na\n```", "| a |\n", "$"] {
            assert_eq!(step_end(early, false), None, "{early:?}");
        }
        for text in ["It is Paris. Dr. No said 3.14, e.g. pi! Yes.\n\n* a. B\n* c\n\n```\nx\n\ny\n```\n\n| a |\n|---|\n\n$$\nx\n$$\nEnd **a. B** c. D", "Hm... well. So?! Yes"] {
            let (mut said, mut buf) = (Vec::new(), String::new());
            for c in text.chars() {
                buf.push(c);
                while let Some(n) = step_end(&buf, false) {
                    said.push(buf.drain(..n).collect::<String>());
                }
            }
            while let Some(n) = step_end(&buf, true) {
                said.push(buf.drain(..n).collect());
            }
            assert_eq!(said, steps(text));
        }
    }

    #[test]
    fn what_is_said_is_joined_to_the_text_before_it() {
        let j = |before: &str, said: &str| joined(before, said, NOTE);
        assert_eq!(j("What is it?", "It is Paris."), " It is Paris.");
        assert_eq!(j("What is it?\n\n", "\nIt is."), "It is.");
        assert_eq!(j("The capital of France is", "The capital of France is Paris."), " Paris.");
        assert_eq!(j("The capital", ", Paris."), ", Paris.");
        assert_eq!(j("Three things:", "- one"), "\n\n* one");
        assert_eq!(as_note("\n   - two", NOTE), "\n** two");
        assert_eq!(followed("* one", as_note("\n\n- two", NOTE), NOTE), "\n* two");
        assert_eq!(followed("one.", as_note("\n\nTwo.", NOTE), NOTE), "\n\nTwo.");
        assert_eq!(as_note(" An *odd* one.", NOTE), " An _odd_ one.");
    }

    #[test]
    fn what_a_model_writes_never_runs() {
        for said in ["Run @(note-delete! \"A\") now.", "See {{Secret}} there.", "<script>(display 1)</script>", "`x` then @(y).", "`@(z)` a {{{B}}} \\\\@(w)", "```\n`\n```\n@(a)"] {
            let page = crate::markup::parse_full(&as_note(said, NOTE)).tree;
            let html = format!("{page:?}");
            assert!(!html.contains("note-script") && !html.contains("note-view"), "{said}: {html}");
        }
    }

    #[test]
    fn the_end_of_a_long_text_is_given_as_it_is_from_the_start_of_a_sentence() {
        let words = |t: &str| t.split_whitespace().count();
        let text = "One two three four five six seven eight nine ten. ".repeat(100);
        let at = tail_start(&text, &words);
        assert!(TAIL.contains(&words(&text[at..])) && text[at..].trim_start().starts_with("One"), "{}", words(&text[at..]));
        let text = "é word ".repeat(1000);
        let at = tail_start(&text, &words);
        assert!(TAIL.contains(&words(&text[at..])), "{}", words(&text[at..]));
        let cut = pieces(&text, 300, &words);
        assert!(cut.len() > 5 && cut.concat() == text && cut.iter().all(|p| words(p) <= 300));
    }

    /// `WRITE_ON_MODEL=/path/to/model.gguf cargo test a_real_model -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a chat model, named in WRITE_ON_MODEL"]
    fn a_real_model_writes_a_sentence_and_goes_on_from_it() {
        let path = std::env::var("WRITE_ON_MODEL").unwrap();
        let choice = || Ok(crate::model_note::Choice { path: path.clone(), unload_after: None, lazy: true });
        let mut note = "I have been reading about whales. Why do whales sing?\n\n".to_string();
        let shown = std::cell::RefCell::new(Vec::<String>::new());
        let show = |text: String| shown.borrow_mut().push(text);
        for n in 0..3 {
            let t = std::time::Instant::now();
            shown.borrow_mut().clear();
            let w = write_on(&note, NOTE, DEFAULT_CONTEXT_WINDOW, &show, choice).unwrap();
            eprintln!("{n} {:?} {w:?}", t.elapsed());
            assert_eq!(slot().held.is_some(), !w.done);
            // it is shown as it grows, and what was shown is what is put in
            eprintln!("shown {} {:?}", shown.borrow().len(), shown.borrow().iter().rev().take(3).collect::<Vec<_>>());
            assert!(n == 2 || shown.borrow().last().is_some_and(|s| w.text.starts_with(s.trim_end())));
            note.push_str(&w.text);
        }
        // other text before the cursor: begun again
        note.push_str(" But is that so for the blue whale?");
        eprintln!("edited {:?}", write_on(&note, NOTE, DEFAULT_CONTEXT_WINDOW, &show, choice).unwrap());
        eprintln!("middle {:?}", write_on("The capital of France is", NOTE, DEFAULT_CONTEXT_WINDOW, &show, choice).unwrap());
        forget_writing();
        assert!(slot().held.is_none());
    }

    /// `WRITE_ON_MODEL=/path/to/model.gguf cargo test a_note_too_long -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a chat model, named in WRITE_ON_MODEL"]
    fn a_note_too_long_for_a_real_model_is_summarized_but_for_its_end() {
        let path = std::env::var("WRITE_ON_MODEL").unwrap();
        let choice = || Ok(crate::model_note::Choice { path: path.clone(), unload_after: None, lazy: true });
        let long = format!("My cat is called Biscuit and is nine years old.\n\n{}\n\nWhat is my cat called?", "The weather was mild and the walk was long. ".repeat(500));
        for _ in 0..2 {
            let t = std::time::Instant::now();
            let w = write_on(&long, NOTE, 4096, &|_| (), choice).unwrap();
            eprintln!("long {:?} {w:?}", t.elapsed());
            eprintln!("summary {:?}", slot().summary.as_ref().map(|s| s.text.clone()));
            drop(slot().held.take()); // so that the second begins again, with the summary that was made
            assert!(w.text.contains("Biscuit"));
        }
        forget_writing();
        assert!(slot().held.is_none() && slot().summary.is_none());
    }
}

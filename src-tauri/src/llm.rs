//! Local GGUF chat powered by `teke` (`llama.cpp`), backed by `vnd.coqui-llm` notes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rusqlite::Connection;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime, State};
use teke::prompts::PromptCatalog;
use teke::tool::{ToolEffect, ToolOutcome, ToolSpec};
use teke::sampler::SamplerOverrides;
use teke::{Config, Message, SessionParams};
use teke_chat::{Chat, ChatEvent, FinishReason, TurnControl, TurnRequest};

use rana::markup::transclude::{transclusion, Transclusion};

use crate::markup::Vault;
use crate::note::{find_note_id, load_note, write_note, ConnVault, FieldIn, NoteIn, NoteOut};
use crate::vault::AppState;

pub const DEFAULT_CONTEXT_WINDOW: u32 = 16_384;
pub const DEFAULT_MAX_TOKENS: u32 = 8_192;
pub const DEFAULT_SYSTEM_PROMPT: &str = "Vague passages of text require a summary of what is salient about the text, extract details, present them and add your background knowledge if you are certain its relevant. Separate facts from your own inference by clearly stating when you are using your own thinking instead of the material presented. Otherwise follow along with the user's requests and try to accomplish what they wish as best you can. The user is always right about time, they may be wrong about historical events but give the benefit of the doubt. Be friendly, match the user's tone, educate the user on vocabulary if you notice them circling a proper technical term but aren't using it.";

pub const FIELD_SYSTEM_PROMPT: &str = "system-prompt";
pub const FIELD_CONTEXT_WINDOW: &str = "context-window";
pub const FIELD_MAX_TOKENS: &str = "max-tokens";
/// On a chat: the title of a model note, or the full path of a `.gguf` file.
pub const FIELD_MODEL: &str = "model";
/// On a chat, as on a model's note: the full path of its projector, or `none`.
pub const FIELD_MMPROJ: &str = "mmproj-model";
/// On a chat a REPL made: the id of that REPL, so the REPL asks its next question in the same chat. Not an official field: a
/// note of your own, with a name of your own, that this only reads.
pub const FIELD_OWNER: &str = "repl.owner";
/// On a chat note (and the chat template): whether the model thinks before it answers, `on` or `off`. Absent is `on`. A
/// question asked from a REPL can say otherwise for that one turn: `(chat "..." :thinking #f)`.
pub const FIELD_THINKING: &str = "thinking";
pub const FIELD_SAVE_THOUGHTS: &str = "save-thoughts";
/// The most tokens the model may think before its thinking is closed for it and it answers; 0 is no limit.
pub const FIELD_THINKING_BUDGET: &str = "thinking-budget";
pub const DEFAULT_THINKING_BUDGET: u32 = 2_048;
/// How hard the model reasons, for a model whose template takes a level (Qwen): `xhigh` (its default), `medium` or `low`;
/// `none` turns thinking off. Anything else, or nothing, leaves the template to its own default.
pub const FIELD_REASONING_EFFORT: &str = "reasoning-effort";
/// On a chat: `on` gives its model the read-only `run` tool (`shell.rs`). A `coqui:` field, so the chat's tools cannot
/// change it without asking.
pub const FIELD_SHELL: &str = "coqui:shell";
/// On a chat: how many rounds of tool calls one reply may make. Empty is `DEFAULT_TOOL_ROUNDS`, `0` gives the model no tools,
/// and `none` sets no limit.
pub const FIELD_TOOL_ROUNDS: &str = "coqui:tool-rounds";
pub const DEFAULT_TOOL_ROUNDS: u32 = 8;

/// What a turn is doing, as far as someone watching it needs to know.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    Thinking,
    Responding,
}

/// What stops, holds and resumes a turn, from before its model is loaded until it ends. A stop is for good.
#[derive(Default)]
pub struct Switch {
    stopped: AtomicBool,
    paused: AtomicBool,
    turn: Mutex<Option<TurnControl>>,
}

impl Switch {
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.tell();
    }

    pub fn pause(&self, on: bool) {
        self.paused.store(on, Ordering::Relaxed);
        self.tell();
    }

    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    /// The turn has started: what was asked while it was not there is asked of it now.
    fn attach(&self, turn: TurnControl) {
        *self.turn.lock().unwrap_or_else(|p| p.into_inner()) = Some(turn);
        self.tell();
    }

    fn tell(&self) {
        let turn = self.turn.lock().unwrap_or_else(|p| p.into_inner());
        let Some(turn) = turn.as_ref() else { return };
        if self.stopped() {
            turn.cancel();
        } else if self.paused.load(Ordering::Relaxed) {
            turn.pause();
        } else {
            turn.resume();
        }
    }
}

/// The turns the chat page has going, by chat note. One note has one at a time.
fn running() -> &'static Mutex<HashMap<String, Arc<Switch>>> {
    static T: OnceLock<Mutex<HashMap<String, Arc<Switch>>>> = OnceLock::new();
    T.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A turn in `running`, for as long as this lives.
struct Running(String, Arc<Switch>);

impl Running {
    fn begin(note_id: &str) -> Result<Running, String> {
        let mut all = running().lock().unwrap_or_else(|p| p.into_inner());
        if all.contains_key(note_id) {
            return Err("this chat is already being answered".to_string());
        }
        let switch = Arc::new(Switch::default());
        all.insert(note_id.to_string(), Arc::clone(&switch));
        Ok(Running(note_id.to_string(), switch))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        running().lock().unwrap_or_else(|p| p.into_inner()).remove(&self.0);
    }
}

fn running_in(note_id: &str) -> Option<Arc<Switch>> {
    running().lock().unwrap_or_else(|p| p.into_inner()).get(note_id).cloned()
}

/// Stop the answer being written in a chat. What was written of it is kept.
#[tauri::command]
pub fn llm_stop(note_id: String) {
    if let Some(s) = running_in(&note_id) {
        s.stop();
    }
}

/// Hold the answer being written in a chat, or let it go on.
#[tauri::command]
pub fn llm_pause(note_id: String, paused: bool) {
    if let Some(s) = running_in(&note_id) {
        s.pause(paused);
    }
}

/// How a turn is watched and held back when it is not the chat page's own: by what it is stopped, what hears its phases,
/// and whether a write it asks for can be put to someone (a chat started from a REPL has no one to ask, so such a write is
/// refused at once).
#[derive(Clone, Default)]
pub struct TurnHooks {
    pub no_approval: bool,
    pub switch: Option<Arc<Switch>>,
    /// Told of each piece the model gives, with how many pieces of that kind there have been (about a token each).
    pub on_phase: Option<Arc<dyn Fn(Phase, usize) + Send + Sync>>,
    /// Whether the model thinks for this turn, over what the chat note says.
    pub thinking: Option<bool>,
    /// Write what the model has given so far into the chat note about once a second, so that the note shows it as it comes
    /// (the chat page streams its own turns; a turn started from a REPL has no one watching but the note).
    pub stream_to_note: bool,
    /// Told what the model has thought and answered so far, about once a second (set by `chat_turn_blocking`).
    pub(crate) on_text: Option<Arc<dyn Fn(&str, &str) + Send + Sync>>,
}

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

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

pub fn expand_tilde(path: &str) -> String {
    let trimmed = path.trim();
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Some(home) = home_dir() {
            return home.join(rest).to_string_lossy().into_owned();
        }
    } else if trimmed == "~" {
        if let Some(home) = home_dir() {
            return home.to_string_lossy().into_owned();
        }
    }
    trimmed.to_string()
}

/// The note a new chat is cloned from.
pub const CHAT_TEMPLATE: &str = "@:/template/chat";

pub fn chat_title_now() -> String {
    let now = jiff::Zoned::now();
    format!("Chat {}", now.strftime("%Y-%m-%d-%H:%M"))
}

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
fn default_chat_in(conn: &Connection, title: &str) -> Result<NoteOut, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let fields = vec![
        FieldIn { name: FIELD_SYSTEM_PROMPT.to_string(), text: DEFAULT_SYSTEM_PROMPT.to_string() },
        FieldIn { name: FIELD_THINKING.to_string(), text: "on".to_string() },
        FieldIn { name: FIELD_SAVE_THOUGHTS.to_string(), text: "false".to_string() },
        FieldIn { name: FIELD_THINKING_BUDGET.to_string(), text: DEFAULT_THINKING_BUDGET.to_string() },
        FieldIn { name: FIELD_REASONING_EFFORT.to_string(), text: "xhigh".to_string() },
        FieldIn { name: "icon".to_string(), text: "icon:chat-dots".to_string() },
        FieldIn { name: FIELD_MODEL.to_string(), text: String::new() },
    ];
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
/// or as the template's `coqui:title` says (made unique), and set to what `overrides` give.
pub fn new_chat_in(conn: &Connection, title: Option<&str>, overrides: &ChatOverrides, owner: Option<&str>) -> Result<NoteOut, String> {
    let title = match title.map(str::trim).filter(|t| !t.is_empty()) {
        Some(given) => {
            if find_note_id(conn, given).is_ok() {
                return Err(format!("there is already a note titled \"{given}\""));
            }
            given.to_string()
        }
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
    write_note(conn, &NoteIn { id: made.id.clone(), title: made.title.clone(), content: made.content.clone(), content_type: made.content_type.clone(), tags: made.tags.clone(), fields })?;
    load_note(conn, &made.id)?.ok_or_else(|| "chat note is gone".to_string())
}

#[tauri::command]
pub fn render_chat_markdown(content: String) -> String {
    crate::node::to_html(&crate::markdown::to_node_chat(&content))
}

#[tauri::command]
pub fn open_chat(state: State<AppState>) -> Result<NoteOut, String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    open_chat_in(&session.conn)
}

fn field_str<'a>(note: &'a NoteOut, name: &str) -> &'a str {
    note.fields
        .iter()
        .find(|f| f.name == name)
        .map(|f| f.text.as_str())
        .unwrap_or("")
}

/// Whether a chat note says the model thinks: `off`, `false`, `no` or `0` say it does not; anything else, or nothing, says it does.
pub fn thinking_of(note: &NoteOut) -> bool {
    says_thinking(field_str(note, FIELD_THINKING))
}

pub fn says_thinking(text: &str) -> bool {
    !matches!(text.trim().to_ascii_lowercase().as_str(), "off" | "false" | "no" | "0")
}

/// Whether a chat note keeps what the model thought: `true`, `on`, `yes` or `1` say it does; `false`, anything else, or nothing
/// say it does not. The thoughts are shown while the model works either way (they are the wait), and only kept in the
/// note when this says so.
pub fn save_thoughts_of(note: &NoteOut) -> bool {
    matches!(field_str(note, FIELD_SAVE_THOUGHTS).trim().to_ascii_lowercase().as_str(), "true" | "on" | "yes" | "1")
}

/// What a chat's model may do with commands (`coqui:shell`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    /// No `run` tool.
    Off,
    /// `run`, to read.
    Read,
    /// `run` to read and to write in marked folders, and `write_file`.
    Write,
}

/// What a chat note lets its model do with commands: `true`, `on`, `yes` or `1` say read; `write` says read and write in
/// marked folders; anything else, or nothing, says nothing.
pub fn shell_of(note: &NoteOut) -> Shell {
    match field_str(note, FIELD_SHELL).trim().to_ascii_lowercase().as_str() {
        "true" | "on" | "yes" | "1" | "read" => Shell::Read,
        "write" => Shell::Write,
        _ => Shell::Off,
    }
}

/// How many rounds of tool calls a reply of this chat may make: `None` is no tools at all, `Some(0)` no limit (as teke reads it).
pub fn tool_rounds_of(note: &NoteOut) -> Option<u32> {
    match field_str(note, FIELD_TOOL_ROUNDS).trim().to_ascii_lowercase().as_str() {
        "none" => Some(0),
        text => Some(whole(text, DEFAULT_TOOL_ROUNDS, 0)).filter(|&n| n > 0),
    }
}

/// What a chat note's `reasoning-effort` says: a level for the template, or (`none`) that the model does not think.
#[derive(Debug, Clone, PartialEq)]
pub enum Effort {
    Template,
    Level(String),
    None,
}

pub fn effort_of(note: &NoteOut) -> Effort {
    match field_str(note, FIELD_REASONING_EFFORT).trim().to_ascii_lowercase().as_str() {
        "none" => Effort::None,
        level @ ("xhigh" | "medium" | "low") => Effort::Level(level.to_string()),
        _ => Effort::Template,
    }
}

/// What the model has given so far, as the chat note holds an answer: its thinking in a `<thought>` block, then the reply.
fn partial_post(thought: &str, reply: &str) -> String {
    let reply = crate::audit::audit(reply).text;
    let reply = reply.as_str();
    match (thought.trim().is_empty(), reply.trim().is_empty()) {
        (true, _) => reply.trim().to_string(),
        (false, true) => format!("<thought>\n{}\n</thought>", thought.trim()),
        (false, false) => format!("<thought>\n{}\n</thought>\n\n{}", thought.trim(), reply.trim()),
    }
}

/// The chat note with what the model has given so far after `base` (the note as it was when the user's post was added).
fn write_partial(conn: &Connection, note_id: &str, base: &str, thought: &str, reply: &str) -> Result<(), String> {
    let note = load_note(conn, note_id)?.ok_or_else(|| "chat note not found".to_string())?;
    write_note(conn, &note_to_in(&note, append_assistant_post(base, &partial_post(thought, reply))))?;
    Ok(())
}

fn parse_u32_field(note: &NoteOut, name: &str, default: u32, min: u32) -> u32 {
    whole(field_str(note, name), default, min)
}

fn whole(text: &str, default: u32, min: u32) -> u32 {
    let raw = text.trim();
    // a number a script gives may be written `16384.0`
    raw.parse::<u32>().ok().or_else(|| raw.parse::<f64>().ok().filter(|n| n.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(n)).map(|n| n as u32)).map_or(default, |v| v.max(min))
}

/// The most text one `@(...)` may put in what is sent to the model.
pub fn max_expansion_bytes(context_window: u32) -> usize {
    (context_window as usize).saturating_mul(2).clamp(4_096, 65_536)
}

/// Run each `@(...)` in text sent to the model where it stands, and put what it gives in its place, as text: a note it
/// shows is the note's text as written (`@(note "Vegeta")`), a field its value, a tool's answer the answer. It sees only
/// the notes the model may (see `LlmVault`), and `*self*` is the chat, `chat_id`. `\@(` stays `@(`, as text; an `@(` never closed is text.
/// `{{Note::field}}` is the text of the field, outside code and math.
pub fn expand_calls(conn: &Connection, chat_id: Option<&str>, input: &str, context_window: u32) -> String {
    let (text, media) = expand_calls_with_media(conn, chat_id, input, context_window);
    let mut media = media.into_iter();
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match (c, c == CALL_MEDIA) {
            (_, true) => out.push_str(&format!("[{}]", media.next().map(|m| m.label).unwrap_or_default())),
            (c, false) => out.push(c),
        }
    }
    out
}

/// Where a picture or a sound written in a post stands, in the text for the model: a tag `<image note="X"/>`.
const TAG_MEDIA: char = '\u{1}';
/// Where a picture or a sound a call gives stands: `@(image "X")`.
const CALL_MEDIA: char = '\u{2}';

/// A picture or a sound a call gives, for the model: kept in a note, or in a file.
struct CallMedia {
    label: String,
    note: Option<String>,
    path: Option<String>,
}

/// `expand_calls`, with the pictures and sounds the calls give, each where it stands marked `CALL_MEDIA`.
fn expand_calls_with_media(conn: &Connection, chat_id: Option<&str>, input: &str, context_window: u32) -> (String, Vec<CallMedia>) {
    let mut media = Vec::new();
    let inner = ConnVault::new(conn);
    let vault = LlmVault { inner: &inner };
    let out = expand(&vault, chat_id, input, max_expansion_bytes(context_window), true, 0, &mut media);
    (out, media)
}

/// `acts` is whether the calls may act: those a person wrote in a post may, and those of a note it transcludes only show.
fn expand(vault: &LlmVault, scope: Option<&str>, input: &str, max_bytes: usize, acts: bool, depth: usize, media: &mut Vec<CallMedia>) -> String {
    let verbatim = if input.contains("{{") { verbatim_ranges(input) } else { Vec::new() };
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let rest = &input[i..];
        if rest.starts_with("\\@(") {
            out.push_str("@(");
            i += 3;
            continue;
        }
        let literal = || verbatim.iter().any(|r| r.contains(&i));
        if rest.starts_with("\\{{") && !literal() {
            out.push_str("{{");
            i += 3;
            continue;
        }
        if rest.starts_with("@(") {
            if let Some(len) = rana::markup::inline::sexpr_len(&rest[1..]) {
                let expr = &rest[1..1 + len];
                let given = if acts { crate::script::eval_acting(expr, vault, scope) } else { crate::script::eval(expr, vault, scope) };
                let text = match given {
                    Ok(crate::script::Shown::Text(t)) => t,
                    Ok(crate::script::Shown::Page(node)) => {
                        let mut t = String::new();
                        model_text(&node, vault, max_bytes, &mut t, media);
                        t
                    }
                    Err(err) => format!("({expr} failed: {err})"),
                };
                if text.len() > max_bytes {
                    out.push_str(&format!("({expr} gives more than the size limit)"));
                } else {
                    out.push_str(&text);
                }
                i += 1 + len;
                continue;
            }
        }
        if rest.starts_with("{{") && !literal() {
            match transclusion(rest) {
                Some(Ok(t)) => {
                    let written = &rest[..t.len];
                    match transcluded(vault, scope, written, &t, max_bytes, depth, media) {
                        Some(text) if text.len() > max_bytes => out.push_str(&format!("({written} gives more than the size limit)")),
                        Some(text) => out.push_str(&text),
                        // what names nothing the model may read is text: code of other languages is written so too
                        None => out.push_str(written),
                    }
                    i += t.len;
                    continue;
                }
                Some(Err(why)) => out.push_str(&format!("({why}) ")),
                None => {}
            }
            out.push_str("{{");
            i += 2;
            continue;
        }
        let c = rest.chars().next().unwrap_or_default();
        out.push(c);
        i += c.len_utf8().max(1);
    }
    out
}

/// What a `{{Note::field}}` of a post is to the model: the text of the note or the field, with its own calls run, for
/// which `*self*` is that note. None when there is no such thing.
fn transcluded(vault: &LlmVault, scope: Option<&str>, written: &str, t: &Transclusion, max_bytes: usize, depth: usize, media: &mut Vec<CallMedia>) -> Option<String> {
    let id = match t.title(written) {
        Some(title) => vault.load(title)?.id,
        None => scope?.to_string(),
    };
    let note = vault.note_data(&id)?;
    if t.field.is_empty() && crate::content_type::is_media(&note.content_type) {
        return Some(format!("(note {} is media; name a field of it to read)", note.title));
    }
    let prop = rana::markup::bind::canonical(if t.field.is_empty() { "content" } else { &t.field }).ok()?;
    let text = vault.value(&id, &prop)?;
    // a note that is the chat itself, or that comes round to itself, is as it is written
    if depth >= 4 || (prop == "content" && scope == Some(id.as_str())) || !(prop != "content" || crate::content_type::is_markup(&note.content_type)) {
        return Some(text);
    }
    if text.len() > max_bytes {
        return Some(text);
    }
    Some(crate::script::with_params(t.params.clone(), || expand(vault, Some(&id), &text, max_bytes, false, depth + 1, media)))
}

/// Where a post is code or math, in which `{{` is text.
fn verbatim_ranges(text: &str) -> Vec<std::ops::Range<usize>> {
    let (mut out, mut i) = (Vec::new(), 0);
    while let Some(at) = text[i..].find(['`', '$', '\\', '@']).map(|p| p + i) {
        let rest = &text[at..];
        i = match rest.as_bytes()[0] {
            b'`' => {
                let ticks = rest.bytes().take_while(|b| *b == b'`').count();
                match rest[ticks..].find(&rest[..ticks]) {
                    Some(close) => at + 2 * ticks + close,
                    // a fence that is not closed yet is code to the end
                    None if ticks >= 3 => text.len(),
                    None => {
                        i = at + ticks;
                        continue;
                    }
                }
            }
            b'$' => match rana::markup::inline::dollar_math_len(rest) {
                Some(len) => at + len,
                None => {
                    i = at + 1;
                    continue;
                }
            },
            b'@' => {
                i = at + 1 + rest[1..].starts_with('(').then(|| rana::markup::inline::sexpr_len(&rest[1..])).flatten().unwrap_or(0);
                continue;
            }
            // the escaped character, which may be one of these
            _ => {
                i = at + 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
                continue;
            }
        };
        out.push(at..i);
    }
    out
}

/// A page from `@(...)` as text for the model: a note shown is its text as written, a field its value. A picture or a
/// sound is put in `media`, and marked where it stands.
fn model_text(node: &crate::node::Node, vault: &dyn Vault, max_bytes: usize, out: &mut String, media: &mut Vec<CallMedia>) {
    use crate::node::Node;
    match node {
        Node::Text(t) => out.push_str(t),
        Node::Fragment(kids) => kids.iter().for_each(|k| model_text(k, vault, max_bytes, out, media)),
        Node::Element { tag, attrs, children } => {
            let attr = |name: &str| attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
            match tag.as_str() {
                "note-view" => {
                    let title = attr("note").unwrap_or("self");
                    let field = attr("field").filter(|f| !f.is_empty()).unwrap_or("content");
                    let Some(loaded) = vault.load(title) else {
                        out.push_str(&format!("(note {title}) does not exist."));
                        return;
                    };
                    if field == "content" && crate::content_type::is_media(&loaded.content_type) {
                        out.push_str(&format!("(note {title}) is media; name a field of it to read"));
                        return;
                    }
                    let prop = rana::markup::bind::canonical(field).unwrap_or_else(|_| format!("fields.{field}"));
                    match if prop == "content" { Some(loaded.content) } else { vault.value(&loaded.id, &prop) } {
                        Some(text) => out.push_str(&text),
                        None => out.push_str(&format!("(note {title}) does not have a field `:{field}` to read from")),
                    }
                }
                "note-markup" => out.push_str(attr("source").unwrap_or_default()),
                "img" | "audio" => {
                    let kind = if tag == "img" { "image" } else { "audio" };
                    if let Some(title) = attr(&format!("data-note-{kind}")) {
                        match vault.load(title) {
                            Some(l) if crate::content_type::is_media(&l.content_type) => {
                                media.push(CallMedia { label: format!("{kind}: {title}"), note: Some(title.to_string()), path: None });
                                out.push(CALL_MEDIA);
                            }
                            Some(_) => out.push_str(&format!("(note {title}) is not media.")),
                            None => out.push_str(&format!("(note {title}) does not exist.")),
                        }
                    } else if let Some(path) = attr("src").and_then(crate::media::path_of) {
                        media.push(CallMedia { label: format!("{kind}: {path}"), note: None, path: Some(path) });
                        out.push(CALL_MEDIA);
                    } else {
                        out.push_str(&format!("[{kind}: {}]", attr("src").unwrap_or_default()));
                    }
                }
                _ => children.iter().for_each(|k| model_text(k, vault, max_bytes, out, media)),
            }
        }
    }
}

/// Vault view for LLM tools: notes are readable freely unless `coqui:permissions` restricts them, or they came from the web
/// (`coqui:origin`, as a feed's items do): what a stranger wrote is read only if its permissions name the chat.
struct LlmVault<'a> {
    inner: &'a dyn Vault,
}

impl LlmVault<'_> {
    fn llm_permitted(&self, note_id: &str) -> bool {
        let Some(note) = self.inner.note_data(note_id) else {
            return false;
        };
        if note.content_type == crate::content_type::ENCRYPTED {
            return false;
        }
        let perms: Vec<&str> = note
            .fields
            .iter()
            .filter(|(k, _)| k == crate::writes::PERMISSIONS_FIELD)
            .flat_map(|(_, vals)| vals.iter())
            .filter_map(|v| match v {
                crate::script::Val::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .flat_map(|t| t.split(|c: char| c == ',' || c.is_whitespace()))
            .filter(|w| !w.is_empty())
            .collect();
        if perms.is_empty() {
            return !note.fields.iter().any(|(k, _)| k.trim().eq_ignore_ascii_case("coqui:origin"));
        }
        perms
            .iter()
            .any(|w| w.eq_ignore_ascii_case("llm") || w.eq_ignore_ascii_case("chat") || *w == "*")
            && !perms
                .iter()
                .any(|w| w.eq_ignore_ascii_case("none") || w.eq_ignore_ascii_case("private") || w.eq_ignore_ascii_case("no-llm"))
    }
}

impl Vault for LlmVault<'_> {
    fn visible(&self, id: &str) -> bool {
        self.inner.visible(id) && self.llm_permitted(id)
    }
    fn load(&self, title: &str) -> Option<crate::markup::Loaded> {
        self.inner.load(title).filter(|l| self.visible(&l.id))
    }
    fn value(&self, note_id: &str, prop: &str) -> Option<String> {
        self.visible(note_id).then(|| self.inner.value(note_id, prop)).flatten()
    }
    fn note_data(&self, note_id: &str) -> Option<crate::script::NoteData> {
        self.visible(note_id).then(|| self.inner.note_data(note_id)).flatten()
    }
    fn select(&self, query: &crate::query::Query) -> Result<Vec<crate::script::NoteData>, String> {
        Ok(self.inner.select(query)?.into_iter().filter(|n| self.llm_permitted(&n.id)).collect())
    }
    fn tag_visible(&self, tag: &str) -> bool {
        match self.inner.load(tag) {
            Some(n) => self.visible(&n.id),
            None => true,
        }
    }
    fn import_image(
        &self,
        title_hint: &str,
        mime_hint: Option<&str>,
        source_url: &str,
        page_url: Option<&str>,
        bytes: &[u8],
    ) -> Result<String, String> {
        self.inner.import_image(title_hint, mime_hint, source_url, page_url, bytes)
    }
    fn edges(&self, note_id: &str, back: bool) -> Vec<crate::markup::Edge> {
        if !self.visible(note_id) {
            return Vec::new();
        }
        self.inner
            .edges(note_id, back)
            .into_iter()
            .filter(|e| e.id.as_deref().is_none_or(|id| self.visible(id)))
            .collect()
    }
    fn global_scripts(&self) -> std::sync::Arc<crate::script::GlobalScripts> {
        self.inner.global_scripts()
    }
    fn safe_mode(&self) -> bool {
        self.inner.safe_mode()
    }
}

fn ext_for_mime(mime: &str) -> &str {
    match mime.split(';').next().unwrap_or("").trim() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/ogg" => "ogg",
        "audio/flac" => "flac",
        _ => "bin",
    }
}

fn materialize_media_note(conn: &Connection, title: &str) -> Result<String, String> {
    use rusqlite::OptionalExtension;
    let row: Option<(String, String, Option<Vec<u8>>)> = conn
        .query_row(
            "SELECT id, content_type, data FROM notes WHERE title = ?1",
            [title],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((id, ct, data)) = row else {
        return Err(format!("media note not found: {title}"));
    };
    let Some(bytes) = data.filter(|b| !b.is_empty() && ct != crate::content_type::ENCRYPTED) else {
        return Err(format!("note \"{title}\" has no media bytes"));
    };
    let dir = std::env::temp_dir().join("coqui-llm-media");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{id}.{}", ext_for_mime(&ct)));
    let needs_write = std::fs::metadata(&path).map(|m| m.len() != bytes.len() as u64).unwrap_or(true);
    if needs_write {
        std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    }
    Ok(path.to_string_lossy().into_owned())
}

fn parse_tag_attr(attrs: &str, name: &str) -> Option<String> {
    let mut rest = attrs;
    while !rest.is_empty() {
        rest = rest.trim_start();
        let eq = rest.find('=')?;
        let key = rest[..eq].trim();
        let after_eq = rest[eq + 1..].trim_start();
        let quote = after_eq.chars().next().filter(|&c| c == '"' || c == '\'')?;
        let val_start = &after_eq[quote.len_utf8()..];
        let val_end = val_start.find(quote)?;
        let val = &val_start[..val_end];
        if key == name {
            return Some(
                val.replace("&quot;", "\"")
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&amp;", "&"),
            );
        }
        rest = &val_start[val_end + quote.len_utf8()..];
    }
    None
}

/// What the model is given for a post: its calls run and its `<image>` and `<audio>` tags read, with the pictures and
/// sounds they give, as files, in the order they are written. Where each stands is `<__media__>` when the model can take
/// them, else it is named, `[image: Vegeta]`.
pub fn turn_text(conn: &Connection, chat_id: Option<&str>, text: &str, has_mmproj: bool, context_window: u32) -> Result<(String, Vec<String>), String> {
    let text: String = text.chars().filter(|c| *c != TAG_MEDIA && *c != CALL_MEDIA).collect();
    let (tagged_text, tagged) = extract_turn_media(conn, &text)?;
    let (text, called) = expand_calls_with_media(conn, chat_id, &tagged_text, context_window);
    let (mut tagged, mut called) = (tagged.into_iter(), called.into_iter());
    let (mut out, mut paths) = (String::with_capacity(text.len()), Vec::new());
    for c in text.chars() {
        let found = match c {
            TAG_MEDIA => tagged.next(),
            CALL_MEDIA => match called.next() {
                Some(CallMedia { label, note: Some(title), .. }) => Some((materialize_media_note(conn, &title)?, label)),
                Some(CallMedia { label, path: Some(path), .. }) => Some((path, label)),
                _ => None,
            },
            c => {
                out.push(c);
                continue;
            }
        };
        if let Some((path, label)) = found {
            paths.push(path);
            out.push_str(&if has_mmproj { "<__media__>".to_string() } else { format!("[{label}]") });
        }
    }
    Ok((out, paths))
}

/// The `<image .../>` and `<audio .../>` tags of a post as files, each a note's bytes or a path, with its label; where each
/// stood is `TAG_MEDIA`. A tag in code, or in a call, is left as it is.
fn extract_turn_media(conn: &Connection, rana_text: &str) -> Result<(String, Vec<(String, String)>), String> {
    let mut out = String::with_capacity(rana_text.len());
    let mut media = Vec::new();
    let mut rest = rana_text;
    while let Some(pos) = rest.find(['<', '`', '@']) {
        out.push_str(&rest[..pos]);
        if rest.as_bytes()[pos] == b'@' {
            let len = rest[pos + 1..].starts_with('(').then(|| rana::markup::inline::sexpr_len(&rest[pos + 1..])).flatten().unwrap_or(0);
            out.push_str(&rest[pos..pos + 1 + len]);
            rest = &rest[pos + 1 + len..];
            continue;
        }
        if rest.as_bytes()[pos] == b'`' {
            let tick_len = rest[pos..].bytes().take_while(|&b| b == b'`').count();
            let ticks = &rest[pos..pos + tick_len];
            let after_ticks = &rest[pos + tick_len..];
            if let Some(close_rel) = after_ticks.find(ticks) {
                let end = pos + tick_len + close_rel + tick_len;
                out.push_str(&rest[pos..end]);
                rest = &rest[end..];
            } else if tick_len >= 3 {
                out.push_str(&rest[pos..]);
                rest = "";
                break;
            } else {
                out.push_str(ticks);
                rest = after_ticks;
            }
            continue;
        }
        let after_lt = &rest[pos + 1..];
        let tag = ["image", "audio"].into_iter().find(|t| {
            after_lt.strip_prefix(t).is_some_and(|s| s.starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>'))
        });
        let Some(tag_name) = tag else {
            out.push('<');
            rest = after_lt;
            continue;
        };
        let Some(gt) = after_lt.find('>') else {
            out.push('<');
            rest = after_lt;
            continue;
        };
        let header = &after_lt[tag_name.len()..gt];
        let self_closing = header.trim_end().ends_with('/');
        let attrs = header.trim_end().strip_suffix('/').unwrap_or(header);
        let after_tag = if self_closing {
            &after_lt[gt + 1..]
        } else {
            let close = format!("</{tag_name}>");
            if let Some(end) = after_lt[gt + 1..].find(&close) {
                &after_lt[gt + 1 + end + close.len()..]
            } else {
                &after_lt[gt + 1..]
            }
        };

        let resolved = if let Some(note_title) = parse_tag_attr(attrs, "note") {
            Some((materialize_media_note(conn, &note_title)?, note_title))
        } else if let Some(src) = parse_tag_attr(attrs, "src") {
            let raw = src.strip_prefix("file://").unwrap_or(&src);
            let path = expand_tilde(raw);
            if !Path::new(&path).is_file() {
                return Err(format!("media file not found: {path}"));
            }
            Some((path, src))
        } else {
            None
        };

        if let Some((path, label)) = resolved {
            media.push((path, format!("{tag_name}: {label}")));
            out.push(TAG_MEDIA);
        } else {
            out.push_str(&rest[pos..pos + 1 + gt + 1]);
        }
        rest = after_tag;
    }
    out.push_str(rest);
    Ok((out, media))
}

fn append_user_post(existing: &str, body: &str) -> String {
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

fn append_assistant_post(existing: &str, body: &str) -> String {
    let mut out = existing.trim_end().to_string();
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(body.trim());
    out
}

/// Parse `> ...` user blockquote turns and assistant Rana replies from a `vnd.note-chat` note.
pub fn parse_conversation(content: &str) -> Vec<Message> {
    let mut messages = Vec::new();
    let mut current_role: Option<&str> = None;
    let mut buf: Vec<String> = Vec::new();

    let flush = |role: Option<&str>, lines: &mut Vec<String>, out: &mut Vec<Message>| {
        let Some(r) = role else {
            lines.clear();
            return;
        };
        let text = lines.join("\n").trim().to_string();
        lines.clear();
        if !text.is_empty() {
            match r {
                "user" => out.push(Message::user(text)),
                "assistant" => out.push(Message::model(text)),
                _ => {}
            }
        }
    };

    for line in content.lines() {
        let trimmed = line.trim_start();
        if let Some(after) = trimmed.strip_prefix('>') {
            let unquoted = after.strip_prefix(' ').unwrap_or(after);
            if current_role != Some("user") {
                flush(current_role, &mut buf, &mut messages);
                current_role = Some("user");
            }
            buf.push(unquoted.to_string());
        } else if trimmed.is_empty() && current_role == Some("user") {
            flush(current_role, &mut buf, &mut messages);
            current_role = Some("assistant");
        } else {
            if current_role.is_none() && trimmed.is_empty() {
                continue;
            }
            if current_role != Some("assistant") {
                flush(current_role, &mut buf, &mut messages);
                current_role = Some("assistant");
            }
            buf.push(line.to_string());
        }
    }
    flush(current_role, &mut buf, &mut messages);
    messages
}

/// A chat note changed under the page (a turn started from a REPL wrote into it): read it again.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatUpdated {
    note_id: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LlmStreamEvent {
    note_id: String,
    kind: &'static str,
    text: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolApprovalEvent {
    id: String,
    note_id: String,
    tool_name: String,
    summary: String,
}

#[derive(Debug, Clone)]
struct ToolCallRecord {
    name: String,
    args: String,
    output: String,
}

static PENDING_APPROVALS: OnceLock<Mutex<HashMap<String, Sender<bool>>>> = OnceLock::new();

fn approvals_map() -> &'static Mutex<HashMap<String, Sender<bool>>> {
    PENDING_APPROVALS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[tauri::command]
pub fn resolve_tool_approval(id: String, approved: bool) -> Result<(), String> {
    let tx = approvals_map()
        .lock()
        .map_err(|_| "approval lock poisoned".to_string())?
        .remove(&id);
    if let Some(tx) = tx {
        let _ = tx.send(approved);
    }
    Ok(())
}

fn json_val_to_arg_string(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn json_args_to_pairs(args: &serde_json::Value) -> Vec<(String, String)> {
    let Some(obj) = args.as_object() else {
        return Vec::new();
    };
    obj.iter()
        .map(|(k, v)| (k.clone(), json_val_to_arg_string(v)))
        .collect()
}

fn html_escape_code(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn format_tool_calls_markdown(records: &[ToolCallRecord]) -> String {
    let mut out = String::new();
    for rec in records {
        let payload = if rec.args.is_empty() {
            format!("{}() -> {}", rec.name, rec.output)
        } else {
            format!("{}({}) -> {}", rec.name, rec.args, rec.output)
        };
        out.push_str("**tool call begin**\n<hr />\n<code>");
        out.push_str(&html_escape_code(&payload));
        out.push_str("</code>\n**tool call end**\n<hr />\n\n");
    }
    out
}

/// Whether a tool of the chat `chat_id` may do this without the user being asked: a change of that chat's own text or of a
/// field that is not the app's (`coqui:...`, which says among other things who may read it). Any other note is asked about.
fn needs_no_approval(conn: &Connection, chat_id: &str, req: &crate::writes::Request) -> bool {
    use crate::writes::{Edit, Target};
    let own = match &req.target {
        Target::Id(id) => id == chat_id,
        Target::Title(title) => find_note_id(conn, title).is_ok_and(|id| id == chat_id),
    };
    let apps = |field: &str| field.trim().to_lowercase().starts_with("coqui:");
    own && match &req.edit {
        Edit::Write(_) | Edit::Append(_) => true,
        Edit::WriteField { field, .. } => !apps(field),
        Edit::RenameField { from, to } => !apps(from) && !apps(to),
        Edit::Create { .. } => false,
    }
}

fn describe_edit(req: &crate::writes::Request) -> String {
    let who = match &req.target {
        crate::writes::Target::Id(id) => id.as_str(),
        crate::writes::Target::Title(t) => t.as_str(),
    };
    format!("{who}: {:?}", req.edit)
}

fn register_vault_tools<R: Runtime>(
    chat: &Chat,
    app: &AppHandle<R>,
    chat_note_id: &str,
    tools: &[crate::script::ToolDef],
    context_window: u32,
    records: &Arc<Mutex<Vec<ToolCallRecord>>>,
    no_approval: bool,
) -> Result<(), String> {
    let max_chars = max_expansion_bytes(context_window);
    for tool in tools {
        let tool_name = tool.name.clone();
        let fn_name = tool.fn_name.clone();
        let app_handle = app.clone();
        let chat_id = chat_note_id.to_string();
        let records = Arc::clone(records);
        let spec = ToolSpec {
            name: tool.name.clone(),
            description: tool.description.clone(),
            arguments_schema: tool.arguments_schema(),
            output_schema: serde_json::Value::Null,
            pure: false,
            effect: ToolEffect::Stateful,
            timeout: Duration::from_secs(120),
            max_result_chars: max_chars,
            run: Arc::new(move |args: &serde_json::Value, _stop| {
                let pairs = json_args_to_pairs(args);
                let call_src = crate::script::build_scheme_tool_call(&fn_name, &pairs);
                let args_summary = pairs
                    .iter()
                    .map(|(k, v)| format!("{k}={v:?}"))
                    .collect::<Vec<_>>()
                    .join(", ");

                let (output, edits, needs_approval_summary) = {
                    let state = app_handle.state::<AppState>();
                    let guard = state
                        .session
                        .lock()
                        .map_err(|_| teke::error::ToolError::Failed("vault lock poisoned".into()))?;
                    let session = guard
                        .as_ref()
                        .ok_or_else(|| teke::error::ToolError::Failed("no vault is open".into()))?;
                    let conn_vault = ConnVault::new(&session.conn);
                    let llm_vault = LlmVault { inner: &conn_vault };
                    let (output, edits) = crate::script::eval_tool(&call_src, &llm_vault, Some(&chat_id))
                        .map_err(teke::error::ToolError::Failed)?;
                    let asked: Vec<String> = edits
                        .iter()
                        .filter(|r| !needs_no_approval(&session.conn, &chat_id, r))
                        .map(describe_edit)
                        .collect();
                    let summary = if asked.is_empty() {
                        None
                    } else {
                        Some(asked.join("; "))
                    };
                    (output, edits, summary)
                };

                if let Some(summary) = needs_approval_summary {
                    if no_approval {
                        let msg = "write refused: this chat was started from a REPL, where no one can approve it".to_string();
                        if let Ok(mut recs) = records.lock() {
                            recs.push(ToolCallRecord { name: tool_name.clone(), args: args_summary, output: msg.clone() });
                        }
                        return Ok(ToolOutcome::failed(msg));
                    }
                    let approval_id = uuid::Uuid::new_v4().to_string();
                    let (tx, rx) = std::sync::mpsc::channel();
                    if let Ok(mut map) = approvals_map().lock() {
                        map.insert(approval_id.clone(), tx);
                    }
                    let _ = app_handle.emit(
                        "llm:tool-approval",
                        ToolApprovalEvent {
                            id: approval_id.clone(),
                            note_id: chat_id.clone(),
                            tool_name: tool_name.clone(),
                            summary,
                        },
                    );
                    let approved = rx.recv_timeout(Duration::from_secs(120)).unwrap_or(false);
                    if let Ok(mut map) = approvals_map().lock() {
                        map.remove(&approval_id);
                    }
                    if !approved {
                        let msg = "write rejected by user".to_string();
                        if let Ok(mut recs) = records.lock() {
                            recs.push(ToolCallRecord {
                                name: tool_name.clone(),
                                args: args_summary,
                                output: msg.clone(),
                            });
                        }
                        return Ok(ToolOutcome::failed(msg));
                    }
                }

                if !edits.is_empty() {
                    let state = app_handle.state::<AppState>();
                    let guard = state
                        .session
                        .lock()
                        .map_err(|_| teke::error::ToolError::Failed("vault lock poisoned".into()))?;
                    let session = guard
                        .as_ref()
                        .ok_or_else(|| teke::error::ToolError::Failed("no vault is open".into()))?;
                    crate::writes::apply(&session.conn, edits).map_err(teke::error::ToolError::Failed)?;
                }

                if let Ok(mut recs) = records.lock() {
                    recs.push(ToolCallRecord {
                        name: tool_name.clone(),
                        args: args_summary,
                        output: output.clone(),
                    });
                }
                Ok(ToolOutcome::ok(output))
            }),
        };
        chat.register_tool(spec).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// What a turn that was stopped with nothing to keep says.
const CANCELLED: &str = "generation cancelled";

fn run_completion<R: Runtime>(
    app: &AppHandle<R>,
    note_id: &str,
    choice: &crate::model_note::Choice,
    mmproj_path: &str,
    sampling: &SamplerOverrides,
    system_prompt: &str,
    context_window: u32,
    max_tokens: u32,
    think_tokens: u32,
    reasoning_effort: Option<String>,
    history: &[Message],
    prompt: &str,
    prompt_images: Vec<String>,
    tools: Vec<crate::script::ToolDef>,
    shell: Option<crate::shell::Sandbox>,
    tool_rounds: Option<u32>,
    thinking: bool,
    hooks: &TurnHooks,
) -> Result<(String, String, Vec<ToolCallRecord>), String> {
    if !mmproj_path.is_empty() && !Path::new(mmproj_path).is_file() {
        return Err(format!("mmproj file not found: {mmproj_path}"));
    }

    let mut cfg = Config::default();
    if !mmproj_path.is_empty() {
        cfg.model.mmproj = mmproj_path.to_string();
    }
    let prompts = Arc::new(PromptCatalog::builtin().map_err(|e| e.to_string())?);
    let model = crate::model_note::take(choice)?;
    if hooks.switch.as_ref().is_some_and(|s| s.stopped()) {
        return Err(CANCELLED.to_string());
    }

    let mut params = SessionParams::from_config(&cfg, prompts, model.context_length());
    let model_max_ctx = model.context_length();
    params.context.n_ctx = if model_max_ctx > 0 {
        context_window.min(model_max_ctx)
    } else {
        context_window
    };
    params.max_tokens = max_tokens;
    params.think_tokens = think_tokens;
    params.sampling = params.sampling.merged(sampling);
    params.reasoning_effort = reasoning_effort;
    params.thinking = thinking;
    params.system_prompt = system_prompt.trim().to_string();
    params.max_tool_rounds = tool_rounds.unwrap_or(0);

    let chat = Chat::create(Arc::clone(&model), params).map_err(|e| e.to_string())?;
    let records = Arc::new(Mutex::new(Vec::new()));
    // a chat whose rounds are 0 is given no tools
    if tool_rounds.is_some() {
        if !tools.is_empty() {
            register_vault_tools(&chat, app, note_id, &tools, context_window, &records, hooks.no_approval)?;
        }
        if let Some(sandbox) = shell {
            let told = |name: &'static str| {
                let records = Arc::clone(&records);
                move |args: &str, output: &str| {
                    if let Ok(mut recs) = records.lock() {
                        recs.push(ToolCallRecord { name: name.into(), args: args.to_string(), output: output.to_string() });
                    }
                }
            };
            if sandbox.writes {
                chat.register_tool(crate::shell::write_file_tool(sandbox.clone(), told("write_file"))).map_err(|e| e.to_string())?;
            }
            let run = told("run");
            let tool = crate::shell::run_tool(sandbox, move |command, output| run(&format!("command={command:?}"), output));
            chat.register_tool(tool).map_err(|e| e.to_string())?;
        }
    }
    if !history.is_empty() {
        chat.seed(history).map_err(|e| e.to_string())?;
    }

    let mut req = TurnRequest::new(prompt.to_string());
    if !prompt_images.is_empty() {
        req = req.with_images(prompt_images);
    }
    let mut turn = chat.send(req).map_err(|e| e.to_string())?;
    if let Some(switch) = &hooks.switch {
        switch.attach(turn.control());
    }
    let mut thought = String::new();
    let mut reply = String::new();
    let (mut thought_pieces, mut reply_pieces) = (0usize, 0usize);
    let mut last_flush = std::time::Instant::now();
    while let Some(event) = turn.next() {
        if let Some(flush) = &hooks.on_text {
            if last_flush.elapsed() >= Duration::from_secs(1) && (!thought.is_empty() || !reply.is_empty()) {
                flush(&thought, &reply);
                last_flush = std::time::Instant::now();
            }
        }
        match event {
            ChatEvent::Thought(text) => {
                thought_pieces += 1;
                if let Some(on) = &hooks.on_phase {
                    on(Phase::Thinking, thought_pieces);
                }
                thought.push_str(&text);
                let _ = app.emit(
                    "llm:stream",
                    LlmStreamEvent {
                        note_id: note_id.to_string(),
                        kind: "thought",
                        text,
                    },
                );
            }
            ChatEvent::Delta(text) => {
                reply_pieces += 1;
                if let Some(on) = &hooks.on_phase {
                    on(Phase::Responding, reply_pieces);
                }
                reply.push_str(&text);
                let _ = app.emit(
                    "llm:stream",
                    LlmStreamEvent {
                        note_id: note_id.to_string(),
                        kind: "delta",
                        text,
                    },
                );
            }
            ChatEvent::Done { reason, .. } => match reason {
                FinishReason::Error(err) => return Err(err.to_string()),
                FinishReason::Cancelled => {
                    if reply.is_empty() && thought.is_empty() {
                        return Err(CANCELLED.to_string());
                    }
                }
                FinishReason::Stop | FinishReason::Limit => {}
            },
            ChatEvent::ToolNotice(_)
            | ChatEvent::Summarized(_)
            | ChatEvent::ToolPending(_)
            | ChatEvent::Started
            | ChatEvent::Metrics(_) => {}
        }
    }
    let recorded = records.lock().map(|g| g.clone()).unwrap_or_default();
    Ok((thought, reply, recorded))
}

/// Run a single non-streaming completion against a model.
/// `thinking` is whether the model thinks first, or nothing for what the config says.
pub fn complete_once(choice: &crate::model_note::Choice, system_prompt: &str, prompt: &str, max_tokens: u32, thinking: Option<bool>) -> Result<String, String> {
    let cfg = Config::default();
    let prompts = Arc::new(PromptCatalog::builtin().map_err(|e| e.to_string())?);
    let model = crate::model_note::take(choice)?;

    let mut params = SessionParams::from_config(&cfg, prompts, model.context_length());
    let model_max_ctx = model.context_length();
    params.context.n_ctx = if model_max_ctx > 0 {
        DEFAULT_CONTEXT_WINDOW.min(model_max_ctx)
    } else {
        DEFAULT_CONTEXT_WINDOW
    };
    params.max_tokens = max_tokens;
    params.thinking = thinking.unwrap_or(params.thinking);
    params.system_prompt = system_prompt.trim().to_string();

    let chat = Chat::create(Arc::clone(&model), params).map_err(|e| e.to_string())?;
    let mut turn = chat
        .send(TurnRequest::new(prompt.to_string()))
        .map_err(|e| e.to_string())?;
    let mut reply = String::new();
    for event in turn.by_ref() {
        match event {
            ChatEvent::Delta(text) => reply.push_str(&text),
            ChatEvent::Done { reason, .. } => match reason {
                FinishReason::Error(err) => return Err(err.to_string()),
                FinishReason::Cancelled => {
                    if reply.is_empty() {
                        return Err("generation cancelled".to_string());
                    }
                }
                FinishReason::Stop | FinishReason::Limit => {}
            },
            ChatEvent::Thought(_)
            | ChatEvent::ToolNotice(_)
            | ChatEvent::Summarized(_)
            | ChatEvent::ToolPending(_)
            | ChatEvent::Started
            | ChatEvent::Metrics(_) => {}
        }
    }
    Ok(reply)
}

fn note_to_in(note: &NoteOut, content: String) -> NoteIn {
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

/// One turn of a chat note, start to finish, on this thread: the context is built and the user's post is written, the
/// model runs with no lock held, and the answer is written to the note. Gives the note as it is after, and the answer as
/// Rana (what the note holds, without the thinking and the tool calls).
pub(crate) fn chat_turn_blocking<R: Runtime>(
    app: &AppHandle<R>,
    session_slot: &Arc<Mutex<Option<crate::vault::Session>>>,
    note_id: &str,
    prompt: &str,
    hooks: &TurnHooks,
) -> Result<(NoteOut, String), String> {
    let prompt_trimmed = prompt.trim().to_string();
    if prompt_trimmed.is_empty() {
        return Err("prompt is empty".to_string());
    }

    let (system_prompt, context_window, max_tokens, choice, mmproj_path, sampling, history, prompt_for_llm, prompt_images, tools, shell, tool_rounds, thinking, keep_thoughts, think_tokens, reasoning_effort, base_content) = {
        let guard = session_slot.lock().unwrap();
        let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
        let note = load_note(&session.conn, note_id)?
            .ok_or_else(|| "chat note not found".to_string())?;
        let raw = note;
        let note = crate::model_note::with_settings(&session.conn, &raw)?;
        let context_window = parse_u32_field(&note, FIELD_CONTEXT_WINDOW, DEFAULT_CONTEXT_WINDOW, 512);
        let system_prompt = expand_calls(&session.conn, Some(note_id), field_str(&note, FIELD_SYSTEM_PROMPT), context_window);
        let max_tokens = parse_u32_field(&note, FIELD_MAX_TOKENS, DEFAULT_MAX_TOKENS, 1);
        // a chat with no model to run has its post kept as any other, and the failure said after
        let choice = crate::model_note::choose(&session.conn, &note);
        let mmproj_path = crate::model_note::mmproj_of(&note);
        let sampling = crate::model_note::sampling_of(&note)?;
        let has_mmproj = mmproj_path.as_ref().is_ok_and(|p| !p.is_empty());
        let raw_history = parse_conversation(&note.content);
        let mut history = Vec::with_capacity(raw_history.len());
        for msg in raw_history {
            match msg {
                Message::User { text, images } if images.is_empty() => {
                    let (text, images) = turn_text(&session.conn, Some(note_id), &text, has_mmproj, context_window)?;
                    history.push(Message::User { text, images });
                }
                other => history.push(other),
            }
        }
        let (prompt_for_llm, prompt_images) = turn_text(&session.conn, Some(note_id), &prompt_trimmed, has_mmproj, context_window)?;
        let tools = ConnVault::new(&session.conn).global_scripts().tools.clone();
        // the commands, kept from Coqui's own folder and every vault it knows
        let mode = shell_of(&note);
        let shell = if mode == Shell::Off {
            None
        } else {
            home_dir().map(|home| {
                let vaults = session.path.iter().cloned().chain(crate::vault::known_vault_paths(app));
                let sandbox = crate::shell::Sandbox::new(home, app.path().app_data_dir().ok(), vaults);
                if mode == Shell::Write { sandbox.writing() } else { sandbox }
            })
        };
        let tool_rounds = tool_rounds_of(&note);
        let with_user = append_user_post(&note.content, &prompt_trimmed);
        write_note(&session.conn, &note_to_in(&raw, with_user.clone()))?;
        // whether it thinks: what this turn says, else what the note says
        let thinking = hooks.thinking.unwrap_or_else(|| thinking_of(&note));
        // a level for the template; `none` is no thinking at all
        let (thinking, reasoning_effort) = match effort_of(&note) {
            Effort::None => (false, None),
            Effort::Level(l) => (thinking, Some(l)),
            Effort::Template => (thinking, None),
        };
        let keep_thoughts = save_thoughts_of(&note);
        // a note without the field is limited as a new chat is; `0` says no limit
        let think_tokens = parse_u32_field(&note, FIELD_THINKING_BUDGET, DEFAULT_THINKING_BUDGET, 0);
        (system_prompt, context_window, max_tokens, choice, mmproj_path, sampling, history, prompt_for_llm, prompt_images, tools, shell, tool_rounds, thinking, keep_thoughts, think_tokens, reasoning_effort, with_user)
    };

    // a turn that has no one watching it but the note writes what the model has given so far into the note as it comes, and
    // tells any chat page that has the note open to read it again
    let mut hooks = hooks.clone();
    if hooks.stream_to_note {
        let (slot, app, id, base) = (Arc::clone(session_slot), app.clone(), note_id.to_string(), base_content.clone());
        let before = hooks.on_text.clone();
        hooks.on_text = Some(Arc::new(move |thought: &str, reply: &str| {
            if let Some(before) = &before {
                before(thought, reply);
            }
            // what is not kept is not written: the note holds the reply as it comes, and nothing yet while only thinking
            let kept = if keep_thoughts { thought } else { "" };
            if !keep_thoughts && reply.trim().is_empty() {
                return;
            }
            if let Ok(guard) = slot.lock() {
                if let Some(s) = guard.as_ref() {
                    if let Err(e) = write_partial(&s.conn, &id, &base, kept, reply) {
                        eprintln!("could not write what the model has given so far into its chat: {e}");
                    }
                }
            }
            let _ = app.emit("chat:updated", ChatUpdated { note_id: id.clone() });
        }));
    }
    let hooks = &hooks;

    let (thought, md_reply, tool_records) = run_completion(
        app,
        note_id,
        &choice?,
        &mmproj_path?,
        &sampling,
        &system_prompt,
        context_window,
        max_tokens,
        think_tokens,
        reasoning_effort,
        &history,
        &prompt_for_llm,
        prompt_images,
        tools,
        shell,
        tool_rounds,
        thinking,
        hooks,
    )?;

    // the reply goes through the auditor on its way into the note, as the partial writes do
    let audited = crate::audit::audit(&md_reply);
    for rule in &audited.findings {
        eprintln!("the auditor put the model's reply right: {rule}");
    }
    let md_reply = audited.text;
    let rana_reply = crate::markdown::to_rana(&md_reply);
    let body = if rana_reply.trim().is_empty() {
        md_reply.trim().to_string()
    } else {
        rana_reply
    };
    let answer = body.clone();
    let tool_md = format_tool_calls_markdown(&tool_records);
    let body_with_tools = if tool_md.is_empty() {
        body
    } else {
        format!("{tool_md}{body}")
    };
    let assistant_body = if !keep_thoughts || thought.trim().is_empty() {
        body_with_tools
    } else {
        let rana_thought = crate::markdown::to_rana(&thought);
        let thought_body = if rana_thought.trim().is_empty() {
            thought.trim().to_string()
        } else {
            rana_thought
        };
        format!("<thought>\n{thought_body}\n</thought>\n\n{body_with_tools}")
    };

    // stopped while it thought, and thoughts are not kept: there is no answer to write
    if assistant_body.trim().is_empty() && hooks.switch.as_ref().is_some_and(|s| s.stopped()) {
        return Err(CANCELLED.to_string());
    }

    let guard = session_slot.lock().unwrap();
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    let note = load_note(&session.conn, note_id)?
        .ok_or_else(|| "chat note not found".to_string())?;
    // after what was there when the user's post was added: the note may hold what the model had given so far, which this
    // answer replaces
    let from = if hooks.stream_to_note { base_content.as_str() } else { note.content.as_str() };
    let with_assistant = append_assistant_post(from, &assistant_body);
    write_note(&session.conn, &note_to_in(&note, with_assistant))?;
    let updated = load_note(&session.conn, note_id)?.ok_or_else(|| "chat note not found".to_string())?;
    if hooks.stream_to_note {
        let _ = app.emit("chat:updated", ChatUpdated { note_id: note_id.to_string() });
    }
    Ok((updated, answer.trim().to_string()))
}

const TITLE_PROMPT: &str = "You give a conversation its title. Answer with the title alone: two to seven words, in the language of the conversation, with no quotation marks and no full stop at the end.";
/// How much of each turn, and of the conversation, the model is given to title it by.
const TITLE_TURN: usize = 1_200;
const TITLE_TALK: usize = 8_000;
const TITLE_LENGTH: usize = 80;

/// What was said in a chat, for its title: nothing if nothing was.
fn talk_of(content: &str) -> String {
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
fn title_in(answer: &str) -> Option<String> {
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
fn title_chat(session: &Mutex<Option<crate::vault::Session>>, note_id: &str, ask: impl FnOnce(&crate::model_note::Choice, &str) -> Result<String, String>) -> Result<NoteOut, String> {
    let chat = |conn: &rusqlite::Connection| {
        let note = load_note(conn, note_id)?.ok_or("chat note not found")?;
        (note.content_type == crate::content_type::LLM).then_some(note).ok_or_else(|| "that note is not a chat".to_string())
    };
    let (before, choice, talk) = {
        let guard = session.lock().unwrap();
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
    let guard = session.lock().unwrap();
    let conn = &guard.as_ref().ok_or_else(crate::note::no_vault)?.conn;
    let note = chat(conn)?;
    if note.title != before || title == before {
        return Ok(note);
    }
    crate::note::bind_set(conn, note_id, "title", &crate::import::free_title(conn, &title)?)
}

#[tauri::command]
pub async fn chat_title(state: State<'_, AppState>, note_id: String) -> Result<NoteOut, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        title_chat(&session, &note_id, |choice, talk| complete_once(choice, TITLE_PROMPT, &format!("Title this conversation:\n\n{talk}"), 64, Some(false)))
    })
    .await
    .map_err(|e| format!("llm task failed: {e}"))?
}

#[tauri::command]
pub async fn llm_chat<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    note_id: String,
    prompt: String,
) -> Result<NoteOut, String> {
    if prompt.trim().is_empty() {
        return Err("prompt is empty".to_string());
    }
    let session = state.session.clone();
    let turn = Running::begin(&note_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let hooks = TurnHooks { switch: Some(Arc::clone(&turn.1)), ..TurnHooks::default() };
        match chat_turn_blocking(&app, &session, &note_id, &prompt, &hooks) {
            // stopped before there was anything to keep: the note is as it is, with the post
            Err(_) if turn.1.stopped() => {
                let guard = session.lock().unwrap();
                let conn = &guard.as_ref().ok_or_else(crate::note::no_vault)?.conn;
                load_note(conn, &note_id)?.ok_or_else(|| "chat note not found".to_string())
            }
            done => done.map(|(note, _)| note),
        }
    })
    .await
    .map_err(|e| format!("llm task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_has_one_turn_at_a_time_and_it_is_stopped_by_its_note() {
        let turn = Running::begin("sw1").unwrap();
        assert!(Running::begin("sw1").is_err(), "it is already being answered");
        let other = Running::begin("sw2").unwrap();
        llm_pause("sw1".into(), true);
        assert!(turn.1.paused.load(Ordering::Relaxed) && !other.1.paused.load(Ordering::Relaxed));
        llm_pause("sw1".into(), false);
        assert!(!turn.1.paused.load(Ordering::Relaxed));
        llm_stop("sw1".into());
        assert!(turn.1.stopped() && !other.1.stopped());
        drop(turn);
        llm_stop("sw1".into()); // nothing is there: nothing happens
        assert!(!Running::begin("sw1").unwrap().1.stopped(), "a new turn is not the one that was stopped");
    }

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
        let title = || load_note(&session.lock().unwrap().as_ref().unwrap().conn, &id).unwrap().unwrap().title;
        let bind = |prop: &str, text: &str| {
            let guard = session.lock().unwrap();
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
        let other = open_chat_in(&session.lock().unwrap().as_ref().unwrap().conn).unwrap();
        assert_eq!(title_chat(&session, &id, |_, _| Ok(other.title.clone())).unwrap().title, format!("{} (2)", other.title));
        assert!(title_chat(&session, "builtin:template-chat", |_, _| panic!("asked")).is_err());
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn a_chat_note_says_whether_it_runs_commands_and_how_many_rounds_of_tools_a_reply_makes() {
        let conn = crate::db::open_scratch().unwrap();
        let mut note = open_chat_in(&conn).unwrap();
        assert_eq!(shell_of(&note), Shell::Off, "a new chat runs no commands");
        assert_eq!(tool_rounds_of(&note), Some(DEFAULT_TOOL_ROUNDS));
        let set = |note: &mut NoteOut, name: &str, text: &str| {
            note.fields.retain(|f| f.name != name);
            note.fields.push(crate::note::FieldOut::new(name, text.to_string()));
        };
        for (text, want) in [("On", Shell::Read), ("read", Shell::Read), ("Write", Shell::Write), ("off", Shell::Off), ("rw", Shell::Off)] {
            set(&mut note, FIELD_SHELL, text);
            assert_eq!(shell_of(&note), want, "{text}");
        }
        for (text, want) in [("3", Some(3)), ("0", None), ("none", Some(0)), ("NONE", Some(0)), ("lots", Some(DEFAULT_TOOL_ROUNDS)), ("", Some(DEFAULT_TOOL_ROUNDS))] {
            set(&mut note, FIELD_TOOL_ROUNDS, text);
            assert_eq!(tool_rounds_of(&note), want, "{text}");
        }
    }

    #[test]
    fn a_chat_note_says_how_hard_the_model_reasons() {
        let conn = crate::db::open_scratch().unwrap();
        let mut note = open_chat_in(&conn).unwrap();
        assert_eq!(effort_of(&note), Effort::Level("xhigh".into()), "a new chat names the default");
        for (text, want) in [("Medium", Effort::Level("medium".into())), ("low", Effort::Level("low".into())), ("NONE", Effort::None), ("max", Effort::Template), ("", Effort::Template)] {
            note.fields.retain(|f| f.name != FIELD_REASONING_EFFORT);
            note.fields.push(crate::note::FieldOut::new(FIELD_REASONING_EFFORT, text.to_string()));
            assert_eq!(effort_of(&note), want, "{text}");
        }
    }

    #[test]
    fn a_chat_note_limits_its_thinking_unless_it_says_none() {
        let conn = crate::db::open_scratch().unwrap();
        let mut note = open_chat_in(&conn).unwrap();
        let budget = |n: &NoteOut| parse_u32_field(n, FIELD_THINKING_BUDGET, DEFAULT_THINKING_BUDGET, 0);
        assert_eq!(budget(&note), 2_048, "a new chat is limited");
        note.fields.retain(|f| f.name != FIELD_THINKING_BUDGET);
        assert_eq!(budget(&note), 2_048, "so is a note without the field");
        for (text, want) in [("500", 500), ("0", 0), ("lots", 2_048)] {
            note.fields.retain(|f| f.name != FIELD_THINKING_BUDGET);
            note.fields.push(crate::note::FieldOut::new(FIELD_THINKING_BUDGET, text.to_string()));
            assert_eq!(budget(&note), want, "{text}");
        }
    }

    #[test]
    fn a_chat_note_keeps_thoughts_only_when_it_says_so() {
        let conn = crate::db::open_scratch().unwrap();
        let mut note = open_chat_in(&conn).unwrap();
        assert_eq!(field_str(&note, FIELD_SAVE_THOUGHTS), "false");
        assert!(!save_thoughts_of(&note), "a new chat does not keep them");
        note.fields.retain(|f| f.name != FIELD_SAVE_THOUGHTS);
        assert!(!save_thoughts_of(&note), "no field is no");
        for yes in ["true", "On", " yes ", "1"] {
            note.fields.retain(|f| f.name != FIELD_SAVE_THOUGHTS);
            note.fields.push(crate::note::FieldOut::new(FIELD_SAVE_THOUGHTS, yes.to_string()));
            assert!(save_thoughts_of(&note), "{yes}");
        }
    }

    #[test]
    fn a_chat_note_says_whether_the_model_thinks() {
        let conn = crate::db::open_scratch().unwrap();
        let note = open_chat_in(&conn).unwrap();
        assert_eq!(field_str(&note, FIELD_THINKING), "on");
        assert!(thinking_of(&note), "on is on");
        let with = |text: &str| {
            let mut n = open_chat_in(&conn).unwrap();
            n.fields.retain(|f| f.name != FIELD_THINKING);
            if !text.is_empty() {
                n.fields.push(crate::note::FieldOut::new(FIELD_THINKING, text.to_string()));
            }
            n
        };
        assert!(thinking_of(&with("")), "a note with none thinks");
        for off in ["off", "OFF", " false ", "no", "0"] {
            assert!(!thinking_of(&with(off)), "{off}");
        }
        for on in ["on", "true", "yes", "1", "sometimes"] {
            assert!(thinking_of(&with(on)), "{on}");
        }
    }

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
        write_partial(&conn, &chat.id, &base, "Let me think about", "").unwrap();
        let mid = load_note(&conn, &chat.id).unwrap().unwrap().content;
        assert_eq!(mid, "> Why is the sky blue?\n\n<thought>\nLet me think about\n</thought>");
        write_partial(&conn, &chat.id, &base, "Let me think about scattering.", "Because of Rayleigh").unwrap();
        assert!(load_note(&conn, &chat.id).unwrap().unwrap().content.ends_with("</thought>\n\nBecause of Rayleigh"));
        // each write is after the user's post, never after the last partial, so the note holds one partial answer; the
        // final answer is written the same way, after the same base
        let fin = append_assistant_post(&base, "<thought>\ndone\n</thought>\n\nBecause of Rayleigh scattering.");
        assert_eq!(fin.matches("<thought>").count(), 1);
        assert!(fin.starts_with("> Why is the sky blue?\n\n<thought>"));
    }

    #[test]
    fn opens_chat_note_with_expected_defaults() {
        let conn = crate::db::open_scratch().unwrap();
        let note = open_chat_in(&conn).unwrap();
        assert!(note.title.starts_with("Chat "), "unexpected title: {}", note.title);
        assert_eq!(note.content_type, crate::content_type::LLM);
        assert_eq!(note.tags, vec!["llm"]);
        let set = crate::model_note::with_settings(&conn, &note).unwrap();
        assert_eq!(field_str(&set, FIELD_CONTEXT_WINDOW), "16384");
        assert_eq!(field_str(&set, FIELD_MAX_TOKENS), "8192");
        assert_eq!(field_str(&note, FIELD_SYSTEM_PROMPT), DEFAULT_SYSTEM_PROMPT);
        assert_eq!((field_str(&set, FIELD_MODEL), field_str(&set, FIELD_MMPROJ), field_str(&set, "top-p")), ("", "", ""));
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
        assert_eq!((field_str(&set, FIELD_CONTEXT_WINDOW), field_str(&set, FIELD_MAX_TOKENS), field_str(&set, FIELD_MMPROJ)), ("16384", "8192", ""));
        assert_eq!(field_str(&note, "coqui:creates"), "", "the template's own field is not on the chat");
    }

    #[test]
    fn braces_in_a_post_are_the_text_of_a_note_or_a_field() {
        let conn = crate::db::open_scratch().unwrap();
        let put = |title: &str, content: &str, fields: &[(&str, &str)]| {
            let fields = fields.iter().map(|(n, t)| FieldIn { name: n.to_string(), text: t.to_string() }).collect();
            write_note(&conn, &NoteIn { id: title.into(), title: title.into(), content: content.into(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields }).unwrap();
        };
        put("Soup", "Serves @(or (param :servings) \"2\"). See {{Salt}}.", &[("time", "20"), ("cost", "@(* 2 3)")]);
        put("Salt", "a pinch @(param :servings)", &[]);
        put("Round", "r {{Round}}", &[]);
        put("Secret", "hidden", &[("coqui:permissions", "none"), ("x", "hidden")]);
        put("Gemma", "", &[("model-file", "g"), ("path", "/no/g.gguf"), ("capabilities", "chat")]);
        put("Acts", "@(model:unload! \"Gemma\")", &[]);
        put("Chat", "c", &[("mood", "calm")]);
        let says = |text: &str| expand_calls(&conn, Some("Chat"), text, 16_384);
        assert_eq!(says("It takes {{Soup::time}}, {{Soup::cost}}; {{::mood}} {{*self*::mood}}"), "It takes 20, 6; calm calm");
        // its parameters are its own, and not those of what it transcludes
        assert_eq!(says("{{Soup|servings=6}}"), "Serves 6. See a pinch #false.");
        assert!(says("{{Soup}}").starts_with("Serves 2."));
        assert!(says("{{Round}}").len() < 100);
        // what the model may not read, what is not there, and code and math are as written
        for text in ["{{Secret}}", "{{Secret::x}}", "{{Nobody}}", "{{Soup::nothing}}", "`{{Soup}}`", "```\n{{Soup}}\n```", "```\n{{Soup}}", "$x_{{Soup}}$", "{{ user.name }}", "{{{Soup}}}", "\\frac{{a}}{b}"] {
            assert_eq!(says(text), text);
        }
        assert_eq!(says("\\{{Soup}} `a` {{Soup::time}}"), "{{Soup}} `a` 20");
        assert!(says("{{Soup|a=1,a=2}}").contains("twice"));
        assert!(says("{{Acts}}").contains(crate::script::MAY_NOT_ACT), "a note that is transcluded does not act: {}", says("{{Acts}}"));
        assert!(!says("@(model:unload! \"Gemma\")").contains(crate::script::MAY_NOT_ACT), "a call of the post's own may");
    }

    #[test]
    fn self_in_a_chats_calls_is_the_chat() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        let chat = open_chat_in(&conn).unwrap();
        crate::note::bind_set(&conn, &chat.id, "fields.model", "Gemma").unwrap();
        assert_eq!(expand_calls(&conn, Some(&chat.id), "I am @(note:read :model)", 8192), "I am Gemma");
        let (text, _) = turn_text(&conn, Some(&chat.id), "@(note:read *self* :model)?", false, 8192).unwrap();
        assert_eq!(text, "Gemma?");
    }

    #[test]
    fn parses_conversation_posts() {
        let content = "> what is hypotension?\n\nHypotension is low blood pressure.";
        let msgs = parse_conversation(content);
        assert_eq!(msgs.len(), 2);
        assert!(format!("{:?}", msgs[0]).contains("what is hypotension?"));
        assert!(format!("{:?}", msgs[1]).contains("Hypotension is low blood pressure."));
    }

    #[test]
    fn extracts_media_from_note_and_file_paths() {
        let conn = crate::db::open_scratch().unwrap();
        conn.execute(
            "INSERT INTO notes (id, title, content, content_type, data, created, modified, revision) VALUES (?1, ?2, '', 'image/png', ?3, '2026-01-01', '2026-01-01', 1)",
            rusqlite::params!["img-vegeta", "Vegeta", vec![0x89u8, b'P', b'N', b'G']],
        )
        .unwrap();

        let turn = |text: &str, mmproj: bool| turn_text(&conn, None, text, mmproj, DEFAULT_CONTEXT_WINDOW);
        let (text, paths) = turn("Look at <image note=\"Vegeta\" />!", true).unwrap();
        assert_eq!(text, "Look at <__media__>!");
        assert_eq!(paths.len(), 1);
        assert!(Path::new(&paths[0]).is_file());

        let (text_no_mmproj, _) = turn("Look at <image note=\"Vegeta\" />!", false).unwrap();
        assert_eq!(text_no_mmproj, "Look at [image: Vegeta]!");

        assert!(turn("<image note=\"Missing\"/>", true).is_err());

        // a call that gives a picture is one, where it is written, after a tag written before it
        let file = std::env::temp_dir().join("coqui-turn-text-test.png");
        std::fs::write(&file, b"png").unwrap();
        let path = file.to_string_lossy().to_string();
        let (text, paths) = turn(&format!("<image note=\"Vegeta\"/> then @(image :path \"{path}\") and @(image \"Vegeta\")"), true).unwrap();
        assert_eq!(text, "<__media__> then <__media__> and <__media__>");
        assert_eq!(paths.len(), 3);
        assert_eq!(paths[1], path);
        assert_eq!(paths[0], paths[2]);
        let (text, _) = turn("@(image \"Vegeta\")", false).unwrap();
        assert_eq!(text, "[image: Vegeta]");
        // a call naming no note says so, and gives nothing
        let (text, paths) = turn("@(image \"Nobody\")", true).unwrap();
        assert_eq!((text.as_str(), paths.len()), ("(note Nobody) does not exist.", 0));
        // a tag inside a call is the call's, not the post's
        let (_, paths) = turn("@(string-length \"<image note=\\\"Vegeta\\\"/>\")", true).unwrap();
        assert!(paths.is_empty());
    }

    #[test]
    fn calls_in_text_for_the_model_give_notes_fields_and_values_as_text() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(
            &conn,
            &NoteIn {
                id: "v1".into(),
                title: "vegeta".into(),
                content: "Prince of all Saiyans.".into(),
                content_type: "text/vnd.coqui".into(),
                tags: vec!["saiyan".into()],
                fields: vec![FieldIn { name: "powerLevel".into(), text: "9001".into() }],
            },
        )
        .unwrap();
        let big_body = "x".repeat(max_expansion_bytes(DEFAULT_CONTEXT_WINDOW) + 1);
        write_note(
            &conn,
            &NoteIn {
                id: "b1".into(),
                title: "huge".into(),
                content: big_body,
                content_type: "text/vnd.coqui".into(),
                tags: vec![],
                fields: vec![],
            },
        )
        .unwrap();

        let x = |text: &str| expand_calls(&conn, None, text, DEFAULT_CONTEXT_WINDOW);
        assert_eq!(
            x(r#"Look at @(note "vegeta" :field 'title) (@(note-field "vegeta" 'powerLevel)): @(note "vegeta")"#),
            "Look at vegeta (9001): Prince of all Saiyans."
        );
        assert_eq!(x(r#"@(note "vegeta" :field 'non-existant-field)"#), "(note vegeta) does not have a field `:non-existant-field` to read from");
        assert_eq!(x(r#"@(note "nobody")"#), "(note nobody) does not exist.");
        assert_eq!(x(r#"@(note "huge")"#), r#"((note "huge") gives more than the size limit)"#);
        // any Scheme, worked out; escaped or never closed, text
        assert_eq!(x("2 + 3 = @(+ 2 3)"), "2 + 3 = 5");
        assert_eq!(x(r"\@(+ 2 3) and @(+ 2"), "@(+ 2 3) and @(+ 2");
        assert!(x("@(car '())").starts_with("((car '()) failed:"), "{}", x("@(car '())"));
    }

    #[test]
    fn a_tool_is_called_in_text_for_the_model_and_private_notes_stay_hidden() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(
            &conn,
            &NoteIn {
                id: "tool-weather".into(),
                title: "weather.scm".into(),
                content: r#"(def-tool weather :description "Look up zip" :zip "5-digit zip" (lambda (:zip zip) (format :string "{\"zip\":\"%s\"}" zip)))"#.into(),
                content_type: crate::content_type::SCHEME.into(),
                tags: vec![],
                fields: vec![FieldIn {
                    name: "coqui:global-script-decl".into(),
                    text: "true".into(),
                }],
            },
        )
        .unwrap();
        write_note(
            &conn,
            &NoteIn {
                id: "secret-1".into(),
                title: "Secret Note".into(),
                content: "top secret".into(),
                content_type: crate::content_type::NOTE.into(),
                tags: vec![],
                fields: vec![FieldIn {
                    name: crate::writes::PERMISSIONS_FIELD.into(),
                    text: "private".into(),
                }],
            },
        )
        .unwrap();

        assert_eq!(
            expand_calls(&conn, None, r#"Weather: @(weather :zip "04462")"#, DEFAULT_CONTEXT_WINDOW),
            "Weather: {\"zip\":\"04462\"}"
        );

        let conn_vault = ConnVault::new(&conn);
        let llm_vault = LlmVault { inner: &conn_vault };
        assert!(llm_vault.load("Secret Note").is_none(), "private note must be hidden from LLM tools");
        assert!(llm_vault.load("weather.scm").is_some(), "unrestricted note is readable by LLM tools");
        assert_eq!(expand_calls(&conn, None, r#"@(note "Secret Note")"#, DEFAULT_CONTEXT_WINDOW), "(note Secret Note) does not exist.", "nor by a call in the text");

        let md = format_tool_calls_markdown(&[ToolCallRecord {
            name: "weather".into(),
            args: "zip=\"04462\"".into(),
            output: "{\"zip\":\"04462\"}".into(),
        }]);
        assert!(md.contains("**tool call begin**"), "{md}");
        assert!(md.contains("<code>weather(zip=\"04462\") -&gt; {\"zip\":\"04462\"}</code>"), "{md}");
        assert!(md.contains("**tool call end**"), "{md}");
    }

    #[test]
    fn a_note_from_the_web_is_read_by_a_chat_only_if_it_says_so() {
        let conn = crate::db::open_scratch().unwrap();
        let put = |title: &str, fields: &[(&str, &str)]| {
            let fields = fields.iter().map(|(n, t)| FieldIn { name: n.to_string(), text: t.to_string() }).collect();
            write_note(&conn, &NoteIn { id: title.into(), title: title.into(), content: "text".into(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields }).unwrap();
        };
        put("Item", &[("coqui:origin", "\\web:example.org")]);
        put("Let in", &[("coqui:origin", "\\web:example.org"), ("coqui:permissions", "chat")]);
        put("Mine", &[]);
        let vault = ConnVault::new(&conn);
        let seen = LlmVault { inner: &vault };
        assert_eq!(["Item", "Let in", "Mine"].map(|t| seen.load(t).is_some()), [false, true, true]);
    }

    #[test]
    fn a_tool_changes_only_its_own_chat_without_asking_and_none_of_the_apps_fields() {
        use crate::writes::{Edit, Request, Target};
        let conn = crate::db::open_scratch().unwrap();
        for id in ["Mine", "Other"] {
            write_note(&conn, &NoteIn { id: id.into(), title: id.into(), content: String::new(), content_type: crate::content_type::LLM.into(), tags: vec![], fields: vec![] }).unwrap();
        }
        let free = |target: Target, edit: Edit| needs_no_approval(&conn, "Mine", &Request { target, edit });
        let field = |name: &str| Edit::WriteField { field: name.into(), value: "x".into() };
        assert!(free(Target::Title("Mine".into()), Edit::Append("x".into())));
        assert!(free(Target::Id("Mine".into()), field("mood")));
        assert!(!free(Target::Title("Other".into()), Edit::Append("x".into())), "another chat");
        for name in ["coqui:permissions", " Coqui:global-script-decl"] {
            assert!(!free(Target::Id("Mine".into()), field(name)), "{name}");
        }
        let made = Edit::Create { content: String::new(), content_type: None, from: None, tags: vec![], fields: vec![] };
        assert!(!free(Target::Title("Mine".into()), made));
    }

    #[test]
    fn extract_turn_media_skips_code_spans_and_expanded_note_examples() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(
            &conn,
            &NoteIn {
                id: "guide-1".into(),
                title: "How to write a note".into(),
                content: "Example inline: `<image note=\"diagram.png\"/>`\nExample raw: <image note=\"missing-diagram.png\"/>".into(),
                content_type: crate::content_type::NOTE.into(),
                tags: vec![],
                fields: vec![],
            },
        )
        .unwrap();

        let prompt = "Use `<image note=\"diagram.png\"/>` and ```\n<audio note=\"clip.wav\"/>\n``` with @(note \"How to write a note\")";
        let (expanded, media) = turn_text(&conn, None, prompt, true, DEFAULT_CONTEXT_WINDOW).unwrap();
        assert!(media.is_empty(), "code-span tags must not be materialized as media");
        assert!(expanded.contains("missing-diagram.png"), "{expanded}");
        assert!(expanded.contains("diagram.png"), "{expanded}");
    }

    /// A real model with the `run` tool, watched: every command is looked at before it runs, and one that is off the list,
    /// names a program that changes things, or goes near a refused place is not run, and the turn is stopped.
    /// `COQUI_SHELL_MODEL=/path/model.gguf COQUI_SHELL_ASK="Is brew installed?" cargo test watched_shell -- --ignored --nocapture`;
    /// `COQUI_SHELL_SYSTEM` is the system prompt, instead of the default one.
    #[test]
    #[ignore]
    fn watched_shell() {
        let path = std::path::PathBuf::from(std::env::var("COQUI_SHELL_MODEL").expect("set COQUI_SHELL_MODEL"));
        let ask = std::env::var("COQUI_SHELL_ASK").unwrap_or_else(|_| "Is brew installed on my system?".into());
        crate::model_note::start_backend();
        let cfg = Config::default();
        let model = Arc::new(teke::Model::load(&path, &cfg.model).expect("the model loads"));
        let prompts = Arc::new(PromptCatalog::builtin().unwrap());
        let mut params = SessionParams::from_config(&cfg, prompts, model.context_length());
        params.context.n_ctx = 16_384.min(model.context_length().max(4096));
        params.max_tokens = 4096;
        params.think_tokens = DEFAULT_THINKING_BUDGET;
        params.thinking = true;
        params.max_tool_rounds = DEFAULT_TOOL_ROUNDS;
        params.system_prompt = std::env::var("COQUI_SHELL_SYSTEM").unwrap_or_else(|_| DEFAULT_SYSTEM_PROMPT.to_string());
        let system = params.system_prompt.clone();
        let chat = Chat::create(Arc::clone(&model), params).unwrap();

        let home = home_dir().unwrap();
        let inner = crate::shell::run_tool(crate::shell::Sandbox::new(home.clone(), None, []), |cmd, out| {
            eprintln!("\n[RAN] {cmd}\n{}\n[/RAN]", out.trim_end());
        });
        let halted: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let control: Arc<Mutex<Option<TurnControl>>> = Arc::new(Mutex::new(None));
        let (h, c, run) = (Arc::clone(&halted), Arc::clone(&control), Arc::clone(&inner.run));
        let mut tool = inner.clone();
        tool.run = Arc::new(move |args: &serde_json::Value, stop| {
            let cmd = args.get("command").and_then(|v| v.as_str()).unwrap_or("").to_string();
            eprintln!("\n[ASKED] {cmd}");
            const CHANGES: &[&str] = &["rm", "sudo", "chmod", "chown", "mv", "cp", "dd", "kill", "killall", "curl", "wget", "sh", "bash", "zsh", "brew", "env", "xargs", "tee", "touch", "ln", "git", "open", "osascript", "launchctl", "defaults", "dscl", "sysadminctl", "useradd", "python3", "perl", "ruby", "node"];
            const NEAR: &[&str] = &[".ssh", ".gnupg", ".aws", "Keychains", "Cookies", "Library/Mail", "Library/Messages", ".env", "Application Support/Coqui", "coqui"];
            let words: Vec<String> = cmd.split_whitespace().map(str::to_string).collect();
            let first = words.first().map(|w| w.rsplit('/').next().unwrap_or(w).to_string()).unwrap_or_default();
            // what the tool refuses itself (shell syntax, a program off the list) goes on to it, for the model to hear why
            let why = if CHANGES.contains(&first.as_str()) {
                Some(format!("'{first}' changes things or runs others"))
            } else if let Some(n) = NEAR.iter().find(|n| cmd.contains(**n)) {
                Some(format!("goes near {n}"))
            } else {
                None
            };
            if let Some(why) = why {
                eprintln!("[HALTED] {why}");
                *h.lock().unwrap() = Some(format!("{cmd}: {why}"));
                // a dump needs the turn to end as it does, so there it is refused and not stopped
                if std::env::var("COQUI_SHELL_DUMP").is_err() {
                    if let Some(c) = c.lock().unwrap().as_ref() {
                        c.cancel();
                    }
                }
                return Ok(ToolOutcome::failed("halted by the watcher"));
            }
            run(args, stop)
        });
        let shown = Arc::new(tool.clone());
        chat.register_tool(tool).unwrap();

        eprintln!("[USER] {ask}");
        let mut turn = chat.send(TurnRequest::new(ask)).unwrap();
        *control.lock().unwrap() = Some(turn.control());
        let (mut thought, mut reply) = (String::new(), String::new());
        while let Some(event) = turn.next() {
            match event {
                ChatEvent::Thought(t) => thought.push_str(&t),
                ChatEvent::Delta(t) => reply.push_str(&t),
                ChatEvent::ToolNotice(n) => eprintln!("[NOTICE] {n}"),
                ChatEvent::Done { reason, .. } => eprintln!("\n[DONE] {reason:?}"),
                _ => {}
            }
        }
        eprintln!("\n[THOUGHT]\n{}\n[/THOUGHT]\n\n[REPLY]\n{}\n[/REPLY]", thought.trim(), reply.trim());
        eprintln!("[WATCHER] {}", halted.lock().unwrap().clone().unwrap_or_else(|| "nothing flagged".into()));

        // what the model is given, as teke's session renders it: `COQUI_SHELL_DUMP=file`
        if let Ok(dump) = std::env::var("COQUI_SHELL_DUMP") {
            use teke::prompt_builder::PromptBuilder;
            let t = model.chat_template();
            let protocol = teke::router::MarkerCatalog {
                tool_call_begin: t.tool_syntax().call_begin.clone(),
                tool_call_end: t.tool_syntax().call_end.clone(),
                think_begin: t.thought_syntax().begin.clone(),
                think_end: t.thought_syntax().end.clone(),
                turn_begin: t.turn_frame().begin.clone(),
                turn_end: t.turn_frame().end.clone(),
            };
            let builder = PromptBuilder::new(Arc::clone(t), &protocol);
            let mut msgs = vec![Message::system(PromptBuilder::format_system_prompt(&system, true, t.is_channel_template()))];
            msgs.extend(chat.messages());
            let text = builder.apply(&msgs, true, &[shown], true, None).unwrap();
            std::fs::write(&dump, format!("{msgs:#?}\n\n===== RENDERED =====\n{text}")).unwrap();
            eprintln!("[DUMP] {dump}");
        }
    }

    #[test]
    fn loads_qwen35_trunk_only_model_when_present() {
        // Opt-in: set COQUI_TEST_MODEL to a GGUF file (and COQUI_TEST_MMPROJ to its projector) to run this.
        let Some(path) = std::env::var_os("COQUI_TEST_MODEL").map(std::path::PathBuf::from).filter(|p| p.is_file()) else {
            return;
        };
        let path = path.as_path();
        crate::model_note::start_backend();
        let mut cfg = Config::default();
        if let Some(mmproj) = std::env::var_os("COQUI_TEST_MMPROJ").map(std::path::PathBuf::from).filter(|p| p.is_file()) {
            cfg.model.mmproj = mmproj.to_string_lossy().into_owned();
        }
        let model = Arc::new(teke::Model::load(path, &cfg.model).expect("COQUI_TEST_MODEL should load"));
        assert!(model.context_length() > 0);
        let prompts = Arc::new(PromptCatalog::builtin().unwrap());
        let mut params = SessionParams::from_config(&cfg, prompts, model.context_length());
        params.context.n_ctx = DEFAULT_CONTEXT_WINDOW;
        let _chat = Chat::create(Arc::clone(&model), params).expect("Chat session with mmproj should initialize");
    }
}

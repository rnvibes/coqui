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
use teke::{Backend, Config, Message, Model, SessionParams};
use teke_chat::{Chat, ChatEvent, FinishReason, TurnRequest};

use crate::markup::Vault;
use crate::note::{find_note_id, load_note, write_note, ConnVault, FieldIn, NoteIn, NoteOut};
use crate::vault::AppState;

pub const DEFAULT_CONTEXT_WINDOW: u32 = 16_384;
pub const DEFAULT_MAX_TOKENS: u32 = 8_192;
pub const DEFAULT_MODEL: &str = "Qwen3.8-27B-MPOA-heretic.Q6_K.gguf";
pub const DEFAULT_MMPROJ: &str = "Qwen3.8-27B-MPOA-heretic.mmproj-f16.gguf";
pub const DEFAULT_SYSTEM_PROMPT: &str = "Vague passages of text require a summary of what is salient about the text, extract details, present them and add your background knowledge if you are certain its relevant. Separate facts from your own inference by clearly stating when you are using your own thinking instead of the material presented. Otherwise follow along with the user's requests and try to accomplish what they wish as best you can. The user is always right about time, they may be wrong about historical events but give the benefit of the doubt. Be friendly, match the user's tone, educate the user on vocabulary if you notice them circling a proper technical term but aren't using it.";

pub const FIELD_SYSTEM_PROMPT: &str = "system-prompt";
pub const FIELD_CONTEXT_WINDOW: &str = "context-window";
pub const FIELD_MAX_TOKENS: &str = "max-tokens";
pub const FIELD_MODEL: &str = "coqui:llm-model";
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

/// What a turn is doing, as far as someone watching it needs to know.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    Thinking,
    Responding,
}

/// How a turn is watched and held back when it is not the chat page's own: by whom it is cancelled, what hears its phases,
/// and whether a write it asks for can be put to someone (a chat started from a REPL has no one to ask, so such a write is
/// refused at once).
#[derive(Clone, Default)]
pub struct TurnHooks {
    pub no_approval: bool,
    pub cancel: Option<Arc<AtomicBool>>,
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

static BACKEND: OnceLock<Backend> = OnceLock::new();
static MODEL_CACHE: OnceLock<Mutex<Option<(String, Arc<Model>)>>> = OnceLock::new();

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

/// List `.gguf` files in `~/Models`, sorted by filename.
fn all_ggufs() -> Vec<PathBuf> {
    let Some(home) = home_dir() else {
        return Vec::new();
    };
    let dir = home.join("Models");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut candidates: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
        })
        .collect();
    candidates.sort();
    candidates
}

/// List non-embedding, non-mmproj `.gguf` files in `~/Models`, sorted by filename.
fn available_ggufs() -> Vec<PathBuf> {
    all_ggufs()
        .into_iter()
        .filter(|p| {
            !p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| {
                    let lower = n.to_ascii_lowercase();
                    lower.contains("embedding") || lower.contains("mmproj")
                })
        })
        .collect()
}

/// Default model name for new chat notes.
pub fn default_model_name() -> String {
    DEFAULT_MODEL.to_string()
}

fn resolve_gguf_in_models(trimmed: &str, candidates: Vec<PathBuf>) -> String {
    let expanded = expand_tilde(trimmed);
    if Path::new(&expanded).is_file() {
        return expanded;
    }
    if let Some(home) = home_dir() {
        let models_dir = home.join("Models");
        let direct = models_dir.join(trimmed);
        if direct.is_file() {
            return direct.to_string_lossy().into_owned();
        }
        let with_ext = models_dir.join(format!("{trimmed}.gguf"));
        if with_ext.is_file() {
            return with_ext.to_string_lossy().into_owned();
        }
    }
    let needle = trimmed.to_ascii_lowercase();
    if let Some(found) = candidates.into_iter().find(|p| {
        p.file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.to_ascii_lowercase().contains(&needle))
    }) {
        return found.to_string_lossy().into_owned();
    }
    expanded
}

/// Resolve a `coqui:llm-model` value (model name, stem, filename, or path) to a `.gguf` file path.
pub fn resolve_model_path(spec: &str) -> String {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        let default_resolved = resolve_gguf_in_models(DEFAULT_MODEL, available_ggufs());
        if Path::new(&default_resolved).is_file() {
            return default_resolved;
        }
        return available_ggufs()
            .into_iter()
            .next()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or(default_resolved);
    }
    resolve_gguf_in_models(trimmed, available_ggufs())
}

/// Resolve a `mmproj-model` value (name, stem, filename, or path) to a `.gguf` file path, or `""` when unset.
pub fn resolve_mmproj_path(spec: &str) -> String {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    resolve_gguf_in_models(trimmed, all_ggufs())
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
        FieldIn {
            name: FIELD_SYSTEM_PROMPT.to_string(),
            text: DEFAULT_SYSTEM_PROMPT.to_string(),
        },
        FieldIn {
            name: FIELD_CONTEXT_WINDOW.to_string(),
            text: DEFAULT_CONTEXT_WINDOW.to_string(),
        },
        FieldIn {
            name: FIELD_MAX_TOKENS.to_string(),
            text: DEFAULT_MAX_TOKENS.to_string(),
        },
        FieldIn {
            name: FIELD_MODEL.to_string(),
            text: default_model_name(),
        },
        FieldIn {
            name: FIELD_MMPROJ.to_string(),
            text: DEFAULT_MMPROJ.to_string(),
        },
        FieldIn { name: FIELD_THINKING.to_string(), text: "on".to_string() },
        FieldIn { name: FIELD_SAVE_THOUGHTS.to_string(), text: "false".to_string() },
        FieldIn { name: FIELD_THINKING_BUDGET.to_string(), text: DEFAULT_THINKING_BUDGET.to_string() },
        FieldIn { name: FIELD_REASONING_EFFORT.to_string(), text: "xhigh".to_string() },
        FieldIn { name: "icon".to_string(), text: "icon:chat-dots".to_string() },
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
pub fn is_nearly_full(chat: &NoteOut) -> bool {
    let window = parse_u32_field(chat, FIELD_CONTEXT_WINDOW, DEFAULT_CONTEXT_WINDOW, 512) as usize;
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
    !matches!(field_str(note, FIELD_THINKING).trim().to_ascii_lowercase().as_str(), "off" | "false" | "no" | "0")
}

/// Whether a chat note keeps what the model thought: `true`, `on`, `yes` or `1` say it does; `false`, anything else, or nothing
/// say it does not. The thoughts are shown while the model works either way (they are the wait), and only kept in the
/// note when this says so.
pub fn save_thoughts_of(note: &NoteOut) -> bool {
    matches!(field_str(note, FIELD_SAVE_THOUGHTS).trim().to_ascii_lowercase().as_str(), "true" | "on" | "yes" | "1")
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
    let raw = field_str(note, name).trim();
    if raw.is_empty() {
        return default;
    }
    raw.parse::<u32>().map(|v| v.max(min)).unwrap_or(default)
}

fn xml_attr_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn is_file_ref(arg: &str) -> bool {
    let t = arg.trim();
    t.starts_with("~/")
        || t.starts_with('/')
        || t.starts_with("./")
        || t.starts_with("../")
        || t.starts_with("file://")
}

/// Convert chat shorthand `\image{...}`, `\audio{...}`, `\link{...}` into Rana markup.
pub fn expand_chat_commands(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find('\\') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let matched = ["image", "audio", "link"].into_iter().find_map(|cmd| {
            let tail = after.strip_prefix(cmd)?.strip_prefix('{')?;
            let mut depth = 1usize;
            let mut escaped = false;
            let mut end = None;
            for (idx, ch) in tail.char_indices() {
                if escaped {
                    escaped = false;
                    continue;
                }
                match ch {
                    '\\' => escaped = true,
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(idx);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let close = end?;
            let arg = tail[..close].trim();
            let tag = match cmd {
                "link" => format!("<link to=\"{}\"/>", xml_attr_escape(arg)),
                "image" if is_file_ref(arg) => format!("<image src=\"{}\"/>", xml_attr_escape(arg)),
                "image" => format!("<image note=\"{}\"/>", xml_attr_escape(arg)),
                "audio" if is_file_ref(arg) => format!("<audio src=\"{}\"/>", xml_attr_escape(arg)),
                "audio" => format!("<audio note=\"{}\"/>", xml_attr_escape(arg)),
                _ => unreachable!(),
            };
            Some((tag, &tail[close + 1..]))
        });
        if let Some((tag, next)) = matched {
            out.push_str(&tag);
            rest = next;
        } else {
            out.push('\\');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
pub struct NoteCommandResult {
    pub ok: bool,
    pub output: String,
}

pub fn max_note_command_bytes(context_window: u32) -> usize {
    (context_window as usize).saturating_mul(2).clamp(4_096, 65_536)
}

/// Parse `vegeta :powerLevel` into `("vegeta", Some("powerLevel"))` or `("vegeta", None)`.
pub fn parse_note_command_spec(spec: &str) -> (&str, Option<&str>) {
    let trimmed = spec.trim();
    if let Some(colon) = trimmed.rfind(" :") {
        let title_part = trimmed[..colon].trim();
        let field_part = trimmed[colon + 2..].trim();
        if !title_part.is_empty() && !field_part.is_empty() && !field_part.contains(char::is_whitespace) {
            let unquoted = title_part
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(title_part);
            return (unquoted, Some(field_part));
        }
    }
    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed);
    (unquoted, None)
}

pub fn resolve_note_command_in(conn: &Connection, spec: &str, context_window: u32) -> NoteCommandResult {
    let (title, field) = parse_note_command_spec(spec);
    if title.is_empty() {
        return NoteCommandResult {
            ok: false,
            output: "(note ) does not exist.".to_string(),
        };
    }
    let Ok(id) = find_note_id(conn, title) else {
        return NoteCommandResult {
            ok: false,
            output: format!("(note {title}) does not exist."),
        };
    };
    let Ok(Some(note)) = load_note(conn, &id) else {
        return NoteCommandResult {
            ok: false,
            output: format!("(note {title}) does not exist."),
        };
    };
    let max_bytes = max_note_command_bytes(context_window);
    if let Some(f) = field {
        let builtin = match f {
            "title" => Some(note.title.clone()),
            "id" => Some(note.id.clone()),
            "content-type" => Some(note.content_type.clone()),
            "tags" => Some(note.tags.join(", ")),
            "content" => {
                if note.content.len() > max_bytes {
                    return NoteCommandResult {
                        ok: false,
                        output: format!("(note {title}) contents exceed size limits."),
                    };
                }
                Some(note.content.clone())
            }
            _ => None,
        };
        if let Some(val) = builtin {
            return NoteCommandResult { ok: true, output: val };
        }
        let matches: Vec<&str> = note
            .fields
            .iter()
            .filter(|entry| entry.name == f)
            .map(|entry| entry.text.as_str())
            .collect();
        if matches.is_empty() {
            return NoteCommandResult {
                ok: false,
                output: format!("(note {title}) does not have a field `:{f}` to read from"),
            };
        }
        let joined = matches.join(", ");
        if joined.len() > max_bytes {
            return NoteCommandResult {
                ok: false,
                output: format!("(note {title}) contents exceed size limits."),
            };
        }
        return NoteCommandResult { ok: true, output: joined };
    }
    if note.media {
        return NoteCommandResult {
            ok: false,
            output: format!("(note {title}) is media; use \\image{{{title}}} or specify a field"),
        };
    }
    if note.content.len() > max_bytes {
        return NoteCommandResult {
            ok: false,
            output: format!("(note {title}) contents exceed size limits."),
        };
    }
    NoteCommandResult {
        ok: true,
        output: note.content,
    }
}

/// Expand `\tool:name{k=v ...}` commands in text using globally declared `def-tool` functions.
pub fn expand_tool_commands(conn: &Connection, input: &str, context_window: u32) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let max_bytes = max_note_command_bytes(context_window);
    let inner_vault = ConnVault::new(conn);
    let vault = LlmVault { inner: &inner_vault };
    while let Some(pos) = rest.find("\\tool:") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + "\\tool:".len()..];
        let Some(brace) = after.find('{') else {
            out.push_str("\\tool:");
            rest = after;
            continue;
        };
        let name = after[..brace].trim();
        if name.is_empty() || name.contains(char::is_whitespace) {
            out.push_str("\\tool:");
            rest = after;
            continue;
        }
        let tail = &after[brace + 1..];
        let mut depth = 1usize;
        let mut escaped = false;
        let mut end = None;
        for (idx, ch) in tail.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            match ch {
                '\\' => escaped = true,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(idx);
                        break;
                    }
                }
                _ => {}
            }
        }
        if let Some(close) = end {
            let args = crate::script::parse_tool_call_args(&tail[..close]);
            match crate::script::run_tool_call(name, &args, &vault, None) {
                Ok((payload, _)) => {
                    if payload.len() > max_bytes {
                        out.push_str(&format!("(tool {name}) output exceeds size limits."));
                    } else {
                        out.push_str(&payload);
                    }
                }
                Err(err) => out.push_str(&format!("(tool {name} error: {err})")),
            }
            rest = &tail[close + 1..];
        } else {
            out.push_str("\\tool:");
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Vault view for LLM tools: notes are readable freely unless `coqui:permissions` restricts them.
struct LlmVault<'a> {
    inner: &'a dyn Vault,
}

impl LlmVault<'_> {
    fn llm_permitted(&self, note_id: &str) -> bool {
        let Some(note) = self.inner.note_data(note_id) else {
            return false;
        };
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
            return true;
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
}

/// Expand `\note{...}` commands in user text sent to the LLM.
pub fn expand_note_commands(conn: &Connection, input: &str, context_window: u32) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find("\\note{") {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos + "\\note{".len()..];
        let mut depth = 1usize;
        let mut escaped = false;
        let mut end = None;
        for (idx, ch) in tail.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            match ch {
                '\\' => escaped = true,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(idx);
                        break;
                    }
                }
                _ => {}
            }
        }
        if let Some(close) = end {
            let arg = tail[..close].trim();
            out.push_str(&resolve_note_command_in(conn, arg, context_window).output);
            rest = &tail[close + 1..];
        } else {
            out.push_str("\\note{");
            rest = tail;
        }
    }
    out.push_str(rest);
    out
}

#[tauri::command]
pub fn resolve_note_command(
    state: State<AppState>,
    spec: String,
    context_window: Option<u32>,
) -> Result<NoteCommandResult, String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    Ok(resolve_note_command_in(
        &session.conn,
        &spec,
        context_window.unwrap_or(DEFAULT_CONTEXT_WINDOW),
    ))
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
    let Some(bytes) = data.filter(|b| !b.is_empty()) else {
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

/// Extract `<image .../>` and `<audio .../>` attachments from Rana user text, resolving note bytes or `~/` paths.
pub fn extract_turn_media(conn: &Connection, rana_text: &str, has_mmproj: bool) -> Result<(String, Vec<String>), String> {
    let mut out = String::with_capacity(rana_text.len());
    let mut media = Vec::new();
    let mut rest = rana_text;
    while let Some(pos) = rest.find(['<', '`']) {
        out.push_str(&rest[..pos]);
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
            media.push(path);
            if has_mmproj {
                out.push_str("<__media__>");
            } else {
                out.push_str(&format!("[{tag_name}: {label}]"));
            }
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

fn load_cached_model(model_path: &str, cfg: &Config) -> Result<Arc<Model>, String> {
    let _ = BACKEND.get_or_init(Backend::init);
    let cache = MODEL_CACHE.get_or_init(|| Mutex::new(None));
    {
        let guard = cache.lock().map_err(|_| "model cache poisoned".to_string())?;
        if let Some((cached_path, model)) = guard.as_ref() {
            if cached_path == model_path {
                return Ok(Arc::clone(model));
            }
        }
    }
    let model = Arc::new(
        Model::load(Path::new(model_path), &cfg.model)
            .map_err(|e| format!("failed to load model {model_path}: {e}"))?,
    );
    let mut guard = cache.lock().map_err(|_| "model cache poisoned".to_string())?;
    *guard = Some((model_path.to_string(), Arc::clone(&model)));
    Ok(model)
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

fn request_target_is_chat(conn: &Connection, target: &crate::writes::Target) -> bool {
    let note_id = match target {
        crate::writes::Target::Id(id) => id.clone(),
        crate::writes::Target::Title(title) => match find_note_id(conn, title) {
            Ok(id) => id,
            Err(_) => return false,
        },
    };
    load_note(conn, &note_id)
        .ok()
        .flatten()
        .is_some_and(|n| n.content_type == crate::content_type::LLM)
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
    let max_chars = max_note_command_bytes(context_window);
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
                    let non_chat: Vec<String> = edits
                        .iter()
                        .filter(|r| !request_target_is_chat(&session.conn, &r.target))
                        .map(describe_edit)
                        .collect();
                    let summary = if non_chat.is_empty() {
                        None
                    } else {
                        Some(non_chat.join("; "))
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

fn run_completion<R: Runtime>(
    app: &AppHandle<R>,
    note_id: &str,
    model_path: &str,
    mmproj_path: &str,
    system_prompt: &str,
    context_window: u32,
    max_tokens: u32,
    think_tokens: u32,
    reasoning_effort: Option<String>,
    history: &[Message],
    prompt: &str,
    prompt_images: Vec<String>,
    tools: Vec<crate::script::ToolDef>,
    thinking: bool,
    hooks: &TurnHooks,
) -> Result<(String, String, Vec<ToolCallRecord>), String> {
    if model_path.is_empty() {
        return Err("no coqui:llm-model set and no .gguf model found in ~/Models".to_string());
    }
    if !Path::new(model_path).is_file() {
        return Err(format!("model file not found: {model_path}"));
    }
    if !mmproj_path.is_empty() && !Path::new(mmproj_path).is_file() {
        return Err(format!("mmproj file not found: {mmproj_path}"));
    }

    let mut cfg = Config::default();
    if !mmproj_path.is_empty() {
        cfg.model.mmproj = mmproj_path.to_string();
    }
    let prompts = Arc::new(PromptCatalog::builtin().map_err(|e| e.to_string())?);
    let model = load_cached_model(model_path, &cfg)?;

    let mut params = SessionParams::from_config(&cfg, prompts, model.context_length());
    let model_max_ctx = model.context_length();
    params.context.n_ctx = if model_max_ctx > 0 {
        context_window.min(model_max_ctx)
    } else {
        context_window
    };
    params.max_tokens = max_tokens;
    params.think_tokens = think_tokens;
    params.reasoning_effort = reasoning_effort;
    params.thinking = thinking;
    params.system_prompt = system_prompt.trim().to_string();

    let chat = Chat::create(Arc::clone(&model), params).map_err(|e| e.to_string())?;
    let records = Arc::new(Mutex::new(Vec::new()));
    if !tools.is_empty() {
        register_vault_tools(&chat, app, note_id, &tools, context_window, &records, hooks.no_approval)?;
    }
    if !history.is_empty() {
        chat.seed(history).map_err(|e| e.to_string())?;
    }

    let mut req = TurnRequest::new(prompt.to_string());
    if !prompt_images.is_empty() {
        req = req.with_images(prompt_images);
    }
    let mut turn = chat.send(req).map_err(|e| e.to_string())?;
    let mut thought = String::new();
    let mut reply = String::new();
    let (mut thought_pieces, mut reply_pieces) = (0usize, 0usize);
    let mut last_flush = std::time::Instant::now();
    while let Some(event) = turn.next() {
        if hooks.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
            turn.cancel();
        }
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
                        return Err("generation cancelled".to_string());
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

/// Run a single non-streaming completion against the default local `.gguf` model.
pub fn complete_once(system_prompt: &str, prompt: &str, max_tokens: u32) -> Result<String, String> {
    let model_path = resolve_model_path("");
    if model_path.is_empty() {
        return Err("no .gguf model found in ~/Models".to_string());
    }
    if !Path::new(&model_path).is_file() {
        return Err(format!("model file not found: {model_path}"));
    }

    let cfg = Config::default();
    let prompts = Arc::new(PromptCatalog::builtin().map_err(|e| e.to_string())?);
    let model = load_cached_model(&model_path, &cfg)?;

    let mut params = SessionParams::from_config(&cfg, prompts, model.context_length());
    let model_max_ctx = model.context_length();
    params.context.n_ctx = if model_max_ctx > 0 {
        DEFAULT_CONTEXT_WINDOW.min(model_max_ctx)
    } else {
        DEFAULT_CONTEXT_WINDOW
    };
    params.max_tokens = max_tokens;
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

    let (system_prompt, context_window, max_tokens, model_path, mmproj_path, history, prompt_for_llm, prompt_images, tools, thinking, keep_thoughts, think_tokens, reasoning_effort, base_content) = {
        let guard = session_slot.lock().unwrap();
        let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
        let note = load_note(&session.conn, note_id)?
            .ok_or_else(|| "chat note not found".to_string())?;
        let context_window = parse_u32_field(&note, FIELD_CONTEXT_WINDOW, DEFAULT_CONTEXT_WINDOW, 512);
        let system_prompt_with_notes = expand_note_commands(&session.conn, field_str(&note, FIELD_SYSTEM_PROMPT), context_window);
        let system_prompt = expand_tool_commands(&session.conn, &system_prompt_with_notes, context_window);
        let max_tokens = parse_u32_field(&note, FIELD_MAX_TOKENS, DEFAULT_MAX_TOKENS, 1);
        let model_raw = {
            let v = field_str(&note, FIELD_MODEL);
            if v.trim().is_empty() { field_str(&note, "chat-model") } else { v }
        };
        let model_path = resolve_model_path(model_raw);
        let mmproj_raw = {
            let v = field_str(&note, FIELD_MMPROJ);
            if v.trim().is_empty() { field_str(&note, "coqui:mmproj-model") } else { v }
        };
        let mmproj_path = resolve_mmproj_path(mmproj_raw);
        let has_mmproj = !mmproj_path.is_empty();
        let raw_history = parse_conversation(&note.content);
        let mut history = Vec::with_capacity(raw_history.len());
        for msg in raw_history {
            match msg {
                Message::User { text, images } if images.is_empty() => {
                    let (clean, extracted) = extract_turn_media(&session.conn, &text, has_mmproj)?;
                    let with_notes = expand_note_commands(&session.conn, &clean, context_window);
                    let with_tools = expand_tool_commands(&session.conn, &with_notes, context_window);
                    history.push(Message::User { text: with_tools, images: extracted });
                }
                other => history.push(other),
            }
        }
        let expanded_prompt = expand_chat_commands(&prompt_trimmed);
        let (prompt_clean, prompt_images) = extract_turn_media(&session.conn, &expanded_prompt, has_mmproj)?;
        let prompt_with_notes = expand_note_commands(&session.conn, &prompt_clean, context_window);
        let prompt_for_llm = expand_tool_commands(&session.conn, &prompt_with_notes, context_window);
        let tools = ConnVault::new(&session.conn).global_scripts().tools.clone();
        let with_user = append_user_post(&note.content, &expanded_prompt);
        write_note(&session.conn, &note_to_in(&note, with_user.clone()))?;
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
        (system_prompt, context_window, max_tokens, model_path, mmproj_path, history, prompt_for_llm, prompt_images, tools, thinking, keep_thoughts, think_tokens, reasoning_effort, with_user)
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
        &model_path,
        &mmproj_path,
        &system_prompt,
        context_window,
        max_tokens,
        think_tokens,
        reasoning_effort,
        &history,
        &prompt_for_llm,
        prompt_images,
        tools,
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
    tauri::async_runtime::spawn_blocking(move || chat_turn_blocking(&app, &session, &note_id, &prompt, &TurnHooks::default()).map(|(note, _)| note))
        .await
        .map_err(|e| format!("llm task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(field_str(&note, FIELD_CONTEXT_WINDOW), "16384");
        assert_eq!(field_str(&note, FIELD_MAX_TOKENS), "8192");
        assert_eq!(field_str(&note, FIELD_SYSTEM_PROMPT), DEFAULT_SYSTEM_PROMPT);
        assert_eq!(field_str(&note, FIELD_MODEL), DEFAULT_MODEL);
        assert_eq!(field_str(&note, FIELD_MMPROJ), DEFAULT_MMPROJ);
    }

    #[test]
    fn a_new_chat_is_a_clone_of_the_chat_template() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        let t = find_note_id(&conn, CHAT_TEMPLATE).unwrap();
        crate::note::bind_set(&conn, &t, "fields.coqui:llm-model", "my-favorite.gguf").unwrap();
        let note = open_chat_in(&conn).unwrap();
        assert_eq!((note.content_type.as_str(), note.tags.clone()), (crate::content_type::LLM, vec!["llm".to_string()]));
        assert_eq!(field_str(&note, FIELD_MODEL), "my-favorite.gguf");
        assert_eq!(field_str(&note, FIELD_CONTEXT_WINDOW), "16384");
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

    #[test]
    fn expands_chat_backslash_commands_to_rana() {
        assert_eq!(
            expand_chat_commands(
                r"What brand t-shirt is she wearing in \image{Vegeta} and \audio{~/clip.wav} see \link{Notes} and \unknown{x}?"
            ),
            "What brand t-shirt is she wearing in <image note=\"Vegeta\"/> and <audio src=\"~/clip.wav\"/> see <link to=\"Notes\"/> and \\unknown{x}?"
        );
        assert_eq!(
            expand_chat_commands(r"\image{/tmp/a.png}"),
            "<image src=\"/tmp/a.png\"/>"
        );
    }

    #[test]
    fn extracts_media_from_note_and_file_paths() {
        let conn = crate::db::open_scratch().unwrap();
        conn.execute(
            "INSERT INTO notes (id, title, content, content_type, data, created, modified, revision) VALUES (?1, ?2, '', 'image/png', ?3, '2026-01-01', '2026-01-01', 1)",
            rusqlite::params!["img-vegeta", "Vegeta", vec![0x89u8, b'P', b'N', b'G']],
        )
        .unwrap();

        let (text, paths) = extract_turn_media(&conn, "Look at <image note=\"Vegeta\" />!", true).unwrap();
        assert_eq!(text, "Look at <__media__>!");
        assert_eq!(paths.len(), 1);
        assert!(Path::new(&paths[0]).is_file());

        let (text_no_mmproj, _) = extract_turn_media(&conn, "Look at <image note=\"Vegeta\" />!", false).unwrap();
        assert_eq!(text_no_mmproj, "Look at [image: Vegeta]!");

        assert!(extract_turn_media(&conn, "<image note=\"Missing\"/>", true).is_err());
    }

    #[test]
    fn note_commands_resolve_fields_and_size_limits() {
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
        let big_body = "x".repeat(max_note_command_bytes(DEFAULT_CONTEXT_WINDOW) + 1);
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

        assert_eq!(
            resolve_note_command_in(&conn, "vegeta :title", DEFAULT_CONTEXT_WINDOW),
            NoteCommandResult { ok: true, output: "vegeta".into() }
        );
        assert_eq!(
            resolve_note_command_in(&conn, "vegeta :powerLevel", DEFAULT_CONTEXT_WINDOW),
            NoteCommandResult { ok: true, output: "9001".into() }
        );
        assert_eq!(
            resolve_note_command_in(&conn, "vegeta :non-existant-field", DEFAULT_CONTEXT_WINDOW),
            NoteCommandResult {
                ok: false,
                output: "(note vegeta) does not have a field `:non-existant-field` to read from".into(),
            }
        );
        assert_eq!(
            resolve_note_command_in(&conn, "huge", DEFAULT_CONTEXT_WINDOW),
            NoteCommandResult {
                ok: false,
                output: "(note huge) contents exceed size limits.".into(),
            }
        );
        assert_eq!(
            expand_note_commands(&conn, r"Look at \note{vegeta :title} (\note{vegeta :powerLevel}): \note{vegeta}", DEFAULT_CONTEXT_WINDOW),
            "Look at vegeta (9001): Prince of all Saiyans."
        );
    }

    #[test]
    fn note_script_def_tool_expands_tool_commands_and_respects_permissions() {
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
            expand_tool_commands(&conn, r"Weather: \tool:weather{zip=04462}", DEFAULT_CONTEXT_WINDOW),
            "Weather: {\"zip\":\"04462\"}"
        );

        let conn_vault = ConnVault::new(&conn);
        let llm_vault = LlmVault { inner: &conn_vault };
        assert!(llm_vault.load("Secret Note").is_none(), "private note must be hidden from LLM tools");
        assert!(llm_vault.load("weather.scm").is_some(), "unrestricted note is readable by LLM tools");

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

        let prompt = "Use `<image note=\"diagram.png\"/>` and ```\n<audio note=\"clip.wav\"/>\n``` with \\note{How to write a note}";
        let (clean, media) = extract_turn_media(&conn, prompt, true).unwrap();
        assert!(media.is_empty(), "code-span tags must not be materialized as media");
        assert_eq!(clean, prompt);

        let expanded = expand_note_commands(&conn, &clean, DEFAULT_CONTEXT_WINDOW);
        assert!(expanded.contains("missing-diagram.png"), "{expanded}");
        assert!(expanded.contains("diagram.png"), "{expanded}");
    }

    #[test]
    fn loads_qwen35_trunk_only_model_when_present() {
        // Opt-in: set COQUI_TEST_MODEL to a GGUF file (and COQUI_TEST_MMPROJ to its projector) to run this.
        let Some(path) = std::env::var_os("COQUI_TEST_MODEL").map(std::path::PathBuf::from).filter(|p| p.is_file()) else {
            return;
        };
        let path = path.as_path();
        let _ = BACKEND.get_or_init(Backend::init);
        let mut cfg = Config::default();
        if let Some(mmproj) = std::env::var_os("COQUI_TEST_MMPROJ").map(std::path::PathBuf::from).filter(|p| p.is_file()) {
            cfg.model.mmproj = mmproj.to_string_lossy().into_owned();
        }
        let model = Arc::new(Model::load(path, &cfg.model).expect("COQUI_TEST_MODEL should load"));
        assert!(model.context_length() > 0);
        let prompts = Arc::new(PromptCatalog::builtin().unwrap());
        let mut params = SessionParams::from_config(&cfg, prompts, model.context_length());
        params.context.n_ctx = DEFAULT_CONTEXT_WINDOW;
        let _chat = Chat::create(Arc::clone(&model), params).expect("Chat session with mmproj should initialize");
    }
}

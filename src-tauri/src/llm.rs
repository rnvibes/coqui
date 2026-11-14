//! Local GGUF chat powered by `teke` (`llama.cpp`), backed by `vnd.coqui-llm` notes.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use rusqlite::Connection;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime, State};
use teke::prompts::PromptCatalog;
use teke::{Backend, Config, Message, Model, SessionParams};
use teke_chat::{Chat, ChatEvent, FinishReason, TurnRequest};

use crate::note::{find_note_id, load_note, write_note, FieldIn, NoteIn, NoteOut};
use crate::vault::AppState;

pub const DEFAULT_CONTEXT_WINDOW: u32 = 16_384;
pub const DEFAULT_MAX_TOKENS: u32 = 8_192;

pub const FIELD_SYSTEM_PROMPT: &str = "system-prompt";
pub const FIELD_CONTEXT_WINDOW: &str = "context-window";
pub const FIELD_MAX_TOKENS: &str = "max-tokens";
pub const FIELD_MODEL: &str = "coqui:llm-model";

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

/// List non-embedding `.gguf` files in `~/Models`, sorted by filename.
fn available_ggufs() -> Vec<PathBuf> {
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
                && !p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_ascii_lowercase().contains("embedding"))
        })
        .collect();
    candidates.sort();
    candidates
}

/// Default model name from `~/Models` (file stem without `.gguf`).
pub fn default_model_name() -> String {
    available_ggufs()
        .into_iter()
        .next()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

/// Resolve a `coqui:llm-model` value (model name, stem, filename, or path) to a `.gguf` file path.
pub fn resolve_model_path(spec: &str) -> String {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return available_ggufs()
            .into_iter()
            .next()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
    }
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
    if let Some(found) = available_ggufs().into_iter().find(|p| {
        p.file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.to_ascii_lowercase().contains(&needle))
    }) {
        return found.to_string_lossy().into_owned();
    }
    expanded
}

pub fn chat_title_now() -> String {
    let now = jiff::Zoned::now();
    format!("Chat {}", now.strftime("%Y-%m-%d-%H:%M"))
}

/// Open (or create) the `Chat YYYY-MM-DD-HH:MM` note with `vnd.coqui-llm` and default chat fields.
pub fn open_chat_in(conn: &Connection) -> Result<NoteOut, String> {
    let title = chat_title_now();
    if let Ok(id) = find_note_id(conn, &title) {
        return load_note(conn, &id)?.ok_or_else(|| "chat note is gone".to_string());
    }
    let id = uuid::Uuid::new_v4().to_string();
    let fields = vec![
        FieldIn {
            name: FIELD_SYSTEM_PROMPT.to_string(),
            text: String::new(),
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
    ];
    write_note(
        conn,
        &NoteIn {
            id: id.clone(),
            title,
            content: String::new(),
            content_type: crate::content_type::LLM.to_string(),
            tags: vec!["llm".to_string()],
            fields,
        },
    )?;
    load_note(conn, &id)?.ok_or_else(|| "chat note is gone".to_string())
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

fn parse_u32_field(note: &NoteOut, name: &str, default: u32, min: u32) -> u32 {
    let raw = field_str(note, name).trim();
    if raw.is_empty() {
        return default;
    }
    raw.parse::<u32>().map(|v| v.max(min)).unwrap_or(default)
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

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LlmStreamEvent {
    note_id: String,
    kind: &'static str,
    text: String,
}

fn run_completion<R: Runtime>(
    app: &AppHandle<R>,
    note_id: &str,
    model_path: &str,
    system_prompt: &str,
    context_window: u32,
    max_tokens: u32,
    history: &[Message],
    prompt: &str,
) -> Result<(String, String), String> {
    if model_path.is_empty() {
        return Err("no coqui:llm-model set and no .gguf model found in ~/Models".to_string());
    }
    if !Path::new(model_path).is_file() {
        return Err(format!("model file not found: {model_path}"));
    }

    let cfg = Config::default();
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
    params.system_prompt = system_prompt.trim().to_string();

    let chat = Chat::create(Arc::clone(&model), params).map_err(|e| e.to_string())?;
    if !history.is_empty() {
        chat.seed(history).map_err(|e| e.to_string())?;
    }

    let mut turn = chat
        .send(TurnRequest::new(prompt.to_string()))
        .map_err(|e| e.to_string())?;
    let mut thought = String::new();
    let mut reply = String::new();
    for event in turn.by_ref() {
        match event {
            ChatEvent::Thought(text) => {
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
    Ok((thought, reply))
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

#[tauri::command]
pub async fn llm_chat<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    note_id: String,
    prompt: String,
) -> Result<NoteOut, String> {
    let prompt_trimmed = prompt.trim().to_string();
    if prompt_trimmed.is_empty() {
        return Err("prompt is empty".to_string());
    }

    let (system_prompt, context_window, max_tokens, model_path, history) = {
        let guard = state.session.lock().unwrap();
        let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
        let note = load_note(&session.conn, &note_id)?
            .ok_or_else(|| "chat note not found".to_string())?;
        let system_prompt = field_str(&note, FIELD_SYSTEM_PROMPT).to_string();
        let context_window = parse_u32_field(&note, FIELD_CONTEXT_WINDOW, DEFAULT_CONTEXT_WINDOW, 512);
        let max_tokens = parse_u32_field(&note, FIELD_MAX_TOKENS, DEFAULT_MAX_TOKENS, 1);
        let model_path = resolve_model_path(field_str(&note, FIELD_MODEL));
        let history = parse_conversation(&note.content);
        let with_user = append_user_post(&note.content, &prompt_trimmed);
        write_note(&session.conn, &note_to_in(&note, with_user))?;
        (system_prompt, context_window, max_tokens, model_path, history)
    };

    let note_id_for_task = note_id.clone();
    let (thought, md_reply) = tauri::async_runtime::spawn_blocking(move || {
        run_completion(
            &app,
            &note_id_for_task,
            &model_path,
            &system_prompt,
            context_window,
            max_tokens,
            &history,
            &prompt_trimmed,
        )
    })
    .await
    .map_err(|e| format!("llm task failed: {e}"))??;

    let rana_reply = crate::markdown::to_rana(&md_reply);
    let body = if rana_reply.trim().is_empty() {
        md_reply.trim().to_string()
    } else {
        rana_reply
    };
    let assistant_body = if thought.trim().is_empty() {
        body
    } else {
        let rana_thought = crate::markdown::to_rana(&thought);
        let thought_body = if rana_thought.trim().is_empty() {
            thought.trim().to_string()
        } else {
            rana_thought
        };
        format!("<thought>\n{thought_body}\n</thought>\n\n{body}")
    };

    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    let note = load_note(&session.conn, &note_id)?
        .ok_or_else(|| "chat note not found".to_string())?;
    let with_assistant = append_assistant_post(&note.content, &assistant_body);
    write_note(&session.conn, &note_to_in(&note, with_assistant))?;
    load_note(&session.conn, &note_id)?.ok_or_else(|| "chat note not found".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_chat_note_with_expected_defaults() {
        let conn = crate::db::open_scratch().unwrap();
        let note = open_chat_in(&conn).unwrap();
        assert!(note.title.starts_with("Chat "), "unexpected title: {}", note.title);
        assert_eq!(note.content_type, crate::content_type::LLM);
        assert_eq!(note.tags, vec!["llm"]);
        assert_eq!(field_str(&note, FIELD_CONTEXT_WINDOW), "16384");
        assert_eq!(field_str(&note, FIELD_MAX_TOKENS), "8192");
        assert!(note.fields.iter().any(|f| f.name == FIELD_SYSTEM_PROMPT));
        assert!(note.fields.iter().any(|f| f.name == FIELD_MODEL));
    }

    #[test]
    fn parses_conversation_posts() {
        let content = "> what is hypotension?\n\nHypotension is low blood pressure.";
        let msgs = parse_conversation(content);
        assert_eq!(msgs.len(), 2);
        assert!(format!("{:?}", msgs[0]).contains("what is hypotension?"));
        assert!(format!("{:?}", msgs[1]).contains("Hypotension is low blood pressure."));
    }
}

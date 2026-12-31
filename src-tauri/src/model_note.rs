//! A model as a note: what the header of a `.gguf` file says, kept as fields, with the model's defaults for the chats that
//! use it. A note is a model's when it has `model-file`. The weights stay where they are, at `path`, always a full path:
//! nothing is ever looked up by a name. Loading and letting go of models is here too, over `model_pool`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use rana::markup::transclude::{transclusion, Transclusion};
use rusqlite::{Connection, OptionalExtension};
use tauri::{AppHandle, Emitter, Runtime};
use teke::sampler::SamplerOverrides;
use teke::Model;

use crate::gguf::Header;
use crate::llm::{expand_tilde, DEFAULT_CONTEXT_WINDOW, DEFAULT_MAX_TOKENS, FIELD_CONTEXT_WINDOW, FIELD_MAX_TOKENS, FIELD_MMPROJ, FIELD_MODEL};
use crate::model_pool::{seconds, Lease, Pool, Status};
use crate::note::{find_note_id, load_note, write_note, ConnVault, FieldIn, NoteIn, NoteOut};
use crate::vault::AppState;

pub const FIELD_FILE: &str = "model-file";
pub const FIELD_PATH: &str = "path";
pub const FIELD_LAZY: &str = "lazy-load";
pub const FIELD_UNLOAD: &str = "unload-after";

/// What names a chat's model, the older names after.
const SPEC: [&str; 3] = [FIELD_MODEL, "coqui:llm-model", "chat-model"];
const OLD_MMPROJ: &str = "coqui:mmproj-model";

/// The settings of a chat that its turn reads: each may be an `@(...)` or hold `{{Note::field}}`, and a blank one is its
/// model's own. (The system prompt is expanded as a post is.)
const SETTINGS: [&str; 20] = [
    FIELD_MODEL, "coqui:llm-model", "chat-model", FIELD_MMPROJ, "coqui:mmproj-model", "context-window", "max-tokens", "thinking", "save-thoughts",
    "thinking-budget", "reasoning-effort", "temperature", "top-p", "top-k", "min-p", "repeat-penalty", "frequency-penalty", "presence-penalty", "typical-p", "seed",
];

// ---- settings ----

pub(crate) fn plain<'a>(note: &'a NoteOut, name: &str) -> &'a str {
    let t = note.fields.iter().find(|f| f.name == name).map(|f| f.text.trim()).unwrap_or("");
    t.strip_prefix('"').and_then(|t| t.strip_suffix('"')).unwrap_or(t)
}

/// The expression of a text that is one `@(...)` and nothing else.
fn expression(text: &str) -> Option<&str> {
    let e = text.trim().strip_prefix('@')?;
    (e.starts_with('(') && rana::markup::inline::sexpr_len(e) == Some(e.len())).then_some(e)
}

/// An expression with its curly quotes straight, as macOS's smart quotes may have made them; any other text as it is.
pub fn straight(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.trim_start().starts_with("@(") || !text.contains(CURLY) {
        return text.into();
    }
    text.replace(['\u{201c}', '\u{201d}'], "\"").replace(['\u{2018}', '\u{2019}'], "'").into()
}

const CURLY: [char; 4] = ['\u{201c}', '\u{201d}', '\u{2018}', '\u{2019}'];

/// Why a text that begins as an expression is not one.
fn broken(text: &str, name: &str, title: &str) -> Result<(), String> {
    let Some(rest) = text.trim().strip_prefix('@').filter(|r| r.starts_with('(')) else { return Ok(()) };
    let why = match rana::markup::inline::sexpr_len(rest) {
        Some(n) if n == rest.len() => return Ok(()),
        Some(_) => "there is more text after its expression",
        None => "its expression never ends: a quote or a parenthesis is not closed",
    };
    Err(format!("`{name}` of \"{title}\": {why}: {}", text.trim()))
}

/// Whether a text is one `@(...)`, or holds a `{{...}}`: what it comes to is not what is written.
pub fn is_expression(text: &str) -> bool {
    expression(text).is_some() || text.match_indices("{{").any(|(i, _)| matches!(transclusion(&text[i..]), Some(Ok(_))))
}

/// What a note's setting comes to: its own, or when that is blank its model's, or the default.
pub fn setting(conn: &Connection, note: &NoteOut, name: &str) -> Result<String, String> {
    let text = own(conn, note, name)?;
    if !text.is_empty() {
        return Ok(text);
    }
    inherited(conn, note, model_of(conn, note).as_ref(), name)
}

/// What a blank setting of `note` is: its model's own, then the default.
fn inherited(conn: &Connection, note: &NoteOut, model: Option<&NoteOut>, name: &str) -> Result<String, String> {
    // which model it is, and what the older names say, are the chat's alone
    if SPEC.contains(&name) || name == OLD_MMPROJ || (name == FIELD_MMPROJ && !plain(note, OLD_MMPROJ).is_empty()) {
        return Ok(String::new());
    }
    let text = model.map_or(Ok(String::new()), |m| own(conn, m, name))?;
    Ok(match name {
        _ if !text.is_empty() => text,
        FIELD_CONTEXT_WINDOW => DEFAULT_CONTEXT_WINDOW.to_string(),
        FIELD_MAX_TOKENS => DEFAULT_MAX_TOKENS.to_string(),
        _ => text,
    })
}

/// The note of the model a chat names, if it names one.
fn model_of(conn: &Connection, chat: &NoteOut) -> Option<NoteOut> {
    let spec = SPEC.into_iter().map(|f| own(conn, chat, f).unwrap_or_default()).find(|t| !t.is_empty())?;
    let model = load_note(conn, &find_note_id(conn, &spec).ok()?).ok()??;
    (model.id != chat.id).then_some(model)
}

/// A setting as the note itself says it: its text, with each `{{Note::field}}` in it what that field comes to, or what it
/// gives if it is an `@(...)`, for which `*self*` is the note. Reading a setting never acts. `#false` is blank.
pub fn own(conn: &Connection, note: &NoteOut, name: &str) -> Result<String, String> {
    let text = straight(plain(note, name));
    broken(&text, name, &note.title)?;
    let fail = |e: String| format!("`{name}` of \"{}\": {e}", note.title);
    let given = value(conn, note, &text, 0).map_err(fail)?;
    if !given.starts_with("@(") && !given.starts_with("{{") {
        return Ok(given);
    }
    // it read text that is written in the model's note, and means what it does there
    let model = match plain(note, FIELD_MODEL) {
        t if t.is_empty() => None,
        t => find_note_id(conn, &value(conn, note, t, 0).map_err(fail)?).ok().and_then(|id| load_note(conn, &id).transpose()).transpose()?,
    };
    let model = model.ok_or_else(|| fail("it gives an expression, and there is no model note to run it for".into()))?;
    let given = straight(&given);
    broken(&given, name, &model.title)?;
    let last = value(conn, &model, &given, 0).map_err(|e| format!("`{name}` of \"{}\": {e}", model.title))?;
    if expression(&last).is_some() {
        return Err(format!("`{name}` of \"{}\" gives an expression again", model.title));
    }
    Ok(last)
}

/// What a text of `note` comes to.
fn value(conn: &Connection, note: &NoteOut, text: &str, depth: usize) -> Result<String, String> {
    if depth > 8 {
        return Err("its transclusions go round, or too deep".into());
    }
    let text = straight(text);
    if let Some(expr) = expression(&text) {
        return run(conn, &note.id, expr);
    }
    let mut out = String::new();
    let mut rest: &str = &text;
    while let Some(at) = rest.find("{{") {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match transclusion(rest) {
            None => {
                out.push_str("{{");
                rest = &rest[2..];
            }
            Some(t) => {
                let t = t?;
                out.push_str(&transcluded(conn, note, rest, &t, depth)?);
                rest = &rest[t.len..];
            }
        }
    }
    out.push_str(rest);
    Ok(out.trim().to_string())
}

fn transcluded(conn: &Connection, note: &NoteOut, written: &str, t: &Transclusion, depth: usize) -> Result<String, String> {
    let other = match t.title(written) {
        None => None,
        Some(title) => Some(find_note_id(conn, title).ok().and_then(|id| load_note(conn, &id).transpose()).transpose()?.ok_or_else(|| format!("there is no note \"{title}\""))?),
    };
    let of = other.as_ref().unwrap_or(note);
    let prop = rana::markup::bind::canonical(if t.field.is_empty() { "content" } else { &t.field })?;
    crate::script::with_params(t.params.clone(), || match prop.strip_prefix("fields.") {
        Some(name) if !of.fields.iter().any(|f| f.name == name) => Err(format!("\"{}\" has no `{name}`", of.title)),
        Some(name) => {
            broken(&straight(plain(of, name)), name, &of.title)?;
            value(conn, of, plain(of, name), depth + 1)
        }
        // what every note has is text, and is not read again
        None => Ok(crate::markup::Vault::value(&ConnVault::new(conn), &of.id, &prop).unwrap_or_default().trim().to_string()),
    })
}

fn run(conn: &Connection, scope: &str, expr: &str) -> Result<String, String> {
    match crate::script::eval(expr, &ConnVault::new(conn), Some(scope))? {
        crate::script::Shown::Text(t) if matches!(t.trim(), "#false" | "#f") => Ok(String::new()),
        crate::script::Shown::Text(t) => Ok(t.trim().to_string()),
        crate::script::Shown::Page(_) => Err("a setting is a value, and this shows a page: read it with `note:read`".into()),
    }
}

/// A chat with each of its settings as what it comes to, its model's own where it says nothing. To read from, and not to save.
pub fn with_settings(conn: &Connection, note: &NoteOut) -> Result<NoteOut, String> {
    let mut fields: Vec<crate::note::FieldOut> = note.fields.iter().map(|f| crate::note::FieldOut::new(f.name.clone(), f.text.clone())).collect();
    let model = model_of(conn, note);
    for name in SETTINGS {
        let mut text = own(conn, note, name)?;
        if text.is_empty() {
            text = inherited(conn, note, model.as_ref(), name)?;
        }
        match fields.iter_mut().find(|f| f.name == name) {
            Some(f) => *f = crate::note::FieldOut::new(name.to_string(), text),
            None if text.is_empty() => {}
            None => fields.push(crate::note::FieldOut::new(name.to_string(), text)),
        }
    }
    Ok(NoteOut { id: note.id.clone(), title: note.title.clone(), content: note.content.clone(), content_type: note.content_type.clone(), media: note.media, tags: note.tags.clone(), fields, revision: note.revision, lock: note.lock, keyring: note.keyring.clone() })
}

/// What each blank setting of a chat (or of the chat template) comes to, for the field to show in grey: its model's own,
/// then Coqui's default, then who decides. A setting the note gives a value, and `model`, are left out.
pub fn inherited_settings(conn: &Connection, note: &NoteOut) -> Result<Vec<(String, String)>, String> {
    let settled = with_settings(conn, note)?;
    let mut out = Vec::new();
    for name in SETTINGS {
        if SPEC.contains(&name) || name == OLD_MMPROJ || !own(conn, note, name)?.is_empty() {
            continue;
        }
        let text = match name {
            FIELD_MMPROJ => match mmproj_of(&settled) {
                Ok(path) if path.is_empty() => "none".to_string(),
                Ok(path) => path,
                Err(e) => e,
            },
            _ => plain(&settled, name).to_string(),
        };
        let text = match (name, text.is_empty()) {
            (_, false) => text,
            ("thinking", _) => "on".into(),
            ("thinking-budget", _) => crate::llm::DEFAULT_THINKING_BUDGET.to_string(),
            ("save-thoughts", _) => "false".into(),
            ("reasoning-effort", _) => "the model's default".into(),
            _ => "llama.cpp's default".into(),
        };
        out.push((name.to_string(), text));
    }
    Ok(out)
}

/// `inherited_settings` of a chat or of the chat template, for its fields; nothing for another note, or in safe mode, where
/// what a setting says is not worked out.
#[tauri::command(async)]
pub fn chat_inherited_settings(state: crate::session::VaultState, note_id: String) -> Result<Vec<(String, String)>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(crate::note::no_vault)?;
    let Some(note) = load_note(&session.conn, &note_id)? else { return Ok(vec![]) };
    if session.safe_mode || !(note.content_type == crate::content_type::LLM || note.title == crate::llm::CHAT_TEMPLATE) {
        return Ok(vec![]);
    }
    inherited_settings(&session.conn, &note)
}

// ---- which model ----

/// The model a chat runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub path: String,
    pub unload_after: Option<Duration>,
    /// False: it is loaded when a chat of it is opened, and not at its first question.
    pub lazy: bool,
}

fn full_path(text: &str) -> Option<String> {
    let p = expand_tilde(text);
    Path::new(&p).is_absolute().then_some(p)
}

fn is_model(note: &NoteOut) -> bool {
    !plain(note, FIELD_FILE).is_empty()
}

/// What a chat says of its model: a title, or a path.
pub fn spec_of(chat: &NoteOut) -> &str {
    SPEC.into_iter().map(|f| plain(chat, f)).find(|t| !t.is_empty()).unwrap_or("")
}

/// The chats, and the templates of chats, that name the model `old`, after its note is renamed.
pub fn rename(conn: &Connection, old: &str, new: &str) -> Result<(), String> {
    let naming = "name IN (?1, ?2, ?3) AND trim(value_text, ' \"') = ?4
        AND note_id IN (SELECT id FROM notes WHERE content_type IN (?5, ?6))";
    let of = rusqlite::params![SPEC[0], SPEC[1], SPEC[2], old, crate::content_type::LLM, crate::content_type::TEMPLATE];
    conn.execute(&format!("UPDATE notes SET revision = revision + 1 WHERE id IN (SELECT note_id FROM note_field WHERE {naming})"), of)
        .map_err(|e| e.to_string())?;
    let with = rusqlite::params![SPEC[0], SPEC[1], SPEC[2], old, crate::content_type::LLM, crate::content_type::TEMPLATE, new];
    conn.execute(&format!("UPDATE note_field SET value_text = ?7 WHERE {naming}"), with).map_err(|e| e.to_string())?;
    Ok(())
}

/// What a model that does not answer is for instead.
fn cannot_chat(note: &NoteOut) -> Option<String> {
    let caps: Vec<&str> = plain(note, "capabilities").split([' ', ',']).filter(|c| !c.is_empty()).collect();
    (!caps.contains(&"chat") && (caps.contains(&"embed") || caps.contains(&"projector"))).then(|| caps.join(" "))
}

/// The model in the file at `path`, made a note if it has none, for the chat or template `note_id`. All of it or none.
pub fn set_model(conn: &Connection, note_id: &str, path: &str) -> Result<NoteOut, String> {
    let scope = crate::note::Scope::begin(conn)?;
    let model = load_note(conn, &import(conn, path)?)?.ok_or_else(|| "that note is gone".to_string())?;
    exists(of_note(conn, &model)?)?;
    let saved = crate::note::bind_set(conn, note_id, "fields.model", &model.title)?;
    scope.commit()?;
    Ok(saved)
}

/// The model of a chat (as `with_settings` gives it): the model note it names, or the file at a full path.
pub fn choose(conn: &Connection, chat: &NoteOut) -> Result<Choice, String> {
    let spec = spec_of(chat);
    if spec.is_empty() {
        return Err("no model set: put the title of a model's note in this chat's `model`. Run :model-setup to choose one.".into());
    }
    let choice = match find_note_id(conn, spec).ok().and_then(|id| load_note(conn, &id).transpose()).transpose()? {
        Some(note) => of_note(conn, &note)?,
        None => Choice {
            path: full_path(spec).ok_or_else(|| format!("model file not found: \"{spec}\" is not the title of a model's note, nor the full path of a file"))?,
            unload_after: None,
            lazy: true,
        },
    };
    exists(choice)
}

fn exists(choice: Choice) -> Result<Choice, String> {
    if Path::new(&choice.path).is_file() {
        Ok(choice)
    } else {
        Err(format!("model file not found: {}", choice.path))
    }
}

/// The model of a model's note.
pub fn of_note(conn: &Connection, note: &NoteOut) -> Result<Choice, String> {
    if !is_model(note) {
        return Err(format!("\"{}\" is not a model's note: it has no `{FIELD_FILE}`", note.title));
    }
    if let Some(caps) = cannot_chat(note) {
        return Err(format!("\"{}\" is not a model that answers: its `capabilities` are {caps}", note.title));
    }
    let path = own(conn, note, FIELD_PATH)?;
    let path = full_path(&path).ok_or_else(|| format!("model file not found: `{FIELD_PATH}` of \"{}\" must be the full path of its file, and is \"{path}\"", note.title))?;
    let lazy = !matches!(own(conn, note, FIELD_LAZY)?.to_ascii_lowercase().as_str(), "false" | "off" | "no" | "0" | "#f");
    Ok(Choice { path, unload_after: seconds(&own(conn, note, FIELD_UNLOAD)?)?, lazy })
}

/// The model new chats are set to, if there is one.
pub fn of_new_chats(conn: &Connection) -> Option<Choice> {
    let id = find_note_id(conn, crate::llm::CHAT_TEMPLATE).ok()?;
    let template = load_note(conn, &id).ok()??;
    let only = NoteOut { fields: template.fields.into_iter().filter(|f| [FIELD_MODEL, "coqui:llm-model"].contains(&f.name.as_str())).collect(), ..template };
    choose(conn, &with_settings(conn, &only).ok()?).ok()
}

/// The projector of a chat (as `with_settings` gives it), or blank: `none` is that the chat takes no pictures, whatever its
/// model's note says.
pub fn mmproj_of(chat: &NoteOut) -> Result<String, String> {
    let spec = [FIELD_MMPROJ, OLD_MMPROJ].into_iter().map(|f| plain(chat, f)).find(|t| !t.is_empty()).unwrap_or("");
    if spec.is_empty() || spec.eq_ignore_ascii_case("none") {
        return Ok(String::new());
    }
    match full_path(spec) {
        Some(p) if Path::new(&p).is_file() => Ok(p),
        Some(p) => Err(format!("mmproj file not found: {p}")),
        None => Err(format!("mmproj file not found: `{FIELD_MMPROJ}` must be one full path, and is \"{spec}\"")),
    }
}

/// How a chat (as `with_settings` gives it) has the model choose its words; what is blank is left to the default.
pub fn sampling_of(chat: &NoteOut) -> Result<SamplerOverrides, String> {
    fn number<T: std::str::FromStr>(chat: &NoteOut, name: &str) -> Result<Option<T>, String> {
        let t = plain(chat, name);
        if t.is_empty() {
            return Ok(None);
        }
        t.parse::<T>().ok().or_else(|| t.strip_suffix(".0")?.parse().ok()).map(Some).ok_or_else(|| format!("`{name}` is a number, and not \"{t}\""))
    }
    let finite = |name: &str| match number::<f32>(chat, name)? {
        Some(n) if !n.is_finite() || n < 0.0 && !name.ends_with("-penalty") => Err(format!("`{name}` cannot be {n}")),
        n => Ok(n),
    };
    Ok(SamplerOverrides {
        temperature: finite("temperature")?,
        top_p: finite("top-p")?,
        top_k: number(chat, "top-k")?,
        min_p: finite("min-p")?,
        repeat_penalty: finite("repeat-penalty")?,
        frequency_penalty: finite("frequency-penalty")?,
        presence_penalty: finite("presence-penalty")?,
        typical: finite("typical-p")?,
        seed: number(chat, "seed")?,
        ..Default::default()
    })
}

// ---- a chat template from before ----

/// What the chat template was shipped with before chats named a model's note.
const OLD_TEMPLATE: [(&str, &str); 4] = [
    ("coqui:llm-model", "Qwen3.8-27B-MPOA-heretic.Q6_K.gguf"),
    (FIELD_MMPROJ, "Qwen3.8-27B-MPOA-heretic.mmproj-f16.gguf"),
    ("context-window", "16384"),
    ("max-tokens", "8192"),
];

/// What it was shipped with before a blank setting was the model's own.
const READ_TEMPLATE: [(&str, &str); 8] = [
    (FIELD_MMPROJ, "@(or (note:read (note:read :model) :mmproj-model) \"\")"),
    (FIELD_CONTEXT_WINDOW, "@(or (note:read (note:read :model) :context-window) 16384)"),
    (FIELD_MAX_TOKENS, "@(or (note:read (note:read :model) :max-tokens) 8192)"),
    ("temperature", "@(or (note:read (note:read :model) :temperature) \"\")"),
    ("top-p", "@(or (note:read (note:read :model) :top-p) \"\")"),
    ("top-k", "@(or (note:read (note:read :model) :top-k) \"\")"),
    ("min-p", "@(or (note:read (note:read :model) :min-p) \"\")"),
    ("repeat-penalty", "@(or (note:read (note:read :model) :repeat-penalty) \"\")"),
];

/// The mark that a vault's chat template was brought up to date.
pub(crate) const TEMPLATE_MIGRATED: &str = "migrated:chat-settings";

pub fn template_migrated(conn: &Connection) -> Result<bool, String> {
    // a vault older than `app_data` has had nothing of the kind
    let kept: bool = conn
        .query_row("SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'app_data'", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    Ok(kept && crate::app_data::get(conn, crate::app_data::BUILTIN, TEMPLATE_MIGRATED)?.is_some())
}

/// Bring the chat template of an older vault to what a new chat has now: a `model`, and the rest the model's own. Only what
/// is still as it was shipped is taken out: a value someone chose stays. Chats are left alone. Done once to a vault, so what
/// is changed after is not put back.
pub fn migrate_template(conn: &Connection) -> Result<bool, String> {
    const FIRST: &str = "migrated:chat-model";
    const DONE: &str = TEMPLATE_MIGRATED;
    let marked = |key: &str| crate::app_data::get(conn, crate::app_data::BUILTIN, key).map(|v| v.is_some());
    if marked(DONE)? {
        return Ok(false);
    }
    let note = load_note(conn, "builtin:template-chat")?.filter(|n| n.content_type == crate::content_type::TEMPLATE);
    // the note and the mark that it is done are kept together, or neither is
    let scope = crate::note::Scope::begin(conn)?;
    let mut changed = false;
    if let Some(note) = note {
        let has_model = note.fields.iter().any(|f| f.name == FIELD_MODEL);
        // a number put in by hand, where there is a `model`, is a choice even if it is the old one
        let oldest = !has_model && !marked(FIRST)?;
        let shipped = |f: &crate::note::FieldOut| {
            READ_TEMPLATE.contains(&(f.name.as_str(), f.text.trim())) || (oldest && OLD_TEMPLATE.contains(&(f.name.as_str(), plain(&note, &f.name))))
        };
        let mut fields: Vec<FieldIn> = note.fields.iter().filter(|f| !shipped(f)).map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect();
        changed = fields.len() != note.fields.len() || !has_model;
        if !has_model {
            fields.push(FieldIn { name: FIELD_MODEL.into(), text: String::new() });
        }
        if changed {
            write_note(conn, &NoteIn { id: note.id, title: note.title, content: note.content, content_type: note.content_type, tags: note.tags, fields })?;
        }
    }
    crate::app_data::set(conn, crate::app_data::BUILTIN, DONE, "1")?;
    scope.commit()?;
    Ok(changed)
}

/// The mark that a vault's chat template was given every field a chat reads.
const FIELDS_LISTED: &str = "migrated:chat-fields-listed";

/// Give an older vault's chat template each field of `llm::CHAT_FIELDS` it lacks, with its default, so that it shows what a
/// chat can be set to. A field it has keeps its value. Done once to a vault, so a field taken off after is not put back.
pub fn list_template_fields(conn: &Connection) -> Result<bool, String> {
    if crate::app_data::get(conn, crate::app_data::BUILTIN, FIELDS_LISTED)?.is_some() {
        return Ok(false);
    }
    let note = load_note(conn, "builtin:template-chat")?.filter(|n| n.content_type == crate::content_type::TEMPLATE);
    let scope = crate::note::Scope::begin(conn)?;
    let mut changed = false;
    if let Some(note) = note {
        let mut fields: Vec<FieldIn> = note.fields.iter().map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect();
        for (name, text) in crate::llm::CHAT_FIELDS {
            if !fields.iter().any(|f| f.name == *name) {
                fields.push(FieldIn { name: name.to_string(), text: text.to_string() });
                changed = true;
            }
        }
        if changed {
            write_note(conn, &NoteIn { id: note.id, title: note.title, content: note.content, content_type: note.content_type, tags: note.tags, fields })?;
        }
    }
    crate::app_data::set(conn, crate::app_data::BUILTIN, FIELDS_LISTED, "1")?;
    scope.commit()?;
    Ok(changed)
}

// ---- importing ----

/// A header's text as one line, short: it is whatever the file's maker wrote.
fn line(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(200).collect::<String>().trim().to_string()
}

/// `name-00002-of-00003.gguf` as its name, and how many there are.
fn part(file: &str) -> Option<(&str, &str)> {
    let stem = file.get(..file.len().checked_sub(5)?)?;
    let (rest, total) = stem.rsplit_once("-of-")?;
    let (name, n) = rest.rsplit_once('-')?;
    let number = |t: &str| t.len() == 5 && t.bytes().all(|b| b.is_ascii_digit());
    (number(total) && number(n)).then_some((name, total))
}

/// A model in several files is the first of them.
fn first_part(path: &str) -> String {
    let p = Path::new(path);
    match p.file_name().and_then(|f| f.to_str()).and_then(part) {
        Some((name, total)) => p.with_file_name(format!("{name}-00001-of-{total}.gguf")).to_string_lossy().into_owned(),
        None => path.to_string(),
    }
}

/// The model's note whose file is at `path`.
pub fn with_path(conn: &Connection, path: &str) -> Result<Option<(String, String)>, String> {
    conn.query_row(
        "SELECT n.id, n.title FROM notes n JOIN note_field p ON p.note_id = n.id AND p.name = ?1 AND p.value_text = ?2
         WHERE EXISTS (SELECT 1 FROM note_field f WHERE f.note_id = n.id AND f.name = ?3) ORDER BY n.created LIMIT 1",
        [FIELD_PATH, &first_part(path), FIELD_FILE],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .map_err(|e| e.to_string())
}

/// What a header says, as the fields of a model's note.
pub(crate) fn fields_of(path: &str, h: &Header) -> Vec<FieldIn> {
    let file = Path::new(path).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let caps = h.capabilities();
    let mut out = vec![(FIELD_FILE, file), (FIELD_PATH, path.to_string())];
    let mut add = |name, text: Option<String>| out.extend(text.filter(|t| !t.is_empty()).map(|t| (name, t)));
    add("quantization", h.quantization().map(str::to_string));
    add("architecture", h.text("general.architecture").map(line));
    add("parameters", h.text("general.size_label").map(line));
    add("capabilities", Some(caps.join(" ")));
    add("file-size", std::fs::metadata(path).ok().map(|m| m.len().to_string()));
    add("context-max", h.context_length().map(|n| n.to_string()));
    // what its chats begin with; a model that does not chat has none of it
    if !h.is_projector() && !caps.contains(&"embed") {
        let window = i64::from(crate::llm::DEFAULT_CONTEXT_WINDOW);
        add("context-window", Some(h.context_length().unwrap_or(window).min(window).to_string()));
        add("max-tokens", Some(crate::llm::DEFAULT_MAX_TOKENS.to_string()));
        for (name, key) in [("temperature", "temp"), ("top-p", "top_p"), ("top-k", "top_k"), ("min-p", "min_p"), ("repeat-penalty", "penalty_repeat")] {
            add(name, h.float(&format!("general.sampling.{key}")).map(|n| n.to_string()));
        }
        out.extend([(FIELD_MMPROJ, String::new()), (FIELD_LAZY, "true".into()), (FIELD_UNLOAD, String::new())]);
    }
    out.into_iter().map(|(name, text)| FieldIn { name: name.into(), text }).collect()
}

pub(crate) fn titled(path: &str, h: &Header) -> String {
    match h.name().map(line).filter(|t| !t.is_empty()) {
        // a projector's header has its model's own name, which is the model's to take
        Some(name) if h.is_projector() => format!("{name} mmproj"),
        Some(name) => name,
        None => Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
    }
}

/// The full path of a model's file, of its first part when it is several.
pub fn file_path(path: &str) -> Result<String, String> {
    full_path(path).map(|p| first_part(&p)).ok_or_else(|| format!("a model is imported by the full path of its file, not {path}"))
}

/// The id of the note for the model at `path`: the one there is, or a new one.
pub fn import(conn: &Connection, path: &str) -> Result<String, String> {
    import_as(conn, path, None)
}

/// `import`, with the title a new note is given instead of the one in the header.
pub fn import_as(conn: &Connection, path: &str, title: Option<&str>) -> Result<String, String> {
    let path = full_path(path).ok_or_else(|| format!("a model is imported by the full path of its file, not {path}"))?;
    if let Some((id, _)) = with_path(conn, &path)? {
        return Ok(id);
    }
    let path = first_part(&path);
    let h = Header::read(Path::new(&path))?;
    let id = uuid::Uuid::new_v4().to_string();
    write_note(
        conn,
        &NoteIn {
            id: id.clone(),
            title: crate::import::free_title(conn, &title.map_or_else(|| titled(&path, &h), str::to_string))?,
            content: String::new(),
            content_type: crate::content_type::NOTE.to_string(),
            tags: vec!["gguf".into()],
            fields: fields_of(&path, &h),
        },
    )?;
    Ok(id)
}

/// A model's file in the viewer: what its header says.
pub fn view(path: &str) -> Result<String, String> {
    let path = first_part(path);
    let h = Header::read(Path::new(&path))?;
    let mut html = String::from("<h1>");
    rana::node::escape(&titled(&path, &h), &mut html);
    html.push_str("</h1><table><tbody>");
    for f in fields_of(&path, &h).into_iter().filter(|f| !f.text.is_empty()) {
        html.push_str("<tr><td>");
        rana::node::escape(&f.name, &mut html);
        html.push_str("</td><td>");
        rana::node::escape(&f.text, &mut html);
        html.push_str("</td></tr>");
    }
    html.push_str("</tbody></table>");
    Ok(html)
}

// ---- in memory ----

static POOL: Pool<Model> = Pool::new();

/// Why the last load of each model failed.
fn failures() -> &'static Mutex<HashMap<String, String>> {
    static F: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    F.get_or_init(Default::default)
}

fn failed(path: &str, why: Option<String>) {
    let mut f = failures().lock().unwrap_or_else(|p| p.into_inner());
    match why {
        Some(w) => f.insert(path.to_string(), w),
        None => f.remove(path),
    };
}

/// When the app starts: let idle models go, and tell the page of each change.
pub fn init<R: Runtime>(app: AppHandle<R>) {
    POOL.start(Some(Box::new(move || {
        let _ = app.emit("model:changed", ());
    })));
}

/// How many times, for tests.
#[cfg(test)]
pub static FORGOTTEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The vault closed: its models go with it, or when the answer being written is done.
pub fn forget() {
    #[cfg(test)]
    FORGOTTEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    POOL.unload(None);
}

pub(crate) fn start_backend() {
    static BACKEND: OnceLock<teke::Backend> = OnceLock::new();
    let _ = BACKEND.get_or_init(teke::Backend::init);
}

/// The model in memory, loaded if it is not.
pub fn take(choice: &Choice) -> Result<Lease<Model>, String> {
    let path = &choice.path;
    let _wanted = crate::llm::make_way(path);
    POOL.take(path, choice.unload_after, || {
        start_backend();
        let loaded = Model::load(Path::new(path), &teke::Config::default().model).map_err(|e| format!("failed to load model {path}: {e}"));
        failed(path, loaded.as_ref().err().cloned());
        loaded
    })
}

/// `unloaded`, `loading`, `loaded`, `busy`, or `failed` and why.
pub fn status(path: &str) -> String {
    let path = expand_tilde(path);
    match POOL.status(&path) {
        Status::Unloaded => match failures().lock().unwrap_or_else(|p| p.into_inner()).get(&path) {
            Some(why) => format!("failed: {why}"),
            None => Status::Unloaded.name().into(),
        },
        s => s.name().into(),
    }
}

fn load_in_background(choice: Choice) {
    std::thread::spawn(move || {
        if let Err(e) = take(&choice) {
            eprintln!("{e}");
        }
    });
}

/// `(model:load! "Title")`: asks for it, and does not wait.
pub fn load_later(path: &str, unload_after: &str) -> Result<bool, String> {
    let path = full_path(path).ok_or_else(|| format!("`{FIELD_PATH}` must be a full path, and is \"{path}\""))?;
    load_in_background(exists(Choice { path, unload_after: seconds(unload_after)?, lazy: true })?);
    Ok(true)
}

pub fn unload(path: &str) {
    let path = expand_tilde(path);
    failed(&path, None);
    crate::llm::let_go(&path);
    POOL.unload(Some(&path));
}

fn note_choice(state: &AppState, note_id: &str) -> Result<Choice, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(crate::note::no_vault)?;
    let note = load_note(&session.conn, note_id)?.ok_or_else(|| "that note is gone".to_string())?;
    if is_model(&note) {
        return of_note(&session.conn, &note);
    }
    if crate::content_type::is_llm(&note.content_type) {
        return choose(&session.conn, &with_settings(&session.conn, &note)?);
    }
    Err(format!("\"{}\" is not a model's note", note.title))
}

/// The button in the Chats panel: this file is the model of new chats.
#[tauri::command(async)]
pub fn set_chat_model(state: crate::session::VaultState, note_id: String, path: String) -> Result<NoteOut, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(crate::note::no_vault)?;
    set_model(&session.conn, &note_id, &path)
}

#[tauri::command(async)]
pub fn model_status(state: crate::session::VaultState, note_id: String) -> Result<String, String> {
    note_choice(&state, &note_id).map(|c| status(&c.path))
}

#[tauri::command]
pub async fn model_load(state: crate::session::VaultState, note_id: String) -> Result<String, String> {
    let choice = exists(note_choice(&state, &note_id)?)?;
    tauri::async_runtime::spawn_blocking(move || take(&choice).map(|_| status(&choice.path))).await.map_err(|e| format!("the model was not loaded: {e}"))?
}

#[tauri::command(async)]
pub fn model_unload(state: crate::session::VaultState, note_id: String) -> Result<String, String> {
    let c = note_choice(&state, &note_id)?;
    unload(&c.path);
    Ok(status(&c.path))
}

/// A model's note as Settings shows it: the note, whether its file is where it says, and how it is in memory.
#[derive(serde::Serialize)]
pub struct Listed {
    pub note: NoteOut,
    /// Its file is there.
    pub found: bool,
    /// `unloaded`, `loading`, `loaded`, `busy`, or why it failed.
    pub status: String,
    /// A model that answers, as opposed to a projector or one that only embeds.
    pub chats: bool,
}

/// Every model's note, by title.
pub fn models_in(conn: &Connection) -> Result<Vec<Listed>, String> {
    let ids: Vec<String> = conn
        .prepare("SELECT n.id FROM notes n WHERE EXISTS (SELECT 1 FROM note_field f WHERE f.note_id = n.id AND f.name = ?1) ORDER BY lower(n.title), n.title")
        .map_err(|e| e.to_string())?
        .query_map([FIELD_FILE], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for id in ids {
        let Some(note) = load_note(conn, &id)? else { continue };
        let path = full_path(plain(&note, FIELD_PATH)).unwrap_or_default();
        let found = !path.is_empty() && Path::new(&path).is_file();
        let chats = cannot_chat(&note).is_none();
        out.push(Listed { status: if path.is_empty() { "unloaded".into() } else { status(&path) }, found, chats, note });
    }
    Ok(out)
}

#[tauri::command(async)]
pub fn model_list(state: crate::session::VaultState) -> Result<Vec<Listed>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(crate::note::no_vault)?;
    models_in(&session.conn)
}

/// A chat was opened: a model that says `lazy-load: false` is loaded now. A chat with no model is not an error here.
#[tauri::command(async)]
pub fn model_prepare(state: crate::session::VaultState, note_id: String) {
    if let Ok(c) = note_choice(&state, &note_id) {
        if !c.lazy && POOL.status(&c.path) == Status::Unloaded {
            load_in_background(c);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::gguf::{made, Value};

    struct Dir(std::path::PathBuf);
    impl Dir {
        fn new() -> Dir {
            let d = std::env::temp_dir().join(format!("coqui-models-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn file(&self, name: &str, keys: &[(&str, Value)]) -> String {
            let p = self.0.join(name);
            std::fs::write(&p, made::bytes(keys)).unwrap();
            p.to_string_lossy().into_owned()
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn t(s: &str) -> Value {
        Value::Text(s.into())
    }

    fn vault() -> Connection {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        conn
    }

    fn chat_model(dir: &Dir, name: &str) -> String {
        dir.file(name, &[
            ("general.name", t("Gemma")),
            ("general.architecture", t("g")),
            ("g.context_length", Value::Int(8192)),
            ("general.file_type", Value::Int(15)),
            ("tokenizer.chat_template", t("tools")),
            ("general.sampling.temp", Value::Float(0.7)),
            ("general.sampling.top_k", Value::Int(64)),
        ])
    }

    fn set(conn: &Connection, id: &str, name: &str, text: &str) {
        let n = load_note(conn, id).unwrap().unwrap();
        let mut fields: Vec<FieldIn> = n.fields.into_iter().filter(|f| f.name != name).map(|f| FieldIn { name: f.name, text: f.text }).collect();
        fields.push(FieldIn { name: name.into(), text: text.into() });
        write_note(conn, &NoteIn { id: n.id, title: n.title, content: n.content, content_type: n.content_type, tags: n.tags, fields }).unwrap();
    }

    fn settled(conn: &Connection, id: &str) -> NoteOut {
        with_settings(conn, &load_note(conn, id).unwrap().unwrap()).unwrap()
    }

    #[test]
    fn models_are_listed_for_settings_and_are_not_the_users_notes() {
        let conn = vault();
        let dir = Dir::new();
        let id = import(&conn, &chat_model(&dir, "g.gguf")).unwrap();
        let eye = import(&conn, &dir.file("eye.gguf", &[("general.name", t("Gemma")), ("general.type", t("mmproj"))])).unwrap();
        let listed = models_in(&conn).unwrap();
        let row = |id: &str| listed.iter().find(|m| m.note.id == id).unwrap();
        assert_eq!(listed.len(), 2);
        assert!(row(&id).found && row(&id).chats && row(&id).status == "unloaded");
        assert!(!row(&eye).chats, "a projector does not answer");
        // gone from where it was, it says so
        std::fs::remove_file(dir.0.join("g.gguf")).unwrap();
        assert!(!models_in(&conn).unwrap().iter().find(|m| m.note.id == id).unwrap().found);
        // they are the app's data: not in the Notes panel, nor found by search
        let internal = crate::builtin::internal_ids(&conn).unwrap();
        assert!(internal.contains(&id) && internal.contains(&eye));
        assert!(!crate::notes_panel::list_in(&conn, "title", false, true).unwrap().iter().any(|n| n.id == id));
        assert!(!crate::search::search_in(&conn, "Gemma", 10, false).unwrap().iter().any(|h| h.id == id || h.id == eye));
    }

    #[test]
    fn a_model_is_imported_once_as_a_note_of_its_header_and_its_file_is_left_alone() {
        let (conn, dir) = (vault(), Dir::new());
        let path = chat_model(&dir, "gemma.gguf");
        let before = std::fs::read(&path).unwrap();
        let note = crate::import::import_file_in(&conn, &path, 1, 1).unwrap();
        assert_eq!((note.title.as_str(), plain(&note, FIELD_FILE), plain(&note, FIELD_PATH)), ("Gemma", "gemma.gguf", path.as_str()));
        assert_eq!((plain(&note, "quantization"), plain(&note, "context-max"), plain(&note, "context-window")), ("Q4_K_M", "8192", "8192"));
        assert_eq!((plain(&note, "temperature"), plain(&note, "top-k"), plain(&note, FIELD_LAZY)), ("0.7", "64", "true"));
        assert_eq!(plain(&note, "capabilities"), "chat tools");
        assert_eq!(crate::import::import_file_in(&conn, &path, 1, 1).unwrap().id, note.id);
        assert_eq!(crate::import::kept_of(&conn, &path, 1, 1).unwrap().unwrap().id, note.id);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        // another file of the same name has a title of its own
        let other = crate::import::import_file_in(&conn, &chat_model(&dir, "b.gguf"), 1, 1).unwrap();
        assert_eq!(other.title, "Gemma (2)");
        assert!(import(&conn, "gemma.gguf").unwrap_err().contains("full path"));
    }

    #[test]
    fn a_model_in_parts_is_one_note_for_its_first() {
        let (conn, dir) = (vault(), Dir::new());
        let second = dir.file("m-00002-of-00002.gguf", &[]);
        assert!(import(&conn, &second).is_err(), "the first part is not there");
        let first = chat_model(&dir, "m-00001-of-00002.gguf");
        let id = import(&conn, &second).unwrap();
        assert_eq!(import(&conn, &first).unwrap(), id);
        assert_eq!(plain(&load_note(&conn, &id).unwrap().unwrap(), FIELD_PATH), first);
    }

    #[test]
    fn a_header_is_shown_and_kept_as_text() {
        let (conn, dir) = (vault(), Dir::new());
        let path = dir.file("x.gguf", &[("general.name", t("<img src=x>\n\"bad\"")), ("general.architecture", t("a\nb"))]);
        let html = view(&path).unwrap();
        assert!(!html.contains("<img"), "{html}");
        let n = load_note(&conn, &import(&conn, &path).unwrap()).unwrap().unwrap();
        assert!(!n.title.contains('\n') && !n.title.contains('"'), "{}", n.title);
        assert_eq!(plain(&n, "architecture"), "a b");
    }

    #[test]
    fn a_chat_takes_its_settings_from_its_models_note_or_the_default() {
        let (conn, dir) = (vault(), Dir::new());
        let path = chat_model(&dir, "gemma.gguf");
        let model = import(&conn, &path).unwrap();
        let chat = crate::llm::open_chat_in(&conn).unwrap().id;
        assert!(choose(&conn, &settled(&conn, &chat)).unwrap_err().starts_with("no model set"));
        set(&conn, &chat, FIELD_MODEL, "Gemma");
        set(&conn, &model, FIELD_UNLOAD, "2.5");
        let c = settled(&conn, &chat);
        assert_eq!((plain(&c, "context-window"), plain(&c, "max-tokens"), plain(&c, FIELD_MMPROJ)), ("8192", "8192", ""));
        assert_eq!(choose(&conn, &c).unwrap(), Choice { path: path.clone(), unload_after: Some(Duration::from_millis(2500)), lazy: true });
        let s = sampling_of(&c).unwrap();
        assert_eq!((s.temperature, s.top_k, s.top_p), (Some(0.7), Some(64), None));
        // the model's note lets a setting go: the default is used
        let n = load_note(&conn, &model).unwrap().unwrap();
        let fields = n.fields.into_iter().filter(|f| f.name != "context-window").map(|f| FieldIn { name: f.name, text: f.text }).collect();
        write_note(&conn, &NoteIn { id: n.id, title: n.title, content: n.content, content_type: n.content_type, tags: n.tags, fields }).unwrap();
        assert_eq!(plain(&settled(&conn, &chat), "context-window"), "32768");
        // the note itself still leaves it blank
        assert_eq!(plain(&load_note(&conn, &chat).unwrap().unwrap(), "context-window"), "");
        // a full path has no note, and so the defaults
        set(&conn, &chat, FIELD_MODEL, &path);
        let c = settled(&conn, &chat);
        assert_eq!((plain(&c, "context-window"), choose(&conn, &c).unwrap().path), ("32768", path));
    }

    #[test]
    fn a_file_is_a_full_path_and_is_never_looked_up() {
        let (conn, dir) = (vault(), Dir::new());
        let path = chat_model(&dir, "gemma.gguf");
        let chat = crate::llm::open_chat_in(&conn).unwrap().id;
        for bare in ["gemma.gguf", "gemma", "./gemma.gguf"] {
            set(&conn, &chat, FIELD_MODEL, bare);
            let e = choose(&conn, &settled(&conn, &chat)).unwrap_err();
            assert!(e.starts_with("model file not found") && e.contains("full path"), "{e}");
            assert!(crate::chat_jobs::is_model_missing(&e));
            set(&conn, &chat, FIELD_MMPROJ, bare);
            assert!(mmproj_of(&settled(&conn, &chat)).unwrap_err().contains("full path"));
        }
        // a note of the model whose `path` is a name is no better
        let model = import(&conn, &path).unwrap();
        set(&conn, &model, FIELD_PATH, "gemma.gguf");
        set(&conn, &chat, FIELD_MODEL, "Gemma");
        assert!(choose(&conn, &settled(&conn, &chat)).unwrap_err().contains("full path"));
        // the old names of the field are read, and a full path in them still works
        set(&conn, &chat, FIELD_MODEL, "");
        set(&conn, &chat, "coqui:llm-model", &path);
        assert_eq!(choose(&conn, &settled(&conn, &chat)).unwrap().path, path);
    }

    #[test]
    fn a_models_note_may_say_its_projector_by_an_expression_of_its_own() {
        let (conn, dir) = (vault(), Dir::new());
        let model = import(&conn, &chat_model(&dir, "gemma.gguf")).unwrap();
        let eye = dir.file("eye.gguf", &[("general.name", t("Eye")), ("general.type", t("mmproj")), ("clip.has_vision_encoder", Value::Bool(true))]);
        import(&conn, &eye).unwrap();
        let chat = crate::llm::open_chat_in(&conn).unwrap().id;
        set(&conn, &chat, FIELD_MODEL, "Gemma");
        set(&conn, &model, "eyes", "Eye mmproj");
        set(&conn, &model, FIELD_MMPROJ, "@(note:read (note:read :eyes) :path)");
        assert_eq!(mmproj_of(&settled(&conn, &chat)).unwrap(), eye);
        // a projector is not a model to ask
        set(&conn, &chat, FIELD_MODEL, "Eye mmproj");
        assert!(choose(&conn, &settled(&conn, &chat)).unwrap_err().contains("projector"));
    }

    #[test]
    fn an_expression_with_curly_quotes_is_read_and_kept_as_if_they_were_straight() {
        let (conn, dir) = (vault(), Dir::new());
        let model = import(&conn, &chat_model(&dir, "gemma.gguf")).unwrap();
        let chat = crate::llm::open_chat_in(&conn).unwrap();
        set(&conn, &chat.id, FIELD_MODEL, "Gemma");
        let eye = dir.file("eye.gguf", &[("general.name", t("Eye")), ("general.type", t("mmproj"))]);
        import(&conn, &eye).unwrap();
        for curly in ["@(note:read \"Eye mmproj\u{201d} :path)", "@(note:read \u{201c}Eye mmproj\u{201d} \u{2019}path)"] {
            set(&conn, &model, FIELD_MMPROJ, curly);
            let kept = plain(&load_note(&conn, &model).unwrap().unwrap(), FIELD_MMPROJ).to_string();
            assert!(!kept.contains(CURLY), "{kept}");
            assert_eq!(mmproj_of(&settled(&conn, &chat.id)).unwrap(), eye, "{kept}");
        }
        // one that was kept curly before
        let curly = "@(note:read \u{201c}Eye mmproj\u{201d} :path)";
        for id in [&model, &chat.id] {
            conn.execute("UPDATE note_field SET value_text = ?1 WHERE note_id = ?2 AND name = 'mmproj-model'", [curly, id]).unwrap();
            assert_eq!(mmproj_of(&settled(&conn, &chat.id)).unwrap(), eye);
        }
        // text that is not an expression keeps its quotes
        set(&conn, &chat.id, "motto", "\u{201c}Know thyself\u{201d} @(x)");
        assert_eq!(plain(&load_note(&conn, &chat.id).unwrap().unwrap(), "motto"), "\u{201c}Know thyself\u{201d} @(x)");
        let fails = || with_settings(&conn, &load_note(&conn, &chat.id).unwrap().unwrap()).unwrap_err();
        set(&conn, &chat.id, FIELD_MMPROJ, "@(note:read \"Eye\" :path");
        assert!(fails().contains("not closed"), "{}", fails());
        set(&conn, &chat.id, FIELD_MMPROJ, "@(note:read \"Eye\" :path) too");
        assert!(fails().contains("more text after"), "{}", fails());
    }

    #[test]
    fn a_setting_that_fails_says_so_and_one_never_acts() {
        let conn = vault();
        let chat = crate::llm::open_chat_in(&conn).unwrap().id;
        set(&conn, &chat, "max-tokens", "@(car 1)");
        let e = with_settings(&conn, &load_note(&conn, &chat).unwrap().unwrap()).unwrap_err();
        assert!(e.contains("max-tokens"), "{e}");
        set(&conn, &chat, "max-tokens", "@(__model-unload! \"/x\")");
        let e = with_settings(&conn, &load_note(&conn, &chat).unwrap().unwrap()).unwrap_err();
        assert!(e.contains(crate::script::MAY_NOT_ACT), "{e}");
        set(&conn, &chat, "max-tokens", "8192");
        set(&conn, &chat, "temperature", "hot");
        assert!(sampling_of(&settled(&conn, &chat)).unwrap_err().contains("temperature"));
    }

    #[test]
    fn a_script_may_ask_how_a_model_is_and_only_an_acting_one_may_load_it() {
        let (conn, dir) = (vault(), Dir::new());
        import(&conn, &chat_model(&dir, "gemma.gguf")).unwrap();
        let v = ConnVault::new(&conn);
        let text = |s: &str, acts: bool| match if acts { crate::script::eval_acting(s, &v, None) } else { crate::script::eval(s, &v, None) } {
            Ok(crate::script::Shown::Text(t)) => t,
            other => format!("{other:?}"),
        };
        assert_eq!(text("(model:status \"Gemma\")", false), "unloaded");
        assert_eq!(text("(if (model:loaded? \"Gemma\") \"yes\" \"no\")", false), "no");
        for act in ["(model:load! \"Gemma\")", "(model:unload! \"Gemma\")"] {
            assert!(text(act, false).contains(crate::script::MAY_NOT_ACT), "{act}");
        }
        assert!(!text("(model:unload! \"Gemma\")", true).contains("Err"));
        assert!(text("(model:status \"Nope\")", false).contains("no model note"));
    }

    #[test]
    fn choosing_a_file_makes_its_note_and_sets_the_template_or_does_neither() {
        let (conn, dir) = (vault(), Dir::new());
        let t_id = "builtin:template-chat";
        let count = || conn.query_row("SELECT count(*) FROM notes", [], |r| r.get::<_, i64>(0)).unwrap();
        let before = count();
        let eye = dir.file("eye.gguf", &[("general.name", t("Eye")), ("general.type", t("mmproj"))]);
        assert!(set_model(&conn, t_id, &eye).unwrap_err().contains("projector"));
        assert_eq!((count(), plain(&load_note(&conn, t_id).unwrap().unwrap(), FIELD_MODEL)), (before, ""), "nothing was kept");
        let path = chat_model(&dir, "gemma.gguf");
        assert_eq!(plain(&set_model(&conn, t_id, &path).unwrap(), FIELD_MODEL), "Gemma");
        assert_eq!(count(), before + 1);
        set_model(&conn, t_id, &path).unwrap();
        assert_eq!(count(), before + 1, "the note there is, is used");
        let new = crate::llm::new_chat_in(&conn, Some("New"), &Default::default(), None).unwrap();
        assert_eq!(choose(&conn, &settled(&conn, &new.id)).unwrap().path, path);
    }

    /// A vault with the chat template as it was shipped before, with `edits` made to it.
    fn older(edits: &[(&str, &str)]) -> Connection {
        let conn = vault();
        make_older(&conn, edits);
        conn
    }

    pub fn make_older(conn: &Connection, edits: &[(&str, &str)]) {
        let n = load_note(conn, "builtin:template-chat").unwrap().unwrap();
        let mut fields: Vec<FieldIn> = n.fields.into_iter().filter(|f| f.name != FIELD_MODEL && !OLD_TEMPLATE.iter().any(|(name, _)| *name == f.name)).map(|f| FieldIn { name: f.name, text: f.text }).collect();
        for (name, text) in OLD_TEMPLATE {
            let text = edits.iter().find(|(e, _)| *e == name).map_or(text, |(_, t)| t);
            fields.push(FieldIn { name: name.into(), text: text.into() });
        }
        write_note(conn, &NoteIn { id: n.id, title: n.title, content: n.content, content_type: n.content_type, tags: n.tags, fields }).unwrap();
    }

    fn sorted(conn: &Connection, id: &str) -> Vec<(String, String)> {
        let mut all: Vec<_> = load_note(conn, id).unwrap().unwrap().fields.into_iter().map(|f| (f.name, f.text)).collect();
        all.sort();
        all
    }

    #[test]
    fn an_older_chat_template_becomes_the_shipped_one_and_its_chats_are_left_alone() {
        let conn = older(&[]);
        let chat = crate::llm::open_chat_in(&conn).unwrap().id;
        let before = sorted(&conn, &chat);
        assert!(migrate_template(&conn).unwrap() && list_template_fields(&conn).unwrap());
        assert_eq!(sorted(&conn, "builtin:template-chat"), sorted(&vault(), "builtin:template-chat"));
        assert_eq!(sorted(&conn, &chat), before);
        assert!(!migrate_template(&conn).unwrap(), "once");
        // a new chat of it says to choose a model, and not that a file is missing
        let new = crate::llm::new_chat_in(&conn, Some("New"), &Default::default(), None).unwrap();
        assert!(choose(&conn, &settled(&conn, &new.id)).unwrap_err().starts_with("no model set"));
    }

    #[test]
    fn what_someone_chose_in_an_older_chat_template_stays() {
        let conn = older(&[("coqui:llm-model", "/m/mine.gguf"), ("context-window", "32768")]);
        set(&conn, "builtin:template-chat", "temperature", "0.2");
        set(&conn, "builtin:template-chat", "system-prompt", "Mine.");
        migrate_template(&conn).unwrap();
        let t = load_note(&conn, "builtin:template-chat").unwrap().unwrap();
        for (name, text) in [("coqui:llm-model", "/m/mine.gguf"), ("context-window", "32768"), ("temperature", "0.2"), ("system-prompt", "Mine."), (FIELD_MODEL, "")] {
            assert_eq!(plain(&t, name), text, "{name}");
        }
        for name in ["max-tokens", FIELD_MMPROJ] {
            assert!(!t.fields.iter().any(|f| f.name == name), "{name}");
        }
        // what is put back by hand after is not changed again
        make_older(&conn, &[]); // even every one of them, with `model` gone
        assert!(!migrate_template(&conn).unwrap());
        assert_eq!(plain(&load_note(&conn, "builtin:template-chat").unwrap().unwrap(), "max-tokens"), "8192");
    }

    #[test]
    fn an_older_chat_template_is_given_the_fields_it_lacks_and_keeps_its_own() {
        let conn = vault();
        let shipped = sorted(&conn, "builtin:template-chat");
        let n = load_note(&conn, "builtin:template-chat").unwrap().unwrap();
        let kept = ["coqui:system", "coqui:system-icon", "label", "coqui:creates", "coqui:title", "icon", FIELD_MODEL, "system-prompt", "thinking"];
        let fields = n.fields.into_iter().filter(|f| kept.contains(&f.name.as_str())).map(|f| FieldIn { name: f.name, text: f.text }).collect();
        write_note(&conn, &NoteIn { id: n.id, title: n.title, content: n.content, content_type: n.content_type, tags: n.tags, fields }).unwrap();
        set(&conn, "builtin:template-chat", "thinking", "off");
        assert!(list_template_fields(&conn).unwrap());
        let t = load_note(&conn, "builtin:template-chat").unwrap().unwrap();
        assert_eq!((plain(&t, "thinking"), plain(&t, crate::llm::FIELD_SHELL), plain(&t, crate::llm::FIELD_TOOL_ROUNDS)), ("off", "off", "8"));
        let mut want: Vec<_> = shipped.into_iter().map(|(n, x)| if n == "thinking" { (n, "off".into()) } else { (n, x) }).collect();
        want.sort();
        assert_eq!(sorted(&conn, "builtin:template-chat"), want);
        // a field taken off after is not put back
        let n = load_note(&conn, "builtin:template-chat").unwrap().unwrap();
        let fields = n.fields.into_iter().filter(|f| f.name != "seed").map(|f| FieldIn { name: f.name, text: f.text }).collect();
        write_note(&conn, &NoteIn { id: n.id, title: n.title, content: n.content, content_type: n.content_type, tags: n.tags, fields }).unwrap();
        assert!(!list_template_fields(&conn).unwrap());
        assert!(!load_note(&conn, "builtin:template-chat").unwrap().unwrap().fields.iter().any(|f| f.name == "seed"));
    }

    #[test]
    fn a_vault_with_no_chat_template_or_one_of_now_is_not_changed() {
        let conn = vault();
        let before = sorted(&conn, "builtin:template-chat");
        assert!(!migrate_template(&conn).unwrap());
        assert_eq!(sorted(&conn, "builtin:template-chat"), before);
        assert!(!migrate_template(&crate::db::open_scratch().unwrap()).unwrap());
    }

    /// A template of the version between: `model`, and every other setting read from its note by an expression.
    #[test]
    fn a_template_that_read_the_models_note_by_expressions_is_let_go_of_them() {
        let conn = vault();
        let shipped = sorted(&conn, "builtin:template-chat");
        for (name, text) in READ_TEMPLATE {
            set(&conn, "builtin:template-chat", name, text);
        }
        crate::app_data::set(&conn, crate::app_data::BUILTIN, "migrated:chat-model", "1").unwrap();
        let chat = crate::llm::open_chat_in(&conn).unwrap().id;
        set(&conn, "builtin:template-chat", "max-tokens", "8192"); // chosen by hand
        assert!(migrate_template(&conn).unwrap());
        list_template_fields(&conn).unwrap();
        let mut want: Vec<_> = shipped.into_iter().map(|(n, t)| if n == "max-tokens" { (n, "8192".into()) } else { (n, t) }).collect();
        want.sort();
        assert_eq!(sorted(&conn, "builtin:template-chat"), want);
        // a chat made of it before reads as it did
        assert_eq!(plain(&settled(&conn, &chat), "context-window"), "16384");
        put(&conn, "M", &[(FIELD_FILE, "m"), ("context-window", "4096")]);
        set(&conn, &chat, FIELD_MODEL, "M");
        assert_eq!(plain(&settled(&conn, &chat), "context-window"), "4096");
    }

    fn put(conn: &Connection, title: &str, fields: &[(&str, &str)]) -> String {
        let fields = fields.iter().map(|(n, t)| FieldIn { name: n.to_string(), text: t.to_string() }).collect();
        write_note(conn, &NoteIn { id: format!("id-{title}"), title: title.into(), content: String::new(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields }).unwrap();
        format!("id-{title}")
    }

    #[test]
    fn a_blank_setting_of_a_chat_is_its_models_own() {
        let (conn, dir) = (vault(), Dir::new());
        let eye = dir.file("eye.gguf", &[]);
        let model = put(&conn, "M", &[(FIELD_FILE, "m"), (FIELD_MMPROJ, &eye), ("thinking-budget", "99"), ("reasoning-effort", "low"), ("seed", "7"), ("thinking", "off")]);
        let chat = crate::llm::open_chat_in(&conn).unwrap().id;
        assert!(!load_note(&conn, &chat).unwrap().unwrap().fields.iter().any(|f| f.text.contains("@(")), "a new chat says no expressions");
        set(&conn, &chat, FIELD_MODEL, "M");
        let c = settled(&conn, &chat);
        assert_eq!((plain(&c, "thinking-budget"), plain(&c, "reasoning-effort"), plain(&c, "seed")), ("99", "low", "7"));
        assert_eq!(plain(&c, "thinking"), "on", "what the chat says comes first");
        assert_eq!(mmproj_of(&c).unwrap(), eye);
        // a field that is there and blank is the same as none
        set(&conn, &chat, "seed", "");
        assert_eq!(plain(&settled(&conn, &chat), "seed"), "7");
        set(&conn, &chat, FIELD_MMPROJ, "none");
        assert_eq!(mmproj_of(&settled(&conn, &chat)).unwrap(), "");
        // the older name of a projector is the chat's choice, and is not covered by the model's
        set(&conn, &chat, FIELD_MMPROJ, "");
        let other = dir.file("other.gguf", &[]);
        set(&conn, &chat, "coqui:mmproj-model", &other);
        assert_eq!(mmproj_of(&settled(&conn, &chat)).unwrap(), other);
        // a model's note that names itself, or another, does not go round
        set(&conn, &model, FIELD_MODEL, "M");
        assert_eq!(plain(&settled(&conn, &chat), "top-k"), "");
        assert_eq!(setting(&conn, &load_note(&conn, &model).unwrap().unwrap(), "top-k").unwrap(), "");
    }

    #[test]
    fn a_setting_may_be_a_field_of_a_note() {
        let (conn, dir) = (vault(), Dir::new());
        let eye = dir.file("eye.gguf", &[]);
        let projector = put(&conn, "Eye mmproj", &[(FIELD_PATH, &eye), ("heat", "@(string-append \"0.\" (param :tenths))"), ("me", "{{::path}}")]);
        let model = put(&conn, "M", &[(FIELD_FILE, "m"), (FIELD_MMPROJ, "{{Eye mmproj::path}}"), ("half", "0.5"), ("top-p", "{{::half}}")]);
        let chat = crate::llm::open_chat_in(&conn).unwrap().id;
        set(&conn, &chat, FIELD_MODEL, "M");
        let c = settled(&conn, &chat);
        assert_eq!(mmproj_of(&c).unwrap(), eye);
        assert_eq!(plain(&c, "top-p"), "0.5", "`{{::half}}` of the model's note is the model's");
        // through another field, with the parameters given, and as part of a text
        set(&conn, &model, FIELD_MMPROJ, "{{Eye mmproj::me}}");
        set(&conn, &chat, "temperature", "{{Eye mmproj::heat|tenths=3}}");
        let c = settled(&conn, &chat);
        assert_eq!((mmproj_of(&c).unwrap(), plain(&c, "temperature")), (eye.clone(), "0.3"));
        set(&conn, &chat, "dir", std::path::Path::new(&eye).parent().unwrap().to_str().unwrap());
        set(&conn, &chat, FIELD_MMPROJ, "{{::dir}}/eye.gguf");
        assert_eq!(mmproj_of(&settled(&conn, &chat)).unwrap(), eye);
        // what an expression reads, written in the model's note, means what it does there
        set(&conn, &model, FIELD_MMPROJ, "{{::mine}}");
        set(&conn, &model, "mine", &eye);
        set(&conn, &chat, FIELD_MMPROJ, "@(note:read (note:read :model) :mmproj-model)");
        assert_eq!(mmproj_of(&settled(&conn, &chat)).unwrap(), eye);
        // a note that is renamed is followed
        set(&conn, &chat, FIELD_MMPROJ, "{{Eye mmproj::path}}");
        let n = load_note(&conn, &projector).unwrap().unwrap();
        let fields = n.fields.into_iter().map(|f| FieldIn { name: f.name, text: f.text }).collect();
        write_note(&conn, &NoteIn { id: n.id, title: "Eyes".into(), content: n.content, content_type: n.content_type, tags: n.tags, fields }).unwrap();
        assert_eq!(plain(&load_note(&conn, &chat).unwrap().unwrap(), FIELD_MMPROJ), "{{Eyes::path}}");
        // what is wrong is said
        let fails = |text: &str| {
            set(&conn, &chat, FIELD_MMPROJ, text);
            with_settings(&conn, &load_note(&conn, &chat).unwrap().unwrap()).unwrap_err()
        };
        assert!(fails("{{Nobody::path}}").contains("no note \"Nobody\""));
        assert!(fails("{{Eyes::nothing}}").contains("no `nothing`"));
        assert!(fails("{{Eyes::path|a=1,a=2}}").contains("twice"));
        assert!(fails("{{::mmproj-model}}").contains("round"));
    }

    #[test]
    fn renaming_a_model_renames_it_in_its_chats_and_their_template() {
        let (conn, dir) = (vault(), Dir::new());
        let model = import(&conn, &chat_model(&dir, "gemma.gguf")).unwrap();
        set(&conn, "builtin:template-chat", FIELD_MODEL, "Gemma");
        let chat = crate::llm::open_chat_in(&conn).unwrap().id;
        let old = crate::llm::new_chat_in(&conn, Some("Old"), &Default::default(), None).unwrap().id;
        set(&conn, &old, FIELD_MODEL, "");
        set(&conn, &old, "coqui:llm-model", "Gemma");
        let car = put(&conn, "Car", &[(FIELD_MODEL, "Gemma")]);
        let n = load_note(&conn, &model).unwrap().unwrap();
        let fields = n.fields.into_iter().map(|f| FieldIn { name: f.name, text: f.text }).collect();
        write_note(&conn, &NoteIn { id: n.id, title: "Gem 2".into(), content: n.content, content_type: n.content_type, tags: n.tags, fields }).unwrap();
        for (id, name) in [("builtin:template-chat", FIELD_MODEL), (&chat, FIELD_MODEL), (&old, "coqui:llm-model")] {
            assert_eq!(plain(&load_note(&conn, id).unwrap().unwrap(), name), "Gem 2", "{id}");
        }
        assert!(choose(&conn, &settled(&conn, &chat)).is_ok());
        assert_eq!(plain(&load_note(&conn, &car).unwrap().unwrap(), FIELD_MODEL), "Gemma", "it is not a chat");
        // another note of the old name, that is no model, does not take its chats along
        let other = put(&conn, "Gem", &[]);
        set(&conn, &chat, FIELD_MODEL, "Gem");
        write_note(&conn, &NoteIn { id: other, title: "Stone".into(), content: String::new(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields: vec![] }).unwrap();
        assert_eq!(plain(&load_note(&conn, &chat).unwrap().unwrap(), FIELD_MODEL), "Gem");
    }

    #[test]
    fn a_setting_by_transclusion_never_acts() {
        let conn = vault();
        put(&conn, "N", &[(FIELD_FILE, "n"), (FIELD_PATH, "/no/n.gguf"), ("x", "@(model:unload! \"N\")")]);
        let chat = crate::llm::open_chat_in(&conn).unwrap().id;
        set(&conn, &chat, "temperature", "{{N::x}}");
        let e = with_settings(&conn, &load_note(&conn, &chat).unwrap().unwrap()).unwrap_err();
        assert!(e.contains(crate::script::MAY_NOT_ACT), "{e}");
    }
}

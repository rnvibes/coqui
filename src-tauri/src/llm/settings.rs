//! What a chat note says it is set to: its fields, read.

use super::*;

pub const DEFAULT_CONTEXT_WINDOW: u32 = 32_768;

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

pub const DEFAULT_THINKING_BUDGET: u32 = 4_096;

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

/// Every field a chat reads, as a new chat starts: the chat template ships them (`builtin.rs`), so it shows what there is to
/// set. One left blank is the model's own (its note's, else Coqui's default: `reasoning-effort` the model's template's,
/// `thinking-budget` 4096, `save-thoughts` false, `context-window` 32768, `max-tokens` 8192, sampling llama.cpp's); a value
/// here would be every model's.
pub const CHAT_FIELDS: &[(&str, &str)] = &[
    (FIELD_MODEL, ""),
    (FIELD_SYSTEM_PROMPT, DEFAULT_SYSTEM_PROMPT),
    (FIELD_THINKING, "on"),
    (FIELD_SHELL, "off"),
    (FIELD_TOOL_ROUNDS, "8"),
    // the model's own
    (FIELD_REASONING_EFFORT, ""),
    (FIELD_THINKING_BUDGET, ""),
    (FIELD_SAVE_THOUGHTS, ""),
    (FIELD_MMPROJ, ""),
    (FIELD_CONTEXT_WINDOW, ""),
    (FIELD_MAX_TOKENS, ""),
    ("temperature", ""),
    ("top-p", ""),
    ("top-k", ""),
    ("min-p", ""),
    ("repeat-penalty", ""),
    ("frequency-penalty", ""),
    ("presence-penalty", ""),
    ("typical-p", ""),
    ("seed", ""),
];

pub(super) fn home_dir() -> Option<PathBuf> {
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

pub(super) fn field_str<'a>(note: &'a NoteOut, name: &str) -> &'a str {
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

/// Whether a chat's model may run commands (`coqui:shell`): `run` in the sandbox, and `run_as_me` once you say yes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Off,
    On,
}

/// Whether a chat note lets its model run commands: `true`, `on`, `yes` or `1` say it does (and `read` and `write`, which
/// said what it might do before both were one); anything else, or nothing, says it does not.
pub fn shell_of(note: &NoteOut) -> Shell {
    match field_str(note, FIELD_SHELL).trim().to_ascii_lowercase().as_str() {
        "true" | "on" | "yes" | "1" | "read" | "write" => Shell::On,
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

pub(super) fn parse_u32_field(note: &NoteOut, name: &str, default: u32, min: u32) -> u32 {
    whole(field_str(note, name), default, min)
}

pub(super) fn whole(text: &str, default: u32, min: u32) -> u32 {
    let raw = text.trim();
    // a number a script gives may be written `16384.0`
    raw.parse::<u32>().ok().or_else(|| raw.parse::<f64>().ok().filter(|n| n.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(n)).map(|n| n as u32)).map_or(default, |v| v.max(min))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        for (text, want) in [("On", Shell::On), ("read", Shell::On), ("Write", Shell::On), ("off", Shell::Off), ("rw", Shell::Off)] {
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
        assert_eq!(effort_of(&note), Effort::Template, "a new chat leaves it to the model (Qwen's template: xhigh)");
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
        assert_eq!(budget(&note), DEFAULT_THINKING_BUDGET, "a new chat is limited");
        note.fields.retain(|f| f.name != FIELD_THINKING_BUDGET);
        assert_eq!(budget(&note), DEFAULT_THINKING_BUDGET, "so is a note without the field");
        for (text, want) in [("500", 500), ("0", 0), ("lots", DEFAULT_THINKING_BUDGET)] {
            note.fields.retain(|f| f.name != FIELD_THINKING_BUDGET);
            note.fields.push(crate::note::FieldOut::new(FIELD_THINKING_BUDGET, text.to_string()));
            assert_eq!(budget(&note), want, "{text}");
        }
    }

    #[test]
    fn a_chat_note_keeps_thoughts_only_when_it_says_so() {
        let conn = crate::db::open_scratch().unwrap();
        let mut note = open_chat_in(&conn).unwrap();
        assert_eq!(field_str(&note, FIELD_SAVE_THOUGHTS), "", "it is there, and the model's own");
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
}

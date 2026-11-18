//! Chats started from a REPL: `(chat "prompt")` makes a chat note and starts its turn in the background, and gives a handle.
//! The handle is a name for a job kept here (not an object in the engine that made it, which is gone by the next input), so
//! `(get h)` can ask what the job is doing, `(why h)` what went wrong, and `(cancel h)` stop it.
//!
//! A job is one turn of a chat note. The model runs one thing at a time, so jobs run one after another: a second is queued
//! while the first runs. A job lives until the app closes.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::atomic::{AtomicU64, AtomicU8};
use std::sync::{Arc, Mutex, OnceLock};

use tauri::Emitter;

/// What a job is doing.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// Waiting for the model, which another job is using.
    Queued,
    /// The model is thinking (before its answer).
    Thinking,
    /// The model is writing its answer.
    Responding,
    /// Finished: the answer, as Rana, without the thinking.
    Done(String),
    /// The model (or its projector) is not where the chat says it is. The reason.
    NotFound(String),
    /// It failed. The reason.
    Error(String),
    /// It was stopped.
    Cancelled,
}

struct Job {
    status: Status,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct Table {
    jobs: HashMap<String, Job>,
    /// Handles in the order they were made, so the oldest can go when there are too many.
    order: VecDeque<String>,
    /// The newest handle each REPL note started.
    last: HashMap<String, String>,
}

/// The most jobs kept; the oldest finished ones go first.
const KEEP: usize = 200;

fn table() -> &'static Mutex<Table> {
    static T: OnceLock<Mutex<Table>> = OnceLock::new();
    T.get_or_init(|| Mutex::new(Table::default()))
}

fn with<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    let mut t = table().lock().unwrap_or_else(|p| p.into_inner());
    f(&mut t)
}

/// What a chat needs to start: its handle, the chat note it writes in, and what to ask it.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequest {
    pub handle: String,
    pub chat_note_id: String,
    pub chat_note_title: String,
    pub prompt: String,
    /// The REPL note that asked, whose `*last-chat*` this becomes.
    pub repl_note_id: String,
    /// It asks in a chat that already existed (its conversation goes on), not a new one.
    pub reused: bool,
    /// It would have asked in the REPL's chat, but that was nearly full, so this is a new one.
    pub rolled_over: bool,
    /// `:thinking`: whether the model thinks for this turn, over what the chat note says.
    pub thinking: Option<bool>,
}

/// Make a job (queued) for a request, and say it is the newest of its REPL.
pub fn register(req: &ChatRequest) -> Arc<AtomicBool> {
    let cancel = Arc::new(AtomicBool::new(false));
    with(|t| {
        t.jobs.insert(req.handle.clone(), Job { status: Status::Queued, cancel: cancel.clone() });
        t.order.push_back(req.handle.clone());
        t.last.insert(req.repl_note_id.clone(), req.handle.clone());
        while t.order.len() > KEEP {
            // drop the oldest job that is finished; a running one is never dropped
            let Some(pos) = t.order.iter().position(|h| t.jobs.get(h).is_none_or(|j| matches!(j.status, Status::Done(_) | Status::NotFound(_) | Status::Error(_) | Status::Cancelled))) else { break };
            if let Some(h) = t.order.remove(pos) {
                t.jobs.remove(&h);
            }
        }
    });
    cancel
}

pub fn set(handle: &str, status: Status) {
    with(|t| {
        if let Some(j) = t.jobs.get_mut(handle) {
            // a stopped or finished job stays as it is
            if !matches!(j.status, Status::Done(_) | Status::NotFound(_) | Status::Error(_) | Status::Cancelled) {
                j.status = status;
            }
        }
    });
}

pub fn status(handle: &str) -> Option<Status> {
    with(|t| t.jobs.get(handle).map(|j| j.status.clone()))
}

/// The newest handle a REPL note started, if it started one.
pub fn last_of(repl_note_id: &str) -> Option<String> {
    with(|t| t.last.get(repl_note_id).cloned())
}

/// Stop a job that has not finished. Says whether there was one to stop.
pub fn cancel(handle: &str) -> bool {
    with(|t| match t.jobs.get_mut(handle) {
        Some(j) if matches!(j.status, Status::Queued | Status::Thinking | Status::Responding) => {
            j.cancel.store(true, Ordering::Relaxed);
            // a job still waiting never starts; one running says so itself when the model stops
            if j.status == Status::Queued {
                j.status = Status::Cancelled;
            }
            true
        }
        _ => false,
    })
}

/// What `(get h)` is told: a word for the state, and the answer or the reason with it. A handle that is not known says
/// `unknown`.
pub fn report(handle: &str) -> (&'static str, String) {
    match status(handle) {
        None => ("unknown", String::new()),
        Some(Status::Queued) => ("queued", String::new()),
        Some(Status::Thinking) => ("thinking", String::new()),
        Some(Status::Responding) => ("responding", String::new()),
        Some(Status::Done(answer)) => ("answer", answer),
        Some(Status::NotFound(why)) => ("not-found", why),
        Some(Status::Error(why)) => ("error", why),
        Some(Status::Cancelled) => ("cancelled", String::new()),
    }
}

/// `(why h)`: the reason a job failed, or a word on what it is if it did not.
pub fn why(handle: &str) -> String {
    match status(handle) {
        None => "no such chat: a chat starts when the input that asked for it has finished".into(),
        Some(Status::NotFound(w)) | Some(Status::Error(w)) => w,
        Some(Status::Cancelled) => "it was cancelled".into(),
        Some(Status::Queued) => "it has not failed: it is waiting for the model".into(),
        Some(Status::Thinking) => "it has not failed: the model is thinking".into(),
        Some(Status::Responding) => "it has not failed: the model is answering".into(),
        Some(Status::Done(_)) => "it has not failed: it is done".into(),
    }
}

/// The end of what the model has thought, on one line and about `THOUGHT_TAIL` characters long: what a status line can show.
const THOUGHT_TAIL: usize = 160;

fn thought_tail(thought: &str) -> String {
    let one_line = thought.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = one_line.chars().count();
    if count <= THOUGHT_TAIL {
        one_line
    } else {
        format!("…{}", one_line.chars().skip(count - THOUGHT_TAIL).collect::<String>())
    }
}

/// One job at a time uses the model.
pub fn model_turn() -> std::sync::MutexGuard<'static, ()> {
    static RUN: Mutex<()> = Mutex::new(());
    RUN.lock().unwrap_or_else(|p| p.into_inner())
}

/// Whether an error from a completion says the model (or its projector) is missing.
pub fn is_model_missing(err: &str) -> bool {
    err.starts_with("model file not found") || err.starts_with("mmproj file not found") || err.starts_with("no coqui:llm-model set")
}

/// What the page is told as a chat started from a REPL goes on (`repl:chat`): its status, and with `done` nothing more is
/// needed, since the answer is already in the REPL's log; with a failure, the reason.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ReplChatEvent {
    repl_note_id: String,
    handle: String,
    status: &'static str,
    text: String,
}

/// Run a request's turn in the background: wait for the model, run the chat note's turn, and keep what it came to. A chat
/// that answers has its answer added to the REPL's log, as if the input that asked had returned it, and the page is told at
/// each step.
pub fn start<R: tauri::Runtime>(app: tauri::AppHandle<R>, session: Arc<Mutex<Option<crate::vault::Session>>>, req: ChatRequest) {
    let cancel = register(&req);
    let say = {
        let (app, repl, handle) = (app.clone(), req.repl_note_id.clone(), req.handle.clone());
        move |status: &'static str, text: String| {
            let _ = app.emit("repl:chat", ReplChatEvent { repl_note_id: repl.clone(), handle: handle.clone(), status, text });
        }
    };
    say("queued", String::new());
    tauri::async_runtime::spawn_blocking(move || {
        let _model = model_turn();
        if cancel.load(Ordering::Relaxed) {
            set(&req.handle, Status::Cancelled);
            say("cancelled", String::new());
            return;
        }
        set(&req.handle, Status::Thinking);
        say("thinking", String::new());
        let handle = req.handle.clone();
        // the page is told when the phase changes, and about once a second while the model goes on, with how many pieces it
        // has given (about a token each): a model that thinks for minutes would otherwise look as if it were doing nothing
        let last = Arc::new(AtomicU8::new(1));
        let last_told = Arc::new(AtomicU64::new(0));
        let began = std::time::Instant::now();
        let (say_phase, last_phase) = (say.clone(), last.clone());
        let say_thought = say.clone();
        let hooks = crate::llm::TurnHooks {
            no_approval: true,
            thinking: req.thinking,
            stream_to_note: true,
            cancel: Some(cancel.clone()),
            // what the model is thinking, as the last of it on one line: the page shows it with the wait, and it is not kept
            // in the note unless the chat says so (`save-thoughts`)
            on_text: Some(Arc::new(move |thought: &str, reply: &str| {
                if reply.trim().is_empty() && !thought.trim().is_empty() {
                    say_thought("thought", thought_tail(thought));
                }
            })),
            on_phase: Some(Arc::new(move |p, pieces| {
                let (status, word, code) = match p {
                    crate::llm::Phase::Thinking => (Status::Thinking, "thinking", 1),
                    crate::llm::Phase::Responding => (Status::Responding, "responding", 2),
                };
                let changed = last_phase.swap(code, Ordering::Relaxed) != code;
                if changed {
                    set(&handle, status);
                }
                let now = began.elapsed().as_millis() as u64;
                if changed || now.saturating_sub(last_told.load(Ordering::Relaxed)) >= 1000 {
                    last_told.store(now, Ordering::Relaxed);
                    say_phase(word, pieces.to_string());
                }
            })),
            ..Default::default()
        };
        let result = crate::llm::chat_turn_blocking(&app, &session, &req.chat_note_id, &req.prompt, &hooks);
        let status = match result {
            _ if cancel.load(Ordering::Relaxed) => Status::Cancelled,
            Ok((_, answer)) => Status::Done(answer),
            Err(e) if is_model_missing(&e) => Status::NotFound(e),
            Err(e) => Status::Error(e),
        };
        // a finished job is not changed by `set`, so this is the last word
        with(|t| {
            if let Some(j) = t.jobs.get_mut(&req.handle) {
                j.status = status.clone();
            }
        });
        match status {
            Status::Done(answer) => {
                // the answer goes in the REPL's log before the page is told, so the page reads it from there
                if let Ok(guard) = session.lock() {
                    if let Some(s) = guard.as_ref() {
                        if let Err(e) = crate::repl_note::append_result(&s.conn, &req.repl_note_id, &answer) {
                            eprintln!("could not add a chat's answer to its REPL: {e}");
                        }
                    }
                }
                say("done", String::new());
            }
            Status::NotFound(why) => say("not-found", why),
            Status::Error(why) => say("error", why),
            _ => say("cancelled", String::new()),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(h: &str, repl: &str) -> ChatRequest {
        ChatRequest { handle: h.into(), chat_note_id: format!("chat-{h}"), chat_note_title: "Chat".into(), prompt: "hi".into(), repl_note_id: repl.into(), reused: false, rolled_over: false, thinking: None }
    }

    #[test]
    fn a_thought_tail_is_one_line_and_short() {
        assert_eq!(thought_tail("Let me\n  think."), "Let me think.");
        let long = "word ".repeat(100);
        let tail = thought_tail(&long);
        assert!(tail.starts_with('…') && tail.chars().count() == THOUGHT_TAIL + 1, "{tail}");
    }

    #[test]
    fn a_job_moves_from_queued_through_thinking_and_responding_to_its_answer() {
        register(&req("j1", "r1"));
        assert_eq!(report("j1"), ("queued", String::new()));
        set("j1", Status::Thinking);
        assert_eq!(report("j1").0, "thinking");
        set("j1", Status::Responding);
        assert_eq!(report("j1").0, "responding");
        set("j1", Status::Done("# hi".into()));
        assert_eq!(report("j1"), ("answer", "# hi".to_string()));
        set("j1", Status::Thinking);
        assert_eq!(report("j1").0, "answer", "a finished job is not moved back");
    }

    #[test]
    fn why_says_the_reason_and_what_a_job_that_did_not_fail_is_doing() {
        register(&req("j2", "r2"));
        assert!(why("j2").contains("waiting for the model"));
        set("j2", Status::NotFound("model file not found: x.gguf".into()));
        assert_eq!(report("j2"), ("not-found", "model file not found: x.gguf".to_string()));
        assert_eq!(why("j2"), "model file not found: x.gguf");
        assert!(why("nope").contains("no such chat"));
        assert_eq!(report("nope").0, "unknown");
    }

    #[test]
    fn cancel_stops_a_job_that_has_not_finished_and_only_that() {
        let flag = register(&req("j3", "r3"));
        assert!(cancel("j3"));
        assert_eq!(report("j3").0, "cancelled", "a queued job never starts");
        assert!(flag.load(Ordering::Relaxed));
        assert!(!cancel("j3"), "nothing left to stop");
        register(&req("j4", "r3"));
        set("j4", Status::Thinking);
        let flag = register(&req("j5", "r3"));
        set("j5", Status::Responding);
        assert!(cancel("j5"));
        assert!(flag.load(Ordering::Relaxed));
        assert_eq!(report("j5").0, "responding", "a running job says so itself when the model stops");
        set("j4", Status::Done("x".into()));
        assert!(!cancel("j4"));
        assert!(!cancel("nope"));
    }

    #[test]
    fn a_repl_knows_the_newest_chat_it_started() {
        register(&req("j6", "r6"));
        register(&req("j7", "r6"));
        assert_eq!(last_of("r6").as_deref(), Some("j7"));
        assert_eq!(last_of("no-repl"), None);
    }

    #[test]
    fn a_missing_model_is_told_from_other_failures() {
        assert!(is_model_missing("model file not found: /x/y.gguf"));
        assert!(is_model_missing("mmproj file not found: /x/p.gguf"));
        assert!(is_model_missing("no coqui:llm-model set and no .gguf model found in ~/Models"));
        assert!(!is_model_missing("generation cancelled"));
    }
}

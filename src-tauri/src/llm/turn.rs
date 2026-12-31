//! One turn of a chat: started, watched, stopped, and its answer written.

use super::*;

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
    pub(super) fn attach(&self, turn: TurnControl) {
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
pub(super) fn running() -> &'static Mutex<HashMap<String, Arc<Switch>>> {
    static T: OnceLock<Mutex<HashMap<String, Arc<Switch>>>> = OnceLock::new();
    T.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A turn in `running`, for as long as this lives.
pub(super) struct Running(String, Arc<Switch>);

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

pub(super) fn running_in(note_id: &str) -> Option<Arc<Switch>> {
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

/// A chat note changed under the page (a turn started from a REPL wrote into it): read it again.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChatUpdated {
    note_id: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LlmStreamEvent {
    note_id: String,
    kind: &'static str,
    text: String,
}

/// What a turn that was stopped with nothing to keep says.
pub(super) const CANCELLED: &str = "generation cancelled";

/// What a turn runs with, read from its chat note as it starts. A chat with no model to run, or a projector that cannot be
/// found, has its post kept as any other: the failure is said when the turn runs.
pub(super) struct TurnSettings {
    pub(super) choice: Result<crate::model_note::Choice, String>,
    pub(super) mmproj_path: Result<String, String>,
    pub(super) sampling: SamplerOverrides,
    pub(super) system_prompt: String,
    pub(super) context_window: u32,
    pub(super) max_tokens: u32,
    /// The thinking budget; `0` is no limit.
    pub(super) think_tokens: u32,
    /// A level for the template, or nothing for the template's own.
    pub(super) reasoning_effort: Option<String>,
    pub(super) thinking: bool,
    /// The conversation so far, and this turn's post, as the model is given them.
    pub(super) history: Vec<Message>,
    pub(super) prompt: String,
    pub(super) prompt_images: Vec<String>,
    pub(super) tools: Vec<crate::script::ToolDef>,
    pub(super) shell: Option<crate::shell::Sandbox>,
    /// `None` is no tools at all, `Some(0)` no limit.
    pub(super) tool_rounds: Option<u32>,
}

pub(super) fn run_completion<R: Runtime>(
    app: &AppHandle<R>,
    note_id: &str,
    session_slot: &Arc<Mutex<Option<crate::vault::Session>>>,
    settings: TurnSettings,
    hooks: &TurnHooks,
) -> Result<(String, String, Vec<ToolCallRecord>), String> {
    let TurnSettings {
        choice,
        mmproj_path,
        sampling,
        system_prompt,
        context_window,
        max_tokens,
        think_tokens,
        reasoning_effort,
        thinking,
        history,
        prompt,
        prompt_images,
        tools,
        shell,
        tool_rounds,
    } = settings;
    let (choice, mmproj_path) = (&choice?, mmproj_path?);
    let mmproj_path = mmproj_path.as_str();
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
    params.sampling = params.sampling.merged(&sampling);
    params.reasoning_effort = reasoning_effort;
    params.thinking = thinking;
    params.system_prompt = system_prompt.trim().to_string();
    params.max_tool_rounds = tool_rounds.unwrap_or(0);

    let chat = Chat::create(Arc::clone(&model), params).map_err(|e| e.to_string())?;
    let records = Arc::new(Mutex::new(Vec::new()));
    // a chat whose rounds are 0 is given no tools
    if tool_rounds.is_some() {
        if !tools.is_empty() {
            register_vault_tools(&chat, app, session_slot, note_id, &tools, context_window, &records, hooks.no_approval)?;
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
            let (app, chat_id, no_approval) = (app.clone(), note_id.to_string(), hooks.no_approval);
            let ask = move |command: &str| {
                if no_approval {
                    Err("Not run: this chat was started from a REPL, where no one can say yes to it.".to_string())
                } else if ask_user(&app, &chat_id, "run_as_me", format!("Run as you: {command}")) {
                    Ok(())
                } else {
                    Err("Not run: the user said no.".to_string())
                }
            };
            let as_me = told("run_as_me");
            let home = sandbox.home.clone();
            let tool = crate::shell::run_as_me_tool(home, ask, move |command, output| as_me(&format!("command={command:?}"), output));
            chat.register_tool(tool).map_err(|e| e.to_string())?;
            let run = told("run");
            let tool = crate::shell::run_tool(sandbox, move |command, output| run(&format!("command={command:?}"), output));
            chat.register_tool(tool).map_err(|e| e.to_string())?;
        }
    }
    if !history.is_empty() {
        chat.seed(&history).map_err(|e| e.to_string())?;
    }

    let mut req = TurnRequest::new(prompt);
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

    let (settings, keep_thoughts, base_content) = {
        let guard = crate::vault::hold(&session_slot);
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
        let (prompt, prompt_images) = turn_text(&session.conn, Some(note_id), &prompt_trimmed, has_mmproj, context_window)?;
        let tools = ConnVault::new(&session.conn).global_scripts().tools.clone();
        // the commands, kept from Coqui's own folder and every vault it knows
        let shell = if shell_of(&note) == Shell::Off {
            None
        } else {
            home_dir().map(|home| {
                let vaults = session.path.iter().cloned().chain(crate::vault::known_vault_paths(app));
                crate::shell::Sandbox::new(home, app.path().app_data_dir().ok(), vaults)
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
        let settings = TurnSettings {
            choice,
            mmproj_path,
            sampling,
            system_prompt,
            context_window,
            max_tokens,
            think_tokens,
            reasoning_effort,
            thinking,
            history,
            prompt,
            prompt_images,
            tools,
            shell,
            tool_rounds,
        };
        (settings, keep_thoughts, with_user)
    };

    // a turn that has no one watching it but the note writes what the model has given so far into the note as it comes, and
    // tells any chat page that has the note open to read it again
    let mut hooks = hooks.clone();
    let streamed = hooks.stream_to_note.then(|| Arc::new(Mutex::new(Streamed::after(base_content))));
    if let Some(streamed) = &streamed {
        let (slot, app, id, streamed) = (Arc::clone(session_slot), app.clone(), note_id.to_string(), Arc::clone(streamed));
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
                    let mut streamed = streamed.lock().unwrap_or_else(|p| p.into_inner());
                    if let Err(e) = streamed.write(&s.conn, &id, &partial_post(kept, reply)) {
                        eprintln!("could not write what the model has given so far into its chat: {e}");
                    }
                }
            }
            let _ = app.emit("chat:updated", ChatUpdated { note_id: id.clone() });
        }));
    }
    let hooks = &hooks;

    let (thought, md_reply, tool_records) = run_completion(app, note_id, session_slot, settings, hooks)?;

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

    let guard = crate::vault::hold(&session_slot);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    match &streamed {
        // the note may hold what the model had given so far, which this answer replaces
        Some(streamed) => streamed.lock().unwrap_or_else(|p| p.into_inner()).write(&session.conn, note_id, &assistant_body)?,
        None => {
            let note = load_note(&session.conn, note_id)?.ok_or_else(|| "chat note not found".to_string())?;
            write_note(&session.conn, &note_to_in(&note, append_assistant_post(&note.content, &assistant_body)))?;
        }
    }
    let updated = load_note(&session.conn, note_id)?.ok_or_else(|| "chat note not found".to_string())?;
    if hooks.stream_to_note {
        let _ = app.emit("chat:updated", ChatUpdated { note_id: note_id.to_string() });
    }
    Ok((updated, answer.trim().to_string()))
}

#[tauri::command]
pub async fn llm_chat<R: Runtime>(
    app: AppHandle<R>,
    state: crate::session::VaultState,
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
                let guard = crate::vault::hold(&session);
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
            // what is not halted goes on to the tool, which runs it in the sandbox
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

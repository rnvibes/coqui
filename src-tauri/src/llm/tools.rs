//! The tools a chat's model is given, and the question asked before one may change what it may not by itself.

use super::*;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ToolApprovalEvent {
    id: String,
    note_id: String,
    tool_name: String,
    summary: String,
}

#[derive(Debug, Clone)]
pub(super) struct ToolCallRecord {
    pub(super) name: String,
    pub(super) args: String,
    pub(super) output: String,
}

pub(super) static PENDING_APPROVALS: OnceLock<Mutex<HashMap<String, Sender<bool>>>> = OnceLock::new();

pub(super) fn approvals_map() -> &'static Mutex<HashMap<String, Sender<bool>>> {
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

pub(super) fn json_val_to_arg_string(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

pub(super) fn json_args_to_pairs(args: &serde_json::Value) -> Vec<(String, String)> {
    let Some(obj) = args.as_object() else {
        return Vec::new();
    };
    obj.iter()
        .map(|(k, v)| (k.clone(), json_val_to_arg_string(v)))
        .collect()
}

/// Whether a tool of the chat `chat_id` may do this without the user being asked: a change of that chat's own text or of a
/// field that is not the app's (`coqui:...`, which says among other things who may read it). Any other note is asked about.
pub(super) fn needs_no_approval(conn: &Connection, chat_id: &str, req: &crate::writes::Request) -> bool {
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
        // a chat's scripts make none of these; were one to, it is asked about
        Edit::Create { .. } | Edit::Retitle(_) | Edit::SetTags(_) | Edit::RemoveField(_) | Edit::Delete => false,
    }
}

pub(super) fn describe_edit(req: &crate::writes::Request) -> String {
    let who = match &req.target {
        crate::writes::Target::Id(id) => id.as_str(),
        crate::writes::Target::Title(t) => t.as_str(),
    };
    format!("{who}: {:?}", req.edit)
}

/// Ask the user, on the chat's page, whether a tool may do what `summary` says, and wait for the answer: no answer in two
/// minutes is a no.
pub(super) fn ask_user<R: Runtime>(app: &AppHandle<R>, note_id: &str, tool_name: &str, summary: String) -> bool {
    let approval_id = uuid::Uuid::new_v4().to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    if let Ok(mut map) = approvals_map().lock() {
        map.insert(approval_id.clone(), tx);
    }
    let _ = app.emit(
        "llm:tool-approval",
        ToolApprovalEvent { id: approval_id.clone(), note_id: note_id.to_string(), tool_name: tool_name.to_string(), summary },
    );
    let approved = rx.recv_timeout(Duration::from_secs(120)).unwrap_or(false);
    if let Ok(mut map) = approvals_map().lock() {
        map.remove(&approval_id);
    }
    approved
}

pub(super) fn register_vault_tools<R: Runtime>(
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
                    let guard = crate::vault::hold(&state.session);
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
                    if !ask_user(&app_handle, &chat_id, &tool_name, summary) {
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
                    let guard = crate::vault::hold(&state.session);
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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(md, "<tool name=\"weather\">\n<code>weather(zip=\"04462\") -&gt; {\"zip\":\"04462\"}</code>\n</tool>\n\n");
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
}

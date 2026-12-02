//! Workspace Assistant commands: NotebookLM mode (grounded `nlm` answers), Verifier and
//! Editor modes (Claude Code runs scoped to the workspace), the per-workspace history and
//! citation lookup. Antigravity (`agy`) has no verified headless flags: the UI runs it in the
//! terminal and types the prompt composed here.

use std::path::Path;
use std::sync::Arc;

use core_agents::ContextComposer;
use core_agents::assistant::{self as history, PromptParts};
use core_agents::cli::{
    AGY, CLAUDE_EDITOR, CLAUDE_VERIFIER, SpawnRequest, TrustStore, find_template, list_templates,
    resolve_program,
};
use core_domain::{
    AgentEvent, AgentKind, AssistantMode, AssistantRequest, AssistantStatus, AssistantTurn,
    ChatRole, CitationTarget, CliEvent, CliMode, CliSpawn, IpcError, IpcErrorCode, NlmAnswer,
    NlmQuery, NotebookBinding,
};
use core_notebooklm::binding;
use parking_lot::Mutex;
use tauri::ipc::Channel;

use crate::agents::{
    CLI_TRUST_FILE, WorkspaceContextSource, WorkspaceHandles, fresh_config, mcp_permissions_path,
    prepare_cli_mcp_config, workspace_handles,
};
use crate::commands::{AppStateRef, Cmd, blocking};

/// Longest prompt accepted from the UI.
const MAX_PROMPT_BYTES: usize = 64 * 1024;

fn bad(msg: impl Into<String>) -> IpcError {
    IpcError::new(IpcErrorCode::InvalidInput, msg)
}

fn io(e: std::io::Error) -> IpcError {
    IpcError::new(IpcErrorCode::Io, e.to_string())
}

fn now() -> i64 {
    core_storage::now_ms()
}

fn turn(
    mode: AssistantMode,
    role: ChatRole,
    text: String,
    agent: Option<AgentKind>,
) -> AssistantTurn {
    AssistantTurn {
        mode,
        role,
        text,
        at: now(),
        citations: Vec::new(),
        agent,
        failed: false,
    }
}

fn template_for(mode: AssistantMode) -> Result<&'static str, IpcError> {
    match mode {
        AssistantMode::Verifier => Ok(CLAUDE_VERIFIER),
        AssistantMode::Editor => Ok(CLAUDE_EDITOR),
        AssistantMode::NotebookLm => Err(bad(
            "NotebookLM mode is answered by the notebook, not an agent",
        )),
    }
}

/// The prompt for a Verifier/Editor request: workspace rules, mode rules, notebook link,
/// pinned chips, earlier turns of the mode and the question.
fn compose(ws: &WorkspaceHandles, app_data_dir: &Path, req: &AssistantRequest) -> Cmd<String> {
    if req.prompt.trim().is_empty() {
        return Err(bad("write a request first"));
    }
    if req.prompt.len() > MAX_PROMPT_BYTES {
        return Err(bad("the request is longer than 64 KiB"));
    }
    let cfg = fresh_config(&ws.root, &ws.fallback)?;
    let source = WorkspaceContextSource::new(
        &ws.root,
        Arc::clone(&ws.index),
        Arc::clone(&ws.literature),
        cfg.agent_rules.clone(),
        ws.id.clone(),
        mcp_permissions_path(app_data_dir),
    );
    let composed = ContextComposer::new(&source)
        .compose(&cfg.agent_rules, &req.chips)
        .map_err(|e| IpcError::new(IpcErrorCode::Storage, e.to_string()))?;
    let b: NotebookBinding = binding::load(&ws.root)?;
    let past = history::load_history(&ws.root).map_err(io)?;
    Ok(history::compose_prompt(&PromptParts {
        mode: req.mode,
        question: &req.prompt,
        instructions: &composed.instructions,
        context: &composed.context,
        notebook: b
            .notebook_id
            .as_deref()
            .map(|id| (id, b.notebook_title.as_deref())),
        active_path: req.active_path.as_deref(),
        history: &past,
    }))
}

#[tauri::command]
pub async fn assistant_status(state: AppStateRef<'_>) -> Cmd<AssistantStatus> {
    let ws = workspace_handles(&state)?;
    let app_data_dir = state.app_data_dir.clone();
    blocking(move || {
        let cfg = fresh_config(&ws.root, &ws.fallback)?;
        let trust = TrustStore::load(&app_data_dir.join(CLI_TRUST_FILE))?;
        let trusted = list_templates(&ws.root, &ws.id, &cfg.env, &trust)?
            .into_iter()
            .filter(|t| t.trusted && [CLAUDE_VERIFIER, CLAUDE_EDITOR, AGY].contains(&t.id.as_str()))
            .map(|t| t.id)
            .collect();
        Ok(AssistantStatus {
            agent: binding::load(&ws.root)?.preferred_agent,
            claude_available: resolve_program("claude").is_some(),
            agy_available: resolve_program("agy").is_some(),
            notebooklm_mcp_available: resolve_program("notebooklm-mcp").is_some(),
            trusted,
        })
    })
    .await
}

#[tauri::command]
pub async fn assistant_history(state: AppStateRef<'_>) -> Cmd<Vec<AssistantTurn>> {
    let ws = workspace_handles(&state)?;
    blocking(move || history::load_history(&ws.root).map_err(io)).await
}

#[tauri::command]
pub async fn assistant_clear(state: AppStateRef<'_>, mode: AssistantMode) -> Cmd<()> {
    let ws = workspace_handles(&state)?;
    blocking(move || history::clear(&ws.root, mode).map_err(io)).await
}

/// NotebookLM mode: a grounded answer from the linked notebook, recorded in the history.
#[tauri::command]
pub async fn assistant_ask_notebook(state: AppStateRef<'_>, query: NlmQuery) -> Cmd<NlmAnswer> {
    if query.prompt.trim().is_empty() {
        return Err(bad("ask a question"));
    }
    let ws = workspace_handles(&state)?;
    let state = Arc::clone(&state);
    blocking(move || {
        let mode = AssistantMode::NotebookLm;
        history::append(
            &ws.root,
            &turn(mode, ChatRole::User, query.prompt.clone(), None),
        )
        .map_err(io)?;
        let result = crate::notebooklm::ask(&state, &ws.root, &query);
        let reply = match &result {
            Ok(answer) => AssistantTurn {
                citations: answer.citations.clone(),
                ..turn(mode, ChatRole::Assistant, answer.answer.clone(), None)
            },
            Err(e) => AssistantTurn {
                failed: true,
                ..turn(mode, ChatRole::Assistant, e.message.clone(), None)
            },
        };
        history::append(&ws.root, &reply).map_err(io)?;
        result
    })
    .await
}

/// The prompt a Verifier/Editor request sends (the UI types it into `agy`).
#[tauri::command]
pub async fn assistant_compose(state: AppStateRef<'_>, request: AssistantRequest) -> Cmd<String> {
    template_for(request.mode)?;
    let ws = workspace_handles(&state)?;
    let app_data_dir = state.app_data_dir.clone();
    blocking(move || compose(&ws, &app_data_dir, &request)).await
}

/// Record a request sent to `agy` in the terminal (its reply stays in the terminal).
#[tauri::command]
pub async fn assistant_record(
    state: AppStateRef<'_>,
    mode: AssistantMode,
    prompt: String,
) -> Cmd<()> {
    let ws = workspace_handles(&state)?;
    blocking(move || {
        history::append(
            &ws.root,
            &turn(mode, ChatRole::User, prompt, Some(AgentKind::Antigravity)),
        )
        .map_err(io)
    })
    .await
}

/// Verifier/Editor with Claude Code: a structured run in the workspace. Events stream to
/// `on_event`; the reply is appended to the history when the run ends.
#[tauri::command]
pub async fn assistant_run(
    state: AppStateRef<'_>,
    request: AssistantRequest,
    on_event: Channel<CliEvent>,
) -> Cmd<u64> {
    let template_id = template_for(request.mode)?;
    let ws = workspace_handles(&state)?;
    let app_data_dir = state.app_data_dir.clone();
    blocking(move || {
        let prompt = compose(&ws, &app_data_dir, &request)?;
        let cfg = fresh_config(&ws.root, &ws.fallback)?;
        let trust = TrustStore::load(&app_data_dir.join(CLI_TRUST_FILE))?;
        let template = find_template(&ws.root, template_id)?;
        let linked = binding::load(&ws.root)?.notebook_id.is_some();
        let mcp = prepare_cli_mcp_config(&app_data_dir, &ws.id, &ws.root, linked);
        let spawn = CliSpawn {
            template_id: template_id.to_owned(),
            mode: CliMode::Structured,
            prompt: Some(prompt),
            cols: 120,
            rows: 40,
        };
        let req = SpawnRequest {
            workspace: &ws.id,
            root: &ws.root,
            env: &cfg.env,
            template: &template,
            spawn: &spawn,
            mcp_config: mcp.as_deref(),
        };
        let mode = request.mode;
        history::append(
            &ws.root,
            &turn(
                mode,
                ChatRole::User,
                request.prompt.clone(),
                Some(AgentKind::ClaudeCode),
            ),
        )
        .map_err(io)?;
        let root = ws.root.clone();
        let reply = Arc::new(Mutex::new((String::new(), false)));
        let pid = ws.cli.spawn(&trust, &req, move |ev| {
            match &ev {
                CliEvent::Agent {
                    event: AgentEvent::TextDelta { text },
                } => reply.lock().0.push_str(text),
                CliEvent::Agent {
                    event: AgentEvent::Error { message, .. },
                } => {
                    let mut r = reply.lock();
                    r.1 = true;
                    if r.0.is_empty() {
                        r.0.clone_from(message);
                    }
                }
                CliEvent::Exited { code } => {
                    let (text, errored) = std::mem::take(&mut *reply.lock());
                    let failed = errored || *code != Some(0) || text.trim().is_empty();
                    let entry = AssistantTurn {
                        failed,
                        ..turn(mode, ChatRole::Assistant, text, Some(AgentKind::ClaudeCode))
                    };
                    if let Err(e) = history::append(&root, &entry) {
                        eprintln!("[assistant] cannot record the reply: {e}");
                    }
                }
                _ => {}
            }
            let _ = on_event.send(ev);
        })?;
        Ok(pid)
    })
    .await
}

/// Where a NotebookLM citation points in its workspace file.
#[tauri::command]
pub async fn assistant_locate(
    state: AppStateRef<'_>,
    path: String,
    cited_text: String,
) -> Cmd<CitationTarget> {
    let ws = workspace_handles(&state)?;
    let rel = crate::notebooklm::safe_rel(&path)?;
    blocking(move || {
        Ok(core_notebooklm::citation::locate(
            &ws.root,
            &rel,
            &cited_text,
        ))
    })
    .await
}

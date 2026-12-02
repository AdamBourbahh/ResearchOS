//! Gemini Notebook (NotebookLM) commands: thin wrappers over `core_notebooklm` for the
//! active workspace. The `nlm` binary is looked up on every call (it may be installed while
//! the app runs); an expired login surfaces as `IpcErrorCode::AuthExpired`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use core_domain::{
    ARTIFACTS_DIR, IpcError, IpcErrorCode, NlmAnswer, NlmHealth, NlmNotebook, NlmQuery, NlmSource,
    NotebookBinding, SourceSyncStatus, StudioArtifact, StudioKind, SyncReport,
};
use core_notebooklm::{Children, HashCache, Nlm, NlmError, ProcessRunner, binding};

use crate::commands::{AppStateRef, Cmd, blocking};
use crate::state::AppState;

/// `nlm` processes and file hashes shared by every NotebookLM command.
#[derive(Debug, Default)]
pub struct NotebookLmState {
    pub children: Children,
    pub hashes: HashCache,
}

fn bad(msg: impl Into<String>) -> IpcError {
    IpcError::new(IpcErrorCode::InvalidInput, msg)
}

fn now_ms() -> i64 {
    core_storage::now_ms()
}

/// The `nlm` CLI, run inside `cwd`.
fn nlm(state: &AppState, cwd: &Path) -> Result<Nlm<ProcessRunner>, IpcError> {
    let program = core_agents::cli::resolve_program("nlm").ok_or(NlmError::NotInstalled)?;
    Ok(Nlm::new(
        ProcessRunner::new(program, state.notebooklm.children.clone()).in_dir(cwd),
    ))
}

/// Root of the open workspace.
fn root(state: &AppState) -> Result<PathBuf, IpcError> {
    state
        .active
        .read()
        .as_ref()
        .map(|a| PathBuf::from(&a.workspace.root))
        .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))
}

/// A workspace-relative path that stays inside the workspace.
pub(crate) fn safe_rel(rel: &str) -> Result<String, IpcError> {
    let rel = rel.trim().replace('\\', "/");
    let path = Path::new(&rel);
    if rel.is_empty()
        || path.is_absolute()
        || path
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(bad(format!("{rel:?} is not a path inside the workspace")));
    }
    Ok(rel)
}

fn bound_notebook(binding: &NotebookBinding) -> Result<String, IpcError> {
    binding
        .notebook_id
        .clone()
        .ok_or_else(|| bad("link this workspace to a Gemini Notebook first"))
}

#[tauri::command]
pub async fn nlm_health(state: AppStateRef<'_>) -> Cmd<NlmHealth> {
    let state = Arc::clone(&state);
    blocking(move || {
        let cwd = std::env::temp_dir();
        match nlm(&state, &cwd) {
            Ok(nlm) => Ok(nlm.health()?),
            Err(_) => Ok(NlmHealth::NotInstalled),
        }
    })
    .await
}

/// Run `nlm login` (opens the browser to renew the saved Google login), then re-check.
#[tauri::command]
pub async fn nlm_login(state: AppStateRef<'_>) -> Cmd<NlmHealth> {
    let state = Arc::clone(&state);
    blocking(move || {
        let nlm = nlm(&state, &std::env::temp_dir())?;
        nlm.login()?;
        Ok(nlm.health()?)
    })
    .await
}

#[tauri::command]
pub async fn nlm_notebooks(state: AppStateRef<'_>) -> Cmd<Vec<NlmNotebook>> {
    let state = Arc::clone(&state);
    blocking(move || Ok(nlm(&state, &std::env::temp_dir())?.notebooks()?)).await
}

#[tauri::command]
pub async fn nlm_binding(state: AppStateRef<'_>) -> Cmd<NotebookBinding> {
    let root = root(&state)?;
    blocking(move || Ok(binding::load(&root)?)).await
}

/// Link the workspace to an existing notebook, to a new one called `create_title`, or (both
/// `None`) unlink it. Changing notebook forgets which files were synced.
#[tauri::command]
pub async fn nlm_bind(
    state: AppStateRef<'_>,
    notebook_id: Option<String>,
    create_title: Option<String>,
) -> Cmd<NotebookBinding> {
    let root = root(&state)?;
    let state = Arc::clone(&state);
    blocking(move || {
        let mut b = binding::load(&root)?;
        let target = match (create_title.map(|t| t.trim().to_owned()), notebook_id) {
            (Some(title), _) if !title.is_empty() => {
                Some(nlm(&state, &root)?.create_notebook(&title)?)
            }
            (_, Some(id)) => {
                let found = nlm(&state, &root)?
                    .notebooks()?
                    .into_iter()
                    .find(|n| n.id == id)
                    .ok_or_else(|| bad("that notebook is not in your Gemini Notebook account"))?;
                Some(found)
            }
            _ => None,
        };
        let new_id = target.as_ref().map(|n| n.id.clone());
        if new_id != b.notebook_id {
            b.synced_sources.clear();
        }
        b.notebook_id = new_id;
        b.notebook_title = target.map(|n| n.title);
        binding::save(&root, &b)?;
        Ok(b)
    })
    .await
}

/// Save the workspace's agent and Python environment preferences.
#[tauri::command]
pub async fn nlm_preferences(
    state: AppStateRef<'_>,
    preferred_agent: core_domain::AgentKind,
    preferred_python_env: Option<String>,
) -> Cmd<NotebookBinding> {
    let root = root(&state)?;
    blocking(move || {
        let mut b = binding::load(&root)?;
        b.preferred_agent = preferred_agent;
        b.preferred_python_env = preferred_python_env.filter(|e| !e.trim().is_empty());
        binding::save(&root, &b)?;
        Ok(b)
    })
    .await
}

/// Sync badge of every workspace file that can become a source.
#[tauri::command]
pub async fn nlm_sync_status(state: AppStateRef<'_>) -> Cmd<Vec<SourceSyncStatus>> {
    let root = root(&state)?;
    let state = Arc::clone(&state);
    blocking(move || {
        let b = binding::load(&root)?;
        Ok(binding::statuses(&root, &b, &state.notebooklm.hashes))
    })
    .await
}

#[tauri::command]
pub async fn nlm_sync(state: AppStateRef<'_>, paths: Vec<String>) -> Cmd<SyncReport> {
    let root = root(&state)?;
    let paths = paths
        .iter()
        .map(|p| safe_rel(p))
        .collect::<Result<Vec<_>, _>>()?;
    let state = Arc::clone(&state);
    blocking(move || {
        let mut b = binding::load(&root)?;
        let nlm = nlm(&state, &root)?;
        Ok(binding::sync(
            &nlm,
            &root,
            &mut b,
            &paths,
            &state.notebooklm.hashes,
            now_ms(),
        )?)
    })
    .await
}

#[tauri::command]
pub async fn nlm_sources(state: AppStateRef<'_>) -> Cmd<Vec<NlmSource>> {
    let root = root(&state)?;
    let state = Arc::clone(&state);
    blocking(move || {
        let b = binding::load(&root)?;
        let mut sources = nlm(&state, &root)?.sources(&bound_notebook(&b)?)?;
        binding::annotate_sources(&b, &mut sources);
        Ok(sources)
    })
    .await
}

/// Grounded answer from the notebook linked to the workspace at `root`, with citations
/// mapped back to workspace files. Blocking.
pub(crate) fn ask(state: &AppState, root: &Path, query: &NlmQuery) -> Result<NlmAnswer, IpcError> {
    let b = binding::load(root)?;
    let mut answer = nlm(state, root)?.query(&bound_notebook(&b)?, query)?;
    binding::annotate_answer(&b, &mut answer);
    Ok(answer)
}

/// Grounded answer from the linked notebook (only its sources; no local agent involved).
#[tauri::command]
pub async fn nlm_query(state: AppStateRef<'_>, query: NlmQuery) -> Cmd<NlmAnswer> {
    if query.prompt.trim().is_empty() {
        return Err(bad("ask a question"));
    }
    let root = root(&state)?;
    let state = Arc::clone(&state);
    blocking(move || ask(&state, &root, &query)).await
}

#[tauri::command]
pub async fn nlm_studio_create(
    state: AppStateRef<'_>,
    kind: StudioKind,
    source_ids: Vec<String>,
) -> Cmd<StudioArtifact> {
    let root = root(&state)?;
    let state = Arc::clone(&state);
    blocking(move || {
        let b = binding::load(&root)?;
        Ok(nlm(&state, &root)?.studio_create(&bound_notebook(&b)?, kind, &source_ids)?)
    })
    .await
}

#[tauri::command]
pub async fn nlm_studio_status(state: AppStateRef<'_>) -> Cmd<Vec<StudioArtifact>> {
    let root = root(&state)?;
    let state = Arc::clone(&state);
    blocking(move || {
        let b = binding::load(&root)?;
        Ok(nlm(&state, &root)?.studio_status(&bound_notebook(&b)?)?)
    })
    .await
}

/// Download a completed artifact into `<workspace>/artifacts/`; returns its relative path.
#[tauri::command]
pub async fn nlm_studio_download(
    state: AppStateRef<'_>,
    kind: StudioKind,
    artifact_id: String,
) -> Cmd<String> {
    let short: String = artifact_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect();
    if short.is_empty() {
        return Err(bad("unknown artifact"));
    }
    let root = root(&state)?;
    let state = Arc::clone(&state);
    blocking(move || {
        let b = binding::load(&root)?;
        let rel = format!(
            "{ARTIFACTS_DIR}/{}-{short}.{}",
            kind.remote_type().replace('_', "-"),
            core_notebooklm::artifact_extension(kind)
        );
        let dest = root.join(&rel);
        std::fs::create_dir_all(dest.parent().unwrap_or(&root))
            .map_err(|e| IpcError::new(IpcErrorCode::Io, e.to_string()))?;
        nlm(&state, &root)?.download(&bound_notebook(&b)?, kind, &artifact_id, &dest)?;
        Ok(rel)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_must_stay_inside() {
        assert_eq!(safe_rel(" notes\\a.md ").expect("ok"), "notes/a.md");
        for bad_path in ["", "../x.md", "/etc/passwd", "a/../../b", "./a"] {
            assert!(safe_rel(bad_path).is_err(), "{bad_path}");
        }
    }
}

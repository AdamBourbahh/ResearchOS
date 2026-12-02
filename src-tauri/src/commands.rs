//! Thin Tauri commands: validate, offload blocking work, map errors to `IpcError`.
//! Every command is listed once in `lib.rs` `generate_handler!` and in `build.rs`.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use core_domain::{
    CommandEntry, IndexEvent, IndexStats, IpcError, IpcErrorCode, NoteContent, NoteId, NoteSummary,
    SearchHit, SearchQuery, SearchScope, Workspace, WorkspaceId, WorkspaceKind, WorkspaceSummary,
};
use tauri::State;
use tauri::ipc::Channel;

use crate::state::{Active, AppState};

pub(crate) type Cmd<T> = Result<T, IpcError>;
pub(crate) type AppStateRef<'a> = State<'a, Arc<AppState>>;

pub(crate) async fn blocking<T, F>(f: F) -> Cmd<T>
where
    T: Send + 'static,
    F: FnOnce() -> Cmd<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| IpcError::new(IpcErrorCode::Internal, format!("worker failed: {e}")))?
}

fn abs_root(root: &str) -> Cmd<PathBuf> {
    let p = PathBuf::from(root.trim());
    if p.as_os_str().is_empty() || !p.is_absolute() {
        return Err(IpcError::new(
            IpcErrorCode::InvalidInput,
            "workspace path must be absolute",
        ));
    }
    Ok(p)
}

/// Replaces the open workspace (old watcher/index dropped) and records it in the registry.
pub(crate) fn activate(state: &AppState, workspace: Workspace) -> Cmd<Workspace> {
    let commands = state.commands.lock().clone();
    // Drop the previous workspace first so its watcher stops before the new one starts.
    state.active.write().take();
    state.library_indexes.forget(&workspace.id);
    let active = Active::start(
        workspace.clone(),
        commands,
        state.sink.clone(),
        Arc::clone(&state.keystore),
        state.app_data_dir.clone(),
    )?;
    state.install_active(active);
    state.registry.lock().touch(&workspace)?;
    Ok(workspace)
}

#[tauri::command]
pub fn app_ready() -> f64 {
    let ms = crate::ms_since_start();
    eprintln!("[all-in-one] first paint reported after {ms:.1} ms");
    if std::env::var_os("RESEARCHOS_EXIT_AFTER_READY").is_some() {
        std::process::exit(0);
    }
    ms
}

#[tauri::command]
pub async fn workspace_list(state: AppStateRef<'_>) -> Cmd<Vec<WorkspaceSummary>> {
    let state = Arc::clone(&state);
    blocking(move || Ok(crate::library::list_workspaces(&state))).await
}

#[tauri::command]
pub async fn workspace_current(state: AppStateRef<'_>) -> Cmd<Option<Workspace>> {
    let state = Arc::clone(&state);
    blocking(move || {
        state.wait_boot();
        Ok(state.active.read().as_ref().map(|a| a.workspace.clone()))
    })
    .await
}

#[tauri::command]
/// Creates a workspace in `root`, or in a new folder of the library when `root` is `None`.
pub async fn workspace_create(
    state: AppStateRef<'_>,
    root: Option<String>,
    name: String,
    kind: WorkspaceKind,
) -> Cmd<Workspace> {
    let root = root.as_deref().map(abs_root).transpose()?;
    let state = Arc::clone(&state);
    blocking(move || {
        state.wait_boot();
        let root = match root {
            Some(root) => root,
            None => crate::library::new_workspace_root(&state, &name)?,
        };
        let ws = core_storage::create_workspace(&root, &name, kind)?;
        let ws = activate(&state, ws)?;
        crate::knowledge::warm_library(Arc::clone(&state));
        Ok(ws)
    })
    .await
}

#[tauri::command]
pub async fn workspace_open(state: AppStateRef<'_>, root: String) -> Cmd<Workspace> {
    let root = abs_root(&root)?;
    let state = Arc::clone(&state);
    blocking(move || {
        state.wait_boot();
        let ws = core_storage::open_workspace(&root)?;
        let ws = activate(&state, ws)?;
        crate::knowledge::warm_library(Arc::clone(&state));
        Ok(ws)
    })
    .await
}

#[tauri::command]
pub async fn workspace_forget(state: AppStateRef<'_>, id: WorkspaceId) -> Cmd<bool> {
    let state = Arc::clone(&state);
    blocking(move || Ok(state.registry.lock().remove(&id)?)).await
}

/// Subscribes the UI to indexer events. Immediately replays the current state so a
/// subscription made after a fast scan still sees `scanFinished`.
#[tauri::command]
pub async fn workspace_events(state: AppStateRef<'_>, on_event: Channel<IndexEvent>) -> Cmd<()> {
    state.sink.set(on_event);
    let snapshot = state
        .active
        .read()
        .as_ref()
        .map(|a| (Arc::clone(&a.index), a.scanning.load(Ordering::Acquire)));
    if let Some((index, scanning)) = snapshot {
        let sink = state.sink.clone();
        blocking(move || {
            if scanning {
                sink.emit(IndexEvent::ScanStarted);
            } else {
                sink.emit(IndexEvent::ScanFinished {
                    stats: index.stats()?,
                });
            }
            Ok(())
        })
        .await?;
    }
    Ok(())
}

#[tauri::command]
pub async fn commands_register(state: AppStateRef<'_>, commands: Vec<CommandEntry>) -> Cmd<()> {
    state.register_commands(commands);
    Ok(())
}

/// Palette search; `Library` scope adds the notes of every other workspace.
#[tauri::command]
pub async fn search_query(
    state: AppStateRef<'_>,
    query: SearchQuery,
    scope: Option<SearchScope>,
) -> Cmd<Vec<SearchHit>> {
    let index = state.index()?;
    if scope != Some(SearchScope::Library) {
        return blocking(move || Ok(index.search(&query)?)).await;
    }
    let state = Arc::clone(&state);
    blocking(move || {
        let peers = crate::knowledge::peers(&state);
        Ok(core_storage::library_index::search(&index, &peers, &query)?)
    })
    .await
}

#[tauri::command]
pub async fn notes_list(state: AppStateRef<'_>) -> Cmd<Vec<NoteSummary>> {
    let index = state.index()?;
    blocking(move || Ok(index.list_notes()?)).await
}

#[tauri::command]
pub async fn note_read(state: AppStateRef<'_>, id: NoteId) -> Cmd<NoteContent> {
    let index = state.index()?;
    blocking(move || Ok(index.read_note(&id)?)).await
}

#[tauri::command]
pub async fn index_status(state: AppStateRef<'_>) -> Cmd<IndexStats> {
    let index = state.index()?;
    blocking(move || Ok(index.stats()?)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abs_root_rejects_relative_and_empty() {
        assert!(abs_root("").is_err());
        assert!(abs_root("   ").is_err());
        assert!(abs_root("notes/thesis").is_err());
        let abs = if cfg!(windows) {
            r"C:\data\thesis"
        } else {
            "/data/thesis"
        };
        assert_eq!(
            abs_root(&format!("  {abs} ")).expect("absolute"),
            PathBuf::from(abs)
        );
    }

    #[test]
    fn activate_registers_workspace_and_index_is_queryable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("ws");
        let ws =
            core_storage::create_workspace(&root, "Test", WorkspaceKind::Research).expect("create");
        std::fs::write(root.join("notes").join("a.md"), "# Attention\nbody").expect("write");
        let registry =
            core_storage::Registry::load(&dir.path().join("registry.json")).expect("registry");
        let state = AppState::new(registry);
        state.wait_boot();
        assert!(state.index().is_err(), "no workspace before activate");
        activate(&state, ws.clone()).expect("activate");
        assert_eq!(state.registry.lock().list().len(), 1);
        let index = state.index().expect("index");
        // The background scan may still run; a direct scan makes the assertion deterministic.
        index.full_scan(&mut |_, _| {}).expect("scan");
        let hits = index.search(&SearchQuery::new("atten")).expect("search");
        assert_eq!(hits.first().map(|h| h.ref_id.as_str()), Some("notes/a"));
        state.active.write().take();
    }
}

//! Phase 2 commands: editing, link resolution, backlinks, completion and the knowledge graph.
//! Resolution, backlinks, completion and the library graph reach every workspace of the
//! library (see `core_storage::library_index`).

use std::path::PathBuf;
use std::sync::Arc;

use core_domain::{
    Backlink, CompletionItem, CompletionQuery, GraphData, GraphScope, IpcError, IpcErrorCode,
    NoteContent, NoteCreate, NoteFileOperation, NoteFileResult, NoteId, NoteRef, NoteSaved,
    NoteWrite, UnlinkedMention,
};
use core_storage::Index;
use core_storage::library_index::{self, Local, Peer, PeerSpec};

use crate::commands::{AppStateRef, Cmd, blocking};
use crate::state::AppState;

/// Unlinked mentions shown per note; more is noise in a side panel.
const UNLINKED_LIMIT: usize = 100;
/// Largest note the editor may save in one call (keeps IPC payloads sane).
const MAX_NOTE_BYTES: usize = 8 * 1024 * 1024;

/// Indexes of every available workspace except the open one and the Inbox. Blocking.
pub(crate) fn peers(state: &AppState) -> Vec<Peer> {
    let active = state.active.read().as_ref().map(|a| a.workspace.id.clone());
    let inbox = core_storage::workspace_id_for(&state.library.read().join("Inbox"));
    let specs: Vec<PeerSpec> = crate::library::list_workspaces(state)
        .into_iter()
        .filter(|w| w.available && Some(&w.id) != active.as_ref() && w.id != inbox)
        .map(|w| PeerSpec {
            id: w.id,
            root: PathBuf::from(w.root),
            name: w.name,
            subject: w.subject,
        })
        .collect();
    state.library_indexes.peers(&specs)
}

/// Open (and rescan) the other workspaces' indexes off the UI path after a workspace opens,
/// so the first library search does not pay for it.
pub(crate) fn warm_library(state: Arc<AppState>) {
    let spawned = std::thread::Builder::new()
        .name("ros-library-warm".into())
        .spawn(move || drop(peers(&state)));
    if let Err(error) = spawned {
        eprintln!("[library] cannot start the warm-up thread: {error}");
    }
}

/// The open workspace's index and the labels links use to name it.
fn local(state: &AppState) -> Result<(Arc<Index>, Vec<String>), IpcError> {
    let active = state.active.read();
    let a = active
        .as_ref()
        .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))?;
    let config = &a.workspace.config;
    Ok((
        Arc::clone(&a.index),
        library_index::labels(&config.name, config.subject.as_deref()),
    ))
}

#[tauri::command]
pub async fn note_write(state: AppStateRef<'_>, write: NoteWrite) -> Cmd<NoteSaved> {
    if write.text.len() > MAX_NOTE_BYTES {
        return Err(IpcError::new(
            IpcErrorCode::InvalidInput,
            format!("note is larger than {} MB", MAX_NOTE_BYTES / (1024 * 1024)),
        ));
    }
    let index = state.index()?;
    blocking(move || Ok(index.write_note(&write)?)).await
}

#[tauri::command]
pub async fn note_create(state: AppStateRef<'_>, create: NoteCreate) -> Cmd<NoteContent> {
    let index = state.index()?;
    blocking(move || Ok(index.create_note(&create)?)).await
}

#[tauri::command]
pub async fn note_file_operation(
    state: AppStateRef<'_>,
    operation: NoteFileOperation,
) -> Cmd<NoteFileResult> {
    let index = state.index()?;
    blocking(move || Ok(index.note_file_operation(operation)?)).await
}

#[tauri::command]
pub async fn note_folder_create(
    state: AppStateRef<'_>,
    parent: Option<String>,
    name: String,
) -> Cmd<String> {
    let index = state.index()?;
    blocking(move || Ok(index.create_note_folder(parent.as_deref(), &name)?)).await
}

#[tauri::command]
pub async fn note_folders(state: AppStateRef<'_>) -> Cmd<Vec<String>> {
    let index = state.index()?;
    blocking(move || Ok(index.note_folders()?)).await
}

/// Resolve a link target in the open workspace only (embeds, document links).
#[tauri::command]
pub async fn note_resolve(state: AppStateRef<'_>, target: String) -> Cmd<Option<NoteId>> {
    let index = state.index()?;
    blocking(move || Ok(index.resolve(&target)?)).await
}

/// Where a followed link leads: the open workspace, a `label:note` workspace, or the one
/// other workspace that has the note.
#[tauri::command]
pub async fn note_locate(state: AppStateRef<'_>, target: String) -> Cmd<Option<NoteRef>> {
    let (index, labels) = local(&state)?;
    let state = Arc::clone(&state);
    blocking(move || {
        let peers = peers(&state);
        let local = Local {
            index: &index,
            labels,
        };
        Ok(library_index::locate(&local, &peers, &target)?)
    })
    .await
}

#[tauri::command]
pub async fn links_backlinks(state: AppStateRef<'_>, id: NoteId) -> Cmd<Vec<Backlink>> {
    let (index, labels) = local(&state)?;
    let state = Arc::clone(&state);
    blocking(move || {
        let peers = peers(&state);
        let local = Local {
            index: &index,
            labels,
        };
        Ok(library_index::backlinks(&local, &peers, &id)?)
    })
    .await
}

#[tauri::command]
pub async fn links_unlinked(state: AppStateRef<'_>, id: NoteId) -> Cmd<Vec<UnlinkedMention>> {
    let index = state.index()?;
    blocking(move || Ok(index.unlinked_mentions(&id, UNLINKED_LIMIT)?)).await
}

#[tauri::command]
pub async fn complete_links(
    state: AppStateRef<'_>,
    query: CompletionQuery,
) -> Cmd<Vec<CompletionItem>> {
    let index = state.index()?;
    let state = Arc::clone(&state);
    blocking(move || {
        let peers = peers(&state);
        Ok(library_index::complete(&index, &peers, &query)?)
    })
    .await
}

#[tauri::command]
pub async fn graph_query(state: AppStateRef<'_>, scope: GraphScope) -> Cmd<GraphData> {
    if let GraphScope::Local { depth, .. } = &scope
        && !(1..=3).contains(depth)
    {
        return Err(IpcError::new(
            IpcErrorCode::InvalidInput,
            "graph depth must be 1..=3",
        ));
    }
    if scope != GraphScope::Library {
        let index = state.index()?;
        return blocking(move || Ok(index.graph(&scope)?)).await;
    }
    let (index, labels) = local(&state)?;
    let state = Arc::clone(&state);
    blocking(move || {
        let peers = peers(&state);
        let local = Local {
            index: &index,
            labels,
        };
        Ok(library_index::graph(&local, &peers)?)
    })
    .await
}

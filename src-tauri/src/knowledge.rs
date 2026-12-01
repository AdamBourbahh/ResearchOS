//! Phase 2 commands: editing, link resolution, backlinks, completion and the knowledge graph.

use core_domain::{
    Backlink, CompletionItem, CompletionQuery, GraphData, GraphScope, IpcError, IpcErrorCode,
    NoteContent, NoteCreate, NoteFileOperation, NoteFileResult, NoteId, NoteSaved, NoteWrite,
    UnlinkedMention,
};

use crate::commands::{AppStateRef, Cmd, blocking};

/// Unlinked mentions shown per note; more is noise in a side panel.
const UNLINKED_LIMIT: usize = 100;
/// Largest note the editor may save in one call (keeps IPC payloads sane).
const MAX_NOTE_BYTES: usize = 8 * 1024 * 1024;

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

#[tauri::command]
pub async fn note_resolve(state: AppStateRef<'_>, target: String) -> Cmd<Option<NoteId>> {
    let index = state.index()?;
    blocking(move || Ok(index.resolve(&target)?)).await
}

#[tauri::command]
pub async fn links_backlinks(state: AppStateRef<'_>, id: NoteId) -> Cmd<Vec<Backlink>> {
    let index = state.index()?;
    blocking(move || Ok(index.backlinks(&id)?)).await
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
    blocking(move || Ok(index.complete(&query)?)).await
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
    let index = state.index()?;
    blocking(move || Ok(index.graph(&scope)?)).await
}

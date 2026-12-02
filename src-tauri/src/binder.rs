//! Tablet/handwritten PDF workflow commands: highlights into `<name>.notes.md` with page
//! references, and page images saved for the agent to transcribe.

use std::path::PathBuf;
use std::sync::Arc;

use core_domain::{IpcError, IpcErrorCode};

use crate::commands::{AppStateRef, Cmd, blocking};
use crate::notebooklm::safe_rel;

fn pdf_rel(path: &str) -> Result<String, IpcError> {
    let rel = safe_rel(path)?;
    if !rel.to_ascii_lowercase().ends_with(".pdf") {
        return Err(IpcError::new(IpcErrorCode::InvalidInput, "not a PDF"));
    }
    Ok(rel)
}

/// Root and index of the open workspace.
fn workspace(
    state: &crate::state::AppState,
) -> Result<(PathBuf, Arc<core_storage::Index>), IpcError> {
    let active = state.active.read();
    let a = active
        .as_ref()
        .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))?;
    Ok((PathBuf::from(&a.workspace.root), Arc::clone(&a.index)))
}

/// Note id of a workspace-relative Markdown path.
fn note_id(rel: &str) -> String {
    rel.strip_suffix(".md").unwrap_or(rel).to_owned()
}

/// The PDF's notes file (created when missing), indexed so it opens as a note; returns its id.
#[tauri::command]
pub async fn pdf_notes_open(state: AppStateRef<'_>, path: String) -> Cmd<String> {
    let rel = pdf_rel(&path)?;
    let (root, index) = workspace(&state)?;
    blocking(move || {
        let notes = core_storage::pdf_notes::ensure(&root, &rel)?;
        index.apply_changes(&[root.join(&notes)])?;
        Ok(note_id(&notes))
    })
    .await
}

/// Append a highlight from `page` (and an optional comment) to the PDF's notes file.
#[tauri::command]
pub async fn pdf_notes_add(
    state: AppStateRef<'_>,
    path: String,
    page: u32,
    text: String,
    comment: String,
) -> Cmd<String> {
    if text.trim().is_empty() {
        return Err(IpcError::new(
            IpcErrorCode::InvalidInput,
            "select some text first",
        ));
    }
    let rel = pdf_rel(&path)?;
    let (root, index) = workspace(&state)?;
    blocking(move || {
        let notes = core_storage::pdf_notes::append(&root, &rel, page.max(1), &text, &comment)?;
        index.apply_changes(&[root.join(&notes)])?;
        Ok(note_id(&notes))
    })
    .await
}

/// Save a rendered page (PNG, base64) under the agent context; returns its relative path.
#[tauri::command]
pub async fn pdf_page_image(
    state: AppStateRef<'_>,
    path: String,
    page: u32,
    png_base64: String,
) -> Cmd<String> {
    const MAX_BASE64: usize = 40 * 1024 * 1024;
    if png_base64.len() > MAX_BASE64 {
        return Err(IpcError::new(
            IpcErrorCode::InvalidInput,
            "page image is too large",
        ));
    }
    let rel = pdf_rel(&path)?;
    let (root, _) = workspace(&state)?;
    blocking(move || {
        core_notebooklm::AgentContext::new(&root)
            .save_page_image(&rel, page.max(1), &png_base64)
            .map_err(|e| IpcError::new(IpcErrorCode::InvalidInput, e.to_string()))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_workspace_pdfs() {
        assert_eq!(pdf_rel("lectures/w3.PDF").expect("ok"), "lectures/w3.PDF");
        assert!(pdf_rel("notes/a.md").is_err());
        assert!(pdf_rel("../a.pdf").is_err());
        assert_eq!(note_id("lectures/w3.notes.md"), "lectures/w3.notes");
    }
}

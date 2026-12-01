use core_domain::{
    ConceptCatalog, ExportProgress, ExportReceipt, IpcError, IpcErrorCode, ReviewQueue,
    ReviewRequest, StudyExport,
};
use tauri::{AppHandle, ipc::Channel};
use tauri_plugin_dialog::DialogExt;

use crate::commands::{AppStateRef, Cmd, blocking};

#[tauri::command]
pub async fn study_concepts(state: AppStateRef<'_>) -> Cmd<ConceptCatalog> {
    let study = state.learning()?;
    blocking(move || study.concepts()).await
}

#[tauri::command]
pub async fn study_export(
    app: AppHandle,
    state: AppStateRef<'_>,
    kind: StudyExport,
    progress: Channel<ExportProgress>,
) -> Cmd<Option<ExportReceipt>> {
    let study = state.learning()?;
    // Evaluated at export time so edits to denyPaths apply immediately; fail-closed.
    let deny_rules = crate::agents::active_deny_rules(&state)?;
    let (label, ext, name) = match kind {
        StudyExport::Capsule => ("Reproducibility capsule", "zip", "research-capsule.zip"),
        StudyExport::Latex => ("LaTeX study sheet", "tex", "study.tex"),
        StudyExport::Bibtex => ("BibTeX bibliography", "bib", "references.bib"),
    };
    blocking(move || {
        let file = app
            .dialog()
            .file()
            .set_title(label)
            .add_filter(label, &[ext])
            .set_file_name(name)
            .blocking_save_file();
        let Some(file) = file else { return Ok(None) };
        let path = file
            .into_path()
            .map_err(|error| IpcError::new(IpcErrorCode::InvalidInput, error.to_string()))?;
        study
            .export(kind, &path, &|rel| deny_rules.denies(rel), |update| {
                let _ = progress.send(update);
            })
            .map(Some)
    })
    .await
}

#[tauri::command]
pub async fn study_queue(state: AppStateRef<'_>) -> Cmd<ReviewQueue> {
    let study = state.learning()?;
    blocking(move || study.queue(core_storage::now_ms())).await
}

#[tauri::command]
pub async fn study_review(state: AppStateRef<'_>, request: ReviewRequest) -> Cmd<()> {
    let study = state.learning()?;
    blocking(move || study.review(request, core_storage::now_ms())).await
}

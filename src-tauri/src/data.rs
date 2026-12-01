use crate::commands::{AppStateRef, Cmd, blocking};
use core_domain::data::{NoteViewPage, NoteViewQuery, SheetEdit, SheetFile, SheetPage, SheetQuery};
use core_domain::{BandMode, IpcError, IpcErrorCode};
use std::path::Path;
use tauri::{AppHandle, ipc::Response};
use tauri_plugin_dialog::DialogExt;

#[tauri::command]
pub async fn note_view_query(state: AppStateRef<'_>, query: NoteViewQuery) -> Cmd<NoteViewPage> {
    let index = state.index()?;
    blocking(move || Ok(index.note_view(&query)?)).await
}

#[tauri::command]
pub async fn sheet_open(
    app: AppHandle,
    state: AppStateRef<'_>,
    path: Option<String>,
) -> Cmd<Option<SheetFile>> {
    let sheets = state.sheets()?;
    blocking(move || {
        let picked = match path {
            Some(path) => Some(path.into()),
            None => app
                .dialog()
                .file()
                .set_title("Open workspace CSV")
                .add_filter("CSV spreadsheet", &["csv"])
                .blocking_pick_file()
                .map(|file| file.into_path())
                .transpose()
                .map_err(|error| IpcError::new(IpcErrorCode::InvalidInput, error.to_string()))?,
        };
        picked
            .as_deref()
            .map(|path: &Path| sheets.open(path).map_err(Into::into))
            .transpose()
    })
    .await
}

#[tauri::command]
pub async fn sheet_page(state: AppStateRef<'_>, query: SheetQuery) -> Cmd<SheetPage> {
    let sheets = state.sheets()?;
    blocking(move || Ok(sheets.page(&query)?)).await
}

#[tauri::command]
pub async fn sheet_save(
    state: AppStateRef<'_>,
    path: String,
    revision: String,
    edits: Vec<SheetEdit>,
) -> Cmd<SheetFile> {
    let sheets = state.sheets()?;
    blocking(move || Ok(sheets.save(&path, &revision, edits)?)).await
}

#[tauri::command]
pub async fn sheet_chart(
    state: AppStateRef<'_>,
    path: String,
    revision: String,
    column: u32,
) -> Cmd<Response> {
    let sheets = state.sheets()?;
    blocking(move || {
        let (x, y, n_source) = sheets.chart(&path, &revision, column)?;
        let sample = core_lab::Series {
            id: column.to_string(),
            x,
            y,
            lo: None,
            hi: None,
            n_source,
        };
        Ok(Response::new(core_lab::encode(&[sample], BandMode::None)?))
    })
    .await
}

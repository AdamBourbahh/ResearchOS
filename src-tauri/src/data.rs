use crate::commands::{AppStateRef, Cmd, blocking};
use core_domain::data::{NoteViewPage, NoteViewQuery, SheetEdit, SheetFile, SheetPage, SheetQuery};
use core_domain::{BandMode, IpcError, IpcErrorCode};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, ipc::Response};
use tauri_plugin_dialog::DialogExt;

#[tauri::command]
pub async fn note_view_query(state: AppStateRef<'_>, query: NoteViewQuery) -> Cmd<NoteViewPage> {
    let index = state.index()?;
    blocking(move || Ok(index.note_view(&query)?)).await
}

/// Canonical path of `requested` (absolute, or relative to `root`) when it is an existing
/// file inside the workspace.
fn inside(root: &Path, requested: &Path) -> Result<PathBuf, IpcError> {
    let io = |e: std::io::Error| IpcError::new(IpcErrorCode::Io, e.to_string());
    let root = root.canonicalize().map_err(io)?;
    let file = root.join(requested).canonicalize().map_err(io)?;
    if !file.starts_with(&root) || !file.is_file() {
        return Err(IpcError::new(
            IpcErrorCode::InvalidInput,
            "choose a file inside the open workspace",
        ));
    }
    Ok(file)
}

fn workspace_root(state: &crate::state::AppState) -> Result<PathBuf, IpcError> {
    state
        .active
        .read()
        .as_ref()
        .map(|a| PathBuf::from(&a.workspace.root))
        .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))
}

fn is_parquet(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("parquet") || e.eq_ignore_ascii_case("pq"))
}

/// Parquet opens in the sheet as a CSV copy written next to it (the Parquet is kept).
fn sheet_source(root: &Path, picked: &Path) -> Result<PathBuf, IpcError> {
    if !is_parquet(picked) {
        return Ok(picked.to_path_buf());
    }
    let src = inside(root, picked)?;
    let dest = core_lab::convert::sibling(&src, "csv");
    core_lab::convert::parquet_to_csv(&src, &dest)?;
    Ok(dest)
}

#[tauri::command]
pub async fn sheet_open(
    app: AppHandle,
    state: AppStateRef<'_>,
    path: Option<String>,
) -> Cmd<Option<SheetFile>> {
    let sheets = state.sheets()?;
    let root = workspace_root(&state)?;
    blocking(move || {
        let picked: Option<PathBuf> = match path {
            Some(path) => Some(path.into()),
            None => app
                .dialog()
                .file()
                .set_title("Open workspace CSV or Parquet")
                .add_filter("Tables", &["csv", "parquet"])
                .blocking_pick_file()
                .map(|file| file.into_path())
                .transpose()
                .map_err(|error| IpcError::new(IpcErrorCode::InvalidInput, error.to_string()))?,
        };
        picked
            .as_deref()
            .map(|path: &Path| {
                let source = sheet_source(&root, path)?;
                sheets.open(&source).map_err(Into::into)
            })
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

/// Write the open CSV sheet as Parquet next to it; returns the new file's relative path.
#[tauri::command]
pub async fn sheet_export_parquet(state: AppStateRef<'_>, path: String) -> Cmd<String> {
    let root = workspace_root(&state)?;
    blocking(move || {
        let src = inside(&root, Path::new(&path))?;
        let dest = core_lab::convert::sibling(&src, "parquet");
        core_lab::convert::csv_to_parquet(&src, &dest)?;
        let canonical = root
            .canonicalize()
            .map_err(|e| IpcError::new(IpcErrorCode::Io, e.to_string()))?;
        Ok(dest
            .strip_prefix(&canonical)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| dest.to_string_lossy().into_owned()))
    })
    .await
}

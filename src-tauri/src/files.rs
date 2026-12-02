//! Phase 8 filing commands: any-file manager for the active workspace and the global Inbox.
//! All logic lives in `core_storage` (`Index` file methods, `Inbox`); these are thin wrappers.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use core_domain::{
    DuplicateGroup, FileEntry, FileListQuery, FileOp, FileOpResult, FilePreview, FileTo,
    InboxCapture, InboxItem, IpcError, IpcErrorCode, TagCount,
};
use core_storage::Inbox;
use tauri::{AppHandle, Manager};

use crate::commands::{AppStateRef, Cmd, blocking};
use crate::state::AppState;

/// Extensions never opened with the OS default handler (they would run code).
const BLOCKED_EXTERNAL: &[&str] = &[
    "exe",
    "com",
    "bat",
    "cmd",
    "ps1",
    "psm1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "msi",
    "msp",
    "scr",
    "lnk",
    "url",
    "pif",
    "cpl",
    "hta",
    "jar",
    "reg",
    "dll",
    "sys",
    "appx",
    "msix",
    "application",
    "gadget",
    "inf",
    "sct",
    "chm",
    "xll",
    "app",
    "sh",
];

fn io(e: std::io::Error) -> IpcError {
    IpcError::new(IpcErrorCode::Io, e.to_string())
}

fn bad(msg: impl Into<String>) -> IpcError {
    IpcError::new(IpcErrorCode::InvalidInput, msg)
}

fn active_root(state: &AppState) -> Result<PathBuf, IpcError> {
    let active = state.active.read();
    active
        .as_ref()
        .map(|a| PathBuf::from(&a.workspace.root))
        .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))
}

/// Resolves a workspace-relative path to an existing file/folder that is really inside the
/// workspace (canonical containment; never `.researchos`).
fn contained(root: &Path, rel: &str) -> Result<PathBuf, IpcError> {
    let rel = rel.trim().trim_start_matches(['/', '\\']);
    if rel.is_empty()
        || rel
            .split(['/', '\\'])
            .any(|s| s == ".." || s.eq_ignore_ascii_case(".researchos"))
    {
        return Err(bad("invalid path"));
    }
    let root = root.canonicalize().map_err(io)?;
    let full = root.join(rel).canonicalize().map_err(io)?;
    if !full.starts_with(&root) {
        return Err(bad("path is outside the workspace"));
    }
    Ok(full)
}

/// The global Inbox workspace (`<library>/Inbox`), created on first use and registered so it
/// shows up in the workspace switcher.
fn inbox(app: &AppHandle, state: &AppState) -> Result<Arc<Inbox>, IpcError> {
    if let Some(inbox) = state.inbox.get() {
        return Ok(Arc::clone(inbox));
    }
    let base = match crate::state::harness_env("RESEARCHOS_INBOX_DIR").map(PathBuf::from) {
        Some(dir) if dir.is_absolute() => dir,
        _ => {
            // Where versions before the library kept it; Linux without XDG user dirs has
            // no Documents dir, hence the fallback.
            let legacy = app
                .path()
                .document_dir()
                .or_else(|_| app.path().home_dir().map(|home| home.join("Documents")))
                .ok()
                .map(|docs| docs.join("ResearchOS").join("Inbox"));
            crate::library::inbox_dir(state, legacy)?
        }
    };
    let inbox = Arc::new(Inbox::open_or_create(&base)?);
    state.registry.lock().touch(inbox.workspace())?;
    let _ = state.inbox.set(Arc::clone(&inbox));
    Ok(state.inbox.get().map(Arc::clone).unwrap_or(inbox))
}

#[tauri::command]
pub async fn files_list(state: AppStateRef<'_>, query: FileListQuery) -> Cmd<Vec<FileEntry>> {
    let index = state.index()?;
    blocking(move || Ok(index.list_files(&query)?)).await
}

#[tauri::command]
pub async fn files_preview(state: AppStateRef<'_>, path: String) -> Cmd<FilePreview> {
    let index = state.index()?;
    blocking(move || Ok(index.preview_file(&path)?)).await
}

#[tauri::command]
pub async fn files_op(state: AppStateRef<'_>, op: FileOp) -> Cmd<FileOpResult> {
    let index = state.index()?;
    blocking(move || Ok(index.file_operation(op)?)).await
}

#[tauri::command]
pub async fn files_tags_set(
    state: AppStateRef<'_>,
    path: String,
    tags: Vec<String>,
) -> Cmd<FileEntry> {
    if tags.len() > 64 || tags.iter().any(|t| t.trim().is_empty() || t.len() > 64) {
        return Err(bad("tags must be 1..=64 characters, at most 64 tags"));
    }
    let index = state.index()?;
    blocking(move || {
        index.set_file_tags(&path, &tags)?;
        let parent = path.rsplit_once('/').map(|(p, _)| p.to_owned());
        let entry = index
            .list_files(&FileListQuery {
                folder: parent,
                ..FileListQuery::default()
            })?
            .into_iter()
            .find(|e| e.path == path)
            .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, format!("{path} not found")))?;
        Ok(entry)
    })
    .await
}

#[tauri::command]
pub async fn files_tags(state: AppStateRef<'_>) -> Cmd<Vec<TagCount>> {
    let index = state.index()?;
    blocking(move || Ok(index.tags()?)).await
}

#[tauri::command]
pub async fn files_duplicates(state: AppStateRef<'_>) -> Cmd<Vec<DuplicateGroup>> {
    let index = state.index()?;
    blocking(move || Ok(index.find_duplicates()?)).await
}

/// Opens `folder` in the OS file manager.
pub(crate) fn open_folder(folder: &std::path::Path) -> std::io::Result<()> {
    #[cfg(windows)]
    let program = "explorer.exe";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "xdg-open";
    std::process::Command::new(program)
        .arg(folder)
        .spawn()
        .map(|_| ())
}

/// Shows the file selected in Windows Explorer (or the containing folder elsewhere).
#[tauri::command]
pub async fn files_reveal(state: AppStateRef<'_>, path: String) -> Cmd<()> {
    let root = active_root(&state)?;
    blocking(move || {
        let full = contained(&root, &path)?;
        #[cfg(windows)]
        let status = std::process::Command::new("explorer.exe")
            .arg(format!("/select,{}", full.display()))
            .spawn();
        #[cfg(target_os = "macos")]
        let status = std::process::Command::new("open")
            .arg("-R")
            .arg(&full)
            .spawn();
        // xdg-open cannot select a file: show the folder itself, or the file's folder.
        #[cfg(all(unix, not(target_os = "macos")))]
        let status = std::process::Command::new("xdg-open")
            .arg(if full.is_dir() {
                full.as_path()
            } else {
                full.parent().unwrap_or(&full)
            })
            .spawn();
        status.map(|_| ()).map_err(io)
    })
    .await
}

/// Every non-note file of the active workspace, for the note tree.
#[tauri::command]
pub async fn files_tree(state: AppStateRef<'_>) -> Cmd<Vec<FileEntry>> {
    let index = state.index()?;
    blocking(move || Ok(index.tree_files()?)).await
}

/// Opens a document with the OS default application. Executables and scripts are refused.
#[tauri::command]
pub async fn files_open_external(state: AppStateRef<'_>, path: String) -> Cmd<()> {
    let root = active_root(&state)?;
    blocking(move || {
        let full = contained(&root, &path)?;
        if full.is_dir() {
            return Err(bad("use Show in folder for folders"));
        }
        let ext = full
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if ext.is_empty() || BLOCKED_EXTERNAL.contains(&ext.as_str()) {
            return Err(bad(format!(
                "ALL-IN-ONE does not open .{ext} files directly; use Show in folder"
            )));
        }
        #[cfg(windows)]
        let status = std::process::Command::new("explorer.exe")
            .arg(&full)
            .spawn();
        #[cfg(target_os = "macos")]
        let status = std::process::Command::new("open").arg(&full).spawn();
        #[cfg(all(unix, not(target_os = "macos")))]
        let status = std::process::Command::new("xdg-open").arg(&full).spawn();
        status.map(|_| ()).map_err(io)
    })
    .await
}

#[tauri::command]
pub async fn inbox_list(app: AppHandle, state: AppStateRef<'_>) -> Cmd<Vec<InboxItem>> {
    let inbox = inbox(&app, &state)?;
    blocking(move || Ok(inbox.list()?)).await
}

#[tauri::command]
pub async fn inbox_capture(
    app: AppHandle,
    state: AppStateRef<'_>,
    capture: InboxCapture,
) -> Cmd<Vec<InboxItem>> {
    match &capture {
        InboxCapture::Files { paths } if paths.is_empty() || paths.len() > 500 => {
            return Err(bad("drop between 1 and 500 files"));
        }
        InboxCapture::Files { paths } if paths.iter().any(|p| !Path::new(p).is_absolute()) => {
            return Err(bad("dropped paths must be absolute"));
        }
        InboxCapture::Link { url, .. }
            if !(url.starts_with("http://") || url.starts_with("https://")) || url.len() > 4096 =>
        {
            return Err(bad("only http(s) links can be captured"));
        }
        InboxCapture::Text { text } if text.trim().is_empty() || text.len() > 1_000_000 => {
            return Err(bad("text must be 1 byte..1 MB"));
        }
        _ => {}
    }
    let inbox = inbox(&app, &state)?;
    blocking(move || Ok(inbox.capture(capture)?)).await
}

#[tauri::command]
pub async fn inbox_discard(app: AppHandle, state: AppStateRef<'_>, items: Vec<String>) -> Cmd<()> {
    if items.is_empty() || items.len() > 500 {
        return Err(bad("discard between 1 and 500 items"));
    }
    let inbox = inbox(&app, &state)?;
    blocking(move || Ok(inbox.discard(&items)?)).await
}

#[tauri::command]
pub async fn inbox_file_to(
    app: AppHandle,
    state: AppStateRef<'_>,
    file_to: FileTo,
) -> Cmd<FileEntry> {
    let inbox = inbox(&app, &state)?;
    let target_root = state
        .registry
        .lock()
        .list()
        .into_iter()
        .find(|w| w.id == file_to.workspace && w.available)
        .map(|w| PathBuf::from(w.root))
        .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "target workspace not found"))?;
    if target_root == inbox.root() {
        return Err(bad("choose a workspace other than the Inbox"));
    }
    let state = Arc::clone(&state);
    blocking(move || {
        let entry = inbox.file_to(
            &file_to.item,
            &target_root,
            &file_to.folder,
            &file_to.tags,
            file_to.name.as_deref(),
        )?;
        let active = state.active.read();
        if let Some(a) = active.as_ref()
            && Path::new(&a.workspace.root) == target_root
        {
            let _ = a.index.apply_changes(&[target_root.join(&entry.path)]);
        }
        Ok(entry)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contained_rejects_escapes_and_internal_dirs() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("docs")).expect("mkdir");
        std::fs::write(dir.path().join("docs/a.pdf"), b"x").expect("write");
        assert!(contained(dir.path(), "docs/a.pdf").is_ok());
        for bad_path in [
            "",
            "../x",
            "docs/../../x",
            ".researchos/cache/index.db",
            "/",
        ] {
            assert!(contained(dir.path(), bad_path).is_err(), "{bad_path}");
        }
        assert!(contained(dir.path(), "missing.pdf").is_err());
    }

    #[test]
    fn executables_are_blocked() {
        for ext in ["exe", "bat", "cmd", "ps1", "lnk", "js", "msi"] {
            assert!(BLOCKED_EXTERNAL.contains(&ext), "{ext}");
        }
        assert!(!BLOCKED_EXTERNAL.contains(&"pdf"));
    }
}

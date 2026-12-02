//! The library folder (`~/ALL-IN-ONE` by default): new workspaces and the Inbox are created
//! in it, each device discovers the workspaces it finds there, and workspaces elsewhere can
//! be moved in. Syncing is left to an external tool pointed at this one folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use core_domain::{
    DEFAULT_LIBRARY_DIR, IpcError, IpcErrorCode, LibraryInfo, SyncConflict, Workspace, WorkspaceId,
    WorkspaceSummary,
};
use core_storage::library;
use serde::{Deserialize, Serialize};

use crate::commands::{AppStateRef, Cmd, activate, blocking};
use crate::state::AppState;

const SETTINGS_FILE: &str = "library.json";

#[derive(Debug, Default, Serialize, Deserialize)]
struct Settings {
    root: Option<PathBuf>,
}

/// The configured library, else `<home>/ALL-IN-ONE`. `RESEARCHOS_LIBRARY_DIR` (test harness
/// only) overrides both.
pub fn load_root(app_data_dir: &Path, home: Option<&Path>) -> PathBuf {
    if let Some(dir) = crate::state::harness_env("RESEARCHOS_LIBRARY_DIR").map(PathBuf::from)
        && dir.is_absolute()
    {
        return dir;
    }
    std::fs::read_to_string(app_data_dir.join(SETTINGS_FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
        .and_then(|s| s.root)
        .filter(|root| root.is_absolute())
        .unwrap_or_else(|| default_root(home))
}

fn default_root(home: Option<&Path>) -> PathBuf {
    home.map_or_else(|| PathBuf::from(DEFAULT_LIBRARY_DIR), Path::to_path_buf)
        .join(DEFAULT_LIBRARY_DIR)
}

fn save_root(app_data_dir: &Path, root: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(app_data_dir)?;
    let json = serde_json::to_string_pretty(&Settings {
        root: Some(root.to_path_buf()),
    })
    .unwrap_or_default();
    let tmp = app_data_dir.join(format!("{SETTINGS_FILE}.tmp"));
    std::fs::write(&tmp, json)?;
    std::fs::rename(tmp, app_data_dir.join(SETTINGS_FILE))
}

fn io(e: impl std::fmt::Display) -> IpcError {
    IpcError::new(IpcErrorCode::Io, e.to_string())
}

/// Registry recents plus every workspace found in the library (never opened on this device
/// yet: `last_opened` 0), most recent first. Names and subjects of library workspaces are
/// read from disk (they change when a subject is renamed or synced from another device).
pub fn list_workspaces(state: &AppState) -> Vec<WorkspaceSummary> {
    let mut list = state.registry.lock().list();
    let root = state.library.read().clone();
    for ws in library::discover(&root) {
        match list.iter_mut().find(|known| known.id == ws.id) {
            Some(known) => {
                known.name.clone_from(&ws.config.name);
                known.kind = ws.config.kind;
                known.subject.clone_from(&ws.config.subject);
            }
            None => {
                let mut summary = WorkspaceSummary::from(&ws);
                summary.last_opened = 0;
                list.push(summary);
            }
        }
    }
    list
}

fn info(state: &AppState) -> LibraryInfo {
    let root = state.library.read().clone();
    if let Err(error) = library::ensure_library(&root) {
        eprintln!("[library] cannot create {}: {error}", root.display());
    }
    let outside = state
        .registry
        .lock()
        .list()
        .into_iter()
        .filter(|ws| ws.available && !library::is_inside(&root, Path::new(&ws.root)))
        .collect();
    LibraryInfo {
        root: root.to_string_lossy().into_owned(),
        outside,
    }
}

/// Where the Inbox lives: `<library>/Inbox`. An Inbox left in `~/Documents/ResearchOS/Inbox`
/// by an earlier version is moved there once (it is app-managed, not a user workspace).
pub fn inbox_dir(state: &AppState, legacy: Option<PathBuf>) -> Cmd<PathBuf> {
    let root = state.library.read().clone();
    let dir = root.join("Inbox");
    if !dir.exists()
        && let Some(old) =
            legacy.filter(|old| old.join(core_domain::WORKSPACE_CONFIG_PATH).is_file())
    {
        let old_id = core_storage::workspace_id_for(&old);
        match library::move_into(&root, &old) {
            Ok(moved) if moved == dir => {
                state.registry.lock().remove(&old_id)?;
                // `Documents/ResearchOS`, now empty (remove_dir keeps non-empty folders).
                if let Some(parent) = old.parent() {
                    let _ = std::fs::remove_dir(parent);
                }
            }
            Ok(moved) => eprintln!("[library] Inbox moved to {}", moved.display()),
            Err(error) => eprintln!("[library] could not move the old Inbox: {error}"),
        }
    }
    library::ensure_library(&root)?;
    Ok(dir)
}

/// Folder for a new workspace called `name` inside the library.
pub fn new_workspace_root(state: &AppState, name: &str) -> Cmd<PathBuf> {
    let root = state.library.read().clone();
    library::ensure_library(&root)?;
    Ok(library::folder_for(&root, name))
}

#[tauri::command]
pub async fn library_info(state: AppStateRef<'_>) -> Cmd<LibraryInfo> {
    let state = Arc::clone(&state);
    blocking(move || Ok(info(&state))).await
}

/// Use another folder as the library. Workspaces are not moved; the folder is created.
#[tauri::command]
pub async fn library_set_root(state: AppStateRef<'_>, root: String) -> Cmd<LibraryInfo> {
    let root = PathBuf::from(root.trim());
    if !root.is_absolute() {
        return Err(IpcError::new(
            IpcErrorCode::InvalidInput,
            "the library folder must be an absolute path",
        ));
    }
    let state = Arc::clone(&state);
    blocking(move || {
        library::ensure_library(&root)?;
        save_root(&state.app_data_dir, &root).map_err(io)?;
        *state.library.write() = root;
        crate::planner::init_shared(&state);
        Ok(info(&state))
    })
    .await
}

#[tauri::command]
pub async fn library_conflicts(state: AppStateRef<'_>) -> Cmd<Vec<SyncConflict>> {
    let root = state.library.read().clone();
    blocking(move || Ok(library::find_conflicts(&root))).await
}

/// Show a library path in the OS file manager (its folder for a file). Only paths inside the
/// library are accepted; an empty path is the library itself.
#[tauri::command]
pub async fn library_reveal(state: AppStateRef<'_>, path: String) -> Cmd<()> {
    let root = state.library.read().clone();
    blocking(move || {
        let target = if path.trim().is_empty() {
            root.clone()
        } else {
            PathBuf::from(&path)
        };
        if !target.exists() || !library::is_inside(&root, &target) {
            return Err(IpcError::new(
                IpcErrorCode::InvalidInput,
                "only folders inside the library can be shown",
            ));
        }
        let folder = if target.is_dir() {
            target
        } else {
            target.parent().map_or(root, Path::to_path_buf)
        };
        crate::files::open_folder(&folder).map_err(io)
    })
    .await
}

/// Move a known workspace into the library. An open workspace is closed first (the UI opens
/// it again from its new place); if the move fails it is reopened where it was. Its id
/// changes with its path.
#[tauri::command]
pub async fn workspace_move_to_library(state: AppStateRef<'_>, id: WorkspaceId) -> Cmd<Workspace> {
    let state = Arc::clone(&state);
    blocking(move || {
        state.wait_boot();
        let summary = state
            .registry
            .lock()
            .list()
            .into_iter()
            .find(|ws| ws.id == id)
            .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "unknown workspace"))?;
        let was_active = state
            .active
            .read()
            .as_ref()
            .is_some_and(|a| a.workspace.id == id);
        if was_active {
            state.active.write().take();
        }
        let root = state.library.read().clone();
        match library::move_into(&root, Path::new(&summary.root)) {
            Ok(dest) => {
                state.registry.lock().remove(&id)?;
                let mut ws = core_storage::open_workspace(&dest)?;
                ws.last_opened = summary.last_opened;
                state.registry.lock().touch(&ws)?;
                Ok(ws)
            }
            Err(error) => {
                if was_active {
                    activate(
                        &state,
                        core_storage::open_workspace(Path::new(&summary.root))?,
                    )?;
                }
                Err(error.into())
            }
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_defaults_to_home_and_follows_the_saved_setting() {
        let data = tempfile::tempdir().expect("data");
        let home = Path::new("/home/adam");
        assert_eq!(load_root(data.path(), Some(home)), home.join("ALL-IN-ONE"));
        save_root(data.path(), Path::new("/data/Sync/ALL-IN-ONE")).expect("save");
        assert_eq!(
            load_root(data.path(), Some(home)),
            PathBuf::from("/data/Sync/ALL-IN-ONE")
        );
        std::fs::write(data.path().join(SETTINGS_FILE), r#"{"root":"relative"}"#).expect("w");
        assert_eq!(load_root(data.path(), Some(home)), home.join("ALL-IN-ONE"));
    }
}

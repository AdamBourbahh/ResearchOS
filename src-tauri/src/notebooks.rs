//! Executable notebook commands: thin wrappers over `core_notebooks` for the open workspace.
//! One kernel per notebook path; kernels live with the workspace and stop when it closes.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use core_domain::{IpcError, IpcErrorCode, KernelEvent, KernelInfo, NbCell, NbDoc, PythonEnv};
use core_notebooks::{Execution, Kernels};
use tauri::ipc::Channel;

use crate::commands::{AppStateRef, Cmd, blocking};
use crate::notebooklm::safe_rel;
use crate::state::AppState;

fn bad(msg: impl Into<String>) -> IpcError {
    IpcError::new(IpcErrorCode::InvalidInput, msg)
}

/// Root and kernels of the open workspace.
fn workspace(state: &AppState) -> Result<(PathBuf, Arc<Kernels>), IpcError> {
    let active = state.active.read();
    let a = active
        .as_ref()
        .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))?;
    Ok((PathBuf::from(&a.workspace.root), Arc::clone(&a.kernels)))
}

fn notebook_rel(path: &str) -> Result<String, IpcError> {
    let rel = safe_rel(path)?;
    if !rel.to_ascii_lowercase().ends_with(".ipynb") {
        return Err(bad("only .ipynb notebooks can be opened here"));
    }
    Ok(rel)
}

/// Kernels run in the notebook's own folder, like Jupyter.
fn notebook_dir(root: &Path, rel: &str) -> PathBuf {
    root.join(rel)
        .parent()
        .map_or_else(|| root.to_path_buf(), Path::to_path_buf)
}

fn discover(root: &Path) -> Vec<PythonEnv> {
    core_notebooks::envs::discover(root, &core_agents::cli::resolve_program)
}

/// `env_id` when it is one of the discovered environments (never an arbitrary program),
/// else the workspace's preferred one, else the first with ipykernel, else the first.
fn pick_env(root: &Path, env_id: Option<&str>) -> Result<PythonEnv, IpcError> {
    let envs = discover(root);
    if let Some(id) = env_id {
        return envs
            .into_iter()
            .find(|e| e.id == id)
            .ok_or_else(|| bad("that Python environment was not found"));
    }
    let preferred = core_notebooklm::binding::load(root)
        .ok()
        .and_then(|b| b.preferred_python_env);
    let found = preferred
        .and_then(|p| envs.iter().find(|e| e.id == p).cloned())
        .or_else(|| envs.iter().find(|e| e.has_ipykernel).cloned())
        .or_else(|| envs.first().cloned());
    found.ok_or_else(|| {
        IpcError::new(
            IpcErrorCode::NotFound,
            "no Python interpreter was found (install Python or create a .venv in the workspace)",
        )
    })
}

#[tauri::command]
pub async fn notebook_open(state: AppStateRef<'_>, path: String) -> Cmd<NbDoc> {
    let rel = notebook_rel(&path)?;
    let (root, _) = workspace(&state)?;
    blocking(move || Ok(core_notebooks::open(&root, &rel)?)).await
}

#[tauri::command]
pub async fn notebook_save(
    state: AppStateRef<'_>,
    path: String,
    cells: Vec<NbCell>,
    base_mtime: Option<i64>,
) -> Cmd<i64> {
    let rel = notebook_rel(&path)?;
    let (root, _) = workspace(&state)?;
    blocking(move || Ok(core_notebooks::save(&root, &rel, &cells, base_mtime)?)).await
}

#[tauri::command]
pub async fn python_envs(state: AppStateRef<'_>) -> Cmd<Vec<PythonEnv>> {
    let (root, _) = workspace(&state)?;
    blocking(move || Ok(discover(&root))).await
}

#[tauri::command]
pub async fn kernel_start(
    state: AppStateRef<'_>,
    path: String,
    env_id: Option<String>,
) -> Cmd<KernelInfo> {
    let rel = notebook_rel(&path)?;
    let (root, kernels) = workspace(&state)?;
    blocking(move || {
        let env = pick_env(&root, env_id.as_deref())?;
        Ok(kernels.ensure(&rel, &env, &notebook_dir(&root, &rel))?)
    })
    .await
}

#[tauri::command]
pub async fn kernel_status(state: AppStateRef<'_>, path: String) -> Cmd<Option<KernelInfo>> {
    let rel = notebook_rel(&path)?;
    let (_, kernels) = workspace(&state)?;
    Ok(kernels.info(&rel))
}

#[tauri::command]
pub async fn kernel_execute(
    state: AppStateRef<'_>,
    path: String,
    cell_id: String,
    code: String,
    on_event: Channel<KernelEvent>,
) -> Cmd<()> {
    let rel = notebook_rel(&path)?;
    let (_, kernels) = workspace(&state)?;
    kernels.execute(
        &rel,
        Execution {
            cell_id,
            code,
            sink: Arc::new(move |e| {
                // A closed notebook view just drops its events.
                let _ = on_event.send(e);
            }),
        },
    )?;
    Ok(())
}

#[tauri::command]
pub async fn kernel_interrupt(state: AppStateRef<'_>, path: String) -> Cmd<()> {
    let rel = notebook_rel(&path)?;
    let (_, kernels) = workspace(&state)?;
    Ok(kernels.interrupt(&rel)?)
}

#[tauri::command]
pub async fn kernel_restart(state: AppStateRef<'_>, path: String) -> Cmd<KernelInfo> {
    let rel = notebook_rel(&path)?;
    let (root, kernels) = workspace(&state)?;
    blocking(move || {
        let env = match kernels.info(&rel) {
            Some(info) => info.env,
            None => pick_env(&root, None)?,
        };
        Ok(kernels.restart(&rel, &env, &notebook_dir(&root, &rel))?)
    })
    .await
}

#[tauri::command]
pub async fn kernel_shutdown(state: AppStateRef<'_>, path: String) -> Cmd<()> {
    let rel = notebook_rel(&path)?;
    let (_, kernels) = workspace(&state)?;
    blocking(move || {
        kernels.shutdown(&rel);
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_notebooks_inside_the_workspace() {
        assert_eq!(
            notebook_rel("labs/Fit.IPYNB").expect("ok"),
            "labs/Fit.IPYNB"
        );
        assert!(notebook_rel("notes/a.md").is_err());
        assert!(notebook_rel("../x.ipynb").is_err());
        assert_eq!(
            notebook_dir(Path::new("/w"), "labs/a.ipynb"),
            Path::new("/w/labs")
        );
    }
}

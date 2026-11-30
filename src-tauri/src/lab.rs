//! Lab commands: blocking work stays in core-lab; numeric results are always ROS1 bytes.
use crate::commands::{AppStateRef, Cmd, blocking};
use core_domain::{
    ExperimentRun, Hypothesis, HypothesisId, IpcError, IpcErrorCode, RunDiff, RunId, RunPage,
    RunQuery, SeriesRequest,
};

#[tauri::command]
pub async fn lab_runs(state: AppStateRef<'_>, query: RunQuery) -> Cmd<RunPage> {
    let index = state.index()?;
    blocking(move || Ok(index.runs(&query)?)).await
}
#[tauri::command]
pub async fn lab_run(state: AppStateRef<'_>, id: RunId) -> Cmd<ExperimentRun> {
    let index = state.index()?;
    blocking(move || Ok(index.run(&id)?)).await
}
#[tauri::command]
pub async fn lab_series(
    state: AppStateRef<'_>,
    request: SeriesRequest,
) -> Cmd<tauri::ipc::Response> {
    core_lab::validate_request(&request)?;
    let lab = state.lab()?;
    blocking(move || Ok(tauri::ipc::Response::new(lab.series(&request)?))).await
}
#[tauri::command]
pub async fn lab_diff(state: AppStateRef<'_>, left: RunId, right: RunId) -> Cmd<RunDiff> {
    let index = state.index()?;
    blocking(move || Ok(core_lab::diff_runs(&index.run(&left)?, &index.run(&right)?))).await
}
#[tauri::command]
pub async fn lab_export_table(
    state: AppStateRef<'_>,
    run_ids: Vec<RunId>,
    metrics: Vec<String>,
) -> Cmd<String> {
    if run_ids.is_empty()
        || run_ids.len() > 64
        || metrics.is_empty()
        || metrics.len() > 32
        || metrics.iter().any(|m| m.len() > 256)
    {
        return Err(IpcError::new(
            IpcErrorCode::InvalidInput,
            "table requires 1..64 runs and 1..32 metrics",
        ));
    }
    let index = state.index()?;
    blocking(move || {
        let runs = run_ids
            .iter()
            .map(|id| index.run(id))
            .collect::<core_storage::Result<Vec<_>>>()?;
        Ok(core_lab::latex_table(&runs, &metrics))
    })
    .await
}
#[tauri::command]
pub async fn hypotheses_list(
    state: AppStateRef<'_>,
    offset: u32,
    limit: u32,
) -> Cmd<Vec<Hypothesis>> {
    let index = state.index()?;
    blocking(move || Ok(index.hypotheses(offset, limit)?)).await
}
#[tauri::command]
pub async fn hypothesis_read(state: AppStateRef<'_>, id: HypothesisId) -> Cmd<Hypothesis> {
    let index = state.index()?;
    blocking(move || Ok(index.hypothesis(&id)?)).await
}
#[tauri::command]
pub async fn hypothesis_create(state: AppStateRef<'_>, statement: String) -> Cmd<Hypothesis> {
    let lab = state.lab()?;
    blocking(move || Ok(lab.create_hypothesis(&statement)?)).await
}

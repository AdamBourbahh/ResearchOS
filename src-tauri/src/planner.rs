//! Phase 8 planner commands (ported from Locked-In): thin wrappers over
//! `core_storage::planner`. Cross-workspace views read every available registered workspace;
//! writes target the active workspace unless a workspace id is given.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use core_domain::{
    BlockOccurrence, FocusSession, FocusStats, Grade, GradeSummary, ImportReport, IpcError,
    IpcErrorCode, NoteId, NotifySettings, PlannerTask, QuickTask, ScheduleBlock, Subject,
    SubjectCatalog, TaskBucket, TaskQuery, TaskStatus, TaskUpsert, TodayView, WorkspaceId,
};
use core_storage::planner as store;
use parking_lot::Mutex;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_notification::NotificationExt;

use crate::commands::{AppStateRef, Cmd, blocking};
use crate::state::AppState;

const NOTIFY_FILE: &str = "notify.json";
const SENT_FILE: &str = "notify-sent.json";
/// Sent reminder keys older than this are forgotten (keys embed their date).
const SENT_KEEP: usize = 2_000;

fn now_ms() -> i64 {
    core_storage::now_ms()
}

/// Local UTC offset in minutes (east positive) at `now`.
fn tz_offset_min() -> i32 {
    chrono::Local::now().offset().local_minus_utc() / 60
}

fn today_str() -> String {
    core_planner::date::local_date_of(now_ms(), tz_offset_min())
}

fn bad(msg: impl Into<String>) -> IpcError {
    IpcError::new(IpcErrorCode::InvalidInput, msg)
}

/// Pseudo workspace id of the shared planner in cross-workspace views (its blocks carry it).
pub const SHARED_PLANNER_ID: &str = "shared-planner";

fn shared_id() -> WorkspaceId {
    SHARED_PLANNER_ID
        .parse()
        .unwrap_or_else(|_| unreachable!("constant slug"))
}

/// `<library>/.shared`: subjects, schedule and grades of every workspace (synced with the
/// library; hidden, so it is never taken for a workspace).
pub fn shared_root(state: &AppState) -> PathBuf {
    state.library.read().join(".shared")
}

/// Point the planner at the shared folder of the current library and, the first time, move
/// each known workspace's subjects, schedule and grades into it.
pub fn init_shared(state: &AppState) {
    let root = shared_root(state);
    if let Err(error) = std::fs::create_dir_all(&root) {
        eprintln!("[planner] cannot create {}: {error}", root.display());
        return;
    }
    store::set_shared_root(Some(root.clone()));
    let roots: Vec<PathBuf> = crate::library::list_workspaces(state)
        .into_iter()
        .filter(|w| w.available)
        .map(|w| PathBuf::from(w.root))
        .collect();
    match store::migrate_to_shared(&root, &roots) {
        Ok(true) => crate::trace("planner data moved to the shared planner"),
        Ok(false) => {}
        Err(error) => eprintln!("[planner] migration to the shared planner failed: {error}"),
    }
    match store::get_catalog(&root) {
        Ok(catalog) => sync_subject_workspaces(state, None, &subject_names(&catalog)),
        Err(error) => eprintln!("[planner] cannot read the subjects: {error}"),
    }
}

fn subject_names(catalog: &SubjectCatalog) -> Vec<String> {
    catalog.subjects.iter().map(|s| s.name.clone()).collect()
}

/// One workspace per subject in the library (see `library::sync_subject_workspaces`).
fn sync_subject_workspaces(state: &AppState, before: Option<&[String]>, subjects: &[String]) {
    let library = state.library.read().clone();
    match core_storage::library::sync_subject_workspaces(&library, before, subjects) {
        Ok(created) if !created.is_empty() => {
            crate::trace(&format!("{} subject workspaces created", created.len()));
        }
        Ok(_) => {}
        Err(error) => eprintln!("[planner] subject workspaces: {error}"),
    }
    if let Some(active) = state.active.write().as_mut()
        && let Ok(ws) = core_storage::open_workspace(Path::new(&active.workspace.root))
    {
        active.workspace.config = ws.config;
    }
}

/// All available registered workspaces as (id, root), plus the shared planner.
fn all_workspaces(state: &AppState) -> Vec<(WorkspaceId, PathBuf)> {
    let mut all: Vec<(WorkspaceId, PathBuf)> = state
        .registry
        .lock()
        .list()
        .into_iter()
        .filter(|w| w.available)
        .map(|w| (w.id, PathBuf::from(w.root)))
        .collect();
    all.push((shared_id(), shared_root(state)));
    all
}

/// Folder whose `planner/` holds the subjects, schedule and grades to use: the shared planner,
/// unless an older per-workspace file is addressed explicitly by its workspace id.
fn data_root(state: &AppState, workspace: Option<&WorkspaceId>) -> Result<PathBuf, IpcError> {
    match workspace {
        Some(id) if id.as_str() != SHARED_PLANNER_ID => Ok(workspace_root(state, Some(id))?.1),
        _ => Ok(shared_root(state)),
    }
}

/// Root of `id`, or of the active workspace when `None`.
fn workspace_root(
    state: &AppState,
    id: Option<&WorkspaceId>,
) -> Result<(WorkspaceId, PathBuf), IpcError> {
    match id {
        None => {
            let active = state.active.read();
            let a = active
                .as_ref()
                .ok_or_else(|| IpcError::new(IpcErrorCode::NotFound, "no workspace is open"))?;
            Ok((a.workspace.id.clone(), PathBuf::from(&a.workspace.root)))
        }
        Some(id) => all_workspaces(state)
            .into_iter()
            .find(|(w, _)| w == id)
            .ok_or_else(|| {
                IpcError::new(IpcErrorCode::NotFound, format!("unknown workspace {id}"))
            }),
    }
}

/// Re-index a changed planner file in the active workspace (other workspaces are re-read
/// from files by the cross-workspace views).
fn reindex(state: &AppState, root: &Path, rel: Option<&str>) {
    let Some(rel) = rel else { return };
    let active = state.active.read();
    if let Some(a) = active.as_ref()
        && Path::new(&a.workspace.root) == root
    {
        let _ = a.index.apply_changes(&[root.join(rel)]);
    }
}

fn task_rel(id: &NoteId) -> String {
    format!("{id}.md")
}

#[tauri::command]
pub async fn planner_today(state: AppStateRef<'_>) -> Cmd<TodayView> {
    let ws = all_workspaces(&state);
    blocking(move || Ok(store::today(&ws, now_ms(), tz_offset_min()))).await
}

#[tauri::command]
pub async fn planner_tasks(state: AppStateRef<'_>, query: TaskQuery) -> Cmd<Vec<TaskBucket>> {
    let ws = all_workspaces(&state);
    blocking(move || Ok(store::tasks(&query, &ws, &today_str()).0)).await
}

#[tauri::command]
pub async fn planner_task_upsert(
    state: AppStateRef<'_>,
    workspace: Option<WorkspaceId>,
    upsert: TaskUpsert,
) -> Cmd<PlannerTask> {
    let (id, root) = workspace_root(&state, workspace.as_ref())?;
    let state = Arc::clone(&state);
    blocking(move || {
        let task = store::upsert_task(&root, &id, &upsert)?;
        reindex(&state, &root, Some(&task_rel(&task.id)));
        Ok(task)
    })
    .await
}

#[tauri::command]
pub async fn planner_task_set_status(
    state: AppStateRef<'_>,
    workspace: WorkspaceId,
    id: NoteId,
    status: TaskStatus,
) -> Cmd<PlannerTask> {
    let (ws, root) = workspace_root(&state, Some(&workspace))?;
    let state = Arc::clone(&state);
    blocking(move || {
        let task = store::set_task_status(&root, &ws, &id, status, None)?;
        reindex(&state, &root, Some(&task_rel(&task.id)));
        Ok(task)
    })
    .await
}

#[tauri::command]
pub async fn planner_quick_parse(state: AppStateRef<'_>, text: String) -> Cmd<QuickTask> {
    let (_, root) = workspace_root(&state, None)?;
    blocking(move || Ok(store::quick_parse(&root, &text, &today_str())?)).await
}

#[tauri::command]
pub async fn planner_quick_add(
    state: AppStateRef<'_>,
    workspace: Option<WorkspaceId>,
    text: String,
) -> Cmd<PlannerTask> {
    if text.trim().is_empty() {
        return Err(bad("empty task"));
    }
    let (id, root) = workspace_root(&state, workspace.as_ref())?;
    let state = Arc::clone(&state);
    blocking(move || {
        let task = store::quick_add(&root, &id, &text, &today_str())?;
        reindex(&state, &root, Some(&task_rel(&task.id)));
        Ok(task)
    })
    .await
}

#[tauri::command]
pub async fn planner_subjects(
    state: AppStateRef<'_>,
    workspace: Option<WorkspaceId>,
) -> Cmd<Vec<Subject>> {
    let root = data_root(&state, workspace.as_ref())?;
    blocking(move || Ok(store::get_subjects(&root)?)).await
}

#[tauri::command]
pub async fn planner_subjects_save(
    state: AppStateRef<'_>,
    workspace: Option<WorkspaceId>,
    subjects: Vec<Subject>,
) -> Cmd<Vec<Subject>> {
    let root = data_root(&state, workspace.as_ref())?;
    let shared = root == shared_root(&state);
    let state = Arc::clone(&state);
    blocking(move || {
        let before = subject_names(&store::get_catalog(&root)?);
        let saved = store::save_subjects(&root, subjects)?;
        if shared {
            let names: Vec<String> = saved.iter().map(|s| s.name.clone()).collect();
            sync_subject_workspaces(&state, Some(&before), &names);
        }
        Ok(saved)
    })
    .await
}

/// Every subject with its groups (shared by all workspaces).
#[tauri::command]
pub async fn planner_catalog(state: AppStateRef<'_>) -> Cmd<SubjectCatalog> {
    let root = shared_root(&state);
    blocking(move || Ok(store::get_catalog(&root)?)).await
}

#[tauri::command]
pub async fn planner_catalog_save(
    state: AppStateRef<'_>,
    catalog: SubjectCatalog,
) -> Cmd<SubjectCatalog> {
    let root = shared_root(&state);
    let state = Arc::clone(&state);
    blocking(move || {
        let before = subject_names(&store::get_catalog(&root)?);
        let saved = store::save_catalog(&root, catalog)?;
        sync_subject_workspaces(&state, Some(&before), &subject_names(&saved));
        Ok(saved)
    })
    .await
}

#[tauri::command]
pub async fn planner_week(state: AppStateRef<'_>, week_start: String) -> Cmd<Vec<BlockOccurrence>> {
    if !core_planner::date::is_valid_date(&week_start) {
        return Err(bad("weekStart must be YYYY-MM-DD"));
    }
    let ws = all_workspaces(&state);
    blocking(move || Ok(store::week(&ws, &week_start, tz_offset_min()).0)).await
}

#[tauri::command]
pub async fn planner_block_upsert(
    state: AppStateRef<'_>,
    workspace: Option<WorkspaceId>,
    block: ScheduleBlock,
) -> Cmd<ScheduleBlock> {
    let root = data_root(&state, workspace.as_ref())?;
    blocking(move || Ok(store::upsert_block(&root, block, false)?)).await
}

#[tauri::command]
pub async fn planner_block_delete(
    state: AppStateRef<'_>,
    workspace: WorkspaceId,
    id: String,
) -> Cmd<()> {
    let root = data_root(&state, Some(&workspace))?;
    blocking(move || Ok(store::delete_block(&root, &id)?)).await
}

#[tauri::command]
pub async fn planner_grades(
    state: AppStateRef<'_>,
    workspace: Option<WorkspaceId>,
) -> Cmd<Vec<Grade>> {
    let root = data_root(&state, workspace.as_ref())?;
    blocking(move || Ok(store::get_grades(&root)?)).await
}

#[tauri::command]
pub async fn planner_grade_summaries(
    state: AppStateRef<'_>,
    workspace: Option<WorkspaceId>,
    targets: Vec<f64>,
) -> Cmd<Vec<GradeSummary>> {
    if targets.len() > 8
        || targets
            .iter()
            .any(|t| !t.is_finite() || !(0.0..=10.0).contains(t))
    {
        return Err(bad("targets must be at most 8 values in 0..=10"));
    }
    let root = data_root(&state, workspace.as_ref())?;
    blocking(move || Ok(store::grade_summaries(&root, &targets)?)).await
}

#[tauri::command]
pub async fn planner_grade_upsert(
    state: AppStateRef<'_>,
    workspace: Option<WorkspaceId>,
    grade: Grade,
) -> Cmd<Grade> {
    let root = data_root(&state, workspace.as_ref())?;
    blocking(move || Ok(store::upsert_grade(&root, grade)?)).await
}

#[tauri::command]
pub async fn planner_grade_delete(
    state: AppStateRef<'_>,
    workspace: Option<WorkspaceId>,
    id: String,
) -> Cmd<()> {
    let root = data_root(&state, workspace.as_ref())?;
    blocking(move || Ok(store::delete_grade(&root, &id)?)).await
}

#[tauri::command]
pub async fn planner_focus_log(state: AppStateRef<'_>, session: FocusSession) -> Cmd<FocusStats> {
    if session.end < session.start || session.minutes > 24 * 60 {
        return Err(bad("invalid focus session"));
    }
    let (_, root) = workspace_root(&state, Some(&session.workspace))?;
    let ws = all_workspaces(&state);
    blocking(move || {
        store::log_focus(&root, &session)?;
        Ok(store::focus_stats(&ws, now_ms(), tz_offset_min()).0)
    })
    .await
}

#[tauri::command]
pub async fn planner_focus_stats(state: AppStateRef<'_>) -> Cmd<FocusStats> {
    let ws = all_workspaces(&state);
    blocking(move || Ok(store::focus_stats(&ws, now_ms(), tz_offset_min()).0)).await
}

/// Builds the calendar for all workspaces and asks the user where to save it.
/// Returns the saved path, or "" when the dialog was cancelled.
#[tauri::command]
pub async fn planner_ics_export(app: AppHandle, state: AppStateRef<'_>) -> Cmd<String> {
    let ws = all_workspaces(&state);
    let settings = load_settings(&state.app_data_dir);
    blocking(move || {
        let tz_name = settings
            .timezone
            .clone()
            .filter(|t| !t.trim().is_empty())
            .or_else(|| iana_time_zone::get_timezone().ok())
            .unwrap_or_default();
        let ics = store::export_ics(&ws, now_ms(), tz_offset_min(), &tz_name);
        let Some(path) = app
            .dialog()
            .file()
            .set_file_name("researchos.ics")
            .add_filter("Calendar", &["ics"])
            .blocking_save_file()
        else {
            return Ok(String::new());
        };
        let path = path
            .into_path()
            .map_err(|e| IpcError::new(IpcErrorCode::Io, e.to_string()))?;
        std::fs::write(&path, ics).map_err(|e| IpcError::new(IpcErrorCode::Io, e.to_string()))?;
        Ok(path.display().to_string())
    })
    .await
}

#[tauri::command]
pub async fn planner_import_lockedin(
    state: AppStateRef<'_>,
    workspace: Option<WorkspaceId>,
    path: String,
    dry_run: bool,
) -> Cmd<ImportReport> {
    let file = PathBuf::from(&path);
    let is_json = file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    if !file.is_absolute() || !is_json {
        return Err(bad("choose a Locked-In backup .json file"));
    }
    let (id, root) = workspace_root(&state, workspace.as_ref())?;
    let state = Arc::clone(&state);
    blocking(move || {
        let meta =
            std::fs::metadata(&file).map_err(|e| IpcError::new(IpcErrorCode::Io, e.to_string()))?;
        if meta.len() > store::MAX_BACKUP_BYTES as u64 {
            return Err(bad("backup is larger than 5 MB"));
        }
        let json = std::fs::read_to_string(&file)
            .map_err(|e| IpcError::new(IpcErrorCode::Io, e.to_string()))?;
        let report = store::import_lockedin(&root, &id, &json, dry_run)?;
        if !dry_run {
            let active = state.active.read();
            if let Some(a) = active.as_ref()
                && Path::new(&a.workspace.root) == root
            {
                let _ = a.index.apply_changes(&[root.join("planner")]);
            }
        }
        Ok(report)
    })
    .await
}

// ---- notifications --------------------------------------------------------------------

fn load_settings(dir: &Path) -> NotifySettings {
    std::fs::read_to_string(dir.join(NOTIFY_FILE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn write_json_atomic(path: &Path, value: &impl serde::Serialize) -> Result<(), IpcError> {
    let io = |e: std::io::Error| IpcError::new(IpcErrorCode::Io, e.to_string());
    let dir = path.parent().ok_or_else(|| bad("invalid settings path"))?;
    std::fs::create_dir_all(dir).map_err(io)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(io)?;
    serde_json::to_writer_pretty(&mut tmp, value)
        .map_err(|e| IpcError::new(IpcErrorCode::Internal, e.to_string()))?;
    tmp.persist(path).map_err(|e| io(e.error))?;
    Ok(())
}

#[tauri::command]
pub async fn notify_settings_get(state: AppStateRef<'_>) -> Cmd<NotifySettings> {
    Ok(load_settings(&state.app_data_dir))
}

#[tauri::command]
pub async fn notify_settings_set(
    state: AppStateRef<'_>,
    settings: NotifySettings,
) -> Cmd<NotifySettings> {
    let time_ok = |t: &Option<String>| t.as_deref().is_none_or(core_planner::date::is_valid_time);
    if !time_ok(&settings.digest_at)
        || settings.before_block_min.is_some_and(|m| m > 24 * 60)
        || settings.before_due_min.is_some_and(|m| m > 7 * 24 * 60)
        || settings.timezone.as_deref().is_some_and(|t| t.len() > 64)
    {
        return Err(bad("invalid notification settings"));
    }
    let dir = state.app_data_dir.clone();
    blocking(move || {
        write_json_atomic(&dir.join(NOTIFY_FILE), &settings)?;
        Ok(settings)
    })
    .await
}

/// Show one notification now so the user can check that the OS lets ResearchOS notify.
#[tauri::command]
pub async fn notify_test(app: AppHandle) -> Cmd<()> {
    app.notification()
        .builder()
        .title("ALL-IN-ONE")
        .body("Notifications are working.")
        .show()
        .map_err(|e| IpcError::new(IpcErrorCode::Internal, e.to_string()))
}

/// Background reminder loop: once a minute, computes due reminders across all workspaces and
/// shows each once (keys persisted in app data so restarts don't repeat them).
pub fn start_reminders(app: AppHandle) {
    let spawned = std::thread::Builder::new()
        .name("ros-reminders".into())
        .spawn(move || {
            let sent: Mutex<HashSet<String>> = Mutex::new(HashSet::new());
            let mut loaded = false;
            loop {
                if let Some(state) = app.try_state::<Arc<AppState>>() {
                    let dir = state.app_data_dir.clone();
                    if !loaded {
                        let keys: Vec<String> = std::fs::read_to_string(dir.join(SENT_FILE))
                            .ok()
                            .and_then(|s| serde_json::from_str(&s).ok())
                            .unwrap_or_default();
                        sent.lock().extend(keys);
                        loaded = true;
                    }
                    let settings = load_settings(&dir);
                    if settings.enabled {
                        let ws = all_workspaces(&state);
                        let already = sent.lock().clone();
                        let due =
                            store::reminders(&ws, now_ms(), tz_offset_min(), &settings, &already);
                        if !due.is_empty() {
                            for r in &due {
                                let _ = app
                                    .notification()
                                    .builder()
                                    .title(&r.title)
                                    .body(&r.body)
                                    .show();
                            }
                            let mut set = sent.lock();
                            set.extend(due.into_iter().map(|r| r.key));
                            let mut keys: Vec<String> = set.iter().cloned().collect();
                            keys.sort();
                            if keys.len() > SENT_KEEP {
                                keys.drain(..keys.len() - SENT_KEEP);
                                *set = keys.iter().cloned().collect();
                            }
                            let _ = write_json_atomic(&dir.join(SENT_FILE), &keys);
                        }
                    }
                }
                std::thread::sleep(Duration::from_secs(60));
            }
        });
    if let Err(e) = spawned {
        eprintln!("[all-in-one] reminders disabled: {e}");
    }
}

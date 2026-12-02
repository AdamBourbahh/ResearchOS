//! ResearchOS Tauri v2 shell. All logic lives in the core crates; this crate wires state,
//! commands and plugins.

mod agents;
mod assistant;
mod binder;
mod commands;
mod data;
mod file_protocol;
mod files;
mod knowledge;
mod lab;
mod learning;
mod library;
mod literature;
mod notebooklm;
mod notebooks;
mod planner;
mod rename;
mod state;

use std::sync::{Arc, OnceLock};
use std::time::Instant;

use tauri::Manager;

static PROCESS_START: OnceLock<Instant> = OnceLock::new();

/// Call first thing in `main` so `app_ready` can report time-to-first-paint.
pub fn mark_process_start() {
    let _ = PROCESS_START.set(Instant::now());
}

pub(crate) fn ms_since_start() -> f64 {
    PROCESS_START
        .get()
        .map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0)
}

/// Startup phase marks on stderr when `RESEARCHOS_TRACE_STARTUP` is set.
pub(crate) fn trace(phase: &str) {
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("RESEARCHOS_TRACE_STARTUP").is_some()) {
        eprintln!("[all-in-one] {phase} at {:.1} ms", ms_since_start());
    }
}

pub fn run() {
    trace("run");
    let context = tauri::generate_context!();
    rename::run(&context.config().identifier);
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .register_asynchronous_uri_scheme_protocol(file_protocol::SCHEME, file_protocol::handle)
        .setup(|app| {
            trace("setup");
            // Smoke runs use their own app data so they never alter the user's workspace history.
            // The override only works in debug builds or with `--test-harness`.
            let dir =
                match state::harness_env("RESEARCHOS_APP_DATA_DIR").map(std::path::PathBuf::from) {
                    Some(dir) if dir.is_absolute() => dir,
                    _ => app.path().app_data_dir()?,
                };
            std::fs::create_dir_all(&dir)?;
            // Caches stay on this device, outside the (synced) library; harness runs keep
            // theirs next to their own app data.
            let cache_base = match state::harness_env("RESEARCHOS_APP_DATA_DIR") {
                Some(_) => dir.join("workspace-cache"),
                None => app.path().app_cache_dir()?.join("workspaces"),
            };
            core_storage::cache::set_cache_base(cache_base);
            let registry = core_storage::Registry::load(&dir.join("registry.json"))?;
            let state = Arc::new(state::AppState::with_data_dir(registry, dir));
            // `researchos <folder>` opens that workspace on a background thread so the page can
            // load meanwhile; `workspace_current` waits for it (see AppState::wait_boot).
            if let Some(arg) = state::workspace_arg(std::env::args_os().skip(1)) {
                let root = std::path::PathBuf::from(arg);
                let boot_state = Arc::clone(&state);
                let handle = std::thread::Builder::new()
                    .name("ros-boot-open".into())
                    .spawn(move || {
                        match core_storage::open_workspace(&root)
                            .map_err(core_domain::IpcError::from)
                            .and_then(|ws| commands::activate(&boot_state, ws))
                        {
                            Ok(_) => {
                                trace("workspace opened");
                                knowledge::warm_library(Arc::clone(&boot_state));
                            }
                            Err(e) => {
                                eprintln!("[all-in-one] could not open {}: {e}", root.display());
                            }
                        }
                    })?;
                *state.boot.lock() = Some(handle);
            }
            planner::init_shared(&state);
            app.manage(state);
            planner::start_reminders(app.handle().clone());
            trace("setup done");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_ready,
            commands::commands_register,
            commands::index_status,
            commands::note_read,
            commands::notes_list,
            commands::search_query,
            commands::workspace_create,
            commands::workspace_current,
            commands::workspace_events,
            commands::workspace_forget,
            commands::workspace_list,
            commands::workspace_open,
            library::library_info,
            library::library_set_root,
            library::library_conflicts,
            library::library_reveal,
            library::workspace_move_to_library,
            data::note_view_query,
            data::sheet_chart,
            data::sheet_export_parquet,
            data::sheet_open,
            data::sheet_page,
            data::sheet_save,
            knowledge::complete_links,
            knowledge::graph_query,
            knowledge::links_backlinks,
            knowledge::links_unlinked,
            knowledge::note_create,
            knowledge::note_file_operation,
            knowledge::note_folder_create,
            knowledge::note_folders,
            knowledge::note_locate,
            knowledge::note_resolve,
            knowledge::note_write,
            lab::hypotheses_list,
            lab::hypothesis_create,
            lab::hypothesis_read,
            lab::lab_diff,
            lab::lab_export_table,
            lab::lab_run,
            lab::lab_runs,
            lab::lab_series,
            learning::study_concepts,
            learning::study_export,
            learning::study_queue,
            learning::study_review,
            literature::papers_list,
            literature::paper_detail,
            literature::paper_import,
            literature::paper_pdf_open,
            literature::files_pdf_open,
            literature::paper_pdf_range,
            literature::paper_pdf_close,
            literature::paper_pdf_find,
            literature::paper_highlights,
            literature::paper_highlight_edit,
            literature::paper_relations,
            literature::paper_relation_edit,
            literature::citation_graph,
            literature::sota_list,
            literature::sota_create,
            literature::sota_page,
            literature::sota_edit,
            literature::sota_export,
            agents::cli_kill,
            agents::cli_resize,
            agents::cli_spawn,
            agents::cli_templates,
            agents::cli_trust,
            agents::cli_write,
            agents::mcp_set_tool,
            agents::mcp_status,
            agents::mcp_write_approve,
            planner::notify_settings_get,
            planner::notify_settings_set,
            planner::notify_test,
            planner::planner_block_delete,
            planner::planner_block_upsert,
            planner::planner_focus_log,
            planner::planner_focus_stats,
            planner::planner_grade_delete,
            planner::planner_grade_summaries,
            planner::planner_catalog,
            planner::planner_catalog_save,
            planner::planner_grade_upsert,
            planner::planner_grades,
            planner::planner_ics_export,
            planner::planner_import_lockedin,
            planner::planner_quick_add,
            planner::planner_quick_parse,
            planner::planner_subjects,
            planner::planner_subjects_save,
            planner::planner_task_set_status,
            planner::planner_task_upsert,
            planner::planner_tasks,
            planner::planner_today,
            planner::planner_week,
            files::files_duplicates,
            files::files_list,
            files::files_op,
            files::files_open_external,
            files::files_preview,
            files::files_reveal,
            files::files_tree,
            files::files_tags,
            files::files_tags_set,
            files::inbox_capture,
            files::inbox_discard,
            files::inbox_file_to,
            files::inbox_list,
            assistant::assistant_ask_notebook,
            assistant::assistant_clear,
            assistant::assistant_compose,
            assistant::assistant_history,
            assistant::assistant_locate,
            assistant::assistant_record,
            assistant::assistant_run,
            assistant::assistant_status,
            binder::pdf_notes_add,
            binder::pdf_notes_open,
            binder::pdf_page_image,
            notebooklm::nlm_bind,
            notebooklm::nlm_binding,
            notebooklm::nlm_health,
            notebooklm::nlm_login,
            notebooklm::nlm_notebooks,
            notebooklm::nlm_preferences,
            notebooklm::nlm_query,
            notebooklm::nlm_sources,
            notebooklm::nlm_studio_create,
            notebooklm::nlm_studio_download,
            notebooklm::nlm_studio_status,
            notebooklm::nlm_sync,
            notebooklm::nlm_sync_status,
            notebooks::kernel_execute,
            notebooks::kernel_interrupt,
            notebooks::kernel_restart,
            notebooks::kernel_shutdown,
            notebooks::kernel_start,
            notebooks::kernel_status,
            notebooks::notebook_open,
            notebooks::notebook_save,
            notebooks::python_envs,
        ])
        .build(context);
    match result {
        Ok(app) => app.run(|handle, event| {
            if let tauri::RunEvent::Exit = event
                && let Some(state) = handle.try_state::<Arc<state::AppState>>()
            {
                state.shutdown();
            }
        }),
        Err(e) => {
            eprintln!("[all-in-one] fatal: {e}");
            std::process::exit(1);
        }
    }
}

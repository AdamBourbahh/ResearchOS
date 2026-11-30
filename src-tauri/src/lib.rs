//! ResearchOS Tauri v2 shell. All logic lives in the core crates; this crate wires state,
//! commands and plugins.

mod commands;
mod knowledge;
mod lab;
mod literature;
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
        eprintln!("[researchos] {phase} at {:.1} ms", ms_since_start());
    }
}

pub fn run() {
    trace("run");
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            trace("setup");
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let registry = core_storage::Registry::load(&dir.join("registry.json"))?;
            let state = Arc::new(state::AppState::new(registry));
            // `researchos <folder>` opens that workspace on a background thread so the page can
            // load meanwhile; `workspace_current` waits for it (see AppState::wait_boot).
            if let Some(arg) = std::env::args_os().nth(1) {
                let root = std::path::PathBuf::from(arg);
                let boot_state = Arc::clone(&state);
                let handle = std::thread::Builder::new()
                    .name("ros-boot-open".into())
                    .spawn(move || {
                        match core_storage::open_workspace(&root)
                            .map_err(core_domain::IpcError::from)
                            .and_then(|ws| commands::activate(&boot_state, ws))
                        {
                            Ok(_) => trace("workspace opened"),
                            Err(e) => {
                                eprintln!("[researchos] could not open {}: {e}", root.display());
                            }
                        }
                    })?;
                *state.boot.lock() = Some(handle);
            }
            app.manage(state);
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
            knowledge::complete_links,
            knowledge::graph_query,
            knowledge::links_backlinks,
            knowledge::links_unlinked,
            knowledge::note_create,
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
            literature::papers_list,
            literature::paper_detail,
            literature::paper_import,
            literature::paper_pdf_open,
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
        ])
        .run(tauri::generate_context!());
    if let Err(e) = result {
        eprintln!("[researchos] fatal: {e}");
        std::process::exit(1);
    }
}

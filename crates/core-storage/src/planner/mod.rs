//! Phase 8 planner on top of the workspace files (see `core_domain::planner`).
//!
//! Source of truth, per workspace: `planner/tasks/<slug>.md` (frontmatter `type: task`),
//! `planner/{subjects,schedule,grades}.yaml`, `.researchos/focus.jsonl`. Task files are also
//! normal notes; the indexer caches them in the `tasks` / `task_checklist` tables.
//!
//! Per-workspace functions take the workspace folder (`root`) and operate on files only; call
//! `Index::apply_changes(&[path])` afterwards (or let the watcher do it) to refresh the cache.
//! Cross-workspace functions take `&[(WorkspaceId, PathBuf)]` and are read-only.
//!
//! * tasks: [`list_tasks`], [`get_task`], [`upsert_task`], [`set_task_status`], [`quick_parse`],
//!   [`quick_add`]
//! * subjects / schedule / grades: [`get_subjects`], [`save_subjects`], [`get_schedule`],
//!   [`upsert_block`], [`delete_block`], [`block_conflicts`], [`get_grades`], [`upsert_grade`],
//!   [`delete_grade`], [`grade_summaries`]
//! * focus: [`log_focus`], [`read_focus`]
//! * import: [`import_lockedin`]
//! * cross-workspace: [`today`], [`tasks`], [`occurrences`], [`week`], [`focus_stats`],
//!   [`export_ics`], [`reminders`]
//!
//! The desktop app keeps subjects, schedule and grades once for all workspaces (the shared
//! planner in the library, see [`set_shared_root`] and [`migrate_to_shared`]); tasks and
//! focus stay per workspace.

use std::path::{Path, PathBuf};

use parking_lot::RwLock;

static SHARED_ROOT: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Use `root` (a folder holding `planner/`) for subjects, schedule and grades of every
/// workspace in this process. `None` goes back to per-workspace files.
pub fn set_shared_root(root: Option<PathBuf>) {
    *SHARED_ROOT.write() = root;
}

/// The shared planner folder, if one is set.
pub fn shared_root() -> Option<PathBuf> {
    SHARED_ROOT.read().clone()
}

/// Where the subjects (and schedule and grades) used by workspace `root` live.
pub(crate) fn subjects_root(root: &Path) -> PathBuf {
    shared_root().unwrap_or_else(|| root.to_path_buf())
}

mod aggregate;
mod files;
mod import;
mod index;
mod taskfile;
mod taskops;

pub use aggregate::{
    Workspaces, export_ics, focus_stats, occurrences, reminders, tasks, today, week,
};
pub use files::{
    block_conflicts, delete_block, delete_grade, get_catalog, get_grades, get_schedule,
    get_subjects, grade_summaries, log_focus, migrate_to_shared, read_focus, save_catalog,
    save_subjects, upsert_block, upsert_grade,
};
pub use import::{MAX_BACKUP_BYTES, import_lockedin};
pub use taskops::{get_task, list_tasks, quick_add, quick_parse, set_task_status, upsert_task};

pub(crate) use index::{resolve_pending_links, write_task};
pub(crate) use taskfile::{TaskRow, parse_task};

/// Workspace-relative folder prefix of task files; only these are indexed as tasks.
pub(crate) const TASKS_PREFIX: &str = "planner/tasks/";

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
    block_conflicts, delete_block, delete_grade, get_grades, get_schedule, get_subjects,
    grade_summaries, log_focus, read_focus, save_subjects, upsert_block, upsert_grade,
};
pub use import::{MAX_BACKUP_BYTES, import_lockedin};
pub use taskops::{get_task, list_tasks, quick_add, quick_parse, set_task_status, upsert_task};

pub(crate) use index::{resolve_pending_links, write_task};
pub(crate) use taskfile::{TaskRow, parse_task};

/// Workspace-relative folder prefix of task files; only these are indexed as tasks.
pub(crate) const TASKS_PREFIX: &str = "planner/tasks/";

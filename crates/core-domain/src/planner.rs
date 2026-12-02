//! Phase 8 planner DTOs (ported from Locked-In): tasks-as-notes, subjects, weekly schedule,
//! grades with needed-grade calculator, focus sessions, cross-workspace Today, import.
//!
//! Files are the source of truth (per workspace): `planner/tasks/*.md` (frontmatter
//! `type: task`), `planner/subjects.yaml`, `planner/schedule.yaml`, `planner/grades.yaml`,
//! `.researchos/focus.jsonl`. Dates are local `YYYY-MM-DD`, times `HH:MM` (24 h).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::{NoteId, UnixMillis, WorkspaceId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TaskStatus {
    #[default]
    Open,
    Done,
    /// Hidden until reopened (Locked-In "discarded").
    Discarded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TaskKind {
    #[default]
    Task,
    Exam,
    Practice,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize, TS,
)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TaskPriority {
    Low,
    #[default]
    Normal,
    High,
    Urgent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Component {
    Theory,
    Practice,
}

/// `- [ ] text` / `- [x] [[Linked task]]` lines in the task body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChecklistItem {
    pub text: String,
    pub done: bool,
    /// Resolved `[[link]]` target, when the item links another task/note.
    #[serde(default)]
    pub link: Option<NoteId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PlannerTask {
    pub id: NoteId,
    pub workspace: WorkspaceId,
    pub title: String,
    pub status: TaskStatus,
    pub kind: TaskKind,
    pub priority: TaskPriority,
    pub due: Option<String>,
    pub due_time: Option<String>,
    pub estimate_min: Option<u32>,
    /// Subject name (matches `Subject.name`).
    pub subject: Option<String>,
    /// `#rrggbb` of `subject` from the workspace's `planner/subjects.yaml`; `None` when the
    /// task has no subject or the subject is unknown.
    #[serde(default)]
    pub subject_color: Option<String>,
    pub component: Option<Component>,
    pub checklist: Vec<ChecklistItem>,
    /// First ~200 chars of the body (without checklist), for list rows.
    pub excerpt: String,
    #[ts(type = "number")]
    pub mtime: UnixMillis,
}

/// Create (`id: None`) or update a task. Unset fields on update keep their value; `body`
/// replaces the free-text part only (checklist is edited through `checklist`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TaskUpsert {
    pub id: Option<NoteId>,
    pub title: Option<String>,
    pub status: Option<TaskStatus>,
    pub kind: Option<TaskKind>,
    pub priority: Option<TaskPriority>,
    /// `Some("")` clears the field.
    pub due: Option<String>,
    pub due_time: Option<String>,
    /// `Some(0)` clears the estimate.
    pub estimate_min: Option<u32>,
    pub subject: Option<String>,
    pub component: Option<Component>,
    pub checklist: Option<Vec<ChecklistItem>>,
    pub body: Option<String>,
    /// Conflict detection like `NoteWrite.baseMtime`.
    #[ts(type = "number | null")]
    pub base_mtime: Option<UnixMillis>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TaskGroup {
    Overdue,
    Today,
    Tomorrow,
    Next7Days,
    Later,
    NoDate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TaskBucket {
    pub group: TaskGroup,
    pub tasks: Vec<PlannerTask>,
}

/// Task list query. Empty `workspaces` = all registered, available workspaces.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TaskQuery {
    pub workspaces: Vec<WorkspaceId>,
    pub include_done: bool,
    pub include_discarded: bool,
    pub search: Option<String>,
    pub subject: Option<String>,
}

/// Result of parsing quick-add text (`Practice 2 fri 18:00 #math`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct QuickTask {
    pub title: String,
    pub due: String,
    pub due_time: Option<String>,
    pub subject: Option<String>,
    pub kind: TaskKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Subject {
    pub name: String,
    /// `#rrggbb`.
    pub color: String,
}

/// A folder of subjects, e.g. `University/2nd year` or `Languages` (`/` nests groups).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SubjectGroup {
    /// `/`-separated path, at most `SUBJECT_GROUP_DEPTH` levels.
    pub path: String,
    /// Names of the subjects directly in this group (a subject is in at most one group).
    pub subjects: Vec<String>,
}

/// Every subject and how they are grouped. Shared by all workspaces (library-wide).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SubjectCatalog {
    /// Sorted by path; every parent of a group is listed too.
    pub groups: Vec<SubjectGroup>,
    pub subjects: Vec<Subject>,
}

/// Deepest group nesting, e.g. `University/Degree/2nd year/Spring`.
pub const SUBJECT_GROUP_DEPTH: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum BlockKind {
    #[default]
    Class,
    Activity,
}

/// Weekly recurring block in `planner/schedule.yaml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ScheduleBlock {
    /// Stable id within the file (short random), assigned on create.
    pub id: String,
    pub subject: Option<String>,
    pub kind: BlockKind,
    pub title: Option<String>,
    pub room: Option<String>,
    /// 1 = Monday .. 7 = Sunday.
    pub day: u8,
    pub start: String,
    pub end: String,
    /// Term bounds (inclusive).
    pub from: Option<String>,
    pub until: Option<String>,
    pub component: Option<Component>,
    /// Task this block is for, if any.
    pub task: Option<NoteId>,
}

/// A block on a concrete date (Today / week grid).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BlockOccurrence {
    pub workspace: WorkspaceId,
    pub block: ScheduleBlock,
    /// `#rrggbb` of the block's subject from `planner/subjects.yaml`; `None` when unknown.
    #[serde(default)]
    pub subject_color: Option<String>,
    pub date: String,
    #[ts(type = "number")]
    pub starts_at: UnixMillis,
    #[ts(type = "number")]
    pub ends_at: UnixMillis,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Grade {
    pub id: String,
    pub subject: String,
    pub title: String,
    pub component: Option<Component>,
    pub score: f64,
    /// Default 10.
    pub max: f64,
    /// Percent of the final grade (0..=100).
    pub weight: f64,
    pub date: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum NeededStatus {
    /// Already at or above the target with what is graded.
    Passed,
    Achievable,
    Impossible,
    /// All weight graded; nothing left to influence.
    Complete,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NeededGrade {
    /// Target final grade on a 0..=10 scale.
    pub target: f64,
    pub status: NeededStatus,
    /// Average needed on the remaining weight (0..=10), when achievable.
    pub needed: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GradeSummary {
    pub subject: String,
    /// Weighted average of graded items, 0..=10.
    pub average: Option<f64>,
    pub theory: Option<f64>,
    pub practice: Option<f64>,
    /// Sum of weights already graded (percent).
    pub graded_weight: f64,
    /// Contribution so far to the final grade (0..=10).
    pub secured: f64,
    pub needed: Vec<NeededGrade>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FocusSession {
    pub workspace: WorkspaceId,
    #[ts(type = "number")]
    pub start: UnixMillis,
    #[ts(type = "number")]
    pub end: UnixMillis,
    pub minutes: u32,
    pub completed: bool,
    pub task: Option<NoteId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DayMinutes {
    pub date: String,
    pub minutes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FocusStats {
    pub today_min: u32,
    pub week_min: u32,
    /// Consecutive days (ending today or yesterday) with >= 1 completed session.
    pub streak_days: u32,
    pub total_min: u32,
    pub sessions: u32,
    pub last7: Vec<DayMinutes>,
}

/// Cross-workspace Today view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TodayView {
    pub date: String,
    #[ts(type = "number")]
    pub now: UnixMillis,
    pub current: Option<BlockOccurrence>,
    pub next: Option<BlockOccurrence>,
    pub blocks: Vec<BlockOccurrence>,
    /// Overdue + today + tomorrow + next 7 days (open tasks), grouped.
    pub tasks: Vec<TaskBucket>,
    pub focus: FocusStats,
    /// Workspaces that could not be read (missing folder, error).
    pub skipped: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportReport {
    pub dry_run: bool,
    pub subjects: u32,
    pub tasks: u32,
    pub checklist_items: u32,
    pub blocks: u32,
    pub grades: u32,
    pub sessions: u32,
    /// Items already present (idempotent re-import) or invalid, with a reason.
    pub skipped: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NotifySettings {
    pub enabled: bool,
    /// Morning digest time `HH:MM`; `None` disables the digest.
    pub digest_at: Option<String>,
    /// Minutes before a class/activity block; `None` disables.
    pub before_block_min: Option<u32>,
    /// Minutes before a task with a due time; `None` disables.
    pub before_due_min: Option<u32>,
    pub focus_end: bool,
    /// IANA timezone used for `.ics` export (default: system).
    pub timezone: Option<String>,
}

impl Default for NotifySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            digest_at: Some("08:00".into()),
            before_block_min: Some(10),
            before_due_min: Some(60),
            focus_end: true,
            timezone: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_defaults_and_shapes() {
        let u: TaskUpsert = serde_json::from_str(r#"{"title":"Lab report"}"#).expect("de");
        assert_eq!(u.id, None);
        assert_eq!(u.title.as_deref(), Some("Lab report"));
        assert_eq!(
            serde_json::to_string(&TaskGroup::Next7Days).expect("ser"),
            r#""next7Days""#
        );
        assert!(TaskPriority::Urgent > TaskPriority::High);
        let n = NotifySettings::default();
        assert_eq!(n.digest_at.as_deref(), Some("08:00"));
    }
}

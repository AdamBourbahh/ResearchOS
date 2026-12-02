import { open } from "@tauri-apps/plugin-dialog";
import type { BlockOccurrence } from "../bindings/BlockOccurrence";
import type { FocusSession } from "../bindings/FocusSession";
import type { FocusStats } from "../bindings/FocusStats";
import type { Grade } from "../bindings/Grade";
import type { GradeSummary } from "../bindings/GradeSummary";
import type { ImportReport } from "../bindings/ImportReport";
import type { NoteId } from "../bindings/NoteId";
import type { NotifySettings } from "../bindings/NotifySettings";
import type { PlannerTask } from "../bindings/PlannerTask";
import type { QuickTask } from "../bindings/QuickTask";
import type { ScheduleBlock } from "../bindings/ScheduleBlock";
import type { Subject } from "../bindings/Subject";
import type { SubjectCatalog } from "../bindings/SubjectCatalog";
import type { TaskBucket } from "../bindings/TaskBucket";
import type { TaskQuery } from "../bindings/TaskQuery";
import type { TaskStatus } from "../bindings/TaskStatus";
import type { TaskUpsert } from "../bindings/TaskUpsert";
import type { TodayView } from "../bindings/TodayView";
import type { WorkspaceId } from "../bindings/WorkspaceId";
import { call, toIpcError } from "./core";

/** `workspace: null` = the active workspace. */
type Ws = WorkspaceId | null;

export const plannerToday = () => call<TodayView>("planner_today");
export const plannerTasks = (query: TaskQuery) => call<TaskBucket[]>("planner_tasks", { query });
export const plannerTaskUpsert = (workspace: Ws, upsert: TaskUpsert) => call<PlannerTask>("planner_task_upsert", { workspace, upsert });
export const plannerTaskSetStatus = (workspace: WorkspaceId, id: NoteId, status: TaskStatus) =>
  call<PlannerTask>("planner_task_set_status", { workspace, id, status });
export const plannerQuickParse = (text: string) => call<QuickTask>("planner_quick_parse", { text });
export const plannerQuickAdd = (workspace: Ws, text: string) => call<PlannerTask>("planner_quick_add", { workspace, text });
export const plannerSubjects = (workspace: Ws) => call<Subject[]>("planner_subjects", { workspace });
export const plannerSubjectsSave = (workspace: Ws, subjects: Subject[]) => call<Subject[]>("planner_subjects_save", { workspace, subjects });
/** Every subject and its groups; the same in all workspaces (the shared planner in the library). */
export const plannerCatalog = () => call<SubjectCatalog>("planner_catalog");
export const plannerCatalogSave = (catalog: SubjectCatalog) => call<SubjectCatalog>("planner_catalog_save", { catalog });
/** `weekStart` is the Monday, `YYYY-MM-DD`; covers every workspace. */
export const plannerWeek = (weekStart: string) => call<BlockOccurrence[]>("planner_week", { weekStart });
/** Rejects with IpcError code `conflict` when the block overlaps another one. */
export const plannerBlockUpsert = (workspace: Ws, block: ScheduleBlock) => call<ScheduleBlock>("planner_block_upsert", { workspace, block });
export const plannerBlockDelete = (workspace: WorkspaceId, id: string) => call<void>("planner_block_delete", { workspace, id });
export const plannerGrades = (workspace: Ws) => call<Grade[]>("planner_grades", { workspace });
export const plannerGradeSummaries = (workspace: Ws, targets: number[]) => call<GradeSummary[]>("planner_grade_summaries", { workspace, targets });
export const plannerGradeUpsert = (workspace: Ws, grade: Grade) => call<Grade>("planner_grade_upsert", { workspace, grade });
export const plannerGradeDelete = (workspace: Ws, id: string) => call<void>("planner_grade_delete", { workspace, id });
export const plannerFocusLog = (session: FocusSession) => call<FocusStats>("planner_focus_log", { session });
export const plannerFocusStats = () => call<FocusStats>("planner_focus_stats");
/** Rust opens the save dialog; resolves with the saved path. */
export const plannerIcsExport = () => call<string>("planner_ics_export");
export const plannerImportLockedin = (workspace: Ws, path: string, dryRun: boolean) =>
  call<ImportReport>("planner_import_lockedin", { workspace, path, dryRun });
export const notifySettingsGet = () => call<NotifySettings>("notify_settings_get");
export const notifySettingsSet = (settings: NotifySettings) => call<NotifySettings>("notify_settings_set", { settings });
/** Shows one desktop notification now (checks that the OS allows them). */
export const notifyTest = () => call<void>("notify_test");

/** Native picker for a Locked-In JSON export; null when cancelled. */
export async function pickLockedInJson(): Promise<string | null> {
  try {
    const r = await open({ multiple: false, filters: [{ name: "Locked-In export", extensions: ["json"] }] });
    return typeof r === "string" ? r : null;
  } catch (e) {
    throw toIpcError(e);
  }
}

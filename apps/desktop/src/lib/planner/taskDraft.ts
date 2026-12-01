import type { ChecklistItem } from "../../bindings/ChecklistItem";
import type { Component } from "../../bindings/Component";
import type { PlannerTask } from "../../bindings/PlannerTask";
import type { TaskKind } from "../../bindings/TaskKind";
import type { TaskPriority } from "../../bindings/TaskPriority";
import type { TaskUpsert } from "../../bindings/TaskUpsert";

export interface TaskDraft {
  title: string;
  kind: TaskKind;
  priority: TaskPriority;
  due: string;
  dueTime: string;
  estimate: string;
  subject: string;
  component: Component | "";
  checklist: ChecklistItem[];
  /** Free text, only written when creating a task. */
  body: string;
}

export const emptyDraft = (subject = ""): TaskDraft => ({
  title: "", kind: "task", priority: "normal", due: "", dueTime: "", estimate: "", subject, component: "", checklist: [], body: "",
});

export const draftOf = (t: PlannerTask): TaskDraft => ({
  title: t.title, kind: t.kind, priority: t.priority, due: t.due ?? "", dueTime: t.dueTime ?? "",
  estimate: t.estimateMin === null ? "" : String(t.estimateMin), subject: t.subject ?? "", component: t.component ?? "",
  checklist: t.checklist.map((c) => ({ ...c })), body: "",
});

const sameChecklist = (a: ChecklistItem[], b: ChecklistItem[]) =>
  a.length === b.length && a.every((x, i) => x.text === b[i]?.text && x.done === b[i]?.done && x.link === b[i]?.link);

const estimateOf = (s: string): number | null => {
  const n = Math.round(Number(s));
  return s.trim() !== "" && Number.isFinite(n) && n > 0 ? n : null;
};

/**
 * Payload for `planner_task_upsert`. New task: every filled field. Existing task: only fields that
 * changed (`null` keeps the stored value, `""` clears a string field), plus `baseMtime` for conflicts.
 */
export function buildUpsert(draft: TaskDraft, original: PlannerTask | null): TaskUpsert {
  const base: TaskUpsert = {
    id: original?.id ?? null, title: null, status: null, kind: null, priority: null, due: null, dueTime: null,
    estimateMin: null, subject: null, component: null, checklist: null, body: null, baseMtime: original?.mtime ?? null,
  };
  const title = draft.title.trim();
  if (!original) {
    return {
      ...base, title, kind: draft.kind, priority: draft.priority,
      due: draft.due || null, dueTime: draft.dueTime || null, estimateMin: estimateOf(draft.estimate),
      subject: draft.subject || null, component: draft.component || null,
      checklist: draft.checklist.length ? draft.checklist : null, body: draft.body.trim() || null,
    };
  }
  const o = draftOf(original);
  const out: TaskUpsert = { ...base };
  if (title !== o.title) out.title = title;
  if (draft.kind !== o.kind) out.kind = draft.kind;
  if (draft.priority !== o.priority) out.priority = draft.priority;
  if (draft.due !== o.due) out.due = draft.due;
  if (draft.dueTime !== o.dueTime) out.dueTime = draft.dueTime;
  if (draft.subject !== o.subject) out.subject = draft.subject;
  const est = estimateOf(draft.estimate);
  if (est !== null && est !== original.estimateMin) out.estimateMin = est;
  if (draft.component !== o.component && draft.component) out.component = draft.component;
  if (!sameChecklist(draft.checklist, o.checklist)) out.checklist = draft.checklist;
  return out;
}

export const isDirty = (draft: TaskDraft, original: PlannerTask | null): boolean => {
  const u = buildUpsert(draft, original);
  const { id: _i, baseMtime: _b, ...fields } = u;
  return Object.values(fields).some((v) => v !== null);
};

/** Move item `from` to `to` (clamped). */
export function moveItem<T>(list: readonly T[], from: number, to: number): T[] {
  const i = Math.max(0, Math.min(list.length - 1, to));
  if (from === i || from < 0 || from >= list.length) return [...list];
  const out = [...list];
  const [it] = out.splice(from, 1);
  out.splice(i, 0, it as T);
  return out;
}

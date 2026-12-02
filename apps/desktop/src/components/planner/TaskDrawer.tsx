import { useEffect, useMemo, useState } from "react";
import type { PlannerTask } from "../../bindings/PlannerTask";
import type { TaskPriority } from "../../bindings/TaskPriority";
import { toIpcError } from "../../ipc/core";
import { plannerTaskUpsert } from "../../ipc/planner";
import { emitPlannerChange } from "../../lib/planner/sync";
import { changeTaskStatus } from "../../lib/planner/taskActions";
import { buildUpsert, draftOf, emptyDraft, isDirty, type TaskDraft } from "../../lib/planner/taskDraft";
import { usePanes } from "../../stores/panes";
import { useSubjects } from "../../stores/subjects";
import { notify, reportError } from "../../stores/toast";
import { useWorkspace } from "../../stores/workspace";
import { Segmented } from "../Segmented";
import { ChecklistEditor } from "./ChecklistEditor";
import { ManageSubjectsLink, SubjectOptions, WorkspaceBadge, btn, btnPrimary, field } from "./ui";

const KINDS = ["task", "exam", "practice"] as const;
const PRIORITIES: readonly TaskPriority[] = ["low", "normal", "high", "urgent"];

function Labelled({ label, children, className = "" }: { label: string; children: React.ReactNode; className?: string }) {
  return <label className={`grid gap-1 text-xs text-dim ${className}`}>{label}{children}</label>;
}

interface Props { task: PlannerTask | null; onClose: () => void }

/** Edit drawer: every `TaskUpsert` field, checklist, status actions and "Open as note". */
export function TaskDrawer({ task, onClose }: Props) {
  const subjects = useSubjects((s) => s.subjects);
  const activeWs = useWorkspace((s) => s.current?.id);
  const [draft, setDraft] = useState<TaskDraft>(() => (task ? draftOf(task) : emptyDraft()));
  const [saving, setSaving] = useState(false);
  const key = task ? `${task.workspace}:${task.id}:${task.mtime}` : "new";
  // A reload (status change, external edit) hands us a newer task: reset the form to it.
  useEffect(() => setDraft(task ? draftOf(task) : emptyDraft()), [key]);

  const set = <K extends keyof TaskDraft>(k: K, v: TaskDraft[K]) => setDraft((d) => ({ ...d, [k]: v }));
  const dirty = useMemo(() => isDirty(draft, task), [draft, task]);
  const valid = draft.title.trim() !== "";
  const subjectNames = useMemo(() => [...new Set([...subjects.map((s) => s.name), ...(draft.subject ? [draft.subject] : [])])], [subjects, draft.subject]);

  const save = async () => {
    if (!valid || saving) return;
    setSaving(true);
    try {
      const saved = await plannerTaskUpsert(task ? task.workspace : null, buildUpsert(draft, task));
      emitPlannerChange();
      notify(task ? `Saved “${saved.title}”` : `Created “${saved.title}”`);
      if (!task) onClose();
    } catch (e) {
      const err = toIpcError(e);
      if (err.code === "conflict") notify("This task changed on disk. Close the drawer and reopen it to see the latest version.");
      else reportError(err);
    } finally {
      setSaving(false);
    }
  };

  const canOpen = !!task && task.workspace === activeWs;
  const closed = task?.status !== "open";

  return (
    <aside aria-label={task ? "Edit task" : "New task"} className="flex min-h-0 w-full flex-col border-l border-line bg-raised sm:w-[22rem] sm:shrink-0"
      onKeyDown={(e) => {
        if (e.key === "Escape") { e.preventDefault(); onClose(); }
        else if ((e.ctrlKey || e.metaKey) && e.key === "Enter") { e.preventDefault(); void save(); }
      }}>
      <header className="flex items-center gap-2 border-b border-line px-3 py-2">
        <h3 className="flex-1 text-base font-semibold">{task ? "Edit task" : "New task"}</h3>
        {task && <WorkspaceBadge id={task.workspace} />}
        <button type="button" onClick={onClose} className={btn}>Close</button>
      </header>
      <form className="min-h-0 flex-1 overflow-auto px-3 py-2.5" onSubmit={(e) => { e.preventDefault(); void save(); }}>
        <div className="grid gap-3">
          <Labelled label="Title">
            <input autoFocus value={draft.title} onChange={(e) => set("title", e.target.value)} className={field} />
          </Labelled>
          <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
            <Segmented label="Kind" options={KINDS} value={draft.kind} onChange={(v) => set("kind", v)} />
            <Labelled label="Priority" className="min-w-24">
              <select value={draft.priority} onChange={(e) => set("priority", e.target.value as TaskPriority)} className={field}>
                {PRIORITIES.map((p) => <option key={p} value={p}>{p}</option>)}
              </select>
            </Labelled>
          </div>
          <div className="grid grid-cols-[1fr_1fr_5.5rem] gap-2">
            <Labelled label="Due date"><input type="date" value={draft.due} onChange={(e) => set("due", e.target.value)} className={`${field} tabular-nums`} /></Labelled>
            <Labelled label="Due time"><input type="time" value={draft.dueTime} onChange={(e) => set("dueTime", e.target.value)} className={`${field} tabular-nums`} /></Labelled>
            <Labelled label="Estimate (min)"><input type="number" min={1} step={5} value={draft.estimate} onChange={(e) => set("estimate", e.target.value)} className={`${field} tabular-nums`} /></Labelled>
          </div>
          <div className="grid grid-cols-2 gap-2">
            <Labelled label="Subject">
              <select value={draft.subject} onChange={(e) => set("subject", e.target.value)} className={field}>
                <option value="">None</option>
                <SubjectOptions names={subjectNames} />
              </select>
              <ManageSubjectsLink />
            </Labelled>
            <Labelled label="Component">
              <select value={draft.component} onChange={(e) => set("component", e.target.value as TaskDraft["component"])} className={field}>
                <option value="">None</option>
                <option value="theory">Theory</option>
                <option value="practice">Practice</option>
              </select>
            </Labelled>
          </div>
          <div className="grid gap-1 text-xs text-dim">
            <span>Checklist</span>
            <ChecklistEditor items={draft.checklist} onChange={(c) => set("checklist", c)} />
          </div>
          {task ? (
            task.excerpt && <p className="selectable line-clamp-4 rounded border border-line bg-bg px-2 py-1.5 text-xs text-dim" aria-label="Task text">{task.excerpt}</p>
          ) : (
            <Labelled label="Notes">
              <textarea value={draft.body} onChange={(e) => set("body", e.target.value)} rows={4} className={`${field} resize-y`} />
            </Labelled>
          )}
        </div>
      </form>
      <footer className="flex flex-wrap items-center gap-1.5 border-t border-line px-3 py-2">
        <button type="button" disabled={!valid || saving || (!!task && !dirty)} onClick={() => void save()} className={btnPrimary} title="Ctrl+Enter">
          {task ? "Save changes" : "Create task"}
        </button>
        {task && (
          <>
            <button type="button" className={btn} onClick={() => void changeTaskStatus(task, closed ? "open" : "done").then((ok) => ok && onClose())}>{closed ? "Reopen" : "Complete"}</button>
            {task.status === "open" && <button type="button" className={btn} onClick={() => void changeTaskStatus(task, "discarded").then((ok) => ok && onClose())}>Discard</button>}
            <button type="button" disabled={!canOpen} className={`${btn} ml-auto`} title={canOpen ? "Open the task file in a note pane" : "Switch to this task's workspace to open its note"}
              onClick={() => void usePanes.getState().openNote(task.id)}>
              Open as note
            </button>
          </>
        )}
      </footer>
    </aside>
  );
}

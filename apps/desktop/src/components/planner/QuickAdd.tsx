import { useState, type KeyboardEvent } from "react";
import type { PlannerTask } from "../../bindings/PlannerTask";
import { toIpcError } from "../../ipc/core";
import { plannerQuickAdd, plannerTaskSetStatus } from "../../ipc/planner";
import { dayLabel } from "../../lib/planner/dates";
import { useQuickPreview } from "../../lib/planner/quickPreview";
import { emitPlannerChange } from "../../lib/planner/sync";
import { notify, reportError } from "../../stores/toast";
import { Chip, SubjectChip, field, mono } from "./ui";

/** Create the task from quick-add text; offers Undo (discard). Resolves with the task or null on failure. */
export async function submitQuickAdd(text: string): Promise<PlannerTask | null> {
  const t = text.trim();
  if (!t) return null;
  try {
    const task = await plannerQuickAdd(null, t);
    emitPlannerChange();
    notify(`Added “${task.title}”${task.due ? ` for ${dayLabel(task.due)}` : ""}`, {
      label: "Undo",
      run: () => {
        plannerTaskSetStatus(task.workspace, task.id, "discarded").then(emitPlannerChange, reportError);
      },
    });
    return task;
  } catch (e) {
    reportError(toIpcError(e));
    return null;
  }
}

/** What Rust understood from the text: title, date, time, subject and kind. */
export function QuickPreview({ text }: { text: string }) {
  const { task, error, pending } = useQuickPreview(text);
  if (!text.trim()) {
    return <p className="text-xs text-faint">Try: Practice 2 fri 18:00 #math</p>;
  }
  if (error) return <p className="text-xs text-err" role="alert">{error}</p>;
  return (
    <div aria-label="Parsed task" aria-busy={pending} className={`flex min-h-5 flex-wrap items-center gap-1.5 text-xs ${pending ? "opacity-60" : ""}`}>
      {task ? (
        <>
          <span className="max-w-[28ch] truncate font-medium text-fg" title={task.title}>{task.title}</span>
          <Chip tone="accent">{dayLabel(task.due)}</Chip>
          {task.dueTime && <Chip tone="accent"><span className={mono}>{task.dueTime}</span></Chip>}
          {task.kind !== "task" && <Chip tone="warn">{task.kind}</Chip>}
          <SubjectChip name={task.subject} />
        </>
      ) : (
        <span className="text-faint">Reading{"…"}</span>
      )}
    </div>
  );
}

/** Inline quick-add line above the task list. */
export function QuickAddBar() {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const submit = async () => {
    if (busy || !text.trim()) return;
    setBusy(true);
    const task = await submitQuickAdd(text);
    setBusy(false);
    if (task) setText("");
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Enter") {
      e.preventDefault();
      void submit();
    }
  };
  return (
    <div className="grid gap-1 border-b border-line px-3 py-2">
      <input aria-label="Quick add task" value={text} disabled={busy} onChange={(e) => setText(e.target.value)} onKeyDown={onKey}
        placeholder="Add a task: Essay draft tomorrow 17:00 #history" className={`${field} w-full`} />
      <QuickPreview text={text} />
    </div>
  );
}

import type { PlannerTask } from "../../bindings/PlannerTask";
import type { TaskStatus } from "../../bindings/TaskStatus";
import { toIpcError } from "../../ipc/core";
import { plannerTaskSetStatus } from "../../ipc/planner";
import { notify, reportError } from "../../stores/toast";
import { emitPlannerChange } from "./sync";

const VERB: Record<TaskStatus, string> = { open: "Reopened", done: "Completed", discarded: "Discarded" };

/** Set a task's status; offers Undo (back to its previous status) in a toast. Resolves true on success. */
export async function changeTaskStatus(task: Pick<PlannerTask, "id" | "workspace" | "title" | "status">, status: TaskStatus): Promise<boolean> {
  const previous = task.status;
  try {
    await plannerTaskSetStatus(task.workspace, task.id, status);
  } catch (e) {
    reportError(toIpcError(e));
    return false;
  }
  emitPlannerChange();
  notify(`${VERB[status]} “${task.title}”`, {
    label: "Undo",
    run: () => {
      plannerTaskSetStatus(task.workspace, task.id, previous).then(emitPlannerChange, reportError);
    },
  });
  return true;
}

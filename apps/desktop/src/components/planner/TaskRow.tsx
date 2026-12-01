import type { PlannerTask } from "../../bindings/PlannerTask";
import { relativeDay } from "../../lib/planner/dates";
import { CheckIcon } from "../Icons";
import { Chip, SubjectChip, WorkspaceBadge, mono } from "./ui";

const PRIORITY_BAR: Record<PlannerTask["priority"], string> = { low: "bg-transparent", normal: "bg-transparent", high: "bg-warn", urgent: "bg-err" };

interface Props {
  task: PlannerTask;
  /** `YYYY-MM-DD` of today, for relative due labels. */
  today: string;
  onToggle: (task: PlannerTask) => void;
  onOpen: (task: PlannerTask) => void;
  active?: boolean;
  /** Hide the due date (grouped lists already show it in the header). */
  hideDue?: boolean;
}

/** One dense task line: status toggle, title, subject, due, flags. Used by Today and Tasks. */
export function TaskRow({ task, today, onToggle, onOpen, active, hideDue }: Props) {
  const closed = task.status !== "open";
  const overdue = !closed && task.due !== null && task.due < today;
  return (
    <div data-task={task.id} className={`group relative flex h-full items-center gap-2 border-b border-line/60 pl-3 pr-2 ${active ? "bg-accent-dim/50" : "hover:bg-hover"}`}>
      <span aria-hidden="true" className={`absolute inset-y-1 left-0 w-0.5 rounded-full ${PRIORITY_BAR[task.priority]}`} />
      <button type="button" aria-label={closed ? `Reopen ${task.title}` : `Complete ${task.title}`} title={closed ? "Reopen" : "Mark done"}
        onClick={() => onToggle(task)}
        className={`grid size-4 shrink-0 place-items-center rounded-full border ${closed ? "border-ok bg-ok/20 text-ok" : "border-line-strong text-transparent hover:border-ok hover:text-ok"}`}>
        {task.status === "discarded" ? <span className="h-px w-2 bg-faint" /> : <CheckIcon />}
      </button>
      <button type="button" onClick={() => onOpen(task)} title={task.excerpt || task.title}
        className={`min-w-0 flex-1 truncate text-left text-base ${closed ? "text-faint line-through" : ""}`}>
        {task.title}
      </button>
      {task.kind !== "task" && <Chip tone={task.kind === "exam" ? "err" : "warn"}>{task.kind}</Chip>}
      {task.priority === "urgent" && <Chip tone="err">urgent</Chip>}
      <SubjectChip name={task.subject} />
      {task.estimateMin !== null && <span className={`${mono} shrink-0 text-2xs text-faint`}>{task.estimateMin} min</span>}
      {!hideDue && task.due && (
        <span className={`${mono} shrink-0 text-2xs ${overdue ? "text-err" : "text-dim"}`}>
          {relativeDay(task.due, today)}{task.dueTime ? ` ${task.dueTime}` : ""}
        </span>
      )}
      {hideDue && task.dueTime && <span className={`${mono} shrink-0 text-2xs text-dim`}>{task.dueTime}</span>}
      <WorkspaceBadge id={task.workspace} />
    </div>
  );
}

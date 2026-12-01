import { useEffect, useMemo } from "react";
import type { PlannerTask } from "../../bindings/PlannerTask";
import { ymd } from "../../lib/planner/dates";
import { onPlannerChange } from "../../lib/planner/sync";
import { changeTaskStatus } from "../../lib/planner/taskActions";
import { useSubjects } from "../../stores/subjects";
import { useTasks } from "../../stores/tasks";
import { PlusIcon } from "../Icons";
import { QuickAddBar } from "./QuickAdd";
import { TaskDrawer } from "./TaskDrawer";
import { TaskGroups } from "./TaskGroups";
import { Empty, PaneBar, btn, field, mono } from "./ui";

const toggle = (task: PlannerTask) => void changeTaskStatus(task, task.status === "open" ? "done" : "open");

export default function TasksPane() {
  const buckets = useTasks((s) => s.buckets);
  const loading = useTasks((s) => s.loading);
  const search = useTasks((s) => s.search);
  const subject = useTasks((s) => s.subject);
  const includeDone = useTasks((s) => s.includeDone);
  const includeDiscarded = useTasks((s) => s.includeDiscarded);
  const editing = useTasks((s) => s.editing);
  const creating = useTasks((s) => s.creating);
  const subjects = useSubjects((s) => s.subjects);
  const today = ymd(new Date());

  useEffect(() => {
    void useTasks.getState().load();
    void useSubjects.getState().load();
    return onPlannerChange(() => void useTasks.getState().load());
  }, []);

  const total = useMemo(() => buckets.reduce((n, b) => n + b.tasks.length, 0), [buckets]);
  const selected = useMemo(() => (editing ? buckets.flatMap((b) => b.tasks).find((t) => t.workspace === editing.workspace && t.id === editing.id) ?? null : null), [buckets, editing]);
  const drawerOpen = creating || selected !== null;
  const filtered = search.trim() !== "" || subject !== null || includeDone || includeDiscarded;

  return (
    <div className="flex h-full min-h-0 min-w-0">
      <div className={`flex min-w-0 flex-1 flex-col ${drawerOpen ? "max-sm:hidden" : ""}`}>
        <PaneBar label="Task filters">
          <input type="search" aria-label="Search tasks" value={search} placeholder="Search tasks" onChange={(e) => useTasks.getState().setFilters({ search: e.target.value })} className={`${field} w-44`} />
          <select aria-label="Filter by subject" value={subject ?? ""} onChange={(e) => useTasks.getState().setFilters({ subject: e.target.value || null })} className={field}>
            <option value="">All subjects</option>
            {subjects.map((s) => <option key={s.name} value={s.name}>{s.name}</option>)}
          </select>
          <label className="flex items-center gap-1.5 text-sm text-dim">
            <input type="checkbox" checked={includeDone} onChange={(e) => useTasks.getState().setFilters({ includeDone: e.target.checked })} className="accent-[var(--color-accent)]" /> Done
          </label>
          <label className="flex items-center gap-1.5 text-sm text-dim">
            <input type="checkbox" checked={includeDiscarded} onChange={(e) => useTasks.getState().setFilters({ includeDiscarded: e.target.checked })} className="accent-[var(--color-accent)]" /> Discarded
          </label>
          <span className={`${mono} ml-auto text-xs text-faint`} aria-live="polite">{loading ? "Loading…" : `${total} ${total === 1 ? "task" : "tasks"}`}</span>
          <button type="button" className={`${btn} flex items-center gap-1`} onClick={() => useTasks.getState().newTask()}><PlusIcon /> New task</button>
        </PaneBar>
        <QuickAddBar />
        {total === 0 && !loading ? (
          filtered ? (
            <Empty title="No tasks match" hint="Clear the search or filters to see everything." />
          ) : (
            <Empty title="No open tasks" hint="Type a task above, for example: Practice 2 fri 18:00 #math." />
          )
        ) : (
          <TaskGroups buckets={buckets} today={today} alwaysVirtual onToggle={toggle} onOpen={(t) => useTasks.getState().focusTask(t.workspace, t.id)}
            activeKey={editing ? `${editing.workspace}:${editing.id}` : null} />
        )}
      </div>
      {drawerOpen && <TaskDrawer key={creating ? "new" : `${selected?.workspace}:${selected?.id}`} task={creating ? null : selected} onClose={() => useTasks.getState().closeEditor()} />}
    </div>
  );
}

import { useEffect, useMemo } from "react";
import { runCommand } from "../../actions";
import type { BlockOccurrence } from "../../bindings/BlockOccurrence";
import type { PlannerTask } from "../../bindings/PlannerTask";
import { clock, dayLabel, untilLabel } from "../../lib/planner/dates";
import { onPlannerChange } from "../../lib/planner/sync";
import { changeTaskStatus } from "../../lib/planner/taskActions";
import { useNow } from "../../lib/useNow";
import { useFocus } from "../../stores/focus";
import { useSubjects } from "../../stores/subjects";
import { useTasks } from "../../stores/tasks";
import { useToday } from "../../stores/today";
import { PlayIcon } from "../Icons";
import { TaskGroups } from "./TaskGroups";
import { Chip, Empty, Loading, SubjectChip, WorkspaceBadge, btn, mono } from "./ui";

const REFRESH_MS = 60_000;

export function splitBlocks(blocks: readonly BlockOccurrence[], now: number) {
  const current = blocks.find((b) => b.startsAt <= now && now < b.endsAt) ?? null;
  const next = blocks.find((b) => b.startsAt > now) ?? null;
  return { current, next };
}

const timeOf = (ms: number) => new Date(ms).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
const blockTitle = (b: BlockOccurrence) => b.block.title ?? b.block.subject ?? (b.block.kind === "class" ? "Class" : "Activity");

export default function TodayPane() {
  const view = useToday((s) => s.view);
  const loading = useToday((s) => s.loading);
  const error = useToday((s) => s.error);

  useEffect(() => {
    void useToday.getState().load();
    void useSubjects.getState().load();
    const off = onPlannerChange(() => void useToday.getState().load());
    const timer = setInterval(() => void useToday.getState().load(), REFRESH_MS);
    return () => {
      off();
      clearInterval(timer);
    };
  }, []);

  if (!view) {
    return error ? <Empty title="Today could not be loaded" hint={error}><button type="button" className={btn} onClick={() => void useToday.getState().load()}>Try again</button></Empty> : <Loading text={loading ? "Loading today…" : "Loading…"} />;
  }
  const taskCount = view.tasks.reduce((n, b) => n + b.tasks.length, 0);

  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex shrink-0 flex-wrap items-baseline gap-x-4 gap-y-1 border-b border-line px-4 py-2.5">
        <h2 className="text-xl font-semibold tracking-tight">{dayLabel(view.date)}</h2>
        <FocusSummary />
        {view.skipped.length > 0 && (
          <span className="text-xs text-warn" title={view.skipped.join("\n")}>{view.skipped.length} workspace{view.skipped.length === 1 ? "" : "s"} unreadable</span>
        )}
      </header>
      <div className="grid min-h-0 flex-1 grid-rows-[minmax(0,40%)_minmax(0,1fr)] gap-px overflow-hidden bg-line lg:grid-cols-[minmax(18rem,2fr)_3fr] lg:grid-rows-none">
        <section aria-label="Schedule today" className="min-h-0 overflow-auto bg-surface px-4 py-3">
          <NowCard blocks={view.blocks} />
          <Timeline blocks={view.blocks} />
        </section>
        <section aria-label="Due tasks" className="flex min-h-0 flex-col bg-surface">
          <div className="flex items-baseline gap-2 px-4 pb-1 pt-3">
            <h3 className="text-base font-semibold">Due</h3>
            <span className={`${mono} text-xs text-faint`}>{taskCount}</span>
            <button type="button" className={`${btn} ml-auto`} onClick={() => runCommand("planner.quickAdd")}>Add task</button>
          </div>
          {taskCount === 0 ? (
            <Empty title="Nothing due this week" hint="Press Ctrl+Shift+N to capture a task." />
          ) : (
            <TaskGroups buckets={view.tasks} today={view.date} onToggle={complete} onOpen={open} />
          )}
        </section>
      </div>
    </div>
  );
}

function complete(task: PlannerTask) {
  useToday.getState().hideTask(task.workspace, task.id);
  void changeTaskStatus(task, "done").then((ok) => {
    if (!ok) void useToday.getState().load();
  });
}

function open(task: PlannerTask) {
  useTasks.getState().focusTask(task.workspace, task.id);
  runCommand("planner.tasks");
}

function FocusSummary() {
  const stats = useToday((s) => s.view?.focus);
  const status = useFocus((s) => s.state.status);
  if (!stats) return null;
  return (
    <div className="flex items-center gap-3 text-sm text-dim">
      <span><span className={`${mono} text-fg`}>{stats.todayMin}</span> min focused</span>
      <span title="Consecutive days with a completed session"><span className={`${mono} text-fg`}>{stats.streakDays}</span> day streak</span>
      <button type="button" onClick={() => runCommand(status === "running" ? "planner.focus" : "focus.start")} className="flex items-center gap-1 rounded px-1.5 py-0.5 text-accent hover:bg-hover">
        <PlayIcon /> {status === "running" ? "Open timer" : "Start focus"}
      </button>
    </div>
  );
}

/** Current class with a live countdown, else the next one. */
function NowCard({ blocks }: { blocks: readonly BlockOccurrence[] }) {
  const now = useNow(1000);
  const { current, next } = useMemo(() => splitBlocks(blocks, now), [blocks, now]);
  if (!current && !next) {
    return <div className="mb-3 rounded-md border border-line bg-raised px-3 py-2.5 text-sm text-dim">Nothing else scheduled today.</div>;
  }
  const b = current ?? next!;
  const total = b.endsAt - b.startsAt;
  const done = current ? Math.min(1, (now - current.startsAt) / total) : 0;
  return (
    <div className="mb-4 rounded-md border border-line bg-raised px-3 py-2.5" aria-label={current ? "Current block" : "Next block"}>
      <div className="flex items-center gap-2 text-xs text-dim">
        <span className={current ? "text-accent" : ""}>{current ? "Now" : "Next"}</span>
        <WorkspaceBadge id={b.workspace} />
      </div>
      <div className="mt-0.5 flex items-baseline gap-2">
        <span className="min-w-0 flex-1 truncate text-lg font-semibold">{blockTitle(b)}</span>
        <span className={`${mono} shrink-0 text-lg ${current ? "text-accent" : "text-fg"}`} aria-live="off" data-testid="countdown">
          {current ? clock(current.endsAt - now) : untilLabel(b.startsAt - now)}
        </span>
      </div>
      <div className={`${mono} mt-0.5 flex gap-2 text-xs text-dim`}>
        <span>{timeOf(b.startsAt)}{"–"}{timeOf(b.endsAt)}</span>
        {b.block.room && <span>{b.block.room}</span>}
        <span className="ml-auto">{current ? "left" : "from now"}</span>
      </div>
      {current && (
        <div className="mt-2 h-1 overflow-hidden rounded-full bg-line" role="progressbar" aria-label="Block progress" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(done * 100)}>
          <div className="h-full bg-accent" style={{ width: `${done * 100}%` }} />
        </div>
      )}
      {current && next && <p className={`${mono} mt-2 text-xs text-faint`}>Then {blockTitle(next)} at {timeOf(next.startsAt)}</p>}
    </div>
  );
}

function Timeline({ blocks }: { blocks: readonly BlockOccurrence[] }) {
  const now = useNow(30_000);
  if (blocks.length === 0) return <p className="text-sm text-faint">No classes or activities today.</p>;
  return (
    <ol aria-label="Today's blocks" className="relative grid gap-0.5 border-l border-line pl-3">
      {blocks.map((b) => {
        const live = b.startsAt <= now && now < b.endsAt;
        const past = b.endsAt <= now;
        return (
          <li key={`${b.workspace}:${b.block.id}:${b.date}`} aria-current={live ? "true" : undefined} className={`relative flex items-baseline gap-2 py-1 ${past ? "opacity-50" : ""}`}>
            <span aria-hidden="true" className={`absolute -left-[16.5px] top-2.5 size-2 rounded-full border ${live ? "border-accent bg-accent" : "border-line-strong bg-surface"}`} />
            <span className={`${mono} w-[7.5rem] shrink-0 text-xs text-dim`}>{timeOf(b.startsAt)}{"–"}{timeOf(b.endsAt)}</span>
            <span className="min-w-0 flex-1 truncate text-base">{blockTitle(b)}</span>
            {b.block.kind === "activity" && <Chip>activity</Chip>}
            {b.block.component && <Chip>{b.block.component}</Chip>}
            {b.block.title && <SubjectChip name={b.block.subject} />}
            {b.block.room && <span className="shrink-0 text-xs text-faint">{b.block.room}</span>}
            <WorkspaceBadge id={b.workspace} />
          </li>
        );
      })}
    </ol>
  );
}

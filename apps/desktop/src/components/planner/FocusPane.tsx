import { useEffect, useMemo, useState } from "react";
import type { DayMinutes } from "../../bindings/DayMinutes";
import type { PlannerTask } from "../../bindings/PlannerTask";
import { plannerTasks } from "../../ipc/planner";
import { clock, dayLabel } from "../../lib/planner/dates";
import { PHASE_LABEL, PRESETS, phaseMs, remaining } from "../../lib/planner/pomodoro";
import { onPlannerChange } from "../../lib/planner/sync";
import { useNow } from "../../lib/useNow";
import { useFocus } from "../../stores/focus";
import { PauseIcon, PlayIcon, SkipIcon, StopIcon } from "../Icons";
import { btn, btnPrimary, field, mono } from "./ui";

export default function FocusPane() {
  const st = useFocus((s) => s.state);
  const settings = useFocus((s) => s.settings);
  const stats = useFocus((s) => s.stats);
  const running = st.status === "running";
  const now = useNow(running ? 250 : 1000);
  const left = remaining(st, now);
  const total = phaseMs(st.phase, settings);
  const progress = Math.min(1, Math.max(0, 1 - left / total));

  useEffect(() => {
    void useFocus.getState().loadStats();
    return onPlannerChange(() => void useFocus.getState().loadStats());
  }, []);

  const f = useFocus.getState;
  const dots = Array.from({ length: settings.longEvery }, (_, i) => i < st.cycle % settings.longEvery);

  return (
    <div className="grid h-full min-h-0 gap-px overflow-auto bg-line lg:grid-cols-[minmax(20rem,3fr)_2fr]">
      <section aria-label="Timer" className="flex flex-col items-center gap-4 bg-surface px-4 py-8">
        <div className="flex items-center gap-2 text-sm text-dim">
          <span className={st.phase === "focus" ? "text-accent" : "text-ok"}>{PHASE_LABEL[st.phase]}</span>
          <span aria-label={`Cycle ${st.cycle % settings.longEvery} of ${settings.longEvery}`} className="flex gap-1">
            {dots.map((on, i) => <span key={i} className={`size-1.5 rounded-full ${on ? "bg-accent" : "bg-line-strong"}`} />)}
          </span>
        </div>
        <div role="timer" aria-label="Time remaining" data-testid="clock" className={`${mono} text-[4.25rem] font-light leading-none tracking-tight ${st.status === "paused" ? "text-faint" : ""}`}>
          {clock(left)}
        </div>
        <div className="h-1 w-full max-w-sm overflow-hidden rounded-full bg-line" role="progressbar" aria-label="Phase progress" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(progress * 100)}>
          <div className="h-full bg-accent" style={{ width: `${progress * 100}%` }} />
        </div>
        <div className="flex items-center gap-2">
          {running ? (
            <button type="button" className={`${btnPrimary} flex items-center gap-1.5 px-4 py-1.5`} onClick={() => f().pause()}><PauseIcon /> Pause</button>
          ) : (
            <button type="button" className={`${btnPrimary} flex items-center gap-1.5 px-4 py-1.5`} onClick={() => f().start()}><PlayIcon /> {st.status === "paused" ? "Resume" : "Start"}</button>
          )}
          <button type="button" className={`${btn} flex items-center gap-1.5`} disabled={st.status === "idle"} onClick={() => f().skip()} title="Skip to the next phase"><SkipIcon /> Skip</button>
          <button type="button" className={`${btn} flex items-center gap-1.5`} disabled={st.status === "idle"} onClick={() => f().stop()} title="End the round; time already focused is logged"><StopIcon /> Stop</button>
        </div>
        <fieldset className="flex flex-wrap items-center justify-center gap-1.5" disabled={st.status !== "idle" || st.phase !== "focus"}>
          <legend className="sr-only">Focus length</legend>
          {PRESETS.map((m) => (
            <button key={m} type="button" aria-pressed={settings.focus === m} onClick={() => f().setSettings({ focus: m })}
              className={`${mono} rounded border px-2 py-0.5 text-sm disabled:opacity-40 ${settings.focus === m ? "border-accent bg-accent-dim text-fg" : "border-line-strong text-dim hover:text-fg"}`}>
              {m}m
            </button>
          ))}
        </fieldset>
        <TaskLink />
        <Options />
      </section>
      <section aria-label="Statistics" className="bg-surface px-4 py-5">
        <h3 className="mb-2 text-base font-semibold">Focus time</h3>
        {stats ? (
          <>
            <dl className="grid grid-cols-3 gap-x-4 gap-y-3">
              <Stat label="Today" value={`${stats.todayMin}`} unit="min" />
              <Stat label="This week" value={`${stats.weekMin}`} unit="min" />
              <Stat label="Streak" value={`${stats.streakDays}`} unit={stats.streakDays === 1 ? "day" : "days"} />
              <Stat label="All time" value={`${(stats.totalMin / 60).toFixed(1)}`} unit="h" />
              <Stat label="Sessions" value={`${stats.sessions}`} unit="" />
            </dl>
            <Bars days={stats.last7} />
          </>
        ) : (
          <p className="text-sm text-faint">Loading{"…"}</p>
        )}
      </section>
    </div>
  );
}

function Stat({ label, value, unit }: { label: string; value: string; unit: string }) {
  return (
    <div>
      <dt className="text-xs text-dim">{label}</dt>
      <dd className={`${mono} text-xl`}>{value}<span className="ml-1 text-xs text-faint">{unit}</span></dd>
    </div>
  );
}

/** Seven day bars; a plain list of divs is enough for seven values. */
export function Bars({ days }: { days: DayMinutes[] }) {
  const max = Math.max(1, ...days.map((d) => d.minutes));
  return (
    <figure className="mt-5" aria-label="Focus minutes, last 7 days">
      <div className="flex h-28 items-end gap-2 border-b border-line">
        {days.map((d, i) => (
          <div key={d.date} className="flex h-full min-w-0 flex-1 flex-col items-center justify-end gap-1" title={`${dayLabel(d.date)}: ${d.minutes} min`}>
            <span className={`${mono} text-2xs text-faint`}>{d.minutes > 0 ? d.minutes : ""}</span>
            <div role="img" aria-label={`${dayLabel(d.date)}: ${d.minutes} minutes`} className={`w-full rounded-t-sm ${i === days.length - 1 ? "bg-accent" : "bg-accent/50"}`} style={{ height: `${(d.minutes / max) * 80}%`, minHeight: d.minutes > 0 ? 2 : 0 }} />
          </div>
        ))}
      </div>
      <div className="mt-1 flex gap-2">
        {days.map((d) => <span key={d.date} className="min-w-0 flex-1 text-center text-2xs text-faint">{dayLabel(d.date).split(" ")[0]}</span>)}
      </div>
    </figure>
  );
}

function TaskLink() {
  const task = useFocus((s) => s.state.task);
  const [tasks, setTasks] = useState<PlannerTask[]>([]);
  useEffect(() => {
    let live = true;
    plannerTasks({ workspaces: [], includeDone: false, includeDiscarded: false, search: null, subject: null }).then(
      (buckets) => live && setTasks(buckets.flatMap((b) => b.tasks)),
      () => undefined,
    );
    return () => { live = false; };
  }, []);
  const options = useMemo(() => (task && !tasks.some((t) => t.id === task.id && t.workspace === task.workspace) ? [{ workspace: task.workspace, id: task.id, title: task.title } as Pick<PlannerTask, "workspace" | "id" | "title">, ...tasks] : tasks), [tasks, task]);
  return (
    <label className="grid w-full max-w-sm gap-1 text-xs text-dim">
      Working on
      <select value={task ? `${task.workspace}\u0000${task.id}` : ""} className={field}
        onChange={(e) => {
          const hit = options.find((t) => `${t.workspace}\u0000${t.id}` === e.target.value);
          useFocus.getState().setTask(hit ? { workspace: hit.workspace, id: hit.id, title: hit.title } : null);
        }}>
        <option value="">No task</option>
        {options.map((t) => <option key={`${t.workspace}\u0000${t.id}`} value={`${t.workspace}\u0000${t.id}`}>{t.title}</option>)}
      </select>
    </label>
  );
}

function Options() {
  const s = useFocus((x) => x.settings);
  const set = useFocus.getState().setSettings;
  const num = (label: string, key: "short" | "long" | "longEvery", max: number) => (
    <label className="grid gap-1 text-xs text-dim">{label}
      <input type="number" min={1} max={max} value={s[key]} onChange={(e) => { const n = Math.round(Number(e.target.value)); if (n >= 1 && n <= max) set({ [key]: n }); }} className={`${field} w-16 tabular-nums`} />
    </label>
  );
  const check = (label: string, key: "autoStartBreaks" | "autoStartFocus" | "sound") => (
    <label className="flex items-center gap-1.5 text-sm text-dim">
      <input type="checkbox" checked={s[key]} onChange={(e) => set({ [key]: e.target.checked })} className="accent-[var(--color-accent)]" /> {label}
    </label>
  );
  return (
    <details className="w-full max-w-sm rounded border border-line">
      <summary className="cursor-default px-2.5 py-1.5 text-sm text-dim hover:text-fg">Breaks and sound</summary>
      <div className="grid gap-3 border-t border-line px-2.5 py-2.5">
        <div className="flex gap-3">
          {num("Short break (min)", "short", 60)}
          {num("Long break (min)", "long", 90)}
          {num("Long break every", "longEvery", 12)}
        </div>
        <div className="flex flex-wrap gap-x-4 gap-y-1">
          {check("Auto-start breaks", "autoStartBreaks")}
          {check("Auto-start focus", "autoStartFocus")}
          {check("Play a sound", "sound")}
        </div>
      </div>
    </details>
  );
}

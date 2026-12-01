import type { NoteId } from "../../bindings/NoteId";
import type { WorkspaceId } from "../../bindings/WorkspaceId";

export type Phase = "focus" | "short" | "long";
export type Status = "idle" | "running" | "paused";

export interface PomodoroSettings {
  focus: number;
  short: number;
  long: number;
  /** A long break after this many focus cycles. */
  longEvery: number;
  autoStartBreaks: boolean;
  autoStartFocus: boolean;
  sound: boolean;
}

export interface LinkedTask { workspace: WorkspaceId; id: NoteId; title: string }

export interface PomodoroState {
  phase: Phase;
  status: Status;
  /** Deadline of the running phase (ms); derived time never counts ticks. */
  endsAt: number | null;
  /** Remaining time while idle or paused. */
  remainingMs: number;
  /** Completed focus cycles in this round. */
  cycle: number;
  task: LinkedTask | null;
  /** Wall-clock start of the focus session being timed (for the log). */
  startedAt: number | null;
}

export interface LoggedSession { workspace: WorkspaceId | null; start: number; end: number; minutes: number; completed: boolean; task: NoteId | null }

export const PRESETS = [15, 25, 30, 45, 60] as const;
export const DEFAULT_SETTINGS: PomodoroSettings = {
  focus: 25, short: 5, long: 15, longEvery: 4, autoStartBreaks: true, autoStartFocus: false, sound: true,
};

export const phaseMs = (phase: Phase, s: PomodoroSettings) => (phase === "focus" ? s.focus : phase === "short" ? s.short : s.long) * 60_000;
export const PHASE_LABEL: Record<Phase, string> = { focus: "Focus", short: "Short break", long: "Long break" };

export function initialState(s: PomodoroSettings): PomodoroState {
  return { phase: "focus", status: "idle", endsAt: null, remainingMs: phaseMs("focus", s), cycle: 0, task: null, startedAt: null };
}

export const remaining = (st: PomodoroState, now: number) => (st.status === "running" && st.endsAt !== null ? Math.max(0, st.endsAt - now) : st.remainingMs);

export function start(st: PomodoroState, now: number): PomodoroState {
  if (st.status === "running") return st;
  return {
    ...st, status: "running", endsAt: now + st.remainingMs,
    startedAt: st.phase === "focus" ? (st.startedAt ?? now) : null,
  };
}

export function pause(st: PomodoroState, now: number): PomodoroState {
  if (st.status !== "running") return st;
  return { ...st, status: "paused", endsAt: null, remainingMs: remaining(st, now) };
}

/** Change the focus length while idle (preset buttons). */
export function withFocusMinutes(st: PomodoroState, s: PomodoroSettings): PomodoroState {
  return st.status === "idle" && st.phase === "focus" ? { ...st, remainingMs: phaseMs("focus", s) } : st;
}

function nextPhase(st: PomodoroState, s: PomodoroSettings, completed: boolean): { phase: Phase; cycle: number } {
  if (st.phase !== "focus") return { phase: "focus", cycle: st.cycle };
  const cycle = completed ? st.cycle + 1 : st.cycle;
  return { phase: completed && cycle % s.longEvery === 0 ? "long" : "short", cycle };
}

function sessionOf(st: PomodoroState, s: PomodoroSettings, end: number, completed: boolean): LoggedSession | null {
  if (st.phase !== "focus" || st.startedAt === null) return null;
  const elapsed = phaseMs("focus", s) - remaining(st, end);
  const minutes = completed ? Math.round(phaseMs("focus", s) / 60_000) : Math.floor(elapsed / 60_000);
  if (minutes < 1) return null;
  return { workspace: st.task?.workspace ?? null, start: st.startedAt, end, minutes, completed, task: st.task?.id ?? null };
}

export interface Step { state: PomodoroState; logged: LoggedSession | null; finished: Phase | null }

/** Advance to the next phase. `completed` false = the user skipped it. */
function advance(st: PomodoroState, s: PomodoroSettings, now: number, completed: boolean): Step {
  const end = completed && st.endsAt !== null ? st.endsAt : now;
  const logged = sessionOf(st, s, end, completed);
  const { phase, cycle } = nextPhase(st, s, completed);
  const auto = phase === "focus" ? s.autoStartFocus : s.autoStartBreaks;
  const base: PomodoroState = { ...st, phase, cycle, status: "idle", endsAt: null, remainingMs: phaseMs(phase, s), startedAt: null };
  return { state: auto && completed ? start(base, now) : base, logged, finished: completed ? st.phase : null };
}

/** Called on an interval and on resume from sleep; completes the phase once its deadline passed. */
export function tick(st: PomodoroState, s: PomodoroSettings, now: number): Step {
  if (st.status !== "running" || st.endsAt === null || now < st.endsAt) return { state: st, logged: null, finished: null };
  return advance(st, s, now, true);
}

export const skip = (st: PomodoroState, s: PomodoroSettings, now: number): Step => advance(st, s, now, false);

/** Abandon the round: partial focus time (>= 1 min) is logged as not completed. */
export function stop(st: PomodoroState, s: PomodoroSettings, now: number): Step {
  const logged = sessionOf(st, s, now, false);
  return { state: { ...initialState(s), task: st.task }, logged, finished: null };
}

/* ---- persistence (localStorage may be unavailable) ---- */
const STATE_KEY = "researchos.focus.state";
const SETTINGS_KEY = "researchos.focus.settings";

function read(key: string): unknown {
  try {
    const raw = localStorage.getItem(key);
    return raw ? JSON.parse(raw) : null;
  } catch {
    return null;
  }
}
function write(key: string, v: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(v));
  } catch { /* in-memory only */ }
}

const clampInt = (v: unknown, fallback: number, max: number) => {
  const n = Math.round(Number(v));
  return Number.isFinite(n) && n >= 1 && n <= max ? n : fallback;
};

export function loadSettings(): PomodoroSettings {
  const r = (read(SETTINGS_KEY) ?? {}) as Partial<PomodoroSettings>;
  const d = DEFAULT_SETTINGS;
  return {
    focus: clampInt(r.focus, d.focus, 180), short: clampInt(r.short, d.short, 60), long: clampInt(r.long, d.long, 90),
    longEvery: clampInt(r.longEvery, d.longEvery, 12),
    autoStartBreaks: typeof r.autoStartBreaks === "boolean" ? r.autoStartBreaks : d.autoStartBreaks,
    autoStartFocus: typeof r.autoStartFocus === "boolean" ? r.autoStartFocus : d.autoStartFocus,
    sound: typeof r.sound === "boolean" ? r.sound : d.sound,
  };
}
export const saveSettings = (s: PomodoroSettings) => write(SETTINGS_KEY, s);

export function loadState(s: PomodoroSettings): PomodoroState {
  const r = read(STATE_KEY) as Partial<PomodoroState> | null;
  const base = initialState(s);
  if (!r || typeof r !== "object") return base;
  const phase: Phase = r.phase === "short" || r.phase === "long" ? r.phase : "focus";
  const status: Status = r.status === "running" && typeof r.endsAt === "number" ? "running" : r.status === "paused" ? "paused" : "idle";
  const task = r.task && typeof r.task.id === "string" && typeof r.task.workspace === "string" ? { workspace: r.task.workspace, id: r.task.id, title: String(r.task.title ?? "") } : null;
  return {
    phase, status, endsAt: status === "running" ? (r.endsAt as number) : null,
    remainingMs: typeof r.remainingMs === "number" && r.remainingMs > 0 ? r.remainingMs : phaseMs(phase, s),
    cycle: Number.isInteger(r.cycle) && (r.cycle as number) >= 0 ? (r.cycle as number) : 0,
    task, startedAt: typeof r.startedAt === "number" ? r.startedAt : null,
  };
}
export const saveState = (st: PomodoroState) => write(STATE_KEY, st);

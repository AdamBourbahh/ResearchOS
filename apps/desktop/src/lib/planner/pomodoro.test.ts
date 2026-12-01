import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  DEFAULT_SETTINGS, initialState, loadSettings, loadState, pause, phaseMs, remaining, saveSettings, saveState, skip, start, stop, tick, type PomodoroSettings,
} from "./pomodoro";

const S: PomodoroSettings = { ...DEFAULT_SETTINGS, autoStartBreaks: false, autoStartFocus: false };
const MIN = 60_000;
const T0 = 1_700_000_000_000;

describe("pomodoro state machine", () => {
  it("counts down from an end timestamp and pauses without losing time", () => {
    const running = start(initialState(S), T0);
    expect(remaining(running, T0 + 10 * MIN)).toBe(15 * MIN);
    const paused = pause(running, T0 + 10 * MIN);
    expect(paused).toMatchObject({ status: "paused", endsAt: null, remainingMs: 15 * MIN });
    const resumed = start(paused, T0 + 20 * MIN);
    expect(resumed.endsAt).toBe(T0 + 35 * MIN);
    expect(resumed.startedAt).toBe(T0);
  });

  it("does nothing before the deadline", () => {
    const running = start(initialState(S), T0);
    const step = tick(running, S, T0 + 24 * MIN);
    expect(step.state).toBe(running);
    expect(step.logged).toBeNull();
  });

  it("completes a focus phase: logs 25 minutes, moves to a short break", () => {
    const step = tick(start(initialState(S), T0), S, T0 + 25 * MIN + 400);
    expect(step.finished).toBe("focus");
    expect(step.logged).toEqual({ workspace: null, start: T0, end: T0 + 25 * MIN, minutes: 25, completed: true, task: null });
    expect(step.state).toMatchObject({ phase: "short", status: "idle", cycle: 1, remainingMs: 5 * MIN });
  });

  it("takes a long break after every Nth focus cycle", () => {
    let st = { ...initialState(S), cycle: 3 };
    st = tick(start(st, T0), S, T0 + 25 * MIN).state;
    expect(st).toMatchObject({ phase: "long", cycle: 4, remainingMs: phaseMs("long", S) });
    const back = tick(start(st, T0), S, T0 + 15 * MIN).state;
    expect(back.phase).toBe("focus");
  });

  it("auto-starts the break from the moment it is noticed and the next focus only when enabled", () => {
    const auto: PomodoroSettings = { ...S, autoStartBreaks: true };
    const step = tick(start(initialState(auto), T0), auto, T0 + 30 * MIN);
    expect(step.state).toMatchObject({ phase: "short", status: "running", endsAt: T0 + 35 * MIN });
    const afterBreak = tick(step.state, auto, T0 + 36 * MIN).state;
    expect(afterBreak).toMatchObject({ phase: "focus", status: "idle" });
  });

  it("links the session to the task and its workspace", () => {
    const task = { workspace: "w2", id: "tasks/essay", title: "Essay" };
    const st = start({ ...initialState(S), task }, T0);
    expect(tick(st, S, T0 + 25 * MIN).logged).toMatchObject({ workspace: "w2", task: "tasks/essay" });
  });

  it("stopping logs the elapsed whole minutes as not completed, and ignores under a minute", () => {
    const running = start(initialState(S), T0);
    const partial = stop(running, S, T0 + 12 * MIN + 30_000);
    expect(partial.logged).toMatchObject({ minutes: 12, completed: false, start: T0 });
    expect(partial.state).toMatchObject({ phase: "focus", status: "idle", remainingMs: 25 * MIN });
    expect(stop(running, S, T0 + 40_000).logged).toBeNull();
  });

  it("counts paused time as not elapsed when stopping", () => {
    const paused = pause(start(initialState(S), T0), T0 + 5 * MIN);
    expect(stop(paused, S, T0 + 90 * MIN).logged?.minutes).toBe(5);
  });

  it("skipping a break returns to focus without logging; skipping focus does not count a cycle", () => {
    const brk = { ...initialState(S), phase: "short" as const, remainingMs: 5 * MIN };
    expect(skip(start(brk, T0), S, T0 + MIN)).toMatchObject({ logged: null, state: { phase: "focus" } });
    const f = skip(start(initialState(S), T0), S, T0 + 3 * MIN);
    expect(f.state).toMatchObject({ phase: "short", cycle: 0 });
    expect(f.logged).toMatchObject({ minutes: 3, completed: false });
    expect(f.finished).toBeNull();
  });
});

describe("pomodoro persistence", () => {
  beforeEach(() => localStorage.clear());
  afterEach(() => vi.restoreAllMocks());

  it("survives a reload while running and finishes an overdue phase on the next tick", () => {
    const running = start({ ...initialState(S), task: { workspace: "w1", id: "t", title: "T" } }, T0);
    saveState(running);
    const reloaded = loadState(S);
    expect(reloaded).toEqual(running);
    const step = tick(reloaded, S, T0 + 3 * 60 * MIN);
    expect(step.logged).toMatchObject({ end: T0 + 25 * MIN, completed: true });
  });

  it("restores a paused timer with its remaining time", () => {
    const paused = pause(start(initialState(S), T0), T0 + 7 * MIN);
    saveState(paused);
    expect(loadState(S)).toMatchObject({ status: "paused", remainingMs: 18 * MIN });
  });

  it("round-trips and clamps settings", () => {
    saveSettings({ ...DEFAULT_SETTINGS, focus: 45, sound: false });
    expect(loadSettings()).toMatchObject({ focus: 45, sound: false });
    localStorage.setItem("researchos.focus.settings", JSON.stringify({ focus: 9999, short: -3, longEvery: "x" }));
    expect(loadSettings()).toMatchObject({ focus: 25, short: 5, longEvery: 4 });
  });

  it("falls back to defaults on corrupt data and never throws without storage", () => {
    localStorage.setItem("researchos.focus.state", "{not json");
    expect(loadState(S)).toEqual(initialState(S));
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => { throw new Error("denied"); });
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("denied"); });
    expect(loadState(S)).toEqual(initialState(S));
    expect(() => saveState(initialState(S))).not.toThrow();
    expect(() => saveSettings(S)).not.toThrow();
  });
});

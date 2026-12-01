import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const ipc = vi.hoisted(() => ({ plannerFocusLog: vi.fn(), plannerFocusStats: vi.fn() }));
vi.mock("../ipc/planner", () => ipc);
vi.mock("../ipc/workspace", () => ({ workspaceList: vi.fn(), workspaceCurrent: vi.fn(), workspaceEvents: vi.fn(), indexStatus: vi.fn(), workspaceCreate: vi.fn(), workspaceOpen: vi.fn(), workspaceForget: vi.fn(), pickFolder: vi.fn(), commandsRegister: vi.fn(), appReady: vi.fn() }));

import { DEFAULT_SETTINGS, initialState } from "../lib/planner/pomodoro";
import { useFocus } from "./focus";
import { useToasts } from "./toast";
import { useWorkspace } from "./workspace";

const stats = { todayMin: 25, weekMin: 25, streakDays: 1, totalMin: 25, sessions: 1, last7: [] };

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(1_700_000_000_000);
  localStorage.clear();
  ipc.plannerFocusLog.mockReset().mockResolvedValue(stats);
  useToasts.setState({ toasts: [] });
  useWorkspace.setState({ current: { id: "w1" } as never });
  useFocus.setState({ settings: { ...DEFAULT_SETTINGS, autoStartBreaks: false, sound: false }, state: initialState(DEFAULT_SETTINGS), stats: null });
});
afterEach(() => vi.useRealTimers());

describe("focus store", () => {
  it("logs a completed session to Rust once and persists the new phase", async () => {
    useFocus.getState().start();
    useFocus.getState().tick(Date.now() + 25 * 60_000);
    useFocus.getState().tick(Date.now() + 25 * 60_000 + 500);
    expect(ipc.plannerFocusLog).toHaveBeenCalledTimes(1);
    expect(ipc.plannerFocusLog).toHaveBeenCalledWith({ workspace: "w1", start: 1_700_000_000_000, end: 1_700_000_000_000 + 25 * 60_000, minutes: 25, completed: true, task: null });
    await vi.waitFor(() => expect(useFocus.getState().stats).toEqual(stats));
    expect(useFocus.getState().state).toMatchObject({ phase: "short", status: "idle" });
    expect(JSON.parse(localStorage.getItem("researchos.focus.state") ?? "{}")).toMatchObject({ phase: "short" });
    expect(useToasts.getState().toasts).toHaveLength(1);
  });

  it("stopping early logs the minutes done, a changed preset applies while idle", () => {
    useFocus.getState().setSettings({ focus: 45 });
    expect(useFocus.getState().state.remainingMs).toBe(45 * 60_000);
    useFocus.getState().start();
    vi.setSystemTime(Date.now() + 10 * 60_000);
    useFocus.getState().stop();
    expect(ipc.plannerFocusLog).toHaveBeenCalledWith(expect.objectContaining({ minutes: 10, completed: false }));
    expect(useFocus.getState().state.status).toBe("idle");
  });
});

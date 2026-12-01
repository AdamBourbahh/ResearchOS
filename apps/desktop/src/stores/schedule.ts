import { create } from "zustand";
import type { BlockOccurrence } from "../bindings/BlockOccurrence";
import type { ScheduleBlock } from "../bindings/ScheduleBlock";
import { toIpcError } from "../ipc/core";
import { plannerBlockDelete, plannerBlockUpsert, plannerWeek } from "../ipc/planner";
import { addDays, mondayOf, ymd } from "../lib/planner/dates";
import { patchOccurrences } from "../lib/planner/scheduleMath";
import { notify, reportError } from "./toast";

interface ScheduleState {
  weekStart: string;
  occurrences: BlockOccurrence[];
  loading: boolean;
  load: () => Promise<void>;
  shiftWeek: (weeks: number) => void;
  goToday: () => void;
  /**
   * Apply `next` at once, send it to Rust, and restore the previous week when Rust refuses
   * (an overlap is a `conflict`). Resolves true when saved.
   */
  edit: (workspace: string, next: ScheduleBlock) => Promise<boolean>;
  remove: (workspace: string, id: string) => Promise<boolean>;
}

let seq = 0;

export const useSchedule = create<ScheduleState>((set, get) => ({
  weekStart: mondayOf(ymd(new Date())),
  occurrences: [],
  loading: false,
  load: async () => {
    const mine = ++seq;
    set({ loading: true });
    try {
      const occurrences = await plannerWeek(get().weekStart);
      if (mine === seq) set({ occurrences, loading: false });
    } catch (e) {
      if (mine !== seq) return;
      set({ loading: false });
      reportError(toIpcError(e));
    }
  },
  shiftWeek: (weeks) => {
    set({ weekStart: addDays(get().weekStart, weeks * 7) });
    void get().load();
  },
  goToday: () => {
    set({ weekStart: mondayOf(ymd(new Date())) });
    void get().load();
  },
  edit: async (workspace, next) => {
    const before = get().occurrences;
    const isNew = next.id === "";
    if (!isNew) set({ occurrences: patchOccurrences(before, workspace, next, get().weekStart, addDays) });
    try {
      await plannerBlockUpsert(workspace, next);
    } catch (e) {
      const err = toIpcError(e);
      if (!isNew) set({ occurrences: before });
      if (err.code === "conflict") notify(`Not saved: ${err.message || "the block overlaps another one"}`);
      else reportError(err);
      return false;
    }
    await get().load();
    return true;
  },
  remove: async (workspace, id) => {
    try {
      await plannerBlockDelete(workspace, id);
    } catch (e) {
      reportError(toIpcError(e));
      return false;
    }
    await get().load();
    return true;
  },
}));

import { create } from "zustand";
import type { Grade } from "../bindings/Grade";
import type { GradeSummary } from "../bindings/GradeSummary";
import { toIpcError } from "../ipc/core";
import { plannerGradeDelete, plannerGradeSummaries, plannerGradeUpsert, plannerGrades } from "../ipc/planner";
import { DEFAULT_TARGETS } from "../lib/planner/gradeFormat";
import { reportError } from "./toast";

interface GradesState {
  grades: Grade[];
  summaries: GradeSummary[];
  /** Extra target next to 5 / 7 / 9. */
  custom: number | null;
  selected: string | null;
  loading: boolean;
  select: (subject: string | null) => void;
  setCustom: (target: number | null) => void;
  load: () => Promise<void>;
  save: (grade: Grade) => Promise<boolean>;
  remove: (id: string) => Promise<boolean>;
}

let seq = 0;
export const targetsOf = (custom: number | null): number[] => (custom === null || DEFAULT_TARGETS.some((t) => t === custom) ? [...DEFAULT_TARGETS] : [...DEFAULT_TARGETS, custom]);

export const useGrades = create<GradesState>((set, get) => ({
  grades: [],
  summaries: [],
  custom: null,
  selected: null,
  loading: false,
  select: (selected) => set({ selected }),
  setCustom: (custom) => {
    set({ custom });
    void get().load();
  },
  load: async () => {
    const mine = ++seq;
    set({ loading: true });
    try {
      const [grades, summaries] = await Promise.all([plannerGrades(null), plannerGradeSummaries(null, targetsOf(get().custom))]);
      if (mine === seq) set({ grades, summaries, loading: false });
    } catch (e) {
      if (mine !== seq) return;
      set({ loading: false });
      reportError(toIpcError(e));
    }
  },
  save: async (grade) => {
    try {
      await plannerGradeUpsert(null, grade);
    } catch (e) {
      reportError(toIpcError(e));
      return false;
    }
    await get().load();
    return true;
  },
  remove: async (id) => {
    try {
      await plannerGradeDelete(null, id);
    } catch (e) {
      reportError(toIpcError(e));
      return false;
    }
    await get().load();
    return true;
  },
}));

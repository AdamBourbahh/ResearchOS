import { create } from "zustand";
import type { Subject } from "../bindings/Subject";
import { toIpcError } from "../ipc/core";
import { plannerSubjects, plannerSubjectsSave } from "../ipc/planner";
import { reportError } from "./toast";

interface SubjectsState {
  subjects: Subject[];
  loaded: boolean;
  load: () => Promise<void>;
  save: (subjects: Subject[]) => Promise<boolean>;
  reset: () => void;
}

let seq = 0;

/** Subjects of the active workspace (names + colours); shared by Tasks, Schedule and Grades. */
export const useSubjects = create<SubjectsState>((set) => ({
  subjects: [],
  loaded: false,
  load: async () => {
    const mine = ++seq;
    try {
      const subjects = await plannerSubjects(null);
      if (mine === seq) set({ subjects, loaded: true });
    } catch (e) {
      if (mine === seq) reportError(toIpcError(e));
    }
  },
  save: async (next) => {
    const mine = ++seq;
    try {
      const subjects = await plannerSubjectsSave(null, next);
      if (mine === seq) set({ subjects, loaded: true });
      return true;
    } catch (e) {
      reportError(toIpcError(e));
      return false;
    }
  },
  reset: () => {
    seq++;
    set({ subjects: [], loaded: false });
  },
}));

import { create } from "zustand";
import type { Subject } from "../bindings/Subject";
import type { SubjectCatalog } from "../bindings/SubjectCatalog";
import type { SubjectGroup } from "../bindings/SubjectGroup";
import { toIpcError } from "../ipc/core";
import { plannerCatalog, plannerCatalogSave, plannerSubjectsSave } from "../ipc/planner";
import { reportError } from "./toast";
import { useWorkspace } from "./workspace";

interface SubjectsState {
  subjects: Subject[];
  groups: SubjectGroup[];
  loaded: boolean;
  load: () => Promise<void>;
  save: (subjects: Subject[]) => Promise<boolean>;
  /** Replace subjects and groups together; the view updates at once and rolls back on error. */
  saveCatalog: (catalog: SubjectCatalog) => Promise<boolean>;
  reset: () => void;
}

let seq = 0;

/**
 * Every subject with its groups (names + colours). The same in every workspace: the shared
 * planner in the library. Used by Tasks, Schedule, Grades and the Subjects pane.
 */
export const useSubjects = create<SubjectsState>((set, get) => ({
  subjects: [],
  groups: [],
  loaded: false,
  load: async () => {
    const mine = ++seq;
    try {
      const { subjects, groups } = await plannerCatalog();
      if (mine === seq) set({ subjects, groups, loaded: true });
    } catch (e) {
      if (mine === seq) reportError(toIpcError(e));
    }
  },
  save: async (next) => {
    const mine = ++seq;
    try {
      const subjects = await plannerSubjectsSave(null, next);
      if (mine === seq) set({ subjects, loaded: true });
      void get().load();
      return true;
    } catch (e) {
      reportError(toIpcError(e));
      return false;
    }
  },
  saveCatalog: async (catalog) => {
    const mine = ++seq;
    const before = { subjects: get().subjects, groups: get().groups };
    set({ subjects: catalog.subjects, groups: catalog.groups, loaded: true });
    try {
      const saved = await plannerCatalogSave(catalog);
      if (mine === seq) set({ subjects: saved.subjects, groups: saved.groups });
      // Saving can create, rename or unlink subject workspaces.
      void useWorkspace.getState().refreshRecents();
      return true;
    } catch (e) {
      if (mine === seq) set(before);
      reportError(toIpcError(e));
      return false;
    }
  },
  reset: () => {
    seq++;
    set({ subjects: [], groups: [], loaded: false });
  },
}));

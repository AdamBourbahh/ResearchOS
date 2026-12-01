import { create } from "zustand";
import type { TaskBucket } from "../bindings/TaskBucket";
import type { TaskQuery } from "../bindings/TaskQuery";
import { toIpcError } from "../ipc/core";
import { plannerTasks } from "../ipc/planner";
import { reportError } from "./toast";

export interface TaskFilters { search: string; subject: string | null; includeDone: boolean; includeDiscarded: boolean }

interface TasksState extends TaskFilters {
  buckets: TaskBucket[];
  loading: boolean;
  /** Task opened in the edit drawer (from Today or a list click). */
  editing: { workspace: string; id: string } | null;
  /** The drawer is creating a new task. */
  creating: boolean;
  newTask: () => void;
  focusTask: (workspace: string, id: string) => void;
  closeEditor: () => void;
  setFilters: (patch: Partial<TaskFilters>) => void;
  load: () => Promise<void>;
}

let seq = 0;
let timer: ReturnType<typeof setTimeout> | undefined;
export const SEARCH_DEBOUNCE_MS = 150;

export const queryOf = (f: TaskFilters): TaskQuery => ({
  workspaces: [], includeDone: f.includeDone, includeDiscarded: f.includeDiscarded, search: f.search.trim() || null, subject: f.subject,
});

export const useTasks = create<TasksState>((set, get) => ({
  buckets: [],
  loading: false,
  editing: null,
  creating: false,
  newTask: () => set({ editing: null, creating: true }),
  focusTask: (workspace, id) => set({ editing: { workspace, id }, creating: false }),
  closeEditor: () => set({ editing: null, creating: false }),
  search: "",
  subject: null,
  includeDone: false,
  includeDiscarded: false,
  setFilters: (patch) => {
    set(patch);
    clearTimeout(timer);
    timer = setTimeout(() => void get().load(), "search" in patch ? SEARCH_DEBOUNCE_MS : 0);
  },
  load: async () => {
    const mine = ++seq;
    set({ loading: true });
    try {
      const buckets = await plannerTasks(queryOf(get()));
      if (mine === seq) set({ buckets, loading: false });
    } catch (e) {
      if (mine !== seq) return;
      set({ loading: false });
      reportError(toIpcError(e));
    }
  },
}));

import { create } from "zustand";
import type { TodayView } from "../bindings/TodayView";
import { toIpcError } from "../ipc/core";
import { plannerToday } from "../ipc/planner";
import { reportError } from "./toast";

interface TodayState {
  view: TodayView | null;
  loading: boolean;
  /** Last failed load, shown inline instead of an endless spinner. */
  error: string | null;
  load: () => Promise<void>;
  /** Hide a task right after completing it; the reload that follows is authoritative. */
  hideTask: (workspace: string, id: string) => void;
}

let seq = 0;

export const useToday = create<TodayState>((set, get) => ({
  view: null,
  loading: false,
  error: null,
  load: async () => {
    const mine = ++seq;
    set({ loading: get().view === null });
    try {
      const view = await plannerToday();
      if (mine === seq) set({ view, loading: false, error: null });
    } catch (e) {
      if (mine !== seq) return;
      const err = toIpcError(e);
      set({ loading: false, error: err.message });
      reportError(err);
    }
  },
  hideTask: (workspace, id) => {
    const view = get().view;
    if (!view) return;
    set({
      view: { ...view, tasks: view.tasks.map((b) => ({ ...b, tasks: b.tasks.filter((t) => !(t.workspace === workspace && t.id === id)) })).filter((b) => b.tasks.length > 0) },
    });
  },
}));

import { create } from "zustand";
import type { FocusStats } from "../bindings/FocusStats";
import { toIpcError } from "../ipc/core";
import { plannerFocusLog, plannerFocusStats } from "../ipc/planner";
import { beep } from "../lib/planner/beep";
import * as pomo from "../lib/planner/pomodoro";
import { emitPlannerChange } from "../lib/planner/sync";
import { notify, reportError } from "./toast";
import { useWorkspace } from "./workspace";

interface FocusState {
  state: pomo.PomodoroState;
  settings: pomo.PomodoroSettings;
  stats: FocusStats | null;
  loadStats: () => Promise<void>;
  start: () => void;
  pause: () => void;
  stop: () => void;
  skip: () => void;
  tick: (now?: number) => void;
  setSettings: (patch: Partial<pomo.PomodoroSettings>) => void;
  setTask: (task: pomo.LinkedTask | null) => void;
}

const settings0 = pomo.loadSettings();

export const useFocus = create<FocusState>((set, get) => {
  const commit = (state: pomo.PomodoroState) => {
    pomo.saveState(state);
    set({ state });
  };

  /** Apply a state-machine step: persist, log the finished session in Rust, chime. */
  const apply = (step: pomo.Step) => {
    commit(step.state);
    if (step.finished) {
      if (get().settings.sound) beep();
      notify(step.finished === "focus" ? "Focus session complete. Time for a break." : "Break over. Ready for the next focus session.");
    }
    const s = step.logged;
    if (!s) return;
    const workspace = s.workspace ?? useWorkspace.getState().current?.id;
    if (!workspace) return;
    plannerFocusLog({ workspace, start: s.start, end: s.end, minutes: s.minutes, completed: s.completed, task: s.task }).then(
      (stats) => {
        set({ stats });
        emitPlannerChange();
      },
      (e) => reportError(toIpcError(e)),
    );
  };

  return {
    state: pomo.loadState(settings0),
    settings: settings0,
    stats: null,
    loadStats: async () => {
      try {
        set({ stats: await plannerFocusStats() });
      } catch (e) {
        reportError(toIpcError(e));
      }
    },
    start: () => commit(pomo.start(get().state, Date.now())),
    pause: () => commit(pomo.pause(get().state, Date.now())),
    stop: () => apply(pomo.stop(get().state, get().settings, Date.now())),
    skip: () => apply(pomo.skip(get().state, get().settings, Date.now())),
    tick: (now = Date.now()) => {
      const step = pomo.tick(get().state, get().settings, now);
      if (step.state !== get().state) apply(step);
    },
    setSettings: (patch) => {
      const settings = { ...get().settings, ...patch };
      pomo.saveSettings(settings);
      set({ settings });
      commit(pomo.withFocusMinutes(get().state, settings));
    },
    setTask: (task) => commit({ ...get().state, task }),
  };
});

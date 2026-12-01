import { create } from "zustand";
import { usePanes } from "./panes";
import { useWorkspace } from "./workspace";

/** `workspace`: pick or create one. `import`: a workspace exists, offer the Locked-In import before Today. */
export type OnboardingPhase = "off" | "workspace" | "import";

const SKIPPED_KEY = "researchos.onboarding.skipped";

export interface OnboardingFacts {
  booted: boolean;
  /** A workspace is open right now. */
  hasCurrent: boolean;
  /** Registered workspaces, the Inbox excluded. */
  workspaceCount: number;
  skipped: boolean;
}

/** First run only: nothing is open, nothing is registered, and the user has not dismissed it. */
export const shouldOnboard = (f: OnboardingFacts): boolean => f.booted && !f.hasCurrent && f.workspaceCount === 0 && !f.skipped;

const readSkipped = (): boolean => {
  try {
    return localStorage.getItem(SKIPPED_KEY) === "1";
  } catch {
    return false;
  }
};

interface OnboardingState {
  phase: OnboardingPhase;
  /** Decide once the workspace store has booted. */
  evaluate: () => void;
  /** A workspace was created or opened from the first step. */
  workspaceReady: () => void;
  /** Leave onboarding and land on Today (when a workspace is open). */
  finish: () => void;
  /** Dismiss it for good; the regular Welcome screen takes over. */
  skip: () => void;
}

export const useOnboarding = create<OnboardingState>((set, get) => ({
  phase: "off",
  evaluate: () => {
    if (get().phase !== "off") return;
    const ws = useWorkspace.getState();
    if (shouldOnboard({ booted: ws.booted, hasCurrent: ws.current !== null, workspaceCount: ws.recents.length, skipped: readSkipped() })) set({ phase: "workspace" });
  },
  workspaceReady: () => {
    if (get().phase === "workspace") set({ phase: "import" });
  },
  finish: () => {
    set({ phase: "off" });
    if (useWorkspace.getState().current) usePanes.getState().showPlanner("today");
  },
  skip: () => {
    try {
      localStorage.setItem(SKIPPED_KEY, "1");
    } catch { /* it simply shows again next launch */ }
    if (useWorkspace.getState().current) get().finish();
    else set({ phase: "off" });
  },
}));

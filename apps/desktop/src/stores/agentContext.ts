import { create } from "zustand";
import type { ContextChip } from "../bindings/ContextChip";
import type { ContextEstimate } from "../bindings/ContextEstimate";
import { agentEstimate } from "../ipc/agents";
import { addChip, mergeEstimates, removeChip } from "../lib/chips";
import { leaves } from "../lib/paneTree";
import { usePanes } from "./panes";
import { notify, reportError } from "./toast";

export const ESTIMATE_DEBOUNCE_MS = 150;

/** Only the latest estimate request may write; older responses are dropped. */
let seq = 0;
let timer: ReturnType<typeof setTimeout> | undefined;

interface AgentContextState {
  chips: ContextChip[];
  estimate: Pick<ContextEstimate, "inputTokens" | "costMicroUsd" | "method"> | null;
  estimating: boolean;
  pin: (chip: ContextChip) => void;
  unpin: (index: number) => void;
  clear: () => void;
  /** Debounced pre-send estimate for the draft and the pinned chips. */
  scheduleEstimate: (sessionId: string | null, draft: string) => void;
  estimateNow: (sessionId: string | null, draft: string) => Promise<void>;
}

export const useAgentContext = create<AgentContextState>((set, get) => ({
  chips: [],
  estimate: null,
  estimating: false,
  pin: (chip) => {
    const before = get().chips;
    const next = addChip(before, chip);
    if (next === before) {
      notify(`Already pinned: ${chip.label}`);
      return;
    }
    set({ chips: next });
    const panes = usePanes.getState();
    const inChat = leaves(panes.root).some((l) => l.content?.kind === "agent" && l.content.tab === "chat");
    notify(
      `Pinned to agent context: ${chip.label}`,
      inChat ? undefined : { label: "Open agent", run: () => usePanes.getState().showAgent("chat") },
    );
  },
  unpin: (index) => set((s) => ({ chips: removeChip(s.chips, index) })),
  clear: () => set({ chips: [] }),
  scheduleEstimate: (sessionId, draft) => {
    clearTimeout(timer);
    timer = setTimeout(() => void get().estimateNow(sessionId, draft), ESTIMATE_DEBOUNCE_MS);
  },
  estimateNow: async (sessionId, draft) => {
    const mine = ++seq;
    if (!sessionId) {
      set({ estimate: null, estimating: false });
      return;
    }
    set({ estimating: true });
    try {
      const est = await agentEstimate(sessionId, get().chips, draft);
      if (mine !== seq) return;
      set((s) => ({
        chips: mergeEstimates(s.chips, est.chips),
        estimate: { inputTokens: est.inputTokens, costMicroUsd: est.costMicroUsd, method: est.method },
        estimating: false,
      }));
    } catch (e) {
      if (mine !== seq) return;
      set({ estimating: false });
      reportError(e);
    }
  },
}));

export function cancelEstimateTimer(): void {
  clearTimeout(timer);
}

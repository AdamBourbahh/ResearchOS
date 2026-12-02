import { create } from "zustand";
import type { ContextChip } from "../bindings/ContextChip";
import { addChip, removeChip } from "../lib/chips";
import { notify } from "./toast";
import { useUi } from "./ui";

interface AgentContextState {
  chips: ContextChip[];
  pin: (chip: ContextChip) => void;
  unpin: (index: number) => void;
  clear: () => void;
}

/** Material pinned for the Workspace Assistant (Verifier and Editor modes send it along). */
export const useAgentContext = create<AgentContextState>((set, get) => ({
  chips: [],
  pin: (chip) => {
    const before = get().chips;
    const next = addChip(before, chip);
    if (next === before) {
      notify(`Already pinned: ${chip.label}`);
      return;
    }
    set({ chips: next });
    const open = useUi.getState().assistantOpen;
    notify(`Pinned to the assistant: ${chip.label}`, open ? undefined : { label: "Open assistant", run: () => useUi.getState().setAssistantOpen(true) });
  },
  unpin: (index) => set((s) => ({ chips: removeChip(s.chips, index) })),
  clear: () => set({ chips: [] }),
}));

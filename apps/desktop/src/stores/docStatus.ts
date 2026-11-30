import { create } from "zustand";
import type { SaveStatus } from "../lib/noteSession";

/** Save status per pane (leaf id), shown in the pane header. */
interface DocStatusState {
  byLeaf: Record<string, SaveStatus>;
  set: (leafId: string, status: SaveStatus) => void;
  clear: (leafId: string) => void;
}

export const useDocStatus = create<DocStatusState>((set) => ({
  byLeaf: {},
  set: (leafId, status) => set((s) => (s.byLeaf[leafId] === status ? s : { byLeaf: { ...s.byLeaf, [leafId]: status } })),
  clear: (leafId) =>
    set((s) => {
      const { [leafId]: _drop, ...rest } = s.byLeaf;
      return { byLeaf: rest };
    }),
}));

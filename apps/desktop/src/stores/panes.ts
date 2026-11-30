import { create } from "zustand";
import type { NoteContent } from "../bindings/NoteContent";
import { noteRead } from "../ipc/notes";
import {
  closePane, focusNext, focusPane, initialPaneState, leaves, openNoteInFocused, splitFocused,
  type PaneState, type SplitDir,
} from "../lib/paneTree";
import { reportError } from "./toast";
import { toIpcError } from "../ipc/core";

interface PanesState extends PaneState {
  contents: Record<string, NoteContent>;
  /** noteId -> error message for notes that failed to load. */
  failed: Record<string, string>;
  split: (dir: SplitDir) => void;
  close: (id?: string) => void;
  focus: (id: string) => void;
  focusNext: () => void;
  openNote: (noteId: string) => Promise<void>;
  load: (noteId: string) => Promise<void>;
  /** Re-read open notes whose path is in `paths` (all open notes when null). */
  reloadPaths: (paths: readonly string[] | null) => Promise<void>;
  reset: () => void;
}

export const usePanes = create<PanesState>((set, get) => ({
  ...initialPaneState(),
  contents: {},
  failed: {},
  split: (dir) => set((s) => splitFocused(s, dir)),
  close: (id) => set((s) => closePane(s, id ?? s.focusedId)),
  focus: (id) => set((s) => focusPane(s, id)),
  focusNext: () => set((s) => focusNext(s)),
  openNote: async (noteId) => {
    set((s) => openNoteInFocused(s, noteId));
    await get().load(noteId);
  },
  load: async (noteId) => {
    if (get().contents[noteId]) return;
    try {
      const c = await noteRead(noteId);
      set((s) => ({ contents: { ...s.contents, [noteId]: c }, failed: omit(s.failed, noteId) }));
    } catch (e) {
      set((s) => ({ failed: { ...s.failed, [noteId]: toIpcError(e).message } }));
      reportError(e);
    }
  },
  reloadPaths: async (paths) => {
    const set_ = paths ? new Set(paths) : null;
    const open = new Set(leaves(get().root).flatMap((l) => (l.noteId ? [l.noteId] : [])));
    const stale = [...open].filter((id) => {
      const c = get().contents[id];
      return !c || !set_ || set_.has(c.path);
    });
    await Promise.all(
      stale.map(async (id) => {
        try {
          const c = await noteRead(id);
          set((s) => ({ contents: { ...s.contents, [id]: c }, failed: omit(s.failed, id) }));
        } catch (e) {
          set((s) => ({ contents: omit(s.contents, id), failed: { ...s.failed, [id]: toIpcError(e).message } }));
        }
      }),
    );
  },
  reset: () => set({ ...initialPaneState(), contents: {}, failed: {} }),
}));

function omit<T>(rec: Record<string, T>, key: string): Record<string, T> {
  const { [key]: _drop, ...rest } = rec;
  return rest;
}
import { create } from "zustand";
import type { GraphScope } from "../bindings/GraphScope";
import type { NoteContent } from "../bindings/NoteContent";
import { noteRead } from "../ipc/notes";
import {
  closePane, focusNext, focusPane, initialPaneState, openAgent, openCli, openGraph, openLab, openLiterature, openNoteBeside, openNoteInFocused, setGraphScope, type AgentTab, type LiteratureView,
  splitFocused, type PaneState, type SplitDir,
} from "../lib/paneTree";
import { reportError } from "./toast";
import { toIpcError } from "../ipc/core";

/** One-shot instruction for the editor of `noteId` (consumed by the focused pane showing it). */
export interface Reveal {
  noteId: string;
  /** 1-based line to scroll to, or "end" to put the cursor at the end of the document. */
  at: number | "end";
  nonce: number;
}

interface PanesState extends PaneState {
  contents: Record<string, NoteContent>;
  /** noteId -> error message for notes that failed to load. */
  failed: Record<string, string>;
  reveal: Reveal | null;
  split: (dir: SplitDir) => void;
  close: (id?: string) => void;
  focus: (id: string) => void;
  focusNext: () => void;
  openNote: (noteId: string, at?: Reveal["at"]) => Promise<void>;
  /** Open a note we already hold (just created) without another read. */
  openLoaded: (content: NoteContent, at?: Reveal["at"]) => void;
  /** Open a note beside a pane that must stay (graph click). */
  openNoteBeside: (noteId: string, fromLeafId: string) => Promise<void>;
  load: (noteId: string) => Promise<void>;
  /** Editor-driven refresh of the cached content (after a save or an external reload). */
  setContent: (content: NoteContent) => void;
  clearReveal: (nonce: number) => void;
  showGraph: (scope: GraphScope) => void;
  showLab: (tab: "runs" | "hypotheses", selected?: string) => void;
  showLiterature: (view: LiteratureView) => void;
  showAgent: (tab: AgentTab) => void;
  showCli: (templateId: string | null) => void;
  setGraphScope: (leafId: string, scope: GraphScope) => void;
  reset: () => void;
}

let revealNonce = 0;
const reveal = (noteId: string, at: Reveal["at"] | undefined): Reveal | null => (at === undefined ? null : { noteId, at, nonce: ++revealNonce });

export const usePanes = create<PanesState>((set, get) => ({
  ...initialPaneState(),
  contents: {},
  failed: {},
  reveal: null,
  split: (dir) => set((s) => splitFocused(s, dir)),
  close: (id) => set((s) => closePane(s, id ?? s.focusedId)),
  focus: (id) => set((s) => focusPane(s, id)),
  focusNext: () => set((s) => focusNext(s)),
  openNote: async (noteId, at) => {
    set((s) => ({ ...openNoteInFocused(s, noteId), reveal: reveal(noteId, at) }));
    await get().load(noteId);
  },
  openLoaded: (content, at) =>
    set((s) => ({
      ...openNoteInFocused(s, content.id),
      contents: { ...s.contents, [content.id]: content },
      failed: omit(s.failed, content.id),
      reveal: reveal(content.id, at),
    })),
  openNoteBeside: async (noteId, fromLeafId) => {
    set((s) => openNoteBeside(s, noteId, fromLeafId));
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
  setContent: (content) => set((s) => ({ contents: { ...s.contents, [content.id]: content } })),
  clearReveal: (nonce) => set((s) => (s.reveal?.nonce === nonce ? { reveal: null } : s)),
  showGraph: (scope) => set((s) => openGraph(s, scope)),
  showLab: (tab, selected) => set((s) => openLab(s,tab,selected)),
  showLiterature: (view) => set((s) => openLiterature(s, view)),
  showAgent: (tab) => set((s) => openAgent(s, tab)),
  showCli: (templateId) => set((s) => openCli(s, templateId)),
  setGraphScope: (leafId, scope) => set((s) => setGraphScope(s, leafId, scope)),
  reset: () => set({ ...initialPaneState(), contents: {}, failed: {}, reveal: null }),
}));

function omit<T>(rec: Record<string, T>, key: string): Record<string, T> {
  const { [key]: _drop, ...rest } = rec;
  return rest;
}

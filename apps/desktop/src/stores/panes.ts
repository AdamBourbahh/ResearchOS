import { create } from "zustand";
import type { FileKind } from "../bindings/FileKind";
import type { GraphScope } from "../bindings/GraphScope";
import type { NoteContent } from "../bindings/NoteContent";
import { noteRead } from "../ipc/notes";
import {
  closePane, focusNext, focusPane, goBack, initialPaneState, openAgent, openCli, openFile, openGraph, openLab, openLiterature, openNoteBeside, openNoteInFocused, setGraphScope, type AgentTab, type LiteratureView,
  leaves, openData, openPlanner, openStudy, remapNotePanes, splitFocused, type DataTab, type PaneState, type PlannerKind, type SplitDir, type StudyTab,
} from "../lib/paneTree";
import { reportError } from "./toast";
import { toIpcError } from "../ipc/core";

/** One-shot instruction for the editor of `noteId` (consumed by the focused pane showing it). */
export interface Reveal {
  noteId: string;
  /** 1-based line, document end, or a Markdown section in the editor's live text. */
  at: number | "end" | { section: string };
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
  /** Return a pane (default: the focused one) to what it showed before. */
  back: (id?: string) => void;
  openNote: (noteId: string, at?: Reveal["at"]) => Promise<void>;
  /** Open a note we already hold (just created) without another read. */
  openLoaded: (content: NoteContent, at?: Reveal["at"]) => void;
  /** Open a note beside a pane that must stay (graph click). */
  openNoteBeside: (noteId: string, fromLeafId: string, at?: Reveal["at"]) => Promise<void>;
  load: (noteId: string) => Promise<void>;
  /** Editor-driven refresh of the cached content (after a save or an external reload). */
  setContent: (content: NoteContent) => void;
  clearReveal: (nonce: number) => void;
  showGraph: (scope: GraphScope) => void;
  showLab: (tab: "runs" | "hypotheses", selected?: string) => void;
  showLiterature: (view: LiteratureView) => void;
  showAgent: (tab: AgentTab) => void;
  showStudy: (tab: StudyTab) => void;
  showData: (tab: DataTab) => void;
  showCli: (templateId: string | null) => void;
  /** `page`: open a PDF at this 1-based page. */
  showFile: (path: string, fileKind: FileKind, page?: number) => void;
  showPlanner: (kind: PlannerKind) => void;
  setGraphScope: (leafId: string, scope: GraphScope) => void;
  remapNotePaths: (from: string, to: string | null, directory: boolean) => Promise<void>;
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
  back: (id) => {
    set((s) => goBack(s, id ?? s.focusedId));
    const s = get();
    const leaf = leaves(s.root).find((l) => l.id === s.focusedId);
    if (leaf?.content?.kind === "note" && !s.contents[leaf.content.id]) void s.load(leaf.content.id);
  },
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
  openNoteBeside: async (noteId, fromLeafId, at) => {
    set((s) => ({ ...openNoteBeside(s, noteId, fromLeafId), reveal: reveal(noteId, at) }));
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
  showStudy: (tab) => set((s) => openStudy(s, tab)),
  showData: (tab) => set((s) => openData(s, tab)),
  showCli: (templateId) => set((s) => openCli(s, templateId)),
  showFile: (path, fileKind, page) => set((s) => openFile(s, path, fileKind, page)),
  showPlanner: (kind) => set((s) => openPlanner(s, kind)),
  setGraphScope: (leafId, scope) => set((s) => setGraphScope(s, leafId, scope)),
  remapNotePaths: async (from, to, directory) => {
    const oldId = directory ? from : from.replace(/\.md$/i, "");
    const newId = to && (directory ? to : to.replace(/\.md$/i, ""));
    const remap = (id: string) =>
      (directory ? id.startsWith(`${oldId}/`) : id === oldId) ? (newId ? newId + id.slice(oldId.length) : null) : id;
    set((s) => {
      const next = remapNotePanes(s, remap);
      const contents = Object.fromEntries(Object.entries(s.contents).filter(([id]) => remap(id) === id));
      const failed = Object.fromEntries(Object.entries(s.failed).filter(([id]) => remap(id) === id));
      const nextReveal = s.reveal && remap(s.reveal.noteId);
      return { ...next, contents, failed, reveal: s.reveal && nextReveal ? { ...s.reveal, noteId: nextReveal } : null };
    });
    const notes = new Set(leaves(get().root).flatMap(({ content }) => content?.kind === "note" ? [content.id] : []));
    await Promise.all([...notes].map((id) => get().load(id)));
  },
  reset: () => set({ ...initialPaneState(), contents: {}, failed: {}, reveal: null }),
}));

function omit<T>(rec: Record<string, T>, key: string): Record<string, T> {
  const { [key]: _drop, ...rest } = rec;
  return rest;
}

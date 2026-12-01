import { create } from "zustand";
import type { FileEntry } from "../bindings/FileEntry";
import type { InboxCapture } from "../bindings/InboxCapture";
import type { InboxItem } from "../bindings/InboxItem";
import { inboxCapture, inboxDiscard, inboxFileTo, inboxList } from "../ipc/files";
import { buildFileTo, rememberFolder, type FileToDraft } from "../lib/inbox/fileTo";
import { moveSelect, clickSelect, contextSelect, EMPTY_SELECTION, edgeSelect, reconcile, selectAll, selectedPaths, toggleCursor, type Modifiers, type Selection } from "../lib/files/selection";
import { normalizeTags } from "../lib/files/tags";
import { useFiles } from "./files";
import { usePanes } from "./panes";
import { notify, reportError } from "./toast";
import { useWorkspace } from "./workspace";

interface InboxState {
  items: InboxItem[];
  loaded: boolean;
  loading: boolean;
  /** OS files are being dragged over the window. */
  dragging: boolean;
  /** Quick-capture dialog (Ctrl+Shift+I). */
  captureOpen: boolean;
  sel: Selection;
  /** Items being filed in the dialog (paths), null = closed. */
  filing: string[] | null;
  /** Tags typed with `t` before filing; merged into the FileTo payload. */
  staged: Record<string, string[]>;
  /** Item whose tag editor is open. */
  tagging: string | null;
  setDragging: (dragging: boolean) => void;
  setCaptureOpen: (open: boolean) => void;
  load: () => Promise<void>;
  /** Add to the Inbox; resolves with the created items (empty on failure). */
  capture: (capture: InboxCapture, opts?: { announce?: boolean }) => Promise<InboxItem[]>;
  discard: (paths: string[]) => Promise<void>;
  fileTo: (paths: string[], draft: Omit<FileToDraft, "name">, names?: Record<string, string>) => Promise<boolean>;
  stageTags: (path: string, tags: string[]) => void;
  setTagging: (path: string | null) => void;
  setFiling: (paths: string[] | null) => void;
  click: (index: number, mod: Modifiers) => void;
  contextClick: (index: number) => void;
  move: (delta: number, extend: boolean) => void;
  edge: (end: boolean, extend: boolean) => void;
  toggleCursor: () => void;
  selectAll: () => void;
}

const paths = (items: InboxItem[]) => items.map((i) => i.path);
const plural = (n: number) => `${n} ${n === 1 ? "item" : "items"}`;

export const useInbox = create<InboxState>((set, get) => ({
  items: [],
  loaded: false,
  loading: false,
  dragging: false,
  captureOpen: false,
  sel: EMPTY_SELECTION,
  filing: null,
  staged: {},
  tagging: null,
  setDragging: (dragging) => set({ dragging }),
  setCaptureOpen: (captureOpen) => set({ captureOpen }),
  load: async () => {
    set({ loading: true });
    try {
      const items = await inboxList();
      set((s) => ({ items, loaded: true, loading: false, sel: reconcile(s.sel, paths(items)) }));
    } catch (e) {
      set({ loading: false });
      reportError(e);
    }
  },
  capture: async (capture, opts) => {
    try {
      const created = await inboxCapture(capture);
      set((s) => {
        const fresh = new Set(paths(created));
        const items = [...created, ...s.items.filter((i) => !fresh.has(i.path))];
        return { items, loaded: true, sel: reconcile({ ...s.sel, anchor: s.sel.anchor + created.length, cursor: s.sel.cursor + created.length }, paths(items)) };
      });
      if (opts?.announce) {
        const message = `Added ${plural(created.length)} to the Inbox`;
        if (useWorkspace.getState().current) notify(message, { label: "Open Inbox", run: () => usePanes.getState().showPlanner("inbox") });
        else notify(message);
      }
      return created;
    } catch (e) {
      reportError(e);
      return [];
    }
  },
  discard: async (targets) => {
    if (!targets.length) return;
    try {
      await inboxDiscard(targets);
      set((s) => {
        const gone = new Set(targets);
        const items = s.items.filter((i) => !gone.has(i.path));
        return { items, sel: reconcile(s.sel, paths(items)) };
      });
      notify(`Moved ${plural(targets.length)} to the Recycle Bin`);
    } catch (e) {
      reportError(e);
    }
  },
  fileTo: async (targets, draft, names = {}) => {
    const done: FileEntry[] = [];
    try {
      for (const path of targets) {
        const item = get().items.find((i) => i.path === path);
        if (!item) continue;
        const staged = get().staged[path] ?? [];
        const entry = await inboxFileTo(buildFileTo(item, { ...draft, tags: [...staged, ...draft.tags], name: names[path] ?? "" }));
        done.push(entry);
        set((s) => {
          const items = s.items.filter((i) => i.path !== path);
          const { [path]: _gone, ...staged } = s.staged;
          return { items, staged, sel: reconcile(s.sel, paths(items)) };
        });
      }
    } catch (e) {
      reportError(e);
    }
    if (!done.length) return false;
    rememberFolder(draft.workspace, draft.folder);
    const first = done[0] as FileEntry;
    const active = useWorkspace.getState().current?.id === draft.workspace;
    const where = draft.folder.trim() ? draft.folder.trim() : "the workspace root";
    notify(
      done.length === 1 ? `Filed ${first.name} in ${where}` : `Filed ${plural(done.length)} in ${where}`,
      active ? { label: "Show", run: () => { usePanes.getState().showPlanner("files"); void useFiles.getState().reveal(first.path); } } : undefined,
    );
    return done.length === targets.length;
  },
  stageTags: (path, tags) => set((s) => ({ staged: { ...s.staged, [path]: normalizeTags(tags) } })),
  setTagging: (tagging) => set({ tagging }),
  setFiling: (filing) => set({ filing }),
  click: (index, mod) => set((s) => ({ sel: clickSelect(s.sel, paths(s.items), index, mod) })),
  contextClick: (index) => set((s) => ({ sel: contextSelect(s.sel, paths(s.items), index) })),
  move: (delta, extend) => set((s) => ({ sel: moveSelect(s.sel, paths(s.items), delta, extend) })),
  edge: (end, extend) => set((s) => ({ sel: edgeSelect(s.sel, paths(s.items), end, extend) })),
  toggleCursor: () => set((s) => ({ sel: toggleCursor(s.sel, paths(s.items)) })),
  selectAll: () => set((s) => ({ sel: selectAll(s.sel, paths(s.items)) })),
}));

/** Selected items in list order, or the focused one when nothing is selected. */
export function actionTargets(): string[] {
  const { items, sel } = useInbox.getState();
  const chosen = selectedPaths(sel, paths(items));
  const focused = items[sel.cursor]?.path;
  return chosen.length ? chosen : focused ? [focused] : [];
}

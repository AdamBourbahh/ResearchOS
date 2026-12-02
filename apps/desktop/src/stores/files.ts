import { create } from "zustand";
import type { DuplicateGroup } from "../bindings/DuplicateGroup";
import type { FileEntry } from "../bindings/FileEntry";
import type { FileKind } from "../bindings/FileKind";
import type { FileListQuery } from "../bindings/FileListQuery";
import type { FileOp } from "../bindings/FileOp";
import type { FileOpResult } from "../bindings/FileOpResult";
import type { TagCount } from "../bindings/TagCount";
import { toIpcError } from "../ipc/core";
import { filesDuplicates, filesList, filesOp, filesTags, filesTagsSet } from "../ipc/files";
import { flushBeforeFileChange } from "../lib/bus";
import { describeOp, inverseOps, opPaths } from "../lib/files/ops";
import { parentOf } from "../lib/files/path";
import {
  clickSelect, contextSelect, EMPTY_SELECTION, edgeSelect, moveSelect, reconcile, selectAll, toggleCursor, type Modifiers, type Selection,
} from "../lib/files/selection";
import { usePanes } from "./panes";
import { notify, reportError } from "./toast";

/** `table` / `board`: the folder's notes by front matter (filterable table, Kanban). */
export type FilesView = "list" | "grid" | "table" | "board";
const VIEWS: readonly FilesView[] = ["list", "grid", "table", "board"];
export type FilesMode = "browse" | "duplicates";

const VIEW_KEY = "researchos.files.view";
const readView = (): FilesView => {
  try {
    const saved = localStorage.getItem(VIEW_KEY);
    return VIEWS.find((v) => v === saved) ?? "list";
  } catch {
    return "list";
  }
};

interface FilesState {
  /** Folder being listed; null = workspace root. */
  folder: string | null;
  entries: FileEntry[];
  loading: boolean;
  busy: boolean;
  view: FilesView;
  kinds: FileKind[];
  tags: string[];
  showHidden: boolean;
  sel: Selection;
  /** Sub-folders per parent ("" = root), loaded on demand for the tree. */
  tree: Record<string, FileEntry[]>;
  expanded: ReadonlySet<string>;
  tagCounts: TagCount[];
  mode: FilesMode;
  duplicates: DuplicateGroup[] | null;
  /** Select this path once the listing contains it (reveal from search / Inbox). */
  pendingSelect: string | null;
  /** CSV the Data pane should open next (set by Files, consumed by the sheet view). */
  sheetRequest: string | null;
  requestSheet: (path: string | null) => void;
  navigate: (folder: string | null) => Promise<void>;
  reveal: (path: string) => Promise<void>;
  refresh: () => Promise<void>;
  setView: (view: FilesView) => void;
  setFilters: (patch: Partial<Pick<FilesState, "kinds" | "tags" | "showHidden">>) => void;
  toggleExpanded: (folder: string) => void;
  click: (index: number, mod: Modifiers) => void;
  contextClick: (index: number) => void;
  move: (delta: number, extend: boolean) => void;
  edge: (end: boolean, extend: boolean) => void;
  toggleCursor: () => void;
  selectAll: () => void;
  selectPaths: (paths: string[]) => void;
  /** Run an operation, then reload; offers Undo when the inverse is known. */
  runOp: (op: FileOp) => Promise<FileOpResult | null>;
  setTags: (path: string, tags: string[]) => Promise<void>;
  loadTags: () => Promise<void>;
  showDuplicates: () => Promise<void>;
  leaveDuplicates: () => void;
  reset: () => void;
}

let listSeq = 0;
let dupSeq = 0;
const queryOf = (s: Pick<FilesState, "folder" | "tags" | "kinds" | "showHidden">): FileListQuery => ({
  folder: s.folder, tags: s.tags, kinds: s.kinds, showHidden: s.showHidden,
});

const INITIAL = {
  folder: null as string | null, entries: [] as FileEntry[], loading: false, busy: false, kinds: [] as FileKind[], tags: [] as string[], showHidden: false,
  sel: EMPTY_SELECTION, tree: {} as Record<string, FileEntry[]>, expanded: new Set<string>() as ReadonlySet<string>, tagCounts: [] as TagCount[],
  mode: "browse" as FilesMode, duplicates: null as DuplicateGroup[] | null, pendingSelect: null as string | null, sheetRequest: null as string | null,
};

export const useFiles = create<FilesState>((set, get) => {
  const paths = () => get().entries.map((e) => e.path);

  async function loadTreeLevel(folder: string): Promise<void> {
    try {
      const subs = await filesList({ folder: folder || null, tags: [], kinds: ["folder"], showHidden: get().showHidden });
      set((s) => ({ tree: { ...s.tree, [folder]: subs } }));
    } catch (e) {
      reportError(e);
    }
  }
  /** Expand (and load) every ancestor of `folder` so the tree shows it. */
  function expandTo(folder: string | null): void {
    const next = new Set(get().expanded);
    const added: string[] = [];
    for (let f = folder; f; f = parentOf(f)) if (!next.has(f)) { next.add(f); added.push(f); }
    if (added.length) set({ expanded: next });
    for (const f of [...(get().tree[""] ? [] : [""]), ...added]) void loadTreeLevel(f);
  }
  const refreshTree = () => Promise.all(["", ...get().expanded].map(loadTreeLevel)).then(() => undefined);

  /** Run `op` and bring panes and lists up to date; throws on failure. */
  async function perform(op: FileOp, dirs: ReadonlySet<string>): Promise<FileOpResult> {
    await flushBeforeFileChange();
    const result = await filesOp(op);
    const from = opPaths(op);
    if (op.type === "move" || op.type === "rename" || op.type === "trash") {
      await Promise.all(from.map((p, i) => usePanes.getState().remapNotePaths(p, op.type === "trash" ? null : (result.paths[i] ?? null), dirs.has(p))));
    }
    await Promise.all([get().refresh(), refreshTree(), get().loadTags()]);
    return result;
  }

  return {
    ...INITIAL,
    view: readView(),
    sheetRequest: null,
    requestSheet: (path) => {
      set({ sheetRequest: path });
      if (path) usePanes.getState().showData("CSV sheet");
    },
    navigate: async (folder) => {
      set({ folder, mode: "browse", sel: EMPTY_SELECTION });
      expandTo(folder);
      await get().refresh();
    },
    reveal: async (path) => {
      const parent = parentOf(path);
      set({ pendingSelect: path, folder: parent, mode: "browse", kinds: [], tags: [] });
      expandTo(parent);
      await get().refresh();
    },
    refresh: async () => {
      const mine = ++listSeq;
      set({ loading: true });
      try {
        const entries = await filesList(queryOf(get()));
        if (mine !== listSeq) return;
        const order = entries.map((e) => e.path);
        set((s) => {
          const at = s.pendingSelect ? order.indexOf(s.pendingSelect) : -1;
          if (at >= 0) {
            return { entries, loading: false, pendingSelect: null, sel: clickSelect(EMPTY_SELECTION, order, at, { shift: false, ctrl: false }) };
          }
          return { entries, loading: false, sel: reconcile(s.sel, order) };
        });
      } catch (e) {
        if (mine !== listSeq) return;
        set({ loading: false });
        // The folder vanished (moved or trashed from outside): fall back to the workspace root.
        if (toIpcError(e).code === "notFound" && get().folder !== null) await get().navigate(null);
        else reportError(e);
      }
    },
    setView: (view) => {
      set({ view });
      try {
        localStorage.setItem(VIEW_KEY, view);
      } catch { /* preference stays in memory */ }
    },
    setFilters: (patch) => {
      set({ ...patch, sel: EMPTY_SELECTION });
      void get().refresh();
      if ("showHidden" in patch) void refreshTree();
    },
    toggleExpanded: (folder) => {
      const next = new Set(get().expanded);
      if (next.delete(folder)) set({ expanded: next });
      else {
        next.add(folder);
        set({ expanded: next });
        void loadTreeLevel(folder);
      }
    },
    click: (index, mod) => set((s) => ({ sel: clickSelect(s.sel, paths(), index, mod) })),
    contextClick: (index) => set((s) => ({ sel: contextSelect(s.sel, paths(), index) })),
    move: (delta, extend) => set((s) => ({ sel: moveSelect(s.sel, paths(), delta, extend) })),
    edge: (end, extend) => set((s) => ({ sel: edgeSelect(s.sel, paths(), end, extend) })),
    toggleCursor: () => set((s) => ({ sel: toggleCursor(s.sel, paths()) })),
    selectAll: () => set((s) => ({ sel: selectAll(s.sel, paths()) })),
    selectPaths: (list) => set((s) => {
      const order = paths();
      const first = Math.max(0, order.indexOf(list[0] ?? ""));
      return { sel: { ...s.sel, anchor: first, cursor: first, selected: new Set(list) } };
    }),
    runOp: async (op) => {
      if (get().busy) return null;
      set({ busy: true });
      try {
        const known = new Map(get().entries.map((e) => [e.path, e.kind]));
        const dirs = new Set(opPaths(op).filter((p) => known.get(p) === "folder"));
        const result = await perform(op, dirs);
        const undo = inverseOps(op, result);
        const message = describeOp(op, result);
        if (!undo) notify(message);
        else {
          // After the op, the entries sit at their new paths; carry the folder flag over by position.
          const movedDirs = new Set(opPaths(op).flatMap((p, i) => (dirs.has(p) && result.paths[i] ? [result.paths[i] as string] : [])));
          notify(message, {
            label: "Undo",
            run: () => {
              void (async () => {
                try {
                  for (const inverse of undo) await perform(inverse, movedDirs);
                  notify("Undone");
                } catch (e) {
                  reportError(e);
                }
              })();
            },
          });
        }
        if (op.type === "newFolder" || op.type === "rename" || op.type === "move" || op.type === "copy") {
          if (op.type === "move" || op.type === "copy") set({ sel: EMPTY_SELECTION });
          else get().selectPaths(result.paths);
        } else set({ sel: EMPTY_SELECTION });
        return result;
      } catch (e) {
        reportError(e);
        return null;
      } finally {
        set({ busy: false });
      }
    },
    setTags: async (path, tags) => {
      try {
        const updated = await filesTagsSet(path, tags);
        set((s) => ({ entries: s.entries.map((e) => (e.path === path ? updated : e)) }));
        await get().loadTags();
        if (get().tags.length) await get().refresh();
      } catch (e) {
        reportError(e);
      }
    },
    loadTags: async () => {
      try {
        set({ tagCounts: await filesTags() });
      } catch (e) {
        reportError(e);
      }
    },
    showDuplicates: async () => {
      const mine = ++dupSeq;
      set({ mode: "duplicates", duplicates: null });
      try {
        const groups = await filesDuplicates();
        if (mine === dupSeq) set({ duplicates: groups });
      } catch (e) {
        if (mine === dupSeq) {
          set({ mode: "browse" });
          reportError(e);
        }
      }
    },
    leaveDuplicates: () => {
      dupSeq++;
      set({ mode: "browse" });
    },
    reset: () => {
      listSeq++;
      dupSeq++;
      set({ ...INITIAL });
    },
  };
});

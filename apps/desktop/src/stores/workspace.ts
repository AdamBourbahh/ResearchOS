import { create } from "zustand";
import type { IndexEvent } from "../bindings/IndexEvent";
import type { IndexStats } from "../bindings/IndexStats";
import type { NoteSummary } from "../bindings/NoteSummary";
import type { Workspace } from "../bindings/Workspace";
import type { WorkspaceId } from "../bindings/WorkspaceId";
import type { WorkspaceKind } from "../bindings/WorkspaceKind";
import type { WorkspaceSummary } from "../bindings/WorkspaceSummary";
import { notesList } from "../ipc/notes";
import {
  indexStatus, workspaceCreate, workspaceCurrent, workspaceEvents, workspaceForget, workspaceList, workspaceOpen,
} from "../ipc/workspace";
import { emitApp, flushAll } from "../lib/bus";
import { withoutInbox } from "../lib/inbox/workspace";
import { useAgent } from "./agent";
import { useAgentContext } from "./agentContext";
import { useCli } from "./cli";
import { useFiles } from "./files";
import { usePanes } from "./panes";
import { resetPlannerStores } from "./plannerReset";
import { reportError } from "./toast";
import { useUi } from "./ui";

export interface IndexerState {
  phase: "idle" | "scanning";
  done: number;
  total: number;
  /** Human label of the last event, e.g. "3 files changed". */
  last: string | null;
  lastAt: number | null;
  error: string | null;
}

const IDLE: IndexerState = { phase: "idle", done: 0, total: 0, last: null, lastAt: null, error: null };

interface WorkspaceState {
  current: Workspace | null;
  recents: WorkspaceSummary[];
  notes: NoteSummary[];
  stats: IndexStats | null;
  indexer: IndexerState;
  booted: boolean;
  boot: () => Promise<void>;
  refreshRecents: () => Promise<void>;
  refreshNotes: () => Promise<void>;
  open: (root: string) => Promise<boolean>;
  create: (args: { root: string | null; name: string; kind: WorkspaceKind }) => Promise<boolean>;
  forget: (id: WorkspaceId) => Promise<void>;
  handleIndexEvent: (e: IndexEvent) => void;
}

export const useWorkspace = create<WorkspaceState>((set, get) => {
  let latestNotes = 0;
  async function enter(ws: Workspace): Promise<void> {
    usePanes.getState().reset();
    useAgent.getState().reset();
    useAgentContext.getState().clear();
    useCli.setState({ templates: [], loaded: false });
    resetPlannerStores();
    useFiles.getState().reset();
    useUi.getState().setWelcomeOpen(false);
    useUi.setState({ noteFolder: null, newNoteOpen: false });
    set({ current: ws, notes: [], stats: null, indexer: IDLE });
    try {
      await workspaceEvents(get().handleIndexEvent);
    } catch (e) {
      reportError(e);
    }
    await Promise.all([
      get().refreshNotes(),
      indexStatus().then((stats) => set({ stats })).catch(reportError),
      get().refreshRecents(),
    ]);
  }

  return {
    current: null,
    recents: [],
    notes: [],
    stats: null,
    indexer: IDLE,
    booted: false,

    boot: async () => {
      try {
        const [cur] = await Promise.all([workspaceCurrent(), get().refreshRecents()]);
        if (cur) await enter(cur);
      } catch (e) {
        reportError(e);
      } finally {
        set({ booted: true });
      }
    },

    refreshRecents: async () => {
      try {
        const recents = withoutInbox(await workspaceList());
        set({ recents });
        // A subject rename renames its workspace on disk; keep the open one in step.
        const cur = get().current;
        const fresh = cur && recents.find((w) => w.id === cur.id);
        if (cur && fresh && (fresh.name !== cur.config.name || (fresh.subject ?? null) !== (cur.config.subject ?? null))) {
          set({ current: { ...cur, config: { ...cur.config, name: fresh.name, subject: fresh.subject } } });
        }
      } catch (e) {
        reportError(e);
      }
    },

    refreshNotes: async () => {
      const requested = ++latestNotes;
      const workspace = get().current;
      try {
        const notes = await notesList();
        if (requested === latestNotes && get().current === workspace) set({ notes });
      } catch (e) {
        reportError(e);
      }
    },

    open: async (root) => {
      try {
        await flushAll();
        await enter(await workspaceOpen(root));
        return true;
      } catch (e) {
        reportError(e);
        return false;
      }
    },

    create: async (args) => {
      try {
        await flushAll();
        await enter(await workspaceCreate(args));
        return true;
      } catch (e) {
        reportError(e);
        return false;
      }
    },

    forget: async (id) => {
      try {
        await workspaceForget(id);
        await get().refreshRecents();
      } catch (e) {
        reportError(e);
      }
    },

    handleIndexEvent: (e) => {
      const now = Date.now();
      switch (e.type) {
        case "entityChanged":
          set({ indexer: { ...get().indexer, phase: "idle", last: "Lab updated", lastAt: now } });
          emitApp({ type: "entity", entity: e.entity });
          break;
        case "scanStarted":
          set({ indexer: { ...get().indexer, phase: "scanning", done: 0, total: 0, error: null } });
          break;
        case "scanProgress":
          set({ indexer: { ...get().indexer, phase: "scanning", done: e.done, total: e.total } });
          break;
        case "scanFinished":
          set({
            stats: e.stats,
            indexer: { phase: "idle", done: 0, total: 0, last: `scan: ${e.stats.indexed} indexed`, lastAt: now, error: null },
          });
          void get().refreshNotes();
          emitApp({ type: "index", paths: null });
          break;
        case "changed":
          set({
            stats: e.stats,
            indexer: { ...get().indexer, phase: "idle", last: `${e.paths.length} changed`, lastAt: now, error: null },
          });
          void get().refreshNotes();
          emitApp({ type: "index", paths: e.paths });
          break;
        case "error":
          set({ indexer: { ...get().indexer, phase: "idle", error: e.message } });
          reportError({ code: "internal", message: e.message });
          break;
      }
    },
  };
});

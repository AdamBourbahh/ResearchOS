import { create } from "zustand";
import type { NlmHealth } from "../bindings/NlmHealth";
import type { NlmNotebook } from "../bindings/NlmNotebook";
import type { NotebookBinding } from "../bindings/NotebookBinding";
import type { SourceSyncState } from "../bindings/SourceSyncState";
import { toIpcError } from "../ipc/core";
import { nlmBind, nlmBinding, nlmHealth, nlmLogin, nlmNotebooks, nlmSync, nlmSyncStatus } from "../ipc/notebooklm";
import { notify, reportError, setAuthExpiredHandler } from "./toast";

interface NotebookLmState {
  health: NlmHealth | null;
  binding: NotebookBinding | null;
  notebooks: NlmNotebook[];
  /** Sync badge per workspace-relative path (only files that can become sources). */
  statuses: Record<string, SourceSyncState>;
  /** An `nlm` call failed because the saved login expired: show the renew banner. */
  authExpired: boolean;
  loggingIn: boolean;
  syncing: boolean;
  loadHealth: () => Promise<void>;
  loadBinding: () => Promise<void>;
  loadNotebooks: () => Promise<void>;
  loadStatuses: () => Promise<void>;
  login: () => Promise<void>;
  bind: (notebookId: string | null, createTitle: string | null) => Promise<boolean>;
  sync: (paths: string[]) => Promise<void>;
  markAuthExpired: () => void;
  reset: () => void;
}

const INITIAL = { health: null, binding: null, notebooks: [], statuses: {}, authExpired: false, loggingIn: false, syncing: false };

/** Gemini Notebook link of the open workspace, `nlm` login health and source sync badges. */
export const useNotebookLm = create<NotebookLmState>((set, get) => ({
  ...INITIAL,
  loadHealth: async () => {
    try {
      const health = await nlmHealth();
      set({ health, authExpired: health.type === "authExpired" });
    } catch (e) {
      reportError(e);
    }
  },
  loadBinding: async () => {
    try {
      set({ binding: await nlmBinding() });
    } catch (e) {
      reportError(e);
    }
  },
  loadNotebooks: async () => {
    try {
      set({ notebooks: await nlmNotebooks() });
    } catch (e) {
      reportError(e);
    }
  },
  loadStatuses: async () => {
    if (!get().binding?.notebookId) {
      set({ statuses: {} });
      return;
    }
    try {
      const list = await nlmSyncStatus();
      set({ statuses: Object.fromEntries(list.map((s) => [s.path, s.state])) });
    } catch (e) {
      reportError(e);
    }
  },
  login: async () => {
    set({ loggingIn: true });
    try {
      const health = await nlmLogin();
      set({ health, authExpired: health.type === "authExpired" });
      if (health.type === "authenticated") notify("Gemini Notebook login renewed");
    } catch (e) {
      reportError(e);
    } finally {
      set({ loggingIn: false });
    }
  },
  bind: async (notebookId, createTitle) => {
    try {
      set({ binding: await nlmBind(notebookId, createTitle) });
      await get().loadStatuses();
      return true;
    } catch (e) {
      reportError(e);
      return false;
    }
  },
  sync: async (paths) => {
    if (!paths.length) return;
    set({ syncing: true });
    try {
      const report = await nlmSync(paths);
      const failed = report.failed.length;
      notify(failed ? `${report.synced.length} synced, ${failed} failed: ${report.failed[0]!.path}: ${report.failed[0]!.message}` : `${report.synced.length} file${report.synced.length === 1 ? "" : "s"} synced to the notebook`);
      await Promise.all([get().loadBinding(), get().loadStatuses()]);
    } catch (e) {
      reportError(toIpcError(e));
    } finally {
      set({ syncing: false });
    }
  },
  markAuthExpired: () => set({ authExpired: true }),
  reset: () => set({ binding: null, statuses: {}, notebooks: [] }),
}));

setAuthExpiredHandler(() => useNotebookLm.getState().markAuthExpired());

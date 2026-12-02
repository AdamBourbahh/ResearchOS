import { create } from "zustand";
import type { AssistantMode } from "../bindings/AssistantMode";
import type { AssistantStatus } from "../bindings/AssistantStatus";
import type { AssistantTurn } from "../bindings/AssistantTurn";
import { cliKill } from "../ipc/agents";
import { assistantAskNotebook, assistantClear, assistantCompose, assistantHistory, assistantRecord, assistantRun, assistantStatus } from "../ipc/assistant";
import { freshTurn, reduceTurn, type Turn } from "../lib/agentStream";
import { leaves } from "../lib/paneTree";
import { useAgentContext } from "./agentContext";
import { useCli } from "./cli";
import { useNotebookLm } from "./notebooklm";
import { usePanes } from "./panes";
import { reportError } from "./toast";

/** File changes reported this long after an Editor run ended still count as the agent's. */
export const AGENT_EDIT_GRACE_MS = 5000;

export type AssistantTab = "chat" | "terminal";

/** A request waiting to be typed into `agy` in the terminal tab. */
export interface TerminalRequest {
  templateId: string;
  input: string;
  nonce: number;
}

interface AssistantState {
  mode: AssistantMode;
  tab: AssistantTab;
  status: AssistantStatus | null;
  turns: AssistantTurn[];
  /** Workspace-relative files whose notebook sources restrict NotebookLM answers. */
  selected: string[];
  conversationId: string | null;
  asking: boolean;
  /** Streaming Verifier/Editor reply. */
  live: Turn | null;
  pid: number | null;
  /** Editor-mode run in progress, or when the last one ended (ms). */
  editorRunning: boolean;
  editorEndedAt: number;
  terminal: TerminalRequest | null;
  /** Pre-filled text for the Composer (e.g. from "Fix Cell with Agent"). Cleared after send. */
  draft: string;
  setDraft: (text: string) => void;
  setMode: (mode: AssistantMode) => void;
  setTab: (tab: AssistantTab) => void;
  toggleSource: (path: string) => void;
  setSelected: (paths: string[]) => void;
  load: () => Promise<void>;
  askNotebook: (prompt: string) => Promise<boolean>;
  runAgent: (prompt: string) => Promise<boolean>;
  stop: () => void;
  trust: (templateId: string) => Promise<void>;
  clear: () => Promise<void>;
  reset: () => void;
}

/** Workspace-relative path of the file in the focused pane, if any. */
export function activePath(): string | null {
  const panes = usePanes.getState();
  const leaf = leaves(panes.root).find((l) => l.id === panes.focusedId);
  const content = leaf?.content;
  if (content?.kind === "note") return panes.contents[content.id]?.path ?? `${content.id}.md`;
  if (content?.kind === "file") return content.path;
  return null;
}

/** Whether a file change right now most likely comes from the Editor-mode agent. */
export function agentEditing(now = Date.now()): boolean {
  const s = useAssistant.getState();
  return s.editorRunning || now - s.editorEndedAt < AGENT_EDIT_GRACE_MS;
}

let nonce = 0;

/** Workspace Assistant: NotebookLM / Verifier / Editor modes over the open workspace. */
export const useAssistant = create<AssistantState>((set, get) => ({
  mode: "notebookLm",
  tab: "chat",
  status: null,
  turns: [],
  selected: [],
  conversationId: null,
  asking: false,
  live: null,
  pid: null,
  editorRunning: false,
  editorEndedAt: 0,
  terminal: null,
  draft: "",
  setDraft: (draft) => set({ draft }),
  setMode: (mode) => set({ mode }),
  setTab: (tab) => set({ tab }),
  toggleSource: (path) => set((s) => ({ selected: s.selected.includes(path) ? s.selected.filter((p) => p !== path) : [...s.selected, path] })),
  setSelected: (selected) => set({ selected }),
  load: async () => {
    try {
      const [status, turns] = await Promise.all([assistantStatus(), assistantHistory()]);
      set({ status, turns });
    } catch (e) {
      reportError(e);
    }
  },
  askNotebook: async (prompt) => {
    const text = prompt.trim();
    if (!text || get().asking) return false;
    const binding = useNotebookLm.getState().binding;
    const sourceIds = get().selected.map((p) => binding?.syncedSources[p]?.remoteSourceId).filter((id): id is string => !!id);
    set((s) => ({ asking: true, turns: [...s.turns, { mode: "notebookLm", role: "user", text, at: Date.now(), citations: [], agent: null, failed: false }] }));
    try {
      const answer = await assistantAskNotebook({ prompt: text, sourceIds, conversationId: get().conversationId });
      set({ conversationId: answer.conversationId });
      return true;
    } catch (e) {
      reportError(e);
      return false;
    } finally {
      set({ asking: false });
      try {
        set({ turns: await assistantHistory() });
      } catch (e) {
        reportError(e);
      }
    }
  },
  runAgent: async (prompt) => {
    const { mode, status, pid } = get();
    const text = prompt.trim();
    if (!text || mode === "notebookLm" || pid !== null || !status) return false;
    const request = { mode, prompt: text, chips: useAgentContext.getState().chips, activePath: activePath() };
    if (status.agent === "antigravity") {
      try {
        const input = await assistantCompose(request);
        await assistantRecord(mode, text);
        set({ tab: "terminal", terminal: { templateId: "agy", input, nonce: ++nonce } });
        set({ turns: await assistantHistory() });
        return true;
      } catch (e) {
        reportError(e);
        return false;
      }
    }
    const editor = mode === "editor";
    set((s) => ({
      live: freshTurn(),
      editorRunning: editor,
      turns: [...s.turns, { mode, role: "user", text, at: Date.now(), citations: [], agent: "claudeCode", failed: false }],
    }));
    try {
      const id = await assistantRun(request, (ev) => {
        if (ev.type === "agent") set((s) => ({ live: reduceTurn(s.live ?? freshTurn(), ev.event) }));
        else if (ev.type === "exited") {
          set({ pid: null, live: null, editorRunning: false, editorEndedAt: editor ? Date.now() : get().editorEndedAt });
          void assistantHistory().then((turns) => set({ turns }), reportError);
        }
      });
      if (get().live) set({ pid: id });
      return true;
    } catch (e) {
      set({ live: null, editorRunning: false });
      reportError(e);
      return false;
    }
  },
  stop: () => {
    const { pid } = get();
    if (pid === null) return;
    set((s) => ({ live: s.live ? reduceTurn(s.live, { type: "cancelRequested" }) : null }));
    void cliKill(pid).catch(reportError);
  },
  trust: async (templateId) => {
    await useCli.getState().load();
    if (await useCli.getState().trust(templateId)) await get().load();
  },
  clear: async () => {
    try {
      await assistantClear(get().mode);
      set({ turns: await assistantHistory(), conversationId: get().mode === "notebookLm" ? null : get().conversationId });
    } catch (e) {
      reportError(e);
    }
  },
  reset: () => set({ status: null, turns: [], selected: [], conversationId: null, live: null, pid: null, editorRunning: false, terminal: null, draft: "" }),
}));

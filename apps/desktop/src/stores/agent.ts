import { create } from "zustand";
import type { AgentSession } from "../bindings/AgentSession";
import type { AgentSessionSummary } from "../bindings/AgentSessionSummary";
import type { ChatMessage } from "../bindings/ChatMessage";
import type { LedgerSummary } from "../bindings/LedgerSummary";
import type { McpStatus } from "../bindings/McpStatus";
import type { ProviderStatus } from "../bindings/ProviderStatus";
import {
  agentCancel,
  agentKeyDelete,
  agentKeySet,
  agentLedger,
  agentProviders,
  agentSend,
  agentSessionCreate,
  agentSessionDelete,
  agentSessionGet,
  agentSessionRename,
  agentSessions,
  mcpSetTool,
  mcpStatus,
} from "../ipc/agents";
import { toIpcError } from "../ipc/core";
import { ledgerSince, type LedgerRange } from "../lib/agentFormat";
import { freshTurn, IDLE_TURN, reduceTurn, type Turn, type TurnAction } from "../lib/agentStream";
import { useAgentContext } from "./agentContext";
import { reportError } from "./toast";

interface Transcript { session: AgentSession; messages: ChatMessage[] }

interface AgentState {
  providers: ProviderStatus[];
  sessions: AgentSessionSummary[];
  activeId: string | null;
  transcripts: Record<string, Transcript>;
  /** Live (or just finished) assistant turn per session. */
  turns: Record<string, Turn>;
  ledger: LedgerSummary | null;
  ledgerRange: LedgerRange;
  mcp: McpStatus | null;
  /** Bumped by `agent.newChat`; the session rail opens its new-chat form when it changes. */
  newChatNonce: number;
  /** Optional pre-filled draft pushed from starter prompts. */
  draftSeed: { id: number; text: string } | null;
  requestNewChat: () => void;
  seedDraft: (text: string) => void;
  loadProviders: () => Promise<void>;
  loadSessions: () => Promise<void>;
  /** Save an API key. The key only travels through this call; it is never stored here. */
  saveKey: (providerId: string, key: string) => Promise<boolean>;
  deleteKey: (providerId: string) => Promise<void>;
  newChat: (providerId: string, model: string) => Promise<void>;
  select: (id: string) => Promise<void>;
  renameSession: (id: string, title: string) => Promise<boolean>;
  deleteSession: (id: string) => Promise<void>;
  send: (text: string) => Promise<void>;
  cancel: () => Promise<void>;
  loadLedger: (range?: LedgerRange) => Promise<void>;
  loadMcp: () => Promise<void>;
  setMcpTool: (name: string, enabled: boolean) => Promise<void>;
  reset: () => void;
}

/** Events queued between animation frames: deltas are folded once per frame, not once per token. */
const queues = new Map<string, TurnAction[]>();
let frame: number | undefined;
let timeoutFrame: ReturnType<typeof setTimeout> | undefined;
let ledgerSeq = 0;
let seedSeq = 0;

const raf = (fn: () => void): void => {
  if (typeof requestAnimationFrame === "function") frame = requestAnimationFrame(fn);
  else timeoutFrame = setTimeout(fn, 16);
};

function initial() {
  return {
    providers: [] as ProviderStatus[],
    sessions: [] as AgentSessionSummary[],
    activeId: null as string | null,
    transcripts: {} as Record<string, Transcript>,
    turns: {} as Record<string, Turn>,
    ledger: null as LedgerSummary | null,
    ledgerRange: "7 days" as LedgerRange,
    mcp: null as McpStatus | null,
    newChatNonce: 0,
    draftSeed: null as { id: number; text: string } | null,
  };
}

export const useAgent = create<AgentState>((set, get) => {
  const flush = () => {
    frame = undefined;
    timeoutFrame = undefined;
    if (queues.size === 0) return;
    const batch = [...queues];
    queues.clear();
    set((s) => {
      const turns = { ...s.turns };
      for (const [id, events] of batch) turns[id] = events.reduce(reduceTurn, turns[id] ?? IDLE_TURN);
      return { turns };
    });
  };
  const enqueue = (id: string, ev: TurnAction) => {
    const q = queues.get(id) ?? [];
    q.push(ev);
    queues.set(id, q);
    // Terminal events apply at once so Stop/Send state never lags a frame behind.
    if (ev.type === "completed" || ev.type === "error" || ev.type === "cancelRequested") {
      if (frame !== undefined && typeof cancelAnimationFrame === "function") cancelAnimationFrame(frame);
      clearTimeout(timeoutFrame);
      flush();
    } else if (frame === undefined && timeoutFrame === undefined) raf(flush);
  };

  const refreshTranscript = async (id: string) => {
    const t = await agentSessionGet(id);
    set((s) => ({ transcripts: { ...s.transcripts, [id]: { session: t.session, messages: t.messages } } }));
  };

  return {
    ...initial(),
    requestNewChat: () => set((s) => ({ newChatNonce: s.newChatNonce + 1 })),
    seedDraft: (text) => set({ draftSeed: { id: ++seedSeq, text } }),
    loadProviders: async () => {
      try {
        set({ providers: await agentProviders() });
      } catch (e) {
        reportError(e);
      }
    },
    loadSessions: async () => {
      try {
        set({ sessions: await agentSessions() });
      } catch (e) {
        reportError(e);
      }
    },
    saveKey: async (providerId, key) => {
      try {
        await agentKeySet(providerId, key);
        await get().loadProviders();
        return true;
      } catch (e) {
        reportError(e);
        return false;
      }
    },
    deleteKey: async (providerId) => {
      try {
        await agentKeyDelete(providerId);
        await get().loadProviders();
      } catch (e) {
        reportError(e);
      }
    },
    newChat: async (providerId, model) => {
      try {
        const session = await agentSessionCreate({ providerId, model });
        set((s) => ({ activeId: session.id, transcripts: { ...s.transcripts, [session.id]: { session, messages: [] } } }));
        await get().loadSessions();
        void useAgentContext.getState().estimateNow(session.id, "");
      } catch (e) {
        reportError(e);
      }
    },
    select: async (id) => {
      set({ activeId: id });
      try {
        if (!get().transcripts[id]) await refreshTranscript(id);
        if (get().activeId === id) void useAgentContext.getState().estimateNow(id, "");
      } catch (e) {
        reportError(e);
      }
    },
    renameSession: async (id, title) => {
      try {
        const updated = await agentSessionRename(id, title);
        set((s) => {
          const prev = s.transcripts[id];
          return {
            transcripts: prev ? { ...s.transcripts, [id]: { ...prev, session: updated } } : s.transcripts,
          };
        });
        await get().loadSessions();
        return true;
      } catch (e) {
        reportError(e);
        return false;
      }
    },
    deleteSession: async (id) => {
      try {
        await agentSessionDelete(id);
        queues.delete(id);
        const remaining = get().sessions.filter((s) => s.id !== id);
        const wasActive = get().activeId === id;
        const nextId = wasActive ? (remaining[0]?.id ?? null) : get().activeId;
        set((s) => {
          const transcripts = { ...s.transcripts };
          const turns = { ...s.turns };
          delete transcripts[id];
          delete turns[id];
          return { sessions: remaining, activeId: nextId, transcripts, turns };
        });
        if (wasActive) {
          if (nextId) await get().select(nextId);
          else void useAgentContext.getState().estimateNow(null, "");
        }
      } catch (e) {
        reportError(e);
      }
    },
    send: async (text) => {
      const id = get().activeId;
      const body = text.trim();
      if (!id || body === "" || get().turns[id]?.status === "streaming") return;
      const chips = useAgentContext.getState().chips;
      const user: ChatMessage = { role: "user", text: body, native: null, at: Date.now() };
      set((s) => {
        const t = s.transcripts[id];
        return {
          turns: { ...s.turns, [id]: freshTurn() },
          transcripts: t ? { ...s.transcripts, [id]: { ...t, messages: [...t.messages, user] } } : s.transcripts,
        };
      });
      try {
        await agentSend(id, body, chips, (ev) => enqueue(id, ev));
      } catch (e) {
        if (get().turns[id]?.status !== "error") {
          const err = toIpcError(e);
          enqueue(id, { type: "error", code: err.code, message: err.message });
        }
      }
      // Rust owns the authoritative transcript and cumulative usage. Swap the live bubble for the
      // stored message in one update so the text never shows twice.
      try {
        const t = await agentSessionGet(id);
        set((s) => {
          const turn = s.turns[id] ?? IDLE_TURN;
          const keepLive = turn.status === "error" || turn.stopReason === "cancelled";
          return {
            transcripts: { ...s.transcripts, [id]: { session: t.session, messages: t.messages } },
            turns: { ...s.turns, [id]: keepLive ? turn : { ...turn, text: "", thinking: "" } },
          };
        });
        await get().loadSessions();
      } catch (e) {
        reportError(e);
      }
    },
    cancel: async () => {
      const id = get().activeId;
      if (!id || get().turns[id]?.status !== "streaming") return;
      enqueue(id, { type: "cancelRequested" });
      try {
        await agentCancel(id);
      } catch (e) {
        reportError(e);
      }
    },
    loadLedger: async (range) => {
      const r = range ?? get().ledgerRange;
      const mine = ++ledgerSeq;
      set({ ledgerRange: r });
      try {
        const l = await agentLedger(ledgerSince(r));
        if (mine === ledgerSeq) set({ ledger: l });
      } catch (e) {
        if (mine === ledgerSeq) reportError(e);
      }
    },
    loadMcp: async () => {
      try {
        set({ mcp: await mcpStatus() });
      } catch (e) {
        reportError(e);
      }
    },
    setMcpTool: async (name, enabled) => {
      try {
        set({ mcp: await mcpSetTool(name, enabled) });
      } catch (e) {
        reportError(e);
      }
    },
    reset: () => {
      queues.clear();
      set(initial());
    },
  };
});

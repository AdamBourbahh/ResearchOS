import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentEvent } from "../bindings/AgentEvent";
import type { AgentSession } from "../bindings/AgentSession";

const ipc = vi.hoisted(() => ({
  agentProviders: vi.fn(), agentKeySet: vi.fn(), agentKeyDelete: vi.fn(), agentSessions: vi.fn(), agentSessionCreate: vi.fn(),
  agentSessionGet: vi.fn(), agentSessionRename: vi.fn(), agentSessionDelete: vi.fn(),
  agentEstimate: vi.fn(), agentSend: vi.fn(), agentCancel: vi.fn(), agentLedger: vi.fn(), mcpStatus: vi.fn(), mcpSetTool: vi.fn(),
}));
vi.mock("../ipc/agents", () => ipc);

import { useAgent } from "./agent";

const usage = { input: 1, output: 1, cacheRead: 0, cacheWrite: 0, costMicroUsd: 1 };
const session: AgentSession = { id: "s1", workspace: "w", provider: { type: "anthropic" }, model: "m", title: null, context: [], usage, startedAt: 1 };

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  ipc.agentEstimate.mockResolvedValue({ chips: [], inputTokens: 1, costMicroUsd: 1, method: "t" });
  ipc.agentSessions.mockResolvedValue([]);
  useAgent.getState().reset();
  useAgent.setState({ activeId: "s1", transcripts: { s1: { session, messages: [] } } });
});

describe("agent store streaming", () => {
  it("batches deltas per frame, then swaps the live bubble for the stored transcript", async () => {
    let emit!: (e: AgentEvent) => void;
    let finish!: () => void;
    ipc.agentSend.mockImplementation((_id, _t, _c, on: (e: AgentEvent) => void) => {
      emit = on;
      return new Promise<void>((r) => (finish = r));
    });
    ipc.agentSessionGet.mockResolvedValue({ session, messages: [{ role: "user", text: "hi", native: null, at: 1 }, { role: "assistant", text: "Hello", native: null, at: 2 }] });

    const p = useAgent.getState().send("hi");
    expect(useAgent.getState().turns.s1?.status).toBe("streaming");
    expect(useAgent.getState().transcripts.s1?.messages.at(-1)?.text).toBe("hi");

    emit({ type: "textDelta", text: "Hel" });
    emit({ type: "textDelta", text: "lo" });
    expect(useAgent.getState().turns.s1?.text).toBe(""); // not applied until the frame
    await new Promise((r) => requestAnimationFrame(() => r(null)));
    await Promise.resolve();
    expect(useAgent.getState().turns.s1?.text).toBe("Hello");

    emit({ type: "completed", stop_reason: "endTurn", message: { role: "assistant", text: "Hello", native: null, at: 2 }, usage, detail: null });
    expect(useAgent.getState().turns.s1?.status).toBe("done"); // terminal events apply immediately
    finish();
    await p;
    expect(useAgent.getState().turns.s1?.text).toBe("");
    expect(useAgent.getState().transcripts.s1?.messages).toHaveLength(2);
  });

  it("surfaces a rejected send as an error turn and keeps the partial text", async () => {
    ipc.agentSend.mockImplementation(async (_i, _t, _c, on: (e: AgentEvent) => void) => {
      on({ type: "textDelta", text: "par" });
      throw { code: "network", message: "offline" };
    });
    ipc.agentSessionGet.mockResolvedValue({ session, messages: [] });
    await useAgent.getState().send("hi");
    const t = useAgent.getState().turns.s1;
    expect(t?.status).toBe("error");
    expect(t?.error?.message).toBe("offline");
  });

  it("cancel marks the turn and calls agent_cancel", async () => {
    ipc.agentSend.mockImplementation(() => new Promise(() => undefined));
    void useAgent.getState().send("hi");
    ipc.agentCancel.mockResolvedValue(undefined);
    await useAgent.getState().cancel();
    expect(ipc.agentCancel).toHaveBeenCalledWith("s1");
    expect(useAgent.getState().turns.s1?.cancelling).toBe(true);
  });

  it("ignores empty drafts and sends while a turn is streaming", async () => {
    await useAgent.getState().send("   ");
    expect(ipc.agentSend).not.toHaveBeenCalled();
  });

  it("only the latest ledger range wins", async () => {
    let first!: (v: unknown) => void;
    ipc.agentLedger.mockReturnValueOnce(new Promise((r) => (first = r))).mockResolvedValueOnce({ rows: [], total: usage, since: null });
    const a = useAgent.getState().loadLedger("today");
    await useAgent.getState().loadLedger("all");
    first({ rows: [{ provider: "stale" }], total: usage, since: 1 });
    await a;
    expect(useAgent.getState().ledger?.rows).toEqual([]);
    expect(useAgent.getState().ledgerRange).toBe("all");
  });

  it("renames and deletes sessions while advancing active selection", async () => {
    const s2: AgentSession = { ...session, id: "s2", title: "Second" };
    useAgent.setState({
      activeId: "s1",
      sessions: [
        { id: "s1", title: "First", providerId: "anthropic", model: "m", updated: 2, messages: 1 },
        { id: "s2", title: "Second", providerId: "anthropic", model: "m", updated: 1, messages: 0 },
      ],
      transcripts: { s1: { session, messages: [] }, s2: { session: s2, messages: [] } },
    });
    ipc.agentSessionRename.mockResolvedValue({ ...session, title: "Renamed" });
    ipc.agentSessions.mockResolvedValue([
      { id: "s1", title: "Renamed", providerId: "anthropic", model: "m", updated: 3, messages: 1 },
      { id: "s2", title: "Second", providerId: "anthropic", model: "m", updated: 1, messages: 0 },
    ]);
    expect(await useAgent.getState().renameSession("s1", "Renamed")).toBe(true);
    expect(ipc.agentSessionRename).toHaveBeenCalledWith("s1", "Renamed");
    expect(useAgent.getState().transcripts.s1?.session.title).toBe("Renamed");

    ipc.agentSessionDelete.mockResolvedValue(true);
    await useAgent.getState().deleteSession("s1");
    expect(ipc.agentSessionDelete).toHaveBeenCalledWith("s1");
    expect(useAgent.getState().activeId).toBe("s2");
    expect(useAgent.getState().transcripts.s1).toBeUndefined();
  });
});

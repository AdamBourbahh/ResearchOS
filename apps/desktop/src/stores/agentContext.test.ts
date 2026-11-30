import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ContextEstimate } from "../bindings/ContextEstimate";

const agentEstimate = vi.hoisted(() => vi.fn());
vi.mock("../ipc/agents", () => ({ agentEstimate }));

import { ESTIMATE_DEBOUNCE_MS, useAgentContext } from "./agentContext";
import { useToasts } from "./toast";

const est = (tokens: number, chips: ContextEstimate["chips"] = []): ContextEstimate => ({ chips, inputTokens: tokens, costMicroUsd: tokens * 10, method: "test" });
function deferred<T>() {
  let resolve!: (v: T) => void;
  const promise = new Promise<T>((r) => (resolve = r));
  return { promise, resolve };
}

describe("agent context store", () => {
  beforeEach(() => {
    vi.useRealTimers();
    agentEstimate.mockReset();
    useAgentContext.setState({ chips: [], estimate: null, estimating: false });
    useToasts.setState({ toasts: [] });
  });

  it("pins in order, skips duplicates with a notice, and unpins", () => {
    const s = useAgentContext.getState();
    s.pin({ target: { type: "note", id: "a" }, label: "A", estTokens: 0 });
    s.pin({ target: { type: "paper", key: "k" }, label: "K", estTokens: 0 });
    s.pin({ target: { type: "note", id: "a" }, label: "A", estTokens: 0 });
    expect(useAgentContext.getState().chips.map((c) => c.label)).toEqual(["A", "K"]);
    expect(useToasts.getState().toasts.at(-1)?.message).toContain("Already pinned");
    useAgentContext.getState().unpin(0);
    expect(useAgentContext.getState().chips.map((c) => c.label)).toEqual(["K"]);
  });

  it("debounces typing into one estimate call using the latest draft", async () => {
    vi.useFakeTimers();
    agentEstimate.mockResolvedValue(est(100));
    const { scheduleEstimate } = useAgentContext.getState();
    scheduleEstimate("s1", "h");
    scheduleEstimate("s1", "he");
    scheduleEstimate("s1", "hello");
    expect(agentEstimate).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(ESTIMATE_DEBOUNCE_MS + 1);
    expect(agentEstimate).toHaveBeenCalledTimes(1);
    expect(agentEstimate.mock.calls[0]?.[2]).toBe("hello");
    expect(useAgentContext.getState().estimate?.inputTokens).toBe(100);
  });

  it("drops a stale response that resolves after a newer one", async () => {
    const first = deferred<ContextEstimate>();
    const second = deferred<ContextEstimate>();
    agentEstimate.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const p1 = useAgentContext.getState().estimateNow("s", "a");
    const p2 = useAgentContext.getState().estimateNow("s", "ab");
    second.resolve(est(2));
    await p2;
    first.resolve(est(1));
    await p1;
    expect(useAgentContext.getState().estimate?.inputTokens).toBe(2);
  });

  it("fills chip token counts from the response without reordering", async () => {
    const { pin } = useAgentContext.getState();
    pin({ target: { type: "note", id: "a" }, label: "A", estTokens: 0 });
    pin({ target: { type: "note", id: "b" }, label: "B", estTokens: 0 });
    agentEstimate.mockResolvedValue(est(9, [
      { target: { type: "note", id: "b" }, label: "B", estTokens: 70 },
      { target: { type: "note", id: "a" }, label: "A", estTokens: 30 },
    ]));
    await useAgentContext.getState().estimateNow("s", "");
    expect(useAgentContext.getState().chips.map((c) => [c.label, c.estTokens])).toEqual([["A", 30], ["B", 70]]);
  });

  it("clears the estimate when there is no session", async () => {
    useAgentContext.setState({ estimate: { inputTokens: 1, costMicroUsd: 1, method: "x" } });
    await useAgentContext.getState().estimateNow(null, "");
    expect(useAgentContext.getState().estimate).toBeNull();
    expect(agentEstimate).not.toHaveBeenCalled();
  });
});

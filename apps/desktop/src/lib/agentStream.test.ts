import { describe, expect, it } from "vitest";
import type { AgentEvent } from "../bindings/AgentEvent";
import type { TokenUsage } from "../bindings/TokenUsage";
import { freshTurn, reduceTurn, stopHint, type TurnAction } from "./agentStream";

const usage = (o: Partial<TokenUsage> = {}): TokenUsage => ({ input: 10, output: 5, cacheRead: 0, cacheWrite: 0, costMicroUsd: 100, ...o });
const run = (events: TurnAction[]) => events.reduce(reduceTurn, freshTurn());
const completed = (o: Partial<Extract<AgentEvent, { type: "completed" }>> = {}): AgentEvent => ({
  type: "completed", stop_reason: "endTurn", message: { role: "assistant", text: "", native: null, at: 1 }, usage: usage(), detail: null, ...o,
});

describe("turn reducer", () => {
  it("concatenates text and thinking deltas separately", () => {
    const t = run([
      { type: "started", model: "m1" },
      { type: "thinkingDelta", text: "hm" },
      { type: "textDelta", text: "Hel" },
      { type: "textDelta", text: "lo" },
    ]);
    expect(t).toMatchObject({ status: "streaming", model: "m1", text: "Hello", thinking: "hm" });
  });

  it("tracks usage updates and takes the final usage on completion", () => {
    const mid = run([{ type: "usage", usage: usage({ output: 2 }) }]);
    expect(mid.usage?.output).toBe(2);
    const done = reduceTurn(mid, completed({ usage: usage({ output: 9 }) }));
    expect(done).toMatchObject({ status: "done", stopReason: "endTurn" });
    expect(done.usage?.output).toBe(9);
  });

  it("keeps streamed text when the final message is empty, else prefers the final message", () => {
    expect(run([{ type: "textDelta", text: "abc" }, completed()]).text).toBe("abc");
    const m = { role: "assistant" as const, text: "final", native: null, at: 1 };
    expect(run([{ type: "textDelta", text: "abc" }, completed({ message: m })]).text).toBe("final");
  });

  it("keeps the partial text on error and exposes code and message", () => {
    const t = run([{ type: "textDelta", text: "part" }, { type: "error", code: "network", message: "offline" }]);
    expect(t).toMatchObject({ status: "error", text: "part", error: { code: "network", message: "offline" } });
  });

  it("cancel: marks cancelling while streaming, ends with a cancelled stop reason", () => {
    const c = run([{ type: "textDelta", text: "x" }, { type: "cancelRequested" }]);
    expect(c.cancelling).toBe(true);
    const end = reduceTurn(c, completed({ stop_reason: "cancelled" }));
    expect(end).toMatchObject({ status: "done", cancelling: false, stopReason: "cancelled", text: "x" });
    expect(reduceTurn(end, { type: "cancelRequested" })).toBe(end);
  });

  it("explains refusals with their category and max-token cut-offs", () => {
    expect(stopHint("refusal", "cyber")).toContain("cyber");
    expect(stopHint("maxTokens", null)).toMatch(/limit/);
    expect(stopHint("endTurn", null)).toBeNull();
  });
});

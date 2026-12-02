import { beforeEach, describe, expect, it } from "vitest";
import { useAgentContext } from "./agentContext";
import { useToasts } from "./toast";
import { useUi } from "./ui";

describe("agent context store", () => {
  beforeEach(() => {
    useAgentContext.setState({ chips: [] });
    useToasts.setState({ toasts: [] });
    useUi.setState({ assistantOpen: false });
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

  it("offers to open the assistant when it is closed", () => {
    useAgentContext.getState().pin({ target: { type: "note", id: "a" }, label: "A", estTokens: 0 });
    const toast = useToasts.getState().toasts.at(-1);
    expect(toast?.message).toBe("Pinned to the assistant: A");
    toast?.action?.run();
    expect(useUi.getState().assistantOpen).toBe(true);
  });
});

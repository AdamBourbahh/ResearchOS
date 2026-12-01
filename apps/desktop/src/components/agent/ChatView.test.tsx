import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import type { AgentSession } from "../../bindings/AgentSession";

const ipc = vi.hoisted(() => ({
  agentSend: vi.fn(), agentCancel: vi.fn(), agentSessionGet: vi.fn(), agentSessions: vi.fn(), agentEstimate: vi.fn(),
  agentSessionRename: vi.fn(), agentSessionDelete: vi.fn(),
}));
vi.mock("../../ipc/agents", () => ipc);

import { freshTurn, reduceTurn } from "../../lib/agentStream";
import { useAgent } from "../../stores/agent";
import { useAgentContext } from "../../stores/agentContext";
import { ChatView } from "./ChatView";

const usage = { input: 12_400, output: 800, cacheRead: 30_000, cacheWrite: 1_000, costMicroUsd: 52_000 };
const session: AgentSession = { id: "s1", workspace: "w", provider: { type: "anthropic" }, model: "m", title: null, context: [], usage, startedAt: 1 };

// jsdom has no layout; give the scroll container a size so the virtualizer renders rows.
Object.defineProperty(HTMLElement.prototype, "clientHeight", { configurable: true, get: () => 600 });
Object.defineProperty(HTMLElement.prototype, "clientWidth", { configurable: true, get: () => 800 });

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  ipc.agentEstimate.mockResolvedValue({ chips: [], inputTokens: 12_400, costMicroUsd: 50_000, method: "o200k≈" });
  ipc.agentSessions.mockResolvedValue([]);
  ipc.agentSessionGet.mockResolvedValue({ session, messages: [] });
  useAgent.getState().reset();
  useAgentContext.setState({ chips: [], estimate: null, estimating: false });
  useAgent.setState({
    activeId: "s1",
    transcripts: { s1: { session, messages: [{ role: "user", text: "hi", native: null, at: 1 }, { role: "assistant", text: "**Hello** `x`", native: null, at: 2 }] } },
  });
});

it("renders the transcript with markdown and the telemetry numbers", async () => {
  render(<ChatView />);
  expect((await screen.findByText("Hello")).tagName).toBe("STRONG");
  const u = screen.getByTestId("session-usage");
  expect(u).toHaveTextContent("12.4k");
  expect(u).toHaveTextContent("$0.05");
  expect(u).toHaveTextContent("hit71%"); // 30k / (12.4k + 30k)
  await waitFor(() => expect(screen.getByTestId("estimate")).toHaveTextContent("12.4k tokens"));
  expect(screen.getByTestId("estimate")).toHaveTextContent("o200k");
});

it("Enter sends, Shift+Enter does not, and the draft clears", async () => {
  ipc.agentSend.mockResolvedValue(undefined);
  render(<ChatView />);
  const box = screen.getByLabelText("Message to the agent");
  fireEvent.change(box, { target: { value: "question" } });
  fireEvent.keyDown(box, { key: "Enter", shiftKey: true });
  expect(ipc.agentSend).not.toHaveBeenCalled();
  fireEvent.keyDown(box, { key: "Enter" });
  await waitFor(() => expect(ipc.agentSend).toHaveBeenCalledWith("s1", "question", [], expect.any(Function)));
  expect((box as HTMLTextAreaElement).value).toBe("");
});

it("shows Stop while streaming, Esc cancels, and a refusal badge carries its category", async () => {
  ipc.agentCancel.mockResolvedValue(undefined);
  useAgent.setState({ turns: { s1: reduceTurn(freshTurn(), { type: "textDelta", text: "partial" }) } });
  render(<ChatView />);
  expect(screen.getByText("partial")).toBeInTheDocument();
  fireEvent.keyDown(screen.getByLabelText("Message to the agent"), { key: "Escape" });
  await waitFor(() => expect(ipc.agentCancel).toHaveBeenCalledWith("s1"));
  act(() => {
    useAgent.setState({ turns: { s1: { ...freshTurn(), status: "done", stopReason: "refusal", detail: "cyber", text: "" } } });
  });
  expect(screen.getByTestId("stop-badge")).toHaveTextContent("refusal");
  expect(screen.getByText(/cyber/)).toBeInTheDocument();
});

it("shows an error banner with the code and message", () => {
  useAgent.setState({ turns: { s1: reduceTurn(freshTurn(), { type: "error", code: "rate_limited", message: "Slow down" }) } });
  render(<ChatView />);
  expect(screen.getByRole("alert")).toHaveTextContent("rate_limited");
  expect(screen.getByRole("alert")).toHaveTextContent("Slow down");
});

it("keeps reasoning collapsed until opened", () => {
  useAgent.setState({ turns: { s1: reduceTurn(freshTurn(), { type: "thinkingDelta", text: "pondering" }) } });
  render(<ChatView />);
  expect(screen.queryByText("pondering")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /Reasoning/ }));
  expect(screen.getByText("pondering")).toBeInTheDocument();
});

it("clicking a starter prompt on an empty chat seeds the composer draft", async () => {
  useAgent.setState({ activeId: "s1", transcripts: { s1: { session, messages: [] } } });
  render(<ChatView />);
  const starter = screen.getByRole("button", { name: /Summarize the key claims/ });
  fireEvent.click(starter);
  expect((screen.getByLabelText("Message to the agent") as HTMLTextAreaElement).value).toContain("Summarize the key claims");
});

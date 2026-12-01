import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

const ipc = vi.hoisted(() => ({
  agentProviders: vi.fn(),
  agentSessions: vi.fn(),
  agentSessionCreate: vi.fn(),
  agentSessionGet: vi.fn(),
  agentSessionRename: vi.fn(),
  agentSessionDelete: vi.fn(),
  agentEstimate: vi.fn(),
  cliTemplates: vi.fn(),
}));
vi.mock("../../ipc/agents", () => ipc);

import { useAgent } from "../../stores/agent";
import { useCli } from "../../stores/cli";
import { SessionRail } from "./SessionRail";

Object.defineProperty(HTMLElement.prototype, "clientHeight", { configurable: true, get: () => 400 });
Object.defineProperty(HTMLElement.prototype, "clientWidth", { configurable: true, get: () => 244 });

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  ipc.cliTemplates.mockResolvedValue([]);
  ipc.agentEstimate.mockResolvedValue({ chips: [], inputTokens: 0, costMicroUsd: 0, method: "t" });
  useCli.setState({ templates: [], loaded: true });
  useAgent.getState().reset();
  useAgent.setState({
    activeId: "s1",
    sessions: [
      { id: "s1", title: "Ablation review", providerId: "anthropic", model: "claude-sonnet-4-6", updated: 10, messages: 3 },
      { id: "s2", title: "SOTA check", providerId: "anthropic", model: "claude-sonnet-4-6", updated: 5, messages: 1 },
    ],
  });
});

it("renames a session inline on Enter and deletes a session from its row action", async () => {
  ipc.agentSessionRename.mockResolvedValue({
    id: "s1",
    workspace: "w",
    provider: { type: "anthropic" },
    model: "claude-sonnet-4-6",
    title: "Scaling laws note",
    context: [],
    usage: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, costMicroUsd: 0 },
    startedAt: 1,
  });
  ipc.agentSessions.mockResolvedValue([
    { id: "s1", title: "Scaling laws note", providerId: "anthropic", model: "claude-sonnet-4-6", updated: 12, messages: 3 },
    { id: "s2", title: "SOTA check", providerId: "anthropic", model: "claude-sonnet-4-6", updated: 5, messages: 1 },
  ]);

  render(<SessionRail />);
  fireEvent.click(screen.getByRole("button", { name: "Rename Ablation review" }));
  const input = screen.getByLabelText("Session title");
  fireEvent.change(input, { target: { value: "Scaling laws note" } });
  fireEvent.keyDown(input, { key: "Enter" });

  await waitFor(() => expect(ipc.agentSessionRename).toHaveBeenCalledWith("s1", "Scaling laws note"));
  expect(await screen.findByText("Scaling laws note")).toBeInTheDocument();

  ipc.agentSessionDelete.mockResolvedValue(true);
  ipc.agentSessionGet.mockResolvedValue({
    session: {
      id: "s2",
      workspace: "w",
      provider: { type: "anthropic" },
      model: "claude-sonnet-4-6",
      title: "SOTA check",
      context: [],
      usage: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, costMicroUsd: 0 },
      startedAt: 1,
    },
    messages: [],
  });
  fireEvent.click(screen.getByRole("button", { name: "Delete Scaling laws note" }));
  await waitFor(() => expect(ipc.agentSessionDelete).toHaveBeenCalledWith("s1"));
});

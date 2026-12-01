import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import type { McpStatus } from "../../bindings/McpStatus";

const ipc = vi.hoisted(() => ({ mcpStatus: vi.fn(), mcpSetTool: vi.fn() }));
vi.mock("../../ipc/agents", () => ipc);

import { useAgent } from "../../stores/agent";
import { useToasts } from "../../stores/toast";
import { McpView } from "./McpView";

const status = (writeOn: boolean): McpStatus => ({
  command: ["researchos", "--mcp", "C:\\My Work"],
  configJson: '{"mcpServers":{}}',
  tools: [
    { name: "search_notes", description: "Search notes", write: false, enabled: true, effective: true },
    { name: "append_hypothesis", description: "Add a hypothesis", write: true, enabled: writeOn, effective: false },
  ],
});

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  useAgent.getState().reset();
  useToasts.setState({ toasts: [] });
});

it("lists tools, marks write tools and explains the rule block", async () => {
  ipc.mcpStatus.mockResolvedValue(status(true));
  render(<McpView />);
  await screen.findByText("append_hypothesis");
  expect(screen.getByText("write")).toBeInTheDocument();
  expect(screen.getByText(/blocked/i)).toBeInTheDocument();
  expect(screen.getByText('researchos --mcp "C:\\\\My Work"')).toBeInTheDocument();
});

it("toggles a tool through mcp_set_tool and shows the returned state", async () => {
  ipc.mcpStatus.mockResolvedValue(status(false));
  ipc.mcpSetTool.mockResolvedValue(status(true));
  render(<McpView />);
  const sw = await screen.findByRole("switch", { name: "append_hypothesis" });
  expect(sw).not.toBeChecked();
  fireEvent.click(sw);
  await waitFor(() => expect(ipc.mcpSetTool).toHaveBeenCalledWith("append_hypothesis", true));
  await waitFor(() => expect(screen.getByRole("switch", { name: "append_hypothesis" })).toBeChecked());
});

it("copies the config and reports clipboard failure without throwing", async () => {
  ipc.mcpStatus.mockResolvedValue(status(false));
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
  render(<McpView />);
  fireEvent.click(await screen.findByRole("button", { name: "Copy config" }));
  await waitFor(() => expect(writeText).toHaveBeenCalledWith('{"mcpServers":{}}'));
  writeText.mockRejectedValueOnce(new Error("denied"));
  fireEvent.click(screen.getByRole("button", { name: "Copy config" }));
  await waitFor(() => expect(useToasts.getState().toasts.at(-1)?.message).toContain("Could not copy"));
});

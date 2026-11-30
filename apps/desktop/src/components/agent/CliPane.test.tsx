import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import type { CliTemplate } from "../../bindings/CliTemplate";

const ipc = vi.hoisted(() => ({ cliTemplates: vi.fn(), cliTrust: vi.fn(), cliSpawn: vi.fn(), cliKill: vi.fn() }));
vi.mock("../../ipc/agents", () => ipc);
const exitCb = vi.hoisted(() => ({ fn: null as null | ((c: number | null) => void), mounts: 0 }));
vi.mock("./XTermView", () => ({
  default: ({ template, onExit }: { template: CliTemplate; onExit: (c: number | null) => void }) => {
    exitCb.fn = onExit;
    exitCb.mounts++;
    return <div data-testid="xterm">{template.id}</div>;
  },
}));

import { useCli } from "../../stores/cli";
import { usePanes } from "../../stores/panes";
import { useWorkspace } from "../../stores/workspace";
import CliPane from "./CliPane";

const tpl = (o: Partial<CliTemplate> = {}): CliTemplate => ({
  id: "claude", label: "Claude Code", terminal: ["claude", "--mcp-config", "{mcp_config}", "my dir"], structured: null, builtin: true, trusted: false, available: true, ...o,
});

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  exitCb.mounts = 0;
  useCli.setState({ templates: [], loaded: false });
  usePanes.getState().reset();
  useWorkspace.setState({ current: { id: "w", root: "C:\\Work\\proj", config: { agentRules: { allowWriteTools: false } } } as never });
});

it("shows the exact argv and cwd, spawns nothing until the user trusts", async () => {
  ipc.cliTemplates.mockResolvedValue([tpl()]);
  render(<CliPane templateId="claude" />);
  expect(await screen.findByTestId("trust-argv")).toHaveTextContent('claude --mcp-config {mcp_config} "my dir"');
  expect(screen.getByTestId("trust-cwd")).toHaveTextContent("C:\\Work\\proj");
  expect(screen.queryByTestId("xterm")).toBeNull();
  expect(ipc.cliTrust).not.toHaveBeenCalled();
});

it("Trust & run persists trust first, then starts the terminal", async () => {
  ipc.cliTemplates.mockResolvedValue([tpl()]);
  ipc.cliTrust.mockResolvedValue(tpl({ trusted: true }));
  render(<CliPane templateId="claude" />);
  fireEvent.click(await screen.findByRole("button", { name: /Trust & run/ }));
  expect(await screen.findByTestId("xterm")).toBeInTheDocument();
  expect(ipc.cliTrust).toHaveBeenCalledWith("claude");
  expect(useCli.getState().templates[0]?.trusted).toBe(true);
});

it("Cancel returns to the chooser without trusting", async () => {
  ipc.cliTemplates.mockResolvedValue([tpl()]);
  usePanes.getState().showCli("claude");
  render(<CliPane templateId="claude" />);
  fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
  expect(ipc.cliTrust).not.toHaveBeenCalled();
  const leaf = usePanes.getState().root;
  expect(leaf.type === "leaf" && leaf.content).toEqual({ kind: "cli", templateId: null });
});

it("a trusted template starts on demand, shows the exit code and restarts with a fresh terminal", async () => {
  ipc.cliTemplates.mockResolvedValue([tpl({ trusted: true })]);
  render(<CliPane templateId="claude" />);
  fireEvent.click(await screen.findByRole("button", { name: /Start Claude Code/ }));
  await screen.findByTestId("xterm");
  exitCb.fn?.(2);
  expect(await screen.findByText("Exited with code 2")).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "Restart" }));
  await waitFor(() => expect(screen.queryByText(/Exited with code/)).toBeNull());
  expect(exitCb.mounts).toBeGreaterThanOrEqual(2);
});

it("offers terminal or structured mode when the template supports both", async () => {
  ipc.cliTemplates.mockResolvedValue([tpl({ trusted: true, structured: ["claude", "-p", "{prompt}"] })]);
  render(<CliPane templateId="claude" />);
  await screen.findByRole("radiogroup", { name: "Mode" });
  fireEvent.click(screen.getByRole("radio", { name: "structured" }));
  expect(screen.getByText("claude -p {prompt}")).toBeInTheDocument();
});

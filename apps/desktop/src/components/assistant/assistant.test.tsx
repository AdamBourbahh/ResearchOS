import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { CliEvent } from "../../bindings/CliEvent";

const ipc = vi.hoisted(() => ({
  assistantStatus: vi.fn(), assistantHistory: vi.fn(), assistantClear: vi.fn(), assistantAskNotebook: vi.fn(),
  assistantCompose: vi.fn(), assistantRecord: vi.fn(), assistantLocate: vi.fn(), assistantRun: vi.fn(),
}));
const agents = vi.hoisted(() => ({ cliKill: vi.fn(), cliTemplates: vi.fn(), cliTrust: vi.fn(), cliSpawn: vi.fn(), cliWrite: vi.fn(), cliResize: vi.fn(), mcpStatus: vi.fn(), mcpSetTool: vi.fn() }));
vi.mock("../../ipc/assistant", () => ipc);
vi.mock("../../ipc/agents", () => agents);
vi.mock("../../ipc/notebooklm", () => ({ nlmStudioCreate: vi.fn(), nlmStudioDownload: vi.fn(), nlmStudioStatus: vi.fn().mockResolvedValue([]) }));

import { useAgentContext } from "../../stores/agentContext";
import { AGENT_EDIT_GRACE_MS, agentEditing, useAssistant } from "../../stores/assistant";
import { useNotebookLm } from "../../stores/notebooklm";
import { usePanes } from "../../stores/panes";
import { AssistantPanel } from "./AssistantPanel";

const status = (over = {}) => ({ agent: "claudeCode" as const, claudeAvailable: true, agyAvailable: false, notebooklmMcpAvailable: true, trusted: ["claude-verifier", "claude-editor"], ...over });
const binding = {
  notebookId: "nb", notebookTitle: "Physics", preferredAgent: "claudeCode" as const, preferredPythonEnv: null,
  syncedSources: { "notes/waves.md": { remoteSourceId: "s-waves", sha256: "x", lastSyncedAt: 1 } },
};

describe("Workspace Assistant", () => {
  beforeEach(() => {
    Object.values(ipc).forEach((f) => f.mockReset());
    Object.values(agents).forEach((f) => f.mockReset());
    ipc.assistantStatus.mockResolvedValue(status());
    ipc.assistantHistory.mockResolvedValue([]);
    agents.cliTemplates.mockResolvedValue([]);
    useAssistant.getState().reset();
    useAssistant.setState({ mode: "notebookLm", tab: "chat", editorEndedAt: 0 });
    useNotebookLm.setState({ binding, health: { type: "authenticated", profile: null, account: null, usage: null }, statuses: { "notes/waves.md": "synced", "paper.pdf": "notSynced" } });
    useAgentContext.setState({ chips: [] });
    usePanes.getState().reset();
  });

  it("NotebookLM mode asks with the checked synced sources and keeps the conversation", async () => {
    ipc.assistantAskNotebook.mockResolvedValue({ answer: "343 m/s [1]", conversationId: "c1", citations: [] });
    useAssistant.setState({ selected: ["notes/waves.md", "paper.pdf"] });
    await useAssistant.getState().askNotebook("Speed of sound?");
    expect(ipc.assistantAskNotebook).toHaveBeenCalledWith({ prompt: "Speed of sound?", sourceIds: ["s-waves"], conversationId: null });
    expect(useAssistant.getState().conversationId).toBe("c1");
    await useAssistant.getState().askNotebook("And in water?");
    expect(ipc.assistantAskNotebook.mock.calls[1]?.[0].conversationId).toBe("c1");
  });

  it("Verifier runs Claude Code with pinned context, streams, and reloads the history", async () => {
    let sink: (e: CliEvent) => void = () => undefined;
    ipc.assistantRun.mockImplementation(async (_req, onEvent) => { sink = onEvent; return 7; });
    await useAssistant.getState().load();
    useAssistant.setState({ mode: "verifier" });
    useAgentContext.setState({ chips: [{ target: { type: "note", id: "notes/waves" }, label: "Waves", estTokens: 0 }] });
    expect(await useAssistant.getState().runAgent("Check eq. 2")).toBe(true);
    expect(ipc.assistantRun.mock.calls[0]?.[0]).toMatchObject({ mode: "verifier", prompt: "Check eq. 2", chips: [{ label: "Waves" }] });
    expect(useAssistant.getState().pid).toBe(7);
    sink({ type: "agent", event: { type: "textDelta", text: "Correct [Source]" } });
    expect(useAssistant.getState().live?.text).toBe("Correct [Source]");
    ipc.assistantHistory.mockResolvedValue([{ mode: "verifier", role: "assistant", text: "Correct [Source]", at: 2, citations: [], agent: "claudeCode", failed: false }]);
    sink({ type: "exited", code: 0 });
    expect(useAssistant.getState().pid).toBeNull();
    await waitFor(() => expect(useAssistant.getState().turns).toHaveLength(1));
  });

  it("Editor runs mark file changes as the agent's until shortly after they end", async () => {
    let sink: (e: CliEvent) => void = () => undefined;
    ipc.assistantRun.mockImplementation(async (_req, onEvent) => { sink = onEvent; return 9; });
    await useAssistant.getState().load();
    useAssistant.setState({ mode: "editor" });
    expect(agentEditing()).toBe(false);
    await useAssistant.getState().runAgent("Add a summary");
    expect(agentEditing()).toBe(true);
    sink({ type: "exited", code: 0 });
    const ended = useAssistant.getState().editorEndedAt;
    expect(agentEditing(ended + 100)).toBe(true);
    expect(agentEditing(ended + AGENT_EDIT_GRACE_MS + 1)).toBe(false);
  });

  it("Antigravity requests are composed and typed into the terminal", async () => {
    ipc.assistantStatus.mockResolvedValue(status({ agent: "antigravity", agyAvailable: true, trusted: ["agy"] }));
    ipc.assistantCompose.mockResolvedValue("FULL PROMPT");
    await useAssistant.getState().load();
    useAssistant.setState({ mode: "verifier" });
    expect(await useAssistant.getState().runAgent("Check it")).toBe(true);
    expect(ipc.assistantRun).not.toHaveBeenCalled();
    expect(ipc.assistantRecord).toHaveBeenCalledWith("verifier", "Check it");
    expect(useAssistant.getState()).toMatchObject({ tab: "terminal", terminal: { templateId: "agy", input: "FULL PROMPT" } });
  });

  it("the panel switches modes, asks for trust and points unlinked workspaces to Settings", async () => {
    const user = userEvent.setup();
    ipc.assistantStatus.mockResolvedValue(status({ trusted: [] }));
    render(<AssistantPanel />);
    expect(await screen.findByRole("textbox", { name: "Message" })).toHaveAttribute("placeholder", expect.stringContaining("Physics"));
    await user.click(screen.getByRole("radio", { name: "Verifier" }));
    expect(await screen.findByText(/Allow Claude Code to run in this workspace/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
    await user.click(screen.getByRole("radio", { name: "NotebookLM" }));
    useNotebookLm.setState({ binding: { ...binding, notebookId: null } });
    expect(await screen.findByRole("button", { name: "Link a notebook in Settings" })).toBeInTheDocument();
  });
});

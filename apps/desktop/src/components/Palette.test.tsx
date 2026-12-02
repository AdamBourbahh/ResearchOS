import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { SearchHit } from "../bindings/SearchHit";

const searchQuery = vi.hoisted(() => vi.fn());
const noteRead = vi.hoisted(() => vi.fn());
const filesList = vi.hoisted(() => vi.fn());
const ws = vi.hoisted(() => ({ workspaceOpen: vi.fn(), workspaceList: vi.fn(), workspaceEvents: vi.fn(), indexStatus: vi.fn(), notesList: vi.fn() }));
vi.mock("../ipc/files", () => ({ filesList, filesTags: vi.fn().mockResolvedValue([]) }));
vi.mock("../ipc/search", () => ({ searchQuery }));
vi.mock("../ipc/notes", () => ({ noteRead, notesList: ws.notesList }));
vi.mock("../ipc/workspace", () => ({
  pickFolder: vi.fn(), workspaceList: ws.workspaceList, workspaceCurrent: vi.fn(), workspaceCreate: vi.fn(),
  workspaceOpen: ws.workspaceOpen, workspaceForget: vi.fn(), workspaceEvents: ws.workspaceEvents, indexStatus: ws.indexStatus,
  commandsRegister: vi.fn(), appReady: vi.fn(),
}));

import { useAgentContext } from "../stores/agentContext";
import { useFiles } from "../stores/files";
import { usePalette } from "../stores/palette";
import { usePanes } from "../stores/panes";
import { useSubjects } from "../stores/subjects";
import { useTheme } from "../stores/theme";
import { useWorkspace } from "../stores/workspace";
import { Palette } from "./Palette";

const HITS: SearchHit[] = [
  { kind: "note", refId: "lab/alpha", title: "Alpha notes", snippet: "about priors", titleMatches: [0, 1], score: 9, workspace: null },
  { kind: "note", refId: "lab/beta", title: "Beta", snippet: null, titleMatches: [], score: 8, workspace: null },
  { kind: "command", refId: "theme.toggle", title: "Toggle light/dark theme", snippet: null, titleMatches: [], score: 7, workspace: null },
];

describe("Palette", () => {
  beforeEach(() => {
    searchQuery.mockReset().mockResolvedValue(HITS);
    noteRead.mockReset().mockImplementation(async (id: string) => ({ id, title: id, path: `${id}.md`, text: "body", mtime: 1 }));
    usePalette.setState({ open: false, query: "", hits: [], selected: 0 });
    usePanes.getState().reset();
    useTheme.setState({ theme: "dark" });
    useAgentContext.setState({ chips: [] });
  });

  it("Ctrl+Enter pins the selected result to the agent context instead of opening it", async () => {
    const user = userEvent.setup();
    render(<Palette />);
    usePalette.getState().show();
    await screen.findByText("Commands");
    await user.keyboard("{ArrowDown}{Control>}{Enter}{/Control}");
    await waitFor(() => expect(useAgentContext.getState().chips).toHaveLength(1));
    expect(useAgentContext.getState().chips[0]?.target).toEqual({ type: "note", id: "lab/beta" });
    expect(noteRead).not.toHaveBeenCalled();
  });

  it("shows agent pin controls and their shortcut hint", async () => {
    render(<Palette />);
    usePalette.getState().show();
    await screen.findByRole("listbox");
    await screen.findByText("Commands");
    expect(screen.getAllByRole("button", { name: /pin.+agent/i })).toHaveLength(2);
    expect(screen.getByText(/pin to agent/i)).toBeInTheDocument();
  });

  it("opens, groups results by kind and highlights title matches", async () => {
    render(<Palette />);
    usePalette.getState().show();
    expect(await screen.findByText("Notes")).toBeInTheDocument();
    expect(screen.getByText("Commands")).toBeInTheDocument();
    const marks = document.querySelectorAll("mark");
    expect(marks).toHaveLength(1);
    expect(marks[0]?.textContent).toBe("Al");
    expect(screen.getByText("about priors")).toBeInTheDocument();
  });

  it("Enter on a note opens it in the focused pane and closes the palette", async () => {
    const user = userEvent.setup();
    render(<Palette />);
    usePalette.getState().show();
    await screen.findByText("Commands");
    await user.keyboard("{ArrowDown}{Enter}");
    await waitFor(() => expect(usePalette.getState().open).toBe(false));
    const s = usePanes.getState();
    expect(s.root.type === "leaf" && s.root.content).toEqual({ kind: "note", id: "lab/beta" });
    expect(noteRead).toHaveBeenCalledWith("lab/beta");
  });

  it("Enter on a command runs it", async () => {
    const user = userEvent.setup();
    render(<Palette />);
    usePalette.getState().show();
    await screen.findByText("Commands");
    await user.keyboard("{ArrowUp}{Enter}");
    await waitFor(() => expect(useTheme.getState().theme).toBe("light"));
  });

  it("a file hit opens the Files pane and selects that path, without a pin button", async () => {
    const file = { path: "papers/a.pdf", name: "a.pdf", kind: "pdf", size: 1, modified: 0, tags: [], children: null };
    filesList.mockImplementation(async (q: { kinds: string[] }) => (q.kinds.includes("folder") ? [] : [file]));
    searchQuery.mockResolvedValue([{ kind: "note", refId: "file:papers/a.pdf", title: "a.pdf", snippet: null, titleMatches: [], score: 9 }]);
    const user = userEvent.setup();
    render(<Palette />);
    usePalette.getState().show();
    expect(await screen.findByText("Files")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /pin/i })).toBeNull();
    await user.keyboard("{Enter}");
    await waitFor(() => expect(usePalette.getState().open).toBe(false));
    const root = usePanes.getState().root;
    expect(root.type === "leaf" && root.content).toEqual({ kind: "files" });
    await waitFor(() => expect([...useFiles.getState().sel.selected]).toEqual(["papers/a.pdf"]));
    expect(useFiles.getState().folder).toBe("papers");
    expect(noteRead).not.toHaveBeenCalled();
  });

  it("searches the whole library and opens a note of another subject in its workspace", async () => {
    const physics = { id: "physics-1", name: "Physics", kind: "course" as const, subject: "Physics", root: "/lib/Physics", lastOpened: 0, available: true };
    const opened = { id: "physics-1", root: "/lib/Physics", config: { version: 1, name: "Physics", kind: "course" as const, subject: "Physics", gitRepo: null, agentRules: { systemPrompt: null, allowWriteTools: false, denyPaths: [] }, env: {} }, lastOpened: 1 };
    useWorkspace.setState({ recents: [physics], current: null });
    useSubjects.setState({ subjects: [{ name: "Physics", color: "#5db5e8" }], groups: [], loaded: true });
    ws.workspaceOpen.mockResolvedValue(opened);
    ws.workspaceList.mockResolvedValue([physics]);
    ws.workspaceEvents.mockResolvedValue(undefined);
    ws.indexStatus.mockResolvedValue(null);
    ws.notesList.mockResolvedValue([]);
    searchQuery.mockResolvedValue([{ kind: "note", refId: "notes/waves", title: "Waves", snippet: null, titleMatches: [], score: 9, workspace: "physics-1" }]);
    const user = userEvent.setup();
    render(<Palette />);
    usePalette.getState().show();
    await user.keyboard("waves");
    await waitFor(() => expect(searchQuery).toHaveBeenLastCalledWith(expect.objectContaining({ text: "waves" }), "library"));
    expect(await screen.findByText("Physics")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /pin/i })).toBeNull();
    await user.keyboard("{Enter}");
    await waitFor(() => expect(ws.workspaceOpen).toHaveBeenCalledWith("/lib/Physics"));
    await waitFor(() => {
      const root = usePanes.getState().root;
      expect(root.type === "leaf" && root.content).toEqual({ kind: "note", id: "notes/waves" });
    });
    expect(useWorkspace.getState().current?.id).toBe("physics-1");
  });

  it("Escape closes", async () => {
    const user = userEvent.setup();
    render(<Palette />);
    usePalette.getState().show();
    await screen.findByRole("dialog");
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });
});

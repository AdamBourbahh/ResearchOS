import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

const noteCreate = vi.hoisted(() => vi.fn());
const notesList = vi.hoisted(() => vi.fn());
vi.mock("../ipc/notes", () => ({ noteCreate, notesList, noteRead: vi.fn(), noteResolve: vi.fn(), noteWrite: vi.fn() }));
vi.mock("../ipc/workspace", () => ({
  pickFolder: vi.fn(), workspaceList: vi.fn(), workspaceCurrent: vi.fn(), workspaceCreate: vi.fn(),
  workspaceOpen: vi.fn(), workspaceForget: vi.fn(), workspaceEvents: vi.fn(), indexStatus: vi.fn(),
  commandsRegister: vi.fn(), appReady: vi.fn(),
}));

import { runCommand } from "../actions";
import { usePanes } from "../stores/panes";
import { useToasts } from "../stores/toast";
import { useUi } from "../stores/ui";
import { useWorkspace } from "../stores/workspace";
import { NewNotePrompt } from "./NewNotePrompt";

describe("NewNotePrompt", () => {
  beforeEach(() => {
    noteCreate.mockReset().mockImplementation(async (c: { title: string }) => ({ id: `notes/${c.title}`, title: c.title, path: `notes/${c.title}.md`, text: `# ${c.title}\n`, mtime: 4 }));
    notesList.mockReset().mockResolvedValue([]);
    usePanes.getState().reset();
    useToasts.setState({ toasts: [] });
    useUi.setState({ newNoteOpen: false });
    useWorkspace.setState({ current: { id: "w" } as never });
  });

  it("Ctrl+N command opens the prompt", async () => {
    render(<NewNotePrompt />);
    expect(screen.queryByRole("dialog")).toBeNull();
    runCommand("note.new");
    expect(await screen.findByRole("dialog", { name: "New note" })).toBeInTheDocument();
  });

  it("Enter creates the note, opens it in the focused pane with the cursor at the end, and closes", async () => {
    const user = userEvent.setup();
    render(<NewNotePrompt />);
    useUi.getState().setNewNoteOpen(true);
    await user.type(await screen.findByLabelText("Note title"), "  My idea ");
    await user.keyboard("{Enter}");
    await waitFor(() => expect(useUi.getState().newNoteOpen).toBe(false));
    expect(noteCreate).toHaveBeenCalledWith({ title: "My idea", folder: null });
    const s = usePanes.getState();
    expect(s.root.type === "leaf" && s.root.content).toEqual({ kind: "note", id: "notes/My idea" });
    expect(s.contents["notes/My idea"]?.mtime).toBe(4);
    expect(s.reveal).toMatchObject({ noteId: "notes/My idea", at: "end" });
    expect(notesList).toHaveBeenCalled();
  });

  it("ignores an empty title and closes on Escape", async () => {
    const user = userEvent.setup();
    render(<NewNotePrompt />);
    useUi.getState().setNewNoteOpen(true);
    await screen.findByLabelText("Note title");
    await user.keyboard("{Enter}");
    expect(noteCreate).not.toHaveBeenCalled();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("keeps the prompt open and reports the error when creation fails", async () => {
    noteCreate.mockRejectedValueOnce({ code: "invalidInput", message: "title is empty after cleaning" });
    const user = userEvent.setup();
    render(<NewNotePrompt />);
    useUi.getState().setNewNoteOpen(true);
    await user.type(await screen.findByLabelText("Note title"), "???");
    await user.keyboard("{Enter}");
    await waitFor(() => expect(useToasts.getState().toasts).toHaveLength(1));
    expect(useToasts.getState().toasts[0]).toMatchObject({ tone: "error", code: "invalidInput" });
    expect(screen.getByRole("dialog")).toBeInTheDocument();
  });
});

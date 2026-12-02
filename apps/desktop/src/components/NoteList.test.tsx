import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const notesIpc = vi.hoisted(() => ({ noteFolders: vi.fn(), noteFolderCreate: vi.fn(), noteRead: vi.fn(), notesList: vi.fn() }));
const filesIpc = vi.hoisted(() => ({ filesTree: vi.fn(), filesReveal: vi.fn(), filesOpenExternal: vi.fn() }));
vi.mock("../ipc/notes", () => notesIpc);
vi.mock("../ipc/files", () => filesIpc);
vi.mock("@tanstack/react-virtual", () => ({
  useVirtualizer: ({ count }: { count: number }) => ({
    getTotalSize: () => count * 30,
    getVirtualItems: () => Array.from({ length: count }, (_, index) => ({ index, key: index, start: index * 30, size: 30 })),
    scrollToIndex: vi.fn(),
  }),
}));

import { findLeaf } from "../lib/paneTree";
import { usePanes } from "../stores/panes";
import { useUi } from "../stores/ui";
import { useWorkspace } from "../stores/workspace";
import { NoteList } from "./NoteList";

const png = { path: "P2/DFD/level0.png", name: "level0.png", kind: "image", size: 10, modified: 0, tags: [], children: null };

describe("NoteList", () => {
  beforeEach(() => {
    Object.values(notesIpc).forEach((f) => f.mockReset());
    Object.values(filesIpc).forEach((f) => f.mockReset());
    localStorage.clear();
    usePanes.getState().reset();
    useUi.setState({ noteFolder: "P2/DFD", reading: {} });
    notesIpc.noteFolders.mockResolvedValue(["P2", "P2/DFD"]);
    filesIpc.filesTree.mockResolvedValue([png]);
    filesIpc.filesReveal.mockResolvedValue(undefined);
    useWorkspace.setState({ notes: [{ id: "P2/DFD/notes", title: "Notes", path: "P2/DFD/notes.md", updated: 0, tags: [] } as never] });
  });

  it("shows images next to the notes, opens them in the viewer and shows them in their folder", async () => {
    render(<NoteList />);
    const tree = screen.getByRole("tree", { name: "Workspace notes" });
    const row = await within(tree).findByText("level0.png");
    fireEvent.click(row);
    const focused = findLeaf(usePanes.getState(), usePanes.getState().focusedId)?.content;
    expect(focused).toEqual({ kind: "file", path: "P2/DFD/level0.png", fileKind: "image" });

    fireEvent.contextMenu(row);
    fireEvent.click(screen.getByRole("menuitem", { name: /Show in folder/ }));
    expect(filesIpc.filesReveal).toHaveBeenCalledWith("P2/DFD/level0.png");

    fireEvent.contextMenu(within(tree).getByText("DFD"));
    fireEvent.click(screen.getByRole("menuitem", { name: /Show in folder/ }));
    expect(filesIpc.filesReveal).toHaveBeenLastCalledWith("P2/DFD");
  });

  it("hides other files when All files is turned off, and remembers it", async () => {
    render(<NoteList />);
    const tree = screen.getByRole("tree", { name: "Workspace notes" });
    await within(tree).findByText("level0.png");
    fireEvent.click(screen.getByRole("button", { name: "All files" }));
    await waitFor(() => expect(within(tree).queryByText("level0.png")).not.toBeInTheDocument());
    expect(within(tree).getByText("notes.md")).toBeInTheDocument();
    expect(localStorage.getItem("ros.noteTree.allFiles")).toBe("0");
  });
});

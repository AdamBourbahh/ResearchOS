import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

const lib = vi.hoisted(() => ({
  libraryInfo: vi.fn(), librarySetRoot: vi.fn(), libraryConflicts: vi.fn(), libraryReveal: vi.fn(), workspaceMoveToLibrary: vi.fn(),
}));
vi.mock("../ipc/library", () => lib);
vi.mock("../ipc/workspace", () => ({ pickFolder: vi.fn().mockResolvedValue("/data/Sync/ALL-IN-ONE"), workspaceList: vi.fn().mockResolvedValue([]) }));

import { LibraryPanel } from "./LibraryPanel";

describe("LibraryPanel", () => {
  beforeEach(() => {
    Object.values(lib).forEach((f) => f.mockReset());
    lib.libraryInfo.mockResolvedValue({ root: "/home/adam/ALL-IN-ONE", outside: [] });
    lib.libraryReveal.mockResolvedValue(undefined);
  });

  it("shows the folder, opens it and changes it", async () => {
    const user = userEvent.setup();
    lib.librarySetRoot.mockResolvedValue({ root: "/data/Sync/ALL-IN-ONE", outside: [] });
    render(<LibraryPanel />);
    expect(await screen.findByText("/home/adam/ALL-IN-ONE")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Open folder" }));
    expect(lib.libraryReveal).toHaveBeenCalledWith("");
    await user.click(screen.getByRole("button", { name: "Change…" }));
    await waitFor(() => expect(lib.librarySetRoot).toHaveBeenCalledWith("/data/Sync/ALL-IN-ONE"));
    expect(await screen.findByText("/data/Sync/ALL-IN-ONE")).toBeInTheDocument();
    expect(screen.getByText("How to sync this folder between devices")).toBeInTheDocument();
  });

  it("lists conflict copies and reveals them", async () => {
    const user = userEvent.setup();
    lib.libraryConflicts.mockResolvedValueOnce([]).mockResolvedValueOnce([
      { path: "/home/adam/ALL-IN-ONE/Thesis/notes/a.sync-conflict-20261202-031500-ABCDEFG.md", relative: "Thesis/notes/a.sync-conflict-20261202-031500-ABCDEFG.md", tool: "syncthing" },
    ]);
    render(<LibraryPanel />);
    await user.click(await screen.findByRole("button", { name: "Check for sync conflicts" }));
    expect(await screen.findByText("No conflict copies found.")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Check for sync conflicts" }));
    const list = await screen.findByRole("list", { name: "Conflict copies" });
    expect(within(list).getByText("Syncthing")).toBeInTheDocument();
    await user.click(within(list).getByRole("button", { name: "Show" }));
    expect(lib.libraryReveal).toHaveBeenCalledWith("/home/adam/ALL-IN-ONE/Thesis/notes/a.sync-conflict-20261202-031500-ABCDEFG.md");
  });

  it("compact mode only shows the path and move offers", async () => {
    render(<LibraryPanel compact />);
    expect(await screen.findByText("/home/adam/ALL-IN-ONE")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Change…" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Check for sync conflicts" })).not.toBeInTheDocument();
  });
});

import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { WorkspaceSummary } from "../bindings/WorkspaceSummary";

const ipc = vi.hoisted(() => ({
  pickFolder: vi.fn(), workspaceList: vi.fn(), workspaceCurrent: vi.fn(), workspaceCreate: vi.fn(),
  workspaceOpen: vi.fn(), workspaceForget: vi.fn(), workspaceEvents: vi.fn(), indexStatus: vi.fn(),
  commandsRegister: vi.fn(), appReady: vi.fn(),
}));
vi.mock("../ipc/workspace", () => ipc);
const lib = vi.hoisted(() => ({
  libraryInfo: vi.fn(), librarySetRoot: vi.fn(), libraryConflicts: vi.fn(), libraryReveal: vi.fn(), workspaceMoveToLibrary: vi.fn(),
}));
vi.mock("../ipc/library", () => lib);
vi.mock("../ipc/notes", () => ({ notesList: vi.fn().mockResolvedValue([]), noteRead: vi.fn() }));
vi.mock("../ipc/search", () => ({ searchQuery: vi.fn() }));

import { useWorkspace } from "../stores/workspace";
import { useUi } from "../stores/ui";
import { Welcome } from "./Welcome";

const ws = (o: Partial<WorkspaceSummary>): WorkspaceSummary => ({
  id: "lab", name: "Lab", kind: "research", subject: null, root: "C:/lab", lastOpened: Date.now(), available: true, ...o,
});
const created = { id: "new", root: "C:/work/proj", config: { name: "Proj", kind: "project" }, lastOpened: 0 };

describe("Welcome", () => {
  beforeEach(() => {
    Object.values(ipc).forEach((f) => f.mockReset());
    Object.values(lib).forEach((f) => f.mockReset());
    lib.libraryInfo.mockResolvedValue({ root: "/home/adam/ALL-IN-ONE", outside: [] });
    ipc.workspaceList.mockResolvedValue([]);
    ipc.workspaceEvents.mockResolvedValue(undefined);
    ipc.indexStatus.mockResolvedValue({ files: 0, notes: 0, indexed: 0, removed: 0, elapsedMs: 0 });
    useWorkspace.setState({ current: null, recents: [ws({}), ws({ id: "gone", name: "Gone", root: "C:/gone", available: false })], booted: true });
    useUi.setState({ welcomeOpen: false });
  });

  it("leads with open and create, with unavailable folders in the full list", async () => {
    const user = userEvent.setup();
    render(<Welcome />);
    expect(screen.getByRole("button", { name: "Open workspace…" })).toBeVisible();
    expect(screen.getByRole("button", { name: "New workspace" })).toBeVisible();
    expect(screen.queryByLabelText("Folder")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open Lab" })).toBeEnabled();
    expect(screen.queryByRole("button", { name: "Open Gone" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "View all (2)" }));
    expect(screen.getByRole("button", { name: "Open Gone" })).toBeDisabled();
  });

  it("forgets a recent workspace", async () => {
    const user = userEvent.setup();
    ipc.workspaceForget.mockResolvedValue(true);
    render(<Welcome />);
    await user.click(screen.getByRole("button", { name: "View all (2)" }));
    await user.click(screen.getByRole("button", { name: "Forget Gone" }));
    expect(ipc.workspaceForget).toHaveBeenCalledWith("gone");
  });

  it("opens a folder chosen from the primary action", async () => {
    const user = userEvent.setup();
    ipc.pickFolder.mockResolvedValue("C:/chosen");
    ipc.workspaceOpen.mockResolvedValue(created);
    render(<Welcome />);
    await user.click(screen.getByRole("button", { name: "Open workspace…" }));
    await waitFor(() => expect(ipc.workspaceOpen).toHaveBeenCalledWith("C:/chosen"));
  });

  it("opens a recent with the keyboard and skips an unavailable folder", async () => {
    const user = userEvent.setup();
    ipc.workspaceOpen.mockResolvedValue(created);
    useWorkspace.setState(({ recents }) => ({ recents: [...recents, ws({ id: "course", name: "Course", root: "C:/course" })] }));
    render(<Welcome />);
    await user.click(screen.getByRole("button", { name: "View all (3)" }));
    screen.getByRole("button", { name: "Open Lab" }).focus();
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("button", { name: "Open Course" })).toHaveFocus();
    await user.keyboard("{ArrowUp}{Enter}");
    await waitFor(() => expect(ipc.workspaceOpen).toHaveBeenCalledWith("C:/lab"));
  });

  it("creates a workspace in the library from just a name and kind", async () => {
    const user = userEvent.setup();
    ipc.workspaceCreate.mockResolvedValue(created);
    render(<Welcome />);
    await user.click(screen.getByRole("button", { name: "New workspace" }));
    const create = screen.getByRole("button", { name: "Create workspace" });
    expect(create).toBeDisabled();
    await user.type(screen.getByLabelText("Name"), "Thesis");
    expect(await screen.findByTestId("workspace-location")).toHaveTextContent("/home/adam/ALL-IN-ONE/Thesis");
    await user.click(screen.getByRole("radio", { name: "project" }));
    await user.click(create);
    await waitFor(() => expect(ipc.workspaceCreate).toHaveBeenCalledWith({ root: null, name: "Thesis", kind: "project" }));
  });

  it("creates a workspace from a picked folder outside the library, with a warning", async () => {
    const user = userEvent.setup();
    ipc.pickFolder.mockResolvedValue("C:/work/proj");
    ipc.workspaceCreate.mockResolvedValue(created);
    render(<Welcome />);
    await user.click(screen.getByRole("button", { name: "New workspace" }));
    const create = screen.getByRole("button", { name: "Create workspace" });
    await user.click(screen.getByRole("button", { name: /Choose another folder/ }));
    expect(screen.getByText(/Outside the library this workspace will not sync/)).toBeInTheDocument();
    expect(screen.getByLabelText("Name")).toHaveValue("proj");
    await user.click(screen.getByRole("radio", { name: "project" }));
    await user.click(create);
    await waitFor(() => expect(ipc.workspaceCreate).toHaveBeenCalledWith({ root: "C:/work/proj", name: "proj", kind: "project" }));
    expect(ipc.workspaceEvents).toHaveBeenCalled();
  });

  it("offers to move workspaces outside the library into it", async () => {
    const user = userEvent.setup();
    const old = ws({ id: "old", name: "Old thesis", root: "/home/adam/Documents/old" });
    lib.libraryInfo.mockResolvedValueOnce({ root: "/home/adam/ALL-IN-ONE", outside: [old, ws({ id: "inbox", name: "Inbox", kind: "general", root: "/x/Inbox" })] });
    lib.workspaceMoveToLibrary.mockResolvedValue({ id: "moved", root: "/home/adam/ALL-IN-ONE/old", config: { name: "Old thesis", kind: "research" }, lastOpened: 1 });
    render(<Welcome />);
    const panel = await screen.findByRole("region", { name: "Workspaces outside the library" });
    expect(panel).toHaveTextContent("1 workspace is outside the library");
    expect(panel).not.toHaveTextContent("Inbox");
    await user.click(screen.getByRole("button", { name: "Move into library" }));
    await user.click(screen.getByRole("button", { name: "Confirm move" }));
    await waitFor(() => expect(lib.workspaceMoveToLibrary).toHaveBeenCalledWith("old"));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Workspaces outside the library" })).not.toBeInTheDocument());
    expect(ipc.workspaceList).toHaveBeenCalled();
  });

  it("segmented control moves with arrow keys", async () => {
    const user = userEvent.setup();
    render(<Welcome />);
    await user.click(screen.getByRole("button", { name: "New workspace" }));
    screen.getByRole("radio", { name: "research" }).focus();
    await user.keyboard("{ArrowRight}");
    expect(screen.getByRole("radio", { name: "project" })).toHaveAttribute("aria-checked", "true");
  });

  it("limits the opening list and searches the complete history by location", async () => {
    const user = userEvent.setup();
    const items = Array.from({ length: 8 }, (_, i) => ws({ id: `w${i}`, name: `Workspace ${i}`, root: `C:/research/year/${2020 + i}/work` }));
    useWorkspace.setState({ recents: items });
    render(<Welcome />);
    expect(screen.getAllByRole("button", { name: /^Open Workspace \d+$/ })).toHaveLength(5);
    await user.click(screen.getByRole("button", { name: "View all (8)" }));
    const search = screen.getByRole("searchbox", { name: "Search workspaces" });
    expect(search).toHaveFocus();
    await user.type(search, "2027");
    expect(screen.getByRole("button", { name: "Open Workspace 7" })).toBeVisible();
    expect(screen.getAllByRole("button", { name: /^Open Workspace \d+$/ })).toHaveLength(1);
    await user.click(screen.getByRole("button", { name: "Show fewer" }));
    expect(screen.getAllByRole("button", { name: /^Open Workspace \d+$/ })).toHaveLength(5);
  });

  it("returns focus to New workspace when creation is canceled", async () => {
    const user = userEvent.setup();
    render(<Welcome />);
    await user.click(screen.getByRole("button", { name: "New workspace" }));
    expect(screen.getByLabelText("Name")).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("button", { name: "New workspace" })).toHaveFocus();
  });
});

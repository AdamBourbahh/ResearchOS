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
vi.mock("../ipc/notes", () => ({ notesList: vi.fn().mockResolvedValue([]), noteRead: vi.fn() }));
vi.mock("../ipc/search", () => ({ searchQuery: vi.fn() }));

import { useWorkspace } from "../stores/workspace";
import { Welcome } from "./Welcome";

const ws = (o: Partial<WorkspaceSummary>): WorkspaceSummary => ({
  id: "lab", name: "Lab", kind: "research", root: "C:/lab", lastOpened: Date.now(), available: true, ...o,
});
const created = { id: "new", root: "C:/work/proj", config: { name: "Proj", kind: "project" }, lastOpened: 0 };

describe("Welcome", () => {
  beforeEach(() => {
    Object.values(ipc).forEach((f) => f.mockReset());
    ipc.workspaceList.mockResolvedValue([]);
    ipc.workspaceEvents.mockResolvedValue(undefined);
    ipc.indexStatus.mockResolvedValue({ files: 0, notes: 0, indexed: 0, removed: 0, elapsedMs: 0 });
    useWorkspace.setState({ current: null, recents: [ws({}), ws({ id: "gone", name: "Gone", root: "C:/gone", available: false })], booted: true });
  });

  it("lists recents and dims unavailable ones", () => {
    render(<Welcome />);
    const options = screen.getAllByRole("option");
    expect(options).toHaveLength(2);
    expect(options[0]).not.toHaveClass("opacity-50");
    expect(options[1]).toHaveClass("opacity-50");
    expect(options[1]).toHaveAttribute("aria-disabled", "true");
  });

  it("forgets a recent workspace", async () => {
    const user = userEvent.setup();
    ipc.workspaceForget.mockResolvedValue(true);
    render(<Welcome />);
    await user.click(screen.getByRole("button", { name: "Forget Gone" }));
    expect(ipc.workspaceForget).toHaveBeenCalledWith("gone");
  });

  it("opens a recent with the keyboard and never opens an unavailable one", async () => {
    const user = userEvent.setup();
    ipc.workspaceOpen.mockResolvedValue(created);
    render(<Welcome />);
    screen.getByRole("listbox", { name: "Recent workspaces" }).focus();
    await user.keyboard("{ArrowDown}{Enter}");
    expect(ipc.workspaceOpen).not.toHaveBeenCalled();
    await user.keyboard("{ArrowUp}{Enter}");
    await waitFor(() => expect(ipc.workspaceOpen).toHaveBeenCalledWith("C:/lab"));
  });

  it("creates a workspace from the picked folder, default name and chosen kind", async () => {
    const user = userEvent.setup();
    ipc.pickFolder.mockResolvedValue("C:/work/proj");
    ipc.workspaceCreate.mockResolvedValue(created);
    render(<Welcome />);
    const create = screen.getByRole("button", { name: "Create workspace" });
    expect(create).toBeDisabled();
    await user.click(screen.getByRole("button", { name: /Browse/ }));
    expect(screen.getByLabelText("Name")).toHaveValue("proj");
    await user.click(screen.getByRole("radio", { name: "project" }));
    await user.click(create);
    await waitFor(() => expect(ipc.workspaceCreate).toHaveBeenCalledWith({ root: "C:/work/proj", name: "proj", kind: "project" }));
    expect(ipc.workspaceEvents).toHaveBeenCalled();
  });

  it("segmented control moves with arrow keys", async () => {
    const user = userEvent.setup();
    render(<Welcome />);
    screen.getByRole("radio", { name: "research" }).focus();
    await user.keyboard("{ArrowRight}");
    expect(screen.getByRole("radio", { name: "project" })).toHaveAttribute("aria-checked", "true");
  });
});
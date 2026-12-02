import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const ipc = vi.hoisted(() => ({ plannerTaskUpsert: vi.fn(), plannerTaskSetStatus: vi.fn(), plannerSubjects: vi.fn(), plannerCatalog: vi.fn(), plannerCatalogSave: vi.fn() }));
vi.mock("../../ipc/planner", () => ipc);
const links = vi.hoisted(() => ({ completeLinks: vi.fn() }));
vi.mock("../../ipc/links", () => links);
vi.mock("../../ipc/notes", () => ({ noteRead: vi.fn().mockResolvedValue({ id: "tasks/essay", title: "Essay", path: "tasks/essay.md", text: "", mtime: 1 }), notesList: vi.fn() }));
vi.mock("../../ipc/workspace", () => ({ workspaceList: vi.fn(), workspaceCurrent: vi.fn(), workspaceEvents: vi.fn(), indexStatus: vi.fn(), workspaceCreate: vi.fn(), workspaceOpen: vi.fn(), workspaceForget: vi.fn(), pickFolder: vi.fn(), commandsRegister: vi.fn(), appReady: vi.fn() }));

import { task } from "../../lib/planner/fixtures";
import { usePanes } from "../../stores/panes";
import { useSubjects } from "../../stores/subjects";
import { useToasts } from "../../stores/toast";
import { useWorkspace } from "../../stores/workspace";
import { TaskDrawer } from "./TaskDrawer";

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  ipc.plannerCatalog.mockResolvedValue({ subjects: [], groups: [] });
  links.completeLinks.mockReset().mockResolvedValue([]);
  ipc.plannerTaskUpsert.mockImplementation(async (_w: unknown, u: { title: string | null }) => task({ title: u.title ?? "Essay" }));
  ipc.plannerTaskSetStatus.mockResolvedValue(task());
  useToasts.setState({ toasts: [] });
  useSubjects.setState({ subjects: [{ name: "History", color: "#9a8cff" }, { name: "Maths", color: "#5db5e8" }], loaded: true });
  useWorkspace.setState({ current: { id: "w1" } as never, recents: [] });
  usePanes.getState().reset();
});

describe("task drawer", () => {
  it("saves only what changed, for the task's own workspace, with its mtime", async () => {
    const onClose = vi.fn();
    render(<TaskDrawer task={task()} onClose={onClose} />);
    const save = screen.getByRole("button", { name: "Save changes" });
    expect(save).toBeDisabled();
    fireEvent.change(screen.getByLabelText("Title"), { target: { value: "Essay final" } });
    fireEvent.change(screen.getByLabelText("Priority"), { target: { value: "urgent" } });
    fireEvent.change(screen.getByLabelText("Due date"), { target: { value: "" } });
    fireEvent.change(screen.getByLabelText("Subject"), { target: { value: "Maths" } });
    fireEvent.click(save);
    await waitFor(() => expect(ipc.plannerTaskUpsert).toHaveBeenCalledTimes(1));
    expect(ipc.plannerTaskUpsert).toHaveBeenCalledWith("w1", expect.objectContaining({
      id: "tasks/essay", title: "Essay final", priority: "urgent", due: "", subject: "Maths", baseMtime: 42,
      kind: null, dueTime: null, estimateMin: null, checklist: null, body: null, status: null,
    }));
    await waitFor(() => expect(useToasts.getState().toasts[0]?.message).toContain("Saved"));
  });

  it("creates a task in the active workspace and closes", async () => {
    const onClose = vi.fn();
    render(<TaskDrawer task={null} onClose={onClose} />);
    expect(screen.getByRole("button", { name: "Create task" })).toBeDisabled();
    fireEvent.change(screen.getByLabelText("Title"), { target: { value: "Read chapter 4" } });
    fireEvent.click(screen.getByRole("radio", { name: "exam" }));
    fireEvent.change(screen.getByLabelText("Due date"), { target: { value: "2025-04-01" } });
    fireEvent.change(screen.getByLabelText("Estimate (min)"), { target: { value: "30" } });
    fireEvent.change(screen.getByLabelText("Notes"), { target: { value: "pages 10-40" } });
    fireEvent.click(screen.getByRole("button", { name: "Create task" }));
    await waitFor(() => expect(ipc.plannerTaskUpsert).toHaveBeenCalledWith(null, expect.objectContaining({
      id: null, title: "Read chapter 4", kind: "exam", due: "2025-04-01", estimateMin: 30, body: "pages 10-40", baseMtime: null,
    })));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
  });

  it("edits the checklist: add, reorder, link to a task through link completion", async () => {
    links.completeLinks.mockResolvedValue([{ kind: "note", label: "Read paper", detail: "tasks/read-paper.md", insert: "Read paper", score: 1 }]);
    render(<TaskDrawer task={task({ checklist: [{ text: "Outline", done: false, link: null }, { text: "Draft", done: false, link: null }] })} onClose={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Move item 2 up" }));
    expect((screen.getByLabelText("Checklist item 1") as HTMLInputElement).value).toBe("Draft");
    fireEvent.change(screen.getByLabelText("New checklist item"), { target: { value: "Cite sources" } });
    fireEvent.click(screen.getByRole("button", { name: "Add checklist item" }));
    fireEvent.click(screen.getByRole("button", { name: "Link item 3 to a task" }));
    fireEvent.change(screen.getByLabelText("Find a task or note to link"), { target: { value: "read" } });
    fireEvent.click(await screen.findByRole("button", { name: /Read paper/ }));
    expect(links.completeLinks).toHaveBeenCalledWith({ kind: "note", prefix: "read", limit: 6 });
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
    await waitFor(() => expect(ipc.plannerTaskUpsert).toHaveBeenCalled());
    expect(ipc.plannerTaskUpsert.mock.calls[0]?.[1].checklist).toEqual([
      { text: "Draft", done: false, link: null }, { text: "Outline", done: false, link: null }, { text: "Cite sources", done: false, link: "tasks/read-paper" },
    ]);
  });

  it("complete and discard use the status command and close", async () => {
    const onClose = vi.fn();
    render(<TaskDrawer task={task()} onClose={onClose} />);
    fireEvent.click(screen.getByRole("button", { name: "Complete" }));
    await waitFor(() => expect(ipc.plannerTaskSetStatus).toHaveBeenCalledWith("w1", "tasks/essay", "done"));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    fireEvent.click(screen.getByRole("button", { name: "Discard" }));
    await waitFor(() => expect(ipc.plannerTaskSetStatus).toHaveBeenLastCalledWith("w1", "tasks/essay", "discarded"));
  });

  it("Open as note opens the task file; it is disabled for another workspace", async () => {
    const { unmount } = render(<TaskDrawer task={task()} onClose={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Open as note" }));
    await waitFor(() => {
      const s = usePanes.getState();
      expect(s.root.type === "leaf" && s.root.content).toEqual({ kind: "note", id: "tasks/essay" });
    });
    unmount();
    render(<TaskDrawer task={task({ workspace: "w9" })} onClose={vi.fn()} />);
    expect(screen.getByRole("button", { name: "Open as note" })).toBeDisabled();
  });

  it("explains a conflict instead of overwriting", async () => {
    ipc.plannerTaskUpsert.mockRejectedValue({ code: "conflict", message: "changed" });
    render(<TaskDrawer task={task()} onClose={vi.fn()} />);
    fireEvent.change(screen.getByLabelText("Title"), { target: { value: "x" } });
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
    await waitFor(() => expect(useToasts.getState().toasts[0]?.message).toContain("changed on disk"));
    const drawer = screen.getByRole("complementary", { name: "Edit task" });
    expect(within(drawer).getByRole("button", { name: "Save changes" })).not.toBeDisabled();
  });
});

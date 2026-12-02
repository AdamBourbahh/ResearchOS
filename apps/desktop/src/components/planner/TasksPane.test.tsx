import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { TaskBucket } from "../../bindings/TaskBucket";

const ipc = vi.hoisted(() => ({ plannerTasks: vi.fn(), plannerSubjects: vi.fn(), plannerCatalog: vi.fn(), plannerCatalogSave: vi.fn(), plannerQuickParse: vi.fn(), plannerQuickAdd: vi.fn(), plannerTaskSetStatus: vi.fn(), plannerTaskUpsert: vi.fn() }));
vi.mock("../../ipc/planner", () => ipc);
vi.mock("../../ipc/links", () => ({ completeLinks: vi.fn().mockResolvedValue([]) }));
vi.mock("../../ipc/notes", () => ({ noteRead: vi.fn(), notesList: vi.fn() }));
vi.mock("../../ipc/workspace", () => ({ workspaceList: vi.fn(), workspaceCurrent: vi.fn(), workspaceEvents: vi.fn(), indexStatus: vi.fn(), workspaceCreate: vi.fn(), workspaceOpen: vi.fn(), workspaceForget: vi.fn(), pickFolder: vi.fn(), commandsRegister: vi.fn(), appReady: vi.fn() }));

// jsdom has no layout; give the scroll container a size so the virtualizer renders rows.
Object.defineProperty(HTMLElement.prototype, "clientHeight", { configurable: true, get: () => 600 });
Object.defineProperty(HTMLElement.prototype, "clientWidth", { configurable: true, get: () => 800 });

import { task } from "../../lib/planner/fixtures";
import { SEARCH_DEBOUNCE_MS, useTasks } from "../../stores/tasks";
import { useSubjects } from "../../stores/subjects";
import { useToasts } from "../../stores/toast";
import { useWorkspace } from "../../stores/workspace";
import { flatten } from "./TaskGroups";
import TasksPane from "./TasksPane";

const buckets = (n = 2): TaskBucket[] => [
  { group: "overdue", tasks: [task({ id: "t/late", title: "Late report", due: "2000-01-01" })] },
  { group: "next7Days", tasks: Array.from({ length: n }, (_, i) => task({ id: `t/n${i}`, title: `Task ${i}` })) },
];

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  ipc.plannerTasks.mockResolvedValue(buckets());
  ipc.plannerSubjects.mockResolvedValue([{ name: "History", color: "#9a8cff" }]);
  ipc.plannerCatalog.mockResolvedValue({ subjects: [{ name: "History", color: "#9a8cff" }], groups: [] });
  ipc.plannerTaskSetStatus.mockResolvedValue(task());
  useToasts.setState({ toasts: [] });
  useTasks.setState({ buckets: [], search: "", subject: null, includeDone: false, includeDiscarded: false, editing: null, creating: false, loading: false });
  useSubjects.setState({ subjects: [], loaded: false });
  useWorkspace.setState({ current: { id: "w1" } as never, recents: [] });
});

describe("tasks pane", () => {
  it("lists urgency groups across workspaces and toggles completion with undo", async () => {
    render(<TasksPane />);
    const list = await screen.findByRole("list", { name: "Tasks" });
    await waitFor(() => expect(within(list).getByText("Late report")).toBeInTheDocument());
    expect(within(list).getByText("Overdue")).toBeInTheDocument();
    expect(within(list).getByText("Next 7 days")).toBeInTheDocument();
    expect(ipc.plannerTasks).toHaveBeenCalledWith({ workspaces: [], includeDone: false, includeDiscarded: false, search: null, subject: null });
    fireEvent.click(within(list).getByRole("button", { name: "Complete Task 0" }));
    await waitFor(() => expect(ipc.plannerTaskSetStatus).toHaveBeenCalledWith("w1", "t/n0", "done"));
    expect(useToasts.getState().toasts[0]?.action?.label).toBe("Undo");
  });

  it("debounces the search and applies subject and done filters through the query", async () => {
    render(<TasksPane />);
    await screen.findByText("Late report");
    ipc.plannerTasks.mockClear();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    fireEvent.change(screen.getByLabelText("Search tasks"), { target: { value: "ess" } });
    fireEvent.change(screen.getByLabelText("Search tasks"), { target: { value: "essay" } });
    await act(() => vi.advanceTimersByTimeAsync(SEARCH_DEBOUNCE_MS - 10));
    expect(ipc.plannerTasks).not.toHaveBeenCalled();
    await act(() => vi.advanceTimersByTimeAsync(20));
    vi.useRealTimers();
    expect(ipc.plannerTasks).toHaveBeenCalledTimes(1);
    expect(ipc.plannerTasks).toHaveBeenLastCalledWith(expect.objectContaining({ search: "essay" }));
    fireEvent.click(screen.getByLabelText("Done"));
    await waitFor(() => expect(ipc.plannerTasks).toHaveBeenLastCalledWith(expect.objectContaining({ includeDone: true, search: "essay" })));
    fireEvent.change(screen.getByLabelText("Filter by subject"), { target: { value: "History" } });
    await waitFor(() => expect(ipc.plannerTasks).toHaveBeenLastCalledWith(expect.objectContaining({ subject: "History" })));
  });

  it("virtualizes long lists: only a window of the rows is in the DOM", async () => {
    ipc.plannerTasks.mockResolvedValue(buckets(1000));
    render(<TasksPane />);
    await screen.findByText("Late report");
    const rows = document.querySelectorAll("[data-task]").length;
    expect(rows).toBeGreaterThan(5);
    expect(rows).toBeLessThan(120);
  });

  it("opens the edit drawer on a click and the empty state when nothing matches", async () => {
    render(<TasksPane />);
    fireEvent.click(await screen.findByRole("button", { name: "Task 1" }));
    expect(await screen.findByRole("complementary", { name: "Edit task" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("complementary")).toBeNull();
    ipc.plannerTasks.mockResolvedValue([]);
    fireEvent.change(screen.getByLabelText("Search tasks"), { target: { value: "zzz" } });
    expect(await screen.findByText("No tasks match")).toBeInTheDocument();
  });

  it("flatten emits one header per non-empty group", () => {
    const rows = flatten([...buckets(2), { group: "later", tasks: [] }]);
    expect(rows.map((r) => r.kind)).toEqual(["head", "task", "head", "task", "task"]);
  });
});

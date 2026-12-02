import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const ipc = vi.hoisted(() => ({ plannerToday: vi.fn(), plannerTaskSetStatus: vi.fn(), plannerSubjects: vi.fn(), plannerCatalog: vi.fn(), plannerCatalogSave: vi.fn() }));
vi.mock("../../ipc/planner", () => ipc);
vi.mock("../../ipc/workspace", () => ({ workspaceList: vi.fn(), workspaceCurrent: vi.fn(), workspaceEvents: vi.fn(), indexStatus: vi.fn(), workspaceCreate: vi.fn(), workspaceOpen: vi.fn(), workspaceForget: vi.fn(), pickFolder: vi.fn(), commandsRegister: vi.fn(), appReady: vi.fn() }));

import { occurrence, task, todayView } from "../../lib/planner/fixtures";
import { usePanes } from "../../stores/panes";
import { useTasks } from "../../stores/tasks";
import { useToasts } from "../../stores/toast";
import { useToday } from "../../stores/today";
import { useWorkspace } from "../../stores/workspace";
import TodayPane from "./TodayPane";

const NOW = Date.now();
const view = () =>
  todayView({
    blocks: [
      occurrence({ title: "Calculus", startsAt: NOW - 10 * 60_000, endsAt: NOW + 20 * 60_000 }),
      occurrence({ title: "Physics lab", startsAt: NOW + 2 * 3_600_000, endsAt: NOW + 3 * 3_600_000, workspace: "w2" }),
    ],
    tasks: [
      { group: "overdue", tasks: [task({ id: "tasks/late", title: "Late report", due: "2025-03-01" })] },
      { group: "today", tasks: [task({ id: "tasks/essay", title: "Essay", due: "2025-03-03", dueTime: "18:00" })] },
    ],
  });

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  ipc.plannerToday.mockImplementation(async () => view());
  ipc.plannerSubjects.mockResolvedValue([]);
  ipc.plannerCatalog.mockResolvedValue({ subjects: [], groups: [] });
  ipc.plannerTaskSetStatus.mockResolvedValue(task({ status: "done" }));
  useToasts.setState({ toasts: [] });
  useToday.setState({ view: null, loading: false, error: null });
  useTasks.setState({ editing: null, creating: false });
  usePanes.getState().reset();
  useWorkspace.setState({ current: { id: "w1" } as never, recents: [
    { id: "w1", name: "Uni", available: true }, { id: "w2", name: "Lab", available: true },
  ] as never });
});

describe("Today", () => {
  it("shows the current block with a live countdown, the timeline and due groups", async () => {
    render(<TodayPane />);
    const now = await screen.findByLabelText("Current block");
    expect(within(now).getByText("Calculus")).toBeInTheDocument();
    expect(within(now).getByTestId("countdown").textContent).toMatch(/^(19:5\d|20:00)$/);
    expect(within(now).getByText(/Then Physics lab/)).toBeInTheDocument();
    const timeline = screen.getByRole("list", { name: "Today's blocks" });
    expect(within(timeline).getAllByRole("listitem")).toHaveLength(2);
    expect(within(timeline).getByText("Lab")).toBeInTheDocument(); // workspace badge of the other workspace
    const list = screen.getByRole("list", { name: "Tasks" });
    expect(within(list).getByText("Overdue")).toBeInTheDocument();
    expect(within(list).getByText("Late report")).toBeInTheDocument();
    expect(screen.getByText("50")).toBeInTheDocument();
    expect(screen.getByText("day streak")).toBeInTheDocument();
  });

  it("counts down every second", async () => {
    render(<TodayPane />);
    const el = (await screen.findByTestId("countdown")).textContent;
    await act(() => new Promise((r) => setTimeout(r, 1100)));
    expect(screen.getByTestId("countdown").textContent).not.toBe(el);
  });

  it("completes a task, hides it at once and Undo reopens it", async () => {
    render(<TodayPane />);
    fireEvent.click(await screen.findByRole("button", { name: "Complete Late report" }));
    await waitFor(() => expect(ipc.plannerTaskSetStatus).toHaveBeenCalledWith("w1", "tasks/late", "done"));
    const toast = useToasts.getState().toasts[0];
    expect(toast?.message).toContain("Completed");
    expect(toast?.action?.label).toBe("Undo");
    act(() => toast?.action?.run());
    await waitFor(() => expect(ipc.plannerTaskSetStatus).toHaveBeenLastCalledWith("w1", "tasks/late", "open"));
    // both the completion and the undo refresh the view from Rust
    await waitFor(() => expect(ipc.plannerToday.mock.calls.length).toBeGreaterThanOrEqual(3));
  });

  it("restores the list when completing fails", async () => {
    ipc.plannerTaskSetStatus.mockRejectedValue({ code: "conflict", message: "Task changed on disk" });
    render(<TodayPane />);
    fireEvent.click(await screen.findByRole("button", { name: "Complete Essay" }));
    await waitFor(() => expect(useToasts.getState().toasts[0]?.tone).toBe("error"));
    await waitFor(() => expect(screen.getByRole("button", { name: "Complete Essay" })).toBeInTheDocument());
  });

  it("opens the Tasks pane on the clicked task", async () => {
    render(<TodayPane />);
    fireEvent.click(await screen.findByRole("button", { name: "Essay" }));
    expect(useTasks.getState().editing).toEqual({ workspace: "w1", id: "tasks/essay" });
    const s = usePanes.getState();
    expect(s.root.type === "leaf" && s.root.content?.kind).toBe("tasks");
  });

  it("reports an unreadable load instead of spinning forever", async () => {
    ipc.plannerToday.mockRejectedValue({ code: "storage", message: "database locked" });
    render(<TodayPane />);
    expect(await screen.findByText("Today could not be loaded")).toBeInTheDocument();
    expect(screen.getByText("database locked")).toBeInTheDocument();
  });
});

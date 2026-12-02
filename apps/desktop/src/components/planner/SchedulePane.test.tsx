import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { BlockOccurrence } from "../../bindings/BlockOccurrence";

const ipc = vi.hoisted(() => ({ plannerWeek: vi.fn(), plannerBlockUpsert: vi.fn(), plannerBlockDelete: vi.fn(), plannerSubjects: vi.fn(), plannerCatalog: vi.fn(), plannerCatalogSave: vi.fn() }));
vi.mock("../../ipc/planner", () => ipc);
vi.mock("../../ipc/workspace", () => ({ workspaceList: vi.fn(), workspaceCurrent: vi.fn(), workspaceEvents: vi.fn(), indexStatus: vi.fn(), workspaceCreate: vi.fn(), workspaceOpen: vi.fn(), workspaceForget: vi.fn(), pickFolder: vi.fn(), commandsRegister: vi.fn(), appReady: vi.fn() }));

import { occurrence } from "../../lib/planner/fixtures";
import { useSchedule } from "../../stores/schedule";
import { useSubjects } from "../../stores/subjects";
import { useToasts } from "../../stores/toast";
import { useWorkspace } from "../../stores/workspace";
import SchedulePane, { PX_PER_MIN } from "./SchedulePane";

const monday = "2025-03-03";
const maths: BlockOccurrence = { ...occurrence({ title: "Calculus" }), date: "2025-03-04", block: { ...occurrence().block, id: "b1", day: 2, start: "10:00", end: "11:00", title: "Calculus" } };
const physics: BlockOccurrence = { ...maths, workspace: "w2", block: { ...maths.block, id: "b2", title: "Physics", subject: "Physics", start: "10:30", end: "11:30" } };

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  ipc.plannerWeek.mockResolvedValue([maths, physics]);
  ipc.plannerSubjects.mockResolvedValue([{ name: "Maths", color: "#9a8cff" }]);
  ipc.plannerCatalog.mockResolvedValue({ subjects: [{ name: "Maths", color: "#9a8cff" }], groups: [] });
  ipc.plannerBlockUpsert.mockImplementation(async (_w: unknown, b: unknown) => b);
  useToasts.setState({ toasts: [] });
  useSchedule.setState({ weekStart: monday, occurrences: [], loading: false });
  useSubjects.setState({ subjects: [], loaded: false });
  useWorkspace.setState({ current: { id: "w1" } as never });
});

describe("schedule pane", () => {
  it("renders the week with positioned blocks, overlapping blocks side by side, and week navigation", async () => {
    render(<SchedulePane />);
    const calc = await screen.findByRole("button", { name: /^Calculus, 10:00 to 11:00/ });
    const phys = screen.getByRole("button", { name: /^Physics, 10:30 to 11:30/ });
    expect(calc.style.top).toBe(`${(10 - 7) * 60 * PX_PER_MIN}px`);
    expect(calc.style.height).toBe(`${60 * PX_PER_MIN - 1}px`);
    expect(calc.style.width).toContain("50%");
    expect(phys.style.left).toContain("50%");
    expect(screen.getByRole("heading", { name: /3 Mar/ })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Next week" }));
    expect(useSchedule.getState().weekStart).toBe("2025-03-10");
    await waitFor(() => expect(ipc.plannerWeek).toHaveBeenLastCalledWith("2025-03-10"));
  });

  it("moves a block with Alt+arrows in 5 minute steps and sends the other workspace's id", async () => {
    render(<SchedulePane />);
    const phys = await screen.findByRole("button", { name: /^Physics/ });
    fireEvent.keyDown(phys, { key: "ArrowDown", altKey: true });
    await waitFor(() => expect(ipc.plannerBlockUpsert).toHaveBeenCalledTimes(1));
    expect(ipc.plannerBlockUpsert).toHaveBeenCalledWith("w2", expect.objectContaining({ id: "b2", start: "10:35", end: "11:35", day: 2 }));
    fireEvent.keyDown(phys, { key: "ArrowRight", altKey: true, shiftKey: false });
    await waitFor(() => expect(ipc.plannerBlockUpsert).toHaveBeenCalledTimes(2));
    expect(ipc.plannerBlockUpsert.mock.calls[1]?.[1]).toMatchObject({ day: 3 });
  });

  it("rolls the block back and says why when the new time overlaps", async () => {
    render(<SchedulePane />);
    const calc = await screen.findByRole("button", { name: /^Calculus/ });
    ipc.plannerBlockUpsert.mockRejectedValue({ code: "conflict", message: "overlaps Algebra" });
    ipc.plannerWeek.mockClear();
    fireEvent.keyDown(calc, { key: "ArrowDown", altKey: true });
    await waitFor(() => expect(useToasts.getState().toasts[0]?.message).toContain("overlaps Algebra"));
    expect(screen.getByRole("button", { name: /^Calculus, 10:00 to 11:00/ })).toBeInTheDocument();
    expect(useSchedule.getState().occurrences.find((o) => o.block.id === "b1")?.block.start).toBe("10:00");
    expect(ipc.plannerWeek).not.toHaveBeenCalled();
  });

  it("creates a block from an empty slot click and from the toolbar", async () => {
    render(<SchedulePane />);
    await screen.findByRole("button", { name: /^Calculus/ });
    const col = document.querySelector<HTMLElement>('[data-day="4"]')!;
    col.getBoundingClientRect = () => ({ top: 0, left: 0, right: 100, bottom: 800, width: 100, height: 800, x: 0, y: 0, toJSON: () => ({}) });
    fireEvent.click(col, { clientY: (9 - 7) * 60 * PX_PER_MIN + 2 });
    const dialog = await screen.findByRole("dialog", { name: "New block" });
    expect((within(dialog).getByLabelText("Start") as HTMLInputElement).value).toBe("09:00");
    expect((within(dialog).getByLabelText("End") as HTMLInputElement).value).toBe("10:00");
    expect((within(dialog).getByLabelText("Day") as HTMLSelectElement).value).toBe("4");
    fireEvent.change(within(dialog).getByLabelText("Title"), { target: { value: "Seminar" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Create block" }));
    await waitFor(() => expect(ipc.plannerBlockUpsert).toHaveBeenCalledWith("shared-planner", expect.objectContaining({ id: "", title: "Seminar", day: 4, start: "09:00", end: "10:00" })));
  });

  it("drags a block across day columns even when move/up land on the grid instead of the block", async () => {
    render(<SchedulePane />);
    const calc = await screen.findByRole("button", { name: /^Calculus/ });
    const cols = document.querySelector<HTMLElement>('[data-day="2"]')!.parentElement!;
    cols.getBoundingClientRect = () => ({ top: 0, left: 0, right: 700, bottom: 800, width: 700, height: 800, x: 0, y: 0, toJSON: () => ({}) });
    // The block is re-mounted in the new day column mid-drag, so later pointer events no longer
    // target it; the grid container must still finish the drag.
    fireEvent.pointerDown(calc, { button: 0, pointerId: 1, clientX: 150, clientY: 100 });
    fireEvent.pointerMove(cols, { pointerId: 1, clientX: 250, clientY: 100 + 60 * PX_PER_MIN });
    fireEvent.pointerMove(cols, { pointerId: 1, clientX: 350, clientY: 100 + 60 * PX_PER_MIN });
    fireEvent.pointerUp(cols, { pointerId: 1, clientX: 350, clientY: 100 + 60 * PX_PER_MIN });
    await waitFor(() => expect(ipc.plannerBlockUpsert).toHaveBeenCalledTimes(1));
    expect(ipc.plannerBlockUpsert).toHaveBeenCalledWith("w1", expect.objectContaining({ id: "b1", day: 4, start: "11:00", end: "12:00" }));
  });

  it("opens the editor on a plain click without moving", async () => {
    render(<SchedulePane />);
    const calc = await screen.findByRole("button", { name: /^Calculus/ });
    fireEvent.pointerDown(calc, { button: 0, pointerId: 1, clientX: 150, clientY: 100 });
    fireEvent.pointerUp(calc, { pointerId: 1, clientX: 150, clientY: 100 });
    expect(await screen.findByRole("dialog", { name: "Edit block" })).toBeInTheDocument();
    expect(ipc.plannerBlockUpsert).not.toHaveBeenCalled();
  });

  it("rejects an end time before the start in the dialog", async () => {
    render(<SchedulePane />);
    fireEvent.click(await screen.findByRole("button", { name: "New block" }));
    const dialog = screen.getByRole("dialog", { name: "New block" });
    fireEvent.change(within(dialog).getByLabelText("End"), { target: { value: "08:00" } });
    expect(within(dialog).getByRole("alert")).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Create block" })).toBeDisabled();
  });
});

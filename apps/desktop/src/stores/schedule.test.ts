import { beforeEach, describe, expect, it, vi } from "vitest";
import type { BlockOccurrence } from "../bindings/BlockOccurrence";
import type { ScheduleBlock } from "../bindings/ScheduleBlock";

const ipc = vi.hoisted(() => ({ plannerWeek: vi.fn(), plannerBlockUpsert: vi.fn(), plannerBlockDelete: vi.fn() }));
vi.mock("../ipc/planner", () => ipc);

import { useSchedule } from "./schedule";
import { useToasts } from "./toast";

const block: ScheduleBlock = { id: "b1", subject: "Maths", kind: "class", title: null, room: null, day: 1, start: "10:00", end: "11:00", from: null, until: null, component: null, task: null };
const occ: BlockOccurrence = { workspace: "w1", block, subjectColor: null, date: "2025-03-03", startsAt: 1000, endsAt: 2000 };

beforeEach(() => {
  Object.values(ipc).forEach((f) => f.mockReset());
  useToasts.setState({ toasts: [] });
  useSchedule.setState({ weekStart: "2025-03-03", occurrences: [occ], loading: false });
});

describe("schedule store", () => {
  it("applies an edit at once, then reloads the authoritative week", async () => {
    const moved = { ...block, day: 3, start: "10:05", end: "11:05" };
    let release!: () => void;
    ipc.plannerBlockUpsert.mockReturnValue(new Promise((r) => { release = () => r(moved); }));
    ipc.plannerWeek.mockResolvedValue([{ ...occ, block: moved, date: "2025-03-05" }]);
    const pending = useSchedule.getState().edit("w1", moved);
    expect(useSchedule.getState().occurrences[0]?.block.start).toBe("10:05");
    expect(useSchedule.getState().occurrences[0]?.date).toBe("2025-03-05");
    release();
    await expect(pending).resolves.toBe(true);
    expect(ipc.plannerBlockUpsert).toHaveBeenCalledWith("w1", moved);
    expect(ipc.plannerWeek).toHaveBeenCalledWith("2025-03-03");
  });

  it("rolls the optimistic move back and tells the user when Rust reports an overlap", async () => {
    ipc.plannerBlockUpsert.mockRejectedValue({ code: "conflict", message: "overlaps Physics 10:30-11:30" });
    const before = useSchedule.getState().occurrences;
    const ok = await useSchedule.getState().edit("w1", { ...block, day: 2, start: "10:30", end: "11:30" });
    expect(ok).toBe(false);
    expect(useSchedule.getState().occurrences).toBe(before);
    expect(useToasts.getState().toasts[0]?.message).toContain("overlaps Physics");
    expect(ipc.plannerWeek).not.toHaveBeenCalled();
  });

  it("does not touch the grid when creating a block (id is empty) and reloads on success", async () => {
    ipc.plannerBlockUpsert.mockResolvedValue({ ...block, id: "new" });
    ipc.plannerWeek.mockResolvedValue([occ]);
    await useSchedule.getState().edit("w1", { ...block, id: "" });
    expect(ipc.plannerBlockUpsert).toHaveBeenCalledWith("w1", expect.objectContaining({ id: "" }));
    expect(ipc.plannerWeek).toHaveBeenCalledTimes(1);
  });

  it("drops a stale week response when navigation moved on", async () => {
    let first!: (v: BlockOccurrence[]) => void;
    ipc.plannerWeek.mockReturnValueOnce(new Promise((r) => { first = r; })).mockResolvedValueOnce([]);
    const a = useSchedule.getState().load();
    useSchedule.getState().shiftWeek(1);
    expect(useSchedule.getState().weekStart).toBe("2025-03-10");
    await vi.waitFor(() => expect(ipc.plannerWeek).toHaveBeenCalledTimes(2));
    first([occ]);
    await a;
    await vi.waitFor(() => expect(useSchedule.getState().loading).toBe(false));
    expect(useSchedule.getState().occurrences).toEqual([]);
  });
});

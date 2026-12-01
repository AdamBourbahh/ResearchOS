import { describe, expect, it } from "vitest";
import type { BlockOccurrence } from "../../bindings/BlockOccurrence";
import type { ScheduleBlock } from "../../bindings/ScheduleBlock";
import { addDays } from "./dates";
import {
  DAY_END_MIN, MIN_BLOCK_MIN, applySlot, assignLanes, deltaMin, hourRange, minToPx, moveSlot, patchOccurrences, pxToMin, resizeSlot, slotAt, slotOf, snap,
} from "./scheduleMath";

const block = (o: Partial<ScheduleBlock> = {}): ScheduleBlock => ({
  id: "b1", subject: "Maths", kind: "class", title: null, room: null, day: 2, start: "10:00", end: "11:30", from: null, until: null, component: null, task: null, ...o,
});

describe("schedule math", () => {
  it("converts minutes to pixels and back relative to the first visible hour", () => {
    expect(minToPx(9 * 60, 7 * 60, 0.9)).toBeCloseTo(108);
    expect(pxToMin(108, 7 * 60, 0.9)).toBeCloseTo(540);
    expect(pxToMin(minToPx(615, 420, 0.9), 420, 0.9)).toBeCloseTo(615);
  });

  it("snaps drags to 5 minutes", () => {
    expect(snap(7)).toBe(5);
    expect(snap(8)).toBe(10);
    expect(deltaMin(9, 0.9)).toBe(10);
    expect(deltaMin(-2, 0.9)).toBe(-0);
    expect(deltaMin(-20, 0.9)).toBe(-20);
  });

  it("moves a slot keeping its duration and clamps to the day and week", () => {
    const s = slotOf(block());
    expect(moveSlot(s, 30, 1)).toEqual({ day: 3, start: 630, end: 720 });
    expect(moveSlot(s, -9999, -9)).toEqual({ day: 1, start: 0, end: 90 });
    const late = moveSlot(s, 9999, 9);
    expect(late.day).toBe(7);
    expect(late.end).toBe(DAY_END_MIN);
    expect(late.end - late.start).toBe(90);
  });

  it("resizes either edge in 5 minute steps and keeps a minimum length", () => {
    const s = slotOf(block());
    expect(resizeSlot(s, "end", 28)).toEqual({ day: 2, start: 600, end: 720 });
    expect(resizeSlot(s, "start", -13)).toEqual({ day: 2, start: 585, end: 690 });
    expect(resizeSlot(s, "end", -500).end).toBe(600 + MIN_BLOCK_MIN);
    expect(resizeSlot(s, "start", 500).start).toBe(690 - MIN_BLOCK_MIN);
  });

  it("creates a one hour slot at the clicked minute, snapped to a quarter hour", () => {
    expect(slotAt(3, 9 * 60 + 5)).toEqual({ day: 3, start: 540, end: 600 });
    expect(slotAt(3, 9 * 60 + 8).start).toBe(555);
  });

  it("writes a slot back as HH:MM", () => {
    expect(applySlot(block(), { day: 4, start: 545, end: 600 })).toMatchObject({ day: 4, start: "09:05", end: "10:00" });
  });

  it("lays overlapping blocks side by side and leaves lone blocks full width", () => {
    const laned = assignLanes([
      { id: "a", start: 600, end: 660 }, { id: "b", start: 630, end: 690 }, { id: "c", start: 700, end: 720 },
    ]);
    const byId = Object.fromEntries(laned.map((l) => [l.id, l]));
    expect(byId.a).toMatchObject({ lane: 0, lanes: 2 });
    expect(byId.b).toMatchObject({ lane: 1, lanes: 2 });
    expect(byId.c).toMatchObject({ lane: 0, lanes: 1 });
  });

  it("widens the visible hour range to include early and late blocks", () => {
    expect(hourRange([])).toEqual({ startHour: 7, endHour: 21 });
    expect(hourRange([block({ start: "05:30", end: "06:00" }), block({ start: "21:00", end: "22:15" })])).toEqual({ startHour: 5, endHour: 23 });
  });

  it("patches every occurrence of the edited block into its new weekday", () => {
    const occ = (workspace: string, id: string, date: string): BlockOccurrence => ({ workspace, block: block({ id }), subjectColor: null, date, startsAt: 0, endsAt: 1 });
    const week = "2025-03-03";
    const list = [occ("w1", "b1", "2025-03-04"), occ("w2", "b1", "2025-03-04")];
    const out = patchOccurrences(list, "w1", block({ day: 4, start: "08:00", end: "09:00" }), week, addDays);
    expect(out[0]?.date).toBe("2025-03-06");
    expect(out[0]?.block.start).toBe("08:00");
    expect(out[0]!.endsAt - out[0]!.startsAt).toBe(3_600_000);
    expect(out[1]).toBe(list[1]);
  });
});

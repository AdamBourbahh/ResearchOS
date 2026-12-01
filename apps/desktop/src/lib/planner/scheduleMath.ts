import type { BlockOccurrence } from "../../bindings/BlockOccurrence";
import type { ScheduleBlock } from "../../bindings/ScheduleBlock";
import { fromMinutes, localMs, toMinutes } from "./dates";

export const SNAP_MIN = 5;
export const MIN_BLOCK_MIN = 15;
export const DAY_END_MIN = 24 * 60 - SNAP_MIN;

export const snap = (min: number, step = SNAP_MIN) => Math.round(min / step) * step;

/** Vertical pixel offset of a minute-of-day inside a grid whose first row is `originMin`. */
export const minToPx = (min: number, originMin: number, pxPerMin: number) => (min - originMin) * pxPerMin;
export const pxToMin = (px: number, originMin: number, pxPerMin: number) => px / pxPerMin + originMin;

/** Snapped minute delta for a pointer delta in pixels. */
export const deltaMin = (deltaPx: number, pxPerMin: number, step = SNAP_MIN) => snap(deltaPx / pxPerMin, step);

export interface Slot { day: number; start: number; end: number }

/** Shift a slot by minutes and days, keeping its duration and staying inside the day and week. */
export function moveSlot(slot: Slot, dMin: number, dDays: number): Slot {
  const dur = slot.end - slot.start;
  const start = Math.max(0, Math.min(DAY_END_MIN - dur, snap(slot.start + dMin)));
  const day = Math.max(1, Math.min(7, slot.day + dDays));
  return { day, start, end: start + dur };
}

/** Drag the top (`start`) or bottom (`end`) edge, keeping at least `MIN_BLOCK_MIN`. */
export function resizeSlot(slot: Slot, edge: "start" | "end", dMin: number): Slot {
  if (edge === "start") {
    const start = Math.max(0, Math.min(slot.end - MIN_BLOCK_MIN, snap(slot.start + dMin)));
    return { ...slot, start };
  }
  const end = Math.min(DAY_END_MIN, Math.max(slot.start + MIN_BLOCK_MIN, snap(slot.end + dMin)));
  return { ...slot, end };
}

/** A new block starting at the clicked minute (snapped to the hour grid's nearest 15 min), 60 min long. */
export function slotAt(day: number, clickedMin: number, duration = 60): Slot {
  const start = Math.max(0, Math.min(DAY_END_MIN - duration, snap(clickedMin, 15)));
  return { day, start, end: start + duration };
}

export const slotOf = (b: Pick<ScheduleBlock, "day" | "start" | "end">): Slot => ({ day: b.day, start: toMinutes(b.start), end: toMinutes(b.end) });

export function applySlot(block: ScheduleBlock, slot: Slot): ScheduleBlock {
  return { ...block, day: slot.day, start: fromMinutes(slot.start), end: fromMinutes(slot.end) };
}

/** Same block identity across the week (a weekly block has one occurrence per date). */
export const sameBlock = (a: BlockOccurrence, workspace: string, id: string) => a.workspace === workspace && a.block.id === id;

/**
 * Optimistic copy of the week after editing one block: every occurrence of that block is moved to
 * the new weekday inside the same week and gets new timestamps.
 */
export function patchOccurrences(list: BlockOccurrence[], workspace: string, next: ScheduleBlock, weekStart: string, addDaysFn: (d: string, n: number) => string): BlockOccurrence[] {
  return list.map((o) => {
    if (!sameBlock(o, workspace, next.id)) return o;
    const date = addDaysFn(weekStart, next.day - 1);
    return { ...o, block: next, date, startsAt: localMs(date, next.start), endsAt: localMs(date, next.end) };
  });
}

/** Side-by-side lanes for overlapping items of one day (minutes of day). */
export type Laned<T> = T & { lane: number; lanes: number };
export function assignLanes<T extends { start: number; end: number }>(day: readonly T[]): Laned<T>[] {
  const sorted = [...day].sort((x, y) => x.start - y.start || x.end - y.end);
  const out: Laned<T>[] = [];
  let cluster: Laned<T>[] = [];
  let laneEnds: number[] = [];
  let clusterEnd = -Infinity;
  const close = () => {
    for (const l of cluster) l.lanes = laneEnds.length;
    out.push(...cluster);
    cluster = [];
    laneEnds = [];
  };
  for (const item of sorted) {
    if (item.start >= clusterEnd && cluster.length) close();
    let lane = laneEnds.findIndex((end) => end <= item.start);
    if (lane < 0) lane = laneEnds.length;
    laneEnds[lane] = item.end;
    clusterEnd = Math.max(clusterEnd, item.end);
    cluster.push({ ...item, lane, lanes: 1 });
  }
  close();
  return out;
}

/** Visible hour range: 07:00-21:00 by default, widened to include every block. */
export function hourRange(blocks: readonly Pick<ScheduleBlock, "start" | "end">[]): { startHour: number; endHour: number } {
  let lo = 7;
  let hi = 21;
  for (const b of blocks) {
    lo = Math.min(lo, Math.floor(toMinutes(b.start) / 60));
    hi = Math.max(hi, Math.ceil(toMinutes(b.end) / 60));
  }
  return { startHour: lo, endHour: Math.min(24, hi) };
}

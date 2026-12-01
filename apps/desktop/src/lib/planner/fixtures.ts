import type { BlockOccurrence } from "../../bindings/BlockOccurrence";
import type { PlannerTask } from "../../bindings/PlannerTask";
import type { TodayView } from "../../bindings/TodayView";

/** Test data shared by planner tests. */
export const task = (o: Partial<PlannerTask> = {}): PlannerTask => ({
  id: "tasks/essay", workspace: "w1", title: "Essay", status: "open", kind: "task", priority: "normal", due: "2025-03-07", dueTime: "18:00",
  estimateMin: 90, subject: "History", subjectColor: null, component: "theory", checklist: [{ text: "Outline", done: true, link: null }], excerpt: "", mtime: 42, ...o,
});

export const occurrence = (o: Partial<BlockOccurrence> & { title?: string } = {}): BlockOccurrence => ({
  workspace: "w1", subjectColor: null, date: "2025-03-03", startsAt: 0, endsAt: 1,
  block: { id: "b1", subject: "Maths", kind: "class", title: o.title ?? "Calculus", room: "A-204", day: 1, start: "10:00", end: "11:00", from: null, until: null, component: null, task: null },
  ...o,
});

export const todayView = (o: Partial<TodayView> = {}): TodayView => ({
  date: "2025-03-03", now: 0, current: null, next: null, blocks: [], tasks: [],
  focus: { todayMin: 50, weekMin: 120, streakDays: 3, totalMin: 600, sessions: 20, last7: [] }, skipped: [], ...o,
});

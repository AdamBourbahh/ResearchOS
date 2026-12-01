import { describe, expect, it } from "vitest";
import { task } from "./fixtures";
import { buildUpsert, draftOf, emptyDraft, isDirty, moveItem } from "./taskDraft";

describe("task draft to upsert payload", () => {
  it("a new task sends every filled field and no id", () => {
    const d = { ...emptyDraft("Maths"), title: " Practice 2 ", kind: "practice" as const, priority: "high" as const, due: "2025-03-10", estimate: "45", body: " body " };
    expect(buildUpsert(d, null)).toEqual({
      id: null, title: "Practice 2", status: null, kind: "practice", priority: "high", due: "2025-03-10", dueTime: null, estimateMin: 45,
      subject: "Maths", component: null, checklist: null, body: "body", baseMtime: null,
    });
  });

  it("an unchanged existing task produces an empty patch with its mtime", () => {
    const t = task();
    const u = buildUpsert(draftOf(t), t);
    expect(u).toMatchObject({ id: "tasks/essay", baseMtime: 42, title: null, due: null, checklist: null, subject: null });
    expect(isDirty(draftOf(t), t)).toBe(false);
  });

  it("sends only changed fields; an emptied string field is sent as an empty string to clear it", () => {
    const t = task();
    const d = { ...draftOf(t), title: "Essay v2", due: "", subject: "", priority: "urgent" as const };
    const u = buildUpsert(d, t);
    expect(u).toMatchObject({ title: "Essay v2", due: "", subject: "", priority: "urgent", dueTime: null, kind: null, estimateMin: null });
    expect(isDirty(d, t)).toBe(true);
  });

  it("sends the whole checklist when an item was added, toggled, linked or moved", () => {
    const t = task({ checklist: [{ text: "A", done: false, link: null }, { text: "B", done: false, link: null }] });
    const base = draftOf(t);
    expect(buildUpsert({ ...base, checklist: moveItem(base.checklist, 1, 0) }, t).checklist?.map((c) => c.text)).toEqual(["B", "A"]);
    expect(buildUpsert({ ...base, checklist: [{ ...base.checklist[0]!, link: "tasks/read" }, base.checklist[1]!] }, t).checklist?.[0]?.link).toBe("tasks/read");
    expect(buildUpsert({ ...base, checklist: [...base.checklist, { text: "C", done: false, link: null }] }, t).checklist).toHaveLength(3);
  });

  it("moveItem clamps and leaves the source untouched", () => {
    const src = ["a", "b", "c"];
    expect(moveItem(src, 0, 5)).toEqual(["b", "c", "a"]);
    expect(moveItem(src, 2, -4)).toEqual(["c", "a", "b"]);
    expect(src).toEqual(["a", "b", "c"]);
  });
});

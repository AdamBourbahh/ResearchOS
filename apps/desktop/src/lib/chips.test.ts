import { describe, expect, it } from "vitest";
import type { ContextChip } from "../bindings/ContextChip";
import type { SearchHit } from "../bindings/SearchHit";
import { addChip, chipFromHit, chipKey, mergeEstimates, removeChip } from "./chips";

const note = (id: string, est = 0): ContextChip => ({ target: { type: "note", id }, label: id, estTokens: est });

describe("chip list", () => {
  it("appends in order and ignores duplicates", () => {
    const a = addChip(addChip([], note("a")), note("b"));
    expect(a.map((c) => c.label)).toEqual(["a", "b"]);
    expect(addChip(a, note("a"))).toBe(a);
  });

  it("removes by index without reordering the rest", () => {
    expect(removeChip([note("a"), note("b"), note("c")], 1).map((c) => c.label)).toEqual(["a", "c"]);
  });

  it("merges estimates by target, keeping local order and unknown chips", () => {
    const local = [note("b"), note("a"), note("late")];
    const merged = mergeEstimates(local, [note("a", 40), note("b", 10)]);
    expect(merged.map((c) => [c.label, c.estTokens])).toEqual([["b", 10], ["a", 40], ["late", 0]]);
  });

  it("keys distinguish kinds and cells", () => {
    expect(chipKey({ type: "run", id: "x" })).not.toBe(chipKey({ type: "note", id: "x" }));
    expect(chipKey({ type: "sotaCell", matrix: "m", row: "r", column: "c" })).toContain("sotaCell");
  });

  it("turns palette hits into chips except commands", () => {
    const hit = (kind: SearchHit["kind"]): SearchHit => ({ kind, refId: "r1", title: "T", snippet: null, titleMatches: [], score: 1, workspace: null });
    expect(chipFromHit(hit("paper"))?.target).toEqual({ type: "paper", key: "r1" });
    expect(chipFromHit(hit("sota"))?.target).toEqual({ type: "sota", matrix: "r1" });
    expect(chipFromHit(hit("run"))?.label).toBe("T");
    expect(chipFromHit(hit("command"))).toBeNull();
  });
});

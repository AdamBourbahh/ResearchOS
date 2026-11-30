import { describe, expect, it } from "vitest";
import { diffRange } from "./diff";

const apply = (a: string, c: { from: number; to: number; insert: string }) => a.slice(0, c.from) + c.insert + a.slice(c.to);

describe("diffRange", () => {
  it("returns null for equal text", () => expect(diffRange("same", "same")).toBeNull());
  it.each([
    ["hello world", "hello brave world"],
    ["abc", ""],
    ["", "abc"],
    ["aaa", "aa"],
    ["line1\nline2\nline3", "line1\nLINE2\nline3"],
  ])("replaces the minimal middle: %j -> %j", (a, b) => {
    const c = diffRange(a, b)!;
    expect(apply(a, c)).toBe(b);
  });
  it("keeps the unchanged edges out of the change", () => {
    expect(diffRange("0123456789", "01234X6789")).toEqual({ from: 5, to: 6, insert: "X" });
  });
});

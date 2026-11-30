import { describe, expect, it } from "vitest";
import { highlightSegments } from "./highlight";

describe("highlightSegments", () => {
  it("merges adjacent matches into runs", () => {
    expect(highlightSegments("Split pane", [0, 1, 6])).toEqual([
      { text: "Sp", hit: true },
      { text: "lit ", hit: false },
      { text: "p", hit: true },
      { text: "ane", hit: false },
    ]);
  });
  it("returns one plain run without matches", () => {
    expect(highlightSegments("abc", [])).toEqual([{ text: "abc", hit: false }]);
  });
  it("indexes by code point, not UTF-16 unit", () => {
    expect(highlightSegments("\u{1F600}ab", [1])).toEqual([
      { text: "\u{1F600}", hit: false },
      { text: "a", hit: true },
      { text: "b", hit: false },
    ]);
  });
  it("ignores out-of-range indices and empty titles", () => {
    expect(highlightSegments("ab", [9])).toEqual([{ text: "ab", hit: false }]);
    expect(highlightSegments("", [0])).toEqual([]);
  });
});
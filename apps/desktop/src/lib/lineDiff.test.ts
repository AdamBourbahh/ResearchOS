import { describe, expect, it } from "vitest";
import { changedLines, diffLines, mergeWithMarkers } from "./lineDiff";

describe("line diff", () => {
  it("marks added, removed and unchanged lines", () => {
    const d = diffLines("a\nb\nc\nd", "a\nB\nc\nd\ne");
    expect(d.map((l) => `${l.op[0]}${l.text}`)).toEqual(["sa", "db", "aB", "sc", "sd", "ae"]);
    expect(changedLines(d)).toBe(3);
    expect(changedLines(diffLines("same", "same"))).toBe(0);
  });

  it("merges two versions with conflict markers around each difference", () => {
    expect(mergeWithMarkers("# T\nmine\nend", "# T\ntheirs\nend")).toBe("# T\n<<<<<<< mine\nmine\n=======\ntheirs\n>>>>>>> agent\nend");
    expect(mergeWithMarkers("x", "x")).toBe("x");
  });
});

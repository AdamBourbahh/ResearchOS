import { describe, expect, it } from "vitest";
import { findMathRanges } from "./math";

const bodies = (t: string) => findMathRanges(t).map((m) => [m.display, m.body] as const);

describe("findMathRanges", () => {
  it("finds inline and display math with exact ranges", () => {
    const t = "pre $a+b$ mid $$\\int_0^1 x$$ post";
    const r = findMathRanges(t);
    expect(r).toHaveLength(2);
    expect(t.slice(r[0]!.from, r[0]!.to)).toBe("$a+b$");
    expect(r[0]).toMatchObject({ display: false, body: "a+b" });
    expect(t.slice(r[1]!.from, r[1]!.to)).toBe("$$\\int_0^1 x$$");
    expect(r[1]).toMatchObject({ display: true });
  });

  it("supports multi-line display math but keeps inline math on one line", () => {
    expect(bodies("$$\nx = 1\n$$")).toEqual([[true, "\nx = 1\n"]]);
    expect(bodies("$a\nb$")).toEqual([]);
  });

  it("ignores escaped dollars", () => {
    expect(bodies("costs \\$5 and \\$6")).toEqual([]);
    expect(bodies("\\$x$ and $y$")).toEqual([[false, "y"]]);
    expect(bodies("$a\\$b$")).toEqual([[false, "a\\$b"]]);
    expect(bodies("\\\\$z$")).toEqual([[false, "z"]]);
  });

  it("ignores math inside inline code and fenced blocks", () => {
    expect(bodies("`$a$` and $b$")).toEqual([[false, "b"]]);
    expect(bodies("```\n$a$\n$$b$$\n```\n$c$")).toEqual([[false, "c"]]);
    expect(bodies("~~~\n$a$")).toEqual([]);
  });

  it("does not treat prices or spaced dollars as math", () => {
    expect(bodies("it costs $5 and $6 today")).toEqual([]);
    expect(bodies("$ not math $")).toEqual([]);
    expect(bodies("$5.00 to $10")).toEqual([]);
    expect(bodies("a $x $ b")).toEqual([]);
  });

  it("rejects empty and unterminated delimiters", () => {
    expect(bodies("$$$$")).toEqual([]);
    expect(bodies("$$ open")).toEqual([]);
    expect(bodies("$open")).toEqual([]);
  });

  it("returns nothing quickly for text without dollars", () => {
    expect(findMathRanges("no math here")).toEqual([]);
  });
});

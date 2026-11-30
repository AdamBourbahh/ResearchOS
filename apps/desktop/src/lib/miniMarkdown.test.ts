import { describe, expect, it } from "vitest";
import { parseBlocks, parseInline } from "./miniMarkdown";

describe("miniMarkdown", () => {
  it("parses fenced code (closed and still streaming) without touching its content", () => {
    const b = parseBlocks("text\n```ts\nconst a = **1** $x$;\n```\nafter");
    expect(b.map((x) => x.t)).toEqual(["p", "code", "p"]);
    expect(b[1]).toMatchObject({ t: "code", lang: "ts", v: "const a = **1** $x$;", open: false });
    expect(parseBlocks("```py\nprint(1)")[0]).toMatchObject({ t: "code", open: true, v: "print(1)" });
  });

  it("parses lists, headings, quotes and display math", () => {
    expect(parseBlocks("# Title\n- a\n- b\n\n1. one\n2. two\n> quote\n$$\nx^2\n$$").map((x) => x.t)).toEqual(["h", "ul", "ol", "quote", "math"]);
  });

  it("parses inline code, emphasis, links and math; rejects unsafe URLs", () => {
    const i = parseInline("use `f()` and **bold** with *it* see [doc](https://x.io) and $a+b$ or [bad](javascript:alert(1))");
    expect(i.filter((n) => n.t !== "text").map((n) => n.t)).toEqual(["code", "strong", "em", "link", "math"]);
    expect(i.some((n) => n.t === "link" && n.href.startsWith("javascript"))).toBe(false);
  });

  it("leaves prices alone", () => {
    expect(parseInline("it costs $5 and $10").every((n) => n.t === "text")).toBe(true);
  });
});

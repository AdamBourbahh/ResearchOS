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

  it("parses images, wikilinks, strike and underscore emphasis", () => {
    const i = parseInline("see ![diagram](img/flow 1.png) and [[Transformers|the paper]] ~~old~~ _new_ __big__ snake_case_name");
    expect(i.find((n) => n.t === "image")).toEqual({ t: "image", alt: "diagram", src: "img/flow 1.png" });
    expect(i.find((n) => n.t === "wikilink")).toEqual({ t: "wikilink", target: "Transformers", label: "the paper" });
    expect(i.filter((n) => n.t === "del" || n.t === "em" || n.t === "strong").map((n) => n.t)).toEqual(["del", "em", "strong"]);
    expect(i.some((n) => n.t === "text" && n.v.includes("snake_case_name"))).toBe(true);
    expect(parseInline("![x](fig.png)")).toEqual([{ t: "image", alt: "x", src: "fig.png" }]);
  });

  it("parses task lists, rules and GFM tables", () => {
    const b = parseBlocks("- [ ] todo\n- [x] done\n\n---\n\n| Model | Acc |\n|:--|--:|\n| A | 0.9 |\n| B \\| C | 0.8 |\n\nafter");
    expect(b.map((x) => x.t)).toEqual(["ul", "hr", "table", "p"]);
    expect(b[0]).toMatchObject({ t: "ul", checks: [false, true], items: [[{ t: "text", v: "todo" }], [{ t: "text", v: "done" }]] });
    expect(b[2]).toMatchObject({ t: "table", align: ["left", "right"], head: [[{ t: "text", v: "Model" }], [{ t: "text", v: "Acc" }]] });
    expect(b[2]?.t === "table" && b[2].rows.map((r) => r.map((c) => (c[0]?.t === "text" ? c[0].v : "")))).toEqual([["A", "0.9"], ["B | C", "0.8"]]);
    expect(parseBlocks("###### deep")[0]).toMatchObject({ t: "h", level: 6 });
  });
});

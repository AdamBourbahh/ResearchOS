import { describe, expect, it } from "vitest";
import { codeRanges } from "./codeRanges";
import { completionEdit, detectTrigger, embedTypeOf, findLinkAt, linkSegments, mentionSegments, scanLinks, splitTarget } from "./links";

describe("findLinkAt", () => {
  const text = "see [[Alpha#Intro|first]] and ![[Beta]] then [@vaswani2017] end";

  it("finds wikilinks, transclusions and citations at a cursor", () => {
    expect(findLinkAt(text, 8)).toMatchObject({ kind: "wikilink", inner: "Alpha#Intro|first", target: "Alpha#Intro|first" });
    expect(findLinkAt(text, text.indexOf("Beta"))).toMatchObject({ kind: "transclusion", target: "Beta" });
    expect(findLinkAt(text, text.indexOf("vaswani") + 2)).toMatchObject({ kind: "citation", target: "vaswani2017" });
  });

  it("includes both ends of a token and rejects positions outside", () => {
    const from = text.indexOf("[[Alpha");
    const to = text.indexOf("]]", from) + 2;
    expect(findLinkAt(text, from)?.kind).toBe("wikilink");
    expect(findLinkAt(text, to)?.kind).toBe("wikilink");
    expect(findLinkAt(text, from - 1)).toBeNull();
    expect(findLinkAt(text, to + 1)).toBeNull();
  });

  it("takes the first key of a multi-citation", () => {
    expect(scanLinks("[@a2020; @b2021, p. 3]")[0]?.target).toBe("a2020");
  });

  it("ignores links in inline code and fenced blocks, and malformed ones", () => {
    expect(scanLinks("`[[x]]` and [[y]]").map((t) => t.target)).toEqual(["y"]);
    expect(scanLinks("```\n[[x]]\n[@k]\n```\n[[z]]").map((t) => t.target)).toEqual(["z"]);
    expect(scanLinks("[[]] [[ unterminated\n]] [@]")).toEqual([]);
  });

  it("does not span lines", () => {
    expect(scanLinks("[[a\nb]]")).toEqual([]);
  });
});

describe("splitTarget / embedTypeOf", () => {
  it("splits heading and alias", () => {
    expect(splitTarget("Note#Heading One|shown")).toEqual({ page: "Note", heading: "Heading One", alias: "shown" });
    expect(splitTarget("Plain")).toEqual({ page: "Plain", heading: null, alias: null });
  });
  it("recognises embed prefixes", () => {
    expect(embedTypeOf("chart:run-12")).toBe("chart");
    expect(embedTypeOf("SOTA:imagenet")).toBe("sota");
    expect(embedTypeOf("hypothesis:h1")).toBe("hypothesis");
    expect(embedTypeOf("chartreuse")).toBeNull();
  });
});

describe("detectTrigger", () => {
  it("completes notes after [[ and ![[", () => {
    expect(detectTrigger("see [[Al")).toEqual({ kind: "note", transclusion: false, prefix: "Al", prefixStart: 6 });
    expect(detectTrigger("![[")).toEqual({ kind: "note", transclusion: true, prefix: "", prefixStart: 3 });
  });
  it("completes papers after [@", () => {
    expect(detectTrigger("cf. [@vasw")).toEqual({ kind: "paper", transclusion: false, prefix: "vasw", prefixStart: 6 });
  });
  it("does not trigger once the link is closed or inside heading/alias parts", () => {
    expect(detectTrigger("[[Done]] and more")).toBeNull();
    expect(detectTrigger("[[Note#Head")).toBeNull();
    expect(detectTrigger("[[Note|ali")).toBeNull();
    expect(detectTrigger("[@a2020] text")).toBeNull();
    expect(detectTrigger("plain [text")).toBeNull();
    expect(detectTrigger("[@a2020; ")).toBeNull();
  });
});

describe("completionEdit", () => {
  it("adds the closing brackets", () => {
    expect(completionEdit("Alpha", "note", "")).toEqual({ text: "Alpha]]", consume: 0 });
    expect(completionEdit("vaswani2017", "paper", " tail")).toEqual({ text: "vaswani2017]", consume: 0 });
  });
  it("reuses brackets that closeBrackets already typed", () => {
    expect(completionEdit("Alpha", "note", "]] more")).toEqual({ text: "Alpha]]", consume: 2 });
    expect(completionEdit("k", "paper", "]")).toEqual({ text: "k]", consume: 1 });
    expect(completionEdit("Alpha", "note", "] x")).toEqual({ text: "Alpha]]", consume: 0 });
  });
});

describe("highlight segments", () => {
  it("highlights the link that points at the note", () => {
    const parts = linkSegments("a [[Other]] b [[My Note|alias]] c", ["notes/my-note", "my-note", "My Note"], "wikilink");
    expect(parts.filter((p) => p.hit).map((p) => p.text)).toEqual(["[[My Note|alias]]"]);
    expect(parts.map((p) => p.text).join("")).toBe("a [[Other]] b [[My Note|alias]] c");
  });
  it("matches links into another workspace by the note after the subject", () => {
    const parts = linkSegments("[[Physics:Waves]] and [[Algebra:Eigenvalues]]", ["notes/eigen", "eigen", "Eigenvalues"], "wikilink");
    expect(parts.filter((p) => p.hit).map((p) => p.text)).toEqual(["[[Algebra:Eigenvalues]]"]);
  });
  it("falls back to every link of the kind when none matches by name", () => {
    const parts = linkSegments("x [[A]] y", ["zzz"], "wikilink");
    expect(parts.filter((p) => p.hit)).toHaveLength(1);
  });
  it("marks mentions case-insensitively", () => {
    const parts = mentionSegments("The Attention paper and attention again", "attention");
    expect(parts.filter((p) => p.hit).map((p) => p.text)).toEqual(["Attention", "attention"]);
  });
  it("returns the text untouched without a match", () => {
    expect(mentionSegments("nothing", "x")).toEqual([{ text: "nothing", hit: false }]);
  });
});

describe("codeRanges", () => {
  it("covers fences (including unterminated) and inline spans", () => {
    const text = "a `b` c\n```js\nx\n```\nd ``e ` f`` g\n~~~\nopen";
    const ranges = codeRanges(text).map((r) => text.slice(r.from, r.to));
    expect(ranges).toEqual(["`b`", "```js\nx\n```", "``e ` f``", "~~~\nopen"]);
  });
});

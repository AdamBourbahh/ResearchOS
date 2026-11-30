import { describe, expect, it } from "vitest";
import { extractSection, MAX_EMBED_LINES, previewOf, stripFrontmatter } from "./embed";

describe("embed previews", () => {
  it("strips YAML frontmatter only at the start", () => {
    expect(stripFrontmatter("---\ntitle: x\n---\nbody")).toBe("body");
    expect(stripFrontmatter("body\n---\nnot: front\n---")).toBe("body\n---\nnot: front\n---");
  });

  it("extracts a section up to the next heading of equal or higher level", () => {
    const t = "# A\nintro\n## Sub\nsub text\n### Deep\ndeep\n## Next\nother\n# B\nb";
    expect(extractSection(t, "sub")).toBe("## Sub\nsub text\n### Deep\ndeep");
    expect(extractSection(t, "B")).toBe("# B\nb");
    expect(extractSection(t, "missing")).toBeNull();
  });

  it("caps at 30 lines and reports truncation", () => {
    const text = Array.from({ length: 50 }, (_, i) => `line ${i}`).join("\n");
    const p = previewOf(text, "n");
    expect(p.lines).toHaveLength(MAX_EMBED_LINES);
    expect(p.truncated).toBe(true);
    expect(previewOf("---\na: 1\n---\nshort", "n")).toEqual({ lines: ["short"], truncated: false });
  });

  it("uses the heading from the target when present", () => {
    expect(previewOf("# X\nx\n# Y\ny", "n#Y").lines).toEqual(["# Y", "y"]);
  });
});

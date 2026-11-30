import { describe, expect, it } from "vitest";
import { detectEol } from "./eol";
import { frontmatterEnd } from "./frontmatter";

describe("frontmatterEnd", () => {
  it("returns the end of the closing fence", () => {
    const t = "---\ntitle: A\n---\n# A\n";
    expect(frontmatterEnd(t)).toBe(t.indexOf("\n# A"));
    expect(t.slice(0, frontmatterEnd(t)!)).toBe("---\ntitle: A\n---");
  });
  it("accepts ... as closer, CRLF and trailing spaces", () => {
    expect(frontmatterEnd("---\na: 1\n...\nx")).toBe(12);
    expect(frontmatterEnd("---\r\na: 1\r\n---\r\nx")).toBe("---\r\na: 1\r\n---".length);
    expect(frontmatterEnd("--- \na: 1\n---  \nx")).toBe("--- \na: 1\n---  ".length);
  });
  it("only counts when it starts on line 1 and is closed", () => {
    expect(frontmatterEnd("\n---\na: 1\n---\n")).toBeNull();
    expect(frontmatterEnd("# T\n---\na: 1\n---\n")).toBeNull();
    expect(frontmatterEnd("---\na: 1\nno close")).toBeNull();
    expect(frontmatterEnd("---")).toBeNull();
    expect(frontmatterEnd("----\na\n---")).toBeNull();
  });
  it("handles an empty block and a closer at EOF", () => {
    expect(frontmatterEnd("---\n---")).toBe(7);
    expect(frontmatterEnd("---\na: 1\n---")).toBe(12);
  });
});

describe("detectEol", () => {
  it("picks the dominant line ending", () => {
    expect(detectEol("a\nb\n")).toBe("\n");
    expect(detectEol("a\r\nb\r\n")).toBe("\r\n");
    expect(detectEol("a\r\nb\nc\nd")).toBe("\n");
    expect(detectEol("single line")).toBe("\n");
  });
});

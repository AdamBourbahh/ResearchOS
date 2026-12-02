import { describe, expect, it } from "vitest";
import { ansiToSpans, classifyOutput, outputText, sanitizeHtml, stripAnsi } from "./outputs";

describe("ansiToSpans", () => {
  it("plain text returns single span with no class", () => {
    const spans = ansiToSpans("hello");
    expect(spans).toEqual([{ text: "hello", cls: "" }]);
  });

  it("red text gets text-err class", () => {
    const spans = ansiToSpans("\x1b[31mERROR\x1b[0m");
    expect(spans).toHaveLength(1);
    expect(spans[0]).toMatchObject({ text: "ERROR", cls: "text-err" });
  });

  it("green text gets text-ok class", () => {
    const spans = ansiToSpans("\x1b[32mOK\x1b[0m");
    expect(spans[0]).toMatchObject({ cls: "text-ok" });
  });

  it("yellow gets text-warn", () => {
    expect(ansiToSpans("\x1b[33mwarn\x1b[0m")[0]!.cls).toBe("text-warn");
  });

  it("blue gets text-accent", () => {
    expect(ansiToSpans("\x1b[34minfo\x1b[0m")[0]!.cls).toBe("text-accent");
  });

  it("bright red (91) gets text-err", () => {
    expect(ansiToSpans("\x1b[91merr\x1b[0m")[0]!.cls).toBe("text-err");
  });

  it("bright black (90) gets text-dim", () => {
    expect(ansiToSpans("\x1b[90mdim\x1b[0m")[0]!.cls).toBe("text-dim");
  });

  it("bold (1) adds font-semibold", () => {
    expect(ansiToSpans("\x1b[1mbold\x1b[0m")[0]!.cls).toBe("font-semibold");
  });

  it("bold+color combo", () => {
    const spans = ansiToSpans("\x1b[1;31merr\x1b[0m");
    expect(spans[0]!.cls).toContain("text-err");
    expect(spans[0]!.cls).toContain("font-semibold");
  });

  it("strips cursor-movement sequences", () => {
    const spans = ansiToSpans("a\x1b[2Jb");
    expect(spans.map((s) => s.text).join("")).toBe("ab");
  });

  it("multi-segment text", () => {
    const spans = ansiToSpans("before\x1b[31mred\x1b[0m after");
    expect(spans.map((s) => s.text)).toEqual(["before", "red", " after"]);
    expect(spans[1]!.cls).toBe("text-err");
    expect(spans[2]!.cls).toBe("");
  });

  it("reset (0) clears color and bold", () => {
    const spans = ansiToSpans("\x1b[1;31mbold-red\x1b[0mplain");
    expect(spans[1]!.cls).toBe("");
  });
});

describe("stripAnsi", () => {
  it("removes escape sequences", () => {
    expect(stripAnsi("\x1b[31mERROR\x1b[0m at line 1")).toBe("ERROR at line 1");
  });
});

describe("sanitizeHtml", () => {
  it("keeps allowed tags and attributes", () => {
    const result = sanitizeHtml('<table><tr><td class="x" colspan="2">cell</td></tr></table>');
    expect(result).toContain("<table>");
    expect(result).toContain('colspan="2"');
    expect(result).toContain('class="x"');
  });

  it("removes script tags entirely", () => {
    const result = sanitizeHtml('<p>safe</p><script>alert(1)</script>');
    expect(result).not.toContain("script");
    expect(result).toContain("safe");
  });

  it("removes on* event handlers", () => {
    const result = sanitizeHtml('<span onclick="evil()">click</span>');
    expect(result).not.toContain("onclick");
  });

  it("removes iframe", () => {
    const result = sanitizeHtml('<p>ok</p><iframe src="x"></iframe>');
    expect(result).not.toContain("iframe");
  });

  it("removes style tags", () => {
    const result = sanitizeHtml('<style>body{color:red}</style><p>ok</p>');
    expect(result).not.toContain("style");
  });

  it("strips href/src links", () => {
    const result = sanitizeHtml('<a href="http://evil.com">click</a>');
    expect(result).not.toContain("href");
  });
});

describe("outputText", () => {
  it("returns string directly", () => {
    expect(outputText("hello\n")).toBe("hello\n");
  });

  it("joins string array", () => {
    expect(outputText(["a", "b", "c"])).toBe("abc");
  });

  it("empty for unknown type", () => {
    expect(outputText(null)).toBe("");
    expect(outputText(undefined)).toBe("");
    expect(outputText(42)).toBe("");
  });
});

describe("classifyOutput", () => {
  it("classifies stream stdout", () => {
    const v = classifyOutput({ output_type: "stream", name: "stdout", text: "hello\n" });
    expect(v).toEqual({ kind: "stream", name: "stdout", text: "hello\n" });
  });

  it("classifies stream stderr", () => {
    const v = classifyOutput({ output_type: "stream", name: "stderr", text: "err\n" });
    expect(v).toMatchObject({ kind: "stream", name: "stderr" });
  });

  it("classifies error output", () => {
    const v = classifyOutput({
      output_type: "error",
      ename: "ValueError",
      evalue: "bad value",
      traceback: ["\x1b[31mTraceback...\x1b[0m"],
    });
    expect(v).toMatchObject({ kind: "error", ename: "ValueError", evalue: "bad value" });
    if (v.kind === "error") expect(v.traceback).toHaveLength(1);
  });

  it("prioritises image/png over text/plain", () => {
    const v = classifyOutput({
      output_type: "execute_result",
      data: { "image/png": "abc123", "text/plain": "fallback" },
      metadata: {},
      execution_count: 1,
    });
    expect(v).toMatchObject({ kind: "img", mimeType: "image/png", data: "abc123" });
  });

  it("falls back to text/plain", () => {
    const v = classifyOutput({
      output_type: "execute_result",
      data: { "text/plain": "42" },
      metadata: {},
      execution_count: 1,
    });
    expect(v).toMatchObject({ kind: "text", text: "42" });
  });

  it("renders text/html with sanitize", () => {
    const v = classifyOutput({
      output_type: "display_data",
      data: { "text/html": "<p>ok</p><script>bad</script>" },
      metadata: {},
    });
    expect(v.kind).toBe("html");
    if (v.kind === "html") {
      expect(v.html).toContain("<p>");
      expect(v.html).not.toContain("script");
    }
  });

  it("svg wraps in data URI", () => {
    const v = classifyOutput({
      output_type: "display_data",
      data: { "image/svg+xml": "<svg/>" },
      metadata: {},
    });
    expect(v.kind).toBe("svg");
    if (v.kind === "svg") expect(v.src).toMatch(/^data:image\/svg\+xml;base64,/);
  });

  it("unknown for unrecognised output_type", () => {
    expect(classifyOutput({ output_type: "whatever" })).toMatchObject({ kind: "unknown" });
  });
});

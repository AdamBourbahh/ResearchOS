import { describe, expect, it } from "vitest";
import { transcriptionRequest, transcriptionTarget } from "./transcribe";

describe("handwritten page transcription", () => {
  it("targets a Markdown file next to the PDF and names the page image", () => {
    expect(transcriptionTarget("lectures/W3.PDF", 3)).toBe("lectures/W3.p3.md");
    const text = transcriptionRequest("lectures/w3.pdf", 3, ".researchos/agent_context/pages/lectures/w3.pdf.p3.png");
    expect(text).toContain("page 3 of `lectures/w3.pdf`");
    expect(text).toContain("`.researchos/agent_context/pages/lectures/w3.pdf.p3.png`");
    expect(text).toContain("`lectures/w3.p3.md`");
  });
});

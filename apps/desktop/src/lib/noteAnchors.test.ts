import { describe, expect, it } from "vitest";
import { findNoteSection, makeNoteLink } from "./noteAnchors";

describe("note section links", () => {
  it("finds headings and paragraph anchors outside frontmatter and code", () => {
    const text = [
      "---", "description: ignored ^flights", "---", "",
      "```md", "## Aeropuerto", "fake ^flights", "```", "",
      "## Aeropuerto ###", "", "Check the departure board. ^flights", "",
      "Look for your connecting gate.", "^connections", "",
      "Travel details", "--------------",
    ].join("\r\n");
    expect(findNoteSection(text, "aeropuerto")).toBe(10);
    expect(findNoteSection(text, "^flights")).toBe(12);
    expect(findNoteSection(text, "^connections")).toBe(14);
    expect(findNoteSection(text, "Travel details")).toBe(17);
    expect(findNoteSection(text, "^missing")).toBeUndefined();
  });

  it("uses the selected label with a pasted paragraph link or a same-note destination", () => {
    expect(makeNoteLink("[[courses/english-c1/vocabulario/viajes#^vuelos]]", "conexiones"))
      .toBe("[[courses/english-c1/vocabulario/viajes#^vuelos|conexiones]]");
    expect(makeNoteLink("#^connections", "conexiones")).toBe("[[#^connections|conexiones]]");
    expect(makeNoteLink("#", "conexiones")).toBeNull();
  });
});

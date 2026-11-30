import { describe, expect, it } from "vitest";
import { findLinkAt } from "./links";
import { highlightLink, literatureTarget } from "./literatureLinks";

describe("literature links", () => {
  it("round-trips highlight anchors with punctuation in cite keys", () => {
    const markup = highlightLink("key:part.1+2", 7, "label-123");
    const link = findLinkAt(markup, 4);
    expect(link?.kind).toBe("wikilink");
    expect(literatureTarget(link?.target ?? "")).toEqual({
      type: "highlight",
      key: "key:part.1+2",
      page: 7,
      highlight: "label-123",
    });
    expect(literatureTarget("@key#p0.id")).toBeNull();
  });
  it("resolves matrix and cell links without treating a dotted cite key as a column", () => {
    expect(literatureTarget("sota:my-matrix#paper.v2.loss|Loss")).toEqual({
      type: "sotaCell",
      matrix: "my-matrix",
      row: "paper.v2",
      column: "loss",
    });
    expect(literatureTarget("sota:my-matrix")).toEqual({
      type: "sota",
      matrix: "my-matrix",
    });
    expect(literatureTarget("sota:../escape")).toBeNull();
  });
});

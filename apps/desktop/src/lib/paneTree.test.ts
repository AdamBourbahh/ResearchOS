import { describe, expect, it } from "vitest";
import {
  MAX_PANES, closePane, focusNext, focusPane, focusedLeaf, initialPaneState, leaves, noteIdOf, openGraph, openNoteBeside, openNoteInFocused, setGraphScope, splitFocused,
} from "./paneTree";

describe("paneTree", () => {
  it("starts with one empty focused pane", () => {
    const s = initialPaneState();
    expect(leaves(s.root)).toHaveLength(1);
    expect(noteIdOf(focusedLeaf(s))).toBeNull();
  });

  it("splits the focused pane, duplicates its note and focuses the new pane", () => {
    let s = openNoteInFocused(initialPaneState(), "a");
    s = splitFocused(s, "row");
    expect(leaves(s.root).map((l) => noteIdOf(l))).toEqual(["a", "a"]);
    expect(s.focusedId).not.toBe("p1");
    expect(s.root.type === "split" && s.root.dir).toBe("row");
  });

  it("caps at MAX_PANES", () => {
    let s = initialPaneState();
    for (let i = 0; i < 10; i++) s = splitFocused(s, i % 2 ? "row" : "column");
    expect(leaves(s.root)).toHaveLength(MAX_PANES);
    expect(splitFocused(s, "row")).toBe(s);
  });

  it("closing a pane promotes the sibling and moves focus", () => {
    let s = splitFocused(initialPaneState(), "row");
    const second = s.focusedId;
    s = closePane(s, second);
    expect(s.root.type).toBe("leaf");
    expect(s.focusedId).toBe("p1");
  });

  it("closing an unfocused pane keeps focus", () => {
    let s = splitFocused(initialPaneState(), "row");
    const focused = s.focusedId;
    s = closePane(s, "p1");
    expect(s.focusedId).toBe(focused);
    expect(leaves(s.root)).toHaveLength(1);
  });

  it("closing the last pane only empties it", () => {
    const s = closePane(openNoteInFocused(initialPaneState(), "a"), "p1");
    expect(leaves(s.root)).toHaveLength(1);
    expect(noteIdOf(focusedLeaf(s))).toBeNull();
  });

  it("ignores unknown ids", () => {
    const s = splitFocused(initialPaneState(), "row");
    expect(closePane(s, "nope")).toBe(s);
    expect(focusPane(s, "nope")).toBe(s);
  });

  it("focusNext cycles in tree order", () => {
    let s = splitFocused(initialPaneState(), "row");
    s = splitFocused(s, "column");
    const order = leaves(s.root).map((l) => l.id);
    expect(order).toHaveLength(3);
    const seen: string[] = [];
    for (let i = 0; i < 3; i++) {
      s = focusNext(s);
      seen.push(s.focusedId);
    }
    expect(seen.sort()).toEqual([...order].sort());
    expect(s.focusedId).toBe(order[order.indexOf(s.focusedId)]);
  });

  it("openNoteInFocused only touches the focused leaf", () => {
    let s = splitFocused(initialPaneState(), "row");
    s = openNoteInFocused(s, "z");
    const l = leaves(s.root);
    expect(noteIdOf(l[0])).toBeNull();
    expect(noteIdOf(l[1])).toBe("z");
  });

  describe("graph panes", () => {
    const local = { type: "local" as const, note: "a", depth: 1 };

    it("tracks the last focused note so local graphs can follow it", () => {
      let s = openNoteInFocused(initialPaneState(), "a");
      expect(s.lastNoteId).toBe("a");
      s = openGraph(s, { type: "global" });
      expect(focusedLeaf(s)?.content?.kind).toBe("graph");
      expect(s.lastNoteId).toBe("a");
      s = focusPane(s, "p1");
      expect(s.lastNoteId).toBe("a");
    });

    it("opens a graph in a new split beside a note, keeping the note", () => {
      const s = openGraph(openNoteInFocused(initialPaneState(), "a"), local);
      const l = leaves(s.root);
      expect(l.map((x) => x.content?.kind)).toEqual(["note", "graph"]);
      expect(s.focusedId).toBe(l[1]?.id);
    });

    it("uses an empty pane directly and reuses an existing graph pane", () => {
      let s = openGraph(initialPaneState(), { type: "global" });
      expect(leaves(s.root)).toHaveLength(1);
      s = splitFocused(openNoteInFocused(s, "a"), "row");
      s = openGraph(s, { type: "global" });
      s = openGraph(s, local);
      expect(leaves(s.root).filter((l) => l.content?.kind === "graph")).toHaveLength(1);
    });

    it("takes over the focused pane at MAX_PANES", () => {
      let s = openNoteInFocused(initialPaneState(), "a");
      for (let i = 0; i < 5; i++) s = splitFocused(s, i % 2 ? "row" : "column");
      expect(leaves(s.root)).toHaveLength(MAX_PANES);
      s = openGraph(s, { type: "global" });
      expect(leaves(s.root)).toHaveLength(MAX_PANES);
      expect(focusedLeaf(s)?.content?.kind).toBe("graph");
    });

    it("setGraphScope only changes graph panes", () => {
      let s = openGraph(openNoteInFocused(initialPaneState(), "a"), local);
      const g = s.focusedId;
      s = setGraphScope(s, g, { ...local, depth: 3 });
      expect(findContent(s, g)).toEqual({ kind: "graph", scope: { ...local, depth: 3 } });
      expect(setGraphScope(s, "p1", { type: "global" })).toBe(s);
    });

    it("openNoteBeside prefers another pane, else replaces the graph", () => {
      let s = openGraph(openNoteInFocused(initialPaneState(), "a"), { type: "global" });
      const g = s.focusedId;
      s = openNoteBeside(s, "b", g);
      expect(noteIdOf(focusedLeaf(s))).toBe("b");
      expect(findContent(s, g)?.kind).toBe("graph");
      const solo = openNoteBeside(openGraph(initialPaneState(), { type: "global" }), "c", "p1");
      expect(noteIdOf(focusedLeaf(solo))).toBe("c");
    });
  });
});

function findContent(s: ReturnType<typeof initialPaneState>, id: string) {
  return leaves(s.root).find((l) => l.id === id)?.content;
}

describe("agent and cli panes", () => {
  it("opens agent tools beside a note, then reuses the same pane", async () => {
    const { initialPaneState, openNoteInFocused, openAgent, openCli, leaves } = await import("./paneTree");
    let s = openNoteInFocused(initialPaneState(), "a");
    s = openAgent(s, "mcp");
    expect(leaves(s.root).map((l) => l.content?.kind)).toEqual(["note", "agent"]);
    s = openAgent(s, "mcp");
    expect(leaves(s.root)).toHaveLength(2);
    expect(leaves(s.root)[1]?.content).toEqual({ kind: "agent", tab: "mcp" });
    s = openCli(s, "claude");
    expect(leaves(s.root).map((l) => l.content?.kind)).toEqual(["note", "agent", "cli"]);
    s = openCli(s, null);
    expect(leaves(s.root)).toHaveLength(3);
  });
});

describe("file viewer pane", () => {
  it("opens beside the focused note and reuses one viewer for the next file", async () => {
    const { initialPaneState, openNoteInFocused, openFile, leaves } = await import("./paneTree");
    let s = openFile(initialPaneState(), "img/a.png", "image");
    expect(leaves(s.root).map((l) => l.content)).toEqual([{ kind: "file", path: "img/a.png", fileKind: "image" }]);
    s = openNoteInFocused(initialPaneState(), "n");
    s = openFile(s, "img/a.png", "image");
    s = openFile(s, "talk.mp4", "video");
    expect(leaves(s.root).map((l) => l.content)).toEqual([
      { kind: "note", id: "n" },
      { kind: "file", path: "talk.mp4", fileKind: "video" },
    ]);
    expect(s.focusedId).toBe(leaves(s.root)[1]?.id);
  });
});

describe("pane back history", () => {
  it("goes back to what the pane showed before, skipping view refinements", async () => {
    const { initialPaneState, openNoteInFocused, openLiterature, openLab, goBack, setGraphScope, openGraph, leaves, BACK_LIMIT } = await import("./paneTree");
    const lit = (st: ReturnType<typeof initialPaneState>) => leaves(st.root).find((l) => l.id === st.focusedId);
    let s = openLiterature(openNoteInFocused(initialPaneState(), "notes/a"), { type: "library" });
    expect(leaves(s.root)).toHaveLength(2);
    expect(lit(s)?.back).toBeUndefined();
    s = openLiterature(s, { type: "library", importing: true });
    expect(lit(s)?.back).toBeUndefined();
    s = openLiterature(s, { type: "paper", key: "k1" });
    s = openLiterature(s, { type: "paper", key: "k2" });
    s = goBack(s, s.focusedId);
    expect(lit(s)?.content).toEqual({ kind: "literature", view: { type: "paper", key: "k1" } });
    s = goBack(s, s.focusedId);
    expect(lit(s)?.content).toEqual({ kind: "literature", view: { type: "library", importing: true } });
    expect(goBack(s, s.focusedId)).toBe(s);

    let one = openLab(initialPaneState(), "runs");
    one = openNoteInFocused(one, "notes/b");
    one = goBack(one, one.focusedId);
    expect(leaves(one.root)[0]?.content).toMatchObject({ kind: "lab", tab: "runs" });

    let g = openGraph(initialPaneState(), { type: "local", note: "a", depth: 1 });
    g = setGraphScope(g, g.focusedId, { type: "local", note: "b", depth: 2 });
    expect(leaves(g.root)[0]?.back).toBeUndefined();

    let many = initialPaneState();
    for (let i = 0; i < BACK_LIMIT + 5; i++) many = openNoteInFocused(many, `n${i}`);
    expect(leaves(many.root)[0]?.back).toHaveLength(BACK_LIMIT);
  });
});

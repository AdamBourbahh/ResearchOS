import { describe, expect, it } from "vitest";
import {
  MAX_PANES, closePane, focusNext, focusPane, focusedLeaf, initialPaneState, leaves, openNoteInFocused, splitFocused,
} from "./paneTree";

describe("paneTree", () => {
  it("starts with one empty focused pane", () => {
    const s = initialPaneState();
    expect(leaves(s.root)).toHaveLength(1);
    expect(focusedLeaf(s)?.noteId).toBeNull();
  });

  it("splits the focused pane, duplicates its note and focuses the new pane", () => {
    let s = openNoteInFocused(initialPaneState(), "a");
    s = splitFocused(s, "row");
    expect(leaves(s.root).map((l) => l.noteId)).toEqual(["a", "a"]);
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
    expect(focusedLeaf(s)?.noteId).toBeNull();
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
    expect(l[0]?.noteId).toBeNull();
    expect(l[1]?.noteId).toBe("z");
  });
});
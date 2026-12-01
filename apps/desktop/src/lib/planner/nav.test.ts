import { describe, expect, it } from "vitest";
import { COMMANDS } from "../../commands";
import { BINDINGS, resolveCommand } from "../../keymap";
import { initialPaneState, leaves, openPlanner, PLANNER_KINDS } from "../paneTree";
import { NAV_ITEMS } from "./nav";

describe("planner wiring", () => {
  it("every rail entry runs a registered command", () => {
    const ids = new Set(COMMANDS.map((c) => c.id));
    for (const i of NAV_ITEMS) expect(ids.has(i.command) || i.command === "nav.notes", i.command).toBe(true);
  });

  it("registers the planner and focus commands for the palette", () => {
    const ids = COMMANDS.map((c) => c.id);
    for (const id of ["planner.today", "planner.tasks", "planner.schedule", "planner.focus", "planner.grades", "planner.settings", "planner.quickAdd", "focus.start", "focus.stop"]) expect(ids).toContain(id);
  });

  it("registers the Files and Inbox commands for the palette", () => {
    const ids = COMMANDS.map((c) => c.id);
    for (const id of ["files.open", "files.duplicates", "inbox.open", "inbox.capture"]) expect(ids).toContain(id);
  });

  it("binds Ctrl+Shift+I to quick capture", () => {
    const e = { ctrlKey: true, metaKey: false, altKey: false, shiftKey: true, key: "I" };
    expect(resolveCommand(e)).toBe("inbox.capture");
    expect(BINDINGS.filter((b) => b.commandId === "inbox.capture")).toHaveLength(1);
  });

  it("opens Files and Inbox as planner panes", () => {
    let s = initialPaneState();
    s = openPlanner(s, "files");
    s = openPlanner(s, "inbox");
    expect(leaves(s.root).map((l) => l.content?.kind)).toEqual(["files", "inbox"]);
    expect(PLANNER_KINDS).toEqual(expect.arrayContaining(["files", "inbox"]));
  });

  it("binds Ctrl+Shift+N to quick add without disturbing Ctrl+N", () => {
    const e = { ctrlKey: true, metaKey: false, altKey: false, shiftKey: true, key: "N" };
    expect(resolveCommand(e)).toBe("planner.quickAdd");
    expect(resolveCommand({ ...e, shiftKey: false, key: "n" })).toBe("note.new");
    expect(BINDINGS.filter((b) => b.commandId === "planner.quickAdd")).toHaveLength(1);
  });

  it("opens one pane per planner kind and focuses it again instead of splitting", () => {
    let s = initialPaneState();
    for (const kind of PLANNER_KINDS) s = openPlanner(s, kind);
    const kinds = leaves(s.root).map((l) => l.content?.kind);
    expect(new Set(kinds).size).toBe(kinds.length);
    const n = leaves(s.root).length;
    const again = openPlanner(s, kinds[0] as (typeof PLANNER_KINDS)[number]);
    expect(leaves(again.root)).toHaveLength(n);
    expect(leaves(again.root).find((l) => l.id === again.focusedId)?.content?.kind).toBe(kinds[0]);
  });
});

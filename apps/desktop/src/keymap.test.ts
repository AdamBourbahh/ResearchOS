import { describe, expect, it, vi } from "vitest";
import { COMMANDS } from "./commands";
import { BINDINGS, matchCombo, parseCombo, resolveCommand, type KeyEventLike } from "./keymap";

const ev = (o: Partial<KeyEventLike> & { key: string }): KeyEventLike => ({
  ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...o,
});

describe("keymap", () => {
  it("parses combos", () => {
    expect(parseCombo("Ctrl+Shift+\\")).toEqual({ key: "\\", mod: true, shift: true, alt: false });
    expect(parseCombo("Ctrl+K")).toEqual({ key: "k", mod: true, shift: false, alt: false });
  });

  it("treats Ctrl and Cmd alike", () => {
    expect(resolveCommand(ev({ key: "k", ctrlKey: true }))).toBe("palette.open");
    expect(resolveCommand(ev({ key: "K", metaKey: true }))).toBe("palette.open");
  });

  it("distinguishes Ctrl+\\ from Ctrl+Shift+\\ (shifted key reports '|')", () => {
    expect(resolveCommand(ev({ key: "\\", code: "Backslash", ctrlKey: true }))).toBe("pane.splitRight");
    expect(resolveCommand(ev({ key: "|", code: "Backslash", ctrlKey: true, shiftKey: true }))).toBe("pane.splitDown");
  });

  it("requires the modifier and rejects extras", () => {
    expect(resolveCommand(ev({ key: "w" }))).toBeNull();
    expect(resolveCommand(ev({ key: "w", ctrlKey: true, altKey: true }))).toBeNull();
    expect(resolveCommand(ev({ key: "w", ctrlKey: true }))).toBe("pane.close");
  });

  it("wires every command shortcut exactly once", () => {
    for (const c of COMMANDS.filter((c) => c.shortcut)) {
      expect(BINDINGS.filter((b) => b.commandId === c.id)).toHaveLength(1);
    }
    const combos = BINDINGS.map((b) => JSON.stringify(b.combo));
    expect(new Set(combos).size).toBe(combos.length);
  });

  it("matchCombo handles ] via code", () => {
    expect(matchCombo(ev({ key: "]", ctrlKey: true }), parseCombo("Ctrl+]"))).toBe(true);
  });

  it("binds the Phase 2 shortcuts", () => {
    expect(resolveCommand(ev({ key: "B", ctrlKey: true, shiftKey: true }))).toBe("pane.toggleBacklinks");
    expect(resolveCommand(ev({ key: "G", ctrlKey: true, shiftKey: true }))).toBe("graph.global");
    expect(resolveCommand(ev({ key: "n", ctrlKey: true }))).toBe("note.new");
    expect(resolveCommand(ev({ key: "n", metaKey: true }))).toBe("note.new");
  });

  it("registers the Phase 2 commands for the palette", () => {
    const ids = COMMANDS.map((c) => c.id);
    for (const id of ["pane.toggleBacklinks", "note.new", "graph.global", "graph.local", "editor.toggleVim"]) expect(ids).toContain(id);
  });
});

it("binds Ctrl+Shift+A to the Agent Hub", () => {
  expect(resolveCommand(ev({ key: "A", ctrlKey: true, shiftKey: true }))).toBe("agent.open");
});

describe("text-editing shortcuts", () => {
  it("Alt+Left goes back except while typing", async () => {
    const { installKeymap } = await import("./keymap");
    const run = vi.fn();
    const off = installKeymap(window, run);
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", altKey: true }));
    const input = document.createElement("input");
    document.body.append(input);
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", altKey: true, bubbles: true }));
    off();
    input.remove();
    expect(run.mock.calls).toEqual([["pane.back"]]);
  });
});

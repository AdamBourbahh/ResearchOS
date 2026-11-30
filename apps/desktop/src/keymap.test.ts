import { describe, expect, it } from "vitest";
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
});
import { COMMANDS, PALETTE_SHORTCUT } from "./commands";

export interface Combo { key: string; mod: boolean; shift: boolean; alt: boolean }
export interface Binding { combo: Combo; commandId: string }
export interface KeyEventLike { key: string; code?: string; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean }

export const PALETTE_COMMAND = "palette.open";

const CODE_ALIASES: Record<string, string> = { "\\": "Backslash", "]": "BracketRight", "[": "BracketLeft" };

/** "Ctrl+Shift+\\" -> { key: "\\", mod: true, shift: true }. Ctrl and Cmd are both "mod". */
export function parseCombo(spec: string): Combo {
  const parts = spec.split("+");
  const key = parts.pop() ?? "";
  const mods = parts.map((p) => p.toLowerCase());
  return {
    key: key.toLowerCase(),
    mod: mods.includes("ctrl") || mods.includes("cmd") || mods.includes("mod"),
    shift: mods.includes("shift"),
    alt: mods.includes("alt"),
  };
}

export function matchCombo(e: KeyEventLike, c: Combo): boolean {
  if ((e.ctrlKey || e.metaKey) !== c.mod || e.shiftKey !== c.shift || e.altKey !== c.alt) return false;
  if (e.key.toLowerCase() === c.key) return true;
  const code = CODE_ALIASES[c.key];
  return code !== undefined && e.code === code;
}

export const BINDINGS: readonly Binding[] = [
  { combo: parseCombo(PALETTE_SHORTCUT), commandId: PALETTE_COMMAND },
  ...COMMANDS.flatMap((c) => (c.shortcut ? [{ combo: parseCombo(c.shortcut), commandId: c.id }] : [])),
];

export function resolveCommand(e: KeyEventLike, bindings: readonly Binding[] = BINDINGS): string | null {
  return bindings.find((b) => matchCombo(e, b.combo))?.commandId ?? null;
}

/** Wire the one global keymap; returns the cleanup. */
export function installKeymap(target: Window, run: (commandId: string) => void): () => void {
  const onKey = (e: KeyboardEvent) => {
    const id = resolveCommand(e);
    if (!id) return;
    e.preventDefault();
    run(id);
  };
  target.addEventListener("keydown", onKey);
  return () => target.removeEventListener("keydown", onKey);
}

export function formatShortcut(spec: string): string {
  const mac = typeof navigator !== "undefined" && /mac/i.test(navigator.platform);
  return mac ? spec.replace(/Ctrl/g, "\u2318").replace(/Shift/g, "\u21E7").replace(/\+/g, "") : spec;
}
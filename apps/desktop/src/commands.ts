import type { CommandEntry } from "./bindings/CommandEntry";

export interface CommandDef {
  id: string;
  title: string;
  shortcut: string | null;
  keywords: string[];
}

export const COMMANDS: readonly CommandDef[] = [
  { id: "pane.splitRight", title: "Split pane right", shortcut: "Ctrl+\\", keywords: ["split", "pane", "vertical", "side"] },
  { id: "pane.splitDown", title: "Split pane down", shortcut: "Ctrl+Shift+\\", keywords: ["split", "pane", "horizontal", "below"] },
  { id: "pane.close", title: "Close pane", shortcut: "Ctrl+W", keywords: ["close", "pane", "remove"] },
  { id: "pane.focusNext", title: "Focus next pane", shortcut: "Ctrl+]", keywords: ["focus", "pane", "cycle", "next"] },
  { id: "theme.toggle", title: "Toggle light/dark theme", shortcut: null, keywords: ["theme", "dark", "light", "appearance"] },
  { id: "workspace.open", title: "Open workspace\u2026", shortcut: null, keywords: ["workspace", "folder", "open"] },
  { id: "workspace.create", title: "New workspace\u2026", shortcut: null, keywords: ["workspace", "folder", "create", "new"] },
  { id: "workspace.switch", title: "Switch workspace\u2026", shortcut: null, keywords: ["workspace", "recent", "switch"] },
  { id: "sidebar.toggle", title: "Toggle sidebar", shortcut: "Ctrl+B", keywords: ["sidebar", "notes", "hide", "show"] },
  { id: "index.status", title: "Show index status", shortcut: null, keywords: ["index", "status", "files", "notes", "scan"] },
];

export const PALETTE_SHORTCUT = "Ctrl+K";

export function commandEntries(): CommandEntry[] {
  return COMMANDS.map((c) => ({ id: c.id, title: c.title, keywords: c.keywords, shortcut: c.shortcut }));
}

export function shortcutFor(commandId: string): string | null {
  return COMMANDS.find((c) => c.id === commandId)?.shortcut ?? null;
}
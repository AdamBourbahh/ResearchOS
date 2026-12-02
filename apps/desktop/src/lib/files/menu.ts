import type { FileEntry } from "../../bindings/FileEntry";
import { canSync } from "../notebooklm";
import type { Selection } from "./selection";

/** Everything the Files pane can do to its selection; keys, toolbar and context menu all map onto these. */
export type FileAction = "open" | "openExternal" | "reveal" | "rename" | "move" | "copy" | "tags" | "trash" | "newFolder" | "up" | "syncNotebook";

export interface MenuSpec { id: FileAction; label: string; shortcut?: string; danger?: boolean }

/** Selected entries in list order. */
export const selectedEntries = (entries: readonly FileEntry[], sel: Selection): FileEntry[] => entries.filter((e) => sel.selected.has(e.path));

/** Context-menu entries for the current targets; no target = the empty-space menu. */
export function menuFor(targets: readonly FileEntry[]): MenuSpec[] {
  const first = targets[0];
  if (!first) return [{ id: "newFolder", label: "New folder", shortcut: "F7" }];
  const common: MenuSpec[] = [
    ...(targets.some((t) => t.kind !== "folder" && canSync(t.path)) ? [{ id: "syncNotebook", label: "Sync to Gemini Notebook" } satisfies MenuSpec] : []),
    { id: "move", label: "Move to…", shortcut: "F6" },
    { id: "copy", label: "Copy to…", shortcut: "F5" },
    { id: "tags", label: "Tags…", shortcut: "T" },
    { id: "trash", label: "Move to Recycle Bin", shortcut: "Delete", danger: true },
  ];
  if (targets.length > 1) return common;
  const folder = first.kind === "folder";
  return [
    { id: "open", label: folder ? "Open folder" : first.kind === "note" ? "Open as note" : "Open", shortcut: "Enter" },
    ...(folder ? [] : [{ id: "openExternal", label: "Open with default app" } satisfies MenuSpec]),
    { id: "reveal", label: "Show in folder" },
    { id: "rename", label: "Rename", shortcut: "F2" },
    ...common,
  ];
}

/** Toolbar enablement: which actions make sense for `count` selected entries. */
export function enabledFor(action: FileAction, targets: readonly FileEntry[]): boolean {
  switch (action) {
    case "newFolder": return true;
    case "up": return true;
    case "rename":
    case "reveal":
    case "open": return targets.length === 1;
    case "openExternal": return targets.length === 1 && targets[0]?.kind !== "folder";
    case "move":
    case "copy":
    case "tags":
    case "trash": return targets.length > 0;
    case "syncNotebook": return targets.some((t) => t.kind !== "folder" && canSync(t.path));
  }
}

import type { FileEntry } from "../../bindings/FileEntry";
import { cleanFolder, joinPath } from "../files/path";

const MAX = 8;

/** `Notes/ma` -> parent `Notes`, prefix `ma` (what to list, and what to match against). */
export function splitFolderInput(text: string): { parent: string; prefix: string } {
  const slashed = text.replace(/\\/g, "/");
  const at = slashed.lastIndexOf("/");
  return { parent: cleanFolder(slashed.slice(0, at + 1)), prefix: slashed.slice(at + 1).trim().toLowerCase() };
}

/**
 * Folder suggestions for the "File to..." field: sub-folders of the typed parent (from `files_list`, only
 * known for the active workspace) that match the typed prefix, then matching recent folders.
 */
export function rankFolders(text: string, listed: readonly FileEntry[] | null, recent: readonly string[]): string[] {
  const { parent, prefix } = splitFolderInput(text);
  const typed = cleanFolder(text);
  const out: string[] = [];
  const add = (path: string) => {
    if (path && path !== typed && !out.includes(path)) out.push(path);
  };
  if (!typed) recent.forEach(add);
  const starts = (listed ?? []).filter((f) => f.kind === "folder" && f.name.toLowerCase().startsWith(prefix));
  const has = (listed ?? []).filter((f) => f.kind === "folder" && !f.name.toLowerCase().startsWith(prefix) && f.name.toLowerCase().includes(prefix));
  [...starts, ...has].forEach((f) => add(joinPath(parent || null, f.name)));
  if (typed) recent.filter((r) => r.toLowerCase().includes(typed.toLowerCase())).forEach(add);
  return out.slice(0, MAX);
}

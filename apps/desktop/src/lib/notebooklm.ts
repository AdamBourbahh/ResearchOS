import type { SourceSyncState } from "../bindings/SourceSyncState";

/** Mirrors `core_notebooklm::binding::{NATIVE_EXTENSIONS, CONVERTED_EXTENSIONS}`. */
const SYNCABLE = new Set(["pdf", "md", "txt", "docx", "csv", "pptx", "epub", "tex", "ipynb"]);

/** Whether a workspace file can become a Gemini Notebook source. */
export function canSync(path: string): boolean {
  const dot = path.lastIndexOf(".");
  return dot > path.lastIndexOf("/") && SYNCABLE.has(path.slice(dot + 1).toLowerCase());
}

export const SYNC_LABEL: Record<SourceSyncState, string> = {
  synced: "Synced to the notebook",
  modifiedLocally: "Modified locally since the last sync",
  notSynced: "Not synced to the notebook",
};

/** Tailwind classes (theme tokens) of the sync badge dot. */
export const SYNC_DOT: Record<SourceSyncState, string> = {
  synced: "bg-ok",
  modifiedLocally: "bg-warn",
  notSynced: "border border-line-strong",
};

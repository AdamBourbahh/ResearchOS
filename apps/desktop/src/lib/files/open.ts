import type { FileEntry } from "../../bindings/FileEntry";
import { filesOpenExternal, filesReveal } from "../../ipc/files";
import { useFiles } from "../../stores/files";
import { usePanes } from "../../stores/panes";
import { reportError } from "../../stores/toast";
import { noteIdOf } from "./path";
import { paperKeyForPdf } from "./preview";

export const openExternal = (path: string): void => void filesOpenExternal(path).catch(reportError);
export const revealInExplorer = (path: string): void => void filesReveal(path).catch(reportError);

/** Enter / double-click: folders navigate, notes/CSV/library papers open in their views, every other file in the file viewer pane. */
export function openEntry(entry: FileEntry): void {
  const key = entry.kind === "pdf" ? paperKeyForPdf(entry.path) : null;
  if (entry.kind === "folder") void useFiles.getState().navigate(entry.path);
  else if (entry.kind === "note") void usePanes.getState().openNote(noteIdOf(entry.path));
  else if (entry.kind === "csv") useFiles.getState().requestSheet(entry.path);
  else if (key) usePanes.getState().showLiterature({ type: "paper", key });
  else usePanes.getState().showFile(entry.path, entry.kind);
}

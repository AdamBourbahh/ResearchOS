import type { NoteContent } from "../bindings/NoteContent";
import { toIpcError } from "../ipc/core";
import { noteCreate, noteResolve } from "../ipc/notes";
import { embedTypeOf, splitTarget, type LinkToken } from "./links";
import { usePanes } from "../stores/panes";
import { notify, reportError } from "../stores/toast";
import { useWorkspace } from "../stores/workspace";
import { chartRequest } from "./labEmbed";
import { literatureTarget } from "./literatureLinks";
import { workbenchVisible } from "./workbenchVisibility";

/** Create a note from a title and open it in the focused pane with the cursor at the end. */
export async function createNote(title: string, folder: string | null = null): Promise<NoteContent | null> {
  const name = title.trim();
  if (!name) return null;
  try {
    const content = await noteCreate({ title: name, folder });
    usePanes.getState().openLoaded(content, "end");
    void useWorkspace.getState().refreshNotes();
    return content;
  } catch (e) {
    reportError(toIpcError(e));
    return null;
  }
}

/** Offer to create a note that does not exist yet. */
export function offerCreate(title: string): void {
  notify(`No note called "${title}" yet`, { label: "Create note", run: () => void createNote(title) });
}

/** Ctrl/Cmd+click on a link token in the editor. */
export async function followLink(tok: Pick<LinkToken, "kind" | "target">, source?: string): Promise<void> {
  if (tok.kind === "citation") {
    usePanes.getState().showLiterature({ type: "paper", key: tok.target });
    return;
  }
  const target = literatureTarget(tok.target);
  if (target) {
    const panes = usePanes.getState();
    switch (target.type) {
      case "paper": panes.showLiterature({ type: "paper", key: target.key }); return;
      case "highlight": panes.showLiterature({ type: "paper", key: target.key, page: target.page, highlight: target.highlight }); return;
      case "sota": panes.showLiterature({ type: "sota", id: target.matrix }); return;
      case "sotaCell": panes.showLiterature({ type: "sota", id: target.matrix, row: target.row, column: target.column }); return;
    }
  }
  const embed = embedTypeOf(tok.target);
  if (embed === "hypothesis" || embed === "chart") {
    if (!workbenchVisible.lab) return;
    try {
      if (embed === "chart") {
        usePanes.getState().showLab("runs", chartRequest(tok.target).runIds[0]);
      } else {
        const id = tok.target.slice(tok.target.indexOf(":") + 1).split("|")[0]!.trim();
        usePanes.getState().showLab("hypotheses", id);
      }
    } catch (e) {
      reportError(e);
    }
    return;
  }
  if (embed) {
    notify("Invalid literature link");
    return;
  }
  try {
    const { page, heading } = splitTarget(tok.target);
    const id = page ? await noteResolve(tok.target) : source;
    if (id) await usePanes.getState().openNote(id, heading ? { section: heading } : undefined);
    else if (page) offerCreate(page);
  } catch (e) {
    reportError(e);
  }
}

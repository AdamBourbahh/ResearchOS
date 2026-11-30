import type { NoteContent } from "../bindings/NoteContent";
import { toIpcError } from "../ipc/core";
import { noteCreate, noteResolve } from "../ipc/notes";
import { embedTypeOf, splitTarget, type LinkToken } from "./links";
import { usePanes } from "../stores/panes";
import { notify, reportError } from "../stores/toast";
import { useWorkspace } from "../stores/workspace";
import { chartRequest } from "./labEmbed";
import { literatureTarget } from "./literatureLinks";

/** Create a note from a title and open it in the focused pane with the cursor at the end. */
export async function createNote(title: string): Promise<NoteContent | null> {
  const name = title.trim();
  if (!name) return null;
  try {
    const content = await noteCreate({ title: name, folder: null });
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
export async function followLink(tok: Pick<LinkToken, "kind" | "target">): Promise<void> {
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
  if(embed==="hypothesis") {usePanes.getState().showLab("hypotheses",tok.target.slice(tok.target.indexOf(":")+1).split("|")[0]!.trim());return;}
  if(embed==="chart") {try {const request=chartRequest(tok.target);usePanes.getState().showLab("runs",request.runIds[0]);}catch(e){reportError(e);}return;}
  if (embed) {
    notify("Invalid literature link");
    return;
  }
  try {
    const id = await noteResolve(tok.target);
    if (id) await usePanes.getState().openNote(id);
    else offerCreate(splitTarget(tok.target).page || tok.target);
  } catch (e) {
    reportError(e);
  }
}

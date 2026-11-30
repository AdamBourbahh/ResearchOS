import type { NoteContent } from "../bindings/NoteContent";
import { toIpcError } from "../ipc/core";
import { noteCreate, noteResolve } from "../ipc/notes";
import { embedTypeOf, splitTarget, type LinkToken } from "./links";
import { usePanes } from "../stores/panes";
import { notify, reportError } from "../stores/toast";
import { useWorkspace } from "../stores/workspace";
import { chartRequest } from "./labEmbed";

const EMBED_LABEL = { chart: "Chart", sota: "SOTA matrix", hypothesis: "Hypothesis" } as const;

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
    notify(`Paper @${tok.target}: the reader lands with the Literature phase`);
    return;
  }
  const embed = embedTypeOf(tok.target);
  if(embed==="hypothesis") {usePanes.getState().showLab("hypotheses",tok.target.slice(tok.target.indexOf(":")+1).split("|")[0]!.trim());return;}
  if(embed==="chart") {try {const request=chartRequest(tok.target);usePanes.getState().showLab("runs",request.runIds[0]);}catch(e){reportError(e);}return;}
  if (embed) {
    notify(`${EMBED_LABEL[embed]} embeds get a live view in a later phase`);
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

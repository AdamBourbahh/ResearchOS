import type { NoteContent } from "../bindings/NoteContent";
import type { WorkspaceId } from "../bindings/WorkspaceId";
import { toIpcError } from "../ipc/core";
import { noteCreate, noteLocate } from "../ipc/notes";
import { embedTypeOf, splitTarget, type LinkToken } from "./links";
import { usePanes, type Reveal } from "../stores/panes";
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

/** Open a note of the open workspace (`workspace` null), or switch to its workspace first. */
export async function openNoteIn(workspace: WorkspaceId | null, id: string, at?: Reveal["at"]): Promise<void> {
  const ws = useWorkspace.getState();
  if (workspace && workspace !== ws.current?.id) {
    const target = ws.recents.find((w) => w.id === workspace && w.available);
    if (!target) {
      notify("That workspace is not available on this device");
      return;
    }
    if (!(await ws.open(target.root))) return;
  }
  await usePanes.getState().openNote(id, at);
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
    const at = heading ? { section: heading } : undefined;
    if (!page) {
      if (source) await usePanes.getState().openNote(source, at);
      return;
    }
    const found = await noteLocate(tok.target);
    if (found) await openNoteIn(found.workspace, found.id, at);
    else offerCreate(page);
  } catch (e) {
    reportError(e);
  }
}

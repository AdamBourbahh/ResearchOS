import type { NoteFileOperation } from "../bindings/NoteFileOperation";
import { noteFileOperation } from "../ipc/notes";
import { indexStatus } from "../ipc/workspace";
import { usePanes } from "../stores/panes";
import { notify, reportError } from "../stores/toast";
import { useUi } from "../stores/ui";
import { useWorkspace } from "../stores/workspace";
import { emitApp, flushBeforeFileChange } from "./bus";

export async function changeNoteFiles(operation: NoteFileOperation, directory: boolean) {
  const root = useWorkspace.getState().current?.root;
  if (!root || useUi.getState().noteFilesBusy) return null;
  useUi.setState({ noteFilesBusy: true });

  try {
    await flushBeforeFileChange();
    if (useWorkspace.getState().current?.root !== root) return null;
    const result = await noteFileOperation(operation);
    if (useWorkspace.getState().current?.root !== root) return null;
    if (operation.type !== "copy" && operation.path !== result.destination) {
      await usePanes.getState().remapNotePaths(operation.path, result.destination, directory);
    }
    emitApp({ type: "index", paths: null });
    const [, stats] = await Promise.all([
      useWorkspace.getState().refreshNotes(),
      indexStatus().catch(() => null),
    ]);
    if (useWorkspace.getState().current?.root !== root) return null;
    if (stats) useWorkspace.setState({ stats });
    if (operation.type === "trash") notify("Moved to Trash");
    else if (operation.type === "copy") notify("Copied");
    else if (operation.path !== result.destination) {
      const done = operation.name ? "Renamed" : "Moved";
      notify(result.linksUpdated ? `${done} · ${result.linksUpdated} ${result.linksUpdated === 1 ? "link" : "links"} updated` : done);
    }
    return result;
  } catch (e) {
    reportError(e);
    return null;
  } finally {
    useUi.setState({ noteFilesBusy: false });
  }
}

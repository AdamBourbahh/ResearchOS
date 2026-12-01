import type { FileTo } from "../../bindings/FileTo";
import type { InboxItem } from "../../bindings/InboxItem";
import type { WorkspaceId } from "../../bindings/WorkspaceId";
import { cleanFolder, nameOf } from "../files/path";
import { normalizeTags } from "../files/tags";

export interface FileToDraft {
  workspace: WorkspaceId;
  /** Free text; may use `\` or leading/trailing slashes. */
  folder: string;
  tags: readonly string[];
  /** New file name; empty or equal to the current name keeps it. */
  name: string;
}

export function buildFileTo(item: InboxItem, draft: FileToDraft): FileTo {
  const name = draft.name.trim();
  return {
    item: item.path,
    workspace: draft.workspace,
    folder: cleanFolder(draft.folder),
    tags: normalizeTags([...item.tags, ...draft.tags]),
    name: name && name !== nameOf(item.path) ? name : null,
  };
}

const RECENT_KEY = "researchos.inbox.recentFolders";
const RECENT_MAX = 6;

export function readRecentFolders(workspace: WorkspaceId, storage: Pick<Storage, "getItem"> = localStorage): string[] {
  try {
    const all = JSON.parse(storage.getItem(RECENT_KEY) ?? "{}") as Record<string, unknown>;
    const list = all[workspace];
    return Array.isArray(list) ? list.filter((x): x is string => typeof x === "string") : [];
  } catch {
    return [];
  }
}

export function rememberFolder(workspace: WorkspaceId, folder: string, storage: Pick<Storage, "getItem" | "setItem"> = localStorage): void {
  const clean = cleanFolder(folder);
  if (!clean) return;
  try {
    const all = JSON.parse(storage.getItem(RECENT_KEY) ?? "{}") as Record<string, string[]>;
    all[workspace] = [clean, ...(all[workspace] ?? []).filter((f) => f !== clean)].slice(0, RECENT_MAX);
    storage.setItem(RECENT_KEY, JSON.stringify(all));
  } catch { /* recents are a convenience */ }
}

import { useEffect, useId, useMemo, useState, type KeyboardEvent } from "react";
import type { FileEntry } from "../../bindings/FileEntry";
import type { TagCount } from "../../bindings/TagCount";
import type { WorkspaceId } from "../../bindings/WorkspaceId";
import { filesList } from "../../ipc/files";
import { cleanFolder, nameOf } from "../../lib/files/path";
import { readRecentFolders } from "../../lib/inbox/fileTo";
import { rankFolders, splitFolderInput } from "../../lib/inbox/suggest";
import { useFiles } from "../../stores/files";
import { useInbox } from "../../stores/inbox";
import { useWorkspace } from "../../stores/workspace";
import { Modal } from "../files/FileDialogs";
import { TagEditor } from "../files/TagEditor";
import { btn, btnPrimary, field } from "../planner/ui";

const NO_TAGS: readonly TagCount[] = [];

/** Open while `filing` is set in the inbox store. */
export function FileToDialog() {
  const filing = useInbox((s) => s.filing);
  if (!filing || filing.length === 0) return null;
  return <FileToForm paths={filing} />;
}

function FileToForm({ paths }: { paths: string[] }) {
  const items = useInbox((s) => s.items);
  const staged = useInbox((s) => s.staged);
  const workspaces = useWorkspace((s) => s.recents).filter((w) => w.available);
  const activeId = useWorkspace((s) => s.current?.id ?? null);
  const knownTags = useFiles((s) => s.tagCounts);
  const chosen = useMemo(() => items.filter((i) => paths.includes(i.path)), [items, paths]);
  const single = chosen.length === 1 ? chosen[0] ?? null : null;

  const [workspace, setWorkspace] = useState<WorkspaceId | "">(() => workspaces.find((w) => w.id === activeId)?.id ?? workspaces[0]?.id ?? "");
  const [folder, setFolder] = useState("");
  const [tags, setTags] = useState<string[]>([]);
  const [name, setName] = useState(single ? nameOf(single.path) : "");
  const [listed, setListed] = useState<FileEntry[] | null>(null);
  const [cursor, setCursor] = useState(-1);
  const [busy, setBusy] = useState(false);
  const listId = useId();

  const isActive = workspace !== "" && workspace === activeId;
  const parent = splitFolderInput(folder).parent;
  const recent = useMemo(() => (workspace ? readRecentFolders(workspace) : []), [workspace]);

  useEffect(() => {
    if (!isActive) {
      setListed(null);
      return;
    }
    let current = true;
    filesList({ folder: parent || null, tags: [], kinds: ["folder"], showHidden: false }).then(
      (list) => current && setListed(list),
      () => current && setListed([]),
    );
    return () => { current = false; };
  }, [isActive, parent]);

  const options = useMemo(() => rankFolders(folder, listed, recent), [folder, listed, recent]);
  const staging = single ? staged[single.path] ?? [] : [];

  const close = () => useInbox.getState().setFiling(null);
  const canSubmit = workspace !== "" && !busy && chosen.length > 0;
  const heading = single ? `File ${single.name}` : `File ${chosen.length} items`;

  const submit = async () => {
    if (!canSubmit) return;
    setBusy(true);
    const names = single && name.trim() ? { [single.path]: name } : {};
    const ok = await useInbox.getState().fileTo(chosen.map((i) => i.path), { workspace, folder, tags }, names);
    setBusy(false);
    const left = paths.filter((p) => useInbox.getState().items.some((i) => i.path === p));
    if (ok || left.length === 0) close();
    else useInbox.getState().setFiling(left);
  };

  const onFolderKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "ArrowDown" && options.length) { e.preventDefault(); setCursor((c) => Math.min(options.length - 1, c + 1)); }
    else if (e.key === "ArrowUp" && options.length) { e.preventDefault(); setCursor((c) => Math.max(-1, c - 1)); }
    else if (e.key === "Tab" && !e.shiftKey && options[Math.max(cursor, 0)]) {
      e.preventDefault();
      setFolder(`${options[Math.max(cursor, 0)]}/`);
      setCursor(-1);
    } else if (e.key === "Enter" && !e.ctrlKey && !e.metaKey) {
      e.preventDefault();
      const pick = options[cursor];
      if (pick) {
        setFolder(`${pick}/`);
        setCursor(-1);
      } else void submit();
    }
  };

  return (
    <Modal label="File to" onClose={close} width={500}>
      <form data-testid="file-to-dialog" className="grid gap-3" onSubmit={(e) => { e.preventDefault(); void submit(); }}
        onKeyDown={(e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); void submit(); } }}>
        <h3 className="truncate text-lg font-semibold">{heading}</h3>

        <label className="grid gap-1 text-xs text-dim">Workspace
          {workspaces.length === 0 ? (
            <span role="alert" className="text-sm text-warn">No workspace to file into. Create or open one first.</span>
          ) : (
            <select data-testid="file-to-workspace" aria-label="Workspace" value={workspace} onChange={(e) => { setWorkspace(e.target.value); setFolder(""); setCursor(-1); }} className={field}>
              {workspaces.map((w) => <option key={w.id} value={w.id}>{w.name}</option>)}
            </select>
          )}
        </label>

        <div className="relative grid gap-1 text-xs text-dim">
          <label htmlFor={`${listId}-folder`}>Folder</label>
          <input id={`${listId}-folder`} autoFocus data-testid="file-to-folder" aria-label="Folder" role="combobox" aria-expanded={options.length > 0} aria-controls={listId} aria-autocomplete="list"
            aria-activedescendant={cursor >= 0 ? `${listId}-${cursor}` : undefined}
            placeholder="Workspace root, or type a folder like Notes/Physics" value={folder} onChange={(e) => { setFolder(e.target.value); setCursor(-1); }} onKeyDown={onFolderKey} className={`${field} w-full`} />
          {options.length > 0 && (
            <ul id={listId} role="listbox" aria-label="Folder suggestions" data-testid="file-to-suggestions" className="max-h-36 overflow-auto rounded border border-line bg-bg py-0.5">
              {options.map((o, i) => (
                <li key={o} id={`${listId}-${i}`} role="option" aria-selected={i === cursor} data-testid="file-to-suggestion" onMouseDown={(e) => { e.preventDefault(); setFolder(`${o}/`); setCursor(-1); }}
                  className={`flex cursor-pointer items-center justify-between gap-2 px-2 py-1 font-mono text-xs text-fg ${i === cursor ? "bg-accent-dim" : "hover:bg-hover"}`}>
                  <span className="truncate">{o}</span>
                  {recent.includes(o) && <span className="font-sans text-2xs text-faint">recent</span>}
                </li>
              ))}
            </ul>
          )}
          {!isActive && workspace !== "" && <p className="text-2xs text-faint">Folder names can be typed freely; the list only knows the open workspace.</p>}
        </div>

        <div className="grid gap-1 text-xs text-dim" data-testid="file-to-tags">
          <span>Tags</span>
          <TagEditor tags={tags} known={isActive ? knownTags : NO_TAGS} onChange={setTags} />
          {staging.length > 0 && <p className="text-2xs text-faint">Also applied: {staging.map((t) => `#${t}`).join(" ")}</p>}
        </div>

        {single && (
          <label className="grid gap-1 text-xs text-dim">File name (optional)
            <input data-testid="file-to-name" aria-label="File name" value={name} onChange={(e) => setName(e.target.value)} className={field} />
          </label>
        )}

        <p className="min-w-0 truncate font-mono text-2xs text-faint" data-testid="file-to-destination">
          {workspaces.find((w) => w.id === workspace)?.name ?? "No workspace"} / {cleanFolder(folder) || "(root)"}
        </p>
        <div className="flex justify-end gap-2">
          <button type="button" className={btn} onClick={close}>Cancel</button>
          <button type="submit" data-testid="file-to-submit" disabled={!canSubmit} className={btnPrimary}>{busy ? "Filing…" : "File here"}</button>
        </div>
      </form>
    </Modal>
  );
}

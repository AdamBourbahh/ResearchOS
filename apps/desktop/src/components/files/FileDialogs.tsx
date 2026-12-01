import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import type { FileEntry } from "../../bindings/FileEntry";
import { filesList } from "../../ipc/files";
import { breadcrumbs, parentOf, within } from "../../lib/files/path";
import { normalizeTags } from "../../lib/files/tags";
import { useFiles } from "../../stores/files";
import { reportError } from "../../stores/toast";
import { FolderIcon } from "../Icons";
import { btn, btnPrimary, field } from "../planner/ui";
import { TagEditor } from "./TagEditor";

export function Modal({ label, onClose, children, width = 420 }: { label: string; onClose: () => void; children: ReactNode; width?: number }) {
  return createPortal(
    <div className="fixed inset-0 z-40 flex items-start justify-center bg-black/45 pt-[12vh]" onMouseDown={onClose}>
      <div role="dialog" aria-modal="true" aria-label={label} onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); onClose(); } }}
        style={{ width }} className="grid max-w-[92vw] animate-rise gap-3 rounded-lg border border-line-strong bg-raised p-4 shadow-2xl">
        {children}
      </div>
    </div>,
    document.body,
  );
}

/** New folder / Rename prompt. */
export function NameDialog({ title, initial, confirm, onSubmit, onClose }: { title: string; initial: string; confirm: string; onSubmit: (name: string) => void; onClose: () => void }) {
  const [name, setName] = useState(initial);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const el = input.current;
    if (!el) return;
    el.focus();
    const dot = initial.lastIndexOf(".");
    el.setSelectionRange(0, dot > 0 ? dot : initial.length);
  }, [initial]);
  const clean = name.trim();
  const valid = clean !== "" && clean !== initial && !/[\\/]/.test(clean);
  const submit = (e: FormEvent) => { e.preventDefault(); if (valid) onSubmit(clean); };
  return (
    <Modal label={title} onClose={onClose}>
      <form onSubmit={submit} className="grid gap-3">
        <h3 className="text-lg font-semibold">{title}</h3>
        <input ref={input} aria-label="Name" data-testid="name-dialog-input" value={name} onChange={(e) => setName(e.target.value)} className={field} />
        {/[\\/]/.test(name) && <p role="alert" className="text-xs text-err">Names cannot contain slashes.</p>}
        <div className="flex justify-end gap-2">
          <button type="button" className={btn} onClick={onClose}>Cancel</button>
          <button type="submit" data-testid="name-dialog-submit" disabled={!valid} className={btnPrimary}>{confirm}</button>
        </div>
      </form>
    </Modal>
  );
}

/** Mini folder browser for "Move to…" and "Copy to…". Sub-folders of the chosen folder come from `files_list`. */
export function FolderPicker({ title, confirm, exclude, start, onPick, onClose }: { title: string; confirm: string; exclude: readonly string[]; start: string | null; onPick: (folder: string) => void; onClose: () => void }) {
  const [at, setAt] = useState<string | null>(start);
  const [subs, setSubs] = useState<FileEntry[] | null>(null);
  const [filter, setFilter] = useState("");
  const [cursor, setCursor] = useState(0);

  useEffect(() => {
    let current = true;
    setSubs(null);
    filesList({ folder: at, tags: [], kinds: ["folder"], showHidden: false }).then(
      (list) => { if (current) { setSubs(list); setCursor(0); } },
      (e: unknown) => { if (current) { setSubs([]); reportError(e); } },
    );
    return () => { current = false; };
  }, [at]);

  const q = filter.trim().toLowerCase();
  const visible = (subs ?? []).filter((f) => !exclude.some((x) => within(f.path, x)) && f.name.toLowerCase().includes(q));
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "ArrowDown") { e.preventDefault(); setCursor((c) => Math.min(visible.length - 1, c + 1)); }
    else if (e.key === "ArrowUp") { e.preventDefault(); setCursor((c) => Math.max(0, c - 1)); }
    else if (e.key === "ArrowRight" && visible[cursor] && !filter) { e.preventDefault(); setAt(visible[cursor]?.path ?? null); }
    else if ((e.key === "ArrowLeft" || e.key === "Backspace") && !filter && at) { e.preventDefault(); setAt(parentOf(at)); }
    else if (e.key === "Enter") { e.preventDefault(); onPick(e.ctrlKey || !visible[cursor] ? at ?? "" : (visible[cursor]?.path ?? "")); }
  };
  return (
    <Modal label={title} onClose={onClose} width={460}>
      <div onKeyDown={onKey} className="grid gap-2">
        <h3 className="text-lg font-semibold">{title}</h3>
        <nav aria-label="Destination path" className="flex flex-wrap items-center gap-0.5 font-mono text-xs text-dim">
          {breadcrumbs(at).map((c, i) => (
            <span key={c.path ?? ""} className="flex items-center gap-0.5">
              {i > 0 && <span className="text-faint">/</span>}
              <button type="button" className="rounded px-1 hover:bg-hover hover:text-fg" onClick={() => setAt(c.path)}>{c.label}</button>
            </span>
          ))}
        </nav>
        <input autoFocus data-testid="folder-picker-filter" aria-label="Filter folders" placeholder="Filter folders (Enter picks the highlighted one, Ctrl+Enter this one)" value={filter} onChange={(e) => { setFilter(e.target.value); setCursor(0); }} className={field} />
        <ul role="listbox" aria-label="Folders" className="h-56 overflow-auto rounded border border-line bg-bg py-0.5">
          {subs === null && <li className="px-3 py-2 text-sm text-faint">Loading…</li>}
          {subs !== null && visible.length === 0 && <li className="px-3 py-2 text-sm text-faint">No sub-folders here</li>}
          {visible.map((f, i) => (
            <li key={f.path} role="option" aria-selected={i === cursor} onClick={() => setCursor(i)} onDoubleClick={() => setAt(f.path)}
              className={`flex cursor-pointer items-center gap-2 px-3 py-1 text-sm ${i === cursor ? "bg-accent-dim" : "hover:bg-hover"}`}>
              <span className="text-kind-hypothesis"><FolderIcon /></span><span className="min-w-0 flex-1 truncate">{f.name}</span>
            </li>
          ))}
        </ul>
        <div className="flex items-center gap-2">
          <span data-testid="folder-picker-destination" className="min-w-0 flex-1 truncate font-mono text-xs text-faint" title="Destination">{at ?? "Workspace root"}</span>
          <button type="button" className={btn} onClick={onClose}>Cancel</button>
          <button type="button" data-testid="folder-picker-confirm" className={btnPrimary} onClick={() => onPick(at ?? "")}>{confirm}</button>
        </div>
      </div>
    </Modal>
  );
}

/** Tags of one entry (replace) or of several (add to each). */
export function TagsDialog({ entries, onClose }: { entries: FileEntry[]; onClose: () => void }) {
  const known = useFiles((s) => s.tagCounts);
  const single = entries.length === 1;
  const [tags, setTags] = useState<string[]>(single ? [...(entries[0]?.tags ?? [])] : []);
  const save = async () => {
    for (const e of entries) await useFiles.getState().setTags(e.path, single ? tags : normalizeTags([...e.tags, ...tags]));
    onClose();
  };
  return (
    <Modal label="Tags" onClose={onClose}>
      <h3 className="text-lg font-semibold">{single ? `Tags for ${entries[0]?.name ?? ""}` : `Add tags to ${entries.length} items`}</h3>
      <div onKeyDown={(e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) void save(); }}>
        <TagEditor tags={tags} known={known} onChange={setTags} autoFocus />
      </div>
      <p className="text-xs text-faint">Enter or comma adds a tag. Ctrl+Enter saves.</p>
      <div className="flex justify-end gap-2">
        <button type="button" className={btn} onClick={onClose}>Cancel</button>
        <button type="button" data-testid="tags-dialog-save" className={btnPrimary} onClick={() => void save()}>Save tags</button>
      </div>
    </Modal>
  );
}

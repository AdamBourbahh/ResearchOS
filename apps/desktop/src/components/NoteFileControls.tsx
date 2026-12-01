import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import type { NoteFileOperation } from "../bindings/NoteFileOperation";
import { formatShortcut } from "../keymap";

export interface FileEntry { path: string; directory: boolean }
export interface FileDialog { action: "rename" | "move" | "trash"; entry: FileEntry }
export interface FileMenuAction { id?: string; label: string; shortcut?: string; disabled?: boolean; danger?: boolean; run: () => void }

export const parentOf = (path: string) => path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : null;
export const nameOf = (path: string) => path.slice(path.lastIndexOf("/") + 1);
export const within = (path: string, folder: string) => path === folder || path.startsWith(`${folder}/`);

export function NoteFileMenu({ x, y, actions, close }: {
  x: number; y: number; actions: FileMenuAction[]; close: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    ref.current?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
    const outside = (e: PointerEvent) => { if (!ref.current?.contains(e.target as Node)) close(); };
    const resized = () => close();
    window.addEventListener("pointerdown", outside);
    window.addEventListener("resize", resized);
    return () => {
      window.removeEventListener("pointerdown", outside);
      window.removeEventListener("resize", resized);
    };
  }, [close]);

  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const buttons = Array.from(ref.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? []);
      if (!buttons.length) return;
      const i = buttons.indexOf(document.activeElement as HTMLButtonElement);
      buttons[(i + (e.key === "ArrowDown" ? 1 : -1) + buttons.length) % buttons.length]?.focus();
    }
  }

  return createPortal(
    <div ref={ref} role="menu" aria-label="File actions" onKeyDown={onKey}
      className="fixed z-50 grid w-48 gap-0.5 rounded-md border border-line-strong bg-raised p-1 shadow-xl"
      style={{ left: Math.max(4, Math.min(x, window.innerWidth - 196)), top: Math.max(4, Math.min(y, window.innerHeight - actions.length * 28 - 14)) }}>
      {actions.map((action) => (
        <button key={action.label} type="button" role="menuitem" disabled={action.disabled} data-testid={action.id ? `menu-${action.id}` : undefined}
          className={`flex h-7 items-center justify-between gap-2 rounded px-2 text-left text-xs outline-none hover:bg-hover focus:bg-hover disabled:opacity-40 ${action.danger ? "text-warn" : "text-fg"}`}
          onClick={() => { close(); action.run(); }}>
          {action.label}
          {action.shortcut && <kbd className="text-2xs text-faint">{formatShortcut(action.shortcut)}</kbd>}
        </button>
      ))}
    </div>,
    document.body,
  );
}

export function NoteFileDialog({ spec, folders, busy, onClose, onSubmit }: {
  spec: FileDialog; folders: string[]; busy: boolean; onClose: () => void; onSubmit: (operation: NoteFileOperation) => void;
}) {
  const { entry, action } = spec;
  const parent = parentOf(entry.path);
  const original = nameOf(entry.path);
  const [name, setName] = useState(entry.directory ? original : original.replace(/\.md$/i, ""));
  const [folder, setFolder] = useState(parent ?? "");
  const [initialName] = useState(name);
  const heading = action === "rename" ? "Rename" : action === "move" ? "Move to folder" : "Move to Trash";
  const canSubmit = !busy && (action === "rename" ? !!name.trim() && name.trim() !== initialName : action === "move" ? folder !== (parent ?? "") : true);

  function submit() {
    if (!canSubmit) return;
    if (action === "trash") onSubmit({ type: "trash", path: entry.path });
    else onSubmit({ type: "move", path: entry.path, folder: action === "move" ? folder || null : parent, name: action === "rename" ? name : null });
  }

  return createPortal(
    <div className="fixed inset-0 z-40 flex items-start justify-center bg-black/45 pt-[12vh]"
      onMouseDown={(e) => { if (!busy && e.target === e.currentTarget) onClose(); }}>
      <form role="dialog" aria-modal="true" aria-label={heading}
        className="grid w-[460px] max-w-[92vw] gap-3 rounded-lg border border-line-strong bg-raised p-4 shadow-xl"
        onSubmit={(e) => { e.preventDefault(); submit(); }}
        onKeyDown={(e) => { if (e.key === "Escape" && !busy) { e.preventDefault(); e.stopPropagation(); onClose(); } }}>
        <div className="grid gap-1">
          <h2 className="text-base font-semibold">{heading}</h2>
          <p className="break-all font-mono text-xs text-dim">{entry.path}</p>
        </div>
        {action === "rename" && (
          <label className="grid gap-1 text-xs text-dim">Name
            <input autoFocus onFocus={(e) => e.currentTarget.select()} value={name} disabled={busy}
              onChange={(e) => setName(e.target.value)}
              className="rounded border border-line-strong bg-surface px-2 py-1.5 text-sm text-fg outline-none focus:border-accent" />
          </label>
        )}
        {action === "move" && (
          <label className="grid gap-1 text-xs text-dim">Destination
            <select autoFocus aria-label="Destination folder" value={folder} disabled={busy} onChange={(e) => setFolder(e.target.value)}
              className="min-w-0 rounded border border-line-strong bg-surface px-2 py-1.5 text-sm text-fg outline-none focus:border-accent">
              <option value="">Workspace root</option>
              {folders.filter((folder) => !entry.directory || !within(folder, entry.path)).map((folder) => <option key={folder}>{folder}</option>)}
            </select>
          </label>
        )}
        {action === "trash" && <p className="text-sm text-dim">{entry.directory ? "The folder and everything in it will go to your system Trash." : "This note will go to your system Trash."}</p>}
        <div className="flex justify-end gap-2">
          <button type="button" autoFocus={action === "trash"} disabled={busy} onClick={onClose}
            className="rounded px-2.5 py-1 text-xs text-dim hover:bg-hover">Cancel</button>
          <button type="submit" disabled={!canSubmit} className={`rounded px-2.5 py-1 text-xs disabled:opacity-40 ${action === "trash" ? "border border-warn/60 text-warn hover:bg-hover" : "bg-accent-dim text-accent"}`}>
            {busy ? "Working…" : action === "move" ? "Move" : heading}
          </button>
        </div>
      </form>
    </div>,
    document.body,
  );
}

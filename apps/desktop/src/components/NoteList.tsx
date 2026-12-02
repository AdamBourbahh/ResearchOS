import { useVirtualizer } from "@tanstack/react-virtual";
import { useCallback, useEffect, useMemo, useRef, useState, type DragEvent, type KeyboardEvent } from "react";
import { runCommand } from "../actions";
import type { FileEntry as WorkspaceFile } from "../bindings/FileEntry";
import type { NoteFileOperation } from "../bindings/NoteFileOperation";
import type { NoteSummary } from "../bindings/NoteSummary";
import { filesTree } from "../ipc/files";
import { noteFolderCreate, noteFolders } from "../ipc/notes";
import { formatShortcut } from "../keymap";
import { subscribeApp } from "../lib/bus";
import { openExternal, revealInExplorer } from "../lib/files/open";
import { relTime } from "../lib/format";
import { changeNoteFiles } from "../lib/noteFileActions";
import { findLeaf } from "../lib/paneTree";
import { usePanes } from "../stores/panes";
import { reportError } from "../stores/toast";
import { useUi } from "../stores/ui";
import { useWorkspace } from "../stores/workspace";
import { KindIcon } from "./files/KindIcon";
import { ChevronIcon, FolderIcon, PlusIcon } from "./Icons";
import { nameOf, NoteFileDialog, NoteFileMenu, parentOf, within, type FileDialog, type FileEntry, type FileMenuAction } from "./NoteFileControls";

const ROW_H = 30;
const button = "shrink-0 rounded border border-line-strong px-1.5 py-1 text-xs text-dim hover:bg-hover hover:text-fg";

interface Folder {
  path: string;
  children: Map<string, Folder>;
  notes: NoteSummary[];
  files: WorkspaceFile[];
}

type Row =
  | { kind: "folder"; path: string; label: string; depth: number; expandable: boolean }
  | { kind: "note"; note: NoteSummary; depth: number }
  | { kind: "file"; file: WorkspaceFile; depth: number };

const FILES_KEY = "ros.noteTree.allFiles";
const readShowFiles = (): boolean => {
  try {
    return localStorage.getItem(FILES_KEY) !== "0";
  } catch {
    return true;
  }
};

const rowKey = (row: Row) => row.kind === "folder" ? `folder:${row.path}` : row.kind === "note" ? `note:${row.note.id}` : `file:${row.file.path}`;
const rowPath = (row: Row) => row.kind === "folder" ? row.path : row.kind === "note" ? row.note.path : row.file.path;
const fileEntry = (row: Row): FileEntry => ({ path: rowPath(row), directory: row.kind === "folder" });
const destinationOf = (entry: FileEntry | null) => entry?.directory ? entry.path : entry ? parentOf(entry.path) : null;
const blockedDestination = (entry: FileEntry, folder: string | null) => !!folder && entry.directory && within(folder, entry.path);

function buildTree(folders: string[], notes: NoteSummary[], files: WorkspaceFile[]): Folder {
  const root: Folder = { path: "", children: new Map(), notes: [], files: [] };
  const lookup = new Map([["", root]]);
  const ensure = (path: string): Folder => {
    const found = lookup.get(path);
    if (found) return found;
    const parent = ensure(parentOf(path) ?? "");
    const folder: Folder = { path, children: new Map(), notes: [], files: [] };
    parent.children.set(path.slice(parent.path ? parent.path.length + 1 : 0), folder);
    lookup.set(path, folder);
    return folder;
  };
  for (const folder of folders) ensure(folder);
  for (const note of notes) ensure(parentOf(note.path) ?? "").notes.push(note);
  for (const file of files) ensure(parentOf(file.path) ?? "").files.push(file);
  return root;
}

function visibleRows(folder: Folder, expanded: ReadonlySet<string>, depth = 1, rows: Row[] = []): Row[] {
  const children = [...folder.children].sort(([a], [b]) => a.localeCompare(b, undefined, { numeric: true }));
  for (const [label, child] of children) {
    rows.push({ kind: "folder", path: child.path, label, depth, expandable: child.children.size > 0 || child.notes.length > 0 || child.files.length > 0 });
    if (expanded.has(child.path)) visibleRows(child, expanded, depth + 1, rows);
  }
  for (const note of folder.notes) rows.push({ kind: "note", note, depth });
  for (const file of folder.files) rows.push({ kind: "file", file, depth });
  return rows;
}

function expandTo(previous: ReadonlySet<string>, path: string): ReadonlySet<string> {
  const next = new Set(previous);
  for (let folder: string | null = path; folder; folder = parentOf(folder)) next.add(folder);
  return next.size === previous.size ? previous : next;
}

export function NoteList() {
  const notes = useWorkspace((s) => s.notes);
  const focusedNote = usePanes((s) => {
    const content = findLeaf(s, s.focusedId)?.content;
    return content?.kind === "note" ? content.id : null;
  });
  const selectedFolder = useUi((s) => s.noteFolder);
  const busy = useUi((s) => s.noteFilesBusy);
  const [folders, setFolders] = useState<string[]>([]);
  const [files, setFiles] = useState<WorkspaceFile[]>([]);
  const [showFiles, setShowFiles] = useState(readShowFiles);
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(() => expandTo(new Set(), selectedFolder ?? ""));
  const [cursor, setCursor] = useState<string | null>(null);
  const [folderPrompt, setFolderPrompt] = useState<{ parent: string | null } | null>(null);
  const [dialog, setDialog] = useState<FileDialog | null>(null);
  const [menu, setMenu] = useState<{ entry: FileEntry | null; x: number; y: number } | null>(null);
  const [clipboard, setClipboard] = useState<{ entry: FileEntry; cut: boolean } | null>(null);
  const [dropFolder, setDropFolder] = useState<string | null>(null);
  const dragged = useRef<FileEntry | null>(null);
  const parentRef = useRef<HTMLDivElement>(null);
  const request = useRef(0);

  const refresh = useCallback(async () => {
    const id = ++request.current;
    try {
      const [folderList, fileList] = await Promise.all([noteFolders(), showFiles ? filesTree() : Promise.resolve([])]);
      if (id === request.current) {
        setFolders(folderList);
        setFiles(fileList);
      }
    } catch (e) {
      if (id === request.current) reportError(e);
    }
  }, [showFiles]);

  function toggleFiles() {
    const next = !showFiles;
    setShowFiles(next);
    try {
      localStorage.setItem(FILES_KEY, next ? "1" : "0");
    } catch {
      // Private mode: the choice lasts for this session only.
    }
  }

  useEffect(() => {
    void refresh();
    window.addEventListener("focus", refresh);
    const off = subscribeApp((event) => {
      if (event.type === "index" && event.paths === null) void refresh();
    });
    return () => {
      ++request.current;
      window.removeEventListener("focus", refresh);
      off();
    };
  }, [refresh]);

  const focusedPath = useMemo(() => notes.find((note) => note.id === focusedNote)?.path, [notes, focusedNote]);
  useEffect(() => {
    if (focusedPath) setExpanded((previous) => expandTo(previous, parentOf(focusedPath) ?? ""));
  }, [focusedPath]);

  const tree = useMemo(() => buildTree(folders, notes, showFiles ? files : []), [folders, notes, files, showFiles]);
  const rows = useMemo(() => visibleRows(tree, expanded), [tree, expanded]);
  const idx = Math.max(0, rows.findIndex((row) => rowKey(row) === cursor));
  const v = useVirtualizer({
    count: rows.length,
    getScrollElement: () => parentRef.current,
    getItemKey: (index) => rowKey(rows[index]!),
    estimateSize: () => ROW_H,
    overscan: 12,
  });

  useEffect(() => {
    if (cursor && rows.length) v.scrollToIndex(idx);
  }, [cursor, idx, rows.length, v]);

  function select(index: number) {
    const row = rows[index];
    if (row) setCursor(rowKey(row));
  }

  function activate(row: Row) {
    if (row.kind === "note") {
      useUi.getState().setNoteFolder(parentOf(row.note.path) || null);
      void usePanes.getState().openNote(row.note.id);
    } else if (row.kind === "file") {
      useUi.getState().setNoteFolder(parentOf(row.file.path) || null);
      usePanes.getState().showFile(row.file.path, row.file.kind);
    } else {
      useUi.getState().setNoteFolder(row.path);
      setExpanded((previous) => {
        const next = new Set(previous);
        if (!next.delete(row.path)) next.add(row.path);
        return next;
      });
    }
  }

  const closeMenu = useCallback(() => {
    setMenu(null);
    parentRef.current?.focus();
  }, []);

  function closeDialog() {
    setDialog(null);
    parentRef.current?.focus();
  }

  async function mutate(operation: NoteFileOperation, entry: FileEntry) {
    const result = await changeNoteFiles(operation, entry.directory);
    if (!result) return false;
    const path = result.destination;
    if (path) {
      const folder = entry.directory ? path : parentOf(path);
      setExpanded((previous) => expandTo(previous, folder ?? ""));
      useUi.getState().setNoteFolder(folder);
      setCursor(entry.directory ? `folder:${path}` : `note:${path.replace(/\.md$/i, "")}`);
    } else {
      const folder = parentOf(entry.path);
      if (entry.directory && selectedFolder && within(selectedFolder, entry.path)) useUi.getState().setNoteFolder(folder);
      setCursor(folder ? `folder:${folder}` : null);
    }
    if (entry.directory && operation.type !== "copy" && path !== entry.path) {
      setExpanded((previous) => new Set([...previous].flatMap((folder) => {
        if (!within(folder, entry.path)) return [folder];
        return path ? [path + folder.slice(entry.path.length)] : [];
      })));
    }
    if (operation.type !== "copy" && path !== entry.path) {
      setClipboard((previous) => {
        if (!previous || !within(previous.entry.path, entry.path)) return previous;
        if (!path) return null;
        return { ...previous, entry: { ...previous.entry, path: path + previous.entry.path.slice(entry.path.length) } };
      });
    }
    return true;
  }

  function canPaste(folder: string | null) {
    return !!clipboard && !busy && !blockedDestination(clipboard.entry, folder)
      && (!clipboard.cut || parentOf(clipboard.entry.path) !== folder);
  }

  async function paste(folder: string | null) {
    if (!clipboard || !canPaste(folder)) return;
    const { entry, cut } = clipboard;
    const operation: NoteFileOperation = cut ? { type: "move", path: entry.path, folder, name: null } : { type: "copy", path: entry.path, folder };
    if (await mutate(operation, entry) && cut) setClipboard(null);
  }

  function moveDrag(e: DragEvent, folder: string | null, drop: boolean) {
    const entry = dragged.current;
    if (busy || !entry || blockedDestination(entry, folder) || parentOf(entry.path) === folder) return;
    e.preventDefault();
    e.stopPropagation();
    if (drop) {
      dragged.current = null;
      setDropFolder(null);
      void mutate({ type: "move", path: entry.path, folder, name: null }, entry);
    } else {
      e.dataTransfer.dropEffect = "move";
      setDropFolder(folder ?? "");
    }
  }

  function onKey(e: KeyboardEvent) {
    const row = rows[idx];
    if (busy || menu || dialog) return;
    const key = e.key.toLowerCase();
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && key === "v") {
      e.preventDefault();
      void paste(destinationOf(row ? fileEntry(row) : null));
      return;
    }
    if (!row) return;
    const entry = fileEntry(row);
    const noteOps = row.kind !== "file";
    if (!noteOps && ((e.ctrlKey || e.metaKey) && (key === "x" || key === "c") || e.key === "F2" || e.key === "Delete")) return;
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && (key === "x" || key === "c")) {
      setClipboard({ entry, cut: key === "x" });
    } else if (e.key === "F2") setDialog({ action: "rename", entry });
    else if (e.key === "Delete") setDialog({ action: "trash", entry });
    else if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
      const rect = document.getElementById(`note-tree-${idx}`)?.getBoundingClientRect();
      setMenu({ entry, x: (rect?.left ?? 0) + 32, y: rect?.bottom ?? 64 });
    } else if (e.key === "Escape" && clipboard?.cut) setClipboard(null);
    else if (e.key === "ArrowDown") select(Math.min(rows.length - 1, idx + 1));
    else if (e.key === "ArrowUp") select(Math.max(0, idx - 1));
    else if (e.key === "Home") select(0);
    else if (e.key === "End") select(rows.length - 1);
    else if (e.key === "Enter" || e.key === " ") activate(row);
    else if (e.key === "ArrowRight" && row.kind === "folder" && row.expandable) {
      if (expanded.has(row.path)) select(idx + 1);
      else setExpanded((previous) => expandTo(previous, row.path));
    } else if (e.key === "ArrowLeft") {
      if (row.kind === "folder" && expanded.has(row.path)) {
        setExpanded((previous) => {
          const next = new Set(previous);
          next.delete(row.path);
          return next;
        });
      } else {
        const parent = parentOf(rowPath(row));
        if (parent) setCursor(`folder:${parent}`);
      }
    } else return;
    e.preventDefault();
  }

  function folderCreated(path: string) {
    ++request.current;
    setFolders((previous) => previous.includes(path) ? previous : [...previous, path]);
    setExpanded((previous) => expandTo(previous, path));
    setCursor(`folder:${path}`);
    useUi.getState().setNoteFolder(path);
    setFolderPrompt(null);
    void refresh();
  }

  function menuActions(entry: FileEntry | null): FileMenuAction[] {
    const folder = destinationOf(entry);
    const actions: FileMenuAction[] = [];
    const other = entry && !entry.directory && !/\.md$/i.test(entry.path) ? files.find((f) => f.path === entry.path) : undefined;
    if (other) {
      return [
        { label: "Open", run: () => usePanes.getState().showFile(other.path, other.kind) },
        { label: "Open with default app", run: () => openExternal(other.path) },
        { label: "Show in folder", run: () => revealInExplorer(other.path) },
      ];
    }
    if (entry) {
      actions.push(
        { label: "Rename", shortcut: "F2", run: () => setDialog({ action: "rename", entry }) },
        { label: "Move to folder…", run: () => setDialog({ action: "move", entry }) },
        { label: "Cut", shortcut: "Ctrl+X", run: () => setClipboard({ entry, cut: true }) },
        { label: "Copy", shortcut: "Ctrl+C", run: () => setClipboard({ entry, cut: false }) },
        { label: "Duplicate", run: () => void mutate({ type: "copy", path: entry.path, folder: parentOf(entry.path) }, entry) },
      );
    }
    actions.push({ label: "Paste", shortcut: "Ctrl+V", disabled: !canPaste(folder), run: () => void paste(folder) });
    if (entry) actions.push({ label: "Show in folder", run: () => revealInExplorer(entry.path) });
    if (entry) actions.push({ label: "Move to Trash…", shortcut: "Delete", danger: true, run: () => setDialog({ action: "trash", entry }) });
    return actions;
  }

  return (
    <div className="flex h-full flex-col">
      <div className="flex shrink-0 flex-wrap items-center gap-1.5 border-b border-line px-2.5 py-2">
        <h2 className="flex-1 text-sm font-semibold">Notes</h2>
        <button type="button" aria-pressed={showFiles} title={showFiles ? "Showing images, PDFs and every other file. Click to show notes only." : "Showing notes only. Click to show every file."}
          className={`${button} ${showFiles ? "border-accent text-fg" : ""}`} onClick={toggleFiles}>All files</button>
        <button type="button" disabled={busy} className={button} onClick={() => setFolderPrompt({ parent: selectedFolder })}>New folder</button>
        <button type="button" disabled={busy} title={`New note (${formatShortcut("Ctrl+N")})`} className={`${button} flex items-center gap-0.5`}
          onClick={() => runCommand("note.new")}><PlusIcon /> New note</button>
      </div>
      <div className={`flex shrink-0 items-center gap-1.5 border-b border-line px-2.5 py-1.5 text-xs ${dropFolder === "" ? "bg-accent-dim" : ""}`}
        onDragOver={(e) => moveDrag(e, null, false)} onDragLeave={() => setDropFolder(null)} onDrop={(e) => moveDrag(e, null, true)}>
        <button type="button" aria-label="Select workspace root" title="Create folders at workspace root" aria-pressed={!selectedFolder}
          className="shrink-0 rounded py-0.5 text-dim hover:text-accent aria-pressed:text-fg"
          onClick={() => useUi.getState().setNoteFolder(null)}
          onContextMenu={(e) => { e.preventDefault(); if (!busy) setMenu({ entry: null, x: e.clientX, y: e.clientY }); }}
          onKeyDown={(e) => {
            if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "v") { e.preventDefault(); void paste(null); }
          }}>Workspace</button>
        {selectedFolder && <span className="min-w-0 flex-1 truncate text-accent" title={selectedFolder}>/ {selectedFolder}</span>}
        {busy && <span role="status" className="ml-auto shrink-0 text-faint">Working…</span>}
      </div>
      {folderPrompt && <NewFolder parent={folderPrompt.parent} onCancel={() => setFolderPrompt(null)} onCreated={folderCreated} />}
      {rows.length === 0 && <p className="px-3 py-4 text-sm text-dim">Create a note or folder to get started.</p>}
      <div ref={parentRef} role="tree" aria-label="Workspace notes" aria-busy={busy} tabIndex={0} onKeyDown={onKey}
        aria-activedescendant={rows[idx] ? `note-tree-${idx}` : undefined}
        className="min-h-0 flex-1 overflow-auto focus-visible:outline focus-visible:outline-accent">
        <div role="presentation" style={{ height: v.getTotalSize(), position: "relative" }}>
          {v.getVirtualItems().map((item) => {
            const row = rows[item.index];
            if (!row) return null;
            const isFolder = row.kind === "folder";
            const entry = fileEntry(row);
            const selected = isFolder ? row.path === selectedFolder : row.kind === "note" ? row.note.id === focusedNote : false;
            const open = isFolder && expanded.has(row.path);
            return (
              <div key={item.key} id={`note-tree-${item.index}`} role="treeitem" aria-level={row.depth}
                aria-selected={selected} aria-expanded={isFolder && row.expandable ? open : undefined}
                title={entry.path} draggable={!busy && row.kind !== "file"}
                onClick={() => { parentRef.current?.focus(); select(item.index); if (!busy) activate(row); }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  if (busy) return;
                  select(item.index);
                  setMenu({ entry, x: e.clientX, y: e.clientY });
                }}
                onDragStart={(e) => {
                  dragged.current = entry;
                  e.dataTransfer.effectAllowed = "move";
                  e.dataTransfer.setData("application/x-researchos-note", entry.path);
                }}
                onDragEnd={() => { dragged.current = null; setDropFolder(null); }}
                onDragOver={isFolder ? (e) => moveDrag(e, row.path, false) : undefined}
                onDragLeave={isFolder ? (e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDropFolder(null); } : undefined}
                onDrop={isFolder ? (e) => moveDrag(e, row.path, true) : undefined}
                style={{ position: "absolute", top: 0, left: 0, right: 0, height: ROW_H, transform: `translateY(${item.start}px)`, paddingInlineStart: 9 + (row.depth - 1) * 13 }}
                className={`group flex cursor-pointer items-center gap-1.5 border-l-2 pr-1 text-sm hover:bg-hover ${selected ? "border-accent bg-accent-dim text-fg" : "border-transparent text-dim"} ${cursor === rowKey(row) && !selected ? "bg-hover" : ""} ${clipboard?.cut && clipboard.entry.path === entry.path ? "opacity-50" : ""} ${dropFolder === entry.path ? "bg-accent-dim ring-1 ring-inset ring-accent" : ""}`}>
                {isFolder ? <>
                  <span className={`shrink-0 ${!row.expandable ? "invisible" : open ? "" : "-rotate-90"}`}><ChevronIcon /></span>
                  <span className="shrink-0"><FolderIcon /></span>
                  <span className="min-w-0 flex-1 truncate font-medium">{row.label}</span>
                </> : row.kind === "note" ? <>
                  <span aria-hidden="true" className="w-5 shrink-0 text-center text-faint">·</span>
                  <span className="min-w-0 flex-1 truncate" title={row.note.title}>{nameOf(row.note.path)}</span>
                  <span aria-hidden="true" className="shrink-0 text-2xs tabular-nums text-faint group-hover:hidden">{relTime(row.note.updated)}</span>
                </> : <>
                  <span aria-hidden="true" className="grid w-5 shrink-0 place-items-center"><KindIcon kind={row.file.kind} /></span>
                  <span className="min-w-0 flex-1 truncate">{nameOf(row.file.path)}</span>
                  <span aria-hidden="true" className="shrink-0 text-2xs tabular-nums text-faint group-hover:hidden">{relTime(row.file.modified)}</span>
                </>}
                <button type="button" tabIndex={-1} aria-label={`Actions for ${nameOf(entry.path)}`} disabled={busy}
                  className="hidden size-6 shrink-0 place-items-center rounded text-sm hover:bg-surface group-hover:grid focus-visible:grid"
                  onClick={(e) => {
                    e.stopPropagation();
                    select(item.index);
                    const rect = e.currentTarget.getBoundingClientRect();
                    setMenu({ entry, x: rect.right - 20, y: rect.bottom });
                  }}>⋯</button>
              </div>
            );
          })}
        </div>
      </div>
      {menu && <NoteFileMenu x={menu.x} y={menu.y} actions={menuActions(menu.entry)} close={closeMenu} />}
      {dialog && (
        <NoteFileDialog spec={dialog} folders={folders} busy={busy} onClose={closeDialog}
          onSubmit={(operation) => { void mutate(operation, dialog.entry).then((ok) => { if (ok) closeDialog(); }); }} />
      )}
    </div>
  );
}

function NewFolder({ parent, onCancel, onCreated }: {
  parent: string | null; onCancel: () => void; onCreated: (path: string) => void;
}) {
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);

  async function submit() {
    if (busy || !name.trim()) return;
    setBusy(true);
    try {
      onCreated(await noteFolderCreate(parent, name));
    } catch (e) {
      setBusy(false);
      reportError(e);
    }
  }

  return (
    <form className="flex shrink-0 flex-col gap-1.5 border-b border-line bg-raised p-2.5"
      onSubmit={(e) => { e.preventDefault(); void submit(); }}
      onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); onCancel(); } }}>
      <label htmlFor="folder-name" className="truncate text-xs text-dim" title={parent ?? "Workspace root"}>
        New folder in {parent ?? "workspace root"}
      </label>
      <input id="folder-name" aria-label="Folder name" autoFocus autoComplete="off" disabled={busy}
        placeholder="Folder name" value={name} onChange={(e) => setName(e.target.value)}
        className="min-w-0 rounded border border-line-strong bg-surface px-2 py-1 text-sm outline-none focus:border-accent" />
      <div className="flex justify-end gap-1.5">
        <button type="button" className="px-2 text-xs text-dim hover:text-fg" onClick={onCancel}>Cancel</button>
        <button type="submit" disabled={busy || !name.trim()}
          className="rounded bg-accent-dim px-2 py-1 text-xs text-accent disabled:opacity-40">Create folder</button>
      </div>
    </form>
  );
}

import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import type { FileEntry } from "../../bindings/FileEntry";
import { dateTime } from "../../lib/format";
import type { FileAction } from "../../lib/files/menu";
import { openEntry } from "../../lib/files/open";
import { formatBytes } from "../../lib/files/preview";
import { SYNC_DOT, SYNC_LABEL } from "../../lib/notebooklm";
import { useFiles } from "../../stores/files";
import { useNotebookLm } from "../../stores/notebooklm";
import { Chip, mono } from "../planner/ui";
import { KindIcon } from "./KindIcon";
import { dragLabel, useRowDrag } from "./useRowDrag";

const ROW_H = 28;
const CELL_W = 132;
const CELL_H = 96;
const COLS = "grid-cols-[1.25rem_minmax(0,1fr)_5rem_8.5rem_minmax(0,11rem)]";
const DROP = "data-[drop-over=true]:bg-accent-dim data-[drop-over=true]:outline data-[drop-over=true]:outline-1 data-[drop-over=true]:outline-accent";

export interface ListActions {
  /** `entry` is null for a right-click on empty space. */
  onContextMenu: (entry: FileEntry | null, at: { x: number; y: number }) => void;
  onAction: (action: FileAction) => void;
}

/** Virtualized list or grid of the current folder with multi-select, keyboard and pointer drag-and-drop. */
export function FileList({ onContextMenu, onAction }: ListActions) {
  const entries = useFiles((s) => s.entries);
  const view = useFiles((s) => s.view);
  const sel = useFiles((s) => s.sel);
  const sync = useNotebookLm((s) => s.statuses);
  const scroll = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(640);
  const { drag, start, dragged } = useRowDrag();
  const grid = view === "grid";
  const cols = grid ? Math.max(1, Math.floor(width / CELL_W)) : 1;
  const rowCount = Math.ceil(entries.length / cols);

  useEffect(() => {
    const el = scroll.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => setWidth(el.clientWidth));
    ro.observe(el);
    setWidth(el.clientWidth || 640);
    return () => ro.disconnect();
  }, []);

  const v = useVirtualizer({ count: rowCount, getScrollElement: () => scroll.current, estimateSize: () => (grid ? CELL_H : ROW_H), overscan: 10 });
  useEffect(() => { v.measure(); }, [grid, v]);
  useEffect(() => {
    if (entries.length) v.scrollToIndex(Math.floor(sel.cursor / cols));
  }, [sel.cursor, cols, entries.length, v]);

  const state = () => useFiles.getState();
  const onKey = (e: KeyboardEvent) => {
    if (e.target !== e.currentTarget) return;
    const extend = e.shiftKey;
    const step = (d: number) => { e.preventDefault(); state().move(d, extend); };
    const entry = entries[sel.cursor];
    if (e.key === "ArrowDown") step(cols);
    else if (e.key === "ArrowUp") step(-cols);
    else if (e.key === "ArrowRight" && grid) step(1);
    else if (e.key === "ArrowLeft" && grid) step(-1);
    else if (e.key === "Home") { e.preventDefault(); state().edge(false, extend); }
    else if (e.key === "End") { e.preventDefault(); state().edge(true, extend); }
    else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") { e.preventDefault(); state().selectAll(); }
    else if (e.key === " " && (e.ctrlKey || e.metaKey)) { e.preventDefault(); state().toggleCursor(); }
    else if (e.key === "Enter" && entry) { e.preventDefault(); openEntry(entry); }
    else if (e.key === "F2") { e.preventDefault(); onAction("rename"); }
    else if (e.key === "F5") { e.preventDefault(); onAction("copy"); }
    else if (e.key === "F6") { e.preventDefault(); onAction("move"); }
    else if (e.key === "F7") { e.preventDefault(); onAction("newFolder"); }
    else if (e.key === "Delete") { e.preventDefault(); onAction("trash"); }
    else if (e.key.toLowerCase() === "t" && !e.ctrlKey && !e.metaKey && !e.altKey) { e.preventDefault(); onAction("tags"); }
    else if (e.key === "Backspace" || (e.altKey && e.key === "ArrowUp")) { e.preventDefault(); onAction("up"); }
    else if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
      e.preventDefault();
      const r = e.currentTarget.getBoundingClientRect();
      onContextMenu(entry ?? null, { x: r.left + 24, y: r.top + 40 });
    }
  };

  const item = (entry: FileEntry, index: number) => {
    const selected = sel.selected.has(entry.path);
    const isFolder = entry.kind === "folder";
    const common = {
      id: `file-${index}`, role: "option" as const, "data-testid": "file-row", "aria-selected": selected, "data-path": entry.path,
      "data-drop-folder": isFolder ? entry.path : undefined,
      onPointerDown: (e: React.PointerEvent) => start(e, entry.path),
      onClick: (e: MouseEvent) => { if (!dragged()) state().click(index, { shift: e.shiftKey, ctrl: e.ctrlKey || e.metaKey }); },
      onDoubleClick: () => openEntry(entry),
      onContextMenu: (e: MouseEvent) => { e.preventDefault(); state().contextClick(index); onContextMenu(entry, { x: e.clientX, y: e.clientY }); },
    };
    const ring = index === sel.cursor ? "ring-1 ring-inset ring-accent/60" : "";
    if (grid) {
      return (
        <div key={entry.path} {...common} title={entry.path}
          className={`flex select-none flex-col items-center justify-start gap-1.5 rounded px-1.5 py-2 text-center ${DROP} ${ring} ${selected ? "bg-accent-dim" : "hover:bg-hover"}`}>
          <KindIcon kind={entry.kind} large />
          <span className="mt-2 line-clamp-2 w-full break-words text-xs leading-4">{entry.name}</span>
          {entry.tags.length > 0 && <span className="truncate text-2xs text-faint">#{entry.tags.join(" #")}</span>}
        </div>
      );
    }
    return (
      <div key={entry.path} {...common} title={entry.path}
        className={`grid ${COLS} h-full select-none items-center gap-2 px-3 text-sm ${DROP} ${ring} ${selected ? "bg-accent-dim text-fg" : "hover:bg-hover"}`}>
        <KindIcon kind={entry.kind} />
        <span className="flex min-w-0 items-center gap-1.5">
          <span className="truncate">{entry.name}{isFolder && entry.children !== null && <span className={`${mono} ml-2 text-2xs text-faint`}>{entry.children}</span>}</span>
          {sync[entry.path] && <span role="img" aria-label={SYNC_LABEL[sync[entry.path]!]} title={SYNC_LABEL[sync[entry.path]!]} className={`size-1.5 shrink-0 rounded-full ${SYNC_DOT[sync[entry.path]!]}`} />}
        </span>
        <span className={`${mono} text-right text-xs text-dim`}>{isFolder ? "" : formatBytes(entry.size)}</span>
        <span className={`${mono} text-xs text-dim`}>{dateTime(entry.modified)}</span>
        <span className="flex min-w-0 gap-1 overflow-hidden">{entry.tags.map((t) => <Chip key={t}>#{t}</Chip>)}</span>
      </div>
    );
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {!grid && (
        <div aria-hidden="true" className={`grid ${COLS} shrink-0 gap-2 border-b border-line px-3 py-1 text-2xs text-faint`}>
          <span /><span>Name</span><span className="text-right">Size</span><span>Modified</span><span>Tags</span>
        </div>
      )}
      <div ref={scroll} role="listbox" aria-label="Files" aria-multiselectable="true" tabIndex={0} onKeyDown={onKey} data-testid="files-list"
        onContextMenu={(e) => { if (e.target === e.currentTarget || (e.target as HTMLElement).closest("[data-path]") === null) { e.preventDefault(); useFiles.getState().selectPaths([]); onContextMenu(null, { x: e.clientX, y: e.clientY }); } }}
        aria-activedescendant={entries[sel.cursor] ? `file-${sel.cursor}` : undefined}
        className="min-h-0 flex-1 overflow-auto outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-accent">
        <div style={{ height: v.getTotalSize(), position: "relative" }}>
          {v.getVirtualItems().map((row) => (
            <div key={row.index} style={{ position: "absolute", top: 0, left: 0, width: "100%", height: grid ? CELL_H : ROW_H, transform: `translateY(${row.start}px)` }}
              className={grid ? "grid px-2" : ""}>
              {grid ? (
                <div className="grid h-full" style={{ gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))` }}>
                  {entries.slice(row.index * cols, row.index * cols + cols).map((e, i) => item(e, row.index * cols + i))}
                </div>
              ) : entries[row.index] && item(entries[row.index] as FileEntry, row.index)}
            </div>
          ))}
        </div>
      </div>
      {drag && (
        <div className="pointer-events-none fixed z-50 rounded border border-accent bg-raised px-2 py-1 text-xs shadow-lg" style={{ left: drag.x + 12, top: drag.y + 12 }}>
          {dragLabel(drag, entries.find((e) => e.path === drag.paths[0])?.name ?? "")}
        </div>
      )}
    </div>
  );
}

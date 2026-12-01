import { useVirtualizer } from "@tanstack/react-virtual";
import { useMemo, useRef, useState, type KeyboardEvent } from "react";
import type { FileEntry } from "../../bindings/FileEntry";
import { parentOf } from "../../lib/files/path";
import { useFiles } from "../../stores/files";
import { ChevronIcon, FolderIcon } from "../Icons";

const ROW_H = 26;
const DROP = "data-[drop-over=true]:bg-accent-dim data-[drop-over=true]:outline data-[drop-over=true]:outline-1 data-[drop-over=true]:outline-accent";

interface Node { path: string; label: string; depth: number; children: number | null; open: boolean }

/** Visible rows of the lazily loaded folder tree, root first. */
export function flattenTree(tree: Record<string, FileEntry[]>, expanded: ReadonlySet<string>, rootLabel: string): Node[] {
  const rows: Node[] = [{ path: "", label: rootLabel, depth: 0, children: null, open: true }];
  const walk = (parent: string, depth: number) => {
    for (const f of tree[parent] ?? []) {
      const open = expanded.has(f.path);
      rows.push({ path: f.path, label: f.name, depth, children: f.children, open });
      if (open) walk(f.path, depth + 1);
    }
  };
  walk("", 1);
  return rows;
}

export function FolderTree({ rootLabel }: { rootLabel: string }) {
  const tree = useFiles((s) => s.tree);
  const expanded = useFiles((s) => s.expanded);
  const folder = useFiles((s) => s.folder ?? "");
  const [focus, setFocus] = useState<string | null>(null);
  const scroll = useRef<HTMLDivElement>(null);
  const rows = useMemo(() => flattenTree(tree, expanded, rootLabel), [tree, expanded, rootLabel]);
  const v = useVirtualizer({ count: rows.length, getScrollElement: () => scroll.current, estimateSize: () => ROW_H, overscan: 10, getItemKey: (i) => rows[i]?.path ?? i });
  const cursor = Math.max(0, rows.findIndex((r) => r.path === (focus ?? folder)));

  const go = (path: string) => void useFiles.getState().navigate(path || null);
  const onKey = (e: KeyboardEvent) => {
    const row = rows[cursor];
    if (!row) return;
    const move = (to: number) => {
      const next = rows[Math.max(0, Math.min(rows.length - 1, to))];
      if (!next) return;
      e.preventDefault();
      setFocus(next.path);
      v.scrollToIndex(rows.indexOf(next));
    };
    if (e.key === "ArrowDown") move(cursor + 1);
    else if (e.key === "ArrowUp") move(cursor - 1);
    else if (e.key === "Home") move(0);
    else if (e.key === "End") move(rows.length - 1);
    else if (e.key === "ArrowRight" && row.path) {
      e.preventDefault();
      if (!row.open) useFiles.getState().toggleExpanded(row.path);
      else move(cursor + 1);
    } else if (e.key === "ArrowLeft" && row.path) {
      e.preventDefault();
      if (row.open) useFiles.getState().toggleExpanded(row.path);
      else move(rows.findIndex((r) => r.path === (parentOf(row.path) ?? "")));
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      go(row.path);
    }
  };

  return (
    <div ref={scroll} role="tree" aria-label="Folders" tabIndex={0} onKeyDown={onKey} className="h-full overflow-auto py-1 outline-none focus-visible:ring-1 focus-visible:ring-accent">
      <div style={{ height: v.getTotalSize(), position: "relative" }}>
        {v.getVirtualItems().map((item) => {
          const row = rows[item.index];
          if (!row) return null;
          const current = row.path === folder;
          const expandable = row.path !== "" && (row.children ?? 1) > 0;
          return (
            <div key={row.path} role="treeitem" data-testid="files-tree-row" data-path={row.path} aria-level={row.depth + 1} aria-selected={current} aria-expanded={row.path ? row.open : undefined}
              data-drop-folder={row.path}
              style={{ position: "absolute", top: 0, left: 0, right: 0, height: ROW_H, transform: `translateY(${item.start}px)`, paddingLeft: 4 + row.depth * 12 }}
              onClick={() => { setFocus(null); go(row.path); }}
              className={`flex cursor-pointer select-none items-center gap-1 pr-2 text-sm ${DROP} ${current ? "bg-accent-dim text-fg" : "text-dim hover:bg-hover hover:text-fg"} ${focus === row.path ? "ring-1 ring-inset ring-accent" : ""}`}>
              {expandable ? (
                <button type="button" tabIndex={-1} aria-label={`${row.open ? "Collapse" : "Expand"} ${row.label}`}
                  onClick={(e) => { e.stopPropagation(); useFiles.getState().toggleExpanded(row.path); }}
                  className={`grid size-4 shrink-0 place-items-center rounded hover:bg-line ${row.open ? "" : "-rotate-90"}`}><ChevronIcon /></button>
              ) : <span className="size-4 shrink-0" />}
              <span className="shrink-0 text-kind-hypothesis"><FolderIcon /></span>
              <span className="min-w-0 flex-1 truncate">{row.label}</span>
            </div>
          );
        })}
      </div>
    </div>
  );
}

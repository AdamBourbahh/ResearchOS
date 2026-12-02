import { useVirtualizer } from "@tanstack/react-virtual";
import { useMemo, useRef } from "react";
import type { DuplicateGroup } from "../../bindings/DuplicateGroup";
import { revealInExplorer } from "../../lib/files/open";
import { formatBytes } from "../../lib/files/preview";
import { useFiles } from "../../stores/files";
import { btn, Empty, iconBtn, Loading, mono } from "../planner/ui";

const ROW_H = 30;

type Row = { type: "group"; group: DuplicateGroup } | { type: "path"; group: DuplicateGroup; path: string };

export function duplicateRows(groups: readonly DuplicateGroup[]): Row[] {
  return groups.flatMap((group) => [{ type: "group", group } as Row, ...group.paths.map((path): Row => ({ type: "path", group, path }))]);
}

/** Groups of identical files: keep one, move the rest to the Recycle Bin. */
export function DuplicatesView() {
  const groups = useFiles((s) => s.duplicates);
  const busy = useFiles((s) => s.busy);
  const scroll = useRef<HTMLDivElement>(null);
  const rows = useMemo(() => duplicateRows(groups ?? []), [groups]);
  const v = useVirtualizer({ count: rows.length, getScrollElement: () => scroll.current, estimateSize: () => ROW_H, overscan: 12 });

  if (groups === null) return <Loading text="Hashing files…" />;
  if (!groups.length) return <Empty title="No duplicates" hint="Every file in this workspace has unique content." />;

  const trash = (paths: string[]) => void useFiles.getState().runOp({ type: "trash", paths }).then((r) => r && useFiles.getState().showDuplicates());
  return (
    <div ref={scroll} className="min-h-0 flex-1 overflow-auto" role="list" aria-label="Duplicate groups">
      <div style={{ height: v.getTotalSize(), position: "relative" }}>
        {v.getVirtualItems().map((item) => {
          const row = rows[item.index];
          if (!row) return null;
          const pos = { position: "absolute" as const, top: 0, left: 0, width: "100%", height: ROW_H, transform: `translateY(${item.start}px)` };
          if (row.type === "group") {
            return (
              <div key={`g:${row.group.hash}`} role="listitem" style={pos} className="flex items-center gap-2 border-t border-line bg-raised px-3 text-xs text-dim">
                <span className={mono}>{row.group.paths.length} copies</span>
                <span className={mono}>{formatBytes(row.group.size)} each</span>
                <span className={`${mono} text-faint`}>{row.group.hash.slice(0, 10)}</span>
              </div>
            );
          }
          const others = row.group.paths.filter((p) => p !== row.path);
          return (
            <div key={`${row.group.hash}:${row.path}`} role="listitem" style={pos} className="group flex items-center gap-2 px-3 pl-6 text-sm hover:bg-hover">
              <span className="min-w-0 flex-1 truncate font-mono text-xs" title={row.path}>{row.path}</span>
              <button type="button" className={`${btn} py-0.5 text-xs`} disabled={busy} aria-label={`Keep ${row.path} and trash the others`} onClick={() => trash(others)}>Keep this, trash others</button>
              <button type="button" className={`${btn} py-0.5 text-xs`} onClick={() => revealInExplorer(row.path)}>Show in folder</button>
              <button type="button" className={`${iconBtn} text-err`} disabled={busy} aria-label={`Trash ${row.path}`} title="Move to Recycle Bin" onClick={() => trash([row.path])}>x</button>
            </div>
          );
        })}
      </div>
    </div>
  );
}

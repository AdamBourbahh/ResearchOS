import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { usePanes } from "../stores/panes";
import { useWorkspace } from "../stores/workspace";
import { relTime } from "../lib/format";

const ROW_H = 26;

export function NoteList() {
  const notes = useWorkspace((s) => s.notes);
  const focusedNote = usePanes((s) => findNote(s, s.focusedId));
  const parentRef = useRef<HTMLDivElement>(null);
  const [cursor, setCursor] = useState(0);
  const idx = Math.min(cursor, Math.max(0, notes.length - 1));

  const v = useVirtualizer({
    count: notes.length,
    getScrollElement: () => parentRef.current,
    estimateSize: () => ROW_H,
    overscan: 12,
  });

  useEffect(() => {
    if (notes.length > 0) v.scrollToIndex(idx);
  }, [idx, notes.length, v]);

  const open = (i: number) => {
    const n = notes[i];
    if (n) void usePanes.getState().openNote(n.id);
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setCursor(Math.min(notes.length - 1, idx + 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setCursor(Math.max(0, idx - 1));
    } else if (e.key === "Home") {
      e.preventDefault();
      setCursor(0);
    } else if (e.key === "End") {
      e.preventDefault();
      setCursor(Math.max(0, notes.length - 1));
    } else if (e.key === "Enter") {
      e.preventDefault();
      open(idx);
    }
  };

  if (notes.length === 0) {
    return <p className="px-3 py-4 text-sm text-faint">No notes in this workspace yet. Add Markdown files to the folder and they appear here.</p>;
  }

  return (
    <div
      ref={parentRef}
      role="listbox"
      aria-label="Notes"
      tabIndex={0}
      onKeyDown={onKey}
      aria-activedescendant={notes[idx] ? `note-${idx}` : undefined}
      className="h-full overflow-auto"
    >
      <div style={{ height: v.getTotalSize(), position: "relative" }}>
        {v.getVirtualItems().map((vi) => {
          const n = notes[vi.index];
          if (!n) return null;
          const active = vi.index === idx;
          const shown = n.id === focusedNote;
          return (
            <div
              key={n.id}
              id={`note-${vi.index}`}
              role="option"
              aria-selected={shown}
              title={n.path}
              onClick={() => {
                setCursor(vi.index);
                open(vi.index);
              }}
              style={{ position: "absolute", top: 0, left: 0, right: 0, height: ROW_H, transform: `translateY(${vi.start}px)` }}
              className={`flex items-center gap-2 border-l-2 px-3 ${shown ? "border-accent text-fg" : "border-transparent text-dim"} ${active ? "bg-hover" : ""}`}
            >
              <span className="min-w-0 flex-1 truncate">{n.title}</span>
              <span className="shrink-0 font-mono text-2xs tabular-nums text-faint">{relTime(n.updated)}</span>
            </div>
          );
        })}
      </div>
    </div>
  );
}

function findNote(s: ReturnType<typeof usePanes.getState>, leafId: string): string | null {
  const stack = [s.root];
  while (stack.length) {
    const n = stack.pop();
    if (!n) break;
    if (n.type === "leaf") {
      if (n.id === leafId) return n.content?.kind === "note" ? n.content.id : null;
    } else stack.push(n.a, n.b);
  }
  return null;
}
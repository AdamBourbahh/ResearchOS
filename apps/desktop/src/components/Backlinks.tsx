import { useVirtualizer } from "@tanstack/react-virtual";
import { useCallback, useEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import type { Backlink } from "../bindings/Backlink";
import type { UnlinkedMention } from "../bindings/UnlinkedMention";
import { linksBacklinks, linksUnlinked } from "../ipc/links";
import { subscribeApp } from "../lib/bus";
import { linkSegments, mentionSegments } from "../lib/links";
import { openNoteIn } from "../lib/noteActions";
import { workspaceTag } from "../lib/workspace/subjects";
import { useSubjects } from "../stores/subjects";
import { reportError } from "../stores/toast";
import { useWorkspace } from "../stores/workspace";

const VIRTUALIZE_OVER = 100;
const REFRESH_DEBOUNCE_MS = 250;
const ROW_H = 38;
const HEAD_H = 24;

type Row =
  | { type: "section"; key: string; label: string; count: number }
  | { type: "source"; key: string; title: string; count: number; workspace: string | null }
  | { type: "linked"; key: string; item: Backlink }
  | { type: "unlinked"; key: string; item: UnlinkedMention }
  | { type: "empty"; key: string; text: string };

/** Group mentions by source note (and its workspace), keeping the order Rust returned. */
export function buildRows(linked: readonly Backlink[], unlinked: readonly UnlinkedMention[]): Row[] {
  const rows: Row[] = [];
  rows.push({ type: "section", key: "s-linked", label: "Linked mentions", count: linked.length });
  if (linked.length === 0) rows.push({ type: "empty", key: "e-linked", text: "No notes link here yet." });
  const groups = new Map<string, Backlink[]>();
  for (const b of linked) {
    const key = `${b.workspace ?? ""}|${b.source}`;
    groups.set(key, [...(groups.get(key) ?? []), b]);
  }
  for (const [src, items] of groups) {
    const first = items[0]!;
    rows.push({ type: "source", key: `ls-${src}`, title: first.sourceTitle, count: items.length, workspace: first.workspace });
    items.forEach((item, i) => rows.push({ type: "linked", key: `l-${src}-${item.line}-${i}`, item }));
  }
  rows.push({ type: "section", key: "s-unlinked", label: "Unlinked mentions", count: unlinked.length });
  if (unlinked.length === 0) rows.push({ type: "empty", key: "e-unlinked", text: "No plain-text mentions of this note." });
  const ugroups = new Map<string, UnlinkedMention[]>();
  for (const u of unlinked) ugroups.set(u.source, [...(ugroups.get(u.source) ?? []), u]);
  for (const [src, items] of ugroups) {
    rows.push({ type: "source", key: `us-${src}`, title: items[0]?.sourceTitle ?? src, count: items.length, workspace: null });
    items.forEach((item, i) => rows.push({ type: "unlinked", key: `u-${src}-${item.line}-${i}`, item }));
  }
  return rows;
}

const heightOf = (r: Row) => (r.type === "linked" || r.type === "unlinked" ? ROW_H : HEAD_H);

function Marked({ parts }: { parts: { text: string; hit: boolean }[] }) {
  return (
    <>
      {parts.map((p, i) =>
        p.hit ? (
          <mark key={i} className="rounded-sm bg-accent-dim px-0.5 text-fg">{p.text}</mark>
        ) : (
          <span key={i}>{p.text}</span>
        ),
      )}
    </>
  );
}

interface Props { noteId: string; title: string }

export function Backlinks({ noteId, title }: Props) {
  const [linked, setLinked] = useState<Backlink[]>([]);
  const [unlinked, setUnlinked] = useState<UnlinkedMention[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [height, setHeight] = useState(210);
  const seq = useRef(0);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const scroller = useRef<HTMLDivElement>(null);
  const recents = useWorkspace((s) => s.recents);
  const subjects = useSubjects((s) => s.subjects);

  const refresh = useCallback(async () => {
    const mine = ++seq.current;
    try {
      const [l, u] = await Promise.all([linksBacklinks(noteId), linksUnlinked(noteId)]);
      if (mine !== seq.current) return;
      setLinked(l);
      setUnlinked(u);
      setLoaded(true);
    } catch (e) {
      if (mine === seq.current) reportError(e);
    }
  }, [noteId]);

  useEffect(() => {
    setLoaded(false);
    void refresh();
    const off = subscribeApp((e) => {
      if (e.type === "graph-fit") return;
      clearTimeout(timer.current);
      timer.current = setTimeout(() => void refresh(), REFRESH_DEBOUNCE_MS);
    });
    return () => {
      off();
      clearTimeout(timer.current);
      seq.current++;
    };
  }, [refresh]);

  const rows = useMemo(() => buildRows(linked, unlinked), [linked, unlinked]);
  const names = useMemo(() => [noteId, noteId.slice(noteId.lastIndexOf("/") + 1), title], [noteId, title]);
  const virtual = rows.length > VIRTUALIZE_OVER;
  const v = useVirtualizer({
    count: virtual ? rows.length : 0,
    getScrollElement: () => scroller.current,
    estimateSize: (i) => heightOf(rows[i]!),
    overscan: 10,
  });

  const open = (source: string, line: number, workspace: string | null = null) => void openNoteIn(workspace, source, line);

  const renderRow = (r: Row): ReactNode => {
    switch (r.type) {
      case "section":
        return (
          <div className="flex h-full items-center gap-2 bg-surface px-3 text-xs font-medium text-dim">
            {r.label}
            <span className="rounded-full bg-hover px-1.5 font-mono text-2xs tabular-nums text-dim">{r.count}</span>
          </div>
        );
      case "source": {
        const tag = workspaceTag(r.workspace, recents, subjects);
        return (
          <div className="flex h-full items-center gap-2 px-3 text-sm text-fg">
            <span className="min-w-0 truncate">{r.title}</span>
            <span className="font-mono text-2xs tabular-nums text-faint">{r.count}</span>
            {r.workspace && (
              <span className="ml-auto flex shrink-0 items-center gap-1 text-2xs text-dim" title="In another workspace: opening it switches workspace">
                {tag?.color && <span className="size-2 rounded-sm" style={{ backgroundColor: tag.color }} aria-hidden="true" />}
                {tag?.label ?? "Other workspace"}
              </span>
            )}
          </div>
        );
      }
      case "empty":
        return <div className="flex h-full items-center px-3 text-sm text-faint">{r.text}</div>;
      case "linked":
        return (
          <RowButton line={r.item.line} onClick={() => open(r.item.source, r.item.line, r.item.workspace)}>
            <Marked parts={linkSegments(r.item.context, names, r.item.kind)} />
          </RowButton>
        );
      case "unlinked":
        return (
          <RowButton line={r.item.line} onClick={() => open(r.item.source, r.item.line)}>
            <Marked parts={mentionSegments(r.item.context, r.item.matched)} />
          </RowButton>
        );
    }
  };

  const onResizeStart = (e: ReactPointerEvent<HTMLDivElement>) => {
    e.preventDefault();
    const startY = e.clientY;
    const startH = height;
    const move = (ev: PointerEvent) => setHeight(Math.min(520, Math.max(90, startH + startY - ev.clientY)));
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  return (
    <section aria-label="Backlinks" className="relative flex shrink-0 flex-col border-t border-line bg-surface" style={{ height }}>
      <div
        role="separator"
        aria-orientation="horizontal"
        aria-label="Resize backlinks"
        onPointerDown={onResizeStart}
        className="absolute inset-x-0 -top-1 z-10 h-2 cursor-row-resize hover:bg-accent/30"
      />
      <header className="flex h-6 shrink-0 items-center gap-3 border-b border-line px-3 font-mono text-2xs tabular-nums text-dim">
        <span>Backlinks</span>
        <span>{linked.length} linked</span>
        <span>{unlinked.length} unlinked</span>
        {!loaded && <span className="text-faint">loading{"…"}</span>}
      </header>
      <div ref={scroller} className="min-h-0 flex-1 overflow-auto">
        {virtual ? (
          <div style={{ height: v.getTotalSize(), position: "relative" }}>
            {v.getVirtualItems().map((vi) => {
              const r = rows[vi.index];
              if (!r) return null;
              return (
                <div key={r.key} style={{ position: "absolute", top: 0, left: 0, right: 0, height: heightOf(r), transform: `translateY(${vi.start}px)` }}>
                  {renderRow(r)}
                </div>
              );
            })}
          </div>
        ) : (
          rows.map((r) => (
            <div key={r.key} style={{ height: heightOf(r) }}>
              {renderRow(r)}
            </div>
          ))
        )}
      </div>
    </section>
  );
}

function RowButton({ line, onClick, children }: { line: number; onClick: () => void; children: ReactNode }) {
  return (
    <button type="button" onClick={onClick} className="flex h-full w-full items-center gap-2 pl-6 pr-3 text-left text-sm text-dim hover:bg-hover hover:text-fg">
      <span className="w-8 shrink-0 text-right font-mono text-2xs tabular-nums text-faint">{line}</span>
      <span className="selectable min-w-0 flex-1 truncate">{children}</span>
    </button>
  );
}

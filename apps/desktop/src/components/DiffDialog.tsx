import { useMemo } from "react";
import { changedLines, diffLines } from "../lib/lineDiff";

export interface DiffAction {
  label: string;
  run: () => void;
  danger?: boolean;
}

/** Line diff of two versions of a note, with the caller's resolution buttons. */
export function DiffDialog({ title, before, after, beforeLabel, afterLabel, actions, onClose }: {
  title: string; before: string; after: string; beforeLabel: string; afterLabel: string; actions: DiffAction[]; onClose: () => void;
}) {
  const lines = useMemo(() => diffLines(before, after), [before, after]);
  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/45 p-6" onMouseDown={onClose}>
      <div role="dialog" aria-modal="true" aria-label={title} onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => { if (e.key === "Escape") onClose(); }}
        className="flex max-h-[80vh] w-[860px] max-w-full flex-col overflow-hidden rounded-lg border border-line-strong bg-raised shadow-2xl">
        <header className="flex shrink-0 items-center gap-3 border-b border-line px-3 py-2">
          <h2 className="min-w-0 flex-1 truncate text-sm font-semibold">{title}</h2>
          <span className="font-mono text-2xs tabular-nums text-faint">{changedLines(lines)} changed lines</span>
          <span className="text-2xs"><span className="text-err">− {beforeLabel}</span> <span className="ml-2 text-ok">+ {afterLabel}</span></span>
        </header>
        <pre aria-label="Differences" className="selectable min-h-0 flex-1 overflow-auto bg-bg py-1 font-mono text-xs leading-5">
          {lines.map((l, i) => (
            <div key={i} className={l.op === "add" ? "bg-ok/15 text-fg" : l.op === "del" ? "bg-err/15 text-fg" : "text-dim"}>
              <span className="inline-block w-5 select-none text-center text-faint">{l.op === "add" ? "+" : l.op === "del" ? "−" : " "}</span>{l.text || " "}
            </div>
          ))}
        </pre>
        <footer className="flex shrink-0 flex-wrap justify-end gap-2 border-t border-line px-3 py-2">
          {actions.map((a) => (
            <button key={a.label} type="button" onClick={() => { a.run(); onClose(); }}
              className={`rounded-md border px-2.5 py-1 text-xs hover:bg-hover ${a.danger ? "border-warn/60 text-warn" : "border-line-strong"}`}>{a.label}</button>
          ))}
          <button type="button" autoFocus onClick={onClose} className="rounded-md px-2.5 py-1 text-xs text-dim hover:text-fg">Close</button>
        </footer>
      </div>
    </div>
  );
}

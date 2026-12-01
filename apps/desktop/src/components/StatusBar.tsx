import { useEffect, useState } from "react";
import { runCommand } from "../actions";
import { nf, relTime } from "../lib/format";
import { leaves } from "../lib/paneTree";
import { usePanes } from "../stores/panes";
import { useTheme } from "../stores/theme";
import { useWorkspace } from "../stores/workspace";
import { MoonIcon, SunIcon } from "./Icons";
import { FocusPill } from "./planner/FocusPill";

export function StatusBar() {
  const stats = useWorkspace((s) => s.stats);
  const ix = useWorkspace((s) => s.indexer);
  const panes = usePanes((s) => leaves(s.root).length);
  const theme = useTheme((s) => s.theme);
  const [, tick] = useState(0);
  useEffect(() => {
    const t = setInterval(() => tick((n) => n + 1), 15000);
    return () => clearInterval(t);
  }, []);

  const pct = ix.total > 0 ? Math.min(100, (ix.done / ix.total) * 100) : 0;

  return (
    <footer className="flex h-6 shrink-0 items-center gap-4 border-t border-line bg-surface px-3 font-mono text-2xs tabular-nums text-dim">
      <button type="button" onClick={() => runCommand("index.status")} className="flex items-center gap-2 hover:text-fg" title="Show index status">
        {ix.phase === "scanning" ? (
          <>
            <span className="size-1.5 rounded-full bg-warn" aria-hidden="true" />
            <span>scanning {nf.format(ix.done)}/{nf.format(ix.total)}</span>
            <span className="h-1 w-20 overflow-hidden rounded-full bg-line" role="progressbar" aria-valuenow={Math.round(pct)} aria-valuemin={0} aria-valuemax={100}>
              <span className="block h-full bg-accent" style={{ width: `${pct}%` }} />
            </span>
          </>
        ) : ix.error ? (
          <>
            <span className="size-1.5 rounded-full bg-err" aria-hidden="true" />
            <span className="text-err">indexer error</span>
          </>
        ) : (
          <>
            <span className="size-1.5 rounded-full bg-ok" aria-hidden="true" />
            <span>indexed</span>
          </>
        )}
      </button>
      {stats && (
        <span>
          {nf.format(stats.notes)} notes · {nf.format(stats.files)} files · {nf.format(stats.elapsedMs)} ms
        </span>
      )}
      {ix.last && ix.lastAt !== null && <span className="text-faint">last: {ix.last}, {relTime(ix.lastAt)}</span>}
      <span className="ml-auto" />
      <FocusPill />
      <span>{panes} {panes === 1 ? "pane" : "panes"}</span>
      <button
        type="button"
        onClick={() => runCommand("theme.toggle")}
        aria-label={`Switch to ${theme === "dark" ? "light" : "dark"} theme`}
        title="Toggle theme"
        className="flex items-center gap-1.5 hover:text-fg"
      >
        {theme === "dark" ? <MoonIcon /> : <SunIcon />}
        {theme}
      </button>
    </footer>
  );
}
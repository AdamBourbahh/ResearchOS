import { useEffect, useRef } from "react";
import { COMMANDS } from "../commands";
import { formatShortcut } from "../keymap";
import { NAV_ITEMS } from "../lib/planner/nav";
import { useUi } from "../stores/ui";

const OTHER: readonly [string, string][] = [
  ["Ctrl+K", "Command palette"],
  ["Ctrl+Shift+N", "Quick add task (also: type + in the palette)"],
  ["Ctrl+Shift+I", "Quick capture to the Inbox"],
  ["Ctrl+N", "New note"],
  ["Ctrl+B", "Toggle notes sidebar"],
  ["Ctrl+Shift+E", "Collapse or expand navigation"],
  ["Ctrl+\\", "Split pane right"],
  ["Ctrl+W", "Close pane"],
  ["?", "This list (not while typing)"],
];

/** `?` cheat-sheet: navigation chords and global shortcuts. */
export function ShortcutHelp() {
  const open = useUi((s) => s.shortcutsOpen);
  if (!open) return null;
  return <HelpDialog />;
}

function HelpDialog() {
  const close = () => useUi.getState().setShortcutsOpen(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => ref.current?.focus(), []);
  const kbd = "rounded border border-line-strong px-1.5 py-px font-mono text-2xs text-dim";
  return (
    <div className="fixed inset-0 z-40 flex items-start justify-center bg-black/45 pt-[10vh]" onMouseDown={close}>
      <div ref={ref} tabIndex={-1} role="dialog" aria-modal="true" aria-label="Keyboard shortcuts" onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => { if (e.key === "Escape" || e.key === "?") { e.preventDefault(); close(); } }}
        className="max-h-[78vh] w-[620px] max-w-[92vw] animate-rise overflow-auto rounded-lg border border-line-strong bg-raised p-4 shadow-2xl outline-none">
        <div className="mb-3 flex items-baseline gap-2">
          <h2 className="text-lg font-semibold">Keyboard shortcuts</h2>
          <span className="text-xs text-faint">esc to close</span>
        </div>
        <div className="grid gap-x-6 gap-y-4 sm:grid-cols-2">
          <section aria-label="Go to">
            <h3 className="mb-1.5 text-xs text-dim">Go to: press g, then</h3>
            <ul className="grid gap-1">
              {NAV_ITEMS.map((i) => (
                <li key={i.id} className="flex items-center gap-2 text-sm">
                  <span className="flex-1">{i.label}</span>
                  <kbd className={kbd}>g</kbd><kbd className={kbd}>{i.chord}</kbd>
                </li>
              ))}
            </ul>
          </section>
          <section aria-label="Global">
            <h3 className="mb-1.5 text-xs text-dim">Anywhere</h3>
            <ul className="grid gap-1">
              {OTHER.map(([combo, what]) => (
                <li key={combo} className="flex items-center gap-2 text-sm">
                  <span className="flex-1">{what}</span>
                  <kbd className={kbd}>{formatShortcut(combo)}</kbd>
                </li>
              ))}
            </ul>
            <p className="mt-3 text-xs text-faint">{COMMANDS.length} commands are available in the palette.</p>
          </section>
        </div>
      </div>
    </div>
  );
}

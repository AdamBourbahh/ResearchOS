import { useEffect, useRef } from "react";
import { openWorkspaceDialog, runCommand } from "../actions";
import { formatShortcut } from "../keymap";
import { MAX_PANES, leaves } from "../lib/paneTree";
import { usePanes } from "../stores/panes";
import { useUi } from "../stores/ui";
import { useWorkspace } from "../stores/workspace";
import { ChevronIcon, SidebarIcon, SplitDownIcon, SplitRightIcon } from "./Icons";
import { WorkspaceKindBadge } from "./KindDot";

const iconBtn = "rounded p-1.5 text-dim hover:bg-hover hover:text-fg disabled:opacity-30 disabled:hover:bg-transparent";

export function TopBar() {
  const current = useWorkspace((s) => s.current);
  const full = usePanes((s) => leaves(s.root).length >= MAX_PANES);
  return (
    <header className="flex h-9 shrink-0 items-center gap-1 border-b border-line bg-surface px-2">
      <button type="button" aria-label="Toggle sidebar" title={`Toggle sidebar (${formatShortcut("Ctrl+B")})`} className={iconBtn} onClick={() => runCommand("sidebar.toggle")}>
        <SidebarIcon />
      </button>
      <Switcher />
      {current && <WorkspaceKindBadge kind={current.config.kind} />}
      <div className="ml-auto flex items-center gap-0.5">
        <button type="button" aria-label="Split pane right" title={`Split pane right (${formatShortcut("Ctrl+\\")})`} disabled={full} className={iconBtn} onClick={() => runCommand("pane.splitRight")}>
          <SplitRightIcon />
        </button>
        <button type="button" aria-label="Split pane down" title={`Split pane down (${formatShortcut("Ctrl+Shift+\\")})`} disabled={full} className={iconBtn} onClick={() => runCommand("pane.splitDown")}>
          <SplitDownIcon />
        </button>
        <button
          type="button"
          onClick={() => runCommand("palette.open")}
          className="ml-2 flex items-center gap-2 rounded-md border border-line-strong px-2 py-1 text-sm text-dim hover:bg-hover hover:text-fg"
        >
          Search or run a command <kbd className="font-mono text-2xs text-faint">{formatShortcut("Ctrl+K")}</kbd>
        </button>
      </div>
    </header>
  );
}

function Switcher() {
  const current = useWorkspace((s) => s.current);
  const recents = useWorkspace((s) => s.recents);
  const open = useUi((s) => s.switcherOpen);
  const setOpen = useUi((s) => s.setSwitcherOpen);
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [open, setOpen]);

  return (
    <div ref={ref} className="relative">
      <button
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="flex items-center gap-1.5 rounded px-2 py-1 font-medium hover:bg-hover"
      >
        {current?.config.name ?? "Workspace"} <ChevronIcon />
      </button>
      {open && (
        <div role="menu" aria-label="Workspaces" className="absolute left-0 top-full z-30 mt-1 w-[300px] animate-rise rounded-md border border-line-strong bg-raised p-1 shadow-xl">
          {recents.map((w) => (
            <button
              key={w.id}
              type="button"
              role="menuitem"
              disabled={!w.available}
              autoFocus={w.id === current?.id}
              onClick={() => {
                setOpen(false);
                if (w.id !== current?.id) void useWorkspace.getState().open(w.root);
              }}
              className={`flex w-full items-center gap-2 rounded px-2 py-1.5 text-left hover:bg-hover disabled:opacity-40 ${w.id === current?.id ? "text-accent" : ""}`}
            >
              <span className="min-w-0 flex-1">
                <span className="block truncate">{w.name}</span>
                <span className="block truncate font-mono text-2xs text-faint">{w.root}</span>
              </span>
              <WorkspaceKindBadge kind={w.kind} />
            </button>
          ))}
          <div className="my-1 h-px bg-line" />
          <button type="button" role="menuitem" className="w-full rounded px-2 py-1.5 text-left hover:bg-hover" onClick={() => { setOpen(false); void openWorkspaceDialog(); }}>
            Open workspace{"\u2026"}
          </button>
          <button type="button" role="menuitem" className="w-full rounded px-2 py-1.5 text-left hover:bg-hover" onClick={() => { setOpen(false); runCommand("workspace.create"); }}>
            New workspace{"\u2026"}
          </button>
        </div>
      )}
    </div>
  );
}
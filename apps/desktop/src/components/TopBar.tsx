import { useEffect, useMemo, useRef } from "react";
import { openWorkspaceDialog, runCommand } from "../actions";
import { formatShortcut } from "../keymap";
import { MAX_PANES, leaves } from "../lib/paneTree";
import { subjectOf, switcherSections } from "../lib/workspace/subjects";
import { usePanes } from "../stores/panes";
import { useSubjects } from "../stores/subjects";
import { useUi } from "../stores/ui";
import { useWorkspace } from "../stores/workspace";
import { ChevronIcon, SearchIcon, SidebarIcon, SplitDownIcon, SplitRightIcon } from "./Icons";
import { WorkspaceKindBadge } from "./KindDot";

const iconBtn = "grid size-8 shrink-0 place-items-center rounded text-dim hover:bg-hover hover:text-fg disabled:opacity-30 disabled:hover:bg-transparent";
export function TopBar() {
  const current = useWorkspace((s) => s.current);
  const sidebar = useUi((s) => s.sidebarOpen);
  const full = usePanes((s) => leaves(s.root).length >= MAX_PANES);
  const assistant = useUi((s) => s.assistantOpen);
  return (
    <header className="flex shrink-0 items-center justify-between gap-x-2 border-b border-line bg-surface px-2">
      <div className="flex h-11 min-w-0 items-center gap-1">
        <button type="button" aria-label="Toggle sidebar" aria-pressed={sidebar} title={`Toggle sidebar (${formatShortcut("Ctrl+B")})`} className={iconBtn} onClick={() => runCommand("sidebar.toggle")}>
          <SidebarIcon />
        </button>
        <Switcher />
        {current && <span className="ml-1 hidden shrink-0 xl:inline"><WorkspaceKindBadge kind={current.config.kind} /></span>}
      </div>
      <div className="flex items-center gap-1">
        <button type="button" aria-label="Search or run a command" title={formatShortcut("Ctrl+K")} onClick={() => runCommand("palette.open")}
          className="mr-1 flex h-8 items-center gap-2 rounded-md border border-line-strong bg-bg px-2.5 text-sm text-dim hover:border-accent hover:text-fg">
          <SearchIcon />
          <span>Search</span>
          <kbd className="hidden rounded border border-line px-1 font-mono text-2xs text-dim sm:inline">{formatShortcut("Ctrl+K")}</kbd>
        </button>
        <button type="button" aria-pressed={assistant} title={`Workspace Assistant (${formatShortcut("Ctrl+Shift+A")})`} onClick={() => runCommand("agent.open")}
          className={`mr-1 h-8 rounded-md border px-2.5 text-sm ${assistant ? "border-accent bg-accent-dim text-fg" : "border-line-strong text-dim hover:border-accent hover:text-fg"}`}>
          Assistant
        </button>
        <button type="button" aria-label="Split pane right" title={`Split pane right (${formatShortcut("Ctrl+\\")})`} disabled={full} className={iconBtn} onClick={() => runCommand("pane.splitRight")}>
          <SplitRightIcon />
        </button>
        <button type="button" aria-label="Split pane down" title={`Split pane down (${formatShortcut("Ctrl+Shift+\\")})`} disabled={full} className={iconBtn} onClick={() => runCommand("pane.splitDown")}>
          <SplitDownIcon />
        </button>
      </div>
    </header>
  );
}

function Switcher() {
  const current = useWorkspace((s) => s.current);
  const recents = useWorkspace((s) => s.recents);
  const subjects = useSubjects((s) => s.subjects);
  const groups = useSubjects((s) => s.groups);
  const open = useUi((s) => s.switcherOpen);
  const setOpen = useUi((s) => s.setSwitcherOpen);
  const ref = useRef<HTMLDivElement>(null);
  const sections = useMemo(() => switcherSections(recents, subjects, groups), [recents, subjects, groups]);
  const currentColor = current ? subjectOf(current.config, subjects)?.color ?? null : null;

  useEffect(() => {
    if (!useSubjects.getState().loaded) void useSubjects.getState().load();
  }, [current?.id]);

  useEffect(() => {
    if (!open) return;
    // Workspaces can arrive in the library through sync at any time.
    void useWorkspace.getState().refreshRecents();
    void useSubjects.getState().load();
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
    <div ref={ref} className="relative min-w-0">
      <button
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        title={current?.config.name ?? "Workspaces"}
        className="flex h-8 max-w-full items-center gap-1.5 rounded px-2 font-semibold hover:bg-hover"
      >
        {currentColor && <span className="size-2.5 shrink-0 rounded-sm" style={{ backgroundColor: currentColor }} aria-hidden="true" />}
        <span className="max-w-[14rem] truncate">{current?.config.name ?? "Workspace"}</span>
        <span className="shrink-0 text-dim"><ChevronIcon /></span>
      </button>
      {open && (
        <div role="menu" aria-label="Workspaces" className="absolute left-0 top-full z-30 mt-1 w-80 max-w-[85vw] animate-rise rounded-md border border-line-strong bg-raised p-1 shadow-xl">
          <div className="max-h-[55vh] overflow-y-auto">
          {sections.map((section) => (
            <div key={section.label ?? ""} role="group" aria-label={section.label ?? "Workspaces"}>
              {section.label && <div className="px-2 pb-0.5 pt-2 text-2xs font-semibold uppercase tracking-wide text-faint">{section.label}</div>}
              {section.items.map(({ workspace: w, color }) => (
                <button
                  key={w.id}
                  type="button"
                  role="menuitem"
                  autoFocus={w.id === current?.id}
                  onClick={() => {
                    setOpen(false);
                    if (w.id !== current?.id) void useWorkspace.getState().open(w.root);
                  }}
                  className={`flex w-full items-center gap-2 rounded px-2 py-1.5 text-left hover:bg-hover disabled:opacity-40 ${w.id === current?.id ? "text-accent" : ""}`}
                >
                  {color && <span className="size-2.5 shrink-0 rounded-sm" style={{ backgroundColor: color }} aria-hidden="true" />}
                  <span className="min-w-0 flex-1">
                    <span className="block truncate">{w.name}</span>
                    <span className="block truncate font-mono text-2xs text-faint">{w.root}</span>
                  </span>
                  {!color && <WorkspaceKindBadge kind={w.kind} />}
                </button>
              ))}
            </div>
          ))}
          </div>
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

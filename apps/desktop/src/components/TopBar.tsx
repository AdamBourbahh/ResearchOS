import { useEffect, useRef } from "react";
import { openWorkspaceDialog, runCommand } from "../actions";
import { formatShortcut } from "../keymap";
import { MAX_PANES, leaves } from "../lib/paneTree";
import { workbenchVisible } from "../lib/workbenchVisibility";
import { usePanes } from "../stores/panes";
import { useUi } from "../stores/ui";
import { useWorkspace } from "../stores/workspace";
import { AgentIcon, BookIcon, CheckIcon, ChevronIcon, DataIcon, GraphIcon, LabIcon, SearchIcon, SidebarIcon, SplitDownIcon, SplitRightIcon, TerminalIcon } from "./Icons";
import { WorkspaceKindBadge } from "./KindDot";

const iconBtn = "grid size-8 shrink-0 place-items-center rounded text-dim hover:bg-hover hover:text-fg disabled:opacity-30 disabled:hover:bg-transparent";
const workbenches = [
  { kind: "graph", label: "Graph", title: "Knowledge graph", command: "graph.global", Icon: GraphIcon },
  { kind: "literature", label: "Literature", title: "Paper library and SOTA matrices", command: "literature.library", Icon: BookIcon },
  { kind: "lab", label: "Lab", title: "Experiments and hypotheses", command: "lab.runs", Icon: LabIcon },
  { kind: "data", label: "Data", title: "CSV sheets and note views", command: "data.sheet", Icon: DataIcon },
  { kind: "study", label: "Study", title: "Review cards and concepts", command: "study.review", Icon: CheckIcon },
  { kind: "agent", label: "Agents", title: "Agent Hub", command: "agent.open", Icon: AgentIcon },
  { kind: "cli", label: "CLI", title: "Agent terminal", command: "cli.open", Icon: TerminalIcon },
] as const;

export function TopBar() {
  const current = useWorkspace((s) => s.current);
  const sidebar = useUi((s) => s.sidebarOpen);
  const full = usePanes((s) => leaves(s.root).length >= MAX_PANES);
  const activeKind = usePanes((s) => {
    const all = leaves(s.root);
    return (all.find((l) => l.id === s.focusedId) ?? all[0])?.content?.kind ?? null;
  });
  return (
    <header className="grid shrink-0 grid-cols-[minmax(0,1fr)_auto] items-center gap-x-2 border-b border-line bg-surface px-2 lg:grid-cols-[minmax(0,auto)_minmax(0,1fr)_auto]">
      <div className="flex h-11 min-w-0 items-center gap-1">
        <button type="button" aria-label="Toggle sidebar" aria-pressed={sidebar} title={`Toggle sidebar (${formatShortcut("Ctrl+B")})`} className={iconBtn} onClick={() => runCommand("sidebar.toggle")}>
          <SidebarIcon />
        </button>
        <Switcher />
        {current && <span className="ml-1 hidden shrink-0 xl:inline"><WorkspaceKindBadge kind={current.config.kind} /></span>}
      </div>
      <div className="col-start-2 row-start-1 flex items-center gap-1 lg:col-start-3">
        <button type="button" aria-label="Search or run a command" title={formatShortcut("Ctrl+K")} onClick={() => runCommand("palette.open")}
          className="mr-1 flex h-8 items-center gap-2 rounded-md border border-line-strong bg-bg px-2.5 text-sm text-dim hover:border-accent hover:text-fg">
          <SearchIcon />
          <span>Search</span>
          <kbd className="hidden rounded border border-line px-1 font-mono text-2xs text-dim sm:inline">{formatShortcut("Ctrl+K")}</kbd>
        </button>
        <button type="button" aria-label="Split pane right" title={`Split pane right (${formatShortcut("Ctrl+\\")})`} disabled={full} className={iconBtn} onClick={() => runCommand("pane.splitRight")}>
          <SplitRightIcon />
        </button>
        <button type="button" aria-label="Split pane down" title={`Split pane down (${formatShortcut("Ctrl+Shift+\\")})`} disabled={full} className={iconBtn} onClick={() => runCommand("pane.splitDown")}>
          <SplitDownIcon />
        </button>
      </div>
      {current && (
        <nav aria-label="Workbenches" className="col-span-2 col-start-1 row-start-2 flex min-w-0 items-center gap-0.5 overflow-x-auto border-t border-line lg:col-span-1 lg:col-start-2 lg:row-start-1 lg:border-t-0 lg:border-l lg:pl-2">
          {workbenches.filter(({ kind }) => !(kind in workbenchVisible) || workbenchVisible[kind as keyof typeof workbenchVisible]).map(({ kind, label, title, command, Icon }) => (
            <button type="button" key={kind} aria-current={activeKind === kind ? "page" : undefined} title={title}
              onClick={() => runCommand(command)}
              className="my-1 flex h-8 shrink-0 items-center gap-1.5 rounded-md px-2.5 text-sm text-dim hover:bg-hover hover:text-fg aria-[current=page]:bg-accent-dim aria-[current=page]:text-fg">
              <span className={activeKind === kind ? "text-accent" : ""}><Icon /></span>
              {label}
            </button>
          ))}
        </nav>
      )}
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
    <div ref={ref} className="relative min-w-0">
      <button
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        title={current?.config.name ?? "Workspaces"}
        className="flex h-8 max-w-full items-center gap-1.5 rounded px-2 font-semibold hover:bg-hover"
      >
        <span className="max-w-[14rem] truncate">{current?.config.name ?? "Workspace"}</span>
        <span className="shrink-0 text-dim"><ChevronIcon /></span>
      </button>
      {open && (
        <div role="menu" aria-label="Workspaces" className="absolute left-0 top-full z-30 mt-1 w-80 max-w-[85vw] animate-rise rounded-md border border-line-strong bg-raised p-1 shadow-xl">
          <div className="max-h-[45vh] overflow-y-auto">
          {recents.filter((w) => w.available).map((w) => (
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
              <span className="min-w-0 flex-1">
                <span className="block truncate">{w.name}</span>
                <span className="block truncate font-mono text-2xs text-faint">{w.root}</span>
              </span>
              <WorkspaceKindBadge kind={w.kind} />
            </button>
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

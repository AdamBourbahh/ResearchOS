import { useRef, type KeyboardEvent, type ReactElement } from "react";
import { runCommand } from "../actions";
import { formatShortcut } from "../keymap";
import { NAV_GROUP_ORDER, NAV_ITEMS, navItemFor, type NavIcon } from "../lib/planner/nav";
import { leaves } from "../lib/paneTree";
import { useInbox } from "../stores/inbox";
import { usePanes } from "../stores/panes";
import { useUi } from "../stores/ui";
import {
  AgentIcon, BookIcon, ChevronLeftIcon, ChevronRightIcon, CheckIcon, DataIcon, FilesIcon, FocusIcon, GradesIcon, SubjectsIcon, GraphIcon, HelpIcon, InboxIcon, LabIcon,
  NotesIcon, ScheduleIcon, SettingsIcon, TasksIcon, TerminalIcon, TodayIcon,
} from "./Icons";

const ICONS: Record<NavIcon, () => ReactElement> = {
  today: TodayIcon, tasks: TasksIcon, schedule: ScheduleIcon, focus: FocusIcon, grades: GradesIcon, subjects: SubjectsIcon, notes: NotesIcon, library: BookIcon,
  lab: LabIcon, study: CheckIcon, data: DataIcon, graph: GraphIcon, files: FilesIcon, inbox: InboxIcon, agents: AgentIcon, cli: TerminalIcon, settings: SettingsIcon,
};

/** `99+` keeps the badge from growing past the rail. */
export const badgeText = (n: number): string => (n > 99 ? "99+" : String(n));

/** Left navigation rail: every area of the app, collapsible to icons, arrow-key navigable. */
export function Rail() {
  const expanded = useUi((s) => s.railExpanded);
  const activeKind = usePanes((s) => {
    const all = leaves(s.root);
    return (all.find((l) => l.id === s.focusedId) ?? all[0])?.content?.kind ?? null;
  });
  const active = navItemFor(activeKind)?.id;
  const inboxCount = useInbox((s) => s.items.length);
  const root = useRef<HTMLElement>(null);

  const onKey = (e: KeyboardEvent) => {
    const d = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (!d) return;
    const buttons = [...(root.current?.querySelectorAll<HTMLButtonElement>("button[data-nav]") ?? [])];
    const i = buttons.findIndex((b) => b === document.activeElement);
    const next = buttons[(i + d + buttons.length) % buttons.length];
    if (next) {
      e.preventDefault();
      next.focus();
    }
  };

  return (
    <nav ref={root} aria-label="Primary" onKeyDown={onKey}
      className={`flex shrink-0 flex-col border-r border-line bg-surface py-1.5 ${expanded ? "w-[10.5rem]" : "w-11"}`}>
      <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto overflow-x-hidden px-1.5">
        {NAV_GROUP_ORDER.map((group, gi) => {
          const items = NAV_ITEMS.filter((i) => i.group === group);
          if (!items.length) return null;
          return (
            <div key={group} role="group" aria-label={group} className={`flex flex-col gap-px ${gi > 0 ? "border-t border-line pt-2" : ""} ${group === "system" ? "mt-auto" : ""}`}>
              {items.map((item) => {
                const Icon = ICONS[item.icon];
                const current = active === item.id;
                const count = item.badge === "inbox" ? inboxCount : 0;
                return (
                  <button key={item.id} type="button" data-nav={item.id} data-testid={`nav-${item.id}`} aria-current={current ? "page" : undefined}
                    aria-label={expanded ? undefined : count ? `${item.label} (${count} waiting)` : item.label}
                    title={`${item.title} (g ${item.chord})`}
                    onClick={() => runCommand(item.command)}
                    className={`group relative flex h-7 items-center gap-2 rounded px-[7px] text-sm text-dim hover:bg-hover hover:text-fg aria-[current=page]:bg-accent-dim aria-[current=page]:text-fg ${current ? "before:absolute before:-left-1.5 before:top-1.5 before:bottom-1.5 before:w-0.5 before:rounded-full before:bg-accent" : ""}`}>
                    <span className={`relative shrink-0 ${current ? "text-accent" : ""}`}>
                      <Icon />
                      {!expanded && count > 0 && <span data-testid={`nav-${item.id}-badge`} className="absolute -right-1.5 -top-1.5 min-w-3.5 rounded-full bg-accent px-0.5 text-center font-mono text-[9px] leading-3.5 tabular-nums text-accent-fg">{badgeText(count)}</span>}
                    </span>
                    {expanded && (
                      <>
                        <span className="min-w-0 flex-1 truncate text-left">{item.label}</span>
                        {count > 0 && <span data-testid={`nav-${item.id}-badge`} aria-label={`${count} waiting`} className="rounded-full bg-accent px-1.5 font-mono text-2xs leading-4 tabular-nums text-accent-fg">{badgeText(count)}</span>}
                        <kbd className="hidden font-mono text-2xs text-faint group-hover:inline group-focus-visible:inline">g {item.chord}</kbd>
                      </>
                    )}
                  </button>
                );
              })}
            </div>
          );
        })}
      </div>
      <div className="flex flex-col gap-px border-t border-line px-1.5 pt-1.5">
        <button type="button" aria-label="Keyboard shortcuts" title="Keyboard shortcuts (?)" onClick={() => runCommand("help.shortcuts")}
          className="flex h-7 items-center gap-2 rounded px-[7px] text-sm text-dim hover:bg-hover hover:text-fg">
          <HelpIcon />
          {expanded && <span className="flex-1 truncate text-left">Shortcuts</span>}
        </button>
        <button type="button" aria-label={expanded ? "Collapse navigation" : "Expand navigation"} aria-expanded={expanded}
          title={`${expanded ? "Collapse" : "Expand"} navigation (${formatShortcut("Ctrl+Shift+E")})`} onClick={() => runCommand("rail.toggle")}
          className="flex h-7 items-center gap-2 rounded px-[7px] text-sm text-dim hover:bg-hover hover:text-fg">
          {expanded ? <ChevronLeftIcon /> : <ChevronRightIcon />}
          {expanded && <span className="flex-1 truncate text-left">Collapse</span>}
        </button>
      </div>
    </nav>
  );
}

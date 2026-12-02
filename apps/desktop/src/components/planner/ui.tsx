import type { ReactNode } from "react";
import { useSubjects } from "../../stores/subjects";
import { useWorkspace } from "../../stores/workspace";
import { subjectColor, subjectOptions } from "../../lib/planner/subjects";
import { usePanes } from "../../stores/panes";

export const field = "min-w-0 rounded border border-line-strong bg-bg px-2 py-1 text-sm outline-none focus:border-accent disabled:opacity-50";
export const btn = "rounded border border-line-strong px-2.5 py-1 text-sm text-dim hover:bg-hover hover:text-fg disabled:opacity-40 disabled:hover:bg-transparent";
export const btnPrimary = "rounded bg-accent-dim px-2.5 py-1 text-sm text-accent hover:brightness-110 disabled:opacity-40";
export const iconBtn = "grid size-6 shrink-0 place-items-center rounded text-faint hover:bg-hover hover:text-fg disabled:opacity-30";
export const mono = "font-mono tabular-nums";

export function Chip({ children, tone = "plain", title }: { children: ReactNode; tone?: "plain" | "warn" | "err" | "accent" | "ok"; title?: string }) {
  const tones = { plain: "border-line text-dim", warn: "border-warn/50 text-warn", err: "border-err/50 text-err", accent: "border-accent/50 text-accent", ok: "border-ok/50 text-ok" };
  return <span title={title} className={`inline-flex shrink-0 items-center gap-1 rounded-sm border px-1.5 py-px text-2xs leading-4 ${tones[tone]}`}>{children}</span>;
}

/** Subject name with its colour dot; colour comes from the active workspace's subjects. */
export function SubjectChip({ name }: { name: string | null | undefined }) {
  const subjects = useSubjects((s) => s.subjects);
  const color = subjectColor(name, subjects);
  if (!name) return null;
  return (
    <span className="inline-flex shrink-0 items-center gap-1 text-2xs text-dim">
      <span className="size-2 rounded-sm" style={{ backgroundColor: color ?? undefined }} aria-hidden="true" />
      {name}
    </span>
  );
}

/** Shown only when more than one workspace is registered, so single-workspace use stays quiet. */
/** Pseudo workspace of the library-wide planner (subjects, schedule, grades); never badged. */
export const SHARED_PLANNER_ID = "shared-planner";

export function WorkspaceBadge({ id }: { id: string }) {
  const recents = useWorkspace((s) => s.recents);
  const available = recents.filter((w) => w.available);
  if (available.length < 2 || id === SHARED_PLANNER_ID) return null;
  const name = recents.find((w) => w.id === id)?.name ?? id;
  return <span className="max-w-[9rem] shrink-0 truncate rounded-sm bg-raised px-1.5 py-px text-2xs text-faint" title={`Workspace: ${name}`}>{name}</span>;
}

export function PaneBar({ children, label }: { children: ReactNode; label: string }) {
  return (
    <div role="toolbar" aria-label={label} className="flex min-h-9 shrink-0 flex-wrap items-center gap-2 border-b border-line px-3 py-1.5">
      {children}
    </div>
  );
}

export function Empty({ title, hint, children }: { title: string; hint?: string; children?: ReactNode }) {
  return (
    <div className="mx-auto flex max-w-[34ch] flex-col items-start gap-1.5 px-4 py-10">
      <p className="text-base font-medium">{title}</p>
      {hint && <p className="text-sm text-dim">{hint}</p>}
      {children}
    </div>
  );
}

export function Loading({ text = "Loading…" }: { text?: string }) {
  return <p className="px-4 py-3 text-sm text-faint">{text}</p>;
}

/** `<option>`s for subject names, under an `<optgroup>` per subject group. */
export function SubjectOptions({ names }: { names: readonly string[] }) {
  const groups = useSubjects((s) => s.groups);
  return (
    <>
      {subjectOptions(names, groups).map((g) =>
        g.label
          ? <optgroup key={g.label} label={g.label}>{g.names.map((n) => <option key={n} value={n}>{n}</option>)}</optgroup>
          : g.names.map((n) => <option key={n} value={n}>{n}</option>),
      )}
    </>
  );
}

/** Small link next to subject pickers: opens the Subjects pane. */
export function ManageSubjectsLink() {
  return (
    <button type="button" className="justify-self-start text-2xs text-accent hover:underline" onClick={() => usePanes.getState().showPlanner("subjects")}>
      Add or group subjects…
    </button>
  );
}

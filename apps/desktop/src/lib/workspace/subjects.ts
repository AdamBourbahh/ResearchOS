import type { Subject } from "../../bindings/Subject";
import type { SubjectGroup } from "../../bindings/SubjectGroup";
import type { WorkspaceSummary } from "../../bindings/WorkspaceSummary";
import { subjectOptions } from "../planner/subjects";

export interface SwitcherItem {
  workspace: WorkspaceSummary;
  /** Subject colour, null for workspaces that belong to no subject. */
  color: string | null;
}

export interface SwitcherSection {
  /** Group label (`University › 2nd year`), "Subjects", "Other workspaces", or null when alone. */
  label: string | null;
  items: SwitcherItem[];
}

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

/** Catalog subject a workspace belongs to, if its link still names a subject. */
export function subjectOf(ws: { subject?: string | null }, subjects: readonly Subject[]): Subject | null {
  const linked = ws.subject;
  return linked ? subjects.find((s) => same(s.name, linked)) ?? null : null;
}

export interface WorkspaceTag {
  /** Subject name, else the workspace name. */
  label: string;
  color: string | null;
}

/** How a result from another workspace is labelled (null when the workspace is unknown). */
export function workspaceTag(id: string | null | undefined, recents: readonly WorkspaceSummary[], subjects: readonly Subject[]): WorkspaceTag | null {
  if (!id) return null;
  const ws = recents.find((w) => w.id === id);
  if (!ws) return null;
  const subject = subjectOf(ws, subjects);
  return { label: subject?.name ?? ws.name, color: subject?.color ?? null };
}

/**
 * Switcher sections: subject workspaces by subject group (catalog order), then every other
 * available workspace in recency order.
 */
export function switcherSections(
  recents: readonly WorkspaceSummary[],
  subjects: readonly Subject[],
  groups: readonly SubjectGroup[],
): SwitcherSection[] {
  const available = recents.filter((w) => w.available);
  const bySubject = new Map<string, SwitcherItem>();
  const others: SwitcherItem[] = [];
  for (const workspace of available) {
    const subject = subjectOf(workspace, subjects);
    const key = subject?.name.toLowerCase();
    if (subject && key && !bySubject.has(key)) bySubject.set(key, { workspace, color: subject.color });
    else others.push({ workspace, color: null });
  }
  const names = subjects.map((s) => s.name).filter((n) => bySubject.has(n.toLowerCase()));
  const sections: SwitcherSection[] = subjectOptions(names, groups).map((option) => ({
    label: option.label ?? "Subjects",
    items: option.names.map((n) => bySubject.get(n.toLowerCase())!),
  }));
  if (others.length) sections.push({ label: sections.length ? "Other workspaces" : null, items: others });
  return sections;
}

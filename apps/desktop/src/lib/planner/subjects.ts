import type { Subject } from "../../bindings/Subject";
import type { SubjectGroup } from "../../bindings/SubjectGroup";

/** Stored subject colours (`#rrggbb`): eight hues tuned to read on both graphite and paper. */
export const SUBJECT_COLORS = ["#9a8cff", "#5db5e8", "#61c79b", "#e3aa5e", "#e883b8", "#f0706d", "#4fc9c0", "#b8c35a"] as const;

const hash = (s: string) => [...s].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);

/** Subject colour; subjects of other workspaces fall back to a stable colour derived from the name. */
export function subjectColor(name: string | null | undefined, subjects: readonly Subject[]): string | null {
  if (!name) return null;
  return subjects.find((s) => s.name === name)?.color ?? SUBJECT_COLORS[hash(name) % SUBJECT_COLORS.length] ?? null;
}

/** First palette colour not yet used by `subjects`. */
export function nextColor(subjects: readonly Subject[]): string {
  return SUBJECT_COLORS.find((c) => !subjects.some((s) => s.color === c)) ?? SUBJECT_COLORS[subjects.length % SUBJECT_COLORS.length]!;
}

/** Group path of a subject, or null when it is in no group. */
export function groupOf(name: string, groups: readonly SubjectGroup[]): string | null {
  const lower = name.toLowerCase();
  return groups.find((g) => g.subjects.some((s) => s.toLowerCase() === lower))?.path ?? null;
}

/** `University/2nd year` -> `University › 2nd year`. */
export const groupLabel = (path: string): string => path.split("/").join(" › ");

/**
 * Subject names for a picker, by group (groups in path order, then the ungrouped ones).
 * Names that are not subjects (e.g. a task's old subject) go to the ungrouped list.
 */
export function subjectOptions(names: readonly string[], groups: readonly SubjectGroup[]): { label: string | null; names: string[] }[] {
  const out: { label: string | null; names: string[] }[] = [];
  const placed = new Set<string>();
  for (const g of groups) {
    const members = names.filter((n) => g.subjects.some((s) => s.toLowerCase() === n.toLowerCase()));
    members.forEach((n) => placed.add(n));
    if (members.length) out.push({ label: groupLabel(g.path), names: members });
  }
  const rest = names.filter((n) => !placed.has(n));
  if (rest.length) out.push({ label: out.length ? "No group" : null, names: rest });
  return out;
}

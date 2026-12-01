import type { Subject } from "../../bindings/Subject";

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

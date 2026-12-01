import type { NeededGrade } from "../../bindings/NeededGrade";
import type { NeededStatus } from "../../bindings/NeededStatus";

/** Two decimals, `–` for a missing value. Grades are on a 0..10 scale. */
export const fmtGrade = (n: number | null | undefined): string => (n === null || n === undefined || !Number.isFinite(n) ? "–" : n.toFixed(2));
export const fmtPct = (n: number): string => `${Number.isInteger(n) ? n : n.toFixed(1)}%`;
export const fmtTarget = (n: number): string => (Number.isInteger(n) ? String(n) : n.toFixed(1));

export const STATUS_LABEL: Record<NeededStatus, string> = {
  passed: "Already passed", achievable: "Achievable", impossible: "Out of reach", complete: "Complete",
};
export const STATUS_TONE: Record<NeededStatus, string> = {
  passed: "text-ok border-ok/50", achievable: "text-accent border-accent/50", impossible: "text-err border-err/50", complete: "text-dim border-line-strong",
};

/** One-line explanation shown next to a target. */
export function neededText(n: NeededGrade): string {
  switch (n.status) {
    case "passed": return "Secured with the grades so far";
    case "achievable": return n.needed === null ? "Achievable" : `Average ${fmtGrade(n.needed)} on the remaining weight`;
    case "impossible": return "Not reachable with the remaining weight";
    case "complete": return "All weight graded";
  }
}

export const DEFAULT_TARGETS = [5, 7, 9] as const;

/** Parse the custom-target field; null when empty or outside 0..10. */
export function parseTarget(text: string): number | null {
  const n = Number(text.replace(",", "."));
  return text.trim() !== "" && Number.isFinite(n) && n >= 0 && n <= 10 ? n : null;
}

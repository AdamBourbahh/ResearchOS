/** Line diff (LCS) and a two-way merge with conflict markers, for agent edits to open notes. */

export type DiffLine = { op: "same" | "add" | "del"; text: string };

/** Lines above this product fall back to a whole-file replace (keeps the table small). */
const MAX_CELLS = 4_000_000;

export function diffLines(before: string, after: string): DiffLine[] {
  const a = before.split("\n");
  const b = after.split("\n");
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA--;
    endB--;
  }
  const head: DiffLine[] = a.slice(0, start).map((text) => ({ op: "same", text }));
  const tail: DiffLine[] = a.slice(endA).map((text) => ({ op: "same", text }));
  const midA = a.slice(start, endA);
  const midB = b.slice(start, endB);
  if (midA.length * midB.length > MAX_CELLS) {
    return [...head, ...midA.map((text): DiffLine => ({ op: "del", text })), ...midB.map((text): DiffLine => ({ op: "add", text })), ...tail];
  }
  const n = midA.length;
  const m = midB.length;
  const lcs = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1));
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      lcs[i]![j] = midA[i] === midB[j] ? lcs[i + 1]![j + 1]! + 1 : Math.max(lcs[i + 1]![j]!, lcs[i]![j + 1]!);
    }
  }
  const mid: DiffLine[] = [];
  let i = 0;
  let j = 0;
  while (i < n && j < m) {
    if (midA[i] === midB[j]) {
      mid.push({ op: "same", text: midA[i]! });
      i++;
      j++;
    } else if (lcs[i + 1]![j]! >= lcs[i]![j + 1]!) {
      mid.push({ op: "del", text: midA[i++]! });
    } else {
      mid.push({ op: "add", text: midB[j++]! });
    }
  }
  while (i < n) mid.push({ op: "del", text: midA[i++]! });
  while (j < m) mid.push({ op: "add", text: midB[j++]! });
  return [...head, ...mid, ...tail];
}

/** Both versions in one text: unchanged lines once, each differing run as a marked conflict. */
export function mergeWithMarkers(mine: string, theirs: string, theirLabel = "agent"): string {
  const out: string[] = [];
  let ours: string[] = [];
  let other: string[] = [];
  const flush = () => {
    if (!ours.length && !other.length) return;
    out.push("<<<<<<< mine", ...ours, "=======", ...other, `>>>>>>> ${theirLabel}`);
    ours = [];
    other = [];
  };
  for (const line of diffLines(mine, theirs)) {
    if (line.op === "same") {
      flush();
      out.push(line.text);
    } else if (line.op === "del") ours.push(line.text);
    else other.push(line.text);
  }
  flush();
  return out.join("\n");
}

export const changedLines = (lines: readonly DiffLine[]): number => lines.filter((l) => l.op !== "same").length;

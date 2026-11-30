export interface Range { from: number; to: number }

/**
 * Character ranges that are Markdown code (fenced blocks and inline spans). `$` and `[[` inside
 * them are literal. Ranges are sorted, non-overlapping, half-open.
 */
export function codeRanges(text: string): Range[] {
  const out: Range[] = [];
  let i = 0;
  let fence: { ch: string; len: number; from: number } | null = null;
  while (i <= text.length) {
    let end = text.indexOf("\n", i);
    if (end === -1) end = text.length;
    const line = text.slice(i, end);
    const m = /^ {0,3}(`{3,}|~{3,})/.exec(line);
    if (fence) {
      const close = m?.[1];
      if (close && close[0] === fence.ch && close.length >= fence.len && line.slice(m[0].length).trim() === "") {
        out.push({ from: fence.from, to: end });
        fence = null;
      }
    } else if (m?.[1]) {
      fence = { ch: m[1][0]!, len: m[1].length, from: i };
    } else {
      inlineCode(line, i, out);
    }
    if (end >= text.length) break;
    i = end + 1;
  }
  if (fence) out.push({ from: fence.from, to: text.length });
  return out;
}

function inlineCode(line: string, base: number, out: Range[]): void {
  let i = 0;
  while (i < line.length) {
    const c = line[i];
    if (c === "\\") {
      i += 2;
      continue;
    }
    if (c !== "`") {
      i++;
      continue;
    }
    let n = 0;
    while (line[i + n] === "`") n++;
    const close = findRun(line, "`", n, i + n);
    if (close === -1) {
      i += n;
      continue;
    }
    out.push({ from: base + i, to: base + close + n });
    i = close + n;
  }
}

function findRun(s: string, ch: string, len: number, from: number): number {
  let i = from;
  while (i < s.length) {
    if (s[i] !== ch) {
      i++;
      continue;
    }
    let n = 0;
    while (s[i + n] === ch) n++;
    if (n === len) return i;
    i += n;
  }
  return -1;
}

/** Index into sorted `ranges` helper: the range covering `pos`, if any. */
export function rangeAt(ranges: readonly Range[], pos: number): Range | undefined {
  let lo = 0;
  let hi = ranges.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const r = ranges[mid]!;
    if (pos < r.from) hi = mid - 1;
    else if (pos >= r.to) lo = mid + 1;
    else return r;
  }
  return undefined;
}

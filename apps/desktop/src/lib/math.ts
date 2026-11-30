import { codeRanges, rangeAt } from "./codeRanges";

export interface MathRange {
  from: number;
  to: number;
  /** `$$..$$` (true) or `$..$` (false). */
  display: boolean;
  /** TeX source without the delimiters. */
  body: string;
}

const isSpace = (c: string | undefined) => c === undefined || /\s/.test(c);

/**
 * Find `$..$` and `$$..$$` math. Escaped `\$` and anything inside Markdown code is ignored.
 * Inline math follows the usual pandoc rules so prices stay text: the opener is not followed by
 * whitespace, the closer is not preceded by whitespace nor followed by a digit, and it stays on one line.
 */
export function findMathRanges(text: string): MathRange[] {
  if (!text.includes("$")) return [];
  const code = codeRanges(text);
  const out: MathRange[] = [];
  let i = 0;
  while (i < text.length) {
    const c = text[i];
    if (c === "\\") {
      i += 2;
      continue;
    }
    if (c !== "$") {
      const cr = c === "`" || c === "~" ? rangeAt(code, i) : undefined;
      i = cr ? cr.to : i + 1;
      continue;
    }
    const inCode = rangeAt(code, i);
    if (inCode) {
      i = inCode.to;
      continue;
    }
    if (text[i + 1] === "$") {
      const close = findClose(text, i + 2, "$$", false, code);
      const body = close === -1 ? "" : text.slice(i + 2, close);
      if (close !== -1 && body.trim() !== "") {
        out.push({ from: i, to: close + 2, display: true, body });
        i = close + 2;
      } else {
        i += 2;
      }
      continue;
    }
    if (isSpace(text[i + 1])) {
      i++;
      continue;
    }
    const close = findClose(text, i + 1, "$", true, code);
    if (close !== -1 && !isSpace(text[close - 1]) && !/\d/.test(text[close + 1] ?? "")) {
      out.push({ from: i, to: close + 1, display: false, body: text.slice(i + 1, close) });
      i = close + 1;
    } else {
      i++;
    }
  }
  return out;
}

function findClose(text: string, from: number, delim: string, sameLine: boolean, code: ReturnType<typeof codeRanges>): number {
  let i = from;
  while (i < text.length) {
    const c = text[i];
    if (c === "\\") {
      i += 2;
      continue;
    }
    if (sameLine && c === "\n") return -1;
    if (c === "`") {
      const cr = rangeAt(code, i);
      if (cr) {
        i = cr.to;
        continue;
      }
    }
    if (text.startsWith(delim, i)) return i;
    i++;
  }
  return -1;
}

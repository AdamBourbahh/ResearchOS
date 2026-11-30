/**
 * Small, safe Markdown subset for chat bubbles. Produces a plain tree (no HTML strings) so React
 * escapes everything. Supports fenced code, headings, lists, quotes, paragraphs and inline
 * code / bold / italic / links / $math$ (math is located with the shared math scanner).
 */
import { findMathRanges } from "./math";

export type Inline =
  | { t: "text"; v: string }
  | { t: "code"; v: string }
  | { t: "strong"; c: Inline[] }
  | { t: "em"; c: Inline[] }
  | { t: "link"; href: string; c: Inline[] }
  | { t: "math"; v: string; display: boolean };

export type Block =
  | { t: "p"; c: Inline[] }
  | { t: "h"; level: number; c: Inline[] }
  | { t: "code"; lang: string; v: string; open: boolean }
  | { t: "ul"; items: Inline[][] }
  | { t: "ol"; items: Inline[][] }
  | { t: "quote"; c: Inline[] }
  | { t: "math"; v: string };

const SAFE_URL = /^(https?:|mailto:)/i;

export function parseInline(src: string): Inline[] {
  const math = findMathRanges(src);
  const out: Inline[] = [];
  let at = 0;
  for (const m of math) {
    if (m.from > at) out.push(...parseEmphasis(src.slice(at, m.from)));
    out.push({ t: "math", v: m.body, display: m.display });
    at = m.to;
  }
  if (at < src.length) out.push(...parseEmphasis(src.slice(at)));
  return out;
}

const TOKEN = /`([^`\n]+)`|\*\*([^*\n]+)\*\*|(?<![\w*])\*([^*\n]+)\*(?![\w*])|\[([^\]\n]+)\]\(([^)\s]+)\)/g;

function parseEmphasis(src: string): Inline[] {
  const out: Inline[] = [];
  let at = 0;
  for (const m of src.matchAll(TOKEN)) {
    const i = m.index ?? 0;
    if (i > at) out.push({ t: "text", v: src.slice(at, i) });
    if (m[1] !== undefined) out.push({ t: "code", v: m[1] });
    else if (m[2] !== undefined) out.push({ t: "strong", c: parseEmphasis(m[2]) });
    else if (m[3] !== undefined) out.push({ t: "em", c: parseEmphasis(m[3]) });
    else if (m[4] !== undefined && m[5] !== undefined) {
      if (SAFE_URL.test(m[5])) out.push({ t: "link", href: m[5], c: parseEmphasis(m[4]) });
      else out.push({ t: "text", v: m[0] });
    }
    at = i + m[0].length;
  }
  if (at < src.length) out.push({ t: "text", v: src.slice(at) });
  return out;
}

export function parseBlocks(src: string): Block[] {
  const lines = src.replace(/\r\n?/g, "\n").split("\n");
  const blocks: Block[] = [];
  let para: string[] = [];
  const flush = () => {
    if (para.length) blocks.push({ t: "p", c: parseInline(para.join("\n")) });
    para = [];
  };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i] ?? "";
    const fence = /^\s*(`{3,}|~{3,})\s*([\w+-]*)\s*$/.exec(line);
    if (fence) {
      flush();
      const body: string[] = [];
      let closed = false;
      for (i++; i < lines.length; i++) {
        const l = lines[i] ?? "";
        if (l.trim().startsWith(fence[1] ?? "```") && /^\s*(`{3,}|~{3,})\s*$/.test(l)) {
          closed = true;
          break;
        }
        body.push(l);
      }
      blocks.push({ t: "code", lang: fence[2] ?? "", v: body.join("\n"), open: !closed });
      continue;
    }
    if (/^\s*\$\$\s*$/.test(line)) {
      flush();
      const body: string[] = [];
      for (i++; i < lines.length && !/^\s*\$\$\s*$/.test(lines[i] ?? ""); i++) body.push(lines[i] ?? "");
      blocks.push({ t: "math", v: body.join("\n") });
      continue;
    }
    const h = /^(#{1,4})\s+(.*)$/.exec(line);
    if (h) {
      flush();
      blocks.push({ t: "h", level: h[1]?.length ?? 1, c: parseInline(h[2] ?? "") });
      continue;
    }
    const li = /^\s*([-*+]|\d+[.)])\s+(.*)$/.exec(line);
    if (li) {
      flush();
      const ordered = /\d/.test(li[1] ?? "");
      const items: Inline[][] = [parseInline(li[2] ?? "")];
      while (i + 1 < lines.length) {
        const next = /^\s*([-*+]|\d+[.)])\s+(.*)$/.exec(lines[i + 1] ?? "");
        if (!next || /\d/.test(next[1] ?? "") !== ordered) break;
        items.push(parseInline(next[2] ?? ""));
        i++;
      }
      blocks.push(ordered ? { t: "ol", items } : { t: "ul", items });
      continue;
    }
    if (/^\s*>\s?/.test(line)) {
      flush();
      const q: string[] = [line.replace(/^\s*>\s?/, "")];
      while (i + 1 < lines.length && /^\s*>/.test(lines[i + 1] ?? "")) q.push((lines[++i] ?? "").replace(/^\s*>\s?/, ""));
      blocks.push({ t: "quote", c: parseInline(q.join("\n")) });
      continue;
    }
    if (line.trim() === "") flush();
    else para.push(line);
  }
  flush();
  return blocks;
}

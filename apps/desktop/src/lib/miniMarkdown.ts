/**
 * Small, safe Markdown subset for chat bubbles, notes' reading view, notebooks and `.md`
 * previews. Produces a plain tree (no HTML strings) so React escapes everything. Supports fenced
 * code, headings, lists (with task boxes), tables, rules, quotes, paragraphs and inline code /
 * bold / italic / strike / links / images / [[wikilinks]] / $math$ (math is located with the
 * shared math scanner). Raw HTML is shown as text.
 */
import { findMathRanges } from "./math";

export type Inline =
  | { t: "text"; v: string }
  | { t: "code"; v: string }
  | { t: "strong"; c: Inline[] }
  | { t: "em"; c: Inline[] }
  | { t: "del"; c: Inline[] }
  | { t: "link"; href: string; c: Inline[] }
  | { t: "image"; src: string; alt: string }
  | { t: "wikilink"; target: string; label: string }
  | { t: "math"; v: string; display: boolean };

export type Block =
  | { t: "p"; c: Inline[] }
  | { t: "h"; level: number; c: Inline[] }
  | { t: "code"; lang: string; v: string; open: boolean }
  | { t: "ul"; items: Inline[][]; checks?: (boolean | null)[] }
  | { t: "ol"; items: Inline[][] }
  | { t: "table"; head: Inline[][]; rows: Inline[][][]; align: ("left" | "center" | "right" | null)[] }
  | { t: "hr" }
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

const TOKEN = /`([^`\n]+)`|!\[([^\]\n]*)\]\(<?([^)>\n]+?)>?(?:\s+"[^"]*")?\)|!?\[\[([^\]\n]+)\]\]|\*\*([^*\n]+)\*\*|__([^_\n]+)__|(?<![\w*])\*([^*\n]+)\*(?![\w*])|(?<![\w_])_([^_\n]+)_(?![\w_])|~~([^~\n]+)~~|\[([^\]\n]+)\]\(([^)\s]+)\)/g;

function parseEmphasis(src: string): Inline[] {
  const out: Inline[] = [];
  let at = 0;
  for (const m of src.matchAll(TOKEN)) {
    const i = m.index ?? 0;
    if (i > at) out.push({ t: "text", v: src.slice(at, i) });
    if (m[1] !== undefined) out.push({ t: "code", v: m[1] });
    else if (m[3] !== undefined) out.push({ t: "image", alt: m[2] ?? "", src: m[3] });
    else if (m[4] !== undefined) {
      const [target = "", label] = m[4].split("|");
      out.push({ t: "wikilink", target: target.trim(), label: (label ?? target).trim() });
    } else if (m[5] !== undefined || m[6] !== undefined) out.push({ t: "strong", c: parseEmphasis(m[5] ?? m[6] ?? "") });
    else if (m[7] !== undefined || m[8] !== undefined) out.push({ t: "em", c: parseEmphasis(m[7] ?? m[8] ?? "") });
    else if (m[9] !== undefined) out.push({ t: "del", c: parseEmphasis(m[9]) });
    else if (m[10] !== undefined && m[11] !== undefined) {
      if (SAFE_URL.test(m[11])) out.push({ t: "link", href: m[11], c: parseEmphasis(m[10]) });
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
    if (/^\s{0,3}([-*_])(\s*\1){2,}\s*$/.test(line)) {
      flush();
      blocks.push({ t: "hr" });
      continue;
    }
    const table = tableAt(lines, i);
    if (table) {
      flush();
      blocks.push(table.block);
      i = table.end;
      continue;
    }
    const h = /^(#{1,6})\s+(.*)$/.exec(line);
    if (h) {
      flush();
      blocks.push({ t: "h", level: h[1]?.length ?? 1, c: parseInline(h[2] ?? "") });
      continue;
    }
    const li = /^\s*([-*+]|\d+[.)])\s+(.*)$/.exec(line);
    if (li) {
      flush();
      const ordered = /\d/.test(li[1] ?? "");
      const raws: string[] = [li[2] ?? ""];
      while (i + 1 < lines.length) {
        const next = /^\s*([-*+]|\d+[.)])\s+(.*)$/.exec(lines[i + 1] ?? "");
        if (!next || /\d/.test(next[1] ?? "") !== ordered) break;
        raws.push(next[2] ?? "");
        i++;
      }
      if (ordered) blocks.push({ t: "ol", items: raws.map(parseInline) });
      else {
        const checks = raws.map((r) => { const box = /^\[([ xX])\]\s/.exec(r); return box ? box[1] !== " " : null; });
        const items = raws.map((r, k) => parseInline(checks[k] === null ? r : r.slice(4)));
        blocks.push(checks.some((c) => c !== null) ? { t: "ul", items, checks } : { t: "ul", items });
      }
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

const cells = (row: string): string[] => {
  const trimmed = row.trim().replace(/^\|/, "").replace(/\|$/, "");
  return trimmed.split(/(?<!\\)\|/).map((c) => c.trim().replace(/\\\|/g, "|"));
};

/** A GFM table starting at `lines[i]` (header row, `|---|:--:|` row, body rows). */
function tableAt(lines: string[], i: number): { block: Block; end: number } | null {
  const header = lines[i] ?? "";
  const sep = lines[i + 1] ?? "";
  if (!header.includes("|") || !/^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$/.test(sep)) return null;
  const head = cells(header);
  const align = cells(sep).map((c) => (c.startsWith(":") && c.endsWith(":") ? "center" : c.endsWith(":") ? "right" : c.startsWith(":") ? "left" : null));
  if (align.length !== head.length) return null;
  const rows: Inline[][][] = [];
  let end = i + 1;
  while (end + 1 < lines.length && (lines[end + 1] ?? "").includes("|") && (lines[end + 1] ?? "").trim() !== "") {
    end++;
    const row = cells(lines[end] ?? "");
    rows.push(head.map((_, k) => parseInline(row[k] ?? "")));
  }
  return { block: { t: "table", head: head.map(parseInline), rows, align }, end };
}

import { codeRanges, rangeAt } from "./codeRanges";

export type LinkKind = "wikilink" | "transclusion" | "citation";

export interface LinkToken {
  kind: LinkKind;
  /** Whole token including brackets (and the `!` of a transclusion). */
  from: number;
  to: number;
  /** Text between the brackets, verbatim (`Note#H|alias`, `@key`, `chart:run-12`). */
  inner: string;
  /** Resolution target: inner for wikilinks/transclusions, first cite key (no `@`) for citations. */
  target: string;
}

const TOKEN = /(!?)\[\[([^[\]\n]+?)\]\]|\[@([^[\]\n]+)\]/g;

/** Embed targets whose live view lands in later phases. */
export const EMBED_PREFIXES = ["chart:", "sota:", "hypothesis:"] as const;
export type EmbedType = "chart" | "sota" | "hypothesis";

export function embedTypeOf(target: string): EmbedType | null {
  const t = target.trim().toLowerCase();
  const p = EMBED_PREFIXES.find((x) => t.startsWith(x));
  return p ? (p.slice(0, -1) as EmbedType) : null;
}

/** All wikilinks, transclusions and citations outside Markdown code. */
export function scanLinks(text: string): LinkToken[] {
  if (!text.includes("[")) return [];
  const code = codeRanges(text);
  const out: LinkToken[] = [];
  for (const m of text.matchAll(TOKEN)) {
    const from = m.index;
    if (rangeAt(code, from)) continue;
    const to = from + m[0].length;
    if (m[2] !== undefined) {
      out.push({ kind: m[1] ? "transclusion" : "wikilink", from, to, inner: m[2], target: m[2] });
    } else {
      const inner = "@" + (m[3] ?? "");
      const key = /^@?([\w:.+\-]+)/.exec(inner)?.[1] ?? "";
      out.push({ kind: "citation", from, to, inner, target: key });
    }
  }
  return out;
}

/** Token under (or touching) `pos`, scanning the whole text. */
export function findLinkAt(text: string, pos: number): LinkToken | null {
  return linkAt(scanLinks(text), pos);
}

export function linkAt(tokens: readonly LinkToken[], pos: number): LinkToken | null {
  return tokens.find((t) => pos >= t.from && pos <= t.to) ?? null;
}

/** Strip `#heading` and `|alias` from a wikilink target. */
export function splitTarget(target: string): { page: string; heading: string | null; alias: string | null } {
  const bar = target.indexOf("|");
  const alias = bar === -1 ? null : target.slice(bar + 1);
  const rest = bar === -1 ? target : target.slice(0, bar).trimEnd().replace(/\\+$/, "");
  const hash = rest.indexOf("#");
  return { page: (hash === -1 ? rest : rest.slice(0, hash)).trim(), heading: hash === -1 ? null : rest.slice(hash + 1).trim(), alias };
}

export interface LinkTrigger {
  /** `note` after `[[` / `![[`, `paper` after `[@`. */
  kind: "note" | "paper";
  transclusion: boolean;
  prefix: string;
  /** Offset in the text before the cursor where the prefix starts. */
  prefixStart: number;
}

/** What to complete, given the text of the line before the cursor. */
export function detectTrigger(before: string): LinkTrigger | null {
  const w = /(!?)\[\[([^[\]|#\n]*)$/.exec(before);
  if (w) {
    const prefix = w[2] ?? "";
    return { kind: "note", transclusion: w[1] === "!", prefix, prefixStart: before.length - prefix.length };
  }
  const c = /\[@([^[\]\s;,]*)$/.exec(before);
  if (c) {
    const prefix = c[1] ?? "";
    return { kind: "paper", transclusion: false, prefix, prefixStart: before.length - prefix.length };
  }
  return null;
}

/** Text to insert for an accepted completion; reuses closing brackets the user already has. */
export function completionEdit(insert: string, kind: "note" | "paper", textAfter: string): { text: string; consume: number } {
  const close = kind === "note" ? "]]" : "]";
  if (textAfter.startsWith(close)) return { text: insert + close, consume: close.length };
  return { text: insert + close, consume: 0 };
}

/**
 * Pieces of `context` with the link tokens that point at the note highlighted. Falls back to every
 * wikilink/transclusion/citation of the right kind when none matches by name.
 */
export function linkSegments(context: string, names: readonly string[], kind: "wikilink" | "cite" | "transclude"): { text: string; hit: boolean }[] {
  const want: LinkKind = kind === "cite" ? "citation" : kind === "transclude" ? "transclusion" : "wikilink";
  const toks = scanLinks(context).filter((t) => t.kind === want);
  const lower = names.map((n) => n.toLowerCase());
  const named = toks.filter((t) => {
    const page = splitTarget(t.target).page.toLowerCase();
    // `[[Subject:Note]]` links into another workspace name the note after the colon.
    const unqualified = page.slice(page.indexOf(":") + 1).trim();
    return lower.includes(page) || lower.includes(unqualified) || lower.includes(t.target.toLowerCase());
  });
  return segments(context, (named.length ? named : toks).map((t) => ({ from: t.from, to: t.to })));
}

/** Case-insensitive occurrences of `needle`, highlighted. */
export function mentionSegments(context: string, needle: string): { text: string; hit: boolean }[] {
  if (!needle) return [{ text: context, hit: false }];
  const hay = context.toLowerCase();
  const n = needle.toLowerCase();
  const spans: { from: number; to: number }[] = [];
  for (let i = hay.indexOf(n); i !== -1; i = hay.indexOf(n, i + n.length)) spans.push({ from: i, to: i + n.length });
  return segments(context, spans);
}

function segments(text: string, spans: readonly { from: number; to: number }[]): { text: string; hit: boolean }[] {
  const out: { text: string; hit: boolean }[] = [];
  let at = 0;
  for (const s of spans) {
    if (s.from > at) out.push({ text: text.slice(at, s.from), hit: false });
    out.push({ text: text.slice(s.from, s.to), hit: true });
    at = s.to;
  }
  if (at < text.length) out.push({ text: text.slice(at), hit: false });
  return out.length ? out : [{ text, hit: false }];
}

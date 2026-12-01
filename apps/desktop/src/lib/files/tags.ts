/** `#Math`, ` math ` -> `math`; empty and duplicate tags are dropped, order is kept. */
export function normalizeTags(tags: readonly string[]): string[] {
  const out: string[] = [];
  for (const raw of tags) {
    const tag = raw.trim().replace(/^#+/, "").trim().toLowerCase();
    if (tag && !out.includes(tag)) out.push(tag);
  }
  return out;
}

/** Autocomplete from Rust-provided tag counts: prefix matches first, then substring, most used first. */
export function suggestTags<T extends { tag: string; count: number }>(all: readonly T[], typed: string, taken: readonly string[], limit = 6): T[] {
  const q = typed.trim().replace(/^#+/, "").toLowerCase();
  const free = all.filter((t) => !taken.includes(t.tag));
  const pick = (f: (t: T) => boolean) => free.filter(f).sort((a, b) => b.count - a.count);
  const starts = pick((t) => t.tag.startsWith(q));
  const has = pick((t) => !t.tag.startsWith(q) && t.tag.includes(q));
  return [...starts, ...has].slice(0, limit);
}

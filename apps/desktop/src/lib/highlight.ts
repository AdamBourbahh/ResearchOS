export interface Segment { text: string; hit: boolean }

/** Split `title` into runs by matched char indices (Rust `chars()` indices = Unicode code points). */
export function highlightSegments(title: string, matches: readonly number[]): Segment[] {
  const chars = Array.from(title);
  const set = new Set(matches);
  const out: Segment[] = [];
  chars.forEach((ch, i) => {
    const hit = set.has(i);
    const last = out[out.length - 1];
    if (last && last.hit === hit) last.text += ch;
    else out.push({ text: ch, hit });
  });
  return out;
}
import { splitTarget } from "./links";

export const MAX_EMBED_LINES = 30;

/** Remove a leading YAML frontmatter block. */
export function stripFrontmatter(text: string): string {
  const m = /^---\r?\n[\s\S]*?\r?\n---[ \t]*(?:\r?\n|$)/.exec(text);
  return m ? text.slice(m[0].length) : text;
}

/** Lines of the section that starts at `# heading` (case-insensitive) up to the next heading of equal/higher level. */
export function extractSection(text: string, heading: string): string | null {
  const lines = text.split("\n");
  const want = heading.trim().toLowerCase();
  let start = -1;
  let level = 0;
  for (let i = 0; i < lines.length; i++) {
    const m = /^(#{1,6})\s+(.*?)\s*#*\s*$/.exec(lines[i]!);
    if (!m) continue;
    if (start === -1) {
      if (m[2]!.toLowerCase() === want) {
        start = i;
        level = m[1]!.length;
      }
    } else if (m[1]!.length <= level) {
      return lines.slice(start, i).join("\n");
    }
  }
  return start === -1 ? null : lines.slice(start).join("\n");
}

export interface EmbedPreview { lines: string[]; truncated: boolean }

/** First MAX_EMBED_LINES lines of what a transclusion `target` points at. */
export function previewOf(noteText: string, target: string): EmbedPreview {
  const { heading } = splitTarget(target);
  let body = stripFrontmatter(noteText).replace(/\r\n/g, "\n");
  if (heading) body = extractSection(body, heading) ?? body;
  const all = body.replace(/^\n+/, "").replace(/\s+$/, "").split("\n");
  return { lines: all.slice(0, MAX_EMBED_LINES), truncated: all.length > MAX_EMBED_LINES };
}

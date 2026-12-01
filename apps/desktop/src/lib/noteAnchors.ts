import { codeRanges, rangeAt } from "./codeRanges";
import { frontmatterEnd } from "./frontmatter";

/** An explicit ID at the end of a Markdown paragraph, or on its own line. */
export const paragraphAnchor = /(?:^|[ \t])\^([\w-]+)[ \t]*$/;

const headingText = (text: string) => text.trim().replace(/\s+#+$/, "").trim().toLowerCase();

export function findNoteSection(text: string, section: string): number | undefined {
  const bodyStart = frontmatterEnd(text) ?? 0;
  const body = text.slice(bodyStart);
  const code = codeRanges(body);
  const lines = body.split("\n");
  const wanted = headingText(section);
  const paragraph = section.startsWith("^");
  let number = text.slice(0, bodyStart).split("\n").length;
  let offset = 0;

  for (const [index, raw] of lines.entries()) {
    const line = raw.trimEnd();
    if (paragraph) {
      const marker = paragraphAnchor.exec(line);
      if (marker && marker[1] === section.slice(1) && !rangeAt(code, offset + marker.index)) {
        return line.trimStart().startsWith("^") && lines[index - 1]?.trim() ? number - 1 : number;
      }
    } else if (!rangeAt(code, offset)) {
      const atx = /^ {0,3}#{1,6}(?:[ \t]+|$)(.*)$/.exec(line);
      const setext = line.trim() && /^ {0,3}(?:=+|-+)[ \t\r]*$/.test(lines[index + 1] ?? "") && !/^\s*[-#>]/.test(line);
      const label = atx?.[1] ?? (setext ? line : undefined);
      if (label !== undefined && headingText(label) === wanted) return number;
    }
    offset += raw.length + 1;
    number++;
  }
  return undefined;
}

export function makeNoteLink(destination: string, label: string): string | null {
  const raw = destination.trim();
  const inner = raw.startsWith("[[") && raw.endsWith("]]") ? raw.slice(2, -2).trim() : raw;
  if (!inner || /[[\]\n\r]/.test(inner) || /[[\]|\n\r]/.test(label)) return null;
  const bar = inner.indexOf("|");
  const target = (bar === -1 ? inner : inner.slice(0, bar)).trim();
  const alias = label.trim() || (bar === -1 ? "" : inner.slice(bar + 1).trim());
  if (!target || target === "#" || target === "#^" || alias.includes("|")) return null;
  return `[[${target}${alias ? `|${alias}` : ""}]]`;
}

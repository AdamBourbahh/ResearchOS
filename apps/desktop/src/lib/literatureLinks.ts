import type { EntityRef } from "../bindings/EntityRef";
import { splitTarget } from "./links";

const CITE_KEY = "[A-Za-z0-9_.:+-]{1,128}";
const PAPER = new RegExp(
  `^@(${CITE_KEY})(?:#p([1-9][0-9]*)[.]([A-Za-z0-9_-]{1,128}))?$`,
);

export function literatureTarget(target: string): EntityRef | null {
  const raw = target.split("|", 1)[0]!.trim();
  const paper = PAPER.exec(raw);
  if (paper?.[1]) {
    if (!paper[2] || !paper[3]) return { type: "paper", key: paper[1] };
    const page = Number(paper[2]);
    return page <= 0xffff_ffff
      ? { type: "highlight", key: paper[1], page, highlight: paper[3] }
      : null;
  }
  if (!raw.toLowerCase().startsWith("sota:")) return null;
  const { page, heading } = splitTarget(raw.slice(5));
  if (!/^[A-Za-z0-9][A-Za-z0-9_-]{0,79}$/.test(page)) return null;
  if (!heading) return { type: "sota", matrix: page };
  const split = heading.lastIndexOf(".");
  if (split <= 0 || split === heading.length - 1) return null;
  const row = heading.slice(0, split);
  if (!new RegExp(`^${CITE_KEY}$`).test(row)) return null;
  return {
    type: "sotaCell",
    matrix: page,
    row,
    column: heading.slice(split + 1),
  };
}

export function highlightLink(key: string, page: number, id: string) {
  return `[[@${key}#p${page}.${id}]]`;
}

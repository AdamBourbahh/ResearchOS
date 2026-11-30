const isFence = (line: string): boolean => /^---[ \t]*$/.test(line);
const isEnd = (line: string): boolean => /^(---|\.\.\.)[ \t]*$/.test(line);

/**
 * End offset (exclusive, end of the closing line) of a YAML frontmatter block, or null.
 * The block must start on line 1 with `---` and be closed by `---` or `...`.
 */
export function frontmatterEnd(text: string): number | null {
  const nl = text.indexOf("\n");
  if (!isFence(nl === -1 ? text : text.slice(0, nl).replace(/\r$/, "")) || nl === -1) return null;
  let at = nl + 1;
  while (at <= text.length) {
    let end = text.indexOf("\n", at);
    if (end === -1) end = text.length;
    if (isEnd(text.slice(at, end).replace(/\r$/, ""))) return text[end - 1] === "\r" ? end - 1 : end;
    if (end >= text.length) return null;
    at = end + 1;
  }
  return null;
}


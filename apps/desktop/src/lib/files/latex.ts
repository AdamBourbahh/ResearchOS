/**
 * Approximate LaTeX -> Markdown for previewing `.tex` files with the shared Markdown renderer
 * (KaTeX for math). Covers the structure of typical papers and notes: title block, sectioning,
 * emphasis, lists, citations/refs, and inline/display math environments. Anything else keeps
 * its text content; it is a reading view, not a TeX engine.
 */

const DISPLAY_ENVS = ["equation", "equation*", "align", "align*", "gather", "gather*", "multline", "multline*", "eqnarray", "eqnarray*", "displaymath"];
const ALIGNED = new Set(["align", "align*", "eqnarray", "eqnarray*"]);
const GATHERED = new Set(["gather", "gather*", "multline", "multline*"]);
const HEADINGS: Record<string, string> = { part: "#", chapter: "#", section: "##", subsection: "###", subsubsection: "####" };

/** Index of the `}` closing the group whose `{` is at `open`, or -1. */
function closeBrace(src: string, open: number): number {
  let depth = 0;
  for (let i = open; i < src.length; i++) {
    const c = src[i];
    if (c === "\\") {
      i++;
      continue;
    }
    if (c === "{") depth++;
    else if (c === "}" && --depth === 0) return i;
  }
  return -1;
}

/** Argument of the first `\name{...}` (optional `*` and `[...]` allowed), brace-balanced. */
function argOf(src: string, name: string): string | null {
  const m = new RegExp(`\\\\${name}\\*?\\s*(?:\\[[^\\]]*\\])?\\s*\\{`).exec(src);
  if (!m) return null;
  const open = m.index + m[0].length - 1;
  const close = closeBrace(src, open);
  return close < 0 ? null : src.slice(open + 1, close);
}

/** Replace every `\name{arg}` (balanced) by `wrap(arg)`. */
function replaceCommand(src: string, names: string, wrap: (arg: string, name: string) => string): string {
  const re = new RegExp(`\\\\(${names})\\*?\\s*(?:\\[[^\\]]*\\])?\\s*\\{`, "g");
  let out = "";
  let at = 0;
  for (let m = re.exec(src); m; m = re.exec(src)) {
    const open = m.index + m[0].length - 1;
    const close = closeBrace(src, open);
    if (close < 0) break;
    out += src.slice(at, m.index) + wrap(src.slice(open + 1, close), m[1] ?? "");
    at = close + 1;
    re.lastIndex = at;
  }
  return out + src.slice(at);
}

function stripComments(src: string): string {
  return src.replace(/(^|[^\\])%.*$/gm, "$1");
}

/** Math bodies are moved out before text rules run and restored at the end. */
function protectMath(src: string, store: string[]): string {
  const keep = (tex: string, display: boolean) => {
    store.push(display ? `\n\n$$\n${tex.trim()}\n$$\n\n` : `$${tex.trim()}$`);
    return `\u0000${store.length - 1}\u0000`;
  };
  let s = src;
  for (const env of DISPLAY_ENVS) {
    const esc = env.replace("*", "\\*");
    s = s.replace(new RegExp(`\\\\begin\\{${esc}\\}([\\s\\S]*?)\\\\end\\{${esc}\\}`, "g"), (_, body: string) => {
      const clean = body.replace(/\\(label|nonumber|notag)(\{[^}]*\})?/g, "");
      const wrapped = ALIGNED.has(env) ? `\\begin{aligned}${clean}\\end{aligned}` : GATHERED.has(env) ? `\\begin{gathered}${clean}\\end{gathered}` : clean;
      return keep(wrapped, true);
    });
  }
  s = s.replace(/\$\$([\s\S]+?)\$\$/g, (_, t: string) => keep(t, true));
  s = s.replace(/\\\[([\s\S]+?)\\\]/g, (_, t: string) => keep(t, true));
  s = s.replace(/\\\(([\s\S]+?)\\\)/g, (_, t: string) => keep(t, false));
  s = s.replace(/(?<!\\)\$([^$\n]+?)(?<!\\)\$/g, (_, t: string) => keep(t, false));
  return s;
}

export function latexToMarkdown(source: string): string {
  const math: string[] = [];
  let src = stripComments(source.replace(/\r\n?/g, "\n"));
  const title = argOf(src, "title");
  const author = argOf(src, "author");
  const date = argOf(src, "date");
  const begin = src.indexOf("\\begin{document}");
  if (begin >= 0) src = src.slice(begin + "\\begin{document}".length);
  src = src.replace(/\\end\{document\}[\s\S]*$/, "");
  src = protectMath(src, math);

  const titleBlock = [title && `# ${title}`, author && `*${author.replace(/\\and/g, ", ").replace(/\\\\/g, ", ")}*`, date && date !== "\\today" ? date : null]
    .filter(Boolean).join("\n\n");
  src = src.replace(/\\maketitle/g, titleBlock ? `\n\n${titleBlock}\n\n` : "");

  src = src.replace(/\\begin\{abstract\}\s*/g, "\n\n**Abstract.** ").replace(/\\end\{abstract\}/g, "\n\n");
  src = src.replace(/\\begin\{(figure|table)\*?\}[\s\S]*?\\end\{\1\*?\}/g, (block, kind: string) => {
    const caption = argOf(block, "caption");
    return `\n\n> *${kind === "figure" ? "Figure" : "Table"}${caption ? `: ${caption}` : ""}*\n\n`;
  });
  src = src.replace(/\\begin\{verbatim\}([\s\S]*?)\\end\{verbatim\}/g, (_, body: string) => `\n\n\`\`\`\n${body.replace(/^\n|\n$/g, "")}\n\`\`\`\n\n`);
  src = src.replace(/\\begin\{(quote|quotation)\}([\s\S]*?)\\end\{\1\}/g, (_, _k: string, body: string) => `\n\n${body.trim().split("\n").map((l) => `> ${l.trim()}`).join("\n")}\n\n`);

  src = replaceCommand(src, "part|chapter|section|subsection|subsubsection", (arg, name) => `\n\n${HEADINGS[name] ?? "##"} ${arg}\n\n`);
  src = replaceCommand(src, "paragraph|subparagraph", (arg) => `\n\n**${arg}** `);
  src = replaceCommand(src, "textbf|mathbf", (arg) => `**${arg}**`);
  src = replaceCommand(src, "textit|emph|textsl", (arg) => `*${arg}*`);
  src = replaceCommand(src, "texttt|verb", (arg) => `\`${arg}\``);
  src = replaceCommand(src, "cite|citep|citet|parencite|textcite|autocite", (arg) => `[${arg.split(",").map((k) => k.trim()).join(", ")}]`);
  src = replaceCommand(src, "ref|eqref|autoref|cref|Cref", (arg) => `(${arg})`);
  src = replaceCommand(src, "url", (arg) => arg);
  src = src.replace(/\\href\{([^}]*)\}\{([^}]*)\}/g, "[$2]($1)");
  src = replaceCommand(src, "footnote", (arg) => ` (${arg})`);
  src = replaceCommand(src, "label|includegraphics|bibliographystyle|bibliography|vspace|hspace|addbibresource", () => "");

  const lines: string[] = [];
  const lists: ("ul" | "ol")[] = [];
  for (const raw of src.split("\n")) {
    let line = raw.trim();
    const open = /^\\begin\{(itemize|enumerate|description)\}/.exec(line);
    if (open) {
      lists.push(open[1] === "enumerate" ? "ol" : "ul");
      lines.push("");
      line = line.slice(open[0].length).trim();
      if (!line) continue;
    }
    if (/^\\end\{(itemize|enumerate|description)\}/.test(line)) {
      lists.pop();
      lines.push("");
      continue;
    }
    const item = /^\\item(?:\s*\[([^\]]*)\])?\s*(.*)$/.exec(line);
    if (item) {
      const indent = "  ".repeat(Math.max(0, lists.length - 1));
      const marker = lists[lists.length - 1] === "ol" ? "1." : "-";
      lines.push(`${indent}${marker} ${item[1] ? `**${item[1]}** ` : ""}${item[2] ?? ""}`);
      continue;
    }
    lines.push(line);
  }
  src = lines.join("\n");

  src = src
    .replace(/\\\\(\[[^\]]*\])?/g, "\n")
    .replace(/\\(newline|par|noindent|centering|clearpage|newpage|tableofcontents|bigskip|medskip|smallskip)\b/g, "")
    .replace(/\\begin\{[^}]*\}(\[[^\]]*\])?|\\end\{[^}]*\}/g, "")
    .replace(/``|''/g, '"')
    .replace(/~/g, " ")
    .replace(/---/g, "\u2014")
    .replace(/--/g, "\u2013")
    .replace(/\\([%&#_{}$])/g, "$1")
    .replace(/\\LaTeX\b/g, "LaTeX")
    .replace(/\\TeX\b/g, "TeX")
    .replace(/\\[a-zA-Z]+\*?(\[[^\]]*\])?\{([^{}]*)\}/g, "$2")
    .replace(/\\[a-zA-Z]+\*?/g, "")
    .replace(/[{}]/g, "")
    .replace(/\n{3,}/g, "\n\n");

  return src.replace(/\u0000(\d+)\u0000/g, (_, i: string) => math[Number(i)] ?? "").replace(/\n{3,}/g, "\n\n").trim() + "\n";
}

/** Pure helpers for rendering nbformat outputs. */

export interface AnsiSpan {
  text: string;
  /** Space-separated Tailwind token classes (may be empty). */
  cls: string;
}

/** Map ANSI SGR foreground codes to design-token classes. */
const SGR_FG: Record<number, string> = {
  30: "text-faint",   // black
  31: "text-err",     // red
  32: "text-ok",      // green
  33: "text-warn",    // yellow
  34: "text-accent",  // blue
  35: "text-warn",    // magenta → warm
  36: "text-accent",  // cyan
  37: "text-fg",      // white
  90: "text-dim",     // bright black (grey)
  91: "text-err",     // bright red
  92: "text-ok",      // bright green
  93: "text-warn",    // bright yellow
  94: "text-accent",  // bright blue
  95: "text-warn",    // bright magenta
  96: "text-accent",  // bright cyan
  97: "text-fg",      // bright white
};

// Matches any ESC[...letter CSI sequence (SGR when letter = 'm').
const ANSI_RE = /\x1b\[([0-9;]*)([a-zA-Z])/g;

/** Parse ANSI SGR codes 30-37, 90-97, 1, 0 into spans with token class names. Strips other ESC sequences. */
export function ansiToSpans(text: string): AnsiSpan[] {
  const spans: AnsiSpan[] = [];
  let fgCls = "";
  let bold = false;
  let lastIndex = 0;

  for (const match of text.matchAll(ANSI_RE)) {
    const matchIndex = match.index!;
    if (matchIndex > lastIndex) {
      spans.push({ text: text.slice(lastIndex, matchIndex), cls: spanCls(fgCls, bold) });
    }
    lastIndex = matchIndex + match[0].length;

    if (match[2] !== "m") continue; // cursor-move etc. — just strip

    const codes = match[1] ? match[1].split(";").map(Number) : [0];
    for (const code of codes) {
      if (code === 0) { fgCls = ""; bold = false; }
      else if (code === 1) { bold = true; }
      else if (SGR_FG[code] !== undefined) { fgCls = SGR_FG[code]!; }
    }
  }

  if (lastIndex < text.length) {
    spans.push({ text: text.slice(lastIndex), cls: spanCls(fgCls, bold) });
  }

  return spans.filter((s) => s.text.length > 0);
}

function spanCls(fg: string, bold: boolean): string {
  return [fg, bold ? "font-semibold" : ""].filter(Boolean).join(" ");
}

/** Strip all ANSI escape sequences from a string. */
export function stripAnsi(text: string): string {
  return text.replace(/\x1b\[[0-9;]*[a-zA-Z]/g, "");
}

// ─── sanitizeHtml ──────────────────────────────────────────────────────────────

const ALLOWED_TAGS = new Set([
  "table", "thead", "tbody", "tfoot", "tr", "th", "td", "caption",
  "div", "span", "p", "b", "i", "strong", "em", "code", "pre", "br",
  "ul", "ol", "li", "h1", "h2", "h3", "h4", "h5", "h6", "sub", "sup",
]);

const ALLOWED_ATTRS = new Set(["class", "colspan", "rowspan", "align", "title"]);

function sanitizeNode(node: Node, ownerDoc: Document): Node | null {
  if (node.nodeType === Node.TEXT_NODE) return node.cloneNode();
  if (node.nodeType !== Node.ELEMENT_NODE) return null;
  const el = node as Element;
  const tag = el.tagName.toLowerCase();
  if (!ALLOWED_TAGS.has(tag)) return null;
  const out = ownerDoc.createElement(tag);
  for (const attr of el.attributes) {
    if (ALLOWED_ATTRS.has(attr.name) && !attr.name.startsWith("on")) {
      out.setAttribute(attr.name, attr.value);
    }
  }
  for (const child of el.childNodes) {
    const sanitized = sanitizeNode(child, ownerDoc);
    if (sanitized) out.appendChild(sanitized);
  }
  return out;
}

/** Sanitize HTML using an allowlist of tags and attributes. */
export function sanitizeHtml(html: string): string {
  const parser = new DOMParser();
  const parsed = parser.parseFromString(html, "text/html");
  const wrapper = parsed.createElement("div");
  for (const child of parsed.body.childNodes) {
    const s = sanitizeNode(child, parsed);
    if (s) wrapper.appendChild(s);
  }
  return wrapper.innerHTML;
}

// ─── outputText ───────────────────────────────────────────────────────────────

/** Join a nbformat string-or-array field into a single string. */
export function outputText(fieldValue: unknown): string {
  if (typeof fieldValue === "string") return fieldValue;
  if (Array.isArray(fieldValue)) return (fieldValue as unknown[]).map(String).join("");
  return "";
}

// ─── classifyOutput ───────────────────────────────────────────────────────────

export type OutputView =
  | { kind: "img"; mimeType: "image/png" | "image/jpeg"; data: string }
  | { kind: "svg"; src: string }
  | { kind: "html"; html: string }
  | { kind: "latex"; source: string }
  | { kind: "markdown"; text: string }
  | { kind: "text"; text: string }
  | { kind: "stream"; name: "stdout" | "stderr"; text: string }
  | { kind: "error"; ename: string; evalue: string; traceback: string[] }
  | { kind: "unknown" };

function mimeData(output: Record<string, unknown>, mime: string): string | null {
  const data = output["data"] as Record<string, unknown> | undefined;
  if (!data) return null;
  const val = data[mime];
  if (typeof val === "string") return val;
  if (Array.isArray(val)) return (val as unknown[]).map(String).join("");
  return null;
}

function svgToDataUri(svg: string): string {
  try {
    // Encode to UTF-8 bytes then base64
    const bytes = new TextEncoder().encode(svg);
    let binary = "";
    bytes.forEach((b) => { binary += String.fromCharCode(b); });
    return `data:image/svg+xml;base64,${btoa(binary)}`;
  } catch {
    return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  }
}

/** Choose how to render a single nbformat output object. */
export function classifyOutput(output: Record<string, unknown>): OutputView {
  const outputType = output["output_type"] as string | undefined;

  if (outputType === "stream") {
    const text = outputText(output["text"]);
    const name = output["name"] === "stderr" ? "stderr" : "stdout";
    return { kind: "stream", name, text };
  }

  if (outputType === "error") {
    const ename = String(output["ename"] ?? "Error");
    const evalue = String(output["evalue"] ?? "");
    const rawTb = output["traceback"];
    const traceback = Array.isArray(rawTb) ? (rawTb as unknown[]).map(String) : [];
    return { kind: "error", ename, evalue, traceback };
  }

  if (outputType === "execute_result" || outputType === "display_data") {
    const pngData = mimeData(output, "image/png");
    if (pngData) return { kind: "img", mimeType: "image/png", data: pngData };

    const jpegData = mimeData(output, "image/jpeg");
    if (jpegData) return { kind: "img", mimeType: "image/jpeg", data: jpegData };

    const svgData = mimeData(output, "image/svg+xml");
    if (svgData) return { kind: "svg", src: svgToDataUri(svgData) };

    const htmlData = mimeData(output, "text/html");
    if (htmlData) return { kind: "html", html: sanitizeHtml(htmlData) };

    const latexData = mimeData(output, "text/latex");
    if (latexData) return { kind: "latex", source: latexData };

    const mdData = mimeData(output, "text/markdown");
    if (mdData) return { kind: "markdown", text: mdData };

    const plainData = mimeData(output, "text/plain");
    if (plainData) return { kind: "text", text: plainData };
  }

  return { kind: "unknown" };
}

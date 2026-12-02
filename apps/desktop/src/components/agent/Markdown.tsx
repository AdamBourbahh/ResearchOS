import { memo, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { loadKatex, renderMath } from "../../editor/katex";
import { parseBlocks, type Block, type Inline } from "../../lib/miniMarkdown";
import { CheckIcon, CopyIcon } from "../Icons";
import { copyText } from "./McpView";

function Tex({ body, display }: { body: string; display: boolean }) {
  const ref = useRef<HTMLSpanElement>(null);
  const [ready, setReady] = useState(false);
  useEffect(() => {
    let live = true;
    void loadKatex().then(() => live && setReady(true), () => undefined);
    return () => {
      live = false;
    };
  }, []);
  useEffect(() => {
    if (ready && ref.current) renderMath(ref.current, body, display);
  }, [ready, body, display]);
  return (
    <span ref={ref} className={display ? "my-1 block overflow-x-auto" : undefined}>
      {ready ? null : <code className="font-mono text-dim">{body}</code>}
    </span>
  );
}

/** Optional hooks for documents (notes, files): resolve relative images, follow [[links]]. */
export interface MarkdownOptions {
  /** URL to load an image `src` from, or null to show its alt text. */
  resolveImage?: (src: string) => string | null;
  onWikilink?: (target: string) => void;
}

const NO_OPTIONS: MarkdownOptions = {};

function inline(nodes: Inline[], o: MarkdownOptions = NO_OPTIONS): ReactNode {
  return nodes.map((n, i) => {
    switch (n.t) {
      case "text":
        return n.v;
      case "code":
        return <code key={i} className="rounded bg-bg px-1 py-px font-mono text-[0.92em]">{n.v}</code>;
      case "strong":
        return <strong key={i} className="font-semibold">{inline(n.c, o)}</strong>;
      case "em":
        return <em key={i}>{inline(n.c, o)}</em>;
      case "del":
        return <del key={i} className="text-dim">{inline(n.c, o)}</del>;
      case "link":
        return <a key={i} href={n.href} target="_blank" rel="noreferrer noopener" className="text-accent underline decoration-accent/40 underline-offset-2">{inline(n.c, o)}</a>;
      case "image": {
        const url = o.resolveImage?.(n.src) ?? (/^data:image\//.test(n.src) ? n.src : null);
        return url
          ? <img key={i} src={url} alt={n.alt} className="my-1 inline-block max-h-[70vh] max-w-full rounded" />
          : <span key={i} className="text-dim">[image: {n.alt || n.src}]</span>;
      }
      case "wikilink":
        return o.onWikilink
          ? <button key={i} type="button" className="text-accent underline decoration-accent/40 underline-offset-2" onClick={() => o.onWikilink?.(n.target)}>{n.label}</button>
          : <span key={i} className="text-accent">{n.label}</span>;
      case "math":
        return <Tex key={i} body={n.v} display={n.display} />;
    }
  });
}

function CodeBlock({ lang, v, open }: { lang: string; v: string; open: boolean }) {
  const [copied, setCopied] = useState(false);
  const onCopy = async () => {
    if (await copyText(v, "Code copied")) {
      setCopied(true);
      setTimeout(() => setCopied(false), 1400);
    }
  };
  return (
    <figure className="group/code my-1.5 overflow-hidden rounded-md border border-line bg-bg">
      <figcaption className="flex items-center justify-between border-b border-line px-2.5 py-0.5 font-mono text-2xs text-faint">
        <span>{lang || "text"}</span>
        <span className="flex items-center gap-2">
          {open && <span aria-hidden="true">streaming</span>}
          {!open && v !== "" && (
            <button
              type="button"
              aria-label="Copy code"
              title="Copy code"
              onClick={() => void onCopy()}
              className="rounded p-0.5 text-faint opacity-0 transition-opacity hover:bg-hover hover:text-fg group-hover/code:opacity-100 focus:opacity-100"
            >
              {copied ? <CheckIcon /> : <CopyIcon />}
            </button>
          )}
        </span>
      </figcaption>
      <pre className="selectable overflow-x-auto px-2.5 py-2 font-mono text-xs leading-relaxed"><code>{v}</code></pre>
    </figure>
  );
}

const HEADING = ["text-lg", "text-base", "text-base", "text-sm", "text-sm", "text-sm"] as const;

function block(b: Block, i: number, o: MarkdownOptions): ReactNode {
  switch (b.t) {
    case "p":
      return <p key={i} className="whitespace-pre-wrap">{inline(b.c, o)}</p>;
    case "h":
      return <p key={i} role="heading" aria-level={b.level} className={`mt-1 font-semibold ${HEADING[b.level - 1]}`}>{inline(b.c, o)}</p>;
    case "code":
      return <CodeBlock key={i} lang={b.lang} v={b.v} open={b.open} />;
    case "ul":
      return (
        <ul key={i} className={b.checks ? "pl-1" : "list-disc pl-5"}>
          {b.items.map((c, j) => {
            const check = b.checks?.[j] ?? null;
            return (
              <li key={j} className={check === null ? undefined : "flex items-baseline gap-1.5"}>
                {check !== null && <input type="checkbox" checked={check} readOnly aria-label={check ? "Done" : "Not done"} className="accent-[var(--color-accent)]" />}
                <span className={check ? "text-dim line-through" : undefined}>{inline(c, o)}</span>
              </li>
            );
          })}
        </ul>
      );
    case "ol":
      return <ol key={i} className="list-decimal pl-5">{b.items.map((c, j) => <li key={j}>{inline(c, o)}</li>)}</ol>;
    case "table":
      return (
        <div key={i} className="overflow-x-auto">
          <table className="border-collapse text-sm">
            <thead><tr>{b.head.map((c, j) => <th key={j} style={{ textAlign: b.align[j] ?? "left" }} className="border border-line px-2 py-1 font-semibold">{inline(c, o)}</th>)}</tr></thead>
            <tbody>{b.rows.map((r, k) => <tr key={k}>{r.map((c, j) => <td key={j} style={{ textAlign: b.align[j] ?? "left" }} className="border border-line px-2 py-1 align-top">{inline(c, o)}</td>)}</tr>)}</tbody>
          </table>
        </div>
      );
    case "hr":
      return <hr key={i} className="my-1 border-line" />;
    case "quote":
      return <blockquote key={i} className="whitespace-pre-wrap border-l-2 border-line-strong pl-2.5 text-dim">{inline(b.c, o)}</blockquote>;
    case "math":
      return <Tex key={i} body={b.v} display />;
  }
}

/** Markdown from data (nothing is injected as HTML): chat bubbles, reading views, notebooks. */
export const Markdown = memo(function Markdown({ text, options }: { text: string; options?: MarkdownOptions }) {
  const blocks = useMemo(() => parseBlocks(text), [text]);
  const o = options ?? NO_OPTIONS;
  return <div className="selectable flex flex-col gap-1.5 break-words leading-relaxed">{blocks.map((b, i) => block(b, i, o))}</div>;
});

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

function inline(nodes: Inline[]): ReactNode {
  return nodes.map((n, i) => {
    switch (n.t) {
      case "text":
        return n.v;
      case "code":
        return <code key={i} className="rounded bg-bg px-1 py-px font-mono text-[0.92em]">{n.v}</code>;
      case "strong":
        return <strong key={i} className="font-semibold">{inline(n.c)}</strong>;
      case "em":
        return <em key={i}>{inline(n.c)}</em>;
      case "link":
        return <a key={i} href={n.href} target="_blank" rel="noreferrer noopener" className="text-accent underline decoration-accent/40 underline-offset-2">{inline(n.c)}</a>;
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

const HEADING = ["text-lg", "text-base", "text-base", "text-sm"] as const;

function block(b: Block, i: number): ReactNode {
  switch (b.t) {
    case "p":
      return <p key={i} className="whitespace-pre-wrap">{inline(b.c)}</p>;
    case "h":
      return <p key={i} className={`mt-1 font-semibold ${HEADING[b.level - 1]}`}>{inline(b.c)}</p>;
    case "code":
      return <CodeBlock key={i} lang={b.lang} v={b.v} open={b.open} />;
    case "ul":
      return <ul key={i} className="list-disc pl-5">{b.items.map((c, j) => <li key={j}>{inline(c)}</li>)}</ul>;
    case "ol":
      return <ol key={i} className="list-decimal pl-5">{b.items.map((c, j) => <li key={j}>{inline(c)}</li>)}</ol>;
    case "quote":
      return <blockquote key={i} className="whitespace-pre-wrap border-l-2 border-line-strong pl-2.5 text-dim">{inline(b.c)}</blockquote>;
    case "math":
      return <Tex key={i} body={b.v} display />;
  }
}

/** Chat-bubble Markdown; the tree is built from data so nothing is injected as HTML. */
export const Markdown = memo(function Markdown({ text }: { text: string }) {
  const blocks = useMemo(() => parseBlocks(text), [text]);
  return <div className="selectable flex flex-col gap-1.5 break-words leading-relaxed">{blocks.map(block)}</div>;
});

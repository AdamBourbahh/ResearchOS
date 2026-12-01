import { lazy, Suspense, useMemo, useState } from "react";
import type { AnchoredHighlight } from "../../bindings/AnchoredHighlight";
import type { ArchiveEntry } from "../../bindings/ArchiveEntry";
import { latexToMarkdown } from "../../lib/files/latex";
import { openExternal } from "../../lib/files/open";
import { frontmatterEnd } from "../../lib/frontmatter";
import { formatBytes, type PreviewView } from "../../lib/files/preview";
import { useFiles } from "../../stores/files";
import { usePanes } from "../../stores/panes";
import { btn, btnPrimary, Loading, mono } from "../planner/ui";

const SheetView = lazy(() => import("../data/SheetView").then((m) => ({ default: m.SheetView })));
const PdfReader = lazy(() => import("../literature/PdfReader"));
const Markdown = lazy(() => import("../agent/Markdown").then((m) => ({ default: m.Markdown })));

/** `panel`: the Files preview column (bounded heights). `pane`: a full workbench pane. */
export type BodySize = "panel" | "pane";

/** Renders one `PreviewView`; shared by the Files preview panel and the file pane. */
export function FileBody({ path, name, view, size }: { path: string; name: string; view: PreviewView; size: BodySize }) {
  const pane = size === "pane";
  switch (view.view) {
    case "text":
      if (view.language === "markdown" || view.language === "latex")
        return <RenderedText text={view.text} latex={view.language === "latex"} truncated={view.truncated} pane={pane} />;
      return (
        <div className={pane ? "h-full overflow-auto" : undefined}>
          {view.extracted && <p className="px-3 pt-2 text-2xs text-faint">Extracted text</p>}
          <pre aria-label="Text preview" className="selectable overflow-auto whitespace-pre px-3 py-2 font-mono text-xs leading-5 text-fg">{view.text}</pre>
          {view.truncated && <p className="px-3 pb-2 text-2xs text-warn">Preview truncated. Open the file with its default app to see everything.</p>}
        </div>
      );
    case "hex":
      return (
        <div className={pane ? "h-full overflow-auto" : undefined}>
          <p className="px-3 pt-2 text-2xs text-faint">Binary file · first {view.truncated ? "4 KiB" : "bytes"} as hex</p>
          <pre aria-label="Hex preview" className="selectable overflow-auto whitespace-pre px-3 py-2 font-mono text-xs leading-5 text-dim">{view.text}</pre>
        </div>
      );
    case "image":
      return <ImagePreview url={view.url} name={name} width={view.width} height={view.height} pane={pane} />;
    case "archive":
      return <ArchiveList entries={view.entries} total={view.total} pane={pane} />;
    case "pdf":
      return (
        <div className={`flex min-h-0 flex-col ${pane ? "h-full" : "h-[70vh]"}`}>
          {view.paperKey && (
            <div className="flex items-center gap-2 border-b border-line px-3 py-1.5 text-xs text-dim">
              <span>Library paper</span>
              <button type="button" className={btn} onClick={() => usePanes.getState().showLiterature({ type: "paper", key: view.paperKey as string })}>Open in reader with highlights</button>
            </div>
          )}
          <FilePdf path={view.path} />
        </div>
      );
    case "csv":
      return (
        <div className={pane ? "flex h-full min-h-0 flex-col" : "grid gap-2"}>
          <div className={pane ? "min-h-0 flex-1" : "h-80 min-h-0 border-b border-line"}>
            <Suspense fallback={<Loading />}><SheetView initialPath={view.path} /></Suspense>
          </div>
          <button type="button" className={`${btn} mx-3 my-2 justify-self-start self-start`} onClick={() => useFiles.getState().requestSheet(view.path)}>Open in Data pane</button>
        </div>
      );
    case "meta":
      return (
        <div className="grid gap-2 px-3 py-3 text-sm">
          <p className="text-dim">{view.detail}</p>
          <button type="button" className={`${btnPrimary} justify-self-start`} onClick={() => openExternal(path)}>Open externally</button>
        </div>
      );
  }
}

/** Markdown and LaTeX open rendered (KaTeX math), with the source one click away. */
function RenderedText({ text, latex, truncated, pane }: { text: string; latex: boolean; truncated: boolean; pane: boolean }) {
  const [source, setSource] = useState(false);
  const markdown = useMemo(() => {
    if (latex) return latexToMarkdown(text);
    const end = frontmatterEnd(text);
    return end === null ? text : text.slice(end);
  }, [text, latex]);
  return (
    <div className={pane ? "flex h-full min-h-0 flex-col" : undefined}>
      <div role="toolbar" aria-label="Document view" className="flex shrink-0 items-center gap-1 px-3 pt-2 text-xs">
        <button type="button" className={btn} aria-pressed={!source} onClick={() => setSource(false)}>Rendered</button>
        <button type="button" className={btn} aria-pressed={source} onClick={() => setSource(true)}>Source</button>
        {latex && !source && <span className="ml-auto text-2xs text-faint">Approximate reading view</span>}
      </div>
      <div className={pane ? "min-h-0 flex-1 overflow-auto" : undefined}>
        {source ? (
          <pre aria-label="Text preview" className="selectable overflow-auto whitespace-pre px-3 py-2 font-mono text-xs leading-5 text-fg">{text}</pre>
        ) : (
          <article aria-label="Rendered document" className={`px-4 py-3 text-sm ${pane ? "mx-auto max-w-3xl" : ""}`}>
            <Suspense fallback={<Loading />}><Markdown text={markdown} /></Suspense>
          </article>
        )}
        {truncated && <p className="px-3 pb-2 text-2xs text-warn">Preview truncated. Open the file with its default app to see everything.</p>}
      </div>
    </div>
  );
}

const NO_HIGHLIGHTS: AnchoredHighlight[] = [];
const noop = () => {};

function FilePdf({ path }: { path: string }) {
  const [page, setPage] = useState(1);
  return (
    <Suspense fallback={<Loading />}>
      <PdfReader key={path} citeKey="" path={path} page={page} setPage={setPage} selected={undefined}
        highlights={NO_HIGHLIGHTS} saving={false} onOpen={noop} onHighlight={noop} />
    </Suspense>
  );
}

const ZOOMS = [0.25, 0.5, 1, 2, 4] as const;

function ImagePreview({ url, name, width, height, pane }: { url: string; name: string; width: number | null; height: number | null; pane: boolean }) {
  const [zoom, setZoom] = useState<number | "fit">("fit");
  const [failed, setFailed] = useState(false);
  const step = (d: 1 | -1) => setZoom((z) => {
    const cur = z === "fit" ? 1 : z;
    const i = ZOOMS.reduce((best, v, idx) => (Math.abs(v - cur) < Math.abs((ZOOMS[best] ?? 1) - cur) ? idx : best), 0);
    return ZOOMS[Math.max(0, Math.min(ZOOMS.length - 1, i + d))] ?? 1;
  });
  const fitClass = pane ? "mx-auto max-h-full w-auto max-w-full object-contain" : "mx-auto max-h-[56vh] w-auto max-w-full object-contain";
  return (
    <div className={`grid gap-1.5 p-3 ${pane ? "h-full grid-rows-[auto_minmax(0,1fr)]" : ""}`}>
      <div role="toolbar" aria-label="Image zoom" className="flex items-center gap-1 text-xs">
        <button type="button" className={btn} aria-pressed={zoom === "fit"} onClick={() => setZoom("fit")}>Fit</button>
        <button type="button" className={btn} onClick={() => setZoom(1)}>100%</button>
        <button type="button" className={btn} aria-label="Zoom out" onClick={() => step(-1)}>-</button>
        <button type="button" className={btn} aria-label="Zoom in" onClick={() => step(1)}>+</button>
        <span className={`${mono} ml-auto text-faint`}>{width && height ? `${width} x ${height}` : ""}{zoom === "fit" ? "" : ` · ${Math.round(zoom * 100)}%`}</span>
      </div>
      <div className={`overflow-auto rounded border border-line bg-bg ${pane ? "min-h-0" : "max-h-[60vh]"}`}>
        {failed ? <p role="alert" className="px-3 py-3 text-sm text-err">This image format cannot be displayed here.</p> : (
          <img src={url} alt={name} draggable={false} onError={() => setFailed(true)}
            style={zoom === "fit" ? undefined : { width: width ? width * zoom : undefined, maxWidth: "none" }}
            className={zoom === "fit" ? fitClass : "block"} />
        )}
      </div>
    </div>
  );
}

function ArchiveList({ entries, total, pane }: { entries: ArchiveEntry[]; total: number; pane: boolean }) {
  return (
    <div className={pane ? "h-full overflow-auto" : undefined}>
      <p className={`${mono} px-3 pt-2 text-2xs text-faint`}>
        {entries.length < total ? `First ${entries.length} of ${total} entries` : `${total} ${total === 1 ? "entry" : "entries"}`}
      </p>
      <ul aria-label="Archive contents" className="px-3 py-2 font-mono text-xs leading-5">
        {entries.map((e) => (
          <li key={e.name} className="flex gap-3">
            <span className={`min-w-0 flex-1 truncate ${e.directory ? "text-dim" : "text-fg"}`} title={e.name}>{e.name}</span>
            {!e.directory && <span className="shrink-0 tabular-nums text-faint">{formatBytes(e.size)}</span>}
          </li>
        ))}
      </ul>
    </div>
  );
}

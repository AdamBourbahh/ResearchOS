import { lazy, Suspense, useMemo, useRef, useState } from "react";
import type { AnchoredHighlight } from "../../bindings/AnchoredHighlight";
import type { ArchiveEntry } from "../../bindings/ArchiveEntry";
import type { NotebookCell } from "../../bindings/NotebookCell";
import type { NotebookOutput } from "../../bindings/NotebookOutput";
import { docOptions } from "../../lib/files/docLinks";
import { latexToMarkdown } from "../../lib/files/latex";
import { openExternal } from "../../lib/files/open";
import { frontmatterEnd } from "../../lib/frontmatter";
import { formatBytes, type PreviewView } from "../../lib/files/preview";
import { useFiles } from "../../stores/files";
import { pdfNotesAdd, pdfNotesOpen, pdfPageImage } from "../../ipc/binder";
import { transcriptionRequest } from "../../lib/files/transcribe";
import { useAssistant } from "../../stores/assistant";
import { usePanes } from "../../stores/panes";
import { notify, reportError } from "../../stores/toast";
import { useUi } from "../../stores/ui";
import { btn, btnPrimary, Loading, mono } from "../planner/ui";

const SheetView = lazy(() => import("../data/SheetView").then((m) => ({ default: m.SheetView })));
const PdfReader = lazy(() => import("../literature/PdfReader"));
const Markdown = lazy(() => import("../agent/Markdown").then((m) => ({ default: m.Markdown })));

/** `panel`: the Files preview column (bounded heights). `pane`: a full workbench pane. */
export type BodySize = "panel" | "pane";

/** Renders one `PreviewView`; shared by the Files preview panel and the file pane. */
export function FileBody({ path, name, view, size, page }: { path: string; name: string; view: PreviewView; size: BodySize; page?: number }) {
  const pane = size === "pane";
  switch (view.view) {
    case "text":
      if (view.language === "markdown" || view.language === "latex")
        return <RenderedText path={path} text={view.text} latex={view.language === "latex"} truncated={view.truncated} pane={pane} />;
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
    case "notebook":
      return <NotebookView path={path} language={view.language} cells={view.cells} truncated={view.truncated} pane={pane} />;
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
          <FilePdf path={view.path} initialPage={page} />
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
function RenderedText({ path, text, latex, truncated, pane }: { path: string; text: string; latex: boolean; truncated: boolean; pane: boolean }) {
  const [source, setSource] = useState(false);
  const markdown = useMemo(() => {
    if (latex) return latexToMarkdown(text);
    const end = frontmatterEnd(text);
    return end === null ? text : text.slice(end);
  }, [text, latex]);
  const options = useMemo(() => docOptions(path), [path]);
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
            <Suspense fallback={<Loading />}><Markdown text={markdown} options={options} /></Suspense>
          </article>
        )}
        {truncated && <p className="px-3 pb-2 text-2xs text-warn">Preview truncated. Open the file with its default app to see everything.</p>}
      </div>
    </div>
  );
}

/** Jupyter notebook: Markdown cells rendered, code cells with their saved outputs (read-only). */
function NotebookView({ path, language, cells, truncated, pane }: { path: string; language: string | null; cells: NotebookCell[]; truncated: boolean; pane: boolean }) {
  const options = useMemo(() => docOptions(path), [path]);
  return (
    <div className={pane ? "h-full overflow-auto" : undefined}>
      <p className={`${mono} px-4 pt-2 text-2xs text-faint`}>Jupyter notebook{language ? ` · ${language}` : ""} · {cells.length} cells · read-only, saved outputs</p>
      <div className={`grid gap-3 px-4 py-3 ${pane ? "mx-auto max-w-4xl" : ""}`} aria-label="Notebook cells">
        {cells.map((cell, i) => <NotebookCellView key={i} cell={cell} options={options} />)}
        {cells.length === 0 && <p className="text-sm text-faint">This notebook has no cells.</p>}
        {truncated && <p className="text-2xs text-warn">Only the first cells are shown.</p>}
      </div>
    </div>
  );
}

function NotebookCellView({ cell, options }: { cell: NotebookCell; options: ReturnType<typeof docOptions> }) {
  if (cell.kind === "markdown") {
    return <article className="text-sm"><Suspense fallback={<Loading />}><Markdown text={cell.source} options={options} /></Suspense></article>;
  }
  if (cell.kind === "raw") return <pre className="selectable whitespace-pre-wrap font-mono text-xs text-dim">{cell.source}</pre>;
  return (
    <section aria-label="Code cell" className="grid gap-1">
      <div className="flex gap-2">
        <span className={`${mono} w-12 shrink-0 pt-2 text-right text-2xs text-faint`}>[{cell.executionCount ?? " "}]</span>
        <pre className="selectable min-w-0 flex-1 overflow-x-auto rounded-md border border-line bg-bg px-3 py-2 font-mono text-xs leading-5 text-fg">{cell.source}</pre>
      </div>
      {cell.outputs.map((o, j) => (
        <div key={j} className="flex gap-2">
          <span className="w-12 shrink-0" />
          <div className="min-w-0 flex-1"><NotebookOutputView output={o} options={options} /></div>
        </div>
      ))}
    </section>
  );
}

function NotebookOutputView({ output, options }: { output: NotebookOutput; options: ReturnType<typeof docOptions> }) {
  switch (output.type) {
    case "text":
      return <pre className={`selectable max-h-96 overflow-auto whitespace-pre-wrap font-mono text-xs leading-5 ${output.stream === "stderr" ? "text-warn" : "text-dim"}`}>{output.text}</pre>;
    case "image":
      return <img src={output.url} alt="Cell output" className="max-w-full rounded bg-white" />;
    case "markdown":
      return <div className="text-sm"><Suspense fallback={<Loading />}><Markdown text={output.text} options={options} /></Suspense></div>;
    case "error":
      return (
        <div role="alert" className="rounded-md border border-err/40 bg-err/5 px-3 py-2">
          <p className="font-mono text-xs font-semibold text-err">{output.name}: {output.value}</p>
          {output.traceback && <pre className="selectable mt-1 max-h-72 overflow-auto whitespace-pre-wrap font-mono text-2xs text-dim">{output.traceback}</pre>}
        </div>
      );
  }
}

const NO_HIGHLIGHTS: AnchoredHighlight[] = [];
const noop = () => {};

/** Open the PDF's `.notes.md` in a pane beside the focused one. */
async function openPdfNotes(path: string): Promise<void> {
  try {
    const id = await pdfNotesOpen(path);
    const panes = usePanes.getState();
    if (panes.focusedId) await panes.openNoteBeside(id, panes.focusedId);
    else await panes.openNote(id);
  } catch (e) {
    reportError(e);
  }
}

function FilePdf({ path, initialPage = 1 }: { path: string; initialPage?: number }) {
  const [page, setPage] = useState(initialPage);
  const [busy, setBusy] = useState(false);
  const capture = useRef<(() => string | null) | null>(null);
  const addNote = async (anchor: { page: number; text: string }) => {
    try {
      const id = await pdfNotesAdd(path, anchor.page, anchor.text, "");
      notify(`Added to notes (p. ${anchor.page})`, { label: "Open notes", run: () => void usePanes.getState().openNote(id) });
    } catch (e) {
      reportError(e);
    }
  };
  const transcribe = async () => {
    const url = capture.current?.();
    if (!url) {
      notify("The page is still rendering");
      return;
    }
    setBusy(true);
    try {
      const image = await pdfPageImage(path, page, url.slice(url.indexOf(",") + 1));
      const assistant = useAssistant.getState();
      assistant.setMode("editor");
      assistant.setTab("chat");
      assistant.setDraft(transcriptionRequest(path, page, image));
      useUi.getState().setAssistantOpen(true);
    } catch (e) {
      reportError(e);
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex shrink-0 flex-wrap gap-1.5 border-b border-line px-3 py-1.5">
        <button type="button" className={btn} onClick={() => void openPdfNotes(path)} title="Open this PDF's .notes.md beside it">Open notes</button>
        <button type="button" className={btn} disabled={busy} onClick={() => void transcribe()} title="Send this page to the assistant (Editor mode) to write it as LaTeX/Markdown">
          {busy ? "Preparing…" : "Transcribe page to LaTeX/Markdown"}
        </button>
      </div>
      <div className="min-h-0 flex-1">
        <Suspense fallback={<Loading />}>
          <PdfReader key={path} citeKey="" path={path} page={page} setPage={setPage} selected={undefined}
            highlights={NO_HIGHLIGHTS} saving={false} onOpen={noop} onHighlight={noop} onNote={(a) => void addNote(a)} captureRef={capture} />
        </Suspense>
      </div>
    </div>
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

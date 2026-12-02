import { useEffect, useRef, useState } from "react";
import {
  AnnotationMode,
  GlobalWorkerOptions,
  PDFDataRangeTransport,
  TextLayer,
  getDocument,
} from "pdfjs-dist";
import type {
  PDFDocumentLoadingTask,
  PDFDocumentProxy,
  RenderTask,
} from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import "pdfjs-dist/web/pdf_viewer.css";
import type { AnchoredHighlight } from "../../bindings/AnchoredHighlight";
import type { PdfAsset } from "../../bindings/PdfAsset";
import type { Rect } from "../../bindings/Rect";
import { toIpcError } from "../../ipc/core";
import { filesPdfOpen } from "../../ipc/files";
import { pdfClose, pdfOpen, pdfRange } from "../../ipc/literature";
import { useAgentContext } from "../../stores/agentContext";
import { workbenchVisible } from "../../lib/workbenchVisibility";
import { Alert, button, input, toolbar } from "./shared";

GlobalWorkerOptions.workerSrc = workerUrl;
const ASSETS = new URL("pdfjs/", window.location.href).href;
const CHUNK = 4 * 1024 * 1024;
const RENDER_PIXELS = 12_000_000;

class PdfTransport extends PDFDataRangeTransport {
  #active = true;
  constructor(
    private readonly asset: PdfAsset,
    private readonly fail: (error: unknown) => void,
  ) {
    super(asset.length, null);
  }
  override requestDataRange(begin: number, end: number) {
    void (async () => {
      const bytes = new Uint8Array(end - begin);
      for (let offset = begin; offset < end && this.#active; offset += CHUNK) {
        const chunk = await pdfRange(
          this.asset.handle,
          offset,
          Math.min(CHUNK, end - offset),
        );
        if (!(chunk instanceof ArrayBuffer))
          throw new Error("Invalid PDF response");
        bytes.set(new Uint8Array(chunk), offset - begin);
      }
      if (this.#active) this.onDataRange(begin, bytes);
    })().catch((error: unknown) => {
      if (this.#active) this.fail(error);
    });
  }
  override abort() {
    this.#active = false;
  }
}

export interface SelectionAnchor {
  fingerprint: string;
  page: number;
  text: string;
  rects: Rect[];
}
interface Props {
  citeKey: string;
  /** Any workspace PDF by path instead of a library paper: no highlights. */
  path?: string;
  page: number;
  selected: string | undefined;
  highlights: AnchoredHighlight[];
  saving: boolean;
  setPage: (page: number) => void;
  onOpen: (fingerprint: string) => void;
  onHighlight: (anchor: SelectionAnchor) => void;
  /** Workspace PDFs (`path`): "Add to notes" sends the selection here. */
  onNote?: (anchor: SelectionAnchor) => void;
  /** Filled with a function returning the rendered page as a PNG data URL. */
  captureRef?: { current: (() => string | null) | null };
}

export default function PdfReader({
  citeKey,
  path,
  page,
  selected,
  highlights,
  setPage,
  onOpen,
  onHighlight,
  onNote,
  captureRef,
  saving,
}: Props) {
  const outer = useRef<HTMLDivElement>(null);
  const sheet = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    if (!captureRef) return;
    captureRef.current = () => canvas.current?.toDataURL("image/png") ?? null;
    return () => {
      captureRef.current = null;
    };
  }, [captureRef]);
  const textLayer = useRef<HTMLDivElement>(null);
  const [loaded, setLoaded] = useState<{
    doc: PDFDocumentProxy;
    fingerprint: string;
  } | null>(null);
  const [error, setError] = useState("");
  const [width, setWidth] = useState(500);
  const [size, setSize] = useState({ width: 0, height: 0, scale: 1 });
  const [fit, setFit] = useState(true);
  const [zoom, setZoom] = useState(1);
  const [pageDraft, setPageDraft] = useState(String(page));
  const [selection, setSelection] = useState<SelectionAnchor | null>(null);
  const index = Math.min(Math.max(1, page), loaded?.doc.numPages ?? page);
  const pinnable = selected ? highlights.find((h) => h.highlight.id === selected) : undefined;

  useEffect(() => {
    const element = outer.current;
    if (!element) return;
    const observer = new ResizeObserver(() =>
      setWidth(Math.max(160, element.clientWidth - 32)),
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    let active = true;
    let handle: string | undefined;
    let task: PDFDocumentLoadingTask | undefined;
    let transport: PdfTransport | undefined;
    void (path === undefined ? pdfOpen(citeKey) : filesPdfOpen(path))
      .then(async (asset) => {
        if (!active) {
          void pdfClose(asset.handle).catch(() => {});
          return;
        }
        handle = asset.handle;
        transport = new PdfTransport(asset, (error) => {
          setError(toIpcError(error).message);
          transport?.abort();
          void task?.destroy().catch(() => {});
        });
        task = getDocument({
          range: transport,
          disableStream: true,
          disableAutoFetch: true,
          rangeChunkSize: 256 * 1024,
          disableWorkerRendering: true,
          useWasm: false,          cMapUrl: `${ASSETS}cmaps/`,
          cMapPacked: true,
          standardFontDataUrl: `${ASSETS}standard_fonts/`,
          wasmUrl: `${ASSETS}wasm/`,
          maxImageSize: 36_000_000,
          canvasMaxAreaInBytes: RENDER_PIXELS * 4,
        });
        const doc = await task.promise;
        if (active) {
          setLoaded({ doc, fingerprint: asset.fingerprint });
          onOpen(asset.fingerprint);
        }
      })
      .catch((err: unknown) => {
        if (active) setError(toIpcError(err).message);
      });
    return () => {
      active = false;
      transport?.abort();
      void task?.destroy().catch(() => {});
      if (handle) void pdfClose(handle).catch(() => {});
    };
  }, [citeKey, path, onOpen]);

  useEffect(() => {
    setPageDraft(String(index));
    setSelection(null);
    outer.current?.scrollTo(0, 0);
  }, [index]);

  useEffect(() => {
    const cvs = canvas.current,
      layer = textLayer.current;
    if (!cvs || !layer || !loaded) return;
    let active = true;
    let draw: RenderTask | undefined;
    let text: TextLayer | undefined;
    layer.replaceChildren();
    void loaded.doc
      .getPage(index)
      .then(async (pdfPage) => {
        if (!active) return;
        const base = pdfPage.getViewport({ scale: 1 });
        const desired = fit ? width / base.width : zoom;
        const scale = Math.min(
          desired,
          4,
          Math.sqrt(RENDER_PIXELS / (base.width * base.height)),
        );
        const viewport = pdfPage.getViewport({ scale });
        const ratio = Math.min(
          window.devicePixelRatio || 1,
          Math.sqrt(RENDER_PIXELS / (viewport.width * viewport.height)),
        );
        cvs.width = Math.ceil(viewport.width * ratio);
        cvs.height = Math.ceil(viewport.height * ratio);
        setSize({ width: viewport.width, height: viewport.height, scale });
        layer.style.setProperty(
          "--total-scale-factor",
          String(scale * pdfPage.userUnit),
        );
        draw = pdfPage.render({
          canvas: cvs,
          viewport,
          transform: ratio === 1 ? undefined : [ratio, 0, 0, ratio, 0, 0],
          annotationMode: AnnotationMode.DISABLE,
        });
        text = new TextLayer({
          textContentSource: pdfPage.streamTextContent(),
          container: layer,
          viewport,
        });
        await Promise.all([draw.promise, text.render()]);
      })
      .catch((err: unknown) => {
        if (
          active &&
          !(
            err instanceof Error &&
            ["RenderingCancelledException", "AbortException"].includes(err.name)
          )
        )
          setError(toIpcError(err).message);
      });
    return () => {
      active = false;
      draw?.cancel();
      text?.cancel();
    };
  }, [loaded, index, fit, width, zoom]);

  useEffect(() => {
    if (!loaded) return;
    const onSelection = () => {
      const range = window.getSelection();
      const layer = textLayer.current,
        paper = sheet.current;
      if (
        !layer ||
        !paper ||
        !range ||
        range.isCollapsed ||
        !range.anchorNode ||
        !range.focusNode ||
        !layer.contains(range.anchorNode) ||
        !layer.contains(range.focusNode)
      ) {
        setSelection(null);
        return;
      }
      const text = range.toString().trim();
      const bound = paper.getBoundingClientRect();
      if (!text || !bound.width || !bound.height) return;
      const fract = (n: number) => Math.min(1, Math.max(0, n));
      const rects = [...range.getRangeAt(0).getClientRects()].flatMap((r) => {
        const x = fract((r.left - bound.left) / bound.width),
          y = fract((r.top - bound.top) / bound.height);
        const w = fract((r.right - bound.left) / bound.width) - x,
          h = fract((r.bottom - bound.top) / bound.height) - y;
        return w > 0 && h > 0 ? [{ x, y, w, h }] : [];
      });
      setSelection(
        rects.length && rects.length <= 256
          ? { fingerprint: loaded.fingerprint, page: index, text, rects }
          : null,
      );
    };
    document.addEventListener("selectionchange", onSelection);
    return () => document.removeEventListener("selectionchange", onSelection);
  }, [loaded, index]);

  const changeZoom = (factor: number) => {
    setZoom(Math.max(0.25, Math.min(4, size.scale * factor)));
    setFit(false);
  };
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className={toolbar} aria-label="PDF controls">
        <button
          className={button}
          disabled={!loaded || index <= 1}
          onClick={() => setPage(index - 1)}
        >
          Previous
        </button>
        <form
          className="flex items-center gap-1.5"
          onSubmit={(e) => {
            e.preventDefault();
            const value = Number(pageDraft);
            if (loaded && Number.isInteger(value))
              setPage(Math.min(loaded.doc.numPages, Math.max(1, value)));
          }}
        >
          <input
            type="number"
            min={1}
            max={loaded?.doc.numPages}
            value={pageDraft}
            aria-label="PDF page number"
            className={`${input} w-16 font-mono`}
            onChange={(e) => setPageDraft(e.target.value)}
          />
          <span className="text-xs text-dim">
            / {loaded?.doc.numPages ?? "…"}
          </span>
        </form>
        <button
          className={button}
          disabled={!loaded || index >= loaded.doc.numPages}
          onClick={() => setPage(index + 1)}
        >
          Next
        </button>
        <button
          className={button}
          aria-label="Zoom out"
          onClick={() => changeZoom(1 / 1.25)}
        >
          −
        </button>
        <button
          className={button}
          aria-label="Zoom in"
          onClick={() => changeZoom(1.25)}
        >
          +
        </button>
        <button className={button} onClick={() => setFit(true)}>
          Fit width
        </button>
        {path === undefined && <button
          className={`${button} border-accent`}
          disabled={!selection || saving}
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => {
            if (selection) {
              onHighlight(selection);
              window.getSelection()?.removeAllRanges();
            }
          }}
        >
          Save highlight
        </button>}
        {path !== undefined && onNote && <button
          className={`${button} border-accent`}
          disabled={!selection}
          title="Append the selected text with its page number to the PDF's .notes.md"
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => {
            if (selection) {
              onNote(selection);
              window.getSelection()?.removeAllRanges();
            }
          }}
        >
          Add to notes
        </button>}
        {path === undefined && workbenchVisible.agent && <button
          className={button}
          disabled={!pinnable}
          title="Pin the selected highlight to agent context"
          onClick={() => {
            if (pinnable)
              useAgentContext.getState().pin({
                target: { type: "highlight", key: citeKey, page: pinnable.highlight.page, highlight: pinnable.highlight.id },
                label: `${citeKey} p.${pinnable.highlight.page}: ${pinnable.highlight.text.slice(0, 48)}`,
                estTokens: 0,
              });
          }}
        >
          Pin highlight
        </button>}
      </div>
      <Alert message={error} />
      <div
        ref={outer}
        className="min-h-0 flex-1 overflow-auto bg-bg p-4"
        aria-label="PDF page"
      >
        {!loaded && !error && <p className="text-sm text-dim">Opening PDF…</p>}
        <div
          ref={sheet}
          className="relative mx-auto bg-white text-black shadow-md"
          style={
            size.width
              ? { width: size.width, height: size.height }
              : { display: "none" }
          }
        >
          <canvas ref={canvas} className="block h-full w-full" />
          <div
            className="pointer-events-none absolute inset-0"
            aria-hidden="true"
          >
            {!error &&
              highlights
                .filter(
                  (h) =>
                    h.fingerprint === loaded?.fingerprint &&
                    h.highlight.page === index,
                )
                .flatMap(({ highlight }) =>
                  highlight.rects.map((r, i) => (
                    <div
                      key={`${highlight.id}:${i}`}
                      data-highlight-id={highlight.id}
                      className={
                        highlight.id === selected
                          ? "absolute bg-amber-400/55 ring-1 ring-amber-600"
                          : "absolute bg-amber-300/40"
                      }
                      style={{
                        left: `${r.x * 100}%`,
                        top: `${r.y * 100}%`,
                        width: `${r.w * 100}%`,
                        height: `${r.h * 100}%`,
                      }}
                    />
                  )),
                )}
          </div>
          <div ref={textLayer} className="textLayer" />
        </div>
      </div>
    </div>
  );
}

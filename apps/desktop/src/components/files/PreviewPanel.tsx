import { lazy, Suspense, useEffect, useState } from "react";
import type { FileEntry } from "../../bindings/FileEntry";
import type { FilePreview } from "../../bindings/FilePreview";
import { toIpcError } from "../../ipc/core";
import { filesPreview } from "../../ipc/files";
import { dateTime } from "../../lib/format";
import { openEntry, openExternal, revealInExplorer } from "../../lib/files/open";
import { formatBytes, previewView, type PreviewView } from "../../lib/files/preview";
import { useFiles } from "../../stores/files";
import { usePanes } from "../../stores/panes";
import { btn, btnPrimary, Loading, mono } from "../planner/ui";
import { kindLabel } from "./KindIcon";
import { TagEditor } from "./TagEditor";

const SheetView = lazy(() => import("../data/SheetView").then((m) => ({ default: m.SheetView })));

type Load = { state: "loading" } | { state: "error"; message: string } | { state: "ready"; preview: FilePreview };

/** Preview of the single selected entry; chooses the viewer from the `FilePreview` type. */
export function PreviewPanel({ entry, count, totalSize }: { entry: FileEntry | null; count: number; totalSize: number }) {
  if (count > 1) {
    return (
      <Shell title={`${count} items selected`}>
        <p className={`${mono} px-3 py-2 text-xs text-dim`}>{formatBytes(totalSize)} in files</p>
      </Shell>
    );
  }
  if (!entry) return <Shell title="Preview"><p className="px-3 py-3 text-sm text-faint">Select a file to preview it.</p></Shell>;
  return <EntryPreview key={entry.path} entry={entry} />;
}

function Shell({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <aside aria-label="Preview" className="flex h-full min-h-0 w-full flex-col border-l border-line bg-surface">
      <h3 className="truncate border-b border-line px-3 py-1.5 text-sm font-medium">{title}</h3>
      <div className="min-h-0 flex-1 overflow-auto">{children}</div>
    </aside>
  );
}

function EntryPreview({ entry }: { entry: FileEntry }) {
  const known = useFiles((s) => s.tagCounts);
  const [load, setLoad] = useState<Load>({ state: "loading" });

  useEffect(() => {
    if (entry.kind === "folder") return;
    let current = true;
    setLoad({ state: "loading" });
    filesPreview(entry.path).then(
      (preview) => current && setLoad({ state: "ready", preview }),
      (e: unknown) => current && setLoad({ state: "error", message: toIpcError(e).message }),
    );
    return () => { current = false; };
  }, [entry.path, entry.modified, entry.kind]);

  const view = load.state === "ready" ? previewView(entry, load.preview) : null;
  const folder = entry.kind === "folder";
  return (
    <Shell title={entry.name}>
      <div className="grid gap-2 border-b border-line px-3 py-2 text-xs">
        <p className="break-all font-mono text-dim">{entry.path}</p>
        <p className={`${mono} text-dim`}>
          {kindLabel(entry.kind)}{!folder && ` · ${formatBytes(entry.size)}`}{folder && entry.children !== null && ` · ${entry.children} items`} · {dateTime(entry.modified)}
        </p>
        <TagEditor tags={entry.tags} known={known} onChange={(tags) => void useFiles.getState().setTags(entry.path, tags)} />
        <div className="flex flex-wrap gap-1.5">
          <button type="button" className={btnPrimary} onClick={() => openEntry(entry)}>{folder ? "Open folder" : entry.kind === "note" ? "Open as note" : "Open"}</button>
          {!folder && <button type="button" className={btn} onClick={() => openExternal(entry.path)}>Open with default app</button>}
          <button type="button" className={btn} onClick={() => revealInExplorer(entry.path)}>Reveal in Explorer</button>
        </div>
      </div>
      {!folder && (load.state === "loading" ? <Loading /> : load.state === "error" ? <p role="alert" className="px-3 py-2 text-sm text-err">{load.message}</p> : view && <Body entry={entry} view={view} />)}
    </Shell>
  );
}

function Body({ entry, view }: { entry: FileEntry; view: PreviewView }) {
  switch (view.view) {
    case "text":
      return (
        <div>
          {view.extracted && <p className="px-3 pt-2 text-2xs text-faint">Extracted text</p>}
          <pre aria-label="Text preview" className="selectable overflow-auto whitespace-pre px-3 py-2 font-mono text-xs leading-5 text-fg">{view.text}</pre>
          {view.truncated && <p className="px-3 pb-2 text-2xs text-warn">Preview truncated. Open the file to see everything.</p>}
        </div>
      );
    case "image":
      return <ImagePreview url={view.url} name={entry.name} width={view.width} height={view.height} />;
    case "pdf":
      return (
        <div className="grid gap-2 px-3 py-3 text-sm">
          <p className="text-dim">{view.pages ? `${view.pages} ${view.pages === 1 ? "page" : "pages"}` : "PDF document"}</p>
          {view.paperKey ? (
            <button type="button" className={`${btnPrimary} justify-self-start`} onClick={() => usePanes.getState().showLiterature({ type: "paper", key: view.paperKey as string })}>Open in reader</button>
          ) : <p className="text-xs text-faint">The built-in reader opens papers from the library. Use Open with default app for this file.</p>}
        </div>
      );
    case "csv":
      return (
        <div className="grid gap-2">
          <div className="h-80 min-h-0 border-b border-line">
            <Suspense fallback={<Loading />}><SheetView initialPath={view.path} /></Suspense>
          </div>
          <button type="button" className={`${btn} mx-3 mb-2 justify-self-start`} onClick={() => useFiles.getState().requestSheet(view.path)}>Open in Data pane</button>
        </div>
      );
    case "meta":
      return (
        <div className="grid gap-2 px-3 py-3 text-sm">
          <p className="text-dim">{view.detail}</p>
          <button type="button" className={`${btnPrimary} justify-self-start`} onClick={() => openExternal(entry.path)}>Open externally</button>
        </div>
      );
  }
}

const ZOOMS = [0.25, 0.5, 1, 2, 4] as const;

function ImagePreview({ url, name, width, height }: { url: string; name: string; width: number | null; height: number | null }) {
  const [zoom, setZoom] = useState<number | "fit">("fit");
  const step = (d: 1 | -1) => setZoom((z) => {
    const cur = z === "fit" ? 1 : z;
    const i = ZOOMS.reduce((best, v, idx) => (Math.abs(v - cur) < Math.abs((ZOOMS[best] ?? 1) - cur) ? idx : best), 0);
    return ZOOMS[Math.max(0, Math.min(ZOOMS.length - 1, i + d))] ?? 1;
  });
  return (
    <div className="grid gap-1.5 p-3">
      <div role="toolbar" aria-label="Image zoom" className="flex items-center gap-1 text-xs">
        <button type="button" className={btn} aria-pressed={zoom === "fit"} onClick={() => setZoom("fit")}>Fit</button>
        <button type="button" className={btn} onClick={() => setZoom(1)}>100%</button>
        <button type="button" className={btn} aria-label="Zoom out" onClick={() => step(-1)}>-</button>
        <button type="button" className={btn} aria-label="Zoom in" onClick={() => step(1)}>+</button>
        <span className={`${mono} ml-auto text-faint`}>{width && height ? `${width} x ${height}` : ""}{zoom === "fit" ? "" : ` · ${Math.round(zoom * 100)}%`}</span>
      </div>
      <div className="max-h-[60vh] overflow-auto rounded border border-line bg-bg">
        <img src={url} alt={name} draggable={false}
          style={zoom === "fit" ? undefined : { width: width ? width * zoom : undefined, maxWidth: "none" }}
          className={zoom === "fit" ? "mx-auto max-h-[56vh] w-auto max-w-full object-contain" : "block"} />
      </div>
    </div>
  );
}

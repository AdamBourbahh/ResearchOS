import { useEffect, useState } from "react";
import type { FileEntry } from "../../bindings/FileEntry";
import type { FilePreview } from "../../bindings/FilePreview";
import { toIpcError } from "../../ipc/core";
import { filesPreview } from "../../ipc/files";
import { dateTime } from "../../lib/format";
import { openEntry, openExternal, revealInExplorer } from "../../lib/files/open";
import { formatBytes, previewView } from "../../lib/files/preview";
import { useFiles } from "../../stores/files";
import { btn, btnPrimary, Loading, mono } from "../planner/ui";
import { FileBody } from "./FileBody";
import { kindLabel } from "./KindIcon";
import { TagEditor } from "./TagEditor";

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
      {!folder && (load.state === "loading" ? <Loading /> : load.state === "error" ? <p role="alert" className="px-3 py-2 text-sm text-err">{load.message}</p> : view && <FileBody path={entry.path} name={entry.name} view={view} size="panel" />)}
    </Shell>
  );
}

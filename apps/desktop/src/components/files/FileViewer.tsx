import { lazy, Suspense, useEffect, useState } from "react";
import type { FileKind } from "../../bindings/FileKind";
import type { FilePreview } from "../../bindings/FilePreview";
import { toIpcError } from "../../ipc/core";
import { filesPreview } from "../../ipc/files";
import { openExternal, revealInExplorer } from "../../lib/files/open";
import { nameOf } from "../../lib/files/path";
import { previewView } from "../../lib/files/preview";
import { btn, Loading } from "../planner/ui";
import { FileBody } from "./FileBody";

const NotebookView = lazy(() => import("../notebook/NotebookView"));

type Load = { state: "loading" } | { state: "error"; message: string } | { state: "ready"; preview: FilePreview };

/** Full-pane viewer for any workspace file that is not a note. */
export default function FileViewer({ path, fileKind, page }: { path: string; fileKind: FileKind; page?: number }) {
  const [load, setLoad] = useState<Load>({ state: "loading" });

  useEffect(() => {
    let current = true;
    setLoad({ state: "loading" });
    filesPreview(path).then(
      (preview) => current && setLoad({ state: "ready", preview }),
      (e: unknown) => current && setLoad({ state: "error", message: toIpcError(e).message }),
    );
    return () => { current = false; };
  }, [path]);

  const name = nameOf(path);
  const isNotebook = /\.ipynb$/i.test(path);

  if (isNotebook) {
    return (
      <div className="flex h-full min-h-0 flex-col">
        <div className="flex shrink-0 items-center gap-1.5 border-b border-line px-3 py-1.5 text-xs">
          <span className="min-w-0 flex-1 truncate font-mono text-faint" title={path}>{path}</span>
          <button type="button" className={btn} onClick={() => openExternal(path)}>Open externally</button>
          <button type="button" className={btn} onClick={() => revealInExplorer(path)}>Show in folder</button>
        </div>
        <div className="min-h-0 flex-1 overflow-hidden">
          <Suspense fallback={<Loading />}>
            <NotebookView path={path} />
          </Suspense>
        </div>
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex shrink-0 items-center gap-1.5 border-b border-line px-3 py-1.5 text-xs">
        <span className="min-w-0 flex-1 truncate font-mono text-faint" title={path}>{path}</span>
        <button type="button" className={btn} onClick={() => openExternal(path)}>Open with default app</button>
        <button type="button" className={btn} onClick={() => revealInExplorer(path)}>Show in folder</button>
      </div>
      <div className="min-h-0 flex-1 overflow-auto">
        {load.state === "loading" ? <Loading /> : load.state === "error" ? (
          <p role="alert" className="px-3 py-2 text-sm text-err">{load.message}</p>
        ) : (
          <FileBody path={path} name={name} view={previewView({ path, kind: fileKind }, load.preview)} size="pane" page={page} />
        )}
      </div>
    </div>
  );
}

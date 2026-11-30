import { lazy, Suspense, useCallback, useState } from "react";
import type { PaperImport } from "../../bindings/PaperImport";
import { toIpcError } from "../../ipc/core";
import { paperImport, papersList } from "../../ipc/literature";
import type { LiteratureView } from "../../lib/paneTree";
import { usePanes } from "../../stores/panes";
import { notify } from "../../stores/toast";
import {
  Alert,
  button,
  input,
  toolbar,
  useLiteratureRevision,
  useRequest,
} from "./shared";

const PaperView = lazy(() => import("./PaperView"));
const SotaView = lazy(() => import("./SotaView"));
const CitationView = lazy(() => import("./CitationView"));
const PAGE = 50;

export default function LiteraturePane({ view }: { view: LiteratureView }) {
  const open = usePanes((s) => s.showLiterature);
  return (
    <div className="flex h-full min-h-0 flex-col">
      <nav aria-label="Literature views" className={toolbar}>
        <button
          className={button}
          aria-current={
            view.type === "library" || view.type === "paper"
              ? "page"
              : undefined
          }
          onClick={() => open({ type: "library" })}
        >
          Library
        </button>
        <button
          className={button}
          aria-current={view.type === "sota" ? "page" : undefined}
          onClick={() => open({ type: "sota" })}
        >
          SOTA matrices
        </button>
        <button
          className={button}
          aria-current={view.type === "citations" ? "page" : undefined}
          onClick={() => open({ type: "citations" })}
        >
          Citation graph
        </button>
      </nav>
      <Suspense
        fallback={<p className="p-3 text-sm text-dim">Loading literature…</p>}
      >
        {view.type === "library" && (
          <Library importing={view.importing ?? false} />
        )}
        {view.type === "paper" && (
          <PaperView key={view.key} citeKey={view.key} destination={view} />
        )}
        {view.type === "sota" && (
          <SotaView
            key={view.id ?? "list"}
            id={view.id}
            row={view.row}
            column={view.column}
          />
        )}
        {view.type === "citations" && (
          <CitationView key={view.paper ?? "all"} paper={view.paper} />
        )}
      </Suspense>
    </div>
  );
}

function Library({ importing }: { importing: boolean }) {
  const open = usePanes((s) => s.showLiterature);
  const [text, setText] = useState("");
  const [page, setPage] = useState(0);
  const [revision, refresh] = useLiteratureRevision("paper");
  const get = useCallback(
    () => papersList(text, page * PAGE, PAGE),
    [text, page, revision],
  );
  const { value, error, pending } = useRequest(get, 160);
  return (
    <>
      <div className={toolbar}>
        <input
          type="search"
          className={`${input} flex-1`}
          aria-label="Search library"
          placeholder="Search titles, authors, IDs, and PDF text"
          value={text}
          onChange={(e) => {
            setText(e.target.value);
            setPage(0);
          }}
        />
        <button
          className={button}
          onClick={() => open({ type: "library", importing: !importing })}
        >
          {importing ? "Hide import" : "Import paper"}
        </button>
      </div>
      {importing && (
        <ImportPaper
          onSaved={(key, count, warning) => {
            refresh();
            if (warning)
              notify(`Paper imported. PDF download failed: ${warning}`);
            if (count === 1 && key) open({ type: "paper", key });
            else notify(`Imported ${count} papers`);
          }}
        />
      )}
      <Alert message={error} />
      <div className="min-h-0 flex-1 overflow-auto">
        {pending && !value && (
          <p className="p-3 text-sm text-dim">Loading library…</p>
        )}
        {value?.items.length === 0 && (
          <p className="p-4 text-sm text-dim">
            {text
              ? "No matching papers."
              : "Import a paper to start your library."}
          </p>
        )}
        <ul aria-label="Papers">
          {value?.items.map((paper) => (
            <li key={paper.citeKey} className="border-b border-line">
              <button
                className="grid w-full gap-0.5 px-4 py-2.5 text-left hover:bg-hover"
                onClick={() => open({ type: "paper", key: paper.citeKey })}
              >
                <span className="text-sm font-medium">{paper.title}</span>
                <span className="truncate text-xs text-dim">
                  {paper.authors.map((a) => a.family).join(", ")}
                  {paper.year ? ` · ${paper.year}` : ""}
                  {paper.venue ? ` · ${paper.venue}` : ""}
                </span>
                <span className="font-mono text-2xs text-accent">
                  @{paper.citeKey}
                </span>
              </button>
            </li>
          ))}
        </ul>
      </div>
      {value && value.total > PAGE && (
        <div className="flex items-center gap-2 border-t border-line px-3 py-2 text-xs text-dim">
          <button
            className={button}
            disabled={page === 0}
            onClick={() => setPage(page - 1)}
          >
            Previous
          </button>
          <span>
            {page * PAGE + 1}–{Math.min(value.total, (page + 1) * PAGE)} of{" "}
            {value.total}
          </span>
          <button
            className={button}
            disabled={(page + 1) * PAGE >= value.total}
            onClick={() => setPage(page + 1)}
          >
            Next
          </button>
        </div>
      )}
    </>
  );
}

function ImportPaper({
  onSaved,
}: {
  onSaved: (
    key: string | undefined,
    count: number,
    warning: string | null,
  ) => void;
}) {
  const [source, setSource] = useState<"arxiv" | "doi">("arxiv");
  const [value, setValue] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const submit = async (request: PaperImport) => {
    setBusy(true);
    setError("");
    try {
      const result = await paperImport(request);
      onSaved(result.papers[0], result.papers.length, result.pdfWarning);
      setValue("");
    } catch (error) {
      const e = toIpcError(error);
      if (e.code !== "cancelled") setError(e.message);
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="grid gap-2 border-b border-line bg-raised px-3 py-3">
      <form
        className="flex flex-wrap items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          void submit({ type: source, value });
        }}
      >
        <select
          className={input}
          aria-label="Identifier source"
          value={source}
          onChange={(e) =>
            setSource(e.target.value === "doi" ? "doi" : "arxiv")
          }
        >
          <option value="arxiv">arXiv</option>
          <option value="doi">DOI</option>
        </select>
        <input
          autoFocus
          className={`${input} flex-1`}
          aria-label="Paper identifier"
          placeholder={
            source === "arxiv" ? "arXiv ID or URL" : "DOI or doi.org URL"
          }
          value={value}
          onChange={(e) => setValue(e.target.value)}
        />
        <button className={button} disabled={busy || !value.trim()}>
          Import
        </button>
      </form>
      <div className="flex items-center gap-2">
        <button
          className={button}
          disabled={busy}
          onClick={() => void submit({ type: "bibtex" })}
        >
          Choose BibTeX…
        </button>
        <button
          className={button}
          disabled={busy}
          onClick={() => void submit({ type: "pdf", key: null })}
        >
          Choose PDF…
        </button>
        {busy && (
          <span role="status" className="text-xs text-dim">
            Importing…
          </span>
        )}
      </div>
      <Alert message={error} />
    </div>
  );
}

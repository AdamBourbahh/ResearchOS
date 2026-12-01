import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import type { AnchoredHighlight } from "../../bindings/AnchoredHighlight";
import type { CitationKind } from "../../bindings/CitationKind";
import type { HighlightEdit } from "../../bindings/HighlightEdit";
import type { PdfMatch } from "../../bindings/PdfMatch";
import { toIpcError } from "../../ipc/core";
import {
  editHighlight,
  editRelation,
  paperDetail,
  paperHighlights,
  paperImport,
  paperRelations,
  pdfFind,
} from "../../ipc/literature";
import { highlightLink } from "../../lib/literatureLinks";
import type { LiteratureView } from "../../lib/paneTree";
import { usePanes } from "../../stores/panes";
import { notify } from "../../stores/toast";
import type { SelectionAnchor } from "./PdfReader";
import {
  Alert,
  button,
  entityLabel,
  input,
  labLinkVisible,
  openEntity,
  parseEntity,
  toolbar,
  useLiteratureRevision,
  useRequest,
} from "./shared";

const PdfReader = lazy(() => import("./PdfReader"));
const kinds: CitationKind[] = ["cites", "extends", "benchmarks", "contradicts"];

export default function PaperView({
  citeKey,
  destination,
}: {
  citeKey: string;
  destination: Extract<LiteratureView, { type: "paper" }>;
}) {
  const open = usePanes((s) => s.showLiterature);
  const [revision, refresh] = useLiteratureRevision("paper", citeKey);
  const load = useCallback(() => paperDetail(citeKey), [citeKey, revision]);
  const loadHighlights = useCallback(
    () => paperHighlights(citeKey),
    [citeKey, revision],
  );
  const detail = useRequest(load);
  const highlights = useRequest(loadHighlights);
  const [page, setPage] = useState(destination.page ?? 1);
  const [selected, setSelected] = useState(destination.highlight);
  const [fingerprint, setFingerprint] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [side, setSide] = useState<"highlights" | "search" | "relationships">(
    "highlights",
  );

  useEffect(() => {
    setPage(destination.page ?? 1);
    setSelected(destination.highlight);
    if (destination.highlight) setSide("highlights");
  }, [destination]);

  const save = async (edit: HighlightEdit) => {
    if (!highlights.value) return;
    setError("");
    setBusy(true);
    try {
      const result = await editHighlight(
        citeKey,
        highlights.value.revision,
        edit,
      );
      if (edit.type === "add") setSelected(result.items.at(-1)?.highlight.id);
      if (edit.type === "delete" && selected === edit.id)
        setSelected(undefined);
      setSide("highlights");
      refresh();
    } catch (err) {
      setError(toIpcError(err).message);
      refresh();
    } finally {
      setBusy(false);
    }
  };
  const attach = async (retry: boolean) => {
    setBusy(true);
    setError("");
    try {
      await paperImport(
        retry
          ? { type: "retryPdf", key: citeKey }
          : { type: "pdf", key: citeKey },
      );
      refresh();
    } catch (err) {
      const e = toIpcError(err);
      if (e.code !== "cancelled") setError(e.message);
    } finally {
      setBusy(false);
    }
  };

  if (!detail.value)
    return detail.error ? (
      <Alert message={detail.error} />
    ) : (
      <p className="p-3 text-sm text-dim">Loading paper…</p>
    );
  const value = detail.value;
  const paper = value.paper;
  const hasPdf = value.pdfStatus !== "missing";
  const allHighlights = highlights.value?.items ?? [];
  const visibleError =
    error ||
    highlights.error ||
    (destination.highlight &&
    highlights.value &&
    !allHighlights.some((h) => h.highlight.id === destination.highlight)
      ? "The linked highlight was removed."
      : "");
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <header className="border-b border-line px-3 py-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="font-mono text-xs text-accent">
            @{paper.citeKey}
          </span>
          <div className="flex flex-wrap gap-2">
            {!hasPdf && (
              <button
                className={button}
                disabled={busy}
                onClick={() => void attach(false)}
              >
                Attach PDF…
              </button>
            )}
            {!hasPdf && paper.arxivId && (
              <button
                className={button}
                disabled={busy}
                onClick={() => void attach(true)}
              >
                Download arXiv PDF
              </button>
            )}
            <button
              className={button}
              onClick={() => open({ type: "citations", paper: citeKey })}
            >
              Citation neighbors
            </button>
          </div>
        </div>
        <h2 className="selectable mt-1 text-base leading-snug font-semibold">
          {paper.title}
        </h2>
        <p className="selectable text-xs text-dim">
          {[
            paper.authors
              .map((a) => [a.given, a.family].filter(Boolean).join(" "))
              .join(", "),
            paper.year,
            paper.venue,
            paper.doi,
          ]
            .filter(Boolean)
            .join(" · ")}
        </p>
        {value.pdfStatus === "pending" && (
          <p role="status" className="text-xs text-dim">
            Indexing PDF text…
          </p>
        )}
        {value.pdfStatus === "noText" && (
          <p className="text-xs text-dim">No searchable text in this PDF.</p>
        )}
        {value.pdfMessage && (
          <p className="text-xs text-warn">{value.pdfMessage}</p>
        )}
      </header>
      <Alert message={visibleError} />
      <div className="flex min-h-0 flex-1 flex-wrap overflow-auto">
        <div className="flex min-h-[300px] min-w-[min(340px,100%)] flex-[3_1_340px] flex-col overflow-hidden">
          {hasPdf ? (
            <Suspense
              fallback={
                <p className="p-3 text-sm text-dim">Loading PDF reader…</p>
              }
            >
              <PdfReader
                key={value.pdfRevision}
                citeKey={citeKey}
                page={page}
                selected={selected}
                highlights={allHighlights}
                saving={busy || !highlights.value}
                setPage={setPage}
                onOpen={setFingerprint}
                onHighlight={(anchor: SelectionAnchor) =>
                  void save({ type: "add", ...anchor })
                }
              />
            </Suspense>
          ) : (
            <div className="min-h-0 flex-1 overflow-auto p-4">
              <p className="mb-3 text-sm text-dim">
                Attach a PDF to read this paper and save highlights.
              </p>
              {paper.abstract && (
                <p className="selectable max-w-[68ch] whitespace-pre-wrap text-sm leading-relaxed">
                  {paper.abstract}
                </p>
              )}
            </div>
          )}
        </div>
        <aside className="flex min-h-[200px] min-w-[min(230px,100%)] flex-[1_1_230px] flex-col border-t border-l border-line">
          <nav className={toolbar} aria-label="Paper tools">
            <button
              className={button}
              aria-pressed={side === "highlights"}
              onClick={() => setSide("highlights")}
            >
              Highlights
            </button>
            <button
              className={button}
              aria-pressed={side === "search"}
              onClick={() => setSide("search")}
            >
              Find
            </button>
            <button
              className={button}
              aria-pressed={side === "relationships"}
              onClick={() => setSide("relationships")}
            >
              Relationships
            </button>
          </nav>
          <div className="min-h-0 flex-1 overflow-auto">
            {side === "highlights" && (
              <ul aria-label="Paper highlights">
                {allHighlights.length === 0 && (
                  <li className="p-3 text-xs text-dim">
                    Select text on the page, then save a highlight.
                  </li>
                )}
                {allHighlights.map((item) => {
                  const stale = Boolean(
                    fingerprint && item.fingerprint !== fingerprint,
                  );
                  return (
                    <HighlightCard
                      key={item.highlight.id}
                      item={item}
                      active={item.highlight.id === selected}
                      stale={stale}
                      busy={busy}
                      jump={() => {
                        setSelected(item.highlight.id);
                        if (!stale) setPage(item.highlight.page);
                      }}
                      save={(edit) => void save(edit)}
                    />
                  );
                })}
              </ul>
            )}
            {side === "search" && (
              <FindText
                citeKey={citeKey}
                enabled={value.pdfStatus === "indexed"}
                jump={setPage}
                revision={revision}
              />
            )}
            {side === "relationships" && (
              <Relationships
                citeKey={citeKey}
                revision={revision}
                changed={refresh}
              />
            )}
          </div>
        </aside>
      </div>
    </div>
  );
}

function HighlightCard({
  item,
  active,
  stale,
  busy,
  jump,
  save,
}: {
  item: AnchoredHighlight;
  active: boolean;
  stale: boolean;
  busy: boolean;
  jump: () => void;
  save: (edit: HighlightEdit) => void;
}) {
  const { highlight: h } = item;
  const [editing, setEditing] = useState(false);
  const [note, setNote] = useState("");
  const [links, setLinks] = useState("");
  const [error, setError] = useState("");
  return (
    <li
      className={`grid gap-2 border-b border-line p-3 ${active ? "bg-accent-dim/50" : ""}`}
    >
      <button
        className="text-left font-mono text-xs text-accent"
        onClick={jump}
      >
        Page {h.page}
        {stale ? " · anchor is stale" : ""}
      </button>
      <blockquote className="selectable line-clamp-4 border-l-2 border-warn pl-2 text-sm">
        {h.text}
      </blockquote>
      {h.note && (
        <p className="selectable whitespace-pre-wrap text-xs text-dim">
          {h.note}
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        {h.links.map((link) => !labLinkVisible(link) ? (
          <span key={entityLabel(link)} className="text-xs text-dim">{entityLabel(link)}</span>
        ) : (
          <button
            key={entityLabel(link)}
            className="text-xs text-accent"
            onClick={() => openEntity(link)}
          >
            {entityLabel(link)}
          </button>
        ))}
      </div>
      {editing ? (
        <form
          className="grid gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            const parsed = links
              .split("\n")
              .filter((line) => line.trim())
              .map(parseEntity);
            if (parsed.some((link) => !link)) {
              setError("Use one entity link per line.");
              return;
            }
            save({
              type: "update",
              id: h.id,
              note: note.trim() || null,
              links: parsed.filter((link) => link !== null),
            });
            setEditing(false);
          }}
        >
          <textarea
            className={input}
            aria-label="Highlight note"
            value={note}
            onChange={(e) => setNote(e.target.value)}
          />
          <textarea
            className={input}
            aria-label="Highlight entity links"
            placeholder="One note ID, @paper, or typed link per line"
            value={links}
            onChange={(e) => setLinks(e.target.value)}
          />
          <div className="flex gap-2">
            <button className={button} disabled={busy}>
              Save
            </button>
            <button
              type="button"
              className={button}
              onClick={() => setEditing(false)}
            >
              Cancel
            </button>
          </div>
          <Alert message={error} />
        </form>
      ) : (
        <div className="flex flex-wrap gap-1.5">
          <button
            className={button}
            onClick={() => {
              setError("");
              setNote(h.note ?? "");
              setLinks(h.links.map(entityLabel).join("\n"));
              setEditing(true);
            }}
          >
            Edit
          </button>
          <button
            className={button}
            onClick={() =>
              void navigator.clipboard
                .writeText(highlightLink(h.paper, h.page, h.id))
                .then(
                  () => notify("Highlight link copied"),
                  (err: unknown) => setError(toIpcError(err).message),
                )
            }
          >
            Copy link
          </button>
          <button
            className={button}
            disabled={busy}
            onClick={() => save({ type: "delete", id: h.id })}
          >
            Delete
          </button>
          <Alert message={error} />
        </div>
      )}
    </li>
  );
}

function FindText({
  citeKey,
  enabled,
  jump,
  revision,
}: {
  citeKey: string;
  enabled: boolean;
  jump: (page: number) => void;
  revision: number;
}) {
  const [text, setText] = useState("");
  const get = useCallback(
    () =>
      enabled && text.trim()
        ? pdfFind(citeKey, text)
        : Promise.resolve<PdfMatch[]>([]),
    [citeKey, enabled, text, revision],
  );
  const { value, error, pending } = useRequest(get, 180);
  return (
    <div className="grid gap-2 p-3">
      <input
        type="search"
        className={input}
        aria-label="Find PDF text"
        placeholder="Find text in paper"
        value={text}
        disabled={!enabled}
        onChange={(e) => setText(e.target.value)}
      />
      <Alert message={error} />
      {text.trim() && !pending && !error && value?.length === 0 && (
        <p className="text-xs text-dim">No matching pages.</p>
      )}
      {value?.map((match) => (
        <button
          key={match.page}
          className="border-b border-line py-1 text-left text-xs hover:bg-hover"
          onClick={() => jump(match.page)}
        >
          <span className="font-mono text-accent">Page {match.page}</span>
          <span className="block text-dim">{match.snippet}</span>
        </button>
      ))}
    </div>
  );
}

function Relationships({
  citeKey,
  revision,
  changed,
}: {
  citeKey: string;
  revision: number;
  changed: () => void;
}) {
  const load = useCallback(() => paperRelations(citeKey), [citeKey, revision]);
  const { value, error } = useRequest(load);
  const [target, setTarget] = useState("");
  const [kind, setKind] = useState<CitationKind>("cites");
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState("");
  const save = async (key: string, type: CitationKind, remove = false) => {
    if (!value) return;
    setBusy(true);
    setFailure("");
    try {
      await editRelation(
        citeKey,
        value.revision,
        { target: key, kind: type },
        remove,
      );
      setTarget("");
      changed();
    } catch (err) {
      setFailure(toIpcError(err).message);
      changed();
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="grid gap-2 p-3">
      <form
        className="flex flex-wrap gap-1.5"
        onSubmit={(e) => {
          e.preventDefault();
          void save(target.trim().replace(/^@/, ""), kind);
        }}
      >
        <select
          className={input}
          aria-label="Relationship type"
          value={kind}
          onChange={(e) => setKind(e.target.value as CitationKind)}
        >
          {kinds.map((k) => (
            <option key={k}>{k}</option>
          ))}
        </select>
        <input
          className={`${input} flex-1`}
          aria-label="Target cite key"
          placeholder="@citekey"
          value={target}
          onChange={(e) => setTarget(e.target.value)}
        />
        <button className={button} disabled={busy || !value || !target.trim()}>
          Add relationship
        </button>
      </form>
      <Alert message={error || failure} />
      {value?.items.map((r) => (
        <div
          key={`${r.kind}:${r.target}`}
          className="flex items-center justify-between gap-2 border-b border-line py-1 text-xs"
        >
          <span>
            {r.kind}{" "}
            <button
              className="text-accent"
              onClick={() => openEntity({ type: "paper", key: r.target })}
            >
              @{r.target}
            </button>
          </span>
          <button
            className={button}
            disabled={busy}
            onClick={() => void save(r.target, r.kind, true)}
          >
            Remove
          </button>
        </div>
      ))}
    </div>
  );
}

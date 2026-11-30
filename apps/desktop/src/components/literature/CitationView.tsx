import { useCallback, useState } from "react";
import type { CitationKind } from "../../bindings/CitationKind";
import type { GraphScope } from "../../bindings/GraphScope";
import { citationGraph } from "../../ipc/literature";
import { usePanes } from "../../stores/panes";
import GraphPane from "../GraphPane";
import {
  Alert,
  button,
  input,
  toolbar,
  useLiteratureRevision,
  useRequest,
} from "./shared";

const GLOBAL: GraphScope = { type: "global" };
const KINDS: CitationKind[] = ["cites", "extends", "benchmarks", "contradicts"];
const colors: Record<CitationKind, string> = {
  cites: "text-kind-paper",
  extends: "text-accent",
  benchmarks: "text-ok",
  contradicts: "text-err",
};
const PAGE = 40;

export default function CitationView({ paper }: { paper?: string }) {
  const [revision] = useLiteratureRevision("paper");
  const [depth, setDepth] = useState(1);
  const [kind, setKind] = useState<CitationKind | "all">("all");
  const [target, setTarget] = useState("");
  const [showLinks, setShowLinks] = useState(false);
  const [offset, setOffset] = useState(0);
  const open = usePanes((s) => s.showLiterature);
  const get = useCallback(
    () =>
      citationGraph({
        paper: paper ?? null,
        depth,
        kinds: kind === "all" ? [] : [kind],
      }),
    [paper, depth, kind, revision],
  );
  const { value, error, pending } = useRequest(get);
  const openPaper = (key: string) => open({ type: "paper", key });
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className={toolbar}>
        {paper && (
          <>
            <button
              className={button}
              onClick={() => open({ type: "citations" })}
            >
              Global graph
            </button>
            <button
              className="font-mono text-sm text-accent"
              onClick={() => openPaper(paper)}
            >
              @{paper}
            </button>
            <select
              className={input}
              aria-label="Citation depth"
              value={depth}
              onChange={(e) => {
                setDepth(Number(e.target.value));
                setOffset(0);
              }}
            >
              {[1, 2, 3].map((value) => (
                <option key={value} value={value}>
                  {value} {value === 1 ? "hop" : "hops"}
                </option>
              ))}
            </select>
          </>
        )}
        <select
          className={input}
          aria-label="Filter citation relationships"
          value={kind}
          onChange={(e) => {
            setKind(e.target.value as CitationKind | "all");
            setOffset(0);
          }}
        >
          <option value="all">All relationships</option>
          {KINDS.map((k) => (
            <option key={k}>{k}</option>
          ))}
        </select>
        <form
          className="ml-auto flex gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            open({ type: "citations", paper: target.trim().replace(/^@/, "") });
          }}
        >
          <input
            className={input}
            aria-label="Focus paper cite key"
            value={target}
            placeholder="@citekey"
            onChange={(e) => setTarget(e.target.value)}
          />
          <button className={button} disabled={!target.trim()}>
            Focus paper
          </button>
        </form>
      </div>
      <div className={toolbar}>
        {KINDS.map((k) => (
          <span key={k} className={`font-mono text-xs ${colors[k]}`}>
            → {k}
          </span>
        ))}
        <button
          className={`${button} ml-auto`}
          aria-expanded={showLinks}
          onClick={() => setShowLinks((open) => !open)}
        >
          Relationships list
        </button>
      </div>
      <Alert message={error} />
      <div className="min-h-[120px] flex-1">
        {value ? (
          <GraphPane scope={GLOBAL} leafId="citations" citations={value} />
        ) : (
          pending && <p className="p-3 text-sm text-dim">Loading citations…</p>
        )}
      </div>
      {showLinks && value && (
        <div className="max-h-[40%] overflow-auto border-t border-line p-3">
          <ul aria-label="Citation relationships">
            {value.edges.slice(offset, offset + PAGE).map((e) => {
              const source = value.nodes[e.source],
                target = value.nodes[e.target];
              if (!source || !target) return null;
              return (
                <li
                  className="flex flex-wrap items-center gap-2 border-b border-line py-1 font-mono text-xs"
                  key={`${e.source}:${e.target}:${e.kind}`}
                >
                  <button
                    className="text-accent"
                    onClick={() => openPaper(source.id)}
                  >
                    @{source.id}
                  </button>
                  <span className={colors[e.kind]}>{e.kind} →</span>
                  <button
                    className="text-accent"
                    onClick={() => openPaper(target.id)}
                  >
                    @{target.id}
                  </button>
                </li>
              );
            })}
          </ul>
          {value.edges.length === 0 && (
            <p className="text-xs text-dim">
              No matching relationships. Add one from a paper’s Relationships
              tab.
            </p>
          )}
          {value.edges.length > PAGE && (
            <div className="mt-2 flex gap-2">
              <button
                className={button}
                disabled={!offset}
                onClick={() => setOffset(offset - PAGE)}
              >
                Previous
              </button>
              <button
                className={button}
                disabled={offset + PAGE >= value.edges.length}
                onClick={() => setOffset(offset + PAGE)}
              >
                Next
              </button>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
